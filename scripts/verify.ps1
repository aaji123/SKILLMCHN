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

    # Milestone 2, 3 & 4 CLI `run`, `status`, `resume`, and `cancel` smoke tests
    $smokeDir = Join-Path ([System.IO.Path]::GetTempPath()) ("skillmchn_smoke_" + [System.Guid]::NewGuid().ToString('N'))
    $stateDir = Join-Path $smokeDir 'state'
    New-Item -ItemType Directory -Path $smokeDir -Force | Out-Null
    try {
        Set-Content -LiteralPath (Join-Path $smokeDir 'sample.txt') -Value 'smoke' -NoNewline
        $invPath = Join-Path $RepoRoot 'examples\dir-inventory'
        $runJson = (& $BinPath run $invPath --input "directory=$smokeDir" --allow-read $smokeDir --state-dir $stateDir --json) | Out-String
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

        & $BinPath run $invPath --input "directory=$smokeDir" --state-dir $stateDir --json | Out-Null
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

        $helloJson = (& $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --allow-write $outDir --state-dir $stateDir --json) | Out-String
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

        $collideJson = (& $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --allow-write $outDir --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 1) {
            Write-Error "Expected exit code 1 on create-only collision, got $LASTEXITCODE"
            exit $LASTEXITCODE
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

        & $BinPath run $helloPath --input "file=$sampleFile" --input "out_file=$checksumOut" --allow-read $smokeDir --state-dir $stateDir --json | Out-Null
        if ($LASTEXITCODE -ne 5) {
            Write-Error "Expected exit code 5 when --allow-write omitted, got $LASTEXITCODE"
            exit 1
        }
        Write-Host '  CLI capability denial OK: exit code 5 without --allow-write'

        # Milestone 4 durable pause -> status -> invalid resume -> valid resume -> cancel smoke cycle
        $m4Skill = Join-Path $smokeDir 'm4-smoke'
        $m4Ws = Join-Path $smokeDir 'm4_ws'
        New-Item -ItemType Directory -Path $m4Skill -Force | Out-Null
        New-Item -ItemType Directory -Path $m4Ws -Force | Out-Null
        Set-Content -LiteralPath (Join-Path $m4Skill 'SKILL.md') -Value "---`nname: m4-smoke`ndescription: M4 CLI smoke skill.`n---`n"
        $m4Yaml = @"
schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: stage_file
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "smoke_out.txt"] }
      content: "durable-m4"
  - id: gate
    approval:
      prompt: "Commit smoke_out.txt?"
      summary_inputs: { path: { ref: step.stage_file.path } }
outputs:
  out_path: { ref: step.stage_file.path }
"@
        Set-Content -LiteralPath (Join-Path $m4Skill 'skillmchn.yaml') -Value $m4Yaml

        $pauseJson = (& $BinPath run $m4Skill --input "dir=$m4Ws" --allow-read $m4Ws --allow-write $m4Ws --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 3) {
            Write-Error "Expected exit code 3 for M4 approval pause, got ${LASTEXITCODE}: $pauseJson"
            exit 1
        }
        $pauseObj = $pauseJson | ConvertFrom-Json
        $m4RunId = $pauseObj.run_id
        if ($pauseObj.kind -ne 'approval_request' -or (Test-Path -LiteralPath (Join-Path $m4Ws 'smoke_out.txt'))) {
            Write-Error 'M4 pause did not keep destination untouched during WAITING_FOR_APPROVAL'
            exit 1
        }

        $statusJson = (& $BinPath status $m4RunId --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 0) {
            Write-Error "CLI status failed with exit $LASTEXITCODE"
            exit 1
        }
        $statusObj = $statusJson | ConvertFrom-Json
        if ($statusObj.status -ne 'waiting_for_approval') {
            Write-Error "Expected waiting_for_approval status, got $($statusObj.status)"
            exit 1
        }

        $badRespPath = Join-Path $smokeDir 'bad_resp.json'
        $goodRespPath = Join-Path $smokeDir 'good_resp.json'
        @{ schema = 'skillmchn/handoff/v1'; run_id = $m4RunId; step_id = 'gate'; output = @{ approved = 'nope' } } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $badRespPath
        & $BinPath resume $m4RunId --response $badRespPath --state-dir $stateDir --json | Out-Null
        if ($LASTEXITCODE -ne 4) {
            Write-Error "Expected exit code 4 on invalid HandoffResponse, got $LASTEXITCODE"
            exit 1
        }

        @{ schema = 'skillmchn/handoff/v1'; run_id = $m4RunId; step_id = 'gate'; output = @{ approved = $true; comment = 'ok' } } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $goodRespPath
        $resumedJson = (& $BinPath resume $m4RunId --response $goodRespPath --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Expected exit code 0 on valid resume, got $LASTEXITCODE"
            exit 1
        }
        $resumedObj = $resumedJson | ConvertFrom-Json
        if ($resumedObj.status -ne 'completed' -or -not (Test-Path -LiteralPath (Join-Path $m4Ws 'smoke_out.txt') -PathType Leaf)) {
            Write-Error 'M4 resume did not complete and commit staged output'
            exit 1
        }
        Write-Host "  CLI durable pause/status/resume OK: run_id=$m4RunId"

        $m4Ws2 = Join-Path $smokeDir 'm4_ws2'
        New-Item -ItemType Directory -Path $m4Ws2 -Force | Out-Null
        $pause2Json = (& $BinPath run $m4Skill --input "dir=$m4Ws2" --allow-read $m4Ws2 --allow-write $m4Ws2 --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 3) {
            Write-Error "Expected exit code 3 for second pause before cancel, got $LASTEXITCODE"
            exit 1
        }
        $cancelId = ($pause2Json | ConvertFrom-Json).run_id
        $cancelJson = (& $BinPath cancel $cancelId --state-dir $stateDir --json) | Out-String
        if ($LASTEXITCODE -ne 6) {
            Write-Error "Expected exit code 6 from cancel, got $LASTEXITCODE"
            exit 1
        }
        $cancelObj = $cancelJson | ConvertFrom-Json
        if ($cancelObj.status -ne 'cancelled' -or (Test-Path -LiteralPath (Join-Path $m4Ws2 '.skillmchn-stage'))) {
            Write-Error 'CLI cancel did not clean staging and mark cancelled'
            exit 1
        }
        Write-Host "  CLI cancel OK: exit code 6, staging cleaned ($cancelId)"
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
