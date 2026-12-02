<#
.SYNOPSIS
    Read-only documentation and Obsidian vault integrity audit for SKILLVM.
.DESCRIPTION
    Verifies required root documents, schema version consistency, Obsidian WikiLink
    resolution across all vault notes, and script registry consistency.
.EXITCODES
    0 = All documentation checks passed
    1 = Missing document, broken WikiLink, or registry mismatch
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
        # Strip inline code and fenced code blocks before extracting WikiLinks
        $stripped = [regex]::Replace($raw, '(?s)```.*?```', '')
        $stripped = [regex]::Replace($stripped, '`[^`]+`', '')
        foreach ($m in $WikiLinkRegex.Matches($stripped)) {
            $target = $m.Groups[1].Value.Split('|')[0].Split('#')[0].Trim()
            if ([string]::IsNullOrWhiteSpace($target)) { continue }
            $stemKey = ($target -replace '\.md$', '').ToLowerInvariant()
            # Also support folder-qualified links like 02-Architecture/System Architecture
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

# 4. Schema tag sanity check
foreach ($f in @('README.md', 'ARCHITECTURE.md', 'SPECIFICATION.md', 'ROADMAP.md')) {
    $content = Get-Content -LiteralPath (Join-Path $RepoRoot $f) -Raw -Encoding UTF8
    if ($content -notmatch 'skillvm/v1') {
        $Failures.Add("Expected schema tag 'skillvm/v1' not found in $f")
    }
}

if ($Failures.Count -gt 0) {
    Write-Host 'Documentation audit FAILED:' -ForegroundColor Red
    foreach ($fail in $Failures) {
        Write-Host "  - $fail" -ForegroundColor Red
    }
    exit 1
}

Write-Host 'Documentation & Obsidian vault audit PASSED.' -ForegroundColor Green
exit 0
