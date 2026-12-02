<#
.SYNOPSIS
    Read-only documentation, obsolete-name, and Obsidian vault integrity audit for SKILLMCHN.
.DESCRIPTION
    Verifies required root documents, schema version consistency (skillmchn/v1),
    absence of obsolete SKILLVM identifiers in code/tests/examples/active specs,
    Obsidian WikiLink resolution across all vault notes, and script registry consistency.
.EXITCODES
    0 = All documentation checks passed
    1 = Missing document, broken WikiLink, obsolete identifier leak, or registry mismatch
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$VaultRoot = Join-Path $RepoRoot 'SKILLVM VAULT'
$Failures = New-Object System.Collections.Generic.List[string]

# 1. Required root documents
$RequiredRootDocs = @(
    'README.md',
    'ARCHITECTURE.md',
    'SPECIFICATION.md',
    'ROADMAP.md',
    'RESEARCH.md',
    'PRE_IMPLEMENTATION_AUDIT.md',
    'IMPOSSIBLE.md'
)
foreach ($doc in $RequiredRootDocs) {
    $p = Join-Path $RepoRoot $doc
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) {
        $Failures.Add("Missing required root document: $doc")
    }
}

# 2. Obsidian vault & WikiLink validation
if (-not (Test-Path -LiteralPath (Join-Path $VaultRoot 'Home.md') -PathType Leaf)) {
    $Failures.Add('Missing Obsidian entry point: SKILLVM VAULT/Home.md')
} else {
    $VaultNotes = Get-ChildItem -LiteralPath $VaultRoot -Filter '*.md' -Recurse -File
    $NoteStems = @{}
    foreach ($note in $VaultNotes) {
        $stem = [System.IO.Path]::GetFileNameWithoutExtension($note.Name).ToLowerInvariant()
        $NoteStems[$stem] = $note.FullName
    }

    $WikiLinkRegex = [regex]'\[\[([^\]]+)\]\]'
    foreach ($note in $VaultNotes) {
        $raw = Get-Content -LiteralPath $note.FullName -Raw -Encoding UTF8
        $stripped = [regex]::Replace($raw, '(?s)```.*?```', '')
        $stripped = [regex]::Replace($stripped, '`[^`]+`', '')
        foreach ($m in $WikiLinkRegex.Matches($stripped)) {
            $target = $m.Groups[1].Value.Split('|')[0].Split('#')[0].Trim()
            if ([string]::IsNullOrWhiteSpace($target)) { continue }
            $stemKey = ($target -replace '\.md$', '').ToLowerInvariant()
            if ($stemKey.Contains('/')) {
                $stemKey = $stemKey.Split('/')[-1]
            }
            if (-not $NoteStems.ContainsKey($stemKey)) {
                $relNote = $note.FullName.Substring($RepoRoot.Length + 1)
                $Failures.Add("Broken WikiLink [[$($m.Groups[1].Value)]] in $relNote")
            }
        }
    }
}

# 3. Script registry consistency
$ScriptsDoc = Join-Path $VaultRoot '04-Implementation\Development Automation & Scripts.md'
if (-not (Test-Path -LiteralPath $ScriptsDoc -PathType Leaf)) {
    $Failures.Add('Missing vault script documentation: 04-Implementation/Development Automation & Scripts.md')
} else {
    $docText = Get-Content -LiteralPath $ScriptsDoc -Raw -Encoding UTF8
    $DiskScripts = Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'scripts') -Filter '*.ps1' -File
    foreach ($s in $DiskScripts) {
        if ($docText -notmatch [regex]::Escape("scripts/$($s.Name)")) {
            $Failures.Add("Script scripts/$($s.Name) is not documented in Development Automation & Scripts.md")
        }
    }
    foreach ($m in [regex]::Matches($docText, 'scripts/([A-Za-z0-9_-]+\.ps1)')) {
        $scriptPath = Join-Path $RepoRoot ("scripts\" + $m.Groups[1].Value)
        if (-not (Test-Path -LiteralPath $scriptPath -PathType Leaf)) {
            $Failures.Add("Documented script scripts/$($m.Groups[1].Value) does not exist on disk")
        }
    }
}

# 4. Schema tag sanity check (active docs and example manifests)
foreach ($f in @('README.md', 'ARCHITECTURE.md', 'SPECIFICATION.md', 'ROADMAP.md')) {
    $content = Get-Content -LiteralPath (Join-Path $RepoRoot $f) -Raw -Encoding UTF8
    if ($content -notmatch 'skillmchn/v1') {
        $Failures.Add("Expected schema tag 'skillmchn/v1' not found in $f")
    }
}
foreach ($exYaml in (Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'examples') -Filter 'skillmchn.yaml' -Recurse -File)) {
    $yContent = Get-Content -LiteralPath $exYaml.FullName -Raw -Encoding UTF8
    if ($yContent -notmatch 'schema:\s*skillmchn/v1') {
        $Failures.Add("Expected 'schema: skillmchn/v1' in $($exYaml.FullName)")
    }
}

# 5. Obsolete SKILLVM identifier guard (code, tests, examples, and active spec schemas)
$CodeFiles = @(Get-Item -LiteralPath (Join-Path $RepoRoot 'Cargo.toml'))
$CodeFiles += Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'src') -Recurse -File
$CodeFiles += Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'tests') -Recurse -File
$CodeFiles += Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'examples') -Recurse -File

foreach ($cf in $CodeFiles) {
    $txt = Get-Content -LiteralPath $cf.FullName -Raw -Encoding UTF8
    if ($txt -imatch 'skillvm') {
        $rel = $cf.FullName.Substring($RepoRoot.Length + 1)
        $Failures.Add("Obsolete 'skillvm' reference found in code/test/example file: $rel")
    }
}

$ActiveObsoletePatterns = @('skillvm/v1', 'skillvm/handoff/v1', 'skillvm/receipt/v1', '\bskillvm\.yaml\b', '\.skillvm-stage', '\.skillvm/')
foreach ($f in @('README.md', 'ARCHITECTURE.md', 'SPECIFICATION.md', 'ROADMAP.md')) {
    $content = Get-Content -LiteralPath (Join-Path $RepoRoot $f) -Raw -Encoding UTF8
    foreach ($pat in $ActiveObsoletePatterns) {
        if ($content -match $pat) {
            $Failures.Add("Obsolete active identifier ($pat) still present in $f")
        }
    }
}

if ($Failures.Count -gt 0) {
    Write-Host 'Documentation audit FAILED:' -ForegroundColor Red
    foreach ($fail in $Failures) {
        Write-Host "  - $fail" -ForegroundColor Red
    }
    exit 1
}

Write-Host 'Documentation, obsolete-name, & Obsidian vault audit PASSED.' -ForegroundColor Green
exit 0
