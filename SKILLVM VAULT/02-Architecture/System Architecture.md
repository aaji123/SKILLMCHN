---
title: System Architecture
tags: [architecture, rust]
status: revised
---

# System Architecture

> **Implementation Status:** Milestones 1–4 (`error`, `path_norm`, `package`, `manifest`, `types`, `expr`, `ops_schema`, `ir`, `cli`, `capability`, `ops/fs`, `staging`, `receipt`, `handoff`, `state`, `engine`) are implemented in `0.1.0`. Image operations (`ops/image`) and benchmarks remain scheduled for Milestone 5.

SKILLMCHN is structured as a **single zero-daemon Cargo crate (`skillmchn`)** in `0.1.0` (see [[ADR-002 Single Crate & Dependencies]]).

## Logical Pipeline

1. **Package Loader (`package.rs`) [M1]:** Opens the skill directory via `cap-std`, parses & validates `SKILL.md` frontmatter (`agentskills.io`), classifies the skill (`Knowledge` / `Executable` / `Hybrid`), and computes a deterministic length-prefixed SHA-256 fingerprint across normalized `SKILL.md`, `skillmchn.yaml`, and sorted `assets/`.
2. **Manifest Parser (`manifest.rs`) [M1]:** Parses `skillmchn.yaml` using `serde-saphyr` (`default-features = false`, `!include` disabled at compile time, `DuplicateKeyPolicy::Error`, 1 MiB cap, strict `Budget`).
3. **Type Checker, Expression Parser & IR Lowering (`types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`) [M1]:** Rejects `${...}`, enforces strict single-key `{ ref }`/`{ path_join }`/`{ literal }`, validates built-in op signatures, checks `when`-skip flow safety via `step_ran`, and lowers into `WorkflowIr`.
4. **Capability Manager (`capability.rs`) [M2]:** Intersects manifest requests with existing-parent host grants (`--allow-read`, `--allow-write`) opened as `cap_std::fs::Dir` handles, guarded by [[Security Model & Threat Analysis|path normalization]].
5. **Staging & Commit Manager (`staging.rs`) [M3–M4]:** Writes to same-volume `.skillmchn-stage/<run_id>/` via `cap_std::fs::Dir`, evaluates postconditions with read-your-own-writes, writes `commit_wal.json` before placing files via `OpenOptions::create_new(true)` (`overwrite: false` in `0.1.0`), verifies staged SHA-256 digests on resume, and isolates recovery to `<run_id>` (`recover_single_run_transaction`). See [[Filesystem Staging & Rollback]].
6. **Workflow Engine, Handoffs, State & Receipts (`ops/fs.rs`, `engine.rs`, `receipt.rs`, `handoff.rs`, `state.rs`) [M2–M4]:** Runs durable memoized steps, bounded `for_each`, limits, OS-locked `resume.lock`, `agent`/`approval` handoffs, `status`/`cancel`, and three-tier `skillmchn/receipt/v1` receipts.

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- [[Module Reference (Milestone 4)]]
- [[Execution Model & State Machine]]
- Canonical reference: `../ARCHITECTURE.md`
