[CmdletBinding()]
param(
    [string]$InstallDir = 'D:\MediaStack',
    [string]$MoviesDir  = 'D:\Movies',
    [string]$TvDir      = 'D:\TV',
    [int]$QbPort        = 8088,
    [int]$UploadLimitKB = 500,
    [ValidateSet('lg-c5', 'generic')]
    [string]$TvProfile  = 'lg-c5',
    [string]$ProxyUrl   = '',
    [switch]$DisableAutoStart,
    [switch]$SkipBazarr
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$RepoRoot     = Split-Path -Parent $PSScriptRoot
$TemplatesDir = Join-Path $RepoRoot 'templates'
$TempDir      = Join-Path $env:TEMP ('mediastack_install_' + [Guid]::NewGuid().ToString('N').Substring(0, 8))

function Write-Step {
    param([string]$Text)
    Write-Host ''
    Write-Host ("==> {0}" -f $Text) -ForegroundColor Cyan
}

function Get-FreePort {
    param([int]$PreferredPort)
    $used = New-Object 'System.Collections.Generic.HashSet[int]'
    try {
        foreach ($ep in [System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()) {
            [void]$used.Add($ep.Port)
        }
    } catch {}
    $candidate = $PreferredPort
    while ($used.Contains($candidate)) {
        $candidate++
    }
    return $candidate
}

function Invoke-DownloadFile {
    param(
        [string]$Url,
        [string]$OutFile
    )
    $curlArgs = @('-L', '-f', '--retry', '3', '--retry-delay', '2', '-o', $OutFile, $Url)
    if ($ProxyUrl) {
        $curlArgs = @('-x', $ProxyUrl) + $curlArgs
    }
    & curl.exe @curlArgs
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $OutFile)) {
        throw ("Download failed: {0}" -f $Url)
    }
}

function Invoke-ApiJson {
    param(
        [string]$Method,
        [string]$Uri,
        [hashtable]$Headers = @{},
        [object]$Body = $null
    )
    $params = @{
        Method      = $Method
        Uri         = $Uri
        Headers     = $Headers
        ErrorAction = 'Stop'
    }
    if ($null -ne $Body) {
        $params.ContentType = 'application/json; charset=utf-8'
        $params.Body = [System.Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Depth 12 -Compress))
    }
    return Invoke-RestMethod @params
}

function Get-GitHubLatestAssetUrl {
    param(
        [string]$Repo,
        [string]$NameRegex
    )
    $apiUrl = "https://api.github.com/repos/$Repo/releases/latest"
    $tmpJson = Join-Path $TempDir ("gh_" + ($Repo -replace '/', '_') + ".json")
    Invoke-DownloadFile -Url $apiUrl -OutFile $tmpJson
    $rel = Get-Content -LiteralPath $tmpJson -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($asset in $rel.assets) {
        if ($asset.name -match $NameRegex) {
            return $asset.browser_download_url
        }
    }
    throw ("No matching release asset ({0}) found in {1}" -f $NameRegex, $Repo)
}

function Get-PrimaryPhysicalNicName {
    try {
        $adapters = Get-NetAdapter | Where-Object {
            $_.Status -eq 'Up' -and
            $_.InterfaceDescription -notmatch 'Tunnel|Wintun|WireGuard|TAP-|Hyper-V|Loopback|Bluetooth|Meta|Clash|Mihomo'
        } | Sort-Object -Property LinkSpeed -Descending
        if ($adapters -and $adapters.Count -gt 0) {
            return $adapters[0].Name
        }
    } catch {}
    return ''
}

function Wait-LocalPort {
    param([int]$Port, [int]$TimeoutSec = 30)
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        try {
            $client = New-Object System.Net.Sockets.TcpClient
            $ar = $client.BeginConnect('127.0.0.1', $Port, $null, $null)
            $ok = $ar.AsyncWaitHandle.WaitOne(250, $false)
            if ($ok -and $client.Connected) {
                $client.EndConnect($ar)
                $client.Dispose()
                return $true
            }
            $client.Dispose()
        } catch {}
        Start-Sleep -Milliseconds 500
    }
    return $false
}

function Read-ServarrApiKey {
    param([string]$ConfigXmlPath)
    $raw = Get-Content -LiteralPath $ConfigXmlPath -Raw -Encoding UTF8
    if ($raw -match '<ApiKey>([^<]+)</ApiKey>') {
        return $Matches[1]
    }
    throw ("Unable to read ApiKey from {0}" -f $ConfigXmlPath)
}

Write-Host '========================================================'
Write-Host '      mediastack-win V1 Portable One-Click Installer'
Write-Host '========================================================'
Write-Host ("InstallDir    : {0}" -f $InstallDir)
Write-Host ("MoviesDir     : {0}" -f $MoviesDir)
Write-Host ("TvDir         : {0}" -f $TvDir)
Write-Host ("UploadLimitKB : {0} KiB/s (ISP PCDN guard)" -f $UploadLimitKB)
Write-Host ("TvProfile     : {0}" -f $TvProfile)
if ($ProxyUrl) { Write-Host ("ProxyUrl      : {0}" -f $ProxyUrl) }

$ResolvedQbPort = Get-FreePort -PreferredPort $QbPort
if ($ResolvedQbPort -ne $QbPort) {
    Write-Host ("[Info] Port {0} is in use; switching qBittorrent WebUI to {1}" -f $QbPort, $ResolvedQbPort) -ForegroundColor Yellow
}

try {
    New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

    Write-Step '1/6 Creating single-folder portable directory layout'
    $dirs = @(
        $InstallDir,
        (Join-Path $InstallDir 'apps\qbittorrent\profile\qBittorrent\config'),
        (Join-Path $InstallDir 'apps\prowlarr'),
        (Join-Path $InstallDir 'apps\radarr'),
        (Join-Path $InstallDir 'apps\sonarr'),
        (Join-Path $InstallDir 'apps\bazarr\python'),
        (Join-Path $InstallDir 'config\prowlarr'),
        (Join-Path $InstallDir 'config\radarr'),
        (Join-Path $InstallDir 'config\sonarr'),
        (Join-Path $InstallDir 'config\bazarr'),
        (Join-Path $InstallDir 'downloads\incomplete'),
        (Join-Path $InstallDir 'downloads\movies'),
        (Join-Path $InstallDir 'downloads\tv'),
        (Join-Path $InstallDir 'scripts'),
        $MoviesDir,
        $TvDir
    )
    foreach ($d in $dirs) {
        New-Item -ItemType Directory -Path $d -Force | Out-Null
    }

    Write-Step '2/6 Copying control scripts, tray app, dashboard & metadata'
    foreach ($file in @('start-stack.ps1', 'stop-stack.ps1', 'MediaStackTray.ps1', 'LaunchTray.vbs', 'uninstall-stack.ps1')) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $file) -Destination (Join-Path $InstallDir "scripts\$file") -Force
    }
    $dashSrc = Join-Path $TemplatesDir 'dashboard.html'
    if (Test-Path -LiteralPath $dashSrc) {
        $dashContent = Get-Content -LiteralPath $dashSrc -Raw -Encoding UTF8
        $dashContent = $dashContent -replace '8088', ([string]$ResolvedQbPort)
        [System.IO.File]::WriteAllText((Join-Path $InstallDir 'dashboard.html'), $dashContent, [System.Text.UTF8Encoding]::new($false))
    }

    $metaObj = @{
        version       = '1.0.0'
        installDir    = $InstallDir
        moviesDir     = $MoviesDir
        tvDir         = $TvDir
        tvProfile     = $TvProfile
        uploadLimitKB = $UploadLimitKB
        ports         = @{
            qbittorrent = $ResolvedQbPort
            prowlarr    = 9696
            radarr      = 7878
            sonarr      = 8989
            bazarr      = 6767
            plex        = 32400
        }
    }
    [System.IO.File]::WriteAllText((Join-Path $InstallDir 'mediastack.json'), ($metaObj | ConvertTo-Json -Depth 5), [System.Text.UTF8Encoding]::new($false))

    Write-Step '3/6 Downloading official Windows x64 portable packages'
    # Prowlarr
    $prowlarrExe = Join-Path $InstallDir 'apps\prowlarr\Prowlarr.Console.exe'
    if (-not (Test-Path -LiteralPath $prowlarrExe)) {
        $url = Get-GitHubLatestAssetUrl -Repo 'Prowlarr/Prowlarr' -NameRegex 'win-core-x64\.zip$'
        $zip = Join-Path $TempDir 'prowlarr.zip'
        Invoke-DownloadFile -Url $url -OutFile $zip
        $ext = Join-Path $TempDir 'ext_prowlarr'
        Expand-Archive -LiteralPath $zip -DestinationPath $ext -Force
        $inner = Get-ChildItem -LiteralPath $ext -Directory | Select-Object -First 1
        Copy-Item -Path (Join-Path $inner.FullName '*') -Destination (Join-Path $InstallDir 'apps\prowlarr') -Recurse -Force
    }

    # Radarr
    $radarrExe = Join-Path $InstallDir 'apps\radarr\Radarr.Console.exe'
    if (-not (Test-Path -LiteralPath $radarrExe)) {
        $url = Get-GitHubLatestAssetUrl -Repo 'Radarr/Radarr' -NameRegex 'win-core-x64\.zip$'
        $zip = Join-Path $TempDir 'radarr.zip'
        Invoke-DownloadFile -Url $url -OutFile $zip
        $ext = Join-Path $TempDir 'ext_radarr'
        Expand-Archive -LiteralPath $zip -DestinationPath $ext -Force
        $inner = Get-ChildItem -LiteralPath $ext -Directory | Select-Object -First 1
        Copy-Item -Path (Join-Path $inner.FullName '*') -Destination (Join-Path $InstallDir 'apps\radarr') -Recurse -Force
    }

    # Sonarr
    $sonarrExe = Join-Path $InstallDir 'apps\sonarr\Sonarr.Console.exe'
    if (-not (Test-Path -LiteralPath $sonarrExe)) {
        $zip = Join-Path $TempDir 'sonarr.zip'
        Invoke-DownloadFile -Url 'https://services.sonarr.tv/v1/download/main/latest?version=4&os=windows&arch=x64' -OutFile $zip
        $ext = Join-Path $TempDir 'ext_sonarr'
        Expand-Archive -LiteralPath $zip -DestinationPath $ext -Force
        $inner = Get-ChildItem -LiteralPath $ext -Directory | Select-Object -First 1
        Copy-Item -Path (Join-Path $inner.FullName '*') -Destination (Join-Path $InstallDir 'apps\sonarr') -Recurse -Force
    }

    # qBittorrent (extract official x64 installer into portable folder via 7zr so zero C:\ install occurs)
    $qbExe = Join-Path $InstallDir 'apps\qbittorrent\qbittorrent.exe'
    if (-not (Test-Path -LiteralPath $qbExe)) {
        $sevenZ = Join-Path $TempDir '7zr.exe'
        Invoke-DownloadFile -Url 'https://www.7-zip.org/a/7zr.exe' -OutFile $sevenZ
        $qbSetup = Join-Path $TempDir 'qbittorrent_x64_setup.exe'
        Invoke-DownloadFile -Url 'https://sourceforge.net/projects/qbittorrent/files/latest/download' -OutFile $qbSetup
        & $sevenZ x $qbSetup ("-o{0}" -f (Join-Path $InstallDir 'apps\qbittorrent')) -y | Out-Null
        Remove-Item -LiteralPath (Join-Path $InstallDir 'apps\qbittorrent\uninst.exe') -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath (Join-Path $InstallDir 'apps\qbittorrent\$PLUGINSDIR') -Recurse -Force -ErrorAction SilentlyContinue
    }

    # Bazarr + isolated standalone CPython 3.12 (zero global Python pollution)
    if (-not $SkipBazarr) {
        $bazarrPy = Join-Path $InstallDir 'apps\bazarr\bazarr.py'
        if (-not (Test-Path -LiteralPath $bazarrPy)) {
            $url = Get-GitHubLatestAssetUrl -Repo 'morpheus65535/bazarr' -NameRegex '^bazarr\.zip$'
            $zip = Join-Path $TempDir 'bazarr.zip'
            Invoke-DownloadFile -Url $url -OutFile $zip
            Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $InstallDir 'apps\bazarr') -Force
        }
        $pyExe = Join-Path $InstallDir 'apps\bazarr\python\python.exe'
        if (-not (Test-Path -LiteralPath $pyExe)) {
            $pyUrl = Get-GitHubLatestAssetUrl -Repo 'astral-sh/python-build-standalone' -NameRegex 'cpython-3\.12\.\d+\+\d+-x86_64-pc-windows-msvc-install_only_stripped\.tar\.gz$'
            $pyTar = Join-Path $TempDir 'cpython.tar.gz'
            Invoke-DownloadFile -Url $pyUrl -OutFile $pyTar
            & tar.exe -xzf $pyTar -C (Join-Path $InstallDir 'apps\bazarr')
            if ($LASTEXITCODE -ne 0) { throw 'Failed to extract standalone Python for Bazarr' }
            $reqTxt = Join-Path $InstallDir 'apps\bazarr\requirements.txt'
            if (Test-Path -LiteralPath $reqTxt) {
                & $pyExe -m pip install --no-cache-dir -r $reqTxt
            }
        }
    }

    Write-Step '4/6 Pre-configuring qBittorrent Portable Mode (TCP-only, physical NIC, PCDN upload lock)'
    $qbIniPath = Join-Path $InstallDir 'apps\qbittorrent\profile\qBittorrent\config\qBittorrent.ini'
    $qbTplPath = Join-Path $TemplatesDir 'qbittorrent.ini.template'
    $dlBaseSlash = (Join-Path $InstallDir 'downloads') -replace '\\', '/'
    $dlIncSlash  = (Join-Path $InstallDir 'downloads\incomplete') -replace '\\', '/'
    $iniContent = Get-Content -LiteralPath $qbTplPath -Raw -Encoding UTF8
    $iniContent = $iniContent.Replace('{{QB_PORT}}', [string]$ResolvedQbPort)
    $iniContent = $iniContent.Replace('{{UPLOAD_LIMIT_BYTES}}', [string]($UploadLimitKB * 1024))
    $iniContent = $iniContent.Replace('{{SAVE_PATH}}', $dlBaseSlash)
    $iniContent = $iniContent.Replace('{{TEMP_PATH}}', $dlIncSlash)
    [System.IO.File]::WriteAllText($qbIniPath, $iniContent, [System.Text.UTF8Encoding]::new($false))

    Write-Step '5/6 Starting stack and auto-wiring REST APIs (qBittorrent / Prowlarr / Radarr / Sonarr / Bazarr / Plex)'
    & (Join-Path $InstallDir 'scripts\start-stack.ps1') -Wait

    if (-not (Wait-LocalPort -Port $ResolvedQbPort -TimeoutSec 25)) { throw 'qBittorrent did not come online' }
    if (-not (Wait-LocalPort -Port 9696 -TimeoutSec 25))            { throw 'Prowlarr did not come online' }
    if (-not (Wait-LocalPort -Port 7878 -TimeoutSec 25))            { throw 'Radarr did not come online' }
    if (-not (Wait-LocalPort -Port 8989 -TimeoutSec 25))            { throw 'Sonarr did not come online' }

    # Detect physical NIC & enforce qBittorrent live preferences + categories
    $qbBase = "http://127.0.0.1:$ResolvedQbPort"
    $physNicName = Get-PrimaryPhysicalNicName
    $qbPrefsPayload = @{
        up_limit                 = $UploadLimitKB * 1024
        dl_limit                 = 0
        bittorrent_protocol      = 1
        limit_utp_rate           = $false
        limit_tcp_overhead       = $false
        max_connec               = 800
        max_connec_per_torrent   = 250
        max_ratio_enabled        = $true
        max_ratio                = 0.05
        max_seeding_time_enabled = $true
        max_seeding_time         = 1
        max_ratio_act            = 0
        save_path                = (Join-Path $InstallDir 'downloads')
        temp_path_enabled        = $true
        temp_path                = (Join-Path $InstallDir 'downloads\incomplete')
    }
    if ($physNicName) {
        try {
            $ifaces = Invoke-RestMethod -Uri "$qbBase/api/v2/app/networkInterfaceList" -Method Get
            $matchIface = $ifaces | Where-Object { $_.name -eq $physNicName } | Select-Object -First 1
            if ($matchIface) {
                $qbPrefsPayload.current_network_interface      = $matchIface.value
                $qbPrefsPayload.current_network_interface_name = $matchIface.name
                Write-Host ("[Net] Bound qBittorrent to physical NIC: {0} ({1})" -f $matchIface.name, $matchIface.value)
            }
        } catch {}
    }
    Invoke-RestMethod -Uri "$qbBase/api/v2/app/setPreferences" -Method Post -Body @{ json = ($qbPrefsPayload | ConvertTo-Json -Compress) } | Out-Null
    try { Invoke-RestMethod -Uri "$qbBase/api/v2/torrents/createCategory" -Method Post -Body @{ category = 'movies'; savePath = ((Join-Path $InstallDir 'downloads\movies') -replace '\\', '/') } | Out-Null } catch {}
    try { Invoke-RestMethod -Uri "$qbBase/api/v2/torrents/createCategory" -Method Post -Body @{ category = 'tv'; savePath = ((Join-Path $InstallDir 'downloads\tv') -replace '\\', '/') } | Out-Null } catch {}

    # Read API keys and configure External/Localhost auth + optional HTTP proxy
    $pk = Read-ServarrApiKey -ConfigXmlPath (Join-Path $InstallDir 'config\prowlarr\config.xml')
    $rk = Read-ServarrApiKey -ConfigXmlPath (Join-Path $InstallDir 'config\radarr\config.xml')
    $sk = Read-ServarrApiKey -ConfigXmlPath (Join-Path $InstallDir 'config\sonarr\config.xml')

    $proxyUriObj = if ($ProxyUrl) { [Uri]$ProxyUrl } else { $null }
    foreach ($svcMeta in @(
        @{ Name = 'Prowlarr'; Base = 'http://127.0.0.1:9696'; Ver = 'v1'; Key = $pk },
        @{ Name = 'Radarr';   Base = 'http://127.0.0.1:7878'; Ver = 'v3'; Key = $rk },
        @{ Name = 'Sonarr';   Base = 'http://127.0.0.1:8989'; Ver = 'v3'; Key = $sk }
    )) {
        $h = @{ 'X-Api-Key' = $svcMeta.Key }
        $cfg = Invoke-ApiJson -Method Get -Uri "$($svcMeta.Base)/api/$($svcMeta.Ver)/config/host" -Headers $h
        $cfg.authenticationMethod   = 'external'
        $cfg.authenticationRequired = 'disabledForLocalAddresses'
        $cfg.allowedHosts           = 'localhost,127.0.0.1'
        if ($proxyUriObj) {
            $cfg.proxyEnabled              = $true
            $cfg.proxyType                 = 'http'
            $cfg.proxyHostname             = $proxyUriObj.Host
            $cfg.proxyPort                 = $proxyUriObj.Port
            $cfg.proxyBypassFilter         = 'localhost,127.0.0.1,192.168.*'
            $cfg.proxyBypassLocalAddresses = $true
        }
        Invoke-ApiJson -Method Put -Uri "$($svcMeta.Base)/api/$($svcMeta.Ver)/config/host" -Headers $h -Body $cfg | Out-Null
    }

    # Radarr: Root folder, hardlinks, qBittorrent client, LG C5 Custom Formats
    $rh = @{ 'X-Api-Key' = $rk }
    $rRoots = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:7878/api/v3/rootfolder' -Headers $rh)
    if (-not ($rRoots | Where-Object { $_.path -ieq $MoviesDir })) {
        Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:7878/api/v3/rootfolder' -Headers $rh -Body @{ path = $MoviesDir } | Out-Null
    }
    $rMm = Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:7878/api/v3/config/mediamanagement' -Headers $rh
    $rMm.copyUsingHardlinks = $true
    Invoke-ApiJson -Method Put -Uri 'http://127.0.0.1:7878/api/v3/config/mediamanagement' -Headers $rh -Body $rMm | Out-Null

    $rClients = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:7878/api/v3/downloadclient' -Headers $rh)
    if (-not ($rClients | Where-Object { $_.name -eq 'qBittorrent' })) {
        $qbSchema = (Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:7878/api/v3/downloadclient/schema' -Headers $rh) | Where-Object { $_.implementation -eq 'QBittorrent' } | Select-Object -First 1
        $qbSchema.name = 'qBittorrent'
        $qbSchema.enable = $true
        foreach ($f in $qbSchema.fields) {
            if ($f.name -eq 'host')          { $f.value = '127.0.0.1' }
            if ($f.name -eq 'port')          { $f.value = $ResolvedQbPort }
            if ($f.name -eq 'movieCategory') { $f.value = 'movies' }
        }
        Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:7878/api/v3/downloadclient' -Headers $rh -Body $qbSchema | Out-Null
    }

    if ($TvProfile -eq 'lg-c5') {
        $cfFile = Join-Path $TemplatesDir 'custom-formats-lg-c5.json'
        if (Test-Path -LiteralPath $cfFile) {
            $cfDefs = Get-Content -LiteralPath $cfFile -Raw -Encoding UTF8 | ConvertFrom-Json
            $existingCfs = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:7878/api/v3/customformat' -Headers $rh)
            foreach ($cf in $cfDefs.customFormats) {
                if (-not ($existingCfs | Where-Object { $_.name -eq $cf.name })) {
                    Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:7878/api/v3/customformat' -Headers $rh -Body $cf | Out-Null
                }
            }
        }
    }

    # Sonarr: Root folder, hardlinks, qBittorrent client
    $sh = @{ 'X-Api-Key' = $sk }
    $sRoots = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:8989/api/v3/rootfolder' -Headers $sh)
    if (-not ($sRoots | Where-Object { $_.path -ieq $TvDir })) {
        Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:8989/api/v3/rootfolder' -Headers $sh -Body @{ path = $TvDir } | Out-Null
    }
    $sMm = Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:8989/api/v3/config/mediamanagement' -Headers $sh
    $sMm.copyUsingHardlinks = $true
    Invoke-ApiJson -Method Put -Uri 'http://127.0.0.1:8989/api/v3/config/mediamanagement' -Headers $sh -Body $sMm | Out-Null

    $sClients = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:8989/api/v3/downloadclient' -Headers $sh)
    if (-not ($sClients | Where-Object { $_.name -eq 'qBittorrent' })) {
        $qbSchemaS = (Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:8989/api/v3/downloadclient/schema' -Headers $sh) | Where-Object { $_.implementation -eq 'QBittorrent' } | Select-Object -First 1
        $qbSchemaS.name = 'qBittorrent'
        $qbSchemaS.enable = $true
        foreach ($f in $qbSchemaS.fields) {
            if ($f.name -eq 'host')       { $f.value = '127.0.0.1' }
            if ($f.name -eq 'port')       { $f.value = $ResolvedQbPort }
            if ($f.name -eq 'tvCategory') { $f.value = 'tv' }
        }
        Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:8989/api/v3/downloadclient' -Headers $sh -Body $qbSchemaS | Out-Null
    }

    # Prowlarr: Sync to Radarr & Sonarr (no hardcoded indexers!)
    $ph = @{ 'X-Api-Key' = $pk }
    $pApps = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:9696/api/v1/applications' -Headers $ph)
    $appSchemas = @(Invoke-ApiJson -Method Get -Uri 'http://127.0.0.1:9696/api/v1/applications/schema' -Headers $ph)
    foreach ($target in @(
        @{ Impl = 'Radarr'; Name = 'Radarr'; Base = 'http://127.0.0.1:7878'; Key = $rk },
        @{ Impl = 'Sonarr'; Name = 'Sonarr'; Base = 'http://127.0.0.1:8989'; Key = $sk }
    )) {
        if (-not ($pApps | Where-Object { $_.name -eq $target.Name })) {
            $sch = $appSchemas | Where-Object { $_.implementation -eq $target.Impl } | Select-Object -First 1
            $sch.name = $target.Name
            $sch.syncLevel = 'fullSync'
            foreach ($f in $sch.fields) {
                if ($f.name -eq 'prowlarrUrl') { $f.value = 'http://127.0.0.1:9696' }
                if ($f.name -eq 'baseUrl')     { $f.value = $target.Base }
                if ($f.name -eq 'apiKey')      { $f.value = $target.Key }
            }
            Invoke-ApiJson -Method Post -Uri 'http://127.0.0.1:9696/api/v1/applications' -Headers $ph -Body $sch | Out-Null
        }
    }

    Write-Step '6/6 Enabling silent System Tray & Autostart'
    $launchVbs = Join-Path $InstallDir 'scripts\LaunchTray.vbs'
    if (-not $DisableAutoStart) {
        $runPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
        if (-not (Test-Path -LiteralPath $runPath)) { New-Item -Path $runPath -Force | Out-Null }
        Set-ItemProperty -LiteralPath $runPath -Name 'MediaStackTray' -Value ('wscript.exe "{0}"' -f $launchVbs) -Type String
    }
    Start-Process -FilePath 'wscript.exe' -ArgumentList ('"{0}"' -f $launchVbs)

    Write-Host ''
    Write-Host '========================================================' -ForegroundColor Green
    Write-Host '  MediaStack V1 installation complete!' -ForegroundColor Green
    Write-Host ("  Control Hub : {0}" -f (Join-Path $InstallDir 'dashboard.html'))
    Write-Host ("  qBittorrent : http://127.0.0.1:{0} (Upload cap: {1} KiB/s)" -f $ResolvedQbPort, $UploadLimitKB)
    Write-Host '  Prowlarr    : http://127.0.0.1:9696 (Add your own indexers in UI)'
    Write-Host '  Radarr      : http://127.0.0.1:7878'
    Write-Host '  Sonarr      : http://127.0.0.1:8989'
    if (-not $SkipBazarr) { Write-Host '  Bazarr      : http://127.0.0.1:6767' }
    Write-Host '========================================================' -ForegroundColor Green
} finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
