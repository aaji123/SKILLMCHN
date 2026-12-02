# SKILLMCHN — Language, Package & Protocol Specification (v0.1.0)

> **Schema Versions:** Workflow `skillmchn/v1` | Handoff `skillmchn/handoff/v1` | Receipt `skillmchn/receipt/v1`

---

## 1. Skill Package Format & Agent Skills Compatibility

SKILLMCHN extends the official **Agent Skills** (`agentskills.io`) directory format without altering or duplicating `SKILL.md`.

### 1.1 Directory Layout

```text
my-skill/
├── SKILL.md          # Required (agentskills.io frontmatter + Markdown instructions)
├── skillmchn.yaml      # Optional: present for Executable and Hybrid skills
├── assets/           # Optional: static templates, sample files, schemas
├── references/       # Optional: on-demand documentation for agent context
├── scripts/          # Optional: legacy/manual scripts (ignored by SKILLMCHN 0.1.0 runtime)
└── tests/            # Optional: skill test fixtures
```

### 1.2 Skill Classification

| Skill Type | Files Present | Runtime Behavior |
|---|---|---|
| **Knowledge** | `SKILL.md` only | Validated as an `agentskills.io` skill; `skillmchn inspect` reports `kind: knowledge`. Not executable by `skillmchn run`. |
| **Executable** | `SKILL.md` + `skillmchn.yaml` (no `agent` or `approval` steps) | Runs deterministically to `COMPLETED` or `ROLLED_BACK` without pausing. |
| **Hybrid** | `SKILL.md` + `skillmchn.yaml` (one or more `agent` / `approval` steps) | Runs deterministic steps in SKILLMCHN and pauses (`exit 2` or `exit 3`) for agent/human input. |

### 1.3 `SKILL.md` Rules & Single Source of Truth

`SKILL.md` owns skill identity and human metadata (`name`, `description`, `license`, `compatibility`, `metadata`, optional `allowed-tools`). `skillmchn.yaml` **must not** redefine `name` or `description`.

- `name`: required, `1..=64` chars, `[a-z0-9-]`, no leading/trailing hyphen, must match the package directory name.
- `description`: required, `1..=1024` chars.
- `compatibility`: optional, `<=500` chars.

### 1.4 Deterministic Skill Fingerprint

Every load computes `sha256:<lowercase-hex>` canonically over:
1. Normalized UTF-8 bytes (`\r\n` -> `\n`) of `SKILL.md`.
2. Normalized UTF-8 bytes of `skillmchn.yaml` (if present).
3. Sorted relative paths and raw bytes of all files under `assets/` (if present).

---

## 2. Workflow Schema (`skillmchn/v1`)

### 2.1 Top-Level Keys

```yaml
schema: skillmchn/v1          # Required, must equal "skillmchn/v1"
version: "1.0.0"            # Optional workflow semver string
inputs: { ... }             # Optional map of InputSpec
outputs: { ... }            # Optional map of OutputSpec
capabilities: { ... }       # Optional CapabilityRequest (defaults to no FS/network/shell)
limits: { ... }             # Optional ExecutionLimits (defaults applied)
preconditions: [ ... ]      # Optional list of ContractRule
workflow: [ ... ]           # Required non-empty list of Step
postconditions: [ ... ]     # Optional list of ContractRule
```

### 2.2 Type System

Supported types:
- Primitives: `string`, `integer` (64-bit signed), `float` (64-bit IEEE, finite), `boolean`, `path` (normalized UTF-8 forward-slash path).
- Composites: `list<T>` (e.g., `list<path>`, `list<object>`), `object` (with `fields` map).

`InputSpec` fields:
- `type` (required)
- `required` (boolean, default `false`)
- `default` (value matching `type`)
- `min`, `max` (numeric bounds for `integer`/`float`)
- `enum` (allowed values list)

### 2.3 Typed Data References (No String Interpolation)

Unrestricted `"${...}"` string interpolation is **forbidden**. All dynamic values use explicit typed structures:

| Form | Meaning | Example |
|---|---|---|
| `{ ref: input.<name> }` | Declared workflow input | `{ ref: input.max_width }` |
| `{ ref: step.<id>.<field> }` | Named field from step `<id>` output | `{ ref: step.discover.files }` |
| `{ ref: step.<id>.items }` | Collected output objects of a `for_each` step | `{ ref: step.optimize.items }` |
| `{ ref: item }` | Current element inside `for_each` or `all`/`any` | `{ ref: item }` |
| `{ ref: item.<field> }` | Field on current `object` element | `{ ref: item.output }` |
| `{ ref: item_index }` | Zero-based `integer` index inside `for_each` | `{ ref: item_index }` |
| `{ path_join: [ <expr>, ... ] }` | Safely joins path segments (`/`-normalized) | `{ path_join: [{ ref: input.directory }, "optimized"] }` |
| `{ literal: <value> }` | Escapes a literal object containing `"ref"` or `"path_join"` keys | `{ literal: { ref: "custom_data" } }` |

Strict parsing rules: `{ ref: ... }`, `{ path_join: ... }`, and `{ literal: ... }` must contain **only** that single key; unexpected sibling keys are rejected at parse time (exit `4`).

### 2.4 Capabilities & Limits

```yaml
capabilities:
  filesystem:
    read:
      - { ref: input.directory }
    write:
      - { path_join: [{ ref: input.directory }, "optimized"] }
    overwrite: false   # Must be false in 0.1.0 (create-only commits; overwrite: true deferred to 0.2.0)
  network: false       # Must be false in 0.1.0
  shell: false         # Must be false in 0.1.0

limits:
  max_steps: 50                 # Default: 50 (workflow step definitions executed)
  max_items: 1000               # Default: 1000 (upper bound per for_each)
  max_total_iterations: 5000    # Default: 5000 (cumulative for_each iterations per run)
  exec_timeout_sec: 120         # Default: 120 (active runtime budget, excludes pause time)
  handoff_timeout_sec: 3600     # Default: 3600 (wall-clock expiry while paused for agent/approval)
  max_output_bytes: 10485760    # Default: 10 MiB total serialized/staged text output
```

Capability path expressions may reference **only** literals, `path_join`, and `input.<name>` values so all host grants are pinned before execution starts. Host grants (`--allow-read`, `--allow-write`) must reference existing parent directories; manifest capabilities may reference files or not-yet-existing subdirectories inside those granted directories.

### 2.5 Workflow Step Kinds

Every step has `id` (unique `[a-z0-9_]+`), optional `when: <Expr>`, optional `for_each: { list: <ValueSource>, max_items: <int> }`, and optional `assertions: [ <ContractRule> ]`.

1. **`op` step:** Executes a built-in deterministic operation.
   ```yaml
   - id: discover
     op: fs.glob
     inputs:
       root: { ref: input.directory }
       pattern: "**/*.{png,jpg,jpeg,webp}"
   ```
2. **`assert` step:** Evaluates a predicate contract; failure triggers `ROLLED_BACK`.
   ```yaml
   - id: assert_found
     assert:
       condition: { gt: [{ ref: step.discover.count }, 0] }
       message: "No supported images found in directory"
   ```
3. **`agent` step:** Pauses (`WAITING_FOR_AGENT`, exit `2`) and requests typed JSON from the calling agent.
   ```yaml
   - id: assess_quality
     agent:
       task: "Evaluate whether optimized images retain acceptable visual quality."
       inputs:
         originals: { ref: step.inspect_originals.items }
         optimized: { ref: step.optimize.items }
       output_schema:
         acceptable: { type: boolean, required: true }
         explanation: { type: string, required: true }
   ```
4. **`approval` step:** Pauses (`WAITING_FOR_APPROVAL`, exit `3`) for explicit human/host sign-off (`{ "approved": bool, "comment"?: string }`). `for_each` is not permitted on `agent` or `approval` steps in 0.1.0 to avoid N interactive round-trips per item.

### 2.6 Predicate Expression AST

Used in `when`, `preconditions`, `postconditions`, `assert.condition`, and step `assertions`:

- **Comparisons:** `eq: [a, b]`, `ne: [a, b]`, `lt: [a, b]`, `lte: [a, b]`, `gt: [a, b]`, `gte: [a, b]`
- **Boolean:** `and: [e1, ...]`, `or: [e1, ...]`, `not: e`
- **Functions:**
  - `len: <list_or_string_expr>` -> `integer`
  - `exists: <path_expr>` -> `boolean` (checks staged workspace first, then granted read root)
  - `is_within: { path: <path_expr>, root: <path_expr> }` -> `boolean`
  - `all: { list: <ref>, predicate: <expr> }` -> `boolean` (binds `item`; `list` must use `{ ref: ... }`)
  - `any: { list: <ref>, predicate: <expr> }` -> `boolean` (binds `item`; `list` must use `{ ref: ... }`)
  - `step_ran: <step_id>` -> `boolean` (true iff prior step `<step_id>` executed rather than being skipped by `when`)

`ContractRule` format: `{ condition: <Expr>, message: <string> }`.

**Flow-safety rule for `when`:** Referencing outputs of a `when`-guarded step `A` from `outputs`, `postconditions`, or any downstream step `B` is rejected during static validation unless `B`'s `when` requires `{ step_ran: "A" }` (top-level or conjunctive `and`).

---

## 3. Built-In Operation Catalog (0.1.0)

| Op | Inputs | Outputs | Capability & Staging |
|---|---|---|---|
| `fs.glob` | `root: path`, `pattern: string` | `files: list<path>`, `count: integer` | `read` on `root`; sorted lexicographically |
| `fs.stat` | `path: path` | `exists: boolean`, `size_bytes: integer`, `is_file: boolean` | `read` on parent; sees staged writes |
| `fs.read_text` | `path: path` | `content: string`, `size_bytes: integer` | `read`; bounded by `max_output_bytes` |
| `fs.write_text` | `path: path`, `content: string` | `path: path`, `bytes_written: integer` | `write`; staged only |
| `fs.sha256` | `path: path` | `sha256: string` | `read`; sees staged writes |
| `image.inspect` | `path: path` | `path: path`, `width: integer`, `height: integer`, `format: string`, `size_bytes: integer` | `read`; pure-Rust decode header |
| `image.optimize` | `source: path`, `dest_dir: path`, `max_width: integer`, optional `base_dir: path` | `source: path`, `output: path`, `original_bytes: integer`, `optimized_bytes: integer`, `width: integer`, `height: integer` | `read` on `source`, `write` on `dest_dir`; staged only; preserves relative path under `base_dir` if provided and errors on duplicate staged destination |
| `image.validate` | `path: path` | `path: path`, `valid: boolean`, `width: integer`, `height: integer`, `size_bytes: integer` | `read` (or staged output); full decode check |

---

## 4. CLI Interface & Exit Codes

### 4.1 Commands (0.1.0)

```text
skillmchn --version
skillmchn validate <skill_dir> [--json]
skillmchn inspect  <skill_dir> [--json]
skillmchn run      <skill_dir> [--input key=val]... [--input-file path.json]
                 [--allow-read dir]... [--allow-write dir]...
                 [--state-dir dir] [--json]
skillmchn resume   <run_id> [--response <file|->] [--state-dir dir] [--json]
skillmchn status   <run_id> [--state-dir dir] [--json]
skillmchn cancel   <run_id> [--state-dir dir] [--json]
```

### 4.2 Exit Codes

| Code | Meaning | Stdout Payload (`--json` or handoff) |
|---|---|---|
| `0` | Completed | `ExecutionReceipt` (`status: "completed"`) |
| `1` | Failed / Rolled back / Approval rejected | `ExecutionReceipt` (`status: "rolled_back"` or `"failed"`) |
| `2` | Paused (`WAITING_FOR_AGENT`) | `HandoffRequest` (`skillmchn/handoff/v1`) |
| `3` | Paused (`WAITING_FOR_APPROVAL`) | `ApprovalRequest` (`skillmchn/handoff/v1`) |
| `4` | Validation, schema, fingerprint, or CLI usage error | Structured error JSON |
| `5` | Capability denied (policy or path escape) | Structured error JSON |
| `6` | Run cancelled | `ExecutionReceipt` (`status: "cancelled"`) |

---

## 5. Handoff Protocol Schemas (`skillmchn/handoff/v1`)

### 5.1 `HandoffRequest` (emitted on exit code `2`)

```json
{
  "schema": "skillmchn/handoff/v1",
  "kind": "agent_handoff",
  "run_id": "run_01J...",
  "skill_name": "image-optimizer",
  "skill_fingerprint": "sha256:9f86d081...",
  "step_id": "assess_quality",
  "task": "Evaluate whether optimized images retain acceptable visual quality.",
  "inputs": {
    "originals": [{ "path": "./assets/hero.png", "width": 3840, "height": 2160, "size_bytes": 1842200 }],
    "optimized": [{ "source": "./assets/hero.png", "output": "./assets/optimized/hero.png", "optimized_bytes": 412900, "width": 2048, "height": 1152 }]
  },
  "staged_preview_paths": [
    {
      "logical_output": "./assets/optimized/hero.png",
      "staged_path": "./assets/.skillmchn-stage/run_01J.../optimized/hero.png",
      "sha256": "sha256:..."
    }
  ],
  "output_schema": {
    "acceptable": { "type": "boolean", "required": true },
    "explanation": { "type": "string", "required": true }
  }
}
```

### 5.2 `ApprovalRequest` (emitted on exit code `3`)

```json
{
  "schema": "skillmchn/handoff/v1",
  "kind": "approval_request",
  "run_id": "run_01J...",
  "step_id": "confirm_overwrite",
  "prompt": "Approve committing 12 staged files to ./assets/optimized?",
  "summary": { "file_count": 12 },
  "expected_response": {
    "approved": { "type": "boolean", "required": true },
    "comment": { "type": "string", "required": false }
  }
}
```

### 5.3 `HandoffResponse` (passed to `skillmchn resume <run_id> --response ...`)

```json
{
  "schema": "skillmchn/handoff/v1",
  "run_id": "run_01J...",
  "step_id": "assess_quality",
  "agent_metadata": {
    "agent": "claude-code",
    "note": "Optional caller-supplied label; recorded as agent_claimed"
  },
  "output": {
    "acceptable": true,
    "explanation": "Downscaled hero image preserves text clarity with 77% size reduction."
  }
}
```

---

## 6. Execution Receipt Schema (`skillmchn/receipt/v1`)

Receipts strictly separate **`runtime_observed`** facts, **`operation_reported`** workflow outputs, and **`agent_claimed`** payloads, and use **`validated`** / **`enforced`** / **`failed`** / **`not_run`** (never `proven`).

```json
{
  "schema": "skillmchn/receipt/v1",
  "runtime": "skillmchn",
  "runtime_version": "0.1.0",
  "run_id": "run_01J...",
  "status": "completed",
  "runtime_observed": {
    "skill": {
      "name": "image-optimizer",
      "kind": "hybrid",
      "workflow_version": "1.0.0",
      "fingerprint": "sha256:9f86d081..."
    },
    "granted_capabilities": {
      "filesystem_read": ["./assets"],
      "filesystem_write": ["./assets/optimized"],
      "overwrite": false,
      "network": false,
      "shell": false
    },
    "policy_enforcement": {
      "capability_sandbox": "enforced",
      "create_only_writes": "enforced",
      "preconditions": "validated",
      "postconditions": "validated",
      "response_schema_validation": "validated"
    },
    "steps": [
      { "id": "discover", "kind": "op", "status": "success", "duration_ms": 3, "memo_hit": true },
      { "id": "assert_found", "kind": "assert", "status": "success", "duration_ms": 1 },
      { "id": "inspect_originals", "kind": "op", "items": 2, "status": "success", "duration_ms": 8 },
      { "id": "optimize", "kind": "op", "items": 2, "status": "success", "duration_ms": 145 },
      { "id": "validate", "kind": "op", "items": 2, "status": "success", "duration_ms": 19 },
      { "id": "assess_quality", "kind": "agent", "status": "success", "duration_ms": 2 },
      { "id": "require_quality", "kind": "assert", "status": "success", "duration_ms": 1 }
    ],
    "files_written": [
      { "path": "./assets/optimized/hero.png", "bytes": 48210, "sha256": "sha256:..." }
    ],
    "staging": {
      "staged_files": 2,
      "committed": true,
      "rolled_back": false,
      "wal_retained": false
    },
    "duration_ms": 179
  },
  "operation_reported": {
    "outputs": {
      "optimized_images": ["..."],
      "output_digests": [{ "path": "./assets/optimized/hero.png", "sha256": "sha256:..." }]
    }
  },
  "agent_claimed": {
    "handoffs": [
      {
        "step_id": "assess_quality",
        "agent_metadata": { "agent": "claude-code" },
        "output": {
          "acceptable": true,
          "explanation": "Downscaled hero image preserves text clarity with 77% size reduction."
        }
      }
    ]
  }
}
```

When a postcondition, limit, operation, or commit fails (`exit 1`), `status` is `"failed"`, `"rolled_back"`, or `"commit_failed"`, `runtime_observed.error` records `{ kind, exit_code, message }`, and `runtime_observed.staging.wal_retained` indicates whether `commit_wal.json` was preserved on disk for recovery. Cancelled runs emit `status: "cancelled"` on `exit 6`.

### 6.1 Persistent Execution State (`skillmchn/state/v1`) & Status (`skillmchn/status/v1`)

- **Run State Directory (`<state_dir>/runs/<run_id>/`, default `./.skillmchn/runs/<run_id>/`):** Contains `state.json` (`skillmchn/state/v1`), transient OS-locked `resume.lock` (`skillmchn/lock/v1`), optional `pending_handoff.json`, and terminal `receipt.json`.
- **Authoritative State & Validation:** `state.json` persists atomic temp-write + `sync_all()` + rename snapshots recording `run_id`, canonicalized `skill_dir`, `canonical_cwd`, `allowed_read_roots`, `allowed_write_roots`, `skill_fingerprint`, `inputs_sha256`, `config_fingerprint`, `status`, `next_step_index`, per-step records (`id`, `status`, `input_sha256`, `outputs`, `side_effecting`), `staged_files` (with per-file byte lengths and SHA-256 digests), `pending_handoff`, and `agent_handoffs`. On `resume`, runtime rejects unsupported versions (`exit 4`), input hash tampering, workflow/root drift, or staged file SHA-256 mismatch (`exit 4`), and reconciles interrupted `Committing` states with `commit_wal.json` safely before declaring completion or rollback.
- **Read-Only Status (`skillmchn status <run_id> --json`):** Emits `skillmchn/status/v1` summarizing lifecycle state, completed/skipped/failed steps, pending handoff, passive `resume.lock` presence, and embedded `receipt` if terminal—strictly without creating locks or modifying state.

---

## 7. Complete Working Examples

### 7.1 Minimal Executable Skill: `hello-checksum`

**`hello-checksum/SKILL.md`:**
```markdown
---
name: hello-checksum
description: Compute and record a deterministic SHA-256 manifest for a text file.
license: Apache-2.0
---

# Hello Checksum
Use this skill via `skillmchn run ./hello-checksum --input file=./notes.txt --allow-read . --allow-write .`.
```

**`hello-checksum/skillmchn.yaml`:**
```yaml
schema: skillmchn/v1
version: "0.1.0"

inputs:
  file:
    type: path
    required: true
  out_file:
    type: path
    default: "./checksum.txt"

capabilities:
  filesystem:
    read:
      - { ref: input.file }
    write:
      - { ref: input.out_file }
    overwrite: false
  network: false
  shell: false

limits:
  max_steps: 5
  exec_timeout_sec: 10

preconditions:
  - condition: { exists: { ref: input.file } }
    message: "Input file must exist"

workflow:
  - id: hash
    op: fs.sha256
    inputs:
      path: { ref: input.file }

  - id: write_manifest
    op: fs.write_text
    inputs:
      path: { ref: input.out_file }
      content: { ref: step.hash.sha256 }

postconditions:
  - condition: { exists: { ref: input.out_file } }
    message: "Output checksum file must exist in staged workspace"

outputs:
  sha256: { ref: step.hash.sha256 }
  manifest_path: { ref: step.write_manifest.path }
```

### 7.2 MVP Hybrid Skill: `image-optimizer`

**`image-optimizer/SKILL.md`:**
```markdown
---
name: image-optimizer
description: Deterministically inspect, resize, optimize, and validate images in a directory with optional agent quality assessment.
license: Apache-2.0
---

# Image Optimizer
Execute this skill with `skillmchn run ./image-optimizer --input directory=./assets --allow-read ./assets --allow-write ./assets`.
When `skillmchn` exits with code `2`, inspect `staged_preview_paths` and the reported metrics, then resume via `skillmchn resume <run_id> --response -`.
```

**`image-optimizer/skillmchn.yaml`:**
```yaml
schema: skillmchn/v1
version: "1.0.0"

inputs:
  directory:
    type: path
    required: true
  max_width:
    type: integer
    default: 2048
    min: 64
    max: 8192

capabilities:
  filesystem:
    read:
      - { ref: input.directory }
    write:
      - { path_join: [{ ref: input.directory }, "optimized"] }
    overwrite: false
  network: false
  shell: false

limits:
  max_steps: 20
  max_items: 500
  max_total_iterations: 2000
  exec_timeout_sec: 120
  handoff_timeout_sec: 3600
  max_output_bytes: 10485760

preconditions:
  - condition: { exists: { ref: input.directory } }
    message: "Target image directory must exist"

workflow:
  - id: discover
    op: fs.glob
    inputs:
      root: { ref: input.directory }
      pattern: "**/*.{png,jpg,jpeg,webp}"

  - id: assert_found
    assert:
      condition: { gt: [{ ref: step.discover.count }, 0] }
      message: "No supported images found in input directory"

  - id: inspect_originals
    op: image.inspect
    for_each:
      list: { ref: step.discover.files }
      max_items: 500
    inputs:
      path: { ref: item }

  - id: optimize
    op: image.optimize
    for_each:
      list: { ref: step.discover.files }
      max_items: 500
    inputs:
      source: { ref: item }
      dest_dir: { path_join: [{ ref: input.directory }, "optimized"] }
      base_dir: { ref: input.directory }
      max_width: { ref: input.max_width }

  - id: validate
    op: image.validate
    for_each:
      list: { ref: step.optimize.items }
      max_items: 500
    inputs:
      path: { ref: item.output }

  - id: assess_quality
    agent:
      task: >
        Review the original and optimized image metadata (and inspect generated images if needed).
        Determine whether visual quality and resolution trade-offs are acceptable.
      inputs:
        originals: { ref: step.inspect_originals.items }
        optimized: { ref: step.optimize.items }
      output_schema:
        acceptable:
          type: boolean
          required: true
        explanation:
          type: string
          required: true

  - id: require_quality
    assert:
      condition: { eq: [{ ref: step.assess_quality.acceptable }, true] }
      message: "Agent quality assessment rejected optimized images"

postconditions:
  - condition:
      eq:
        - { len: { ref: step.optimize.items } }
        - { ref: step.discover.count }
    message: "Every discovered image must produce one optimized output"
  - condition:
      all:
        list: { ref: step.validate.items }
        predicate: { eq: [{ ref: item.valid }, true] }
    message: "All optimized images must decode cleanly"

outputs:
  optimized_images: { ref: step.optimize.items }
  validation_results: { ref: step.validate.items }
  quality_acceptable: { ref: step.assess_quality.acceptable }
  quality_explanation: { ref: step.assess_quality.explanation }
```
