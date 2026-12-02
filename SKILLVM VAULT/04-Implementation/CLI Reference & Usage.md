---
title: CLI Reference & Usage
tags: [implementation, cli]
status: partial-m1
---

# CLI Reference & Usage

## Implemented Commands (Milestone 1)

```powershell
skillvm --version
skillvm validate <skill_dir> [--json]
skillvm inspect  <skill_dir> [--json]
```

### Exit Codes
- `0`: Valid / completed.
- `4`: Validation, YAML parse, type check, schema, or CLI usage error.
- `5`: Capability or path policy violation.

## Planned Commands (Milestones 2–4)
- `skillvm run <skill_dir> ...` (`0` completed, `1` rolled back/failed, `2` `WAITING_FOR_AGENT`, `3` `WAITING_FOR_APPROVAL`, `4` validation, `5` capability denied)
- `skillvm resume <run_id> --response <file|-> ...`
- `skillvm status <run_id>`
- `skillvm cancel <run_id>` (exit `6`)

## Examples
```powershell
cargo run -- validate ./examples/image-optimizer --json
cargo run -- inspect ./examples/hello-checksum --json
```

## Related
- [[Module Reference (Milestone 1)]]
- [[Development Automation & Scripts]]
- Canonical reference: `../SPECIFICATION.md`
