---
title: Execution Model & State Machine
tags: [architecture, execution, handoff]
status: planned-m2-m4
---

# Execution Model & State Machine

> **Implementation Status:** Planned for Milestones 2–4. Exit codes and `HandoffRequest` schemas are specified in `../ARCHITECTURE.md` and `../SPECIFICATION.md`.

## Lifecycle States
- `CREATED` -> `VALIDATING` -> `READY` -> `RUNNING`
- From `RUNNING`:
  - `agent` step -> `WAITING_FOR_AGENT` (CLI exits `2`, emits `HandoffRequest`)
  - `approval` step -> `WAITING_FOR_APPROVAL` (CLI exits `3`, emits `ApprovalRequest`)
  - Error / limit / contract failure -> `ROLLED_BACK` (CLI exits `1`)
  - All steps & `postconditions` pass -> `COMMITTING` -> `COMPLETED` (CLI exits `0`)
- From `WAITING_FOR_*`:
  - `skillmchn resume` with valid response -> `RUNNING`
  - `approval: false` -> `ROLLED_BACK` (CLI exits `1`)
  - `skillmchn cancel` -> `CANCELLED` (CLI exits `6`)
- Validation / schema / fingerprint errors -> `FAILED` (CLI exits `4`); capability errors -> `FAILED` (CLI exits `5`).

## Post-Audit Handoff Hardening
Based on [[Pre-Implementation Experiments]] (`exp5`):
1. **Concurrency Guard:** `resume` and `cancel` acquire an exclusive `OpenOptions::create_new` `resume.lock` to prevent double-commit races.
2. **CWD Drift Prevention:** `state.json` persists canonicalized host-grant roots at `run` start.
3. **Staged Output Inspection & Integrity:** `HandoffRequest` exposes `staged_preview_paths` so agents can inspect staged files while paused; `state.json` records per-file staged SHA-256 digests and re-verifies both `skill_fingerprint` and staged digests on `resume`.
4. **Split Timeouts:** `exec_timeout_sec` (active runtime, default `120`) is separate from `handoff_timeout_sec` (paused wait expiry, default `3600`).
5. **Unified `approval` Path:** Internally `approval` shares the same pause/resume state machinery as `agent` with fixed `{ approved: boolean, comment?: string }` schema while keeping exit code `3`.

## Related
- [[Filesystem Staging & Rollback]]
- [[CLI Reference & Usage]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
