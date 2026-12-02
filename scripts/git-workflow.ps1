<#
.SYNOPSIS
    Git workflow helper and pre-push safety check for SKILLMCHN.
.DESCRIPTION
    Supports inspecting branch/remote status, validating no secrets or build artifacts are
    staged/unignored before committing, and verifying remote push synchronization.
.PARAMETER Action
    status | check | verify-push
.EXITCODES
    0 = Passed / synchronized
    1 = Safety violation or remote mismatch
#>
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('status', 'check', 'verify-push')]
    [string]$Action
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    $branch = (git rev-parse --abbrev-ref HEAD).Trim()
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    switch ($Action) {
        'status' {
            Write-Host "Branch: $branch" -ForegroundColor Cyan
            git remote -v
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            Write-Host '--- Working tree ---' -ForegroundColor Cyan
            git status --short
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $vaultCount = (git ls-files 'SKILLVM VAULT').Count
            Write-Host "Tracked Obsidian vault files: $vaultCount" -ForegroundColor Green
        }
        'check' {
            $failures = New-Object System.Collections.Generic.List[string]
            $trackedOrPending = git ls-files --cached --others --exclude-standard
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            foreach ($f in $trackedOrPending) {
                $norm = $f.Replace('\', '/')
                if ($norm -match '^target/' -or $norm -match '\.(exe|pdb)$') {
                    $failures.Add("Build artifact must not be tracked: $norm")
                }
                if ($norm -match '(^|/)\.env(\.|$)' -or $norm -match '\.(pem|key|pfx)$') {
                    $failures.Add("Potential secret/credential file must not be tracked: $norm")
                }
            }

            $vaultTracked = $trackedOrPending | Where-Object { $_ -like 'SKILLVM VAULT*' }
            if ($vaultTracked.Count -eq 0) {
                $failures.Add('SKILLVM VAULT has no tracked or stageable files')
            }

            if ($failures.Count -gt 0) {
                Write-Host 'Git safety check FAILED:' -ForegroundColor Red
                foreach ($fail in $failures) { Write-Host "  - $fail" -ForegroundColor Red }
                exit 1
            }
            Write-Host 'Git pre-commit safety check PASSED.' -ForegroundColor Green
        }
        'verify-push' {
            $localSha = (git rev-parse HEAD | Out-String).Trim()
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $remoteRaw = git ls-remote origin "refs/heads/$branch"
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $remoteLine = ($remoteRaw | Out-String).Trim()
            if ([string]::IsNullOrWhiteSpace($remoteLine)) {
                Write-Error "Remote branch refs/heads/$branch not found on origin"
                exit 1
            }
            $remoteSha = ($remoteLine -split '\s+')[0]
            if ($localSha -ne $remoteSha) {
                Write-Error "Local HEAD ($localSha) != origin/$branch ($remoteSha)"
                exit 1
            }
            Write-Host "Git push verified: origin/$branch == $localSha" -ForegroundColor Green
        }
    }
    exit 0
}
finally {
    Pop-Location
}
