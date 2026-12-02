---
title: Module Reference (Milestone 1)
tags: [implementation, rust, modules]
status: implemented-m1
---

# Module Reference (Milestone 1)

All Milestone 1 source files live in `../src/` inside the single `skillmchn` crate:

| Module | Responsibility |
|---|---|
| `src/error.rs` | `SkillError` (`thiserror`), deterministic CLI exit code mapping (`0`/`4`/`5`), JSON `ErrorReport`. |
| `src/path_norm.rs` | Cross-platform path sanitizer blocking `:`, `\`, `..`, NUL bytes, trailing `.`/` `, Win32 device names, and `.skillmchn-stage`/`.skillmchn`. |
| `src/types.rs` | `Type`, `FieldSchema`, `Value`, string type parser (`list<T>`), runtime-ready `value_matches_type`, finite float validation. |
| `src/expr.rs` | `ValueSource`, `DataRef`, closed `Expr` AST (incl. `StepRan`), strict single-key YAML parsing (rejects `${...}` and mixed sibling keys), static `typecheck_expr`. |
| `src/ops_schema.rs` | Static signature catalog for all `0.1.0` built-in ops (`fs.*`, `image.*`) + `globset` pattern validation for `fs.glob`. |
| `src/manifest.rs` | `serde-saphyr` parser with strict `Budget` (`max_inclusion_depth: 0`, `DuplicateKeyPolicy::Error`, 1 MiB file cap) for `skillmchn.yaml` and `SKILL.md` frontmatter. |
| `src/ir.rs` | `WorkflowIr`, `Step`, `StepKind`, `CapabilityRequest`, `ExecutionLimits`, `lower_and_validate()` (schema, capabilities, `when`-skip flow safety, full type check). |
| `src/package.rs` | `cap-std` package loader for `SKILL.md` + `skillmchn.yaml`, `agentskills.io` frontmatter validation, `SkillKind` classification, length-prefixed canonical SHA-256 fingerprint. |
| `src/cli.rs` | `clap` CLI (`--version`, `validate`, `inspect`), human and `--json` formatters. |
| `src/lib.rs` / `src/main.rs` | Library re-exports and thin CLI binary entrypoint. |

## Related
- [[System Architecture]]
- [[Milestone Progress & Test Results]]
- [[Development Automation & Scripts]]
