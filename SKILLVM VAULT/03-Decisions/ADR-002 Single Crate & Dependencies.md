---
title: ADR-002 Single Crate & Dependencies
tags: [adr, rust, dependencies]
status: accepted
---

# ADR-002: Single Cargo Crate & Lean Dependency Set for `0.1.0`

## Context
The initial concept sketched an 11-crate workspace (`skillmchn-core`, `skillmchn-parser`, `skillmchn-engine`, etc.) and listed `serde_yaml`, `tokio`, `wasmtime`, and `schemars`.

## Decision
1. **Single Cargo crate (`skillmchn`)** with internal modules (`src/*.rs`). Split out `skillmchn-mcp` (`0.2.0`) and `skillmchn-wasm` (`0.3.0`) only when those subsystems are actually written.
2. **Use `serde-saphyr` (`default-features = false, features = ["deserialize"]`)** instead of deprecated `serde_yaml` / `serde_yml` (`RUSTSEC-2025-0068`).
3. **Omit `tokio`, `wasmtime`, and `schemars` from `0.1.0`.**
4. **Feature-gate `image` (`ops-image`, `png`/`jpeg`/`webp` only)** when added in Milestone 5 (not compiled in Milestone 1).

## Why
- Avoids premature trait abstraction and workspace boilerplate while interfaces stabilize.
- `serde-saphyr` is pure Rust (`forbid(unsafe_code)`), YAML 1.2 compliant, enforces resource budgets, and compiles out `!include` when `include_fs` is disabled.
- `0.1.0` workflows are synchronous and sequential; `tokio` adds async coloring and compile weight for zero gain.

## Trade-offs
- Internal module boundaries must still be kept clean inside `src/` so `0.2`/`0.3` extractions stay effortless.

## Related
- [[System Architecture]]
- [[Module Reference (Milestone 1)]]
- [[Future Roadmap & Deferred Features]]
