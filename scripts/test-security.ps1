<#
.SYNOPSIS
    Runs security regression and path/YAML validation tests for SKILLMCHN.
.EXITCODES
    0 = All security tests passed
    1 = One or more tests failed
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    Write-Host '[1/4] Running unit tests in path_norm and manifest...' -ForegroundColor Cyan
    cargo test --offline --lib path_norm
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '[2/4] Running tests/security_regressions.rs...' -ForegroundColor Cyan
    cargo test --offline --test security_regressions
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '[3/4] Running Milestone 2 capability & junction tests...' -ForegroundColor Cyan
    cargo test --offline --test m2_engine_and_caps
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo test --offline --test windows_junction_probe -- --nocapture
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '[4/4] Running Milestone 3 staging, WAL, race, and receipt tests...' -ForegroundColor Cyan
    cargo test --offline --test m3_staging_wal_receipts
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host 'Security regression suite PASSED.' -ForegroundColor Green
    exit 0
}
finally {
    Pop-Location
}
