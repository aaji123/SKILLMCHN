---
title: Security Model & Threat Analysis
tags: [security, cap-std, windows]
status: partial-m1
---

# Security Model & Threat Analysis

> **Implementation Status:** `path_norm.rs`, `package.rs` (`cap-std` package loading), `manifest.rs` YAML DoS budgets, and static capability/policy validation (`network: false`, `shell: false`, `overwrite: false`) are **implemented and tested in Milestone 1**. Runtime `--allow-read`/`--allow-write` `Dir` confinement and `fs.glob` exclusion run in Milestone 2.

## Three-Layer Enforcement
1. **Manifest (`skillvm.yaml`):** Declares `filesystem.read` and `filesystem.write` paths/subpaths (referencing only literals, `path_join`, and `input.<name>`). `overwrite`, `network`, and `shell` must be `false` in `0.1.0`.
2. **Host Grant (CLI / API, M2):** Caller grants existing parent directories (`--allow-read <dir>`, `--allow-write <dir>`). Declared manifest paths must resolve strictly inside a granted parent.
3. **Runtime Enforcement (`path_norm.rs` + `cap-std`):**
   - `path_norm.rs` runs **before** `cap-std` and rejects empty strings, NUL bytes, `\`, `:` (blocks drive letters & **NTFS Alternate Data Streams**), leading `/`, `..`, trailing `.` or ` ` on any component, Win32 reserved devices (`CON`, `PRN`, `AUX`, `NUL`, `COM0`..`COM9`, `LPT0`..`LPT9`), and `.skillvm-stage` / `.skillvm`.
   - Why `path_norm.rs` is mandatory: [[Pre-Implementation Experiments]] (`exp1_2`) proved `cap-std v3.4.6` blocked `CON`/`NUL`/`COM1` and `../`, **but allowed** `allowed.txt:hidden_stream` (ADS), `file. `, and `file.`.

## Threat & Mitigation Summary
- **YAML bombs / `!include`:** Mitigated in M1 via `serde-saphyr` compile-time feature removal + `Budget` + 1 MiB file cap.
- **Symlink escapes:** Mitigated via `cap-std` (`openat2` on Linux; handle-relative checks on Windows). *Note:* Native Windows NTFS junction (`mklink /J`) testing outside the restricted terminal sandbox remains pending—see [[Known Limitations & Impossible Boundaries]].
- **Resume tampering & double-commit:** Mitigated in M4 design via `resume.lock`, canonicalized host roots, `skill_fingerprint`, and staged SHA-256 verification.

## Related
- [[Filesystem Staging & Rollback]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
- [[Known Limitations & Impossible Boundaries]]
