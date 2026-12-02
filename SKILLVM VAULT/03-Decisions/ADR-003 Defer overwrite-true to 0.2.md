---
title: ADR-003 Defer overwrite-true to 0.2
tags: [adr, staging, windows, rollback]
status: accepted
---

# ADR-003: Defer `overwrite: true` to `0.2.0` (Create-Only Commits in `0.1.0`)

## Context
During [[Pre-Implementation Experiments]], `exp3::test_rollback_blocked_by_locked_file` demonstrated that on Windows, if an external process opens a newly overwritten file (`file_1.txt`) with `FILE_SHARE_READ` only (no `FILE_SHARE_DELETE`) before a later file (`file_2.txt`) fails during commit, **reverse rollback itself fails (`os error 5`)**, leaving partial mutations on disk.

## Decision
Restrict `0.1.0` to **create-only target commits** (`overwrite: false` required in `skillmchn.yaml` and enforced by `ir.rs` at `validate` time). Defer `overwrite: true` backup-and-restore commits and `skillmchn recover <run_id>` to `0.2.0`.

## Why
- Pre-commit staging + rollback still works 100% cleanly for `0.1.0` (`hello-checksum` and `image-optimizer` both write new files).
- Eliminates partial-overwrite recovery edge cases in `0.1.0` without sacrificing SKILLMCHN's staged-execution model.
- WAL-before-move (`commit_wal.json`) is still retained in the M3 staging design so `0.2.0` adds `overwrite: true` safely.

## Trade-offs
- Skills cannot overwrite pre-existing target files in `0.1.0`; users must output to fresh paths/directories.

## Related
- [[Filesystem Staging & Rollback]]
- [[Known Limitations & Impossible Boundaries]]
- [[Future Roadmap & Deferred Features]]
