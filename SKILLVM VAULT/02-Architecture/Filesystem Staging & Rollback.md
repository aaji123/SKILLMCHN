---
title: Filesystem Staging & Rollback
tags: [architecture, filesystem, staging, windows]
status: planned-m3
---

# Filesystem Staging & Rollback

> **Implementation Status:** Path reservation (`.skillmchn-stage`, `.skillmchn` rejection) and `overwrite: false` enforcement are **implemented in M1**. `StagingManager` execution & WAL commit are **scheduled for Milestone 3**.

## Design Summary (`0.1.0` Create-Only Model)
1. **Same-Volume Staging:** For granted existing host write root `W`, `StagingManager` creates `.skillmchn-stage/<run_id>/` inside `W` using `cap-tempfile`, guaranteeing same-volume renames.
2. **Glob & Op Isolation:** `fs.glob` and `path_norm.rs` unconditionally exclude `.skillmchn-stage` and `.skillmchn`, preventing `exp3`'s glob-pollution bug when write targets sit inside a read root (e.g., `./assets/optimized` inside `./assets`).
3. **Pre-Commit Verification:** All writes go to staging; `postconditions` evaluate against the staged view. Any failure deletes `.skillmchn-stage/<run_id>/` (`ROLLED_BACK`), leaving target directories untouched.
4. **WAL-First Create-Only Commit:**
   - Because `overwrite: true` is deferred to `0.2.0` ([[ADR-003 Defer overwrite-true to 0.2]]), `0.1.0` verifies no destination file already exists before moving anything.
   - `commit_wal.json` is written and `sync_all()`ed **before** moving files into `W`.
   - Windows moves use bounded retry/backoff to tolerate transient `ERROR_SHARING_VIOLATION` / `AccessDenied` locks from Defender/indexers (verified in `exp1_2`).

## Related
- [[ADR-003 Defer overwrite-true to 0.2]]
- [[Known Limitations & Impossible Boundaries]]
- [[Pre-Implementation Experiments]]
