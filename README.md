# SKILLVM

> **Let agents reason. Let the runtime execute. Verify what happened.**

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](#license)
[![Stage](https://img.shields.io/badge/stage-Milestone%202%20Implemented-green.svg)](./ROADMAP.md)

**SKILLVM** is a lightweight, local-first Rust execution runtime for [Agent Skills (`agentskills.io`)](https://agentskills.io). Instead of forcing LLMs to improvise deterministic file operations via ad-hoc shell commands, SKILLVM lets skills declare typed, capability-confined workflows with pre/postconditions, staged writes with rollback, resumable agent reasoning handoffs, and structured execution receipts.

> **Current Status:** **Milestone 2 implemented** (`--version`, `validate`, `inspect`, `run` for `op`/`assert`, `cap-std` existing-parent capability intersection, `fs.glob`/`stat`/`read_text`/`sha256`, bounded `for_each`, `when`/`step_ran`, and GitHub synchronization). Staged writes/rollback (`M3`), resumable `agent`/`approval` handoffs (`M4`), and `ops-image` (`M5`) are scheduled next. See the [Obsidian Knowledge Base](./SKILLVM%20VAULT/Home.md) for living technical notes.

---

## What SKILLVM Is (and Is Not)

- **It IS:** A zero-daemon Rust interpreter for typed `skillvm/v1` workflows that upgrades standard `SKILL.md` packages with `cap-std` filesystem confinement, same-volume staged commits/rollback, and transport-agnostic pause/resume for agent decisions.
- **It is NOT:** Another agent framework, an MCP replacement, a container build system, a built-in LLM wrapper, or a custom bytecode VM.

---

## How It Extends `agentskills.io`

Existing `SKILL.md` **Knowledge skills** continue working unchanged. **Executable** and **Hybrid** skills simply add one file—`skillvm.yaml`—beside `SKILL.md`:

```text
image-optimizer/
├── SKILL.md          # Single source of truth for name, description & agent instructions
├── skillvm.yaml      # Typed workflow, capabilities, contracts & agent handoff steps
└── assets/           # Optional static resources
```

### Example (`skillvm.yaml` excerpt)

```yaml
schema: skillvm/v1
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
# Implemented in Milestones 1–2:
skillvm --version
skillvm validate ./examples/image-optimizer --json
skillvm inspect  ./examples/image-optimizer --json
skillvm run      ./examples/dir-inventory --input directory=./my_docs --allow-read ./my_docs --json

# Planned for Milestones 3–4 (staging/writes & agent handoffs):
skillvm run ./examples/image-optimizer --input directory=./assets --allow-read ./assets --allow-write ./assets
skillvm resume run_01J... --response ./handoff-response.json
```

### Development Automation & Git Workflow

```powershell
powershell -ExecutionPolicy Bypass -File scripts/verify.ps1                   # fmt, clippy -D warnings, tests, release build, CLI smoke & doc audit
powershell -ExecutionPolicy Bypass -File scripts/test-security.ps1            # security & M2 capability/junction regression tests
powershell -ExecutionPolicy Bypass -File scripts/check-docs.ps1               # root docs & Obsidian WikiLink integrity check
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action status       # branch, remote & vault tracking status
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action check        # pre-commit secret/artifact guard
powershell -ExecutionPolicy Bypass -File scripts/git-workflow.ps1 -Action verify-push  # verify origin matches local HEAD
```

---

## Project Documentation

| Document | Purpose |
|---|---|
| [`RESEARCH.md`](./RESEARCH.md) | Concept critique, disagreements with initial draft, standards/crate research (`agentskills.io`, MCP, `cap-std`, `serde-saphyr`, `in-toto`), and answers to the 13 research questions |
| [`ARCHITECTURE.md`](./ARCHITECTURE.md) | Single-crate Rust module layout, core data structures, state machine, `cap-std` security model, staging/rollback design, and handoff protocol |
| [`SPECIFICATION.md`](./SPECIFICATION.md) | Normative `skillvm/v1`, `skillvm/handoff/v1`, and `skillvm/receipt/v1` schemas, built-in ops, CLI exit codes, and complete `hello-checksum` + `image-optimizer` examples |
| [`ROADMAP.md`](./ROADMAP.md) | Tight `0.1.0` MVP boundary, Milestones M1–M5 with acceptance tests, security test matrix, honest 3-way benchmark plan, and `0.2`/`0.3` roadmap |
| [`PRE_IMPLEMENTATION_AUDIT.md`](./PRE_IMPLEMENTATION_AUDIT.md) | Pre-M1 feasibility audit and empirical findings from isolated Rust experiments |
| [`IMPOSSIBLE.md`](./IMPOSSIBLE.md) | OS/systems impossibilities, deferred boundaries, unverified targets, and resolved spec gaps |
| [`SKILLVM VAULT/Home.md`](./SKILLVM%20VAULT/Home.md) | Obsidian project knowledge base (architecture, ADRs, experiments, modules, automation, progress) |

---

## License

Proposed license: [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0).
