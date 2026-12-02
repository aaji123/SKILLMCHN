# SKILLMCHN (formerly SKILLVM) — Pre-Implementation Feasibility & Architecture Audit

> **Rename Note:** Pre-1.0 project renamed from `SKILLVM` to **SKILLMCHN** ("skill machine") on `2026-12-02`. Historical pre-implementation experiment names and paths are preserved verbatim below as observed.

> **Audit Date:** 2026-12-02  
> **Environment:** `rustc 1.99.1`, `cargo 1.99.1`, `Microsoft Windows NT 10.0.26200.0`  
> **Subject:** `README.md`, `RESEARCH.md`, `ARCHITECTURE.md`, `SPECIFICATION.md`, `ROADMAP.md`

---

## 1. Overall Feasibility Assessment

**Verdict: Technically viable, conceptually differentiated, and buildable in Rust as a small binary—provided 8 concrete specification/runtime bugs discovered in this audit are fixed before Milestone 1 begins.**

SKILLVM's core value proposition—upgrading `agentskills.io` `SKILL.md` skills with a zero-daemon typed interpreter, `cap-std` capability confinement, staged workspace writes with rollback, resumable hybrid pauses, and fact-vs-claim receipts—holds up under scrutiny. However, the current `0.1.0` specifications contain several **"works on slides, breaks on first compile/run"** flaws (especially around `cap-std` directory opening for file/non-existent paths, NTFS Alternate Data Streams, staging-dir visibility during `fs.glob` and `agent` handoffs, `when`-skip type holes, and concurrent `resume` races). Catching these now costs minutes; catching them after Milestone 3 would force rewriting core modules.

---

## 2. Strongest Architectural Decisions (Preserve These)

1. **`SKILL.md` as Single Source of Truth + single `skillvm.yaml`:** Cleanly compatible with `agentskills.io` without metadata drift.
2. **Zero-daemon single Cargo crate (`skillvm`) for `0.1.0`:** Avoids premature 11-crate trait soup and keeps `tokio`, `wasmtime`, and `schemars` out of `0.1.0`.
3. **Typed references (`{ ref: ... }`, `{ path_join: ... }`) & closed predicate AST over `${...}` string interpolation:** Eliminates prompt/shell-injection vectors and makes static checking tractable.
4. **Transport-agnostic disk-persisted pause/resume (`exit 2`/`3` + `skillvm resume`):** Works identically from Claude Code, Codex, Cursor, CI, or tests without requiring an MCP daemon.
5. **`runtime_observed` vs `agent_claimed` receipts (and banning `proven`):** Honest provenance model that cleanly aligns with future `in-toto` export.
6. **`serde-saphyr` over deprecated `serde_yaml`/`serde_yml`:** Verified empirically (`v2.2.0` compiles cleanly in pure Rust and enforces resource budgets with rich source-snippet diagnostics).

---

## 3. Weakest Architectural Decisions

1. **Capability Root Opening Model (`ARCHITECTURE.md §5.1` vs `SPECIFICATION.md §7`):**
   - `SPECIFICATION.md` puts file paths (`read: [{ ref: input.file }]` in `hello-checksum`) and **non-existent** directories (`write: [{ path_join: [{ ref: input.directory }, "optimized"] }]` in `image-optimizer`) directly in `capabilities.filesystem`, while `ARCHITECTURE.md` says *"resolved capability roots are opened as `cap_std::fs::Dir` handles"* before `READY`.
   - **Proven broken in `exp1_2`:** `Dir::open_ambient_dir` fails with `NotFound` (os error 2) on `./assets/optimized` and `NotADirectory` (os error 267) on `./notes.txt`.
2. **Staging Inside Write Root Without Glob Exclusion (`ARCHITECTURE.md §6`):**
   - When write root `./assets/optimized` is a subdirectory of read root `./assets`, staging inside `./assets/optimized/.skillvm-stage/<run_id>/` pollutes `fs.glob` on `./assets` (`exp3` confirmed `optimized/<uuid>/hero.png` gets discovered!).
3. **Post-Hoc Journal vs Write-Ahead Log (WAL) + Missing Recovery Path:**
   - `ARCHITECTURE.md §6` says *"copy/move existing destinations into `.backup/` and append each action to `commit_journal.json`."* Appending *after* moving loses recovery intent if a crash happens mid-step, and when rollback itself fails (`FAILED`), no `recover` path exists.
4. **Staged Outputs Invisible to Agent During `WAITING_FOR_AGENT`:**
   - `image-optimizer` asks the agent to *"inspect generated images if needed"*, yet staged files sit inside `.skillvm-stage/<run_id>/` and `HandoffRequest` doesn't expose their readable staged paths.
5. **Flow-Unsound `when` Skipping + Untagged `{ ref }` Parsing Ambiguity (`exp4`):**
   - Unconditional downstream reads of `when`-guarded steps pass naive static checks (`exp4` confirmed `Ok(())` followed by runtime crash).
   - `#[serde(untagged)]` silently discards sibling keys on maps containing `ref`.
6. **Resume Concurrency, CWD Drift & Staged-Tampering Blind Spots (`exp5`):**
   - Checking only `skill_fingerprint` misses modifications to staged files while paused; relative capability paths break if `resume` runs from a different CWD; two simultaneous `resume` invocations double-commit without a lockfile.
7. **Single `timeout_sec` Conflating Execution Time and Human/Agent Pause Time:**
   - A 120-second `timeout_sec` starts at `run` and would expire while a human or agent takes 3 minutes to review an `approval` or `agent` step.
8. **Minor Spec Contradictions & Unbounded `image` Codec Footprint:**
   - `SPECIFICATION.md` uses `all: { list: step.validate.items, ... }` (bare string `step.validate.items`) in `§7.2` vs `{ ref: ... }` everywhere else.
   - `max_steps` is ambiguous on `for_each` (does 500 images count as 1 step or 500 steps?).
   - `image.optimize` flattens nested `**/*.png` inputs into `dest_dir`, causing silent filename collisions (`exp3` confirmed `sub1/hero.png` + `sub2/hero.png` collide).
   - Pulling `image` default features compiles ~15+ codecs (EXR, TIFF, TGA, GIF, HDR, etc.) into the core binary even though `image-optimizer` only uses PNG/JPEG/WebP.

---

## 4. Results of Technical Experiments (Empirical Evidence)

All experiments ran independently in an isolated scratch crate (`skillvm_audit_experiments`) against `cap-std v3.4.6` (latest `v4.0.3`), `cap-tempfile v3.4.6`, `serde-saphyr v2.2.0`, `serde v1.0.229`, `serde_json v1.0.154`, `sha2 v0.10.9` on Windows NT `10.0.26200.0` (`rustc 1.99.1`):

| Suite & Test | Key Empirical Observation | Architectural Impact |
|---|---|---|
| `exp1_2::test_nonexistent_dir_and_file_root` | `Dir::open_ambient_dir` failed with `NotFound` (code `2`) on missing dir and `NotADirectory` (code `267`) on file | Must open **host-granted existing dir** as `Dir`, then resolve/create declared subpaths inside it |
| `exp1_2::test_traversal_and_absolute_paths` | `../outside.txt`, `sub/../../outside.txt`, `C:\...`, `C:outside.txt`, UNC `\\localhost\...`, `\\?\...` all returned `PermissionDenied` | Confirmed `cap-std` blocks traversal/absolute/UNC escapes on Windows |
| `exp1_2::test_windows_device_names_and_ads` | `CON`, `NUL`, `NUL.txt`, `COM1` blocked (`NotFound` code `2`); **`file. `**, **`file.`**, and **`allowed.txt:hidden_stream` (NTFS ADS) ALL SUCCEEDED (`ok=true`)** | **Critical finding:** SKILLVM must explicitly reject `:`, trailing `.`/` `, and `\` in its path normalizer |
| `exp1_2::test_symlink_escape` & `test_ntfs_junction_escape` & `test_ntfs_hardlink_escape` | `symlink_file` failed (`raw_os=1314`, unprivileged); `mklink /J` & `hard_link` failed (`Access is denied` due to terminal sandbox ACLs) | Windows junction behavior under `cap-std` remains **unverified**; must test in unsandboxed CI/shell; hard links remain outside path-capability scope |
| `exp1_2::test_rename_overwrite_and_sharing_violation` | `Dir::rename` overwrote unlocked targets (`ok=true`); failed with `PermissionDenied` (`code 5`) against `share_mode(1)` handle; retry loop succeeded at attempt 3 after 60ms release | Confirmed retry/backoff is needed AND works for transient non-delete-shared locks |
| `exp3::test_glob_pollution_if_staging_inside_read_root` | Walking `./assets` discovered `optimized/<uuid>/hero.png` staged inside `./assets/optimized/` | `fs.glob` & reads must unconditionally skip `.skillvm-stage/` & `.skillvm/` |
| `exp3::test_mid_commit_failure_and_rollback` | Lock on `file_3.txt` (`os error 32` `ERROR_SHARING_VIOLATION`) aborted commit; WAL reverse-replay restored all 5 files | Proved WAL-first commit + reverse rollback works cleanly when backups aren't locked |
| `exp3::test_rollback_blocked_by_locked_file` | Locking `file_1.txt` after step 1 caused rollback itself to fail (`os error 5`), leaving partial target state | Proved `FAILED` state + retained WAL + recovery path are genuinely necessary |
| `exp3::test_nested_output_collision` | `sub1/hero.png` + `sub2/hero.png` collided into 1 flat output | `image.optimize` must preserve relative subpaths or error on duplicate staged destinations |
| `exp4::test_serde_saphyr_yaml_bomb_budget` | With explicit `Budget`, billion-laughs failed cleanly (`Nodes { nodes: 2001 }`) and 200-deep nesting failed (`recursion limit exceeded`) | Must override `serde-saphyr` defaults (`max_nodes: 250k`, `max_aliases: 50k`, `max_inclusion_depth: 24`!) |
| `exp4::test_untagged_ref_vs_literal_object_ambiguity` | `#[serde(untagged)]` matched `Ref` and silently dropped sibling key `extra: 123` | Use strict custom deserialization rejecting mixed keys + explicit `{ literal: ... }` escape |
| `exp4::test_dag_ref_resolution_and_when_skip_hole` | Naive static ref checker passed `Ok(())` when unconditional step read `when`-guarded step | Must enforce flow-safe checks or `Optional<T>` / fallback for `when`-guarded step outputs |
| `exp5::test_cwd_drift_on_resume` | Relative `./assets` failed (`exists=false`) when resumed from `workspace_b` | Persist canonicalized host-grant paths in `state.json` |
| `exp5::test_concurrent_resume_race_without_vs_with_lock` | Without lock: 2 threads double-committed (`commits = 2`); with `create_new` lockfile: exactly 1 committed | Mandatory lockfile (`resume.lock`) on `resume` and `cancel` |
| `exp5::test_staged_file_tampering_during_pause` | Modifying staged output kept `skill_fingerprint` valid while staged SHA-256 mismatched | Persist and re-verify staged file SHA-256 digests on `resume` |

---

## 5. Security Concerns (Ranked)

1. **[HIGH] NTFS Alternate Data Streams & Trailing Dot/Space Bypass in `cap-std` (`exp1_2`):** `cap-std v3.4.6` allowed `dir.create("allowed.txt:hidden_stream")`, `file. `, and `file.`. Hidden ADS streams can hide payloads invisible to normal directory walks and `fs.glob`.
2. **[HIGH] Unverified NTFS Directory Junctions & Hard Links (`exp1_2`):** Sandbox ACLs prevented testing `mklink /J` and `hard_link`. Until tested on native Windows, SKILLVM should additionally check reparse-point attributes (`FILE_ATTRIBUTE_REPARSE_POINT`) when walking/opening on Windows or document hard links as out of scope.
3. **[HIGH] `state.json` Trust & Staged-File Tampering Between Pause & Resume (`exp5`):** Re-checking only `skill_fingerprint` allows tampering with `state.json` (e.g., expanded paths) or staged files while paused. Recording canonicalized roots + staged file hashes (and ideally storing `state.json` in a user-owned/run-scoped dir with strict path re-validation against original CLI policy or persisted `HostPolicy`) closes this gap.
4. **[MEDIUM] `serde-saphyr` Default Inclusion & Anchor Budgets:** Default `max_inclusion_depth: 24` and `max_aliases: 50_000` are far too high for untrusted skill manifests; `!include` must be disabled (`max_inclusion_depth: 0` + disabling `include_fs` feature).
5. **[MEDIUM] `fs.glob` Staging-Dir Leakage (`exp3`):** Staging inside a write dir beneath a read dir leaks temporary/staged files back into `fs.glob` unless excluded.

---

## 6. Recommended Changes to Existing Specifications

| # | Recommended Change | Actual Benefit | Trade-off |
|---|---|---|---|
| 1 | **Strict Path Normalizer before `cap-std`:** Reject `:`, `\`, `..`, NUL bytes, trailing `.` / ` `, and Win32 device names on every relative path. | Closes the empirically observed NTFS ADS (`allowed.txt:hidden_stream`) and trailing-space/dot holes on Windows. | Legitimate filenames containing `:` (rare on POSIX, invalid on Windows) are rejected for cross-platform uniformity. |
| 2 | **Decouple Host `Dir` Grants from Manifest Subpaths:** Open existing `--allow-read`/`--allow-write` roots as `cap_std::fs::Dir`; validate manifest `read`/`write` patterns (`input.file`, `input.directory/optimized`) as subpaths inside those `Dir`s (creating missing write subdirs at commit). | Fixes `hello-checksum` (`input.file`) and `image-optimizer` (`./assets/optimized` non-existent dir) immediately. | Host must grant an existing parent directory (e.g., `--allow-write ./assets` or `--allow-write .`), slightly coarser than a nonexistent leaf path. |
| 3 | **Exclude `.skillvm-stage` & `.skillvm` in `fs.glob` and path ops; expose `staged_preview_paths` in `HandoffRequest`:** | Eliminates `fs.glob` pollution while allowing agents to inspect staged optimized images before committing. | Slightly larger `HandoffRequest` JSON; adds reserved `.skillvm-stage` directory name. |
| 4 | **Switch Commit Journal to Write-Ahead Log (WAL) + add `skillvm recover <run_id>` (or automatic stale-WAL check):** Write `commit_wal.json` + `sync_all()` *before* moving target files; record staged SHA-256s and canonicalized roots in `state.json`; lock `resume`/`cancel` with `create_new`. | Eliminates double-resume races, CWD drift, silent staged-file tampering, and mid-commit crash blind spots. | ~80 extra lines in `staging.rs` / `state.rs` and one tiny subcommand (`recover` or `resume --recover`). |
| 5 | **Close `when`-skip & `untagged` ref holes + clarify `for_each` limits:** Forbid unguarded refs to `when`-guarded steps (or add `default`/`is_present`), reject extra keys on `ref`/`path_join` + add `{ literal: ... }`, separate `exec_timeout_sec` vs `handoff_timeout_sec`, clarify `max_steps` vs `max_total_iterations`, and change `all: { list: step.validate.items }` to `{ ref: step.validate.items }`. | Prevents runtime crashes that pass static validation and fixes an inconsistency already present in `SPECIFICATION.md §7.2`. | Slightly stricter manifest rules for skill authors using `when`. |
| 6 | **Preserve relative path (or fail on duplicate filename) in `image.optimize` + disable unused `image` codecs:** Set `default-features = false, features = ["png", "jpeg", "webp"]` on `image` and preserve `sub1/hero.png` -> `optimized/sub1/hero.png` (or error on collision). | Cuts compile time/binary bloat/attack surface from ~15 unused codecs and prevents silent data loss on nested image dirs. | Supports PNG/JPEG/WebP only in `0.1.0` (matches `image-optimizer` spec). |

---

## 7. Summary of `IMPOSSIBLE.md`

See [IMPOSSIBLE.md](./IMPOSSIBLE.md) for full 8-part records. In short:
- **Genuinely Impossible:** Power-loss multi-file ACID FS commits; guaranteed Windows rollback against external `share_mode` locks; hard-link isolation via `cap-std`; hard in-process Rust memory caps (`max_memory_mb`); preventing external mutations during multi-minute pauses.
- **Deferred by Design:** Untrusted `scripts/` / Wasm sandboxing (`0.3`).
- **Unverified / Environment-Dependent:** Unsandboxed Windows NTFS junctions (`mklink /J`) & Developer-Mode symlinks; Linux `openat2` / macOS behavior; cross-volume rename tests.
- **Solvable Spec/Design Gaps (9 items):** NTFS ADS/trailing-dot path normalization, existing-parent `Dir` grants, `.skillvm-stage` glob exclusion, `HandoffRequest` staged previews, nested `image.optimize` collisions, `when`-skip static check, `{ ref }` parsing ambiguity, WAL + `resume.lock` + canonical CWD + staged hashes, and strict `serde-saphyr` budgets.

---

## 8. MVP Reevaluation & Remaining Uncertainties

1. **Is the MVP unnecessarily ambitious?** Slightly, in one spot: **`overwrite: true` + backup-restore commit rollback** and **`approval` steps**. Keeping `overwrite: false` (create-only commit) for `0.1.0`—or keeping `overwrite: true` ONLY with WAL + clear `FAILED` recovery—must be decided consciously. Dropping `overwrite: true` from `0.1.0` eliminates the hardest Windows locking failure mode (`exp3::test_rollback_blocked_by_locked_file`) while keeping staged writes + pre-commit rollback 100% intact.
2. **Is it missing something essential?** Yes: **staged output inspection paths in `HandoffRequest`**, **resume locking + canonical roots + staged digests**, **strict path validation (blocking ADS/trailing dots)**, and **`recover`** (if `overwrite: true` stays in `0.1.0`).
3. **Are we building a genuinely useful runtime or just another workflow YAML format?** If we fix the capability/staging/handoff bugs, it is a genuinely useful runtime—because `cap-std` confinement, pre-commit rollback, and process-independent resumable handoffs cannot be replicated by a YAML linter or a naive Python script.
4. **Is the hybrid execution model worth its complexity?** **Yes—it is SKILLVM's primary differentiator.** Without `agent` pause/resume, SKILLVM is just a restricted local CWL runner. With `agent` pause/resume, it cleanly splits deterministic work from LLM judgment.
5. **What can we eliminate without weakening SKILLVM's identity?**
   - Consider deferring **`overwrite: true`** (keep create-only target commits in `0.1.0`, or isolate it behind explicit WAL recovery) and **`approval` step** (or keep `approval` as thin sugar over `agent` with fixed `{ approved: bool, comment?: string }` schema so there's only ONE pause/resume codepath in `engine.rs`/`state.rs`!).
   - Keep `image` feature-gated (`png`, `jpeg`, `webp` only) and keep `fs.glob` simple.
6. **Single-crate & dependency evaluation:**
   - **Single-crate (`skillvm`):** **Keep.** Experiment compilation took ~20s cold / ~2s incremental; splitting crates now adds zero value.
   - **`cap-std` + `cap-tempfile`:** **Keep** (`v3.4.6` works cleanly, `v4.0.3` exists on crates.io—check `v4` changelog if starting fresh, and layer SKILLVM's strict path normalizer on top).
   - **`serde-saphyr` (`v2.2.0`):** **Keep**, with explicit strict `Budget` and `default-features = false` / `max_inclusion_depth: 0` (disable `!include`).
   - **`image`:** **Keep for `0.1.0`**, strictly with `default-features = false, features = ["png", "jpeg", "webp"]`.
   - **Remaining Uncertainties:** Live `cap-std` behavior against an NTFS junction outside the Antigravity sandbox; Linux/macOS CI verification; real-world Windows Defender lock frequency on 500-image commits.

---

## 9. Final Verdict & Go/No-Go Recommendation

### Recommendation: **Revise the architecture & specification first, then proceed immediately to Milestone 1.**

Do **not** reconsider the concept—the core thesis is sound and the Rust stack (`cap-std`, `cap-tempfile`, `serde-saphyr`) compiles and behaves predictably on Rust `1.99.1` / Windows 11. At the same time, do **not** start Milestone 1 against the unpatched specs, because `hello-checksum` and `image-optimizer` in `SPECIFICATION.md` would fail on their very first `Dir::open_ambient_dir` call and `fs.glob` walk.

**Pre-Milestone-1 Revision Checklist (1 focused doc-update pass):**
1. Fix capability opening (`SPECIFICATION.md` + `ARCHITECTURE.md`): open existing host-granted parent `Dir`s, enforce strict path normalizer (blocking `:`, trailing `.`/` `, `\`, device names), and evaluate manifest subpaths inside them.
2. Exclude `.skillvm-stage` / `.skillvm` from `fs.glob` and expose `staged_preview_paths` in `HandoffRequest`.
3. Update `staging.rs` / `state.rs` design: WAL-before-move, canonicalized roots, `resume.lock`, staged SHA-256 verification on `resume`, separate `exec_timeout_sec` vs `handoff_timeout_sec`, and unify `approval` with `agent` state handling (plus decide whether `overwrite: true` stays in `0.1.0` or defers to `0.2`).
4. Fix `SPECIFICATION.md` language/example bugs: `when`-skip ref rule, `{ literal: ... }` + strict `{ ref }` deserialization, `all.list: { ref: ... }` syntax in `image-optimizer`, `max_items`/`max_steps` counting, and `image.optimize` relative-path preservation.
5. Note `serde-saphyr` explicit strict `Budget` (`max_inclusion_depth: 0`, tight `max_nodes`/`max_aliases`/`max_depth`) and `image` minimal codec features (`png`, `jpeg`, `webp`).
