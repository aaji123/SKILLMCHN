---
title: System Architecture
tags: [architecture, rust]
status: revised
---

# System Architecture

> **Implementation Status:** Milestone 1 modules (`error`, `path_norm`, `package`, `manifest`, `types`, `expr`, `ops_schema`, `ir`, `cli`) are implemented in `0.1.0`. Execution modules (`capability`, `staging`, `ops`, `engine`, `state`, `receipt`) are specified in `../ARCHITECTURE.md` and scheduled for Milestones 2–5.

SKILLVM is structured as a **single zero-daemon Cargo crate (`skillvm`)** in `0.1.0` (see [[ADR-002 Single Crate & Dependencies]]).

## Logical Pipeline

1. **Package Loader (`package.rs`) [M1]:** Opens the skill directory via `cap-std`, parses & validates `SKILL.md` frontmatter (`agentskills.io`), classifies the skill (`Knowledge` / `Executable` / `Hybrid`), and computes a deterministic length-prefixed SHA-256 fingerprint across normalized `SKILL.md`, `skillvm.yaml`, and sorted `assets/`.
2. **Manifest Parser (`manifest.rs`) [M1]:** Parses `skillvm.yaml` using `serde-saphyr` (`default-features = false`, `!include` disabled at compile time, `DuplicateKeyPolicy::Error`, 1 MiB cap, strict `Budget`).
3. **Type Checker, Expression Parser & IR Lowering (`types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`) [M1]:** Rejects `${...}`, enforces strict single-key `{ ref }`/`{ path_join }`/`{ literal }`, validates built-in op signatures, checks `when`-skip flow safety via `step_ran`, and lowers into `WorkflowIr`.
4. **Capability Manager (`capability.rs`) [M2]:** Intersects manifest requests with existing-parent host grants (`--allow-read`, `--allow-write`) opened as `cap_std::fs::Dir` handles, guarded by [[Security Model & Threat Analysis|path normalization]].
5. **Staging & Commit Manager (`staging.rs`) [M3]:** Writes to same-volume `.skillvm-stage/<run_id>/`, verifies postconditions, writes `commit_wal.json` before moving, and commits create-only outputs (`overwrite: false` in `0.1.0`). See [[Filesystem Staging & Rollback]].
6. **Workflow Engine, State & Receipts (`engine.rs`, `state.rs`, `receipt.rs`) [M2–M4]:** Runs sequential steps + bounded `for_each`, persists `state.json` with `resume.lock` and staged digests, and outputs `skillvm/receipt/v1`.

## Related
- [[Module Reference (Milestone 1)]]
- [[Execution Model & State Machine]]
- Canonical reference: `../ARCHITECTURE.md`
