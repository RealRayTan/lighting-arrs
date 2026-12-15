[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path -Parent $PSScriptRoot
$Failures = New-Object 'System.Collections.Generic.List[string]'

function Add-Failure {
    param([string]$Message)
    Write-Host ("[FAIL] {0}" -f $Message) -ForegroundColor Red
    [void]$Failures.Add($Message)
}

function Write-Pass {
    param([string]$Message)
    Write-Host ("[PASS] {0}" -f $Message) -ForegroundColor Green
}

Write-Host '=== mediastack-win Repository Validation ===' -ForegroundColor Cyan

# 1. PowerShell AST syntax & UTF-8 BOM check (Windows PowerShell 5.1 compatibility)
$psFiles = Get-ChildItem -LiteralPath $RepoRoot -Recurse -Filter '*.ps1' -File | Where-Object { $_.FullName -notmatch '\\\.git\\' }
if ($psFiles.Count -eq 0) {
    Add-Failure 'No .ps1 files found in repository.'
}
foreach ($file in $psFiles) {
    $tokens = $null
    $parseErrors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$parseErrors)
    if ($parseErrors -and $parseErrors.Count -gt 0) {
        foreach ($err in $parseErrors) {
            Add-Failure ("PS parse error in {0}:{1} - {2}" -f $file.Name, $err.Extent.StartLineNumber, $err.Message)
        }
    } else {
        Write-Pass ("PS AST valid: {0}" -f $file.Name)
    }

    $bytes = [System.IO.File]::ReadAllBytes($file.FullName)
    $hasBom = ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF)
    if (-not $hasBom) {
        Add-Failure ("Missing UTF-8 BOM (required for Windows PowerShell 5.1): {0}" -f $file.FullName)
    } else {
        Write-Pass ("UTF-8 BOM present: {0}" -f $file.Name)
    }
}

# 2. JSON template check
$jsonFiles = Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'templates') -Filter '*.json' -File
foreach ($jf in $jsonFiles) {
    try {
        $null = Get-Content -LiteralPath $jf.FullName -Raw -Encoding UTF8 | ConvertFrom-Json
        Write-Pass ("JSON valid: {0}" -f $jf.Name)
    } catch {
        Add-Failure ("Invalid JSON in {0}: {1}" -f $jf.Name, $_.Exception.Message)
    }
}

# 3. Dashboard HTML offline-only & inline JS check
$dashPath = Join-Path $RepoRoot 'templates\dashboard.html'
if (-not (Test-Path -LiteralPath $dashPath)) {
    Add-Failure 'templates/dashboard.html is missing.'
} else {
    $html = Get-Content -LiteralPath $dashPath -Raw -Encoding UTF8
    if ($html -match '(src|href)\s*=\s*["'']https?://') {
        Add-Failure 'templates/dashboard.html references an external HTTP(S) resource; it must remain 100% offline.'
    } else {
        Write-Pass 'templates/dashboard.html has zero external CDN dependencies.'
    }

    if ($html -match '(?s)<script>(.*?)</script>') {
        $jsCode = $Matches[1]
        $nodeCmd = Get-Command node -ErrorAction SilentlyContinue
        if ($nodeCmd) {
            $tmpJs = Join-Path $env:TEMP ('validate_dash_' + [Guid]::NewGuid().ToString('N').Substring(0, 8) + '.js')
            try {
                [System.IO.File]::WriteAllText($tmpJs, $jsCode, [System.Text.UTF8Encoding]::new($false))
                & $nodeCmd.Source --check $tmpJs
                if ($LASTEXITCODE -ne 0) {
                    Add-Failure 'Inline JavaScript syntax error in templates/dashboard.html.'
                } else {
                    Write-Pass 'Inline JavaScript syntax valid (node --check).'
                }
            } finally {
                Remove-Item -LiteralPath $tmpJs -Force -ErrorAction SilentlyContinue
            }
        } else {
            Write-Host '[INFO] node not found; skipped JS syntax check.' -ForegroundColor Yellow
        }
    } else {
        Add-Failure 'Could not locate inline <script> block in templates/dashboard.html.'
    }
}

# 4. Secret, personal path, and compliance leak scan
$forbiddenPatterns = @(
    @{ Name = 'Hardcoded Windows user profile path'; Regex = 'C:\\Users\\[^\\\s''"`]+\\' },
    @{ Name = 'GitHub Personal Access Token';        Regex = '\b(ghp_|gho_|ghu_|ghs_|github_pat_)[A-Za-z0-9_]{20,}\b' },
    @{ Name = 'Plex Online Token';                   Regex = 'PlexOnlineToken\s*[:=]\s*[''"]?[A-Za-z0-9_-]{10,}' },
    @{ Name = 'Hardcoded Servarr API key';           Regex = '<ApiKey>[a-fA-F0-9]{24,}</ApiKey>' },
    @{ Name = 'Hardcoded Chinese local library path'; Regex = '[A-Z]:\\(电影|电视剧)\\' },
    @{ Name = 'Anti-bot bypass reference';           Regex = '\b(FlareSolverr|Byparr)\b' }
)

$textFiles = Get-ChildItem -LiteralPath $RepoRoot -Recurse -File | Where-Object {
    $_.FullName -notmatch '\\\.git\\' -and
    $_.FullName -ne $PSCommandPath -and
    $_.Extension -in @('.ps1', '.vbs', '.html', '.json', '.md', '.yaml', '.yml', '.template', '.gitignore', '')
}

$leakCount = 0
foreach ($tf in $textFiles) {
    $content = Get-Content -LiteralPath $tf.FullName -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
    if ([string]::IsNullOrEmpty($content)) { continue }
    foreach ($rule in $forbiddenPatterns) {
        if ($content -match $rule.Regex) {
            $leakCount++
            Add-Failure ("Security/Sanitization check failed ({0}) in {1}" -f $rule.Name, $tf.FullName)
        }
    }
}
if ($leakCount -eq 0) {
    Write-Pass ("Secret & sanitization scan clean across {0} files." -f $textFiles.Count)
}

Write-Host ''
if ($Failures.Count -gt 0) {
    Write-Host ("Validation FAILED with {0} issue(s)." -f $Failures.Count) -ForegroundColor Red
    exit 1
}

Write-Host 'All repository validation checks PASSED.' -ForegroundColor Green
exit 0
