---
title: Open Architectural Questions
tags: [research, architecture, questions, pending]
status: pending-decisions
---

# Open Architectural Questions (Post-M4 / Pre-M5)

> **Distinction:** Questions 1–6 are **decided/implemented** in `0.1.0` ([[ADR-006 Direction A & Create-Only WAL Commits]], [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]]); Questions 7–8 remain open for `0.2+` / `0.3+`.

## Decided in `0.1.0` (Keep Stable)
1. **Workflow representation:** Strict YAML (`skillmchn.yaml`) lowered to typed IR (`serde-saphyr` + `{ ref }` / `{ path_join }` / `{ literal }`)—no custom DSL; conditional references retain `{ step_ran: "<id>" }`.
2. **Determinism split:** Deterministic ops/contracts in runtime; subjective reasoning/approvals in `agent`/`approval` handoffs.
3. **Core FS security:** Existing-parent `cap_std::fs::Dir` grants + intersection narrowing + `path_norm.rs` + create-only `OpenOptions::create_new(true)` WAL commits (`0.1.0`; [[ADR-003 Defer overwrite-true to 0.2]]).
4. **Receipts:** Three-tier separation of `runtime_observed`, `operation_reported`, and `agent_claimed`; use `enforced`/`validated`/`failed`/`not_run`, never `proven`.
5. **Product direction commitment:** Committed to **Direction A** (*Structured Skill Execution Runtime*) per [[ADR-006 Direction A & Create-Only WAL Commits]].
6. **Temporal-style step memoization & OS lock ownership (Implemented in M4):** Completed step outputs, input hashes, and staged file digests persist in `state.json` (`skillmchn/state/v1`), guarded by OS kernel `File::try_lock()` on `resume.lock` and run-scoped `recover_single_run_transaction`. See [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]].

## Open Questions (`0.2.0+` / `0.3.0+`)
7. **External scripts & custom ops (`0.3.0+`):** Should third-party extensibility prioritize WASI 0.2/0.3 WIT components exclusively (`skillmchn-wasm`), or also offer an explicitly non-confined external host-command/container adapter?
8. **Primary distribution surface after CLI (`0.2.0`):** Prioritize `skillmchn-mcp` (MCP Tasks + Sampling + Form Elicitation) next, or an HTTP/JSON-RPC local service API?

## Related
- [[Agent Execution Niche & Market Analysis]]
- [[Adjacent Runtimes (AX, Temporal, OpenAI, Sandboxes)]]
- [[Future Roadmap & Deferred Features]]
