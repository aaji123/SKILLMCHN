---
title: Module Reference (Milestone 2)
tags: [implementation, rust, modules, milestone-2]
status: implemented-m2
---

# Module Reference (Milestone 2)

Milestone 2 adds capability enforcement, read-only filesystem operations, runtime expression evaluation, and sequential workflow execution inside `../src/`:

| Module | Responsibility |
|---|---|
| `src/capability.rs` | `HostPolicy`, `CapabilityManager::authorize` (existing-parent `cap_std::fs::Dir` opening + manifest/host intersection narrowing), `resolve_for_read`, `exists_read`, `is_within`, and Windows `\\?\` verbatim stripping. |
| `src/expr.rs` *(extended)* | `EvalEnv`, `eval_path_value_for_caps`, `eval_data_ref`, `eval_value_source`, `eval_expr`, `eval_bool` implementing closed predicate evaluation and `step_ran` checks. |
| `src/ops/mod.rs` | `OpContext` (`max_output_bytes`, wall-clock `deadline`) and `execute_op` dispatcher; returns `UnsupportedInMilestone` (`exit 4`) for M3/M5 write/image ops. |
| `src/ops/fs.rs` | Capability-confined `fs.glob` (skips `.skillmchn-stage`, `.skillmchn`, symlinks, and unsafe Win32 names; sorts lexicographically), `fs.stat`, `fs.read_text`, and `fs.sha256`. |
| `src/engine.rs` | `resolve_runtime_inputs` (defaults, type/bounds/enum checks) and `execute_package` (`preconditions`, sequential `when`/`for_each`, `op`/`assert`, step `assertions`, `postconditions`, `outputs`, limits). |
| `src/cli.rs` *(extended)* | Adds `skillmchn run <dir> --input KEY=VAL --input-file FILE --allow-read DIR --allow-write DIR --json` with typed CLI input parsing. |

## Related
- [[Module Reference (Milestone 1)]]
- [[System Architecture]]
- [[Security Model & Threat Analysis]]
- [[CLI Reference & Usage]]
