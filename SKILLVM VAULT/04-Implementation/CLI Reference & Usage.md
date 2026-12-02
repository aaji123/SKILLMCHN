---
title: CLI Reference & Usage
tags: [implementation, cli]
status: active-m4
---

# CLI Reference & Usage

## Implemented Commands (Milestones 1–4)

```powershell
skillmchn --version
skillmchn validate <skill_dir> [--json]
skillmchn inspect  <skill_dir> [--json]
skillmchn run      <skill_dir> [--input KEY=VAL]... [--input-file FILE] [--allow-read DIR]... [--allow-write DIR]... [--state-dir DIR] [--json]
skillmchn resume   <run_id> [--response FILE|-] [--state-dir DIR] [--json]
skillmchn status   <run_id> [--state-dir DIR] [--json]
skillmchn cancel   <run_id> [--state-dir DIR] [--json]
```

### Exit Codes
- `0`: Valid / completed (`run` / `resume` with `--json` emit `skillmchn/receipt/v1`; `status --json` emits `skillmchn/status/v1`).
- `1`: Execution error, contract failed, limit exceeded, `commit_rolled_back`, `commit_failed`, `lock_contention`, or `approval_rejected` (`run`/`resume --json` emit the `skillmchn/receipt/v1` failure receipt when execution started).
- `2`: Paused at `agent` step (`WAITING_FOR_AGENT`, emits `HandoffRequest` `skillmchn/handoff/v1`).
- `3`: Paused at `approval` step (`WAITING_FOR_APPROVAL`, emits `ApprovalRequest` `skillmchn/handoff/v1`).
- `4`: Validation, YAML parse, type check, schema, fingerprint/staged-digest mismatch, state error, unsupported milestone op, or CLI usage error.
- `5`: Capability or path policy violation (e.g., missing `--allow-read`/`--allow-write`, path traversal, ADS, NTFS junction escape, reserved `.skillmchn*` target).
- `6`: Execution cleanly cancelled via `skillmchn cancel` (`status: "cancelled"`).

## Examples
```powershell
cargo run -- validate ./examples/image-optimizer --json
cargo run -- inspect ./examples/hello-checksum --json
cargo run -- run ./examples/dir-inventory --input directory=./my_docs --allow-read ./my_docs --json
cargo run -- run ./examples/hello-checksum --input file=./my_docs/a.txt --input out_file=./out/checksum.txt --allow-read ./my_docs --allow-write ./out --json
cargo run -- status run_01J... --json
cargo run -- resume run_01J... --response ./handoff-response.json --json
cargo run -- cancel run_01J... --json
```

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- [[Module Reference (Milestone 4)]]
- [[Development Automation & Scripts]]
- Canonical reference: `../SPECIFICATION.md`
