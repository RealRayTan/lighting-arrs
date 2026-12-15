[CmdletBinding()]
param(
    [switch]$AutoStartServices
)

$ErrorActionPreference = 'Stop'

# Single-instance guard
$createdNew = $false
$mutex = New-Object System.Threading.Mutex($true, 'Global\MediaStackTrayMutex', [ref]$createdNew)
if (-not $createdNew) {
    if ($mutex) {
        $mutex.Dispose()
    }
    exit 0
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

if (-not ([System.Management.Automation.PSTypeName]'MediaStackNative.Win32Icon').Type) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

namespace MediaStackNative
{
    public static class Win32Icon
    {
        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool DestroyIcon(IntPtr hIcon);
    }
}
"@
}

$BaseDir       = Split-Path -Parent $PSScriptRoot
$ScriptsDir    = $PSScriptRoot
$StartScript   = Join-Path $ScriptsDir 'start-stack.ps1'
$StopScript    = Join-Path $ScriptsDir 'stop-stack.ps1'
$LaunchVbs     = Join-Path $ScriptsDir 'LaunchTray.vbs'
$MetaPath      = Join-Path $BaseDir 'mediastack.json'

$PortalHtml = Join-Path $BaseDir 'dashboard.html'
if (-not (Test-Path -LiteralPath $PortalHtml)) {
    $altPortal = Join-Path $BaseDir '控制台入口.html'
    if (Test-Path -LiteralPath $altPortal) {
        $PortalHtml = $altPortal
    }
}

$QbPort       = 8088
$ProwlarrPort = 9696
$RadarrPort   = 7878
$SonarrPort   = 8989
$BazarrPort   = 6767
$PlexPort     = 32400

if (Test-Path -LiteralPath $MetaPath) {
    try {
        $meta = Get-Content -LiteralPath $MetaPath -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($meta.ports) {
            if ($meta.ports.qbittorrent) { $QbPort       = [int]$meta.ports.qbittorrent }
            if ($meta.ports.prowlarr)    { $ProwlarrPort = [int]$meta.ports.prowlarr }
            if ($meta.ports.radarr)      { $RadarrPort   = [int]$meta.ports.radarr }
            if ($meta.ports.sonarr)      { $SonarrPort   = [int]$meta.ports.sonarr }
            if ($meta.ports.bazarr)      { $BazarrPort   = [int]$meta.ports.bazarr }
            if ($meta.ports.plex)        { $PlexPort     = [int]$meta.ports.plex }
        }
    } catch {
        # Fallback to defaults
    }
}

$RunRegPath    = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RunRegName    = 'MediaStackTray'
$RunRegValue   = ('wscript.exe "{0}"' -f $LaunchVbs)

$TrackedPorts  = @($QbPort, $ProwlarrPort, $RadarrPort, $SonarrPort, $BazarrPort)
$script:LastOpenTime = [DateTime]::MinValue
$script:CurrentState = ''
$script:IconHandles  = New-Object 'System.Collections.Generic.List[IntPtr]'

function New-TrayIcon {
    param(
        [string]$AccentHex,
        [string]$RingHex
    )

    $size = 32
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.Clear([System.Drawing.Color]::Transparent)

        $bgColor     = [System.Drawing.ColorTranslator]::FromHtml('#111827')
        $ringColor   = [System.Drawing.ColorTranslator]::FromHtml($RingHex)
        $accentColor = [System.Drawing.ColorTranslator]::FromHtml($AccentHex)
        $cutoutColor = [System.Drawing.ColorTranslator]::FromHtml('#0B0F19')
        $whiteColor  = [System.Drawing.Color]::FromArgb(245, 248, 252)

        $bgBrush = New-Object System.Drawing.SolidBrush($bgColor)
        $ringPen = New-Object System.Drawing.Pen($ringColor, 2.6)
        $g.FillEllipse($bgBrush, 2, 2, 26, 26)
        $g.DrawEllipse($ringPen, 2.5, 2.5, 25, 25)
        $bgBrush.Dispose()
        $ringPen.Dispose()

        $playBrush = New-Object System.Drawing.SolidBrush($whiteColor)
        $pts = [System.Drawing.PointF[]]@(
            (New-Object System.Drawing.PointF(11.5, 9.0)),
            (New-Object System.Drawing.PointF(11.5, 21.0)),
            (New-Object System.Drawing.PointF(21.5, 15.0))
        )
        $g.FillPolygon($playBrush, $pts)
        $playBrush.Dispose()

        $haloBrush = New-Object System.Drawing.SolidBrush($cutoutColor)
        $g.FillEllipse($haloBrush, 18.5, 18.5, 13.0, 13.0)
        $haloBrush.Dispose()

        $dotBrush = New-Object System.Drawing.SolidBrush($accentColor)
        $g.FillEllipse($dotBrush, 20.5, 20.5, 9.0, 9.0)
        $dotBrush.Dispose()
    } finally {
        $g.Dispose()
    }

    $hIcon = $bmp.GetHicon()
    $bmp.Dispose()
    $script:IconHandles.Add($hIcon)
    return [System.Drawing.Icon]::FromHandle($hIcon)
}

function Get-StackOnlineCount {
    $count = 0
    try {
        $listeners = [System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()
        $portSet = New-Object 'System.Collections.Generic.HashSet[int]'
        foreach ($ep in $listeners) {
            [void]$portSet.Add($ep.Port)
        }
        foreach ($p in $TrackedPorts) {
            if ($portSet.Contains($p)) {
                $count++
            }
        }
    } catch {
        $count = 0
    }
    return $count
}

function Invoke-HiddenPowerShell {
    param(
        [string]$Arguments,
        [switch]$WaitForExit
    )

    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = 'powershell.exe'
        $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden $Arguments"
        $psi.WorkingDirectory = $ScriptsDir
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden

        $proc = [System.Diagnostics.Process]::Start($psi)
        if ($proc) {
            if ($WaitForExit) {
                [void]$proc.WaitForExit(15000)
            }
            $proc.Dispose()
        }
    } catch {
        # Avoid crashing tray on background launch failure
    }
}

function Open-TargetUrl {
    param([string]$Target)
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $Target
        $psi.UseShellExecute = $true
        [void][System.Diagnostics.Process]::Start($psi)
    } catch {
        # Fallback ignored
    }
}

function Open-PortalDebounced {
    $now = [DateTime]::Now
    if (($now - $script:LastOpenTime).TotalMilliseconds -lt 1200) {
        return
    }
    $script:LastOpenTime = $now

    if (Test-Path -LiteralPath $PortalHtml) {
        Open-TargetUrl -Target $PortalHtml
    } else {
        Open-TargetUrl -Target $BaseDir
    }
}

function Test-AutoStartEnabled {
    try {
        if (-not (Test-Path -LiteralPath $RunRegPath)) {
            return $false
        }
        $prop = Get-ItemProperty -LiteralPath $RunRegPath -Name $RunRegName -ErrorAction SilentlyContinue
        if ($null -eq $prop) {
            return $false
        }
        $val = [string]$prop.$RunRegName
        return ($val -like '*LaunchTray.vbs*')
    } catch {
        return $false
    }
}

function Set-AutoStartState {
    param([bool]$Enable)
    try {
        if (-not (Test-Path -LiteralPath $RunRegPath)) {
            New-Item -Path $RunRegPath -Force | Out-Null
        }
        if ($Enable) {
            Set-ItemProperty -LiteralPath $RunRegPath -Name $RunRegName -Value $RunRegValue -Type String
        } else {
            Remove-ItemProperty -LiteralPath $RunRegPath -Name $RunRegName -ErrorAction SilentlyContinue
        }
    } catch {
        # Registry write failed
    }
}

$iconGreen = $null
$iconAmber = $null
$iconGray  = $null
$notifyIcon = $null
$contextMenu = $null
$timer = $null
$quickTimer = $null

try {
    $iconGreen = New-TrayIcon -AccentHex '#22C55E' -RingHex '#16A34A'
    $iconAmber = New-TrayIcon -AccentHex '#F59E0B' -RingHex '#D97706'
    $iconGray  = New-TrayIcon -AccentHex '#64748B' -RingHex '#475569'

    $contextMenu = New-Object System.Windows.Forms.ContextMenuStrip

    $itemStatus = New-Object System.Windows.Forms.ToolStripMenuItem('MediaStack 状态: 检测中...')
    $itemStatus.Enabled = $false
    $itemStatus.Font = New-Object System.Drawing.Font($contextMenu.Font, [System.Drawing.FontStyle]::Bold)

    $itemPortal = New-Object System.Windows.Forms.ToolStripMenuItem('打开控制台总入口')
    $itemPortal.add_Click({
        Open-PortalDebounced
    })

    $itemStart = New-Object System.Windows.Forms.ToolStripMenuItem('▶ 启动全部服务')
    $itemStart.add_Click({
        if (Test-Path -LiteralPath $StartScript) {
            Invoke-HiddenPowerShell -Arguments ('-File "{0}" -Quiet' -f $StartScript)
            $notifyIcon.ShowBalloonTip(2500, 'MediaStack', '正在后台启动全部 5 个服务...', [System.Windows.Forms.ToolTipIcon]::Info)
            $quickTimer.Stop()
            $quickTimer.Start()
        }
    })

    $itemStop = New-Object System.Windows.Forms.ToolStripMenuItem('■ 停止全部服务')
    $itemStop.add_Click({
        if (Test-Path -LiteralPath $StopScript) {
            Invoke-HiddenPowerShell -Arguments ('-File "{0}" -Quiet' -f $StopScript)
            $notifyIcon.ShowBalloonTip(2500, 'MediaStack', '正在停止全部 5 个服务...', [System.Windows.Forms.ToolTipIcon]::Info)
            $quickTimer.Stop()
            $quickTimer.Start()
        }
    })

    $itemRestart = New-Object System.Windows.Forms.ToolStripMenuItem('↻ 重启全部服务')
    $itemRestart.add_Click({
        $restartCmd = "& '$StopScript' -Quiet; Start-Sleep -Seconds 1; & '$StartScript' -Quiet"
        Invoke-HiddenPowerShell -Arguments ('-Command "{0}"' -f $restartCmd)
        $notifyIcon.ShowBalloonTip(2500, 'MediaStack', '正在重启全部 5 个服务...', [System.Windows.Forms.ToolTipIcon]::Info)
        $quickTimer.Stop()
        $quickTimer.Start()
    })

    $subWebUI = New-Object System.Windows.Forms.ToolStripMenuItem('快捷打开 WebUI')
    $webLinks = @(
        @{ Title = ("Radarr 电影 ({0})" -f $RadarrPort);     Url = ("http://127.0.0.1:{0}" -f $RadarrPort) },
        @{ Title = ("Sonarr 剧集 ({0})" -f $SonarrPort);     Url = ("http://127.0.0.1:{0}" -f $SonarrPort) },
        @{ Title = ("Prowlarr 索引 ({0})" -f $ProwlarrPort); Url = ("http://127.0.0.1:{0}" -f $ProwlarrPort) },
        @{ Title = ("Bazarr 中文字幕 ({0})" -f $BazarrPort); Url = ("http://127.0.0.1:{0}" -f $BazarrPort) },
        @{ Title = ("qBittorrent 下载 ({0})" -f $QbPort);    Url = ("http://127.0.0.1:{0}" -f $QbPort) },
        @{ Title = ("Plex 本地影院 ({0})" -f $PlexPort);     Url = ("http://127.0.0.1:{0}/web" -f $PlexPort) }
    )
    foreach ($link in $webLinks) {
        $subItem = New-Object System.Windows.Forms.ToolStripMenuItem($link.Title)
        $subItem.Tag = $link.Url
        $subItem.add_Click({
            param($sender, $e)
            Open-TargetUrl -Target ([string]$sender.Tag)
        })
        [void]$subWebUI.DropDownItems.Add($subItem)
    }

    $itemAutoStart = New-Object System.Windows.Forms.ToolStripMenuItem('开机自动静默启动')
    $itemAutoStart.Checked = Test-AutoStartEnabled
    $itemAutoStart.add_Click({
        $newState = -not (Test-AutoStartEnabled)
        Set-AutoStartState -Enable $newState
        $actualState = Test-AutoStartEnabled
        $itemAutoStart.Checked = $actualState
        if ($actualState) {
            $notifyIcon.ShowBalloonTip(2000, 'MediaStack', '已开启开机自动静默启动', [System.Windows.Forms.ToolTipIcon]::Info)
        } else {
            $notifyIcon.ShowBalloonTip(2000, 'MediaStack', '已关闭开机自动静默启动', [System.Windows.Forms.ToolTipIcon]::Info)
        }
    })

    $itemOpenDir = New-Object System.Windows.Forms.ToolStripMenuItem('打开安装目录')
    $itemOpenDir.add_Click({
        Open-TargetUrl -Target $BaseDir
    })

    $itemExitStop = New-Object System.Windows.Forms.ToolStripMenuItem('退出托盘并停止服务')
    $itemExitStop.add_Click({
        if (Test-Path -LiteralPath $StopScript) {
            Invoke-HiddenPowerShell -Arguments ('-File "{0}" -Quiet' -f $StopScript) -WaitForExit
        }
        $notifyIcon.Visible = $false
        [System.Windows.Forms.Application]::ExitThread()
    })

    $itemExitOnly = New-Object System.Windows.Forms.ToolStripMenuItem('仅退出托盘（保持后台运行）')
    $itemExitOnly.add_Click({
        $notifyIcon.Visible = $false
        [System.Windows.Forms.Application]::ExitThread()
    })

    [void]$contextMenu.Items.Add($itemStatus)
    [void]$contextMenu.Items.Add($itemPortal)
    [void]$contextMenu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator))
    [void]$contextMenu.Items.Add($itemStart)
    [void]$contextMenu.Items.Add($itemStop)
    [void]$contextMenu.Items.Add($itemRestart)
    [void]$contextMenu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator))
    [void]$contextMenu.Items.Add($subWebUI)
    [void]$contextMenu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator))
    [void]$contextMenu.Items.Add($itemAutoStart)
    [void]$contextMenu.Items.Add($itemOpenDir)
    [void]$contextMenu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator))
    [void]$contextMenu.Items.Add($itemExitStop)
    [void]$contextMenu.Items.Add($itemExitOnly)

    $notifyIcon = New-Object System.Windows.Forms.NotifyIcon
    $notifyIcon.Icon = $iconGray
    $notifyIcon.Text = 'MediaStack: 检测中...'
    $notifyIcon.ContextMenuStrip = $contextMenu
    $notifyIcon.Visible = $true

    $updateStatus = {
        $online = Get-StackOnlineCount
        $total = $TrackedPorts.Count

        if ($online -ge $total) {
            $stateKey = 'green'
            $statusLabel = "MediaStack 状态: 运行中 ($online/$total)"
            $tipText = "MediaStack: 运行中 ($online/$total)"
            $targetIcon = $iconGreen
        } elseif ($online -gt 0) {
            $stateKey = 'amber'
            $statusLabel = "MediaStack 状态: 部分运行 ($online/$total)"
            $tipText = "MediaStack: 部分运行 ($online/$total)"
            $targetIcon = $iconAmber
        } else {
            $stateKey = 'gray'
            $statusLabel = "MediaStack 状态: 已停止 (0/$total)"
            $tipText = "MediaStack: 已停止 (0/$total)"
            $targetIcon = $iconGray
        }

        $itemStatus.Text = $statusLabel
        $notifyIcon.Text = $tipText
        if ($script:CurrentState -ne $stateKey) {
            $notifyIcon.Icon = $targetIcon
            $script:CurrentState = $stateKey
        }
    }

    $contextMenu.add_Opening({
        & $updateStatus
        $itemAutoStart.Checked = Test-AutoStartEnabled
    })

    $notifyIcon.add_MouseClick({
        param($sender, $e)
        if ($e.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
            Open-PortalDebounced
        }
    })

    $notifyIcon.add_DoubleClick({
        Open-PortalDebounced
    })

    $timer = New-Object System.Windows.Forms.Timer
    $timer.Interval = 5000
    $timer.add_Tick({
        & $updateStatus
    })
    $timer.Start()

    $quickTimer = New-Object System.Windows.Forms.Timer
    $quickTimer.Interval = 2000
    $quickTimer.add_Tick({
        $quickTimer.Stop()
        & $updateStatus
    })

    & $updateStatus

    if ($AutoStartServices -and (Test-Path -LiteralPath $StartScript)) {
        Invoke-HiddenPowerShell -Arguments ('-File "{0}" -Quiet' -f $StartScript)
        $quickTimer.Start()
    }

    $appContext = New-Object System.Windows.Forms.ApplicationContext
    [System.Windows.Forms.Application]::Run($appContext)
} finally {
    if ($timer) {
        $timer.Stop()
        $timer.Dispose()
    }
    if ($quickTimer) {
        $quickTimer.Stop()
        $quickTimer.Dispose()
    }
    if ($notifyIcon) {
        $notifyIcon.Visible = $false
        $notifyIcon.Dispose()
    }
    if ($contextMenu) {
        $contextMenu.Dispose()
    }
    if ($iconGreen) { $iconGreen.Dispose() }
    if ($iconAmber) { $iconAmber.Dispose() }
    if ($iconGray)  { $iconGray.Dispose() }
    foreach ($h in $script:IconHandles) {
        if ($h -ne [IntPtr]::Zero) {
            [void][MediaStackNative.Win32Icon]::DestroyIcon($h)
        }
    }
    if ($mutex) {
        try { $mutex.ReleaseMutex() } catch {}
        $mutex.Dispose()
    }
}
