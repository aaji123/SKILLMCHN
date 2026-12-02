---
title: ADR-007 Durable State, OS File Locking & Crash-Window Memoization
tags: [adr, architecture, state, locking, memoization]
status: accepted
---

# ADR-007: Durable State, OS File Locking & Crash-Window Memoization (M4)

- **Status:** Accepted (`2026-12-03`)
- **Context:** Milestone 4 needed crash-safe execution state (`state.json`), exclusive concurrent ownership (`resume.lock`), step memoization without repeating committed/staged side effects, and safe WAL integration without external daemon processes or extra dependencies.

## Decisions
1. **Versioned Authoritative State & Split Trust Model (`skillmchn/state/v1`):**
   - `state.json` is persisted via write-temp + `sync_all()` + rename with Windows retry/backoff. It is authoritative for `skill_dir`, `skill_fingerprint`, canonical roots, `inputs_sha256`, `config_fingerprint`, step cursor/records, and `staged_files` digests.
   - `commit_wal.json` remains authoritative for destination placement once `RunStatus::Committing` begins; `StagingManager::restore_from_state` re-hashes every `.part` file on disk before resuming.
2. **OS Kernel Lock Ownership via `std::fs::File::try_lock()`:**
   - Replaced the conceptual `create_new` lock file sketch with `std::fs::File::try_lock()` (stabilized in Rust `1.89`) opened **without** `.truncate(true)` and retrying transient Windows `DELETE_PENDING` opens.
   - Active contenders fail fast with `LockContention` (`exit 1`). If an owning process crashes or is killed (`child.kill()`), the OS kernel releases the lock immediately without relying on unsafe PID-reuse heuristics; the next acquirer detects stale metadata cleanly.
3. **Crash-Window Memoization Without Unjustified Exactly-Once Claims:**
   - Completed read-only ops hit memoized outputs (`memo_hit: true`) unless `(op, eval_inputs)` hashes change.
   - Side-effecting ops (`fs.write_text`, and M5 `image.optimize`) write an `InProgress` marker *before* executing, reuse staged outputs when `Completed` matches inputs, refuse blind replay if inputs changed (`StateError`, exit `4`), and inspect `has_unrecorded_staged_files` if `InProgress` on resume — refusing replay when an unrecorded `.part` file exists until `cancel` cleans up safely.
4. **Run-Scoped WAL Reconciliation (`recover_single_run_transaction`):**
   - Preserve M3's rule that startup does not sweep `.skillmchn-stage/`. `resume` and `cancel` operate strictly on `<run_id>` via `recover_single_run_transaction` while holding `<run_id>`'s `resume.lock`, leaving concurrent active runs isolated.
   - `cancel` refuses false cancellation if commit already succeeded (`exit 4`) or if an external lock prevents rollback (`CommitFailed`, exit `1`).

## Related
- [[Execution Model & State Machine]]
- [[Filesystem Staging & Rollback]]
- [[Known Limitations & Impossible Boundaries]]
- [[Module Reference (Milestone 4)]]
