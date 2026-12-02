<#
.SYNOPSIS
    One-command verification pipeline for SKILLMCHN.
.DESCRIPTION
    Runs formatting check, Clippy (-D warnings), unit + integration tests, release build,
    CLI smoke checks against examples/, and the documentation/Obsidian vault audit.
.PARAMETER SkipRelease
    Skip `cargo build --release` for faster inner-loop runs (CLI smoke uses debug binary).
.EXITCODES
    0 = Full verification pipeline passed
    Non-zero = Failed stage exit code
#>
param(
    [switch]$SkipRelease
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    Write-Host '=== [1/6] Formatting check (cargo fmt --check) ===' -ForegroundColor Cyan
    cargo fmt --check
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== [2/6] Clippy lint check (-D warnings) ===' -ForegroundColor Cyan
    cargo clippy --offline --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== [3/6] Full test suite (cargo test) ===' -ForegroundColor Cyan
    cargo test --offline
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if ($SkipRelease) {
        Write-Host '=== [4/6] Skipping release build (-SkipRelease); building debug binary ===' -ForegroundColor Yellow
        cargo build --offline
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $BinPath = Join-Path $RepoRoot 'target\debug\skillmchn.exe'
    } else {
        Write-Host '=== [4/6] Release build (cargo build --release) ===' -ForegroundColor Cyan
        cargo build --offline --release
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $BinPath = Join-Path $RepoRoot 'target\release\skillmchn.exe'
    }

    Write-Host '=== [5/6] CLI smoke tests against examples/ ===' -ForegroundColor Cyan
    if (-not (Test-Path -LiteralPath $BinPath -PathType Leaf)) {
        Write-Error "Built binary not found at $BinPath"
        exit 1
    }

    $verOut = & $BinPath --version
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "  Binary version: $verOut"

    foreach ($ex in @('examples\hello-checksum', 'examples\image-optimizer', 'examples\dir-inventory')) {
        $exPath = Join-Path $RepoRoot $ex
        $valJson = (& $BinPath validate $exPath --json) | Out-String
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $valObj = $valJson | ConvertFrom-Json
        if (-not $valObj.ok) {
            Write-Error "CLI validate --json returned ok=false for $ex"
            exit 1
        }

        $inspJson = (& $BinPath inspect $exPath --json) | Out-String
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $inspObj = $inspJson | ConvertFrom-Json
        if (-not $inspObj.ok) {
            Write-Error "CLI inspect --json returned ok=false for $ex"
            exit 1
        }
        Write-Host "  CLI validate & inspect OK: $ex ($($valObj.kind), $($valObj.step_count) steps)"
    }

    # Milestone 2 & 3 CLI `run` smoke tests (receipts, staged writes, collision, capability denial)
    $smokeDir = Join-Path ([System.IO.Path]::GetTempPath()) ("skillmchn_smoke_" + [System.Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $smokeDir -Force | Out-Null
    try {
        Set-Content -LiteralPath (Join-Path $smokeDir 'sample.txt') -Value 'smoke' -NoNewline
        $invPath = Join-Path $RepoRoot 'examples\dir-inventory'
        $runJson = (& $BinPath run $invPath --input "directory=$smokeDir" --allow-read $smokeDir --json) | Out-String
        if ($LASTEXITCODE -ne 0) {
            Write-Error "CLI run smoke test failed with exit $LASTEXITCODE"
            exit $LASTEXITCODE
        }
        $runObj = $runJson | ConvertFrom-Json
        if ($runObj.schema -ne 'skillmchn/receipt/v1' -or $runObj.status -ne 'completed' -or $runObj.operation_reported.outputs.file_count -ne 1) {
            Write-Error 'CLI run smoke test returned unexpected receipt output'
            exit 1
        }
        Write-Host "  CLI run OK: examples\dir-inventory (file_count=$($runObj.operation_reported.outputs.file_count))"

        & $BinPath run $invPath --input "directory=$smokeDir" --json | Out-Null
        if ($LASTEXITCODE -ne 5) {
            Write-Error "Expected exit code 5 when --allow-read omitted, got $LASTEXITCODE"
            exit 1
        }
        Write-Host '  CLI capability denial OK: exit code 5 without --allow-read'

        $outDir = Join-Path $smokeDir 'out'
        New-Item -ItemType Directory -Path $outDir -Force | Out-Null
        $sampleFile = Join-Path $smokeDir 'sample.txt'
        $checksumOut = Join-Path $outDir 'checksum.txt'
        $helloPath = Join-Path $RepoRoot 'examples\hello-checksum'

        $helloJson = (& $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --allow-write $outDir --json) | Out-String
        if ($LASTEXITCODE -ne 0) {
            Write-Error "CLI hello-checksum smoke test failed with exit $LASTEXITCODE"
            exit $LASTEXITCODE
        }
        $helloObj = $helloJson | ConvertFrom-Json
        if ($helloObj.schema -ne 'skillmchn/receipt/v1' -or $helloObj.status -ne 'completed' -or -not $helloObj.runtime_observed.staging.committed) {
            Write-Error 'CLI hello-checksum receipt missing expected fields'
            exit 1
        }
        if (-not (Test-Path -LiteralPath $checksumOut -PathType Leaf)) {
            Write-Error 'CLI hello-checksum did not create destination file'
            exit 1
        }
        if (Test-Path -LiteralPath (Join-Path $outDir '.skillmchn-stage')) {
            Write-Error 'CLI hello-checksum left .skillmchn-stage behind'
            exit 1
        }
        $firstHash = Get-Content -LiteralPath $checksumOut -Raw
        Write-Host "  CLI write receipt OK: examples\hello-checksum ($($helloObj.runtime_observed.files_written.Count) file committed)"

        $collideJson = (& $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --allow-write $outDir --json) | Out-String
        if ($LASTEXITCODE -ne 1) {
            Write-Error "Expected exit code 1 on create-only collision, got $LASTEXITCODE"
            exit 1
        }
        $collideObj = $collideJson | ConvertFrom-Json
        if ($collideObj.status -notin @('failed', 'rolled_back')) {
            Write-Error "Unexpected collision receipt status: $($collideObj.status)"
            exit 1
        }
        if ((Get-Content -LiteralPath $checksumOut -Raw) -ne $firstHash) {
            Write-Error 'Create-only collision modified existing checksum file'
            exit 1
        }
        Write-Host '  CLI create-only collision OK: exit code 1, existing file untouched'

        & $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --json | Out-Null
        if ($LASTEXITCODE -ne 5) {
            Write-Error "Expected exit code 5 when --allow-write omitted, got $LASTEXITCODE"
            exit 1
        }
        Write-Host '  CLI capability denial OK: exit code 5 without --allow-write'
    }
    finally {
        Remove-Item -LiteralPath $smokeDir -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host '=== [6/6] Documentation & Obsidian vault audit ===' -ForegroundColor Cyan
    powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-docs.ps1')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host 'ALL VERIFICATION STAGES PASSED.' -ForegroundColor Green
    exit 0
}
finally {
    Pop-Location
}
