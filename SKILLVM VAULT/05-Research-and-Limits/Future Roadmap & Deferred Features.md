---
title: Future Roadmap & Deferred Features
tags: [roadmap, future, mcp, wasm]
status: planned
---

# Future Roadmap & Deferred Features

## Version 0.1.0 (Current Target)
- M1: Package loader, `serde-saphyr` parser, `path_norm.rs`, typed IR + `when`-skip flow validation, `validate`/`inspect` CLI (**current milestone**).
- M2–M5: Sequential runtime, `cap-std` enforcement, `.skillmchn-stage` + WAL create-only commit, resumable `agent`/`approval` handoffs, feature-gated `ops-image`, 3-way benchmark harness.

## Version 0.2.0 — Overwrite Commits, MCP & Attestations
- Re-introduce `overwrite: true` backup-and-restore commit mode + `skillmchn recover <run_id>` WAL recovery.
- Extract `skillmchn-mcp` crate mapping `WAITING_FOR_AGENT` -> MCP Sampling + Tasks and `WAITING_FOR_APPROVAL` -> MCP Form Elicitation + Tasks.
- Optional export of `skillmchn/receipt/v1` to `in-toto` Statement v1 JSON.

## Version 0.3.0 — Wasmtime / WASI Extension Backend
- Extract `skillmchn-wasm` using `wasmtime` + WASI 0.2/0.3 Component Model (`wasi:filesystem` mapped from `cap-std` grants), fuel metering, and hard linear-memory limits for untrusted third-party extensions and `scripts/`.

## Related
- [[ADR-002 Single Crate & Dependencies]]
- [[ADR-003 Defer overwrite-true to 0.2]]
- Root roadmap: `../ROADMAP.md`
