# SKILLMCHN

> **Pronounced:** *"skill machine"* — **Let agents reason. Let the runtime execute. Verify what happened.**

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](#license)
[![Stage](https://img.shields.io/badge/stage-Milestone%204%20Implemented-green.svg)](./ROADMAP.md)

**SKILLMCHN** is a local-first, zero-daemon Rust runtime for [Agent Skills (`agentskills.io`)](https://agentskills.io) (Direction A: Structured Skill Execution Runtime), turning typed structured workflows into capability-confined, contract-checked, observable executions.

> **Current Status:** **Milestones 1–4 implemented** (`--version`, `validate`, `inspect`, `run`, `resume`, `status`, `cancel`, `cap-std` existing-parent capability intersection, `fs.glob`/`stat`/`read_text`/`sha256`/`write_text`, same-volume `.skillmchn-stage/<run_id>/` WAL-before-move commits, versioned durable `skillmchn/state/v1`, OS-locked `resume.lock`, memoization with crash-window safety, `agent`/`approval` handoffs, three-tier `skillmchn/receipt/v1` receipts, and GitHub synchronization). Feature-gated `ops-image` and the 3-way benchmark harness (`M5`) remain scheduled next. See the [Obsidian Knowledge Base](./SKILLVM%20VAULT/Home.md) for living technical notes.
>
> **Project Rename Note:** Previously named **SKILLVM**; renamed pre-1.0 to **SKILLMCHN** on `2026-12-02` to clarify its role as an execution machine for structured skills and avoid naming collision with SJTU-IPADS's academic *SkVM* paper. The local workspace folder (`D:\Ohjelmointi\SKILLVM`) and Obsidian vault folder (`SKILLVM VAULT`) retain their physical directory names for environment stability; the GitHub repository is hosted at `https://github.com/aaji123/SKILLMCHN.git`.

---

## What SKILLMCHN Is (and Is Not)

- **It IS:** A zero-daemon Rust interpreter for typed `skillmchn/v1` workflows that upgrades standard `SKILL.md` packages with `cap-std` filesystem confinement, same-volume staged commits/rollback (`M3`), and transport-agnostic pause/resume for agent decisions (`M4`).
- **It is NOT:** Another agent framework, an MCP replacement, a container/microVM cloud sandbox (like E2B/Daytona/Agent Executor), a distributed orchestrator (like Temporal), or a natural-language-to-code compiler (like academic SkVM).

---

## How It Extends `agentskills.io`

Existing `SKILL.md` **Knowledge skills** continue working unchanged. **Executable** and **Hybrid** skills simply add one file—`skillmchn.yaml`—beside `SKILL.md`:

```text
image-optimizer/
├── SKILL.md          # Single source of truth for name, description & agent instructions
├── skillmchn.yaml    # Typed workflow, capabilities, contracts & agent handoff steps
└── assets/           # Optional static resources
```

### Example (`skillmchn.yaml` excerpt)

```yaml
schema: skillmchn/v1
version: "1.0.0"

inputs:
  directory: { type: path, required: true }
  max_width: { type: integer, default: 2048 }

capabilities:
  filesystem:
    read: [{ ref: input.directory }]
    write: [{ path_join: [{ ref: input.directory }, "optimized"] }]
    overwrite: false
  network: false
  shell: false

workflow:
  - id: discover
    op: fs.glob
    inputs:
      root: { ref: input.directory }
      pattern: "**/*.{png,jpg,jpeg,webp}"

  - id: optimize
    op: image.optimize
    for_each: { list: { ref: step.discover.files }, max_items: 500 }
    inputs:
      source: { ref: item }
      dest_dir: { path_join: [{ ref: input.directory }, "optimized"] }
      base_dir: { ref: input.directory }
      max_width: { ref: input.max_width }

  - id: assess_quality
    agent:
      task: "Review original vs optimized images and judge visual acceptability."
      inputs: { optimized: { ref: step.optimize.items } }
      output_schema:
        acceptable: { type: boolean, required: true }
        explanation: { type: string, required: true }
```

### CLI Workflow

```powershell
# Implemented in Milestones 1–4:
skillmchn --version
skillmchn validate ./examples/image-optimizer --json
skillmchn inspect  ./examples/image-optimizer --json
skillmchn run      ./examples/dir-inventory --input directory=./my_docs --allow-read ./my_docs --json
skillmchn run      ./examples/hello-checksum --input file=./my_docs/a.txt --input out_file=./out/checksum.txt --allow-read ./my_docs --allow-write ./out --json
skillmchn status   run_01J... --json
skillmchn resume   run_01J... --response ./handoff-response.json --json
skillmchn cancel   run_01J... --json

# Planned for Milestone 5 (feature-gated `ops-image` on ./examples/image-optimizer):
skillmchn run ./examples/image-optimizer --input directory=./assets --allow-read ./assets --allow-write ./assets --json
```

### Development Automation & Git Workflow

```powershell
powershell -ExecutionPolicy Bypass -File scripts/verify.ps1                   # fmt, clippy -D warnings, tests, release build, CLI smoke & doc/name audit
powershell -ExecutionPolicy Bypass -File scripts/test-security.ps1            # security & M2 capability/junction regression tests
powershell -ExecutionPolicy Bypass -File scripts/check-docs.ps1               # root docs, obsolete-name guard & Obsidian WikiLink integrity check
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action status       # branch, remote & vault tracking status
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action check        # pre-commit secret/artifact guard
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action verify-push  # verify origin matches local HEAD
```

---

## Project Documentation

| Document | Purpose |
|---|---|
| [`RESEARCH.md`](./RESEARCH.md) | Standards/crate research (`agentskills.io`, MCP, `cap-std`, `serde-saphyr`, `in-toto`) **plus** `2026-12-02` niche analysis (SkVM SOSP '26, Google Agent Executor, Temporal, OpenAI Agents SDK, LangGraph/DBOS/Dagger/WASI/sandboxes, product directions) |
| [`ARCHITECTURE.md`](./ARCHITECTURE.md) | Single-crate Rust module layout, core data structures, state machine, `cap-std` security model, staging/rollback design, and handoff protocol |
| [`SPECIFICATION.md`](./SPECIFICATION.md) | Normative `skillmchn/v1`, `skillmchn/handoff/v1`, and `skillmchn/receipt/v1` schemas, built-in ops, CLI exit codes, and complete `hello-checksum` + `image-optimizer` examples |
| [`ROADMAP.md`](./ROADMAP.md) | Tight `0.1.0` MVP boundary, Milestones M1–M5 with acceptance tests, security test matrix, honest 3-way benchmark plan, and clearly separated unapproved research recommendations |
| [`PRE_IMPLEMENTATION_AUDIT.md`](./PRE_IMPLEMENTATION_AUDIT.md) | Pre-M1 feasibility audit and empirical findings from isolated Rust experiments |
| [`IMPOSSIBLE.md`](./IMPOSSIBLE.md) | OS/systems impossibilities, deferred boundaries, verified/unverified targets, and resolved spec gaps |
| [`SKILLVM VAULT/Home.md`](./SKILLVM%20VAULT/Home.md) | Obsidian project knowledge base (architecture, ADRs, niche research, experiments, modules, automation, progress) |

---

## License

Proposed license: [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0).
