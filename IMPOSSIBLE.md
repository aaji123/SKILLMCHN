# SKILLMCHN (formerly SKILLVM) — Feasibility Boundaries & Impossibility Ledger (`IMPOSSIBLE.md`)

> **Rename Note:** Pre-1.0 project renamed from `SKILLVM` to **SKILLMCHN** ("skill machine") on `2026-12-02` to avoid confusion with SJTU-IPADS's academic *SkVM* paper and better reflect its structured workflow runtime role. Historical scratch experiment names (`skillvm_audit_experiments`) are preserved verbatim below.

> **Audit Environment:** `rustc 1.99.1`, `cargo 1.99.1`, `Microsoft Windows NT 10.0.26200.0`  
> **Experiment Crate (isolated scratch):** `cap-std v3.4.6`, `cap-tempfile v3.4.6`, `serde-saphyr v2.2.0` (`granit-parser v2.2.0`), `serde v1.0.229`, `serde_json v1.0.154`, `sha2 v0.10.9`

This ledger separates **genuinely impossible** systems guarantees from **deferred/unsupported** capabilities, **environment-unverified** behaviors, and **solvable design/specification gaps** found during pre-implementation review and isolated Rust experiments.

---

## 1. Genuinely Impossible (Within Desktop Filesystem & Single-Process Constraints)

### 1.1 Multi-File ACID Filesystem Transactions Across Power Loss on Standard Desktop OSes
- **What was attempted:** Guaranteeing atomic multi-file commit-or-rollback across arbitrary targets on standard NTFS/ext4/APFS without a database or transactional filesystem.
- **Intended outcome:** Either all staged outputs appear together at their final destinations or none do, even under abrupt crash or power loss mid-commit.
- **Exact technical experiment or test:** `exp3_staging_commit_rollback::test_mid_commit_failure_and_rollback` + OS filesystem semantics analysis.
- **What happened:** A Write-Ahead Journal (WAL) written before commit cleanly rolled back all 5 files when file #3 failed with `os error 32` (`ERROR_SHARING_VIOLATION`) in-process. However, standard `rename()` calls are only single-entry atomic; power loss between moving file #2 and file #3 leaves partial target state until external recovery replays the WAL.
- **Why it failed or remains uncertain:** POSIX and Win32 expose no cross-platform, unprivileged multi-file transaction primitive (Win32 TxF is deprecated by Microsoft and unexposed by `cap-std`).
- **Category & root cause:** **Genuinely Impossible** (Architectural / OS boundary).
- **What could potentially overcome it:** Writing a single-file bundle/archive, using a content-addressed store with atomic single-symlink/manifest flip, or operating inside SQLite/a CoW snapshot filesystem.
- **Retry with improved models/techniques?** No for multi-file in-place workspace mutations; mitigate via WAL + `skillvm recover` instead.

### 1.2 Lossless In-Place Rollback on Windows When an External Process Locks a Newly Committed File
- **What was attempted:** Rolling back partially committed overwrites on Windows if commit fails partway through.
- **Intended outcome:** Every file already overwritten in step `1..k-1` is restored from `.backup/` if step `k` fails.
- **Exact technical experiment or test:** `exp3_staging_commit_rollback::test_rollback_blocked_by_locked_file` (committed `file_1.txt`, then opened `file_1.txt` with `share_mode(1)` = `FILE_SHARE_READ` without `FILE_SHARE_DELETE`, then failed `file_2.txt` and attempted WAL rollback).
- **What happened:** Reverse rollback failed with `Err("rollback restore .skillvm-stage/run_2/.backup/file_1.txt -> file_1.txt failed: Access is denied. (os error 5)")`, leaving `file_1.txt` with `NEW_1` and `file_2.txt` with `ORIG_2`.
- **Why it failed or remains uncertain:** On Windows, any third-party process (editor, previewer, AV/indexer) opening a newly committed file without `FILE_SHARE_DELETE` blocks replacing/deleting it even during rollback.
- **Category & root cause:** **Genuinely Impossible** to guarantee unconditionally on Windows (Environmental / OS locking semantics).
- **What could potentially overcome it:** Bounded retry/backoff (helps for transient AV scans), non-overwriting output directories (`overwrite: false` default), and retaining the WAL + `.backup/` on disk with a manual/CLI `skillvm recover <run_id>` command.
- **Retry with improved models/techniques?** No—design around it (avoid `overwrite: true` where possible; retain WAL for recovery).

### 1.3 Blocking Pre-Existing OS Hard Links Inside a Granted Directory via `cap-std` Path Confinement
- **What was attempted:** Ensuring a skill granted `read` access to `./sandbox` can never read bytes from files outside `./sandbox`.
- **Intended outcome:** Handle-relative resolution rejects any entry referencing outside data.
- **Exact technical experiment or test:** `exp1_2_cap_std_windows::test_ntfs_hardlink_escape` (attempted `std::fs::hard_link` from outside file into sandbox).
- **What happened:** Inside the Antigravity sandbox, `std::fs::hard_link` itself failed with `Os { code: 5, kind: PermissionDenied, message: "Access is denied." }` (confirmed also by `rustc`'s warning `hard linking files in the incremental compilation cache failed`). On an unsandboxed host filesystem where a pre-existing hard link exists, both paths refer to the exact same inode/MFT record with no parent-directory distinction.
- **Why it failed or remains uncertain:** A hard link has no target path—it *is* a directory entry pointing directly to the underlying file object/inode. Neither `openat2(RESOLVE_BENEATH)` nor `cap-std` can distinguish it from an ordinary file without scanning the entire filesystem (`nlink > 1`).
- **Category & root cause:** **Genuinely Impossible** via path-capability confinement alone (Architectural / OS filesystem semantics).
- **What could potentially overcome it:** Optionally rejecting files with link count `> 1` where OS metadata exposes it, or accepting that capability confinement protects against traversal/symlinks rather than pre-planted hard links inside an already-trusted directory.
- **Retry with improved models/techniques?** No for path-based capabilities.

### 1.4 Hard Per-Run Memory Caps (`max_memory_mb`) Inside a Single Native Rust Process
- **What was attempted:** Enforcing strict per-skill memory ceilings inside the `skillvm` process.
- **Intended outcome:** Aborting a memory-heavy native op before system OOM without killing the host process.
- **Exact technical experiment or test:** Architectural analysis of Rust global allocators + `image` crate decoding inside a single process (no runtime code written per audit scope).
- **What happened:** Rust's standard allocator offers no isolated per-workflow heap quota; `image` decoding of high-resolution images allocates directly on the process heap and can panic/abort on OOM.
- **Why it failed or remains uncertain:** Single-process native Rust has shared process memory space.
- **Category & root cause:** **Genuinely Impossible** cleanly in-process without custom global allocator tracking + fallible allocations across every dependency (Architectural).
- **What could potentially overcome it:** OS-level subprocesses with cgroups / Win32 Job Objects, or Wasmtime `StoreLimits` linear memory caps in `0.3`.
- **Retry with improved models/techniques?** Yes, in `0.3` via `skillvm-wasm` (`wasmtime`) or subprocess isolation—not in `0.1.0` single-process native ops.

### 1.5 Preventing External Target/Staging Mutation During Multi-Minute `WAITING_FOR_AGENT` Pauses
- **What was attempted:** Guaranteeing workspace inputs and staged files remain unmodified between `skillvm run` pausing (`exit 2`) and `skillvm resume`.
- **Intended outcome:** Zero drift or tampering between pause and commit.
- **Exact technical experiment or test:** `exp5_handoff_resume::test_staged_file_tampering_during_pause`.
- **What happened:** Modifying `staged_out.png` on disk while paused left `SKILL.md` + `skillvm.yaml` intact, so `skill_fingerprint` still matched (`skill_fp_matched=true`), while `staged_digest_matched=false`.
- **Why it failed or remains uncertain:** A process that exits (`exit 2`) cannot hold exclusive OS locks on an entire directory tree across processes without breaking user/agent workflows (and agents themselves may need to read staged images to evaluate quality!).
- **Category & root cause:** **Genuinely Impossible** to prevent external writes on standard desktops; **Detectable** via cryptographic hashing (Architectural).
- **What could potentially overcome it:** Record SHA-256 digests of all staged files (and read inputs) in `state.json` at pause time and re-verify on `resume` before committing.
- **Retry with improved models/techniques?** Yes—tamper *detection* via staged/input digests is trivial and should be added before M1.

---

## 2. Currently Unsupported / Deferred by Design (Solvable in Later Releases)

### 2.1 Sandboxed Execution of Untrusted Code & `scripts/`
- **What was attempted:** Evaluating whether `0.1.0` can safely execute bundled Python/Bash/JS `scripts/` or third-party skill code.
- **Intended outcome:** Running arbitrary skill logic under capability limits.
- **Exact technical experiment or test:** Architectural & dependency audit against `0.1.0` scope (`no wasmtime`, `shell: false`, `network: false`).
- **What happened:** Deferred; `0.1.0` only executes built-in compiled Rust ops.
- **Why it failed or remains uncertain:** Host script interpreters carry ambient OS authority unless wrapped in containers, OS sandboxes, or WASI.
- **Category & root cause:** **Currently Unsupported / Deferred by Design** (Architectural scope decision).
- **What could potentially overcome it:** `skillvm-wasm` (`wasmtime` + WASI 0.2/0.3) in `0.3`.
- **Retry with improved models/techniques?** Yes, planned for `0.3`.

---

## 3. Unverified / Environment-Dependent

### 3.1 Windows Developer-Mode Symlinks & Verified NTFS Directory Junctions (`mklink /J`)
- **What was attempted:** Creating a Windows file symlink and an unprivileged NTFS directory junction pointing outside the sandbox root, then testing whether `cap_std::fs::Dir` blocks reading through them.
- **Intended outcome:** Empirical proof that `cap-std v3.4.6` blocks both symlinks and NTFS junctions on Windows 11 (`NT 10.0.26200.0`).
- **Exact technical experiment or test:** `exp1_2_cap_std_windows::test_symlink_escape` (scratch) and Milestone 2 `tests/windows_junction_probe.rs::probe_ntfs_junction_confinement` (`cmd /c mklink /J` -> `execute_package` + `fs.read_text`).
- **What happened:**
  - `symlink_file` returned `err=Some(Uncategorized) raw_os=Some(1314)` (`ERROR_PRIVILEGE_NOT_HELD`, expected on Windows without Developer Mode / Admin).
  - Inside the restricted terminal sandbox, `cmd /c mklink /J` returned `exit code: 1`, `stderr="Access is denied.\r\n"`.
  - **Outside the sandbox on native Windows 11 (`tests/windows_junction_probe.rs`):** `mklink /J` succeeded and `cap-std v3.4.6` **blocked** `fs.read_text` through the junction (`Err(CapabilityDenied("... a path led outside of the filesystem"))`, exit `5`).
- **Why it failed or remains uncertain:** NTFS directory junctions are now **verified blocked** on native Windows 11; Developer-Mode `symlink_file` remains unverified locally due to unprivileged `os error 1314`.
- **Category & root cause:** Junctions: **Verified Confinement** (`cap-std` blocks); Developer-Mode symlinks: **Unverified / Environment-Dependent**.
- **What could potentially overcome it:** Run `exp1_2` / symlink probe in a Developer-Mode or CI Windows runner with symlink privileges enabled.
- **Retry with improved models/techniques?** Yes, for Developer-Mode symlinks in CI.

### 3.2 Linux `openat2(RESOLVE_BENEATH)` & macOS Cross-Platform Behavior
- **What was attempted:** Cross-platform verification of `cap-std` confinement and rename semantics.
- **Intended outcome:** Empirical confirmation on Linux, macOS, and Windows.
- **Exact technical experiment or test:** Only Windows NT `10.0.26200.0` was available in this environment.
- **What happened:** Linux and macOS paths were not executed.
- **Why it failed or remains uncertain:** Single-OS test environment.
- **Category & root cause:** **Unverified / Environment-Dependent**.
- **What could potentially overcome it:** GitHub Actions CI matrix (`windows-latest`, `ubuntu-latest`, `macos-latest`) starting in Milestone 1/2.
- **Retry with improved models/techniques?** Yes, via CI matrix.

### 3.3 Cross-Volume Rename Behavior (`C:` <-> `D:`)
- **What was attempted:** Verifying cross-drive atomic rename failure vs same-volume staging.
- **Intended outcome:** Empirical observation of cross-volume rename error vs same-volume rename success.
- **Exact technical experiment or test:** Tested same-volume (`std::env::temp_dir()`) in `exp1_2` and `exp3`; did not test moving across `C:` and `D:` drives inside sandbox.
- **What happened:** Same-volume `Dir::rename` succeeded cleanly; cross-volume behavior remains based on documented Win32 `MoveFileEx` / `cap-std` rules.
- **Why it failed or remains uncertain:** Sandbox restricts access to paths outside allowed workspace/temp dirs.
- **Category & root cause:** **Unverified / Environment-Dependent**.
- **What could potentially overcome it:** Test staging root fallback when `--state-dir` is on a different volume than `--allow-write`.
- **Retry with improved models/techniques?** Yes, by ensuring staging always lives inside the granted write root `W` (same volume by construction).

---

## 4. Solvable Design & Specification Gaps (NOT Impossible — Fix Before Milestone 1)

Every item below was exposed by code review and experiments and has been resolved in the revised `ARCHITECTURE.md` / `SPECIFICATION.md` / `ROADMAP.md`:

1. **`cap-std` blocks NTFS Alternate Data Streams? NO!** (`exp1_2::test_windows_device_names_and_ads`): `cap-std v3.4.6` blocked `CON`, `NUL`, `NUL.txt`, `COM1` (`os error 2`), **but ALLOWED `dir.create("allowed.txt:hidden_stream")`, `dir.create("file. ")`, and `dir.create("file.")` (`ok=true`)**. *Resolution (M1 implemented & tested):* `src/path_norm.rs` rejects `:`, `\`, trailing spaces/dots, NUL bytes, Win32 device names, and reserved runtime dirs (`.skillmchn-stage`, `.skillmchn`) before any `cap-std` call.
2. **Opening non-existent write dirs or file paths as `cap_std::fs::Dir` fails at `READY`** (`exp1_2::test_nonexistent_dir_and_file_root`): `Dir::open_ambient_dir` failed with `os error 2` (`NotFound`) on `./assets/optimized` and `os error 267` (`NotADirectory`) on `./notes.txt`. *Resolution (spec updated for M2):* Host `--allow-read`/`--allow-write` grants open existing parent directories as `cap_std::fs::Dir`; manifest paths resolve inside them and missing subdirs are created only at `COMMITTING`.
3. **Staging inside a child of a read root pollutes `fs.glob`!** (`exp3::test_glob_pollution_if_staging_inside_read_root` + M3 integration verification): Putting staging inside `./assets/optimized/` caused a walk over `./assets` to discover staged artifacts. *Resolution (M1–M3 implemented & tested):* Exclude `.skillmchn-stage` and `.skillmchn` unconditionally in `path_norm.rs`, `capability.rs`, and `fs.glob`.
4. **Agents cannot inspect staged outputs during `WAITING_FOR_AGENT` if staging is hidden/inaccessible!** *Resolution (spec updated for M4):* `HandoffRequest` includes `staged_preview_paths` and `resume` verifies staged SHA-256 digests.
5. **Flattening nested `fs.glob("**/*.{png,jpg,jpeg,webp}")` outputs into `dest_dir` collides silently** (`exp3::test_nested_output_collision`): *Resolution (spec updated for M1 schema / M5 ops):* `image.optimize` adds optional `base_dir: path` to preserve relative subpaths and errors on duplicate staged destination paths.
6. **`when`-skipped step reference hole** (`exp4::test_dag_ref_resolution_and_when_skip_hole`): *Resolution (M1 implemented & tested):* Added `{ step_ran: "<id>" }` predicate; referencing outputs of a `when`-guarded step from `outputs`, `postconditions`, or a downstream step without `{ step_ran: "<id>" }` in its `when` guard fails static validation (`exit 4`).
7. **Untagged `{ ref: ... }` vs literal objects ambiguity** (`exp4::test_untagged_ref_vs_literal_object_ambiguity`): *Resolution (M1 implemented & tested):* Custom `ValueSource` parser rejects sibling keys alongside `ref`/`path_join`/`literal` and adds `{ literal: ... }` for escaping literal maps containing `"ref"`.
8. **Concurrent `resume` race + CWD drift + `overwrite: true` rollback locking** (`exp3` & `exp5`): *Resolution:* `overwrite: true` deferred to `0.2.0` (`0.1.0` enforces `overwrite: false` create-only commits); M4 spec adds `resume.lock`, canonicalized host roots, staged SHA-256 verification, and split `exec_timeout_sec` / `handoff_timeout_sec`.
9. **`serde-saphyr` permissive defaults (`max_inclusion_depth: 24`, `max_aliases: 50_000`)**: *Resolution (M1 implemented & tested):* Compiled with `default-features = false, features = ["deserialize"]` (`!include` disabled at compile time), `DuplicateKeyPolicy::Error`, 1 MiB file cap, and strict `Budget` (`max_nodes: 10_000`, `max_aliases: 256`, `max_depth: 32`, `max_inclusion_depth: 0`).
10. **Milestone 3 create-only race & Windows rollback lock verification:** Real `OpenOptions::create_new(true)` race safety (`concurrent_barrier_destination_race_safe`) and Windows `share_mode(1)` rollback lock retention + post-unlock `recover_incomplete_transactions` (`commit_hooks_fault_injection_windows_lock_and_recovery`) are implemented and verified without requiring external dependencies beyond `cap-std`. `overwrite: true` backup/restore remains deferred to `0.2.0`.
11. **Milestone 4 crash-window & OS file-locking boundaries (no unjustified exactly-once claim):**
    - `skillmchn/state/v1` + `resume.lock` (`std::fs::File::try_lock()`) prevent concurrent same-run mutation cleanly on local filesystems (including automatic kernel lock release after `child.kill()` on Windows 11) and safely distinguish crash windows around step persistence, staging, and WAL commits. However, SKILLMCHN intentionally claims **recoverable/idempotent execution**, *not* strict global exactly-once execution: if a process crashes *after* staging an unrecorded file before `state.json` updates, `resume` refuses blind replay (`StateError`, exit `4`) and requires cancellation first; advisory `flock`/`LockFileEx` semantics remain weaker on remote network shares (NFS/SMB) than local NTFS/ext4.
