---
title: Agent Execution Niche & Market Analysis
tags: [research, niche, positioning, product]
status: active-review
---

# Agent Execution Niche & Market Analysis

> **Research Date:** `2026-12-02` | **Canonical Detail:** `../RESEARCH.md` Part 4  
> **Epistemic Status:** Market structure is **observed**; SKILLMCHN positioning & Direction A recommendation are **proposed (pending user confirmation)**.

## Where SKILLMCHN Fits
The AI agent ecosystem currently splits across four layers:
1. **Skill Packaging (`agentskills.io`, `microsoft/skills`):** Standardizes `SKILL.md` progressive disclosure, `.well-known/agent-skills/index.json`, and SHA-256 integrity, while explicitly forbidding default auto-execution of `scripts/`. Leaves typed workflow execution, permissions, and receipts unspecified.
2. **Cloud / Container Compute Sandboxes (E2B, Daytona, gVisor, OpenAI `container_auto`, Google AX):** Heavy isolation for running arbitrary LLM-generated bash/Python code.
3. **App-Code Durable Orchestrators (Temporal, DBOS, Restate, LangGraph, Pydantic AI):** Durable execution for developer-written application workflows, typically requiring clusters, databases, or host code.
4. **LLM-Aware Skill Compilers ([[SkVM (SOSP 2026) Comparison|SkVM]]):** Optimize prose skills across heterogeneous LLM+harness targets.

**The Underserved Local Gap *(Interpretation)*:** A zero-daemon local runtime that upgrades `SKILL.md` with typed contracts, `cap-std` object-capability confinement, staged rollback, transport-agnostic pause/resume, and fact-vs-claim receipts—without booting Docker or running a Temporal cluster.

## Refined Positioning Statement *(Proposed)*
> **SKILLMCHN is a local-first, zero-daemon Rust runtime for AI agent skills, turning structured workflows into capability-confined, contract-checked, observable executions.**

## Three Product Directions Evaluated
- **Direction A — Structured Skill Execution Runtime *(Recommended)*:** Execute agent/author-supplied `skillmchn.yaml` workflows with `cap-std`, contracts, staging, and handoffs. Fits existing M1–M2 code 100%; avoids infrastructure bloat.
- **Direction B — General Agent Execution Infra:** Competing head-on with Temporal, Google AX, E2B, and Daytona. Rejected as unsustainable for an independent OSS project.
- **Direction C — Natural-Language Skill Compiler (SkVM-like):** Deferred/orthogonal; external compilers or agents may emit `skillmchn.yaml` later without baking an LLM compiler into `skillmchn`.

## Related
- [[SkVM (SOSP 2026) Comparison]]
- [[Adjacent Runtimes (AX, Temporal, OpenAI, Sandboxes)]]
- [[Open Architectural Questions]]
- [[ADR-005 Rename SKILLVM to SKILLMCHN]]
