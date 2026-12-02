---
title: Language & Schema Design
tags: [specification, schema, yaml]
status: implemented-m1-parser
---

# Language & Schema Design (`skillmchn/v1`)

> **Implementation Status:** Static parsing, type checking, reference resolution, and `when`-skip flow safety are implemented in Milestone 1 (`manifest.rs`, `types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`). Runtime evaluation is scheduled for Milestones 2–4.

## Key Design Rules
- **YAML 1.2 via `serde-saphyr`:** Parsed without `!include` (`include_fs` disabled at compile time), with `DuplicateKeyPolicy::Error`, 1 MiB file limit, and tight resource budgets (`max_nodes: 10_000`, `max_aliases: 256`, `max_depth: 32`).
- **No `${...}` String Interpolation:** Strings containing `${...}` inside workflow values or expressions are rejected at parse/validation time (`exit 4`).
- **Strict Typed References:**
  - `{ ref: "input.<name>" }`
  - `{ ref: "step.<id>.<field>" }` / `{ ref: "step.<id>.items" }`
  - `{ ref: "item" }` / `{ ref: "item.<field>" }` / `{ ref: "item_index" }`
  - `{ path_join: [ <expr>, ... ] }`
  - `{ literal: <value> }` (escapes literal maps containing `"ref"` or `"path_join"`)
  - Mixed sibling keys on `{ ref }`, `{ path_join }`, or `{ literal }` are rejected (fixes untagged Serde silent data-drop bug found in `exp4`).
- **Four Step Kinds:** `op`, `assert`, `agent`, `approval`. `for_each` is prohibited on `agent` and `approval` steps in `0.1.0`.
- **Flow-Safe `when` Guards:** Added `{ step_ran: "<step_id>" }` predicate. Downstream steps, `outputs`, or `postconditions` cannot reference outputs of a `when`-guarded step `A` unless guarded by `{ step_ran: "A" }` (see [[ADR-004 Strict Path Normalization & Flow-Safe when]]).
- **Explicit Limits:** `max_steps` (step definitions executed), `max_items` (per `for_each`), `max_total_iterations` (across all loops), `exec_timeout_sec`, `handoff_timeout_sec`, `max_output_bytes`.

## Related
- [[Module Reference (Milestone 1)]]
- [[Pre-Implementation Experiments]]
- Canonical reference: `../SPECIFICATION.md`
