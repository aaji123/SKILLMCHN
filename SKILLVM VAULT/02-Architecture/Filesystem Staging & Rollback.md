---
title: Filesystem Staging & Rollback
tags: [architecture, filesystem, staging, windows]
status: implemented-m3
---

# Filesystem Staging & Rollback

> **Implementation Status:** **Implemented and verified in Milestone 3** (`src/staging.rs`, `tests/m3_staging_wal_receipts.rs`). `overwrite: true` backup/restore remains deferred to `0.2.0` per [[ADR-003 Defer overwrite-true to 0.2]].

## Design Summary (`0.1.0` Create-Only Model)
1. **Same-Volume Staging:** For each granted existing host write root `W`, `StagingManager` lazily creates `.skillmchn-stage/<run_id>/` directly inside `W` using `cap_std::fs::Dir` (verified non-symlink and safe under concurrent creation), guaranteeing same-volume staging with zero extra crates.
2. **Glob & Op Isolation + Read-Your-Own-Writes:** `fs.glob` and `path_norm.rs` unconditionally exclude `.skillmchn-stage` and `.skillmchn`. During execution, `fs.stat`, `fs.read_text`, `fs.sha256`, and `exists(...)` read staged artifacts first before touching live targets.
3. **Pre-Commit Verification:** All `fs.write_text` writes stay inside `.skillmchn-stage/<run_id>/`; `postconditions` evaluate against the staged view. Any op, assertion, limit, or contract failure deletes `.skillmchn-stage/<run_id>/` (`rolled_back`, exit `1`), leaving target directories untouched.
4. **WAL-First Create-Only Commit & Explicit Recovery:**
   - Destination non-existence is checked before staging, and live placement uses `OpenOptions::create_new(true)` (POSIX `O_CREAT | O_EXCL` / Windows `CREATE_NEW`) to eliminate TOCTOU destination races without global directory locks.
   - `commit_wal.json` (`skillmchn/wal/v1`) is durably written and `sync_all()`ed **before** any destination file is placed, updating entry states (`pending` -> `placed` -> `removed`).
   - Windows removal and WAL rename operations use bounded retry/backoff (~5 attempts) to tolerate transient sharing locks. If rollback fails (e.g., an external Windows `share_mode(1)` lock), `commit_wal.json` (`rollback_failed`) and staged files stay intact on disk until `recover_incomplete_transactions` or run-scoped `recover_single_run_transaction` cleans `<run_id>` idempotently once unlocked without touching other active runs.

## Related
- [[ADR-003 Defer overwrite-true to 0.2]]
- [[ADR-006 Direction A & Create-Only WAL Commits]]
- [[Module Reference (Milestone 3)]]
- [[Module Reference (Milestone 4)]]
- [[Known Limitations & Impossible Boundaries]]
- [[Pre-Implementation Experiments]]
