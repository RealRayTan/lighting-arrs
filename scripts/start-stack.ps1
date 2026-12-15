[CmdletBinding()]
param(
    [switch]$Wait,
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

$BaseDir    = Split-Path -Parent $PSScriptRoot
$AppsDir    = Join-Path $BaseDir 'apps'
$ConfigDir  = Join-Path $BaseDir 'config'
$MetaPath   = Join-Path $BaseDir 'mediastack.json'

$QbPort       = 8088
$ProwlarrPort = 9696
$RadarrPort   = 7878
$SonarrPort   = 8989
$BazarrPort   = 6767

if (Test-Path -LiteralPath $MetaPath) {
    try {
        $meta = Get-Content -LiteralPath $MetaPath -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($meta.ports) {
            if ($meta.ports.qbittorrent) { $QbPort       = [int]$meta.ports.qbittorrent }
            if ($meta.ports.prowlarr)    { $ProwlarrPort = [int]$meta.ports.prowlarr }
            if ($meta.ports.radarr)      { $RadarrPort   = [int]$meta.ports.radarr }
            if ($meta.ports.sonarr)      { $SonarrPort   = [int]$meta.ports.sonarr }
            if ($meta.ports.bazarr)      { $BazarrPort   = [int]$meta.ports.bazarr }
        }
    } catch {
        # Fallback to default ports if mediastack.json cannot be parsed
    }
}

$Services = @(
    @{
        Name         = 'qBittorrent'
        Port         = $QbPort
        Exe          = Join-Path $AppsDir 'qbittorrent\qbittorrent.exe'
        Args         = '--no-splash'
        WorkDir      = Join-Path $AppsDir 'qbittorrent'
        MatchCmdLine = $null
        MatchPrefix  = $null
    },
    @{
        Name         = 'Prowlarr'
        Port         = $ProwlarrPort
        Exe          = Join-Path $AppsDir 'prowlarr\Prowlarr.Console.exe'
        Args         = "-nobrowser -data=`"$(Join-Path $ConfigDir 'prowlarr')`""
        WorkDir      = Join-Path $AppsDir 'prowlarr'
        MatchCmdLine = $null
        MatchPrefix  = $null
    },
    @{
        Name         = 'Radarr'
        Port         = $RadarrPort
        Exe          = Join-Path $AppsDir 'radarr\Radarr.Console.exe'
        Args         = "-nobrowser -data=`"$(Join-Path $ConfigDir 'radarr')`""
        WorkDir      = Join-Path $AppsDir 'radarr'
        MatchCmdLine = $null
        MatchPrefix  = $null
    },
    @{
        Name         = 'Sonarr'
        Port         = $SonarrPort
        Exe          = Join-Path $AppsDir 'sonarr\Sonarr.Console.exe'
        Args         = "-nobrowser -data=`"$(Join-Path $ConfigDir 'sonarr')`""
        WorkDir      = Join-Path $AppsDir 'sonarr'
        MatchCmdLine = $null
        MatchPrefix  = $null
    },
    @{
        Name         = 'Bazarr'
        Port         = $BazarrPort
        Exe          = Join-Path $AppsDir 'bazarr\python\python.exe'
        Args         = "`"$(Join-Path $AppsDir 'bazarr\bazarr.py')`" --no-update -c `"$(Join-Path $ConfigDir 'bazarr')`""
        WorkDir      = Join-Path $AppsDir 'bazarr'
        MatchCmdLine = 'bazarr'
        MatchPrefix  = (Join-Path $AppsDir 'bazarr\')
        RequiredFile = Join-Path $AppsDir 'bazarr\bazarr.py'
    }
)

function Write-Info {
    param([string]$Message)
    if (-not $Quiet) {
        Write-Host $Message
    }
}

function Get-ListeningPortSet {
    $set = New-Object 'System.Collections.Generic.HashSet[int]'
    try {
        $listeners = [System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()
        foreach ($ep in $listeners) {
            [void]$set.Add($ep.Port)
        }
    } catch {
        # Ignore and return empty set
    }
    return $set
}

function Test-ServiceRunning {
    param(
        [hashtable]$Service,
        [array]$ProcessList
    )

    foreach ($proc in $ProcessList) {
        $exePath = $proc.ExecutablePath
        $cmdLine = $proc.CommandLine

        if ($Service.MatchPrefix) {
            if ($exePath -and $exePath.StartsWith($Service.MatchPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                if (-not $Service.MatchCmdLine -or ($cmdLine -and $cmdLine -match $Service.MatchCmdLine)) {
                    return $true
                }
            }
        } else {
            if ($exePath -and $exePath.Equals($Service.Exe, [System.StringComparison]::OrdinalIgnoreCase)) {
                return $true
            }
        }

        if (-not $exePath -and $cmdLine) {
            if ($Service.MatchCmdLine) {
                if ($cmdLine -like "*$($Service.MatchPrefix)*" -and $cmdLine -match $Service.MatchCmdLine) {
                    return $true
                }
            } elseif ($cmdLine -like "*$($Service.Exe)*") {
                return $true
            }
        }
    }

    return $false
}

$runningProcs = @(Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue)

Write-Info ("=== 启动 MediaStack 全部服务 ({0}) ===" -f $BaseDir)

foreach ($svc in $Services) {
    if (Test-ServiceRunning -Service $svc -ProcessList $runningProcs) {
        Write-Info ("[跳过] {0} (端口 {1}) 已在运行" -f $svc.Name, $svc.Port)
        continue
    }

    if (-not (Test-Path -LiteralPath $svc.Exe)) {
        Write-Info ("[警告] 未找到 {0} 可执行文件: {1}" -f $svc.Name, $svc.Exe)
        continue
    }

    if ($svc.ContainsKey('RequiredFile') -and $svc.RequiredFile -and (-not (Test-Path -LiteralPath $svc.RequiredFile))) {
        Write-Info ("[警告] 未找到 {0} 入口脚本: {1}" -f $svc.Name, $svc.RequiredFile)
        continue
    }

    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $svc.Exe
        $psi.Arguments = $svc.Args
        $psi.WorkingDirectory = $svc.WorkDir
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden

        $startedProc = [System.Diagnostics.Process]::Start($psi)
        if ($startedProc) {
            Write-Info ("[启动] {0} (端口 {1}, PID {2})" -f $svc.Name, $svc.Port, $startedProc.Id)
            $startedProc.Dispose()
        } else {
            Write-Info ("[警告] {0} 未返回进程句柄" -f $svc.Name)
        }
    } catch {
        Write-Info ("[错误] 启动 {0} 失败: {1}" -f $svc.Name, $_.Exception.Message)
    }
}

if ($Wait) {
    Write-Info ''
    Write-Info '正在等待服务端口就绪（最长 25 秒）...'

    $deadline = (Get-Date).AddSeconds(25)
    $listening = Get-ListeningPortSet
    $allUp = $false

    while ((Get-Date) -lt $deadline) {
        $listening = Get-ListeningPortSet
        $upCount = 0
        foreach ($svc in $Services) {
            if ($listening.Contains($svc.Port)) {
                $upCount++
            }
        }
        if ($upCount -eq $Services.Count) {
            $allUp = $true
            break
        }
        Start-Sleep -Milliseconds 500
    }

    if (-not $allUp) {
        $listening = Get-ListeningPortSet
    }

    Write-Info ''
    Write-Info '=== 端口状态汇总 ==='
    $readyCount = 0
    foreach ($svc in $Services) {
        $isUp = $listening.Contains($svc.Port)
        if ($isUp) {
            $readyCount++
            Write-Info ("  [在线]   {0,-12} http://127.0.0.1:{1}" -f $svc.Name, $svc.Port)
        } else {
            Write-Info ("  [未就绪] {0,-12} 端口 {1}" -f $svc.Name, $svc.Port)
        }
    }
    Write-Info ("就绪服务: {0}/{1}" -f $readyCount, $Services.Count)
}
