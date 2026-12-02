---
title: ADR-004 Strict Path Normalization & Flow-Safe when
tags: [adr, security, type-system]
status: implemented-m1
---

# ADR-004: Strict Path Normalization & Flow-Safe `when` References

## Context
Two empirical findings from [[Pre-Implementation Experiments]]:
1. `exp1_2::test_windows_device_names_and_ads` proved `cap-std v3.4.6` on Windows permits `allowed.txt:hidden_stream` (NTFS ADS), `file. `, and `file.`.
2. `exp4::test_dag_ref_resolution_and_when_skip_hole` proved an unguarded downstream step reading a `when`-guarded step passes naive static reference checking and crashes at runtime if skipped.
3. `exp4::test_untagged_ref_vs_literal_object_ambiguity` proved `#[serde(untagged)]` silently drops sibling keys on maps containing `ref`.

## Decision
1. Implement `path_norm.rs` to reject `:`, `\`, `..`, NUL bytes, trailing `.`/` `, Win32 reserved device names, and `.skillmchn-stage`/`.skillmchn` *before* any `cap-std` call.
2. Add `{ step_ran: "<step_id>" }` to the closed `Expr` AST and reject any reference to a `when`-guarded step `A`'s outputs from `outputs`, `postconditions`, or a downstream step `B` unless `B`'s `when` requires `{ step_ran: "A" }`.
3. Implement strict custom `ValueSource` parsing rejecting mixed sibling keys on `{ ref }` / `{ path_join }` / `{ literal }`.

## Why
- Closes real security and static-soundness holes in Milestone 1 before any execution engine code is written.

## Related
- [[Security Model & Threat Analysis]]
- [[Language & Schema Design]]
- [[Module Reference (Milestone 1)]]
