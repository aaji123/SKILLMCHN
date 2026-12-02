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
| `scripts/verify.ps1` | Full verification pipeline: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` (skippable via `-SkipRelease`), CLI `validate`/`inspect`/`run`/`status`/`resume`/`cancel` smoke checks, and `scripts/check-docs.ps1`. | No (writes only temporary smoke dir + Cargo `target/`) | `0` if every stage passes; non-zero on first failure |
| `scripts/test-security.ps1` | Runs security-focused unit and integration tests (`path_norm`, `security_regressions`, `m2_engine_and_caps`, `windows_junction_probe`, `m3_staging_wal_receipts`, `m4_durable_resume_handoffs`). | No | `0` if all security tests pass; non-zero otherwise |
| `scripts/check-docs.ps1` | Audits root markdown docs, validates every Obsidian `[[WikiLink]]` resolves to a vault note, checks script registry consistency, and verifies schema version tags. | No (strictly read-only) | `0` if all checks pass; `1` on broken links or missing files |
| `scripts/git-workflow.ps1` | Git workflow helper (`-Action status | check | verify-push`): checks branch/remote/vault tracking, prevents tracking build artifacts or secrets, and verifies `origin` sync after pushes. | No (read-only Git queries) | `0` on clean/synced state; `1` on mismatch or disallowed files |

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

# Git status, pre-commit safety check, and remote push verification
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action status
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action check
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action verify-push
```

Cargo alias in `../.cargo/config.toml`: `cargo lint` runs `cargo clippy --all-targets -- -D warnings`.

## Related
- [[Milestone Progress & Test Results]]
- [[CLI Reference & Usage]]
