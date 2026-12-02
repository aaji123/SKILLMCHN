---
title: ADR-005 Rename SKILLVM to SKILLMCHN
tags: [adr, branding, identity]
status: accepted
---

# ADR-005: Rename Project Pre-1.0 from `SKILLVM` to `SKILLMCHN`

## Context
1. **Academic naming collision:** SJTU-IPADS published *Skill VM: Write Once, Run Everywhere Efficiently* (**SkVM**) at **ACM SOSP '26** (see [[SkVM (SOSP 2026) Comparison]]). Sharing the "Skill VM" name creates immediate confusion between an LLM-aware compiler/JIT optimizer (SkVM) and a capability-confined workflow runtime.
2. **Architectural honesty:** As established since pre-implementation audit, `0.1.0` is **not** a bytecode VM—it is a typed workflow interpreter and capability-enforced execution machine.

## Decision
Rename the project, crate, binary (`skillmchn`), manifest (`skillmchn.yaml`), schema identifiers (`skillmchn/v1`, `skillmchn/handoff/v1`, `skillmchn/receipt/v1`), and runtime directories (`.skillmchn`, `.skillmchn-stage`) to **SKILLMCHN** (pronounced *"skill machine"*) cleanly pre-1.0, without carrying legacy aliases.

Preserve local physical directory paths (`D:\Ohjelmointi\SKILLVM` and `SKILLVM VAULT`) for environment stability; the GitHub remote `origin` points to the renamed repository `https://github.com/aaji123/SKILLMCHN.git`.

## Related
- [[SkVM (SOSP 2026) Comparison]]
- [[Project Vision & Philosophy]]
- [[Agent Execution Niche & Market Analysis]]
