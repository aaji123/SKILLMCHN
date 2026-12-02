---
title: Security Model & Threat Analysis
tags: [security, cap-std, windows]
status: active-m4
---

# Security Model & Threat Analysis

> **Implementation Status:** `path_norm.rs`, `package.rs`, `manifest.rs` YAML DoS budgets (M1), runtime `CapabilityManager` read/write intersection grants and native Windows NTFS junction blocking (M2), create-only staged writes (`fs.write_text`) and WAL recovery hardening (M3), **and** `state.json` tamper/version checks, OS `resume.lock`, staged SHA-256 verification on resume, and strict `HandoffResponse` schema checks (M4) are **implemented and tested**. Feature-gated `ops-image` (`M5`) remains scheduled next.

## Three-Layer Enforcement
1. **Manifest (`skillmchn.yaml`):** Declares `filesystem.read` and `filesystem.write` paths/subpaths (referencing only literals, `path_join`, and `input.<name>`). `overwrite`, `network`, and `shell` must be `false` in `0.1.0`.
2. **Host Grant (CLI / API, M2):** Caller grants existing parent directories (`--allow-read <dir>`, `--allow-write <dir>`). Declared manifest paths must resolve strictly inside a granted parent.
3. **Runtime Enforcement (`path_norm.rs` + `cap-std`):**
   - `path_norm.rs` runs **before** `cap-std` and rejects empty strings, NUL bytes, `\`, `:` (blocks drive letters & **NTFS Alternate Data Streams**), leading `/`, `..`, trailing `.` or ` ` on any component, Win32 reserved devices (`CON`, `PRN`, `AUX`, `NUL`, `COM0`..`COM9`, `LPT0`..`LPT9`), and `.skillmchn-stage` / `.skillmchn`.
   - Why `path_norm.rs` is mandatory: [[Pre-Implementation Experiments]] (`exp1_2`) proved `cap-std v3.4.6` blocked `CON`/`NUL`/`COM1` and `../`, **but allowed** `allowed.txt:hidden_stream` (ADS), `file. `, and `file.`.

## Threat & Mitigation Summary
- **YAML bombs / `!include`:** Mitigated in M1 via `serde-saphyr` compile-time feature removal + `Budget` + 1 MiB file cap.
- **Symlink & NTFS junction escapes:** Mitigated via `cap-std` (`openat2` on Linux; handle-relative checks on Windows). Native unsandboxed Windows 11 testing (`tests/windows_junction_probe.rs`) empirically confirmed `cap-std v3.4.6` blocks `mklink /J` escapes (`"a path led outside of the filesystem"`, surfaced as `CapabilityDenied` exit `5`). Developer-Mode `symlink_file` remains unverified (`os error 1314`). See [[Known Limitations & Impossible Boundaries]].
- **Resume tampering & double-commit:** Implemented & tested in M4 (`src/state.rs`, `src/staging.rs`, `tests/m4_durable_resume_handoffs.rs`): OS `File::try_lock()` on `resume.lock`, canonicalized host roots, `inputs_sha256` + `config_fingerprint`, `skill_fingerprint`, per-file staged SHA-256 verification, and 1 MiB bounded `HandoffResponse` schema checks.

## Related
- [[Filesystem Staging & Rollback]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
- [[Known Limitations & Impossible Boundaries]]
