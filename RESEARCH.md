# SKILLMCHN (formerly SKILLVM) — Concept Critique, Niche Research & Architectural Decisions

> **Status:** Milestones 1–2 Implemented; Pre-Milestone 3 Niche Research Added (`2026-12-02`)  
> **Scope:** Technical evaluation of the initial proposal, external standards and Rust ecosystem crates, answers to the 13 initial open questions, and **Part 4**: deep analysis of the AI agent execution infrastructure niche (SkVM SOSP '26, Google Agent Executor, Temporal, OpenAI Agents SDK, LangGraph, DBOS, Dagger, MCP, WASI, sandboxes, Pydantic AI).  
> **Rename Note:** Renamed pre-1.0 from `SKILLVM` to **SKILLMCHN** ("skill machine") on `2026-12-02` to clarify its role as a structured workflow execution runtime and avoid collision with SJTU-IPADS's academic *SkVM* paper.

---

## 1. Concept Critique & Disagreements

The original SKILLMCHN concept identifies a real gap: today's Agent Skills are mostly prose plus ad-hoc scripts, which leaves determinism, permission enforcement, staged rollback, and structured auditability to each agent's own discretion. However, several assumptions and design proposals in the initial concept are either unrealistic, redundant, or prematurely complex.

### 1.1 The "VM" Misnomer & Dropping `compile`
- **Critique:** Calling the runtime a VM and exposing a `skillmchn compile` command implies bytecode generation, a register/stack machine, or AOT compilation. Yet the concept itself correctly states: *"Do NOT immediately build a custom bytecode VM... Interpret the intermediate representation in Rust."*
- **Decision:** Keep the project name **SKILLMCHN** as a brand, but be explicit that **0.1.0 is a typed workflow interpreter and capability-enforced execution runtime**, not a bytecode VM. Remove `skillmchn compile` from the 0.1.0 CLI. Static validation and IR lowering happen inside `skillmchn validate` and `skillmchn run`.

### 1.2 Eliminating `skill.yaml` + `workflow.yaml` Duplication
- **Critique:** The initial layout proposed `SKILL.md` + `skill.yaml` + `workflow.yaml`. That creates three places to keep skill `name`, `version`, `description`, and metadata synchronized—and directly conflicts with the official Agent Skills (`agentskills.io`) model where `SKILL.md` YAML frontmatter already owns `name`, `description`, `license`, `compatibility`, and `metadata`.
- **Decision:** `SKILL.md` remains the **single source of truth** for package identity and metadata. Executable and hybrid skills add **exactly one file**: `skillmchn.yaml` (schema `skillmchn/v1`). Neither `skill.yaml` nor a separate `workflow.yaml` exists.

### 1.3 Overlap with MCP, CWL, Dagger, Restate, and Windmill
- **Critique:** SKILLMCHN overlaps partially with MCP (Sampling, Elicitation, Tasks), CWL (declarative file-oriented DAGs), Dagger (content-addressed containerized pipelines), Restate (durable replay workflows), and Windmill (polyglot script orchestration with approvals). Trying to out-feature any of these engines would be futile.
- **Defensible Niche:** None of those systems combine all four properties in a **single zero-daemon local binary** that directly upgrades existing `SKILL.md` Agent Skills:
  1. **Direct `agentskills.io` extension** (`SKILL.md` + `skillmchn.yaml`).
  2. **OS-level `cap-std` capability confinement** for native operations (no Docker daemon or Kubernetes cluster required).
  3. **Same-volume staged writes with rollback** before any target directory is mutated.
  4. **Transport-agnostic resumable handoffs** (`WAITING_FOR_AGENT` / `WAITING_FOR_APPROVAL`) + receipts that strictly separate runtime-observed facts from agent-provided claims.

### 1.4 Cross-Platform Filesystem Transaction Reality
- **Critique:** The original concept assumes multi-file filesystem transactions with clean rollback work reliably across platforms. On real operating systems—and especially on Windows—that assumption breaks down in several ways:
  - Standard POSIX `rename()` atomically replaces an existing destination file on the same filesystem, whereas Win32 `MoveFileEx` requires `MOVEFILE_REPLACE_EXISTING` and routinely fails with `ERROR_SHARING_VIOLATION` if another handle is open or Windows Defender / Search Indexer momentarily locks a newly written file.
  - Renaming across volumes/drive letters (e.g., `C:\Users\...\Temp` to `D:\Projects\...`) is never atomic and fails for directory/file swaps.
  - On Windows, creating symlinks requires Administrator privileges or Developer Mode, and Win32 device namespaces (`CON`, `NUL`, `COM1`, trailing dots/spaces) create path-normalization pitfalls.
- **Decision:** Do not promise OS-level ACID filesystem transactions. Rename and implement the mechanism honestly as **Staged Writes with Best-Effort Atomic Commit & Backup-Based Rollback**:
  - Staging always happens inside a same-volume directory anchored to the granted `cap-std` root (`.skillmchn-stage/<run_id>/` via `cap-tempfile`).
  - Pre-commit failures (contract failures, execution errors, cancellation) guarantee 100% clean rollback because target files have not been touched yet.
  - Commit moves staged outputs into place (requiring explicit `overwrite: true` policy to replace existing files, creating backups first, and using bounded retry/backoff on Windows `ERROR_SHARING_VIOLATION` plus a commit journal). Power loss mid-commit is explicitly documented as a best-effort recovery boundary, not ACID.

### 1.5 Security Boundary Honesty
- **Critique:** A Rust process executing YAML-configured native operations is **not** a sandbox for untrusted arbitrary code. Furthermore, enforcing hard OS memory limits (`max_memory_mb`) inside a single Rust process without spawning OS-isolated cgroups/job objects or a WebAssembly runtime is unreliable—by the time an allocation fails or RSS spikes, the process can abort or OOM.
- **Decision:** Be completely transparent in 0.1.0:
  - **Enforced in 0.1.0:** Path and symlink confinement via `cap-std::fs::Dir`, YAML parser resource budgets (`serde-saphyr`), bounded `for_each` (`max_items`), step counts (`max_steps`), wall-clock deadline (`timeout_sec`), output byte caps (`max_output_bytes`), static input/capability pinning, and zero shell execution.
  - **Deferred to 0.3:** Untrusted extension code execution and instruction-fuel / hard linear-memory limits via `wasmtime` + WASI.

### 1.6 Cutting Premature Complexity (11 Crates, Premature Dependencies, CLI Drift)
- **Critique:** Proposing 11 crates (`skillmchn-core`, `skillmchn-parser`, `skillmchn-types`, `skillmchn-engine`, etc.), `tokio`, `wasmtime`, `schemars`, and `skillmchn verify` / `skillmchn benchmark` in 0.1.0 violates the rule against premature abstraction. Meanwhile, the original CLI list omitted `resume`, `status`, and `cancel`, which are mandatory for paused hybrid workflows!
- **Decision:**
  - **0.1.0 Workspace:** One Cargo crate (`skillmchn`) with internal modules. Split out `skillmchn-mcp` (0.2) and `skillmchn-wasm` (0.3) only when those boundaries exist in code.
  - **0.1.0 CLI:** `--version`, `validate`, `inspect`, `run`, `resume`, `status`, `cancel`. Drop `compile`, `verify`, and `benchmark` from the binary (benchmarks belong in an external `benchmarks/` harness).
  - **0.1.0 Dependencies:** Synchronous execution only (no `tokio`), no `wasmtime`, no `schemars`.

---

## 2. Standards & Ecosystem Research

This section separates **Established Facts** (verified against current specifications and ecosystem status) from **SKILLMCHN Recommendations**.

### 2.1 Official Agent Skills Specification (`agentskills.io`)

#### Established Facts
- Maintained at `agentskills.io` under the Linux Foundation's Agentic AI Foundation (AAIF), supported across major clients (Claude Code, Codex, Cursor, Gemini CLI, GitHub Copilot, VS Code).
- A skill is a directory named after the skill containing a mandatory `SKILL.md` file (YAML frontmatter + Markdown body) and optional `scripts/`, `references/`, and `assets/` directories.
- `SKILL.md` frontmatter fields:
  - `name` (required): max 64 chars, lowercase alphanumeric and hyphens (`a-z`, `0-9`, `-`), no leading/trailing hyphen, matching the parent directory name.
  - `description` (required): max 1024 chars summarizing what the skill does and when to trigger it.
  - `license` (optional): license name or file reference.
  - `compatibility` (optional): max 500 chars describing environment/system dependencies.
  - `metadata` (optional): arbitrary string key-value map (e.g., `author`, `version`).
  - `allowed-tools` (optional, experimental): space-separated string of pre-approved tools.
- Uses **progressive disclosure**: agents load `name` + `description` at discovery, read `SKILL.md` on activation, and read `references/` or invoke `scripts/` on demand.

#### SKILLMCHN Recommendations
- Adopt `SKILL.md` without modification as the mandatory package root so every SKILLMCHN package remains a valid `agentskills.io` skill.
- Classify packages into three modes automatically:
  - **Knowledge:** `SKILL.md` only.
  - **Executable:** `SKILL.md` + `skillmchn.yaml` (no `agent` or `approval` steps).
  - **Hybrid:** `SKILL.md` + `skillmchn.yaml` (contains at least one `agent` or `approval` step).
- Treat `SKILL.md`'s `allowed-tools` strictly as advisory/legacy for traditional agent hosts; SKILLMCHN runtime permissions come exclusively from `skillmchn.yaml` `capabilities` intersected with explicit host grants.

### 2.2 Model Context Protocol (MCP): Elicitation, Sampling & Tasks

#### Established Facts
- Modern MCP extends stateless tool calls with three primitives relevant to hybrid workflows:
  - **Sampling (`sampling/createMessage`):** Allows a server to request LLM reasoning from the host client mid-execution without holding its own API keys.
  - **Elicitation:** Lets a server pause and request structured input from the user via **Form mode** (JSON Schema validated by client UI; explicitly prohibited for secrets/credentials) or **URL mode** (redirecting to an external origin for sensitive flows).
  - **MCP Tasks:** Asynchronous job lifecycle (`tasks/get`, `tasks/update`, `tasks/cancel`) where a long-running task can transition to an `input_required` state and nest an elicitation request, bound to the creating principal.

#### SKILLMCHN Recommendations
- **Do not couple SKILLMCHN 0.1.0 to MCP.** A local CLI + JSON + disk-persisted `state.json` protocol works identically from Claude Code, Codex, Cursor, shell scripts, CI, or tests without running an MCP server.
- Design SKILLMCHN's `HandoffRequest` (`agent` step) and `ApprovalRequest` (`approval` step) with clean JSON schemas and explicit `run_id` state transitions so a future `skillmchn-mcp` adapter (0.2) maps directly:
  - SKILLMCHN `WAITING_FOR_AGENT` <-> MCP Tasks `input_required` + Sampling.
  - SKILLMCHN `WAITING_FOR_APPROVAL` <-> MCP Tasks `input_required` + Form-mode Elicitation.

### 2.3 Workflow Engines Comparison

#### Established Facts & Comparison

| System | Primary Domain | Local Runtime Footprint | Determinism Mechanism | Agent Handoffs | Capability FS & Staged Rollback |
|---|---|---|---|---|---|
| **CWL** (`cwltool`) | Scientific / bioinformatics DAGs | Python runner + Docker/Conda | Immutable inputs + container digests | None native | Container mounts; no cross-step workspace rollback |
| **Dagger** | CI/CD & build pipelines | CLI + BuildKit daemon (Docker) | Content-addressed BuildKit layer cache | None native | Container isolation; exports output dirs |
| **Restate** | Durable microservice workflows | Single server binary + SDK workers | Event journal + deterministic replay | Manual via durable promises/signals | App code uses ambient OS authority |
| **Windmill** | Internal polyglot script flows | Docker Compose + PostgreSQL | At-least-once DB step state; manual idempotency | Human approval UI; no native typed LLM schema handoff | Worker OS environment |
| **SKILLMCHN (0.1.0)** | Portable `SKILL.md` agent workflows | Single Rust CLI binary, zero daemon | Typed IR + pinned native ops + sorted globs | First-class `WAITING_FOR_AGENT` / `WAITING_FOR_APPROVAL` | `cap-std::fs::Dir` confinement + same-volume staged commit/rollback |

#### SKILLMCHN Recommendations
- Position SKILLMCHN explicitly as **local-first, zero-daemon execution infrastructure for Agent Skills**, not a distributed durable-execution server (Restate), container build engine (Dagger), or IDP (Windmill).

### 2.4 WASI 0.2 / 0.3, Wasmtime & `cap-std`

#### Established Facts
- **`cap-std`** (Bytecode Alliance) replaces ambient path-based `std::fs` calls with handle-relative operations anchored to `cap_std::fs::Dir`. On Linux it uses `openat2` (`RESOLVE_BENEATH`) to prevent symlink escapes at the kernel level; on Windows it emulates component-by-component handle-relative resolution and guards against Windows device namespace quirks (`CON`, `NUL`, `COM1`). `cap-tempfile` creates temporary files/directories anchored inside a `Dir`.
- **WASI 0.2 (Preview 2)** standardizes the WebAssembly Component Model and WIT interfaces, including `wasi:filesystem` mapped from host `cap-std` capability handles. **WASI 0.3 (Preview 3)** adds native component-level async (`async func`, `stream<T>`, `future<T>`).
- **Wasmtime** embeds both WASI 0.2/0.3 components and deterministic fuel metering (`consume_fuel`) plus memory limits.

#### SKILLMCHN Recommendations
- **Use `cap-std` + `cap-tempfile` directly in 0.1.0** for all native filesystem ops and staging. This gives real capability confinement immediately without the compile-time, binary-size, and WIT-tooling overhead of Wasmtime.
- **Defer `wasmtime` to 0.3** as an optional backend (`skillmchn-wasm`) specifically for untrusted third-party skill extensions.

### 2.5 Provenance & Attestations (`in-toto`)

#### Established Facts
- The **in-toto Attestation Framework** (`https://in-toto.io/Statement/v1`) wraps a `subject` (artifact names + SHA-256 digests), a `predicateType`, and a `predicate` in a DSSE envelope.
- **SLSA Provenance v1** summarizes build origin (`buildDefinition`, `runDetails`), whereas **in-toto Link predicates** capture step-by-step execution (`materials` hashes before a step, `products` hashes after, command/args).

#### SKILLMCHN Recommendations
- Keep 0.1.0 receipts (`skillmchn/receipt/v1`) lightweight JSON without DSSE signing keys or blockchain infrastructure, while structuring receipts with the same disciplined concepts: input/output SHA-256 digests (`materials`/`products` equivalent), step traces, and an explicit boundary between **`runtime_observed`** facts and **`agent_claimed`** payloads. This allows clean export to `in-toto` Statement/v1 JSON in 0.2.

### 2.6 Rust Crate Assessment

#### Established Facts
- **`serde_yaml`:** Officially deprecated and archived (`0.9.34+deprecated`, March 2024). Should not be used in new projects.
- **`serde_yml`:** Also deprecated/archived after soundness concerns (`RUSTSEC-2025-0068`). Avoid.
- **`yaml_serde`:** Active community fork of `serde_yaml` under The YAML Organization, still backed by `libyaml` C bindings. Best only for legacy drop-in migration.
- **`serde-saphyr`:** Pure-Rust YAML 1.2 Serde deserializer built on `saphyr-parser`, configured with `#![forbid(unsafe_code)]`, configurable parser resource budgets (mitigating billion-laughs/deep-nesting DoS), and source-snippet diagnostics.
- **`cap-std` & `cap-tempfile`:** Active Bytecode Alliance crates providing handle-relative capability FS and temp dirs.
- **`globset`:** Fast, non-backtracking glob matcher by BurntSushi (standard in `ripgrep`), safe against ReDoS.
- **`image`:** Pure-Rust image decoding/encoding codecs (PNG, JPEG, WebP) suitable for the MVP demo without native C library (`libvips`/`imagemagick`) installation friction.

#### SKILLMCHN Recommendations (0.1.0 Dependency Set)
- **Include:** `serde`, `serde_json`, `serde-saphyr`, `clap`, `thiserror`, `sha2`, `globset`, `cap-std`, `cap-tempfile`, `image`.
- **Omit in 0.1.0:** `serde_yaml`, `serde_yml`, `tokio` (workflows are sequential and synchronous), `wasmtime` (deferred to 0.3), `schemars` (JSON Schemas for `handoff/v1` and `receipt/v1` are generated directly from our small typed field specs).

---

## 3. Answers to the 13 Open Research Questions

1. **Does SKILLMCHN solve a problem existing workflow engines cannot already solve?**  
   Yes, at the intersection: existing engines either require heavy daemons/containers (Dagger, Windmill, CWL+Docker), require writing host code (Restate), or lack `agentskills.io` compatibility, `cap-std` capability confinement, staged workspace rollback, and typed agent pause/resume semantics in a single local binary.

2. **What is the smallest meaningful runtime abstraction?**  
   A **typed, sequential workflow of 4 step kinds (`op`, `assert`, `agent`, `approval`)** backed by pinned `cap-std` directory capabilities, same-volume staged writes, and a persisted `state.json` + `skillmchn/receipt/v1` report.

3. **Should skills be YAML-based or use a custom DSL?**  
   YAML (`skillmchn.yaml`, YAML 1.2 via `serde-saphyr`) with **structured typed references (`{ ref: ... }`) and a small typed AST for predicate expressions**—never unrestricted `${...}` string interpolation and never a Turing-complete custom language.

4. **Is a typed IR sufficient, or would a VM eventually provide meaningful advantages?**  
   A statically validated, typed IR interpreted in Rust is sufficient for 0.1.0 and 0.2. Only untrusted third-party compute justifies a VM—and for that, **Wasmtime/WASI** is vastly superior to inventing a custom bytecode VM.

5. **How should agent handoffs work across different agent platforms?**  
   Via a **transport-agnostic state machine on disk + JSON over stdout/stdin/files**. `skillmchn run` exits with code `2` (`WAITING_FOR_AGENT`) or `3` (`WAITING_FOR_APPROVAL`) and emits a self-contained JSON request; any agent or orchestrator resumes it via `skillmchn resume <run_id> --response <file|->`. MCP integration in 0.2 wraps this exact state machine.

6. **What does genuine execution portability require?**  
   Zero shell-out assumptions, normalized UTF-8 forward-slash relative paths inside capability roots, deterministic ordering (`fs.glob` sorted lexicographically), pinned pure-Rust built-ins (like `image`), and self-contained `SKILL.md` + `skillmchn.yaml` packages.

7. **How can filesystem transactions work reliably across platforms?**  
   Through **same-volume staging + two-phase commit + backup-based rollback**, never cross-volume temp dirs. Windows specifically requires bounded retry/backoff on `ERROR_SHARING_VIOLATION` during commit/backup swaps and explicit `overwrite: true` permission.

8. **What security guarantees can realistically be provided?**  
   In 0.1.0: path/symlink confinement (`cap-std`), explicit host-granted capabilities, YAML parser budgets, bounded loops/steps/timeouts/output bytes, tampered-skill detection on resume (SHA-256 fingerprint check), and strict agent-response schema validation. Not provided in 0.1.0: untrusted native/script sandboxing or hard OS memory limits.

9. **How should untrusted skill packages be handled?**  
   In 0.1.0, `skillmchn validate` and `skillmchn inspect` safely parse `SKILL.md` and `skillmchn.yaml` under `serde-saphyr` budgets without executing anything, showing exact requested capabilities and step graphs so a host/user can audit before granting `--allow-read`/`--allow-write`. Running untrusted custom code waits for Wasmtime/WASI in 0.3.

10. **How should SKILLMCHN coexist with existing Agent Skills conventions?**  
    By keeping `SKILL.md` 100% compliant with `agentskills.io` (Knowledge skills work as-is; Executable/Hybrid skills add `skillmchn.yaml` alongside `SKILL.md` without duplicating frontmatter).

11. **Should existing Python, JavaScript and Bash scripts eventually be supported?**  
    Not directly on the host in 0.1.0 (running arbitrary host scripts breaks portability and capability guarantees). Future support (0.3+) should target **WASI-compiled modules** or explicitly opted-in, unsandboxed external-tool adapters clearly labeled as breaking capability confinement.

12. **How can SKILLMCHN demonstrate measurable advantages over ordinary scripts?**  
    Through the 3-way benchmark in Milestone 5: measuring not just speed, but **agent context tokens saved**, **tool-call round-trips avoided**, **policy violations blocked**, **zero partial-write corruption on failure (rollback rate)**, and **identical execution across multiple agent harnesses**.

13. **What should the minimum interoperable skill specification contain?**  
    `SKILL.md` (`name`, `description`) + `skillmchn.yaml` (`schema: skillmchn/v1`, typed `inputs`, `outputs`, `capabilities`, bounded `limits`, `preconditions`/`postconditions`, and sequential `workflow` steps over `op`/`assert`/`agent`/`approval`), emitting `skillmchn/handoff/v1` pauses and `skillmchn/receipt/v1` receipts.

---

## 4. AI Agent Execution Infrastructure Niche Research (`2026-12-02`)

> **Epistemic Hygiene:** Every subsection below separates **Verified Facts** (from primary docs/papers searched `2026-12-02`) from **Interpretations**, **Unproven Hypotheses**, and **Approved vs Pending Decisions**.

### 4.1 Agent Skills Standard (`agentskills.io`, `microsoft/skills`)

#### Verified Facts
- **`agentskills.io`** and implementations like **`microsoft/skills`** package skills as directories containing `SKILL.md` (YAML frontmatter + Markdown) plus optional `scripts/`, `references/`, and `assets/`.
- Discovery uses progressive disclosure (loading `name` + `description` first, reading `SKILL.md` on match, fetching references/scripts on demand) and supports `.well-known/agent-skills/index.json` discovery plus SHA-256 package integrity checks.
- **Explicit safety rule in the spec:** Clients/harnesses **SHALL NOT automatically execute bundled `scripts/` by default** without proper context verification or user consent.
- **What the spec deliberately leaves unspecified:** How workflows are typed, how contracts/assertions are verified, how filesystem capabilities are enforced per-step, how multi-step runs pause/resume across processes, and how execution receipts are structured.

#### Interpretation & Complementarity
- **SKILLMCHN does not compete with `agentskills.io`:** `SKILL.md` stays the package root; `skillmchn.yaml` adds the **missing execution contract layer** alongside `SKILL.md` without forcing agents to improvise shell commands.

---

### 4.2 SkVM — *"Skill VM: Write Once, Run Everywhere Efficiently"* (SOSP '26)

- **Source:** Le Chen, Erhu Feng, Yubin Xia, Haibo Chen (SJTU-IPADS), accepted at **ACM SOSP '26** (`https://ipads.sjtu.edu.cn/zh/publications/sosp26-chen.pdf`).

#### Verified Facts
- **Problem tackled:** Plain-text `SKILL.md` packages behave inconsistently across heterogeneous LLMs and agent harnesses (`opencode`, `openclaw`, `hermes`), wasting tokens and latency.
- **Compilation & runtime architecture:**
  - Treats skills as programs and `(model, harness)` pairs as heterogeneous target hardware.
  - **Capability profiling (model/harness proficiency):** Measures how reliably a specific LLM+harness executes primitive reasoning/tool capabilities—producing a *Target Capability Profile*.
  - **Compile-time passes:** AOT capability-based compilation (generating model-adapted skill variants), **environment binding** (binding skills to target runtime scripts), and **concurrency extraction** (turning sequential steps into parallel tool calls).
  - **Runtime optimization:** **JIT code solidification** compiles hot dynamic conversational paths into deterministic streamlined routines; adaptive recompilation adjusts to recurrent patterns.
  - **Cross-platform hooks:** `AgentAdapter` interface with lifecycle hooks (`beforeLLM`, `afterLLM`, `afterTool`).
  - **Evaluation (SkillsBench):** Reported higher task completion across model scales, up to ~40% token reduction, and 19×–50× latency reduction on solidified hot paths.

#### Critical Distinction: SkVM's "Capabilities" vs SKILLMCHN's "Capabilities"

| Dimension | Academic **SkVM** (SJTU-IPADS, SOSP '26) | **SKILLMCHN** (This Project) |
|---|---|---|
| **Meaning of "Capability"** | **Model/harness proficiency** (what an LLM is smart/reliable enough to do) | **Object-capability security** (`cap-std` OS directory handles, `network: false`, `shell: false`) |
| **Input Artifact** | Natural-language `SKILL.md` + scripts | Typed `skillmchn/v1` YAML (`skillmchn.yaml`) + `SKILL.md` |
| **Core Mechanism** | LLM-aware AOT compiler + JIT code solidification + concurrency extraction | Zero-daemon Rust typed IR interpreter, pre-pinned FS confinement, contracts, staging |
| **What It Solves** | Cross-model portability & LLM latency/token waste | Deterministic execution, least-privilege FS isolation, rollback, typed pause/resume, receipts |
| **What It Does NOT Solve** | Least-privilege FS confinement, path traversal/ADS prevention, pre/postconditions, staged workspace rollback, fact-vs-claim receipts | Compiling arbitrary prose `SKILL.md` into code; optimizing LLM prompt/tool concurrency |

#### Interpretation & Opportunity
- Sharing the old `SKILLVM` name with SOSP '26's *SkVM* would have created immediate confusion. Renaming to **SKILLMCHN** eliminates that collision.
- **Complementary, not competing *(Hypothesis)*:** If an SkVM-style compiler or coding agent solidifies prose skills into structured workflows, `skillmchn.yaml` (`skillmchn/v1`) could serve as a **safe, sandboxed compilation target** rather than emitting raw host shell scripts.

---

### 4.3 Google Agent Executor (AX)

- **Source:** Google Cloud Blog (`https://cloud.google.com/blog/products/ai-machine-learning/agent-executor-googles-distributed-agent-runtime`).

#### Verified Facts
- Open-source distributed runtime (deployed on Kubernetes/GKE via *Agent Substrate*) treating agents as stateful long-running actors.
- Provides **durable event logs**, **memory & `/workspace` pod snapshotting** (scaling down idle pods while awaiting human input), **trajectory branching/checkpoints**, **gVisor/microVM isolation**, **single-writer session consistency**, and **connection recovery** (stream token backfilling).

#### Interpretation
- **Intended users:** Cloud platform teams running multi-tenant, long-lived hosted agent fleets on Kubernetes.
- **Division of responsibility:** SKILLMCHN must **not** rebuild Kubernetes snapshotting or distributed stream buffering. AX operates at the cloud pod/cluster layer; SKILLMCHN operates **inside** a single local workspace or container as a lightweight, auditable skill runner.

---

### 4.4 Temporal

- **Source:** `https://temporal.io/`

#### Verified Facts
- Distributed durable-execution platform built on **immutable event history**, **deterministic workflow replay**, **memoized Activities** (side-effect boundaries), **Signals/Timers** for human-in-the-loop waits, and automatic retry policies.
- Requires operating a Temporal cluster (plus Postgres/Cassandra persistence) and writing deterministic host code in an SDK.

#### Actionable Lessons for SKILLMCHN (Milestones 3–4)
- **Adopt:** **Step-output memoization** in `state.json`—completed deterministic steps are recorded and never re-executed upon `resume`; explicit side-effect boundaries (staged writes committed only after contracts pass).
- **Reject:** Temporal's server cluster, worker polling, and distributed event-history database.

---

### 4.5 OpenAI Agents SDK & Sandbox Execution (`tools-skills`)

- **Source:** `https://developers.openai.com/api/docs/guides/tools-skills`

#### Verified Facts
- Splits **Control Plane** (model loop, guardrails, session state via `MemorySession` / `SQLiteSession` / `RedisSession`) from **Execution Plane** (`shell` tool environments: `UnixLocalSandboxClient`, `DockerSandboxClient`, and OpenAI-hosted `container_auto`).
- Directly supports Agent Skills via `skill_reference` (hosted container) or local folder paths (`environment: { type: "local", skills: [...] }`).
- Note that `UnixLocalSandboxClient` on Linux runs with **host permissions** unless wrapped in Docker/macOS `sandbox-exec`.

#### Interpretation
- OpenAI's local shell execution leaves a gap on developer workstations (especially Windows and non-Docker local setups): either trust arbitrary shell commands with ambient user permissions or boot Docker. SKILLMCHN fills that exact local gap with **sub-millisecond `cap-std` confinement** and typed contracts—and could be invoked *by* an OpenAI Agents SDK tool without vendor lock-in.

---

### 4.6 Other Relevant Projects

| Project | Relevance to SKILLMCHN (Verified Facts) | Key Gap Relative to SKILLMCHN |
|---|---|---|
| **LangGraph** | Graph state machine with Postgres/SQLite checkpointers and `interrupt()` HIL. | Crashed nodes re-run from the top unless idempotent; no `agentskills.io` skill confinement or FS rollback. |
| **DBOS** | Embedded library committing workflow steps to Postgres/SQLite ACID transactions. | Requires developer application code + DB; no declarative skill package or OS FS capability layer. |
| **Dagger** | Programmable CI/CD DAGs over BuildKit containers with content-addressed caching. | Requires Docker/BuildKit daemon; built for container builds, not local workspace hybrid skill handoffs. |
| **MCP** | Bi-directional tool/resource protocol with Sampling, Form/URL Elicitation, and Tasks. | Transport & capability discovery protocol, not an execution/staging/contract runtime. |
| **WASI 0.2/0.3 & Component Model** | Capability-oriented WebAssembly (`wasi:filesystem` via `cap-std`) + async streams. | Execution sandbox for compiled Wasm guests—ideal **0.3 extension backend** for SKILLMCHN, not a workflow orchestrator. |
| **E2B / Daytona / gVisor** | Firecracker microVMs (E2B), container dev workspaces (Daytona), user-space kernels (gVisor). | Coarse-grained VM/container compute sandboxes for arbitrary LLM shell/code; heavy compared to native local ops, no typed workflow contracts. |
| **Pydantic AI** | Type-safe Python agent framework delegating durability to Temporal, DBOS, Prefect, or Restate. | Python-only application framework; no `SKILL.md` capability-confined local skill runtime. |

---

### 4.7 Critical Answers: Market & Positioning (6 Questions)

1. **Does a distinct category for structured AI skill execution runtimes actually exist?**  
   **No established standalone category exists yet**—today the market splits into *packaging* (`agentskills.io`), *cloud sandboxes* (E2B, Daytona, OpenAI `container_auto`, AX), *app-code durable orchestrators* (Temporal, DBOS, Restate, LangGraph), and *academic LLM compilers* (SkVM). The local, zero-daemon, capability-confined structured-skill layer sits in the gap between `SKILL.md` and full VM sandboxes.
2. **Are users already solving this problem today?**  
   Yes, roughly—by letting coding agents run bash/Python scripts inside Docker containers, cloud microVMs, or directly on host machines with coarse "approve bash command" prompts.
3. **What is the unsolved problem?**  
   `agentskills.io` skills today have **no portable way to enforce least-privilege filesystem boundaries, validate typed contracts/invariants, stage-and-rollback local workspace edits, pause/resume cleanly across agent harnesses, and emit fact-vs-claim receipts** without booting containers or writing custom host code.
4. **Who would realistically use SKILLMCHN?**  
   - *Primary (short term):* Skill authors & individual power developers packaging repeatable file/data workflows for Claude Code, Codex, Cursor, or Copilot.
   - *Secondary (medium term):* Agent harness/framework builders and platform teams embedding a safe local execution tool (CLI / Rust lib / MCP server) instead of giving agents raw shell access for routine tasks.
5. **Form factor:**  
   **CLI binary + embeddable Rust library first (`0.1.0`)**, expanding to **MCP server (`0.2.0`)**—not a heavyweight cloud service.
6. **Why choose SKILLMCHN instead of DIY Python/Bash scripts?**  
   Only when tasks involve **multi-step workspace mutations, strict directory boundaries, pre/postconditions, or agent/human approval pauses**. For one-off trivial scripts, DIY remains simpler (acknowledged openly in `ROADMAP.md` benchmarks).

---

### 4.8 Critical Answers: Technical Direction (9 Questions)

1. **Workflow representation:** Keep **YAML (`skillmchn.yaml`) parsed strictly into a typed IR** (`serde-saphyr` + `Budget` + `{ ref }`/`{ path_join }`/`{ literal }`). Avoid inventing a custom Turing-complete DSL.
2. **Execution model:** Keep deterministic ops/assertions/contracts in the runtime; keep subjective evaluation, ambiguous interpretation, and approvals in explicit `agent`/`approval` handoffs.
3. **External execution:** Keep `0.1.0` strictly confined to built-in Rust ops (`shell: false`). In `0.3.0+`, support **WASI 0.2/0.3 components** (`skillmchn-wasm`) as the primary extensible sandbox; any future host command adapter must be explicitly opt-in and marked non-confined.
4. **Permissions:** Current existing-parent `cap-std` grants + intersection narrowing + `path_norm.rs` are strong for filesystem ops (`0.1.0`). Beyond FS, WASI + Fuel (`0.3.0`) is needed for CPU/memory/network capabilities.
5. **Durability:** Adopt Temporal/DBOS's **step memoization** lesson inside `state.json` (M4) and WAL-before-move (`commit_wal.json`) in M3, staying single-node local.
6. **Extensibility:** Rust `Op` trait internally (`0.1.0`), progressing to WASI WIT components (`0.3.0`) so third-party extensions don't require recompiling `skillmchn`.
7. **Agent integration:** CLI + JSON (`0.1.0`) -> `skillmchn-mcp` (`0.2.0`); defer HTTP API unless an explicit server use case emerges.
8. **Receipts:** A receipt genuinely proves (locally observed) skill SHA-256, granted `cap-std` roots, deterministic op traces, file digests, and contract pass/fail—**never** that an LLM's judgment was "correct" (`agent_claimed` stays strictly segregated).
9. **Portability:** Deterministic across Windows/Linux/macOS for pure-Rust ops, sorted globs, normalized `/` paths, and create-only commits; Windows `ERROR_SHARING_VIOLATION` locks and Developer-Mode symlinks remain OS-specific realities documented in `IMPOSSIBLE.md`.

---

### 4.9 Differentiator Stress-Test & Positioning

| Proposed Differentiator | Truly Unique? | Offered Elsewhere? | Feasible (`0.1.0`)? | Matters to Users? | Core vs Extension |
|---|---|---|---|---|---|
| Structured contracts (`pre`/`postconditions`, `assert`) | Partial | CWL/code asserts | Yes (M1–M3) | High (reliability) | **Core** |
| Typed I/O & `{ ref }` without `${...}` | Partial | Dagger/CWL/Pydantic | **Implemented (M1)** | Medium-High | **Core** |
| Runtime-enforced `cap-std` FS permissions (no Docker) | **Strong** | WASI/containers only | **Implemented (M2)** | **Very High** | **Core** |
| Deterministic registered ops | Partial | Scripts/Wasm | **Implemented (M2)** | High | **Core** |
| Agent-independent execution (`exit 2`/`3` + `resume`) | **Strong** | MCP Tasks (server-bound) | Yes (M4) | High | **Core** |
| Execution limits (`max_items`, `exec_timeout_sec`, `max_output_bytes`) | Partial | Temporal/containers | **Implemented (M2)** | Medium-High | **Core** |
| Same-volume staged writes & clean pre-commit rollback | **Strong** | DBOS (DB), not local FS | Yes (M3) | **Very High** | **Core** |
| Fact-vs-claim receipts (`runtime_observed` vs `agent_claimed`) | **Strong** | in-toto (builds only) | Yes (M3) | Medium-High (audit) | **Core** |
| Lightweight zero-daemon local Rust binary | **Strong** | Most rivals need daemons/VMs | **Implemented (M1–M2)** | **Very High** | **Core** |

**Refined Positioning Statement:**
> **SKILLMCHN is a local-first, zero-daemon Rust runtime for AI agent skills, turning structured workflows into capability-confined, contract-checked, observable executions.**

---

### 4.10 Product Directions Evaluation

| Dimension | **Direction A: Structured Skill Execution Runtime** | **Direction B: General Agent Execution Infra** | **Direction C: Skill Compiler & Optimizer (SkVM-like)** |
|---|---|---|---|
| **What it is** | Executes agent/author-supplied `skillmchn.yaml` workflows with `cap-std`, staging, contracts, handoffs, receipts. | General runtime for arbitrary scripts, cloud sandboxes, services, and distributed workers. | Analyzes prose `SKILL.md`, compiles/optimizes workflows per LLM & harness. |
| **Technical Complexity** | Low–Medium (fits current single crate). | Very High (containers/VMs, queues, auth, cluster ops). | High (LLM evals, AST synthesis, profiling). |
| **Competitive Pressure** | Low–Medium (clear local `agentskills.io` niche). | Extreme (Temporal, AX, E2B, Daytona, Docker, OpenAI hosted). | Rising (SJTU SkVM SOSP '26 + major lab harnesses). |
| **Fit with Current Code** | **100% aligned** with M1–M2 (`cap-std`, `ir.rs`, `engine.rs`). | Requires throwing away zero-daemon simplicity. | Orthogonal; could sit *above* SKILLMCHN later. |
| **Viable for Independent OSS?** | **Yes** | No (infra maintenance trap) | Partial (research-heavy) |

**Recommendation *(Pending User Confirmation)*:** Commit to **Direction A (Structured Skill Execution Runtime)** for `0.1.0`–`0.3.0`. Keep natural-language-to-workflow compilation (Direction C) strictly out of scope as a consumer/producer boundary: external tools or agents may emit `skillmchn.yaml`, while SKILLMCHN remains the deterministic, verifiable execution machine.
