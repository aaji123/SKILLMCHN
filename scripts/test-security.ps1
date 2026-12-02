<#
.SYNOPSIS
    Runs security regression and path/YAML validation tests for SKILLVM.
.EXITCODES
    0 = All security tests passed
    1 = One or more tests failed
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    Write-Host '[1/2] Running unit tests in path_norm and manifest...' -ForegroundColor Cyan
    cargo test --offline --lib path_norm
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '[2/2] Running tests/security_regressions.rs...' -ForegroundColor Cyan
    cargo test --offline --test security_regressions
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host 'Security regression suite PASSED.' -ForegroundColor Green
    exit 0
}
finally {
    Pop-Location
}
