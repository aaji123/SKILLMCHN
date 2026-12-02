# SKILLVM — Concept Critique, Standards Research & Architectural Decisions

> **Status:** Concept & Architecture Review (Pre-0.1.0)  
> **Scope:** Independent technical evaluation of the initial SKILLVM proposal, verification of external standards and Rust ecosystem crates, and answers to the 13 open research questions.

---

## 1. Concept Critique & Disagreements

The original SKILLVM concept identifies a real gap: today's Agent Skills are mostly prose plus ad-hoc scripts, which leaves determinism, permission enforcement, staged rollback, and structured auditability to each agent's own discretion. However, several assumptions and design proposals in the initial concept are either unrealistic, redundant, or prematurely complex.

### 1.1 The "VM" Misnomer & Dropping `compile`
- **Critique:** Calling the runtime a VM and exposing a `skillvm compile` command implies bytecode generation, a register/stack machine, or AOT compilation. Yet the concept itself correctly states: *"Do NOT immediately build a custom bytecode VM... Interpret the intermediate representation in Rust."*
- **Decision:** Keep the project name **SKILLVM** as a brand, but be explicit that **0.1.0 is a typed workflow interpreter and capability-enforced execution runtime**, not a bytecode VM. Remove `skillvm compile` from the 0.1.0 CLI. Static validation and IR lowering happen inside `skillvm validate` and `skillvm run`.

### 1.2 Eliminating `skill.yaml` + `workflow.yaml` Duplication
- **Critique:** The initial layout proposed `SKILL.md` + `skill.yaml` + `workflow.yaml`. That creates three places to keep skill `name`, `version`, `description`, and metadata synchronized—and directly conflicts with the official Agent Skills (`agentskills.io`) model where `SKILL.md` YAML frontmatter already owns `name`, `description`, `license`, `compatibility`, and `metadata`.
- **Decision:** `SKILL.md` remains the **single source of truth** for package identity and metadata. Executable and hybrid skills add **exactly one file**: `skillvm.yaml` (schema `skillvm/v1`). Neither `skill.yaml` nor a separate `workflow.yaml` exists.

### 1.3 Overlap with MCP, CWL, Dagger, Restate, and Windmill
- **Critique:** SKILLVM overlaps partially with MCP (Sampling, Elicitation, Tasks), CWL (declarative file-oriented DAGs), Dagger (content-addressed containerized pipelines), Restate (durable replay workflows), and Windmill (polyglot script orchestration with approvals). Trying to out-feature any of these engines would be futile.
- **Defensible Niche:** None of those systems combine all four properties in a **single zero-daemon local binary** that directly upgrades existing `SKILL.md` Agent Skills:
  1. **Direct `agentskills.io` extension** (`SKILL.md` + `skillvm.yaml`).
  2. **OS-level `cap-std` capability confinement** for native operations (no Docker daemon or Kubernetes cluster required).
  3. **Same-volume staged writes with rollback** before any target directory is mutated.
  4. **Transport-agnostic resumable handoffs** (`WAITING_FOR_AGENT` / `WAITING_FOR_APPROVAL`) + receipts that strictly separate runtime-observed facts from agent-provided claims.

### 1.4 Cross-Platform Filesystem Transaction Reality
- **Critique:** The original concept assumes multi-file filesystem transactions with clean rollback work reliably across platforms. On real operating systems—and especially on Windows—that assumption breaks down in several ways:
  - Standard POSIX `rename()` atomically replaces an existing destination file on the same filesystem, whereas Win32 `MoveFileEx` requires `MOVEFILE_REPLACE_EXISTING` and routinely fails with `ERROR_SHARING_VIOLATION` if another handle is open or Windows Defender / Search Indexer momentarily locks a newly written file.
  - Renaming across volumes/drive letters (e.g., `C:\Users\...\Temp` to `D:\Projects\...`) is never atomic and fails for directory/file swaps.
  - On Windows, creating symlinks requires Administrator privileges or Developer Mode, and Win32 device namespaces (`CON`, `NUL`, `COM1`, trailing dots/spaces) create path-normalization pitfalls.
- **Decision:** Do not promise OS-level ACID filesystem transactions. Rename and implement the mechanism honestly as **Staged Writes with Best-Effort Atomic Commit & Backup-Based Rollback**:
  - Staging always happens inside a same-volume directory anchored to the granted `cap-std` root (`.skillvm-stage/<run_id>/` via `cap-tempfile`).
  - Pre-commit failures (contract failures, execution errors, cancellation) guarantee 100% clean rollback because target files have not been touched yet.
  - Commit moves staged outputs into place (requiring explicit `overwrite: true` policy to replace existing files, creating backups first, and using bounded retry/backoff on Windows `ERROR_SHARING_VIOLATION` plus a commit journal). Power loss mid-commit is explicitly documented as a best-effort recovery boundary, not ACID.

### 1.5 Security Boundary Honesty
- **Critique:** A Rust process executing YAML-configured native operations is **not** a sandbox for untrusted arbitrary code. Furthermore, enforcing hard OS memory limits (`max_memory_mb`) inside a single Rust process without spawning OS-isolated cgroups/job objects or a WebAssembly runtime is unreliable—by the time an allocation fails or RSS spikes, the process can abort or OOM.
- **Decision:** Be completely transparent in 0.1.0:
  - **Enforced in 0.1.0:** Path and symlink confinement via `cap-std::fs::Dir`, YAML parser resource budgets (`serde-saphyr`), bounded `for_each` (`max_items`), step counts (`max_steps`), wall-clock deadline (`timeout_sec`), output byte caps (`max_output_bytes`), static input/capability pinning, and zero shell execution.
  - **Deferred to 0.3:** Untrusted extension code execution and instruction-fuel / hard linear-memory limits via `wasmtime` + WASI.

### 1.6 Cutting Premature Complexity (11 Crates, Premature Dependencies, CLI Drift)
- **Critique:** Proposing 11 crates (`skillvm-core`, `skillvm-parser`, `skillvm-types`, `skillvm-engine`, etc.), `tokio`, `wasmtime`, `schemars`, and `skillvm verify` / `skillvm benchmark` in 0.1.0 violates the rule against premature abstraction. Meanwhile, the original CLI list omitted `resume`, `status`, and `cancel`, which are mandatory for paused hybrid workflows!
- **Decision:**
  - **0.1.0 Workspace:** One Cargo crate (`skillvm`) with internal modules. Split out `skillvm-mcp` (0.2) and `skillvm-wasm` (0.3) only when those boundaries exist in code.
  - **0.1.0 CLI:** `--version`, `validate`, `inspect`, `run`, `resume`, `status`, `cancel`. Drop `compile`, `verify`, and `benchmark` from the binary (benchmarks belong in an external `benchmarks/` harness).
  - **0.1.0 Dependencies:** Synchronous execution only (no `tokio`), no `wasmtime`, no `schemars`.

---

## 2. Standards & Ecosystem Research

This section separates **Established Facts** (verified against current specifications and ecosystem status) from **SKILLVM Recommendations**.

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

#### SKILLVM Recommendations
- Adopt `SKILL.md` without modification as the mandatory package root so every SKILLVM package remains a valid `agentskills.io` skill.
- Classify packages into three modes automatically:
  - **Knowledge:** `SKILL.md` only.
  - **Executable:** `SKILL.md` + `skillvm.yaml` (no `agent` or `approval` steps).
  - **Hybrid:** `SKILL.md` + `skillvm.yaml` (contains at least one `agent` or `approval` step).
- Treat `SKILL.md`'s `allowed-tools` strictly as advisory/legacy for traditional agent hosts; SKILLVM runtime permissions come exclusively from `skillvm.yaml` `capabilities` intersected with explicit host grants.

### 2.2 Model Context Protocol (MCP): Elicitation, Sampling & Tasks

#### Established Facts
- Modern MCP extends stateless tool calls with three primitives relevant to hybrid workflows:
  - **Sampling (`sampling/createMessage`):** Allows a server to request LLM reasoning from the host client mid-execution without holding its own API keys.
  - **Elicitation:** Lets a server pause and request structured input from the user via **Form mode** (JSON Schema validated by client UI; explicitly prohibited for secrets/credentials) or **URL mode** (redirecting to an external origin for sensitive flows).
  - **MCP Tasks:** Asynchronous job lifecycle (`tasks/get`, `tasks/update`, `tasks/cancel`) where a long-running task can transition to an `input_required` state and nest an elicitation request, bound to the creating principal.

#### SKILLVM Recommendations
- **Do not couple SKILLVM 0.1.0 to MCP.** A local CLI + JSON + disk-persisted `state.json` protocol works identically from Claude Code, Codex, Cursor, shell scripts, CI, or tests without running an MCP server.
- Design SKILLVM's `HandoffRequest` (`agent` step) and `ApprovalRequest` (`approval` step) with clean JSON schemas and explicit `run_id` state transitions so a future `skillvm-mcp` adapter (0.2) maps directly:
  - SKILLVM `WAITING_FOR_AGENT` <-> MCP Tasks `input_required` + Sampling.
  - SKILLVM `WAITING_FOR_APPROVAL` <-> MCP Tasks `input_required` + Form-mode Elicitation.

### 2.3 Workflow Engines Comparison

#### Established Facts & Comparison

| System | Primary Domain | Local Runtime Footprint | Determinism Mechanism | Agent Handoffs | Capability FS & Staged Rollback |
|---|---|---|---|---|---|
| **CWL** (`cwltool`) | Scientific / bioinformatics DAGs | Python runner + Docker/Conda | Immutable inputs + container digests | None native | Container mounts; no cross-step workspace rollback |
| **Dagger** | CI/CD & build pipelines | CLI + BuildKit daemon (Docker) | Content-addressed BuildKit layer cache | None native | Container isolation; exports output dirs |
| **Restate** | Durable microservice workflows | Single server binary + SDK workers | Event journal + deterministic replay | Manual via durable promises/signals | App code uses ambient OS authority |
| **Windmill** | Internal polyglot script flows | Docker Compose + PostgreSQL | At-least-once DB step state; manual idempotency | Human approval UI; no native typed LLM schema handoff | Worker OS environment |
| **SKILLVM (0.1.0)** | Portable `SKILL.md` agent workflows | Single Rust CLI binary, zero daemon | Typed IR + pinned native ops + sorted globs | First-class `WAITING_FOR_AGENT` / `WAITING_FOR_APPROVAL` | `cap-std::fs::Dir` confinement + same-volume staged commit/rollback |

#### SKILLVM Recommendations
- Position SKILLVM explicitly as **local-first, zero-daemon execution infrastructure for Agent Skills**, not a distributed durable-execution server (Restate), container build engine (Dagger), or IDP (Windmill).

### 2.4 WASI 0.2 / 0.3, Wasmtime & `cap-std`

#### Established Facts
- **`cap-std`** (Bytecode Alliance) replaces ambient path-based `std::fs` calls with handle-relative operations anchored to `cap_std::fs::Dir`. On Linux it uses `openat2` (`RESOLVE_BENEATH`) to prevent symlink escapes at the kernel level; on Windows it emulates component-by-component handle-relative resolution and guards against Windows device namespace quirks (`CON`, `NUL`, `COM1`). `cap-tempfile` creates temporary files/directories anchored inside a `Dir`.
- **WASI 0.2 (Preview 2)** standardizes the WebAssembly Component Model and WIT interfaces, including `wasi:filesystem` mapped from host `cap-std` capability handles. **WASI 0.3 (Preview 3)** adds native component-level async (`async func`, `stream<T>`, `future<T>`).
- **Wasmtime** embeds both WASI 0.2/0.3 components and deterministic fuel metering (`consume_fuel`) plus memory limits.

#### SKILLVM Recommendations
- **Use `cap-std` + `cap-tempfile` directly in 0.1.0** for all native filesystem ops and staging. This gives real capability confinement immediately without the compile-time, binary-size, and WIT-tooling overhead of Wasmtime.
- **Defer `wasmtime` to 0.3** as an optional backend (`skillvm-wasm`) specifically for untrusted third-party skill extensions.

### 2.5 Provenance & Attestations (`in-toto`)

#### Established Facts
- The **in-toto Attestation Framework** (`https://in-toto.io/Statement/v1`) wraps a `subject` (artifact names + SHA-256 digests), a `predicateType`, and a `predicate` in a DSSE envelope.
- **SLSA Provenance v1** summarizes build origin (`buildDefinition`, `runDetails`), whereas **in-toto Link predicates** capture step-by-step execution (`materials` hashes before a step, `products` hashes after, command/args).

#### SKILLVM Recommendations
- Keep 0.1.0 receipts (`skillvm/receipt/v1`) lightweight JSON without DSSE signing keys or blockchain infrastructure, while structuring receipts with the same disciplined concepts: input/output SHA-256 digests (`materials`/`products` equivalent), step traces, and an explicit boundary between **`runtime_observed`** facts and **`agent_claimed`** payloads. This allows clean export to `in-toto` Statement/v1 JSON in 0.2.

### 2.6 Rust Crate Assessment

#### Established Facts
- **`serde_yaml`:** Officially deprecated and archived (`0.9.34+deprecated`, March 2024). Should not be used in new projects.
- **`serde_yml`:** Also deprecated/archived after soundness concerns (`RUSTSEC-2025-0068`). Avoid.
- **`yaml_serde`:** Active community fork of `serde_yaml` under The YAML Organization, still backed by `libyaml` C bindings. Best only for legacy drop-in migration.
- **`serde-saphyr`:** Pure-Rust YAML 1.2 Serde deserializer built on `saphyr-parser`, configured with `#![forbid(unsafe_code)]`, configurable parser resource budgets (mitigating billion-laughs/deep-nesting DoS), and source-snippet diagnostics.
- **`cap-std` & `cap-tempfile`:** Active Bytecode Alliance crates providing handle-relative capability FS and temp dirs.
- **`globset`:** Fast, non-backtracking glob matcher by BurntSushi (standard in `ripgrep`), safe against ReDoS.
- **`image`:** Pure-Rust image decoding/encoding codecs (PNG, JPEG, WebP) suitable for the MVP demo without native C library (`libvips`/`imagemagick`) installation friction.

#### SKILLVM Recommendations (0.1.0 Dependency Set)
- **Include:** `serde`, `serde_json`, `serde-saphyr`, `clap`, `thiserror`, `sha2`, `globset`, `cap-std`, `cap-tempfile`, `image`.
- **Omit in 0.1.0:** `serde_yaml`, `serde_yml`, `tokio` (workflows are sequential and synchronous), `wasmtime` (deferred to 0.3), `schemars` (JSON Schemas for `handoff/v1` and `receipt/v1` are generated directly from our small typed field specs).

---

## 3. Answers to the 13 Open Research Questions

1. **Does SKILLVM solve a problem existing workflow engines cannot already solve?**  
   Yes, at the intersection: existing engines either require heavy daemons/containers (Dagger, Windmill, CWL+Docker), require writing host code (Restate), or lack `agentskills.io` compatibility, `cap-std` capability confinement, staged workspace rollback, and typed agent pause/resume semantics in a single local binary.

2. **What is the smallest meaningful runtime abstraction?**  
   A **typed, sequential workflow of 4 step kinds (`op`, `assert`, `agent`, `approval`)** backed by pinned `cap-std` directory capabilities, same-volume staged writes, and a persisted `state.json` + `skillvm/receipt/v1` report.

3. **Should skills be YAML-based or use a custom DSL?**  
   YAML (`skillvm.yaml`, YAML 1.2 via `serde-saphyr`) with **structured typed references (`{ ref: ... }`) and a small typed AST for predicate expressions**—never unrestricted `${...}` string interpolation and never a Turing-complete custom language.

4. **Is a typed IR sufficient, or would a VM eventually provide meaningful advantages?**  
   A statically validated, typed IR interpreted in Rust is sufficient for 0.1.0 and 0.2. Only untrusted third-party compute justifies a VM—and for that, **Wasmtime/WASI** is vastly superior to inventing a custom bytecode VM.

5. **How should agent handoffs work across different agent platforms?**  
   Via a **transport-agnostic state machine on disk + JSON over stdout/stdin/files**. `skillvm run` exits with code `2` (`WAITING_FOR_AGENT`) or `3` (`WAITING_FOR_APPROVAL`) and emits a self-contained JSON request; any agent or orchestrator resumes it via `skillvm resume <run_id> --response <file|->`. MCP integration in 0.2 wraps this exact state machine.

6. **What does genuine execution portability require?**  
   Zero shell-out assumptions, normalized UTF-8 forward-slash relative paths inside capability roots, deterministic ordering (`fs.glob` sorted lexicographically), pinned pure-Rust built-ins (like `image`), and self-contained `SKILL.md` + `skillvm.yaml` packages.

7. **How can filesystem transactions work reliably across platforms?**  
   Through **same-volume staging + two-phase commit + backup-based rollback**, never cross-volume temp dirs. Windows specifically requires bounded retry/backoff on `ERROR_SHARING_VIOLATION` during commit/backup swaps and explicit `overwrite: true` permission.

8. **What security guarantees can realistically be provided?**  
   In 0.1.0: path/symlink confinement (`cap-std`), explicit host-granted capabilities, YAML parser budgets, bounded loops/steps/timeouts/output bytes, tampered-skill detection on resume (SHA-256 fingerprint check), and strict agent-response schema validation. Not provided in 0.1.0: untrusted native/script sandboxing or hard OS memory limits.

9. **How should untrusted skill packages be handled?**  
   In 0.1.0, `skillvm validate` and `skillvm inspect` safely parse `SKILL.md` and `skillvm.yaml` under `serde-saphyr` budgets without executing anything, showing exact requested capabilities and step graphs so a host/user can audit before granting `--allow-read`/`--allow-write`. Running untrusted custom code waits for Wasmtime/WASI in 0.3.

10. **How should SKILLVM coexist with existing Agent Skills conventions?**  
    By keeping `SKILL.md` 100% compliant with `agentskills.io` (Knowledge skills work as-is; Executable/Hybrid skills add `skillvm.yaml` alongside `SKILL.md` without duplicating frontmatter).

11. **Should existing Python, JavaScript and Bash scripts eventually be supported?**  
    Not directly on the host in 0.1.0 (running arbitrary host scripts breaks portability and capability guarantees). Future support (0.3+) should target **WASI-compiled modules** or explicitly opted-in, unsandboxed external-tool adapters clearly labeled as breaking capability confinement.

12. **How can SKILLVM demonstrate measurable advantages over ordinary scripts?**  
    Through the 3-way benchmark in Milestone 5: measuring not just speed, but **agent context tokens saved**, **tool-call round-trips avoided**, **policy violations blocked**, **zero partial-write corruption on failure (rollback rate)**, and **identical execution across multiple agent harnesses**.

13. **What should the minimum interoperable skill specification contain?**  
    `SKILL.md` (`name`, `description`) + `skillvm.yaml` (`schema: skillvm/v1`, typed `inputs`, `outputs`, `capabilities`, bounded `limits`, `preconditions`/`postconditions`, and sequential `workflow` steps over `op`/`assert`/`agent`/`approval`), emitting `skillvm/handoff/v1` pauses and `skillvm/receipt/v1` receipts.
