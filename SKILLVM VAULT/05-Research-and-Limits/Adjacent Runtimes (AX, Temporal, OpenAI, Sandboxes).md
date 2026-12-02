---
title: Adjacent Runtimes (AX, Temporal, OpenAI, Sandboxes)
tags: [research, temporal, agent-executor, openai, wasi, sandboxes]
status: verified-2026-12-02
---

# Adjacent Runtimes & Infrastructure Comparison

> **Sources Checked `2026-12-02`:** Google Cloud Agent Executor blog, `temporal.io`, `developers.openai.com/api/docs/guides/tools-skills`, `agentskills.io`, `microsoft/skills`. See `../RESEARCH.md` §4.1–§4.6 for full citations.

## Runtime & Sandbox Matrix

| System | Layer / Paradigm | Durability & Recovery | Isolation Model | Relationship to SKILLMCHN |
|---|---|---|---|---|
| **Google Agent Executor (AX)** | Distributed Kubernetes (*Agent Substrate*) runtime | Durable event log, memory & `/workspace` pod snapshots, trajectory branching, single-writer consistency | gVisor / microVMs | Cloud pod layer; SKILLMCHN stays local-first zero-daemon and does not duplicate K8s snapshotting |
| **Temporal** | Distributed event-history replay cluster | Immutable event log, deterministic workflow replay, memoized Activities, Signals | App worker processes | Adopt **step-output memoization** in `state.json` (M3–M4); reject server cluster |
| **OpenAI Agents SDK (`tools-skills`)** | Harness + `shell` tool (`local`, `Docker`, hosted `container_auto`) | `Memory`/`SQLite`/`Redis` sessions + container/workspace disk retention | `sandbox-exec` (macOS), ambient host (Linux local), Docker, hosted container | SKILLMCHN fills the missing fine-grained local `cap-std` FS confinement without Docker |
| **DBOS / LangGraph / Pydantic AI** | App-code durability (Postgres/SQLite) or typed agent orchestration | ACID step commits (DBOS) or node checkpointers (LangGraph; re-runs interrupted node) | Host process | Developer app frameworks, not `SKILL.md` capability runtimes |
| **Dagger** | Container CI/CD DAGs (BuildKit) | Content-addressed layer cache | Docker/BuildKit containers | Heavy build daemon; lacks local hybrid agent pause/resume |
| **E2B / Daytona / gVisor** | Disposable compute sandboxes | VM/workspace snapshots | Firecracker / containers / user-space kernel | Coarse sandboxes for arbitrary LLM code; complementary to SKILLMCHN's typed contracts |
| **WASI 0.2/0.3** | Capability-oriented WebAssembly Component Model | Host-managed | Linear memory + fuel + `cap-std` WASI FS | Target **0.3 extension backend** (`skillmchn-wasm`) |

## Related
- [[Agent Execution Niche & Market Analysis]]
- [[Execution Model & State Machine]]
- [[Future Roadmap & Deferred Features]]
