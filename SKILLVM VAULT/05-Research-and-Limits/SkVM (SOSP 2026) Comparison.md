---
title: SkVM (SOSP 2026) Comparison
tags: [research, skvm, sosp26, comparison]
status: verified-2026-12-02
---

# SkVM (SOSP '26) vs SKILLMCHN

- **Primary Source:** Le Chen, Erhu Feng, Yubin Xia, Haibo Chen (SJTU-IPADS), *"Skill VM: Write Once, Run Everywhere Efficiently"*, **ACM SOSP '26** (`https://ipads.sjtu.edu.cn/zh/publications/sosp26-chen.pdf`).

## Verified Facts About SkVM
- Treats natural-language `SKILL.md` skills as programs and `(model, agent harness)` pairs as heterogeneous processors.
- **Capability profiling:** Profiles *model/harness proficiency* across primitive abilities to compile model-adapted skill variants.
- **Compile-time passes:** AOT capability-based compilation, environment binding to target scripts, and concurrency extraction (parallel tool calls).
- **Runtime optimization:** JIT *code solidification* (turning hot conversational paths into streamlined deterministic routines), adaptive recompilation, and `AgentAdapter` hooks (`beforeLLM`, `afterLLM`, `afterTool`) across `opencode`, `openclaw`, and `hermes`.
- **Evaluated on SkillsBench:** Demonstrated improved completion rates, up to ~40% token savings, and 19×–50× latency speedups on solidified hot paths.

## Crucial Distinction: Two Meanings of "Capability"
- **SkVM "Capabilities":** LLM/harness *proficiency* ("can this model handle parallel tool calls or complex decomposition?").
- **SKILLMCHN "Capabilities":** Object-capability *security* (`cap-std` directory handles, intersection grants, `network: false`, `shell: false`).

## What SkVM Does NOT Attempt to Solve (Where SKILLMCHN Focuses)
- Least-privilege OS filesystem confinement (NTFS ADS, traversal, junctions).
- Staged writes with pre-commit contract verification and clean rollback.
- Transport-independent `skillmchn/handoff/v1` pause/resume + fact-vs-claim receipts.

## Potential Synergy *(Unproven Hypothesis)*
An SkVM-style compiler or agent optimizer could emit `skillmchn.yaml` (`skillmchn/v1`) as a **verifiable, sandboxed solidification target** instead of raw shell scripts.

## Related
- [[ADR-005 Rename SKILLVM to SKILLMCHN]]
- [[Agent Execution Niche & Market Analysis]]
- [[Security Model & Threat Analysis]]
