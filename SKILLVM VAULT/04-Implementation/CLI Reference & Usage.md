---
title: CLI Reference & Usage
tags: [implementation, cli]
status: active-m3
---

# CLI Reference & Usage

## Implemented Commands (Milestones 1–3)

```powershell
skillmchn --version
skillmchn validate <skill_dir> [--json]
skillmchn inspect  <skill_dir> [--json]
skillmchn run      <skill_dir> [--input KEY=VAL]... [--input-file FILE] [--allow-read DIR]... [--allow-write DIR]... [--json]
```

### Exit Codes
- `0`: Valid / completed (with `--json` emitting `skillmchn/receipt/v1` on `run`).
- `1`: Execution error, contract failed (`preconditions`, `assert`, step `assertions`, `postconditions`), limit exceeded, `commit_rolled_back`, or `commit_failed` (`run --json` emits the full `skillmchn/receipt/v1` failure receipt).
- `4`: Validation, YAML parse, type check, schema, unsupported milestone op, or CLI usage error.
- `5`: Capability or path policy violation (e.g., missing `--allow-read`/`--allow-write`, path traversal, ADS, NTFS junction escape, reserved `.skillmchn*` target).

## Planned Commands (Milestone 4)
- `skillmchn run` pauses for `agent` / `approval` steps (`exit 2` / `3`)
- `skillmchn resume <run_id> --response <file|-> ...`
- `skillmchn status <run_id>`
- `skillmchn cancel <run_id>` (exit `6`)

## Examples
```powershell
cargo run -- validate ./examples/image-optimizer --json
cargo run -- inspect ./examples/hello-checksum --json
cargo run -- run ./examples/dir-inventory --input directory=./my_docs --allow-read ./my_docs --json
cargo run -- run ./examples/hello-checksum --input file=./my_docs/a.txt --input out_file=./out/checksum.txt --allow-read ./my_docs --allow-write ./out --json
```

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- [[Development Automation & Scripts]]
- Canonical reference: `../SPECIFICATION.md`
