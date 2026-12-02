---
title: Open Architectural Questions
tags: [research, architecture, questions, pending]
status: pending-decisions
---

# Open Architectural Questions (Post-M2 / Pre-M3)

> **Distinction:** Questions 1–4 are **decided/active** in `0.1.0`; Questions 5–8 reflect **research-informed options pending user approval** before Milestones 3–5 and `0.2+`.

## Decided in `0.1.0` (Keep Stable)
1. **Workflow representation:** Strict YAML (`skillmchn.yaml`) lowered to typed IR (`serde-saphyr` + `{ ref }` / `{ path_join }` / `{ literal }`)—no custom DSL.
2. **Determinism split:** Deterministic ops/contracts in runtime; subjective reasoning/approvals in `agent`/`approval` handoffs.
3. **Core FS security:** Existing-parent `cap_std::fs::Dir` grants + intersection narrowing + `path_norm.rs` + create-only `0.1.0` commits ([[ADR-003 Defer overwrite-true to 0.2]]).
4. **Receipts:** Strict separation of `runtime_observed` facts vs `agent_claimed` responses; never claim `proven`.

## Open Questions & Pending Decisions
5. **External scripts & custom ops (`0.3.0+`):** Should third-party extensibility prioritize WASI 0.2/0.3 WIT components exclusively (`skillmchn-wasm`), or also offer an explicitly non-confined external host-command/container adapter?
6. **Temporal-style memoization in M3–M4:** Confirm persisting completed deterministic step outputs in `state.json` so `resume` never re-runs already-completed side effects.
7. **Primary distribution surface after CLI (`0.2.0`):** Prioritize `skillmchn-mcp` (MCP Tasks + Sampling + Form Elicitation) next, or an HTTP/JSON-RPC local service API?
8. **Product direction commitment:** Confirm **Direction A** (*structured skill execution runtime*) over Direction B (general distributed infra) and Direction C (NL-to-workflow compiler). See [[Agent Execution Niche & Market Analysis]].

## Related
- [[Agent Execution Niche & Market Analysis]]
- [[Adjacent Runtimes (AX, Temporal, OpenAI, Sandboxes)]]
- [[Future Roadmap & Deferred Features]]
