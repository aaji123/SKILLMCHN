---
title: System Architecture
tags: [architecture, rust]
status: revised
---

# System Architecture

> **Implementation Status:** Milestone 1 (`error`, `path_norm`, `package`, `manifest`, `types`, `expr`, `ops_schema`, `ir`, `cli`) and Milestone 2 (`capability`, `ops/mod`, `ops/fs`, `engine`, runtime `expr` eval, `cli run`) are implemented in `0.1.0`. Staging, WAL commits, hybrid handoffs, and image ops (`staging`, `state`, `receipt`, `ops/image`) remain scheduled for Milestones 3–5.

SKILLMCHN is structured as a **single zero-daemon Cargo crate (`skillmchn`)** in `0.1.0` (see [[ADR-002 Single Crate & Dependencies]]).

## Logical Pipeline

1. **Package Loader (`package.rs`) [M1]:** Opens the skill directory via `cap-std`, parses & validates `SKILL.md` frontmatter (`agentskills.io`), classifies the skill (`Knowledge` / `Executable` / `Hybrid`), and computes a deterministic length-prefixed SHA-256 fingerprint across normalized `SKILL.md`, `skillmchn.yaml`, and sorted `assets/`.
2. **Manifest Parser (`manifest.rs`) [M1]:** Parses `skillmchn.yaml` using `serde-saphyr` (`default-features = false`, `!include` disabled at compile time, `DuplicateKeyPolicy::Error`, 1 MiB cap, strict `Budget`).
3. **Type Checker, Expression Parser & IR Lowering (`types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`) [M1]:** Rejects `${...}`, enforces strict single-key `{ ref }`/`{ path_join }`/`{ literal }`, validates built-in op signatures, checks `when`-skip flow safety via `step_ran`, and lowers into `WorkflowIr`.
4. **Capability Manager (`capability.rs`) [M2]:** Intersects manifest requests with existing-parent host grants (`--allow-read`, `--allow-write`) opened as `cap_std::fs::Dir` handles, guarded by [[Security Model & Threat Analysis|path normalization]].
5. **Staging & Commit Manager (`staging.rs`) [M3]:** Writes to same-volume `.skillmchn-stage/<run_id>/`, verifies postconditions, writes `commit_wal.json` before moving, and commits create-only outputs (`overwrite: false` in `0.1.0`). See [[Filesystem Staging & Rollback]].
6. **Workflow Engine, Ops, State & Receipts (`ops/fs.rs`, `engine.rs` [M2]; `state.rs`, `receipt.rs` [M3–M4]):** Runs sequential `op`/`assert` steps, bounded `for_each`, and limits in M2; M3–M4 add staging receipts and `resume.lock` handoffs.

## Related
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Execution Model & State Machine]]
- Canonical reference: `../ARCHITECTURE.md`
