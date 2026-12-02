---
title: Module Reference (Milestone 4)
tags: [implementation, modules, m4, state, resume, locking, handoffs]
status: implemented
---

# Module Reference (Milestone 4)

Milestone 4 adds versioned durable execution state, OS kernel-enforced `resume.lock` concurrency ownership, crash-window-safe step memoization, run-scoped WAL reconciliation, external `agent` / `approval` handoffs, and read-only `status` + safe `cancel` commands.

| Module | Milestone 4 Additions |
|---|---|
| `src/error.rs` | Added `FingerprintMismatch` (`exit 4`), `StateError` (`exit 4`), `LockContention` (`exit 1`), and `ApprovalRejected` (`exit 1`). |
| `src/package.rs` & `src/receipt.rs` | Derived `Deserialize` on `SkillKind`; added `memo_hit` on `StepTrace` and `response_schema_validation` on `PolicyEnforcement`. |
| `src/handoff.rs` | Implemented `skillmchn/handoff/v1` payloads (`HandoffRequest`, `ApprovalRequest`, `HandoffResponse`, `StagedPreviewPath`, `AgentClaimedEntry`), fixed `approval_output_schema()`, and strict `validate_handoff_response`. |
| `src/state.rs` | Implemented `skillmchn/state/v1` (`RunState`, `RunStatus`, `PersistedStepRecord`, `PersistedStagedFile`, `PendingHandoff`), `validate_run_id`, atomic `save_state_atomic` with Windows retry, integrity/version checks in `load_and_validate_state`, OS kernel `RunLockGuard` (`std::fs::File::try_lock()`), and read-only `inspect_run_status` (`skillmchn/status/v1`). |
| `src/staging.rs` | Added `recover_single_run_transaction` (isolated strictly to a single `<run_id>`), `restore_from_state` (per-file byte length + SHA-256 verification), `staged_entries_snapshot`, `staged_preview_paths`, `has_unrecorded_staged_files`, and `verify_committed_destinations_on_disk`. |
| `src/engine.rs` | Unified execution into `run_package`, `resume_run`, `cancel_run`, `ExecutionHooks` fault injection, memoization/invalidation loop, `Committing` WAL reconciliation, `WaitingForAgent` / `WaitingForApproval` pause/resume, and M2/M3 compatibility wrappers. |
| `src/cli.rs` & `src/lib.rs` | Added `--state-dir` on `run`, added `resume`, `status`, and `cancel` CLI commands with exit codes `0..6`, and re-exported public M4 APIs. |
| `tests/m4_durable_resume_handoffs.rs` | Comprehensive M4 integration, crash-window, tamper detection, real OS `child.kill()` subprocess lock release, active run isolation, WAL reconciliation, and CLI binary tests. |

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- [[Execution Model & State Machine]]
- [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]]
