---
title: Pre-Implementation Experiments
tags: [research, experiments, windows, cap-std, serde-saphyr]
status: completed
---

# Pre-Implementation Experiments

Executed in an isolated scratch Cargo crate (`skillvm_audit_experiments`) on `rustc 1.99.1`, `Windows NT 10.0.26200.0`, `cap-std v3.4.6`, `cap-tempfile v3.4.6`, `serde-saphyr v2.2.0` (`18/18` scratch tests passed).

## Key Empirical Findings
1. **`exp1_2` — Windows `cap-std` Boundaries:**
   - Traversal (`../`), absolute/UNC/`\\?\`, and `CON`/`NUL`/`COM1` were blocked by `cap-std`.
   - **Critical Gap Found:** `cap-std v3.4.6` permitted `allowed.txt:hidden_stream` (NTFS ADS), `file. `, and `file.` (`ok=true`). Fixed via `path_norm.rs` in Milestone 1 ([[ADR-004 Strict Path Normalization & Flow-Safe when]]).
   - `Dir::open_ambient_dir` failed on missing subdirs (`NotFound` code `2`) and file paths (`NotADirectory` code `267`), driving the existing-parent grant model.
   - Unprivileged `symlink_file` failed (`os error 1314`), and `mklink /J` / `hard_link` failed (`Access is denied`) inside the sandbox ACLs (must be verified unsandboxed in M2).
   - `Dir::rename` overwrote unlocked targets, failed (`os error 5` / `os error 32`) against `FILE_SHARE_READ`-only handles, and recovered via bounded retry after handle release.
2. **`exp3` — Staging & WAL Rollback:**
   - Staging inside `./assets/optimized/` polluted naive `./assets` globs (`optimized/<uuid>/hero.png`).
   - WAL-before-move restored all 5 overwritten files after a mid-commit `os error 32` lock, **but** locking a newly overwritten file (`file_1.txt`) caused reverse rollback itself to fail (`os error 5`), motivating [[ADR-003 Defer overwrite-true to 0.2]].
   - Flattening `sub1/hero.png` + `sub2/hero.png` collided without `base_dir` relative-path preservation.
3. **`exp4` — YAML Budgets & Reference Soundness:**
   - `serde-saphyr v2.2.0` defaults are permissive (`max_nodes: 250_000`, `max_aliases: 50_000`, `max_inclusion_depth: 24`); strict `Budget` rejected billion-laughs (`Nodes { nodes: 2001 }`) and 200-deep nesting (`recursion limit exceeded`).
   - `#[serde(untagged)]` silently dropped sibling keys on `{ ref: ... }`, and naive static checking missed `when`-skipped downstream reads.
4. **`exp5` — Handoff & Resume Races:**
   - Concurrent `resume` without a lock double-committed (`commits = 2`); `OpenOptions::create_new` serialized cleanly (`commits = 1`).
   - Relative paths broke under CWD drift; modifying staged files kept `skill_fingerprint` valid while per-file staged SHA-256 caught tampering.

## Related
- [[Known Limitations & Impossible Boundaries]]
- Root records: `../PRE_IMPLEMENTATION_AUDIT.md` | `../IMPOSSIBLE.md`
