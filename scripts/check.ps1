# Fast repo verification script for hpm (Windows PowerShell).
# Usage:
#   pwsh -File scripts/check.ps1            # normal run (exit 0 pass, exit 1 fail)
#   pwsh -File scripts/check.ps1 -StopHook  # Claude Stop hook mode (exit 2 + stderr on fail, max 3 retries)

param(
    [switch]$StopHook
)

$ErrorActionPreference = "Continue"
$MaxRetries = 3
$SessionId = if ($env:CLAUDE_SESSION_ID) { $env:CLAUDE_SESSION_ID } else { "default" }
$CounterFile = Join-Path ([System.IO.Path]::GetTempPath()) "hpm-stop-check-$SessionId.count"

function Fail-OrCap([string]$Message) {
    if (-not $StopHook) {
        [Console]::Error.WriteLine($Message)
        exit 1
    }
    $count = 0
    if (Test-Path $CounterFile) {
        [int]::TryParse((Get-Content $CounterFile -Raw).Trim(), [ref]$count) | Out-Null
    }
    $count++
    Set-Content -Path $CounterFile -Value $count -NoNewline
    if ($count -ge $MaxRetries) {
        Remove-Item -Force -ErrorAction SilentlyContinue $CounterFile
        [Console]::Error.WriteLine("check.ps1: failed $count times; stopping retries:`n$Message")
        exit 0
    }
    [Console]::Error.WriteLine("check.ps1 failed (attempt $count/$MaxRetries). Fix before stopping:`n$Message")
    exit 2
}

$steps = @(
    @{ Label = "cargo clippy"; Exe = "cargo"; Args = @("clippy", "--workspace", "--all-targets", "--", "-D", "warnings") },
    @{ Label = "cargo test"; Exe = "cargo"; Args = @("test", "--workspace") }
)

foreach ($s in $steps) {
    $out = & $s.Exe @($s.Args) 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) {
        Fail-OrCap "[$($s.Label) failed]`n$out"
    }
}

Remove-Item -Force -ErrorAction SilentlyContinue $CounterFile
exit 0
