[CmdletBinding()]
param(
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

$BaseDir  = Split-Path -Parent $PSScriptRoot
$AppsRoot = (Join-Path $BaseDir 'apps').TrimEnd('\') + '\'

function Write-Info {
    param([string]$Message)
    if (-not $Quiet) {
        Write-Host $Message
    }
}

function Get-MediaStackProcesses {
    $allProcs = @(Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue)
    $matched = @()

    foreach ($proc in $allProcs) {
        if ($proc.ExecutablePath -and $proc.ExecutablePath.StartsWith($AppsRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
            $matched += $proc
        }
    }

    return ,$matched
}

Write-Info ("=== 停止 MediaStack 全部服务 ({0}) ===" -f $BaseDir)

$targets = Get-MediaStackProcesses
if ($targets.Count -eq 0) {
    Write-Info '当前没有运行中的 MediaStack 服务进程。'
    exit 0
}

# Step 1: Attempt graceful close for qBittorrent so resume data/config flushes cleanly
$qbTargets = @($targets | Where-Object { $_.Name -ieq 'qbittorrent.exe' })
foreach ($qb in $qbTargets) {
    try {
        $netProc = Get-Process -Id $qb.ProcessId -ErrorAction SilentlyContinue
        if ($netProc) {
            $closed = $netProc.CloseMainWindow()
            if ($closed) {
                Write-Info ("[优雅关闭] qBittorrent (PID {0})" -f $qb.ProcessId)
                [void]$netProc.WaitForExit(2500)
            }
            $netProc.Dispose()
        }
    } catch {
        # Forced cleanup will handle if still running
    }
}

# Step 2: Stop remaining MediaStack processes (parents first so Bazarr wrapper does not respawn child)
$maxPasses = 4
for ($pass = 1; $pass -le $maxPasses; $pass++) {
    $remaining = Get-MediaStackProcesses
    if ($remaining.Count -eq 0) {
        break
    }

    $parentIds = New-Object 'System.Collections.Generic.HashSet[int]'
    foreach ($p in $remaining) {
        [void]$parentIds.Add([int]$p.ParentProcessId)
    }

    $ordered = $remaining | Sort-Object -Property @(
        @{ Expression = { if ($parentIds.Contains([int]$_.ProcessId)) { 0 } else { 1 } }; Ascending = $true },
        @{ Expression = { if ($_.CommandLine -and $_.CommandLine -match 'bazarr\.py') { 0 } else { 1 } }; Ascending = $true },
        @{ Expression = { $_.ProcessId }; Ascending = $true }
    )

    foreach ($proc in $ordered) {
        try {
            Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue
            Write-Info ("[已停止] {0} (PID {1})" -f $proc.Name, $proc.ProcessId)
        } catch {
            # Process may have already exited
        }
    }

    Start-Sleep -Milliseconds 400
}

$leftover = Get-MediaStackProcesses
if ($leftover.Count -eq 0) {
    Write-Info '所有 MediaStack 服务已完全停止（Plex 及其他系统程序未受影响）。'
} else {
    Write-Info ("[警告] 仍有 {0} 个进程未能结束:" -f $leftover.Count)
    foreach ($p in $leftover) {
        Write-Info ("  - {0} (PID {1}): {2}" -f $p.Name, $p.ProcessId, $p.ExecutablePath)
    }
}
