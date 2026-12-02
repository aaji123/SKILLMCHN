---
title: Security Model & Threat Analysis
tags: [security, cap-std, windows]
status: partial-m1
---

# Security Model & Threat Analysis

> **Implementation Status:** `path_norm.rs`, `package.rs`, `manifest.rs` YAML DoS budgets, static capability/policy validation (M1), **and** runtime `CapabilityManager` intersection grants, `fs.glob` `.skillmchn-stage`/`.skillmchn` exclusion, and native Windows NTFS junction blocking (`cap-std v3.4.6`) (M2) are **implemented and tested**. Staging writes (`M3`) and `resume.lock` handoffs (`M4`) remain scheduled next.

## Three-Layer Enforcement
1. **Manifest (`skillmchn.yaml`):** Declares `filesystem.read` and `filesystem.write` paths/subpaths (referencing only literals, `path_join`, and `input.<name>`). `overwrite`, `network`, and `shell` must be `false` in `0.1.0`.
2. **Host Grant (CLI / API, M2):** Caller grants existing parent directories (`--allow-read <dir>`, `--allow-write <dir>`). Declared manifest paths must resolve strictly inside a granted parent.
3. **Runtime Enforcement (`path_norm.rs` + `cap-std`):**
   - `path_norm.rs` runs **before** `cap-std` and rejects empty strings, NUL bytes, `\`, `:` (blocks drive letters & **NTFS Alternate Data Streams**), leading `/`, `..`, trailing `.` or ` ` on any component, Win32 reserved devices (`CON`, `PRN`, `AUX`, `NUL`, `COM0`..`COM9`, `LPT0`..`LPT9`), and `.skillmchn-stage` / `.skillmchn`.
   - Why `path_norm.rs` is mandatory: [[Pre-Implementation Experiments]] (`exp1_2`) proved `cap-std v3.4.6` blocked `CON`/`NUL`/`COM1` and `../`, **but allowed** `allowed.txt:hidden_stream` (ADS), `file. `, and `file.`.

## Threat & Mitigation Summary
- **YAML bombs / `!include`:** Mitigated in M1 via `serde-saphyr` compile-time feature removal + `Budget` + 1 MiB file cap.
- **Symlink & NTFS junction escapes:** Mitigated via `cap-std` (`openat2` on Linux; handle-relative checks on Windows). Native unsandboxed Windows 11 testing (`tests/windows_junction_probe.rs`) empirically confirmed `cap-std v3.4.6` blocks `mklink /J` escapes (`"a path led outside of the filesystem"`, surfaced as `CapabilityDenied` exit `5`). Developer-Mode `symlink_file` remains unverified (`os error 1314`). See [[Known Limitations & Impossible Boundaries]].
- **Resume tampering & double-commit:** Mitigated in M4 design via `resume.lock`, canonicalized host roots, `skill_fingerprint`, and staged SHA-256 verification.

## Related
- [[Filesystem Staging & Rollback]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
- [[Known Limitations & Impossible Boundaries]]
