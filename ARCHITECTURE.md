# SKILLMCHN — System Architecture (v0.1.0)

> **Status:** Revised Pre-Implementation Architecture (Post-Audit)  
> **Primary Language:** Rust (single crate `skillmchn` for 0.1.0)  
> **Target:** SKILLMCHN 0.1.0 (Milestone 1 implemented; Milestones 2–5 staged)

---

## 1. Architecture Overview

SKILLMCHN is a zero-daemon, synchronous local runtime that interprets statically validated `skillmchn/v1` workflows inside capability-confined filesystem boundaries, stages all mutations before committing, and persists resumable state across agent reasoning handoffs.

```text
+-------------------------------------------------------------------+
|                     AI Agent / Host Harness                       |
|      (Claude Code, Codex, Cursor, CI Script, Custom Agent)        |
+---------------------------------+---------------------------------+
                                  |
             CLI JSON / Exit Codes (0..6) or Rust Library API
                                  |
+---------------------------------v---------------------------------+
|                          SKILLMCHN Runtime                          |
|                                                                   |
|  +--------------+   +---------------+   +----------------------+  |
|  | Package      |-->| Manifest      |-->| Type Checker &       |  |
|  | Loader       |   | Parser        |   | IR Lowerer           |  |
|  | (SKILL.md)   |   | (serde-saphyr)|   | (Refs, Exprs, Caps)  |  |
|  +--------------+   +---------------+   +----------+-----------+  |
|                                                    |              |
|  +-------------------------------------------------v-----------+  |
|  |                    Workflow Engine                          |  |
|  |  - State Machine & Limits   - Contract Evaluator (Expr AST) |  |
|  |  - Step Loop / for_each     - Handoff Pause / Resume        |  |
|  +------+------------------------+----------------------+------+  |
|         |                        |                      |         |
|  +------v-------+       +--------v--------+     +-------v------+  |
|  | Capability   |       | Staging &       |     | State &      |  |
|  | Manager      |       | Rollback Mgr    |     | Receipt Mgr  |  |
|  | (cap-std)    |       | (cap-tempfile)  |     | (JSON)       |  |
|  +------+-------+       +--------+--------+     +-------+------+  |
|         |                        |                      |         |
+---------+------------------------+----------------------+---------+
          |                        |                      |
   +------v------------------------v------+        +------v-------+
   | Host Filesystem (Granted Roots Only) |        | .skillmchn/    |
   |  - Read-only handles                 |        | runs/<id>/   |
   |  - Same-volume .skillmchn-stage/<id>/  |        | state.json   |
   +--------------------------------------+        | receipt.json |
                                                   +--------------+
```

---

## 2. Crate & Module Structure (0.1.0)

SKILLMCHN 0.1.0 starts as a **single Cargo crate** (`skillmchn` with `src/lib.rs` and `src/main.rs`) to avoid premature cross-crate trait boilerplate while interfaces settle:

```text
skillmchn/
├── Cargo.toml
├── rustfmt.toml
├── .cargo/config.toml
├── scripts/                 # Automation: verify.ps1, check-docs.ps1, test-security.ps1
├── examples/                # Sample skills (hello-checksum, image-optimizer)
├── src/
│   ├── main.rs              # [M1] Thin CLI entry point (maps SkillError -> exit codes 0..6)
│   ├── lib.rs               # [M1] Public library API for embedded Rust callers
│   ├── error.rs             # [M1] SkillError (thiserror) + exit_code() + JSON ErrorReport
│   ├── path_norm.rs         # [M1] Strict cross-platform path normalizer (blocks ADS/trailing dots)
│   ├── package.rs           # [M1] SkillPackage loader, SKILL.md frontmatter, SHA-256 fingerprint
│   ├── manifest.rs          # [M1] serde-saphyr parser (strict Budget, !include disabled)
│   ├── ir.rs                # [M1] Typed Intermediate Representation + flow/type validation
│   ├── types.rs             # [M1] Type, Value, FieldSchema constraints, static type checking
│   ├── expr.rs              # [M1] Closed predicate AST + strict ValueSource parser (no ${...})
│   ├── ops_schema.rs        # [M1] Built-in op signature registry & glob pattern validation
│   ├── cli.rs               # [M1] clap CLI (--version, validate, inspect; M2+: run/resume/status/cancel)
│   ├── capability.rs        # [M2] Existing-parent cap_std::fs::Dir grants & subpath checks
│   ├── ops/                 # [M2/M5] Runtime op implementations (fs.rs; image.rs behind `ops-image`)
│   ├── staging.rs           # [M3] Same-volume StagingManager + WAL-before-move (create-only in 0.1.0)
│   ├── engine.rs            # [M2-M4] Durable step loop, memoization, resume, cancel, bounded for_each
│   ├── handoff.rs           # [M4] skillmchn/handoff/v1 requests, approval schema & response validator
│   ├── state.rs             # [M4] skillmchn/state/v1 persistence, OS resume.lock, status inspection
│   └── receipt.rs           # [M3-M4] ExecutionReceipt (skillmchn/receipt/v1) & 3-tier provenance
└── tests/                   # [M1+] package_validation, manifest_and_ir, security_regressions
```

**Crate Split Policy:**
- Do **not** split into separate crates during 0.1.0.
- Extract `skillmchn-mcp` only in **0.2** when implementing the MCP Tasks/Elicitation/Sampling server.
- Extract `skillmchn-wasm` only in **0.3** when adding the Wasmtime/WASI extension backend.

---

## 3. Core Data Structures & Traits

The following Rust types define the conceptual boundaries between modules:

### 3.1 Package & Manifest

```rust
pub enum SkillKind {
    Knowledge,   // SKILL.md only
    Executable,  // SKILL.md + skillmchn.yaml, no agent/approval steps
    Hybrid,      // SKILL.md + skillmchn.yaml with >=1 agent or approval step
}

pub struct SkillMetadata {
    pub name: String,                  // Validated per agentskills.io (<=64 chars, [a-z0-9-])
    pub description: String,           // <=1024 chars
    pub license: Option<String>,
    pub compatibility: Option<String>, // <=500 chars
    pub metadata: BTreeMap<String, String>,
}

pub struct SkillPackage {
    pub root: PathBuf,
    pub kind: SkillKind,
    pub metadata: SkillMetadata,
    pub fingerprint: String,           // "sha256:<hex>" over canonical SKILL.md + skillmchn.yaml + assets
    pub workflow: Option<WorkflowIr>,
}
```

### 3.2 Types, Values & Typed References

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    String,
    Integer,
    Float,
    Boolean,
    Path,
    List(Box<Type>),
    Object(BTreeMap<String, FieldSchema>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Path(String), // Normalized relative/capability-anchored UTF-8 forward-slash path
    List(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

pub enum ValueSource {
    Literal(Value),
    Ref(DataRef),
    PathJoin(Vec<ValueSource>),
}

/// Custom deserialization enforces strict single-key semantics for `{ ref: ... }`,
/// `{ path_join: ... }`, and `{ literal: ... }`, rejecting mixed sibling keys and `${...}`.

pub enum DataRef {
    Input { name: String },
    StepOutput { step_id: String, field: Option<String> },
    LoopItem { field: Option<String> },
    LoopIndex,
}
```

### 3.3 Closed Predicate Expression AST

```rust
pub enum Expr {
    Value(ValueSource),
    Eq(Box<Expr>, Box<Expr>),
    Ne(Box<Expr>, Box<Expr>),
    Lt(Box<Expr>, Box<Expr>),
    Lte(Box<Expr>, Box<Expr>),
    Gt(Box<Expr>, Box<Expr>),
    Gte(Box<Expr>, Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Len(Box<Expr>),
    All { list: DataRef, predicate: Box<Expr> }, // Binds `item` inside predicate
    Any { list: DataRef, predicate: Box<Expr> }, // Binds `item` inside predicate
    Exists(Box<Expr>),                           // Checks path existence (read-capable, staged-aware)
    IsWithin { path: Box<Expr>, root: Box<Expr> },
    StepRan(String),                             // True iff named prior step executed (not skipped by `when`)
}
```

All `Expr` nodes are statically type-checked against input/step schemas before execution begins and are guaranteed to terminate (no recursion, no arbitrary loops). Referencing outputs of a `when`-guarded step `A` from `outputs`, `postconditions`, or a downstream step `B` is rejected at static validation time unless `B`'s `when` requires `{ step_ran: "A" }` (as a top-level clause or conjunctive `and` clause).

### 3.4 Workflow IR & Step Kinds

```rust
pub struct WorkflowIr {
    pub schema: String, // Must equal "skillmchn/v1"
    pub version: Option<String>,
    pub inputs: BTreeMap<String, InputSpec>,
    pub outputs: BTreeMap<String, OutputSpec>,
    pub capabilities: CapabilityRequest,
    pub limits: ExecutionLimits,
    pub preconditions: Vec<ContractRule>,
    pub steps: Vec<Step>,
    pub postconditions: Vec<ContractRule>,
}

pub struct Step {
    pub id: String,
    pub when: Option<Expr>,
    pub for_each: Option<ForEachSpec>, // Requires bounded max_items
    pub kind: StepKind,
    pub assertions: Vec<ContractRule>, // Checked after step (or per iteration)
}

pub enum StepKind {
    Op {
        op: String,
        inputs: BTreeMap<String, ValueSource>,
    },
    Assert {
        condition: Expr,
        message: String,
    },
    Agent {
        task: String,
        inputs: BTreeMap<String, ValueSource>,
        output_schema: BTreeMap<String, FieldSchema>,
    },
    Approval {
        prompt: String,
        summary_inputs: BTreeMap<String, ValueSource>,
    },
}
```

### 3.5 Capabilities, Operations & Run State

```rust
pub struct CapabilityRequest {
    pub fs_read: Vec<ValueSource>,  // May reference declared input.<name> / path_join / literal ONLY
    pub fs_write: Vec<ValueSource>, // May reference declared input.<name> / path_join / literal ONLY
    pub overwrite: bool,            // Must be false in 0.1.0 (create-only commit; overwrite: true deferred to 0.2.0)
    pub network: bool,              // Must be false in 0.1.0
    pub shell: bool,                // Must be false in 0.1.0
}

pub struct HostPolicy {
    pub allowed_read: Vec<PathBuf>,
    pub allowed_write: Vec<PathBuf>,
    pub allow_overwrite: bool,
}

pub trait Op: Send + Sync {
    fn name(&self) -> &'static str;
    fn input_schema(&self) -> &'static [(&'static str, Type, bool)]; // (name, type, required)
    fn output_schema(&self) -> &'static [(&'static str, Type)];
    fn execute(&self, ctx: &mut OpContext<'_>, inputs: &BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>, SkillError>;
}
```

---

## 4. Execution Semantics & State Machine

### 4.1 State Diagram

```text
CREATED
  |
  v
VALIDATING ──(schema / type / capability error)──> FAILED
  |
  v
READY
  |
  v
RUNNING <───────(resume with valid response)─────────+
  | \                                                 |
  |  +──(agent step)────> WAITING_FOR_AGENT ──────────+
  |  |                        | (cancel)              |
  |  +──(approval step)──> WAITING_FOR_APPROVAL ──────+
  |                           | (cancel / reject)
  |                           v
  |                       CANCELLED / ROLLED_BACK
  |
  +──(op / contract / limit error)──> ROLLED_BACK (or FAILED if rollback fails)
  |
  v  (all steps + postconditions passed)
COMMITTING ──(commit error)──> ROLLED_BACK (or FAILED if backup restore fails)
  |
  v
COMPLETED
```

### 4.2 Legal State Transitions

| From State | Event | To State | Side Effect |
|---|---|---|---|
| `CREATED` | Load package & inputs | `VALIDATING` | Compute skill fingerprint; parse `SKILL.md` + `skillmchn.yaml` |
| `VALIDATING` | Validation or capability check fails | `FAILED` | Emit receipt; exit `4` (validation) or `5` (capability) |
| `VALIDATING` | All static checks, preconditions & capability grants pass | `READY` | Open `cap-std` handles; create staging dir; persist `state.json` |
| `READY` | Start step cursor `0` | `RUNNING` | Begin executing steps |
| `RUNNING` | Step `i` is `op` or `assert` and succeeds | `RUNNING` | Record step trace; advance cursor |
| `RUNNING` | Step `i` is `agent` | `WAITING_FOR_AGENT` | Save `state.json` + pending `HandoffRequest`; emit JSON; exit `2` |
| `RUNNING` | Step `i` is `approval` | `WAITING_FOR_APPROVAL` | Save `state.json` + pending `ApprovalRequest`; emit JSON; exit `3` |
| `WAITING_FOR_AGENT` | `resume` with verified fingerprint & valid schema | `RUNNING` | Store `agent_claimed` response; advance cursor |
| `WAITING_FOR_APPROVAL` | `resume` with `approved: true` | `RUNNING` | Store decision; advance cursor |
| `WAITING_FOR_APPROVAL` | `resume` with `approved: false` | `ROLLED_BACK` | Delete staging dir; emit receipt; exit `1` |
| `WAITING_FOR_*` | `cancel` command | `CANCELLED` | Delete staging dir; emit receipt; exit `6` |
| `RUNNING` | Op error, contract failure, or limit exceeded | `ROLLED_BACK` | Delete staging dir (target untouched); emit receipt; exit `1` |
| `RUNNING` | All steps & `postconditions` pass | `COMMITTING` | Move staged outputs to target via `CommitJournal` |
| `COMMITTING` | All moves succeed | `COMPLETED` | Remove staging/backup dirs; emit final receipt; exit `0` |
| `COMMITTING` | Move fails; backups restored cleanly | `ROLLED_BACK` | Clean up staging; emit receipt with error; exit `1` |
| `COMMITTING` | Move fails AND backup restore fails | `FAILED` | Retain journal on disk for manual recovery; emit receipt; exit `1` |

---

## 5. Security Model & Trust Boundaries

### 5.1 Three-Layer Capability Enforcement

1. **Layer 1 — Skill Manifest (`skillmchn.yaml`):** Declares required `filesystem.read`, `filesystem.write`, and `overwrite` permissions. `overwrite`, `network`, and `shell` must all be `false` in `0.1.0`.
2. **Layer 2 — Host Policy (CLI / Library Caller):** The caller explicitly grants existing host parent directories (`--allow-read <dir>`, `--allow-write <dir>`). Manifest paths may name files (`./notes.txt`) or not-yet-existing subdirectories (`./assets/optimized`) provided they resolve strictly inside a granted existing host directory.
3. **Layer 3 — Runtime Enforcement (`path_norm` + `cap-std`):** Before any `cap-std` operation, SKILLMCHN's strict path normalizer (`src/path_norm.rs`) rejects `:`, `\`, `..`, NUL bytes, trailing `.` / ` `, Win32 reserved device names, and reserved `.skillmchn-stage` / `.skillmchn` directories. Resolved existing host roots are opened as `cap_std::fs::Dir` handles before `READY`. **Step outputs can never expand capabilities dynamically.**

### 5.2 Threat Matrix & Mitigations

| Threat | 0.1.0 Mitigation |
|---|---|
| **Path traversal (`../../etc/passwd`)** | Rejected before opening; all FS ops operate through `cap_std::fs::Dir` handle-relative APIs. |
| **Symlink escape** | `cap-std` uses `openat2(RESOLVE_BENEATH)` on Linux and component-wise handle checks on Windows, blocking escapes outside granted roots. |
| **NTFS ADS & trailing `.` / ` ` bypasses** | `path_norm.rs` rejects `:`, `\`, trailing `.` or ` `, and Win32 device names *before* calling `cap-std` (audit `exp1_2` showed `cap-std` itself permits `allowed.txt:hidden_stream`, `file. `, and `file.`). |
| **YAML bombs / `!include` / duplicate keys** | `serde-saphyr` compiled with `default-features = false, features = ["deserialize"]` (`!include` disabled at compile time), `DuplicateKeyPolicy::Error`, 1 MiB file cap, and strict `Budget` (`max_nodes: 10_000`, `max_aliases: 256`, `max_depth: 32`, `max_inclusion_depth: 0`). |
| **Unbounded loops / runaway workflows** | Mandatory `limits`: `max_steps` (step definitions executed), `max_items` per `for_each`, `max_total_iterations` across all loops, `exec_timeout_sec` (active runtime) + `handoff_timeout_sec` (paused wait), `max_output_bytes`. |
| **Tampered skill or staged files during pause** | `state.json` records `skill_fingerprint`, canonicalized host roots, and SHA-256 digests of every staged file; `resume` re-verifies all of them and acquires an exclusive `resume.lock` (`create_new`). |
| **Invalid or malicious agent handoff output** | Agent responses are validated strictly against `output_schema` (`types.rs`). Even valid `path` strings cannot escape pre-granted `cap-std` dirs. |

### 5.3 Explicit 0.1.0 Security Non-Goals

- **No untrusted arbitrary code execution:** 0.1.0 executes only built-in Rust operations (`ops::*`). Running bundled `scripts/` or third-party extensions is out of scope until the Wasmtime/WASI backend in 0.3.
- **No hard OS memory cap enforcement:** A pure-Rust single-process interpreter cannot safely abort arbitrary allocations mid-flight without OS cgroups/job objects or Wasm linear memory limits. Memory capping arrives with Wasmtime in 0.3.

---

## 6. Staged Writes & Rollback Design

SKILLMCHN 0.1.0 implements **Same-Volume Staged Writes with Create-Only Commit & Clean Pre-Commit Rollback** (`overwrite: false` enforced in 0.1.0; `overwrite: true` with backup-restore is deferred to `0.2.0` due to Windows external-handle locking realities).

1. **Same-Volume Staging Root:** When write capabilities are granted to existing host directory `W`, `StagingManager` lazily creates a run-scoped staging directory `.skillmchn-stage/<run_id>/` directly inside `W` using `cap_std::fs::Dir` anchored to `W`'s capability handle (verified non-symlink, safe under concurrent directory creation). `fs.glob` and normal read ops unconditionally exclude `.skillmchn-stage` and `.skillmchn` so staged artifacts never pollute discovery.
2. **Execution Phase (Zero Target Mutation):** Every write op (`fs.write_text`, and in M5 `image.optimize`) verifies `overwrite: false` pre-checks against existing live targets and already-staged entries, then writes exclusively into `.skillmchn-stage/<run_id>/` (`sync_all()`, SHA-256 recorded in `files_written`). Read ops (`fs.stat`, `fs.read_text`, `fs.sha256`) and `exists(...)` predicates inspect staged outputs first (read-your-own-writes).
3. **Pre-Commit Verification:** `postconditions` run against the staged workspace before a single target file is altered. If any op, `assert`, contract, or limit fails, `StagingManager::rollback_pre_commit` removes `.skillmchn-stage/<run_id>/` cleanly and returns `exit 1` (`rolled_back`). Target files remain 100% untouched.
4. **WAL-First Create-Only Commit & Explicit Recovery:**
   - Persist `commit_wal.json` (`skillmchn/wal/v1`) via temp-file + `sync_all()` + rename *before* placing any destination file, recording entry state transitions (`pending` -> `placed` -> `removed`).
   - Place each staged file using `OpenOptions::create_new(true)` (closing TOCTOU destination races atomically across POSIX `O_CREAT | O_EXCL` and Windows `CREATE_NEW`) and `sync_all()`, creating missing destination subdirectories cleanly inside `W`.
   - If any placement fails, roll back newly `placed` entries in reverse order (with bounded Windows retry/backoff for transient sharing locks). If rollback fails (e.g., an external Windows `share_mode(1)` lock), preserve `commit_wal.json` (`rollback_failed`) and staged files and return `CommitFailed` (`exit 1`); `recover_incomplete_transactions` cleans up idempotently once unlocked while ignoring/preserving malformed or unsafe WAL evidence safely.
5. **Documented Limitation & Concurrency Rationale:** Create-only commits guarantee two concurrent runs racing the same destination resolve safely (one succeeds, one hits `AlreadyExists` and rolls back its own partial outputs) without adding global directory locks in `0.1.0`. Standard desktop filesystems still cannot make multi-file commits atomic across power loss; `commit_wal.json` enables explicit recovery (`recover_incomplete_transactions`).

---

## 7. Agent Handoff Protocol

Handoffs are **process-independent**: the runtime does not assume the agent holds an open subprocess or persistent conversation.

```text
  Agent / Orchestrator                      SKILLMCHN CLI & Disk State
         |                                             |
         |--- skillmchn run ./pkg --input dir=./assets ->|
         |                                             |-- executes steps 0..k
         |                                             |-- hits `agent` step k+1
         |                                             |-- saves state.json + staging
         |<-- exit code 2 + HandoffRequest JSON -------|
         |                                             |
  [Agent reasons, inspects images, forms JSON]         |
         |                                             |
         |--- skillmchn resume run_01 --response r.json >|
         |                                             |-- verifies skill fingerprint
         |                                             |-- validates r.json against schema
         |                                             |-- records under `agent_claimed`
         |                                             |-- resumes steps k+2..N, commits
         |<-- exit code 0 + ExecutionReceipt JSON -----|
```

- **State Directory:** Default `.skillmchn/runs/<run_id>/` (override via `--state-dir`), containing `state.json` (`skillmchn/state/v1`), `pending_handoff.json`, `receipt.json`, and OS-enforced `resume.lock` (`std::fs::File::try_lock()`).
- **Authoritative vs Reconstructed State:** `state.json` is authoritative for `skill_dir`, `skill_fingerprint`, `inputs_sha256`, `config_fingerprint`, canonical roots, step cursor/records, and `staged_files` digests; `commit_wal.json` is authoritative for live destination file placement during `Committing` reconciliation (`recover_single_run_transaction`); `StagingManager::restore_from_state` reconstructs live staged handles only after re-hashing every `.part` file on disk.
- **Memoization & Crash Windows:**
  1. Completed read-only ops with unchanged `(op, eval_inputs)` hashes hit memoized outputs cleanly (`memo_hit: true`); changed inputs invalidate and re-evaluate read-only ops.
  2. Completed side-effecting ops (`fs.write_text`, and in M5 `image.optimize`) never re-run if inputs match (reused from staging) and refuse blind replay (`StateError`, exit `4`) if inputs changed.
  3. Side-effecting steps marked `InProgress` check `has_unrecorded_staged_files`: crashing before creating a `.part` file allows safe retry; crashing after staging a `.part` file before updating `state.json` refuses blind replay (`exit 4`) until cancelled cleanly.
  4. Crashing after WAL `Committed` before `state.json` updates is reconciled to `Completed` on `resume` via `recover_single_run_transaction` + live destination digest checks, without re-executing steps.
- **Execution Ownership (`resume.lock`) & Run-Scoped Recovery:** `RunLockGuard` opens `resume.lock` without truncation and acquires an exclusive OS kernel lock (`File::try_lock()`). Active contenders receive `LockContention` (`exit 1`); locks from abruptly killed processes are released automatically by the OS kernel and safely overwritten upon next acquisition without relying on PID reuse checks. Recovery triggered by `resume` or `cancel` uses `recover_single_run_transaction(grant_dir, run_id)` so one run never cleans up another concurrent run's `.skillmchn-stage/<other_id>/`.
- **Staged Previews & Cancellation:** `HandoffRequest` and `ApprovalRequest` include `staged_preview_paths`. `resume` rejects terminal runs, tampered skills/roots/staged files, expired `handoff_timeout_sec`, missing responses on `approval`, or invalid `output_schema` payloads (`exit 4`) without mutating paused state. `cancel` acquires `resume.lock`, runs `recover_single_run_transaction` across write grants, refuses false cancellation if WAL commit already succeeded (`exit 4`) or rollback failed (`CommitFailed`, exit `1`), and otherwise transitions cleanly to `Cancelled` (`exit 6`).

---

## 8. Error Taxonomy & Exit Codes

All runtime errors use a structured `thiserror` enum (`SkillError`) mapped deterministically to CLI exit codes:

| `SkillError` Variant | Description | Exit Code |
|---|---|---|
| *(None — Completed)* | Workflow & postconditions succeeded, commit succeeded | `0` |
| `Execution`, `ContractFailed`, `LimitExceeded`, `CommitRolledBack`, `CommitFailed`, `LockContention`, `ApprovalRejected` | Runtime op failure, assertion/contract failure, timeout/limit, commit rollback/failure, lock contention, or approval rejection | `1` |
| `PausedForAgent` | Workflow paused at `agent` step; `HandoffRequest` written to stdout | `2` |
| `PausedForApproval` | Workflow paused at `approval` step; `ApprovalRequest` written to stdout | `3` |
| `PackageLoad`, `ManifestParse`, `TypeCheck`, `Validation`, `Usage`, `FingerprintMismatch`, `StateError` | Invalid `SKILL.md` / `skillmchn.yaml`, bad inputs/response schema, CLI usage, modified skill/staged artifacts, or invalid run state | `4` |
| `CapabilityDenied` | Missing host `--allow-read`/`--allow-write`/`--allow-overwrite` grant or path/symlink outside root | `5` |
| `Cancelled` | Run cancelled via `skillmchn cancel <run_id>` | `6` |
