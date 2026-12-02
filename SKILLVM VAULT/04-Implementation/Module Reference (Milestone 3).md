---
title: Module Reference (Milestone 3)
tags: [implementation, modules, m3, staging, receipts]
status: implemented
---

# Module Reference (Milestone 3)

Milestone 3 adds same-volume transactional staging, WAL-first create-only commits, automatic rollback/recovery, `fs.write_text`, and three-tier `skillmchn/receipt/v1` execution receipts.

| Module | Milestone 3 Additions |
|---|---|
| `src/error.rs` | Added `CommitRolledBack` and `CommitFailed` (both exit `1`). |
| `src/capability.rs` | Activated `WriteGrant`/`write_scopes` and added `resolve_for_write` (blocks directory-root and `.skillmchn-stage`/`.skillmchn` targets) plus `granted_read_roots`, `granted_write_roots`, and grant helpers. |
| `src/staging.rs` | Added `StagingManager`, `CommitWal` (`skillmchn/wal/v1`), `CommitHooks`, `recover_incomplete_transactions`, lazy `.skillmchn-stage/<run_id>/` creation, read-your-own-writes lookup/open, `OpenOptions::create_new(true)` race-safe placement, bounded Windows lock retry, and reverse rollback retaining WAL/staged files on failure. |
| `src/receipt.rs` | Added `ExecutionReceipt` (`skillmchn/receipt/v1`) separating `runtime_observed`, `operation_reported`, and `agent_claimed` (`enforced`/`validated`/`failed`/`not_run`; never `proven`). |
| `src/ops/mod.rs` & `src/ops/fs.rs` | Enabled `fs.write_text` through `StagingManager` (`max_output_bytes` charged) and read-your-own-writes in `fs.stat`, `fs.read_text`, and `fs.sha256`. |
| `src/expr.rs` | Updated `EvalEnv` with optional `staging` so `exists(...)` observes staged outputs pre-commit. |
| `src/engine.rs` & `src/cli.rs` | Added `run_with_receipt` and `execute_package_with_hooks`; CLI `--json` emits `ExecutionReceipt` on both exit `0` and exit `1`. |
| `tests/m3_staging_wal_receipts.rs` | End-to-end `hello-checksum`, read-your-own-writes, overwrite/duplicate prevention, `Barrier` race, write capability/path attacks, postcondition rollback, `CommitHooks` fault injection, Windows `share_mode(1)` lock recovery, and malformed WAL tests. |

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Filesystem Staging & Rollback]]
- [[ADR-006 Direction A & Create-Only WAL Commits]]
