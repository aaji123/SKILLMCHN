<#
.SYNOPSIS
    One-command verification pipeline for SKILLVM Milestone 1.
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
        $BinPath = Join-Path $RepoRoot 'target\debug\skillvm.exe'
    } else {
        Write-Host '=== [4/6] Release build (cargo build --release) ===' -ForegroundColor Cyan
        cargo build --offline --release
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $BinPath = Join-Path $RepoRoot 'target\release\skillvm.exe'
    }

    Write-Host '=== [5/6] CLI smoke tests against examples/ ===' -ForegroundColor Cyan
    if (-not (Test-Path -LiteralPath $BinPath -PathType Leaf)) {
        Write-Error "Built binary not found at $BinPath"
        exit 1
    }

    $verOut = & $BinPath --version
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "  Binary version: $verOut"

    foreach ($ex in @('examples\hello-checksum', 'examples\image-optimizer')) {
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

    Write-Host '=== [6/6] Documentation & Obsidian vault audit ===' -ForegroundColor Cyan
    powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-docs.ps1')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host 'ALL VERIFICATION STAGES PASSED.' -ForegroundColor Green
    exit 0
}
finally {
    Pop-Location
}
