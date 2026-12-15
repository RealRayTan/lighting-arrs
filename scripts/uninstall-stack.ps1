[CmdletBinding()]
param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$BaseDir    = Split-Path -Parent $PSScriptRoot
$AppsRoot   = (Join-Path $BaseDir 'apps').TrimEnd('\') + '\'
$StopScript = Join-Path $PSScriptRoot 'stop-stack.ps1'
$RunRegPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RunRegName = 'MediaStackTray'

Write-Host '=================================================='
Write-Host '           MediaStack 家庭影院卸载程序'
Write-Host '=================================================='
Write-Host ''
Write-Host ("安装目录: {0}" -f $BaseDir)
Write-Host '将执行以下清理操作:'
Write-Host '  1. 退出 MediaStack 系统托盘并停止全部 5 个服务'
Write-Host '  2. 移除开机自启动项 (HKCU\...\Run\MediaStackTray)'
Write-Host '  3. 删除桌面及开始菜单中的 MediaStack 快捷方式（如有）'
Write-Host ("  4. 删除目录 {0}" -f $BaseDir)
Write-Host ''
Write-Host '您的电影库、剧集库与 Plex/Jellyfin 等独立媒体服务器将被完整保留，绝不触碰。'
Write-Host ''

if (-not $Force) {
    $confirm = Read-Host '确认卸载 MediaStack？请输入 YES 继续（其他任意键取消）'
    if ($confirm -cne 'YES' -and $confirm -ine 'YES') {
        Write-Host '已取消卸载操作，未做任何更改。'
        exit 0
    }
}

Write-Host ''
Write-Host '[1/5] 正在停止 MediaStack 系统托盘...'
$trayProcs = @(Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ProcessId -ne $PID -and
    $_.Name -match '^powershell(\.exe)?$' -and
    $_.CommandLine -and
    $_.CommandLine -like '*MediaStackTray.ps1*'
})
foreach ($tp in $trayProcs) {
    try {
        Stop-Process -Id $tp.ProcessId -Force -ErrorAction SilentlyContinue
        Write-Host ("  已关闭托盘进程 (PID {0})" -f $tp.ProcessId)
    } catch {}
}

Write-Host '[2/5] 正在停止 MediaStack 全部服务...'
if (Test-Path -LiteralPath $StopScript) {
    try {
        & $StopScript
    } catch {
        Write-Host ("  [警告] 调用 stop-stack.ps1 时出现异常: {0}" -f $_.Exception.Message)
    }
}

$leftoverApps = @(Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -and $_.ExecutablePath.StartsWith($AppsRoot, [System.StringComparison]::OrdinalIgnoreCase)
})
foreach ($p in $leftoverApps) {
    try {
        Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
    } catch {}
}
Start-Sleep -Milliseconds 600

Write-Host '[3/5] 正在清理开机自启动注册表项...'
try {
    if (Test-Path -LiteralPath $RunRegPath) {
        $existing = Get-ItemProperty -LiteralPath $RunRegPath -Name $RunRegName -ErrorAction SilentlyContinue
        if ($null -ne $existing) {
            Remove-ItemProperty -LiteralPath $RunRegPath -Name $RunRegName -ErrorAction Stop
            Write-Host '  已移除 HKCU:\Software\Microsoft\Windows\CurrentVersion\Run\MediaStackTray'
        } else {
            Write-Host '  未检测到 MediaStackTray 自启动注册表项，跳过。'
        }
    }
} catch {
    Write-Host ("  [警告] 移除注册表项失败: {0}" -f $_.Exception.Message)
}

Write-Host '[4/5] 正在清理桌面与开始菜单快捷方式...'
$shortcutDirs = @(
    [Environment]::GetFolderPath('Desktop'),
    [Environment]::GetFolderPath('Programs'),
    [Environment]::GetFolderPath('StartMenu'),
    [Environment]::GetFolderPath('Startup')
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -Unique

$removedShortcuts = 0
$patterns = @('*MediaStack*.lnk', '*MediaStack*.url', '*LaunchTray*.lnk')
foreach ($dir in $shortcutDirs) {
    foreach ($pat in $patterns) {
        $files = @(Get-ChildItem -LiteralPath $dir -Filter $pat -Recurse -ErrorAction SilentlyContinue)
        foreach ($f in $files) {
            try {
                Remove-Item -LiteralPath $f.FullName -Force -ErrorAction Stop
                Write-Host ("  已删除快捷方式: {0}" -f $f.FullName)
                $removedShortcuts++
            } catch {
                Write-Host ("  [警告] 无法删除快捷方式 {0}: {1}" -f $f.FullName, $_.Exception.Message)
            }
        }
    }
}
if ($removedShortcuts -eq 0) {
    Write-Host '  未发现 MediaStack 相关快捷方式，跳过。'
}

Write-Host ("[5/5] 正在删除 {0} ..." -f $BaseDir)
try {
    $currentLoc = (Get-Location).Path
    if ($currentLoc -and $currentLoc.StartsWith($BaseDir, [System.StringComparison]::OrdinalIgnoreCase)) {
        Set-Location -LiteralPath $env:TEMP
    }
} catch {}

if (Test-Path -LiteralPath $BaseDir) {
    $removed = $false
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            Remove-Item -LiteralPath $BaseDir -Recurse -Force -ErrorAction Stop
            $removed = $true
            break
        } catch {
            if ($attempt -lt 3) {
                Start-Sleep -Seconds 1
            } else {
                Write-Host ("  [警告] 部分文件仍被占用，未能完全删除 {0}: {1}" -f $BaseDir, $_.Exception.Message)
                Write-Host '  请关闭占用该目录的窗口或程序后手动删除剩余文件。'
            }
        }
    }
    if ($removed) {
        Write-Host ("  已成功删除 {0}" -f $BaseDir)
    }
}

Write-Host ''
Write-Host '=================================================='
Write-Host '卸载完成，您的媒体库与 Plex/Jellyfin 均未受影响。'
Write-Host '=================================================='
