# SKILLVM — MVP Scope, Milestones & Benchmark Plan

> **Target Release:** SKILLVM 0.1.0  
> **Approach:** Smallest complete single-crate Rust runtime that proves deterministic execution, capability confinement, staged rollback, resumable hybrid handoffs, and verifiable receipts.

---

## 1. MVP 0.1.0 Scope Boundary

### Included in 0.1.0
- Single Cargo crate `skillvm` (`error`, `path_norm`, `package`, `manifest`, `ir`, `types`, `expr`, `ops_schema`, `capability`, `staging`, `ops`, `engine`, `state`, `receipt`, `cli`).
- `agentskills.io`-compatible `SKILL.md` loader + `skillvm/v1` YAML parser (`serde-saphyr` with `default-features = false, features = ["deserialize"]`, `DuplicateKeyPolicy::Error`, and strict parser budgets).
- Strict cross-platform path normalizer (`path_norm.rs`) blocking ADS (`:`), `\`, trailing `.`/` `, Win32 device names, and reserved `.skillvm-stage`/`.skillvm` paths.
- Static type checker, strict typed reference resolver (`ref`, `path_join`, `literal`), closed predicate expression evaluator (`step_ran` flow-safety for `when`-guarded steps).
- Existing-parent `cap-std` directory capability enforcement (`--allow-read`, `--allow-write`), create-only target commits (`overwrite: false` required in `0.1.0`; `overwrite: true` deferred to `0.2.0`).
- Same-volume WAL-first staged writes with clean pre-commit rollback and bounded Windows retry.
- Built-in operations: `fs.glob` (excluding `.skillvm-stage`/`.skillvm`), `fs.stat`, `fs.read_text`, `fs.write_text`, `fs.sha256`, and feature-gated `ops-image` ops (`image.inspect`, `image.optimize` with `base_dir`, `image.validate`).
- Sequential engine with `when`, bounded `for_each` (`max_items` + `max_total_iterations`), `preconditions`, `postconditions`, `assert`, and split `exec_timeout_sec` / `handoff_timeout_sec`.
- Disk-persisted resumable hybrid handoffs (`agent` -> exit `2`, `approval` -> exit `3`) with `staged_preview_paths`, `resume.lock`, canonicalized host roots, staged SHA-256 verification, and CLI commands `--version`, `validate`, `inspect`, `run`, `resume`, `status`, `cancel`.
- `skillvm/receipt/v1` JSON output separating `runtime_observed` from `agent_claimed`.
- Working `hello-checksum` and `image-optimizer` skills, PowerShell automation (`scripts/verify.ps1`, `scripts/check-docs.ps1`, `scripts/test-security.ps1`), and 3-way benchmark harness.

### Explicitly Excluded from 0.1.0
- `overwrite: true` backup/restore commits and `skillvm recover` (deferred to `0.2.0`).
- Custom bytecode VM or `skillvm compile`.
- Multi-crate workspace split.
- `tokio`, `wasmtime`/WASI, MCP server (`skillvm-mcp`), `schemars`, DSSE/PKI signing, or blockchain.
- Arbitrary shell execution, `network: true`, or running bundled `scripts/` (`python`, `node`, `bash`).
- Hard OS memory caps (`max_memory_mb`).

---

## 2. Milestones & Acceptance Criteria

### Milestone 1 — Package Loader, Manifest Parser, Path Normalizer & Static Validator *(Completed & Verified)*
**Deliverables:** `Cargo.toml`, `rustfmt.toml`, `.cargo/config.toml`, `error.rs`, `path_norm.rs`, `package.rs`, `manifest.rs`, `types.rs`, `expr.rs`, `ops_schema.rs`, `ir.rs`, `cli.rs` (`--version`, `validate`, `inspect`), `examples/hello-checksum/`, `examples/image-optimizer/`, and automation scripts (`scripts/verify.ps1`, `scripts/check-docs.ps1`, `scripts/test-security.ps1`).

**Acceptance Criteria:**
- Loads Knowledge (`SKILL.md` only), Executable, and Hybrid skills via `cap-std`; validates `SKILL.md` frontmatter against `agentskills.io` rules (`name` matching folder, length/character bounds).
- Parses `skillvm/v1` via `serde-saphyr` (`default-features = false, features = ["deserialize"]`, `DuplicateKeyPolicy::Error`, `max_inclusion_depth: 0`, strict node/depth/alias budgets, 1 MiB file cap).
- Enforces strict path normalization (`path_norm.rs` rejecting `:`, `\`, `..`, trailing `.`/` `, Win32 device names, `.skillvm-stage`, `.skillvm`).
- Rejects `${...}` interpolation, mixed sibling keys on `{ ref }`/`{ path_join }`/`{ literal }`, missing/forward step refs, unguarded reads of `when`-guarded steps (requiring `step_ran`), type mismatches, `network: true`, `shell: true`, `overwrite: true`, and `for_each` on `agent`/`approval` steps with exit code `4`.
- Computes deterministic length-prefixed SHA-256 package fingerprint across `\r\n` and `\n` line endings and sorted `assets/`.

**Required Tests:** `tests/package_validation.rs`, `tests/manifest_and_ir.rs`, `tests/security_regressions.rs`.

### Milestone 2 — Typed Execution Engine & `cap-std` Filesystem Ops *(Completed & Verified)*
**Deliverables:** `expr.rs` (runtime eval), `capability.rs`, `ops/mod.rs`, `ops/fs.rs`, `engine.rs`, `cli.rs` (`run` for `op`/`assert`), `examples/dir-inventory/`, `scripts/git-workflow.ps1`.

**Acceptance Criteria:**
- Intersects manifest `capabilities` with existing-parent host CLI grants (`--allow-read`, `--allow-write`); fails with exit code `5` if insufficient.
- Opens `cap_std::fs::Dir` handles before execution; step outputs cannot expand grants.
- Executes `fs.glob` (lexicographically sorted, skipping `.skillvm-stage`/`.skillvm`), `fs.stat`, `fs.read_text`, `fs.sha256`, `when`, `step_ran`, and bounded `for_each` (`max_items`).
- Enforces `max_steps`, `max_total_iterations`, `max_output_bytes`, and `exec_timeout_sec`.

**Required Tests:** `tests/m2_engine_and_caps.rs`, `tests/windows_junction_probe.rs` (verified on native Windows 11 outside sandbox).

### Milestone 3 — Contracts, Same-Volume Staging, Rollback & Receipts
**Deliverables:** `staging.rs`, `fs.write_text`, `receipt.rs`, `preconditions`/`postconditions`.

**Acceptance Criteria:**
- Embed `cap-tempfile` in `staging.rs`; all writes go exclusively to same-volume `.skillvm-stage/<run_id>/`.
- `fs.stat` / `fs.read_text` / `exists` observe staged writes within the same run; `fs.glob` unconditionally skips `.skillvm-stage` and `.skillvm`.
- Any `assert`, `precondition`, `postcondition`, or op error triggers clean rollback (`ROLLED_BACK`, exit `1`) leaving target directory untouched.
- Commit verifies `overwrite: false` (no pre-existing targets), writes `commit_wal.json` + `sync_all()` before moving, creates missing subdirs, and retries Windows transient sharing locks cleanly.
- Emits `skillvm/receipt/v1` JSON with `validated`/`enforced` statuses.

**Required Tests:** Rollback on postcondition failure, overwrite denial test, simulated mid-commit failure restoring `.backup/`, and receipt schema test.

### Milestone 4 — Resumable Hybrid Handoffs (`agent` & `approval`)
**Deliverables:** `state.rs`, `agent` & `approval` step execution, `resume`, `status`, `cancel` CLI commands.

**Acceptance Criteria:**
- Hitting `agent` persists `state.json` (canonical roots + staged SHA-256 digests) + staging dir, emits `HandoffRequest` (`skillvm/handoff/v1` with `staged_preview_paths`), and exits `2`.
- Hitting `approval` uses the same pause/resume state machinery with fixed `{ approved, comment }` schema, emits `ApprovalRequest`, and exits `3`.
- `skillvm resume` acquires `resume.lock`, checks `state.status` & `handoff_timeout_sec`, verifies `skill_fingerprint` and staged digests (exit `4` if tampered), validates response JSON against `output_schema` (exit `4` without corrupting paused state on invalid input), records response under `agent_claimed`, and completes/commits.
- `skillvm cancel` cleans up staging and transitions to `CANCELLED` (exit `6`).

**Required Tests:** End-to-end pause -> invalid response rejected -> valid resume -> commit test; tampered-skill-on-resume rejection; `approval: false` rollback; `cancel` cleanup.

### Milestone 5 — `image-optimizer` Demo, 3-Way Benchmark & Documentation
**Deliverables:** `ops/image.rs` (`image.inspect`, `image.optimize` with `base_dir`, `image.validate` behind feature `ops-image` using pure-Rust `image` with `png`/`jpeg`/`webp` codecs only), `benchmarks/` harness, integration guides (Claude Code, Codex, Cursor).

**Acceptance Criteria:**
- `image-optimizer` runs end-to-end on real PNG/JPEG/WebP fixtures, downscaling oversized images, validating decode integrity, pausing for agent quality evaluation, committing on `acceptable: true`, and rolling back cleanly on `acceptable: false`.
- Reproducible 3-way benchmark script comparing A (Traditional Agent), B (Script Skill), and C (SKILLVM) on identical image corpora.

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
| `SEC-08` | Skill `SKILL.md` or `skillvm.yaml` edited while `WAITING_FOR_AGENT` | `skillvm resume` fails with `FingerprintMismatch`; exit `4` |
| `SEC-09` | Agent supplies wrong type in `HandoffResponse` | `resume` rejects (`exit 4`); run stays `WAITING_FOR_AGENT` for retry |
| `SEC-10` | `for_each` input exceeds `limits.max_items` | Halts with `LimitExceeded`; staging rolled back; exit `1` |

---

## 4. Honest Benchmark Methodology

A benchmark harness in `benchmarks/` (outside the `skillvm` CLI binary) will compare three implementations of the **same multi-image optimization + validation + quality-gate task**:

- **Baseline A — Traditional Agent Workflow:** Agent reads prose instructions and runs shell/tool commands step-by-step.
- **Baseline B — Script-Based Skill:** Agent reads `SKILL.md` and invokes a Python/Bash script in `scripts/`.
- **Candidate C — SKILLVM:** Agent invokes `skillvm run ./image-optimizer`, inspects `HandoffRequest`, and calls `skillvm resume`.

**Measured Metrics:**
1. **Runtime Wall Time & Overhead (ms):** Startup + YAML/IR check + staging vs direct script execution.
2. **Peak RSS Memory (MiB).**
3. **Agent Context Tokens Consumed (input + output tokens).**
4. **Agent Tool-Call Turns.**
5. **Failure & Partial-Write Safety:** Behavior on corrupted input or rejected quality check (clean rollback rate vs orphaned files).
6. **Portability:** Running the exact same skill package across Claude Code, Codex, and Cursor.

**Explicit Honesty Commitment:** On a trivial single-command task with no failure paths or approvals, a raw script (Baseline B) will be faster with lower memory overhead than SKILLVM. SKILLVM must earn its keep on **token reduction vs Baseline A**, **rollback & policy safety vs Baseline B**, and **consistent cross-agent resumption**.

---

## 5. Post-0.1.0 Roadmap

- **v0.2.0 — Overwrite Commits, MCP Integration & Structured Provenance:**
  - `overwrite: true` backup-and-restore commit mode + `skillvm recover <run_id>` WAL recovery command.
  - New crate `skillvm-mcp` exposing skills over Model Context Protocol, mapping `WAITING_FOR_AGENT` to MCP Sampling + Tasks and `WAITING_FOR_APPROVAL` to MCP Form Elicitation + Tasks.
  - Optional export of `skillvm/receipt/v1` into `in-toto` Statement v1 JSON predicates.
- **v0.3.0 — Sandboxed Extension Backend (`skillvm-wasm`):**
  - Embed `wasmtime` with WASI 0.2/0.3 Component Model (`wasi:filesystem` backed by `cap-std` grants), instruction fuel metering, and hard linear-memory limits so third-party skill extensions can run safely without host trust.
- **v0.4.0+ — Evaluated Only If Needed:**
  - Explicit external-tool adapter boundary (opt-in, visibly marked outside `cap-std` confinement).
  - Bytecode compilation only if benchmarks prove IR interpretation is an actual bottleneck.
