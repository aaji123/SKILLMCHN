---
title: Execution Model & State Machine
tags: [architecture, execution, handoff]
status: implemented-m4
---

# Execution Model & State Machine

> **Implementation Status:** **Implemented and verified in Milestones 2–4** (`src/state.rs`, `src/handoff.rs`, `src/engine.rs`, `tests/m4_durable_resume_handoffs.rs`). `image.*` ops remain scheduled for Milestone 5.

## Lifecycle States
- `CREATED` -> `VALIDATING` -> `READY` -> `RUNNING`
- From `RUNNING`:
  - `agent` step -> `WAITING_FOR_AGENT` (CLI exits `2`, emits `HandoffRequest`, persists `pending_handoff.json`)
  - `approval` step -> `WAITING_FOR_APPROVAL` (CLI exits `3`, emits `ApprovalRequest`, persists `pending_handoff.json`)
  - Error / limit / contract failure -> `ROLLED_BACK` / `FAILED` (CLI exits `1`)
  - All steps & `postconditions` pass -> `COMMITTING` -> `COMPLETED` (CLI exits `0`)
- From `WAITING_FOR_*` or interrupted `RUNNING` / `COMMITTING`:
  - `skillmchn resume` with valid response / reconciliation -> `RUNNING` -> `COMMITTING` -> `COMPLETED` (or `COMMITTING` WAL recovery directly)
  - `approval: false` -> `ROLLED_BACK` (CLI exits `1`)
  - `skillmchn cancel` -> `CANCELLED` (CLI exits `6`, cleans `<run_id>` stage/WAL cleanly or fails with `CommitFailed` `exit 1` if locked)
- Validation / schema / fingerprint / state errors -> rejected (`exit 4`) without corrupting paused state; capability errors -> `exit 5`; lock contention -> `LockContention` (`exit 1`).

## Durable State, Memoization & Locking Guarantees
Based on [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]]:
1. **OS Kernel Lock Ownership (`resume.lock`):** `RunLockGuard` opens `resume.lock` without truncation and acquires `std::fs::File::try_lock()`. Killed subprocess locks are automatically released by the OS kernel without PID-reuse hazards.
2. **Environment & Integrity Binding:** `state.json` persists canonical `skill_dir`, `canonical_cwd`, `allowed_read_roots`, `allowed_write_roots`, `skill_fingerprint`, `inputs_sha256`, and `config_fingerprint`. `resume` rejects tampered files, moved/symlinked roots, or modified skills (`exit 4`).
3. **Staged Preview & SHA-256 Verification:** `HandoffRequest` and `ApprovalRequest` expose `staged_preview_paths`; `StagingManager::restore_from_state` re-hashes every `.part` file before resuming.
4. **Crash-Window Memoization:** Read-only ops hit cached outputs cleanly unless inputs change; side-effecting ops persist `InProgress` before execution and check `has_unrecorded_staged_files` on resume rather than blindly repeating writes.
5. **Split Timeouts & Unified `approval`:** Active execution uses `exec_timeout_sec`; paused handoffs enforce `handoff_timeout_sec`; `approval` reuses the handoff validator with `{ approved: boolean, comment?: string }` on exit `3`.

## Related
- [[Filesystem Staging & Rollback]]
- [[CLI Reference & Usage]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
- [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]]
- [[Module Reference (Milestone 4)]]
