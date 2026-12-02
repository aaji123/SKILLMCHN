# SKILLMCHN — MVP Scope, Milestones & Benchmark Plan

> **Target Release:** SKILLMCHN 0.1.0  
> **Approach:** Smallest complete single-crate Rust runtime that proves deterministic execution, capability confinement, staged rollback, resumable hybrid handoffs, and verifiable receipts.

---

## 1. MVP 0.1.0 Scope Boundary

### Included in 0.1.0
- Single Cargo crate `skillmchn` (`error`, `path_norm`, `package`, `manifest`, `ir`, `types`, `expr`, `ops_schema`, `capability`, `staging`, `ops`, `engine`, `state`, `receipt`, `cli`).
- `agentskills.io`-compatible `SKILL.md` loader + `skillmchn/v1` YAML parser (`serde-saphyr` with `default-features = false, features = ["deserialize"]`, `DuplicateKeyPolicy::Error`, and strict parser budgets).
- Strict cross-platform path normalizer (`path_norm.rs`) blocking ADS (`:`), `\`, trailing `.`/` `, Win32 device names, and reserved `.skillmchn-stage`/`.skillmchn` paths.
- Static type checker, strict typed reference resolver (`ref`, `path_join`, `literal`), closed predicate expression evaluator (`step_ran` flow-safety for `when`-guarded steps).
- Existing-parent `cap-std` directory capability enforcement (`--allow-read`, `--allow-write`), create-only target commits (`overwrite: false` required in `0.1.0`; `overwrite: true` deferred to `0.2.0`).
- Same-volume WAL-first staged writes with clean pre-commit rollback and bounded Windows retry.
- Built-in operations: `fs.glob` (excluding `.skillmchn-stage`/`.skillmchn`), `fs.stat`, `fs.read_text`, `fs.write_text`, `fs.sha256`, and feature-gated `ops-image` ops (`image.inspect`, `image.optimize` with `base_dir`, `image.validate`).
- Sequential engine with `when`, bounded `for_each` (`max_items` + `max_total_iterations`), `preconditions`, `postconditions`, `assert`, and split `exec_timeout_sec` / `handoff_timeout_sec`.
- Disk-persisted resumable hybrid handoffs (`agent` -> exit `2`, `approval` -> exit `3`) with `staged_preview_paths`, `resume.lock`, canonicalized host roots, staged SHA-256 verification, and CLI commands `--version`, `validate`, `inspect`, `run`, `resume`, `status`, `cancel`.
- `skillmchn/receipt/v1` JSON output separating `runtime_observed` from `agent_claimed`.
- Working `hello-checksum` and `image-optimizer` skills, PowerShell automation (`scripts/verify.ps1`, `scripts/check-docs.ps1`, `scripts/test-security.ps1`), and 3-way benchmark harness.

### Explicitly Excluded from 0.1.0
- `overwrite: true` backup/restore commits and `skillmchn recover` (deferred to `0.2.0`).
- Custom bytecode VM or `skillmchn compile`.
- Multi-crate workspace split.
- `tokio`, `wasmtime`/WASI, MCP server (`skillmchn-mcp`), `schemars`, DSSE/PKI signing, or blockchain.
- Arbitrary shell execution, `network: true`, or running bundled `scripts/` (`python`, `node`, `bash`).
- Hard OS memory caps (`max_memory_mb`).

---

## 2. Milestones & Acceptance Criteria

### Milestone 1 — Package Loader, Manifest Parser, Path Normalizer & Static Validator *(Completed & Verified)*
**Deliverables:** `Cargo.toml`, `rustfmt.toml`, `.cargo/config.toml`, `error.rs`, `path_norm.rs`, `package.rs`, `manifest.rs`, `types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`, `cli.rs` (`--version`, `validate`, `inspect`), `examples/hello-checksum/`, `examples/image-optimizer/`, and automation scripts (`scripts/verify.ps1`, `scripts/check-docs.ps1`, `scripts/test-security.ps1`).

**Acceptance Criteria:**
- Loads Knowledge (`SKILL.md` only), Executable, and Hybrid skills via `cap-std`; validates `SKILL.md` frontmatter against `agentskills.io` rules (`name` matching folder, length/character bounds).
- Parses `skillmchn/v1` via `serde-saphyr` (`default-features = false, features = ["deserialize"]`, `DuplicateKeyPolicy::Error`, `max_inclusion_depth: 0`, strict node/depth/alias budgets, 1 MiB file cap).
- Enforces strict path normalization (`path_norm.rs` rejecting `:`, `\`, `..`, trailing `.`/` `, Win32 device names, `.skillmchn-stage`, `.skillmchn`).
- Rejects `${...}` interpolation, mixed sibling keys on `{ ref }`/`{ path_join }`/`{ literal }`, missing/forward step refs, unguarded reads of `when`-guarded steps (requiring `step_ran`), type mismatches, `network: true`, `shell: true`, `overwrite: true`, and `for_each` on `agent`/`approval` steps with exit code `4`.
- Computes deterministic length-prefixed SHA-256 package fingerprint across `\r\n` and `\n` line endings and sorted `assets/`.

**Required Tests:** `tests/package_validation.rs`, `tests/manifest_and_ir.rs`, `tests/security_regressions.rs`.

### Milestone 2 — Typed Execution Engine & `cap-std` Filesystem Ops *(Completed & Verified)*
**Deliverables:** `expr.rs` (runtime eval), `capability.rs`, `ops/mod.rs`, `ops/fs.rs`, `engine.rs`, `cli.rs` (`run` for `op`/`assert`), `examples/dir-inventory/`, `scripts/git-workflow.ps1`.

**Acceptance Criteria:**
- Intersects manifest `capabilities` with existing-parent host CLI grants (`--allow-read`, `--allow-write`); fails with exit code `5` if insufficient.
- Opens `cap_std::fs::Dir` handles before execution; step outputs cannot expand grants.
- Executes `fs.glob` (lexicographically sorted, skipping `.skillmchn-stage`/`.skillmchn`), `fs.stat`, `fs.read_text`, `fs.sha256`, `when`, `step_ran`, and bounded `for_each` (`max_items`).
- Enforces `max_steps`, `max_total_iterations`, `max_output_bytes`, and `exec_timeout_sec`.

**Required Tests:** `tests/m2_engine_and_caps.rs`, `tests/windows_junction_probe.rs` (verified on native Windows 11 outside sandbox).

### Milestone 3 — Contracts, Same-Volume Staging, Rollback & Receipts *(Completed & Verified)*
**Deliverables:** `src/staging.rs`, `fs.write_text`, `src/receipt.rs`, `preconditions`/`postconditions`, `tests/m3_staging_wal_receipts.rs`.

**Acceptance Criteria:**
- Lazily create same-volume `.skillmchn-stage/<run_id>/` via `cap_std::fs::Dir` anchored to each `WriteGrant.dir` (no extra crate needed; concurrent stage-root creation safe).
- `fs.stat` / `fs.read_text` / `fs.sha256` / `exists` observe staged writes within the same run (read-your-own-writes); `fs.glob` unconditionally skips `.skillmchn-stage` and `.skillmchn`.
- Any `assert`, `precondition`, `postcondition`, limit, or op error triggers clean pre-commit rollback (`rolled_back`, exit `1`) leaving target directories untouched.
- Commit verifies `overwrite: false` pre-checks, writes `commit_wal.json` (`skillmchn/wal/v1`) + `sync_all()` before placing files via race-safe `OpenOptions::create_new(true)`, creates missing subdirs, retries Windows transient sharing locks cleanly, preserves WAL + stage on rollback failure (`CommitFailed`, exit `1`), and supports idempotent `recover_incomplete_transactions`.
- Emits three-tier `skillmchn/receipt/v1` JSON (`runtime_observed`, `operation_reported`, `agent_claimed`) with `enforced`/`validated`/`failed`/`not_run` statuses (never `proven`).

**Verified Tests (`tests/m3_staging_wal_receipts.rs`):** End-to-end `hello-checksum` + CLI `--json` receipt, read-your-own-writes + `.skillmchn*` glob exclusion, create-only collision & duplicate write rollback, write capability/path attacks & `max_output_bytes`, postcondition rollback, `Barrier` concurrent destination race, and `CommitHooks` fault injection + Windows `share_mode(1)` lock recovery + malformed WAL safety.

### Milestone 4 — Resumable Hybrid Handoffs (`agent` & `approval`), Durable State & WAL Reconciliation *(Completed & Verified)*
**Deliverables:** `src/state.rs`, `src/handoff.rs`, durable `src/engine.rs` memoization/resume/cancel, run-scoped `src/staging.rs` recovery, `resume`/`status`/`cancel` CLI commands, `tests/m4_durable_resume_handoffs.rs`.

**Acceptance Criteria:**
- Persists versioned atomic `skillmchn/state/v1` snapshots (`state.json`) binding canonical roots, `skill_fingerprint`, `inputs_sha256`, `config_fingerprint`, per-step memoization records, and staged SHA-256 digests.
- Acquires exclusive OS kernel `resume.lock` (`std::fs::File::try_lock()` without pre-truncation), rejecting active contenders (`LockContention`, `exit 1`) and automatically recovering dead-process locks without PID-reuse hazards.
- Hitting `agent` / `approval` persists `pending_handoff.json` + staging dir, emits `HandoffRequest` (`exit 2`) or `ApprovalRequest` (`exit 3`, with `{ approved, comment }` schema) including `staged_preview_paths`.
- `skillmchn resume` validates `skill_fingerprint`, `config_fingerprint`, canonical roots, staged SHA-256 digests, `handoff_timeout_sec`, and `output_schema` (`exit 4` on error without mutating paused state), handles crash windows cleanly (reconciling `Committing` WAL states via run-scoped `recover_single_run_transaction`), rolls back on `approved: false` (`exit 1`), and emits `skillmchn/receipt/v1` (`memo_hit`, `response_schema_validation`, `agent_claimed`).
- `skillmchn status` inspects state read-only (`exit 0`, zero lock/state writes); `skillmchn cancel` runs run-scoped recovery cleanly and transitions to `Cancelled` (`exit 6`), refusing cancellation if already committed (`exit 4`) or if rollback fails (`CommitFailed`, `exit 1`).

**Verified Tests (`tests/m4_durable_resume_handoffs.rs`):** State validation/tamper/fingerprint/root checks, memoization + Crash Windows #1/#3/#5/#6 + input-change invalidation, thread contention & real OS `child.kill()` subprocess lock release, active run stage isolation, WAL reconciliation + Windows `share_mode(1)` lock recovery, and full CLI `run`/`status`/`resume`/`cancel` exit codes & JSON payloads.

### Milestone 5 — `image-optimizer` Demo, 3-Way Benchmark & Documentation
**Deliverables:** `ops/image.rs` (`image.inspect`, `image.optimize` with `base_dir`, `image.validate` behind feature `ops-image` using pure-Rust `image` with `png`/`jpeg`/`webp` codecs only), `benchmarks/` harness, integration guides (Claude Code, Codex, Cursor).

**Acceptance Criteria:**
- `image-optimizer` runs end-to-end on real PNG/JPEG/WebP fixtures, downscaling oversized images, validating decode integrity, pausing for agent quality evaluation, committing on `acceptable: true`, and rolling back cleanly on `acceptable: false`.
- Reproducible 3-way benchmark script comparing A (Traditional Agent), B (Script Skill), and C (SKILLMCHN) on identical image corpora.

---

## 3. Security & Reliability Test Matrix

| Test ID | Scenario | Expected Result |
|---|---|---|
| `SEC-01` | Path traversal (`../../secret.txt`) in input or op arg | Rejected; exit `5`; zero FS access |
| `SEC-02` | Symlink inside granted dir pointing outside granted root | Blocked by `cap-std`; exit `5` (or `1` on op error) |
| `SEC-03` | Windows reserved device name (`CON`, `NUL`, `file.txt `) | Rejected by path normalizer before OS open |
| `SEC-04` | YAML anchor expansion / deeply nested YAML bomb | Rejected by `serde-saphyr` budget; exit `4` |
| `SEC-05` | Skill asks write to `./out` without `--allow-write ./out` | Rejected before execution; exit `5` |
| `SEC-06` | `overwrite: false` when destination file already exists | Pre-commit check fails cleanly; `ROLLED_BACK`; existing file intact |
| `SEC-07` | `postconditions` fails after `fs.write_text` / `image.optimize` | Staging deleted; target dir untouched; exit `1` |
| `SEC-08` | Skill `SKILL.md` or `skillmchn.yaml` edited while `WAITING_FOR_AGENT` | `skillmchn resume` fails with `FingerprintMismatch`; exit `4` |
| `SEC-09` | Agent supplies wrong type in `HandoffResponse` | `resume` rejects (`exit 4`); run stays `WAITING_FOR_AGENT` for retry |
| `SEC-10` | `for_each` input exceeds `limits.max_items` | Halts with `LimitExceeded`; staging rolled back; exit `1` |

---

## 4. Honest Benchmark Methodology

A benchmark harness in `benchmarks/` (outside the `skillmchn` CLI binary) will compare three implementations of the **same multi-image optimization + validation + quality-gate task**:

- **Baseline A — Traditional Agent Workflow:** Agent reads prose instructions and runs shell/tool commands step-by-step.
- **Baseline B — Script-Based Skill:** Agent reads `SKILL.md` and invokes a Python/Bash script in `scripts/`.
- **Candidate C — SKILLMCHN:** Agent invokes `skillmchn run ./image-optimizer`, inspects `HandoffRequest`, and calls `skillmchn resume`.

**Measured Metrics:**
1. **Runtime Wall Time & Overhead (ms):** Startup + YAML/IR check + staging vs direct script execution.
2. **Peak RSS Memory (MiB).**
3. **Agent Context Tokens Consumed (input + output tokens).**
4. **Agent Tool-Call Turns.**
5. **Failure & Partial-Write Safety:** Behavior on corrupted input or rejected quality check (clean rollback rate vs orphaned files).
6. **Portability:** Running the exact same skill package across Claude Code, Codex, and Cursor.

**Explicit Honesty Commitment:** On a trivial single-command task with no failure paths or approvals, a raw script (Baseline B) will be faster with lower memory overhead than SKILLMCHN. SKILLMCHN must earn its keep on **token reduction vs Baseline A**, **rollback & policy safety vs Baseline B**, and **consistent cross-agent resumption**.

---

## 5. Post-0.1.0 Roadmap

- **v0.2.0 — Overwrite Commits, MCP Integration & Structured Provenance:**
  - `overwrite: true` backup-and-restore commit mode + `skillmchn recover <run_id>` WAL recovery command.
  - New crate `skillmchn-mcp` exposing skills over Model Context Protocol, mapping `WAITING_FOR_AGENT` to MCP Sampling + Tasks and `WAITING_FOR_APPROVAL` to MCP Form Elicitation + Tasks.
  - Optional export of `skillmchn/receipt/v1` into `in-toto` Statement v1 JSON predicates.
- **v0.3.0 — Sandboxed Extension Backend (`skillmchn-wasm`):**
  - Embed `wasmtime` with WASI 0.2/0.3 Component Model (`wasi:filesystem` backed by `cap-std` grants), instruction fuel metering, and hard linear-memory limits so third-party skill extensions can run safely without host trust.
- **v0.4.0+ — Evaluated Only If Needed:**
  - Explicit external-tool adapter boundary (opt-in, visibly marked outside `cap-std` confinement).
  - Bytecode compilation only if benchmarks prove IR interpretation is an actual bottleneck.

---

## 6. Research-Informed Future Recommendations *(Unapproved / Pending Review)*

> **Important:** Items in this section come from the `2026-12-02` niche research (`RESEARCH.md` Part 4). They are **recommendations for discussion**, NOT approved roadmap commitments—Milestones 3–5 above remain the active `0.1.0` plan unless explicitly revised.

1. **Temporal/DBOS-Inspired Step Memoization in M3/M4:** When `state.json` persists paused workflows, store completed deterministic step outputs cleanly so `resume` replays only remaining unexecuted steps—never re-running completed side effects (aligning with Temporal/DBOS durability without running a distributed cluster).
2. **External Script & Tool Adapters (Post-`0.1.0`):** Keep `0.1.0` strictly confined to native Rust ops + `cap-std`. For `0.3.0+`, prioritize **WASI 0.2/0.3 components** (`skillmchn-wasm`) as the primary sandboxed extension mechanism, with an optional opt-in container/microVM or explicit external-tool adapter only when host binaries cannot be compiled to WASI.
3. **SkVM / Agent-Synthesized Target Role (Unproven Hypothesis):** If natural-language-to-workflow compilation or SkVM-style code solidification gains traction, position `skillmchn.yaml` (`skillmchn/v1`) as a **safe, verifiable compilation target** rather than embedding an LLM compiler inside SKILLMCHN itself.
4. **Embedded Library + CLI First, MCP Adapter Second (`0.2.0`):** Validate `skillmchn` via CLI + Rust library API in `0.1.0` and add `skillmchn-mcp` in `0.2.0` before considering an HTTP service daemon.
