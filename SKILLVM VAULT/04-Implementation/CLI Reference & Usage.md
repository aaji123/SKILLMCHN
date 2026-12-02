---
title: CLI Reference & Usage
tags: [implementation, cli]
status: partial-m1
---

# CLI Reference & Usage

## Implemented Commands (Milestones 1–2)

```powershell
skillvm --version
skillvm validate <skill_dir> [--json]
skillvm inspect  <skill_dir> [--json]
skillvm run      <skill_dir> [--input KEY=VAL]... [--input-file FILE] [--allow-read DIR]... [--allow-write DIR]... [--json]
```

### Exit Codes
- `0`: Valid / completed.
- `1`: Execution error, contract failed (`preconditions`, `assert`, step `assertions`, `postconditions`), or limit exceeded.
- `4`: Validation, YAML parse, type check, schema, unsupported milestone op, or CLI usage error.
- `5`: Capability or path policy violation (e.g., missing `--allow-read`, path traversal, ADS, NTFS junction escape).

## Planned Commands (Milestones 3–4)
- `skillvm run` support for `fs.write_text` / `.skillvm-stage` (`M3`) and `agent` / `approval` pauses (`M4`, exit `2` / `3`)
- `skillvm resume <run_id> --response <file|-> ...`
- `skillvm status <run_id>`
- `skillvm cancel <run_id>` (exit `6`)

## Examples
```powershell
cargo run -- validate ./examples/image-optimizer --json
cargo run -- inspect ./examples/hello-checksum --json
cargo run -- run ./examples/dir-inventory --input directory=./my_docs --allow-read ./my_docs --json
```

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Development Automation & Scripts]]
- Canonical reference: `../SPECIFICATION.md`
