---
title: Development Automation & Scripts
tags: [automation, scripts, powershell, ci]
status: active
---

# Development Automation & Scripts

All reusable automation scripts live in `../scripts/` to keep verification one-command, deterministic, and token-efficient.

## Script Registry

| Script | Purpose | Modifies Files? | Expected Exit Codes |
|---|---|---|---|
| `scripts/verify.ps1` | Full verification pipeline: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` (skippable via `-SkipRelease`), CLI smoke checks on `examples/*`, and `scripts/check-docs.ps1`. | No (writes only Cargo `target/` artifacts) | `0` if every stage passes; non-zero on first failure |
| `scripts/test-security.ps1` | Runs security-focused unit and integration tests (`security_regressions`, `path_norm`, `manifest`) with strict failure propagation. | No | `0` if all security tests pass; non-zero otherwise |
| `scripts/check-docs.ps1` | Audits root markdown docs, validates every Obsidian `[[WikiLink]]` resolves to a vault note, checks script registry consistency, and verifies schema version tags. | No (strictly read-only) | `0` if all checks pass; `1` on broken links or missing files |

## Usage

```powershell
# Run full pipeline (recommended before every commit or milestone handoff)
powershell -ExecutionPolicy Bypass -File scripts/verify.ps1

# Fast inner-loop check (skips release build)
powershell -ExecutionPolicy Bypass -File scripts/verify.ps1 -SkipRelease

# Security regression suite only
powershell -ExecutionPolicy Bypass -File scripts/test-security.ps1

# Documentation & Obsidian WikiLink audit only
powershell -ExecutionPolicy Bypass -File scripts/check-docs.ps1
```

Cargo alias in `../.cargo/config.toml`: `cargo lint` runs `cargo clippy --all-targets -- -D warnings`.

## Related
- [[Milestone Progress & Test Results]]
- [[CLI Reference & Usage]]
