---
title: Core Concepts & Terminology
tags: [overview, glossary]
status: active
---

# Core Concepts & Terminology

## Skill Classification (`agentskills.io` Compatible)
- **Knowledge Skill:** Directory containing `SKILL.md` only. Validated against `agentskills.io` frontmatter rules; not executable via `skillmchn run`.
- **Executable Skill:** `SKILL.md` + `skillmchn.yaml` (`schema: skillmchn/v1`) with deterministic `op` and `assert` steps only.
- **Hybrid Skill:** `SKILL.md` + `skillmchn.yaml` containing one or more `agent` or `approval` handoff steps.

## Verification Terminology (Strict Distinction)
- **`validated`:** A contract (`preconditions`, `postconditions`, `assert`), schema, or input check ran and passed.
- **`enforced`:** The runtime actively blocked a policy violation (e.g., capability denial, path traversal, ADS rejection).
- **`proven`:** Reserved strictly for formal mathematical proof — **never** used in SKILLMCHN receipts or docs for runtime checks.

## Key Artifacts & Schemas
- **Workflow Schema (`skillmchn/v1`):** Typed inputs/outputs, capability declarations, resource limits, contracts, and steps (`op`, `assert`, `agent`, `approval`). See [[Language & Schema Design]].
- **Handoff Envelope (`skillmchn/handoff/v1`):** JSON request emitted when pausing (`exit 2` or `exit 3`) and response accepted by `resume`. See [[Execution Model & State Machine]].
- **Execution Receipt (`skillmchn/receipt/v1`):** Final JSON report separating `runtime_observed` facts from `agent_claimed` payloads.

## Related
- [[Project Vision & Philosophy]]
- [[ADR-001 Single-File skillmchn.yaml]]
