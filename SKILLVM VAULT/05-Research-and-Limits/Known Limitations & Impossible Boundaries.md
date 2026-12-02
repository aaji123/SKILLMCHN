---
title: Known Limitations & Impossible Boundaries
tags: [limits, impossible, security, windows]
status: active
---

# Known Limitations & Impossible Boundaries

Full 8-part technical records live in `../IMPOSSIBLE.md`. Summary by category:

## Genuinely Impossible (OS / Process Constraints)
1. **Power-loss multi-file ACID commits** on standard NTFS/ext4/APFS without a database or CoW filesystem.
2. **Guaranteed rollback of `overwrite: true` on Windows** if an external reader locks a just-committed file without `FILE_SHARE_DELETE` (mitigated in `0.1.0` by deferring `overwrite: true` to `0.2.0` per [[ADR-003 Defer overwrite-true to 0.2]]).
3. **Hard-link isolation** via `cap-std` path confinement alone (hard links share underlying inodes with no path provenance).
4. **Hard per-run memory caps (`max_memory_mb`)** inside a single pure-Rust native process (awaits Wasmtime linear memory limits in `0.3.0`).
5. **Preventing external mutations during multi-minute pauses** (cannot hold exclusive directory-tree locks across exited CLI runs; mitigated by detecting tampering via `skill_fingerprint`, `inputs_sha256`, `config_fingerprint`, and staged `.part` SHA-256 digests verified on `resume` in M4).
6. **Exactly-once guarantees across unrecorded staged writes & network shares:** Crash recovery guarantees recoverable/idempotent execution rather than global exactly-once semantics; if a crash occurs *after* writing an unrecorded `.part` file before `state.json` updates, `resume` refuses blind replay (`exit 4`) until `cancel`. Advisory `File::try_lock()` guarantees are weaker on network shares (NFS/SMB) than local NTFS/ext4.

## Verified & Unverified Environment Boundaries
- **Verified on native Windows 11 (`NT 10.0.26200.0`):** `tests/windows_junction_probe.rs` executed outside the sandbox confirmed `cap-std v3.4.6` blocks unprivileged NTFS directory junctions (`mklink /J`) pointing outside the granted directory (`"a path led outside of the filesystem"`, exit `5`). `tests/m3_staging_wal_receipts.rs` verified `OpenOptions::create_new(true)` race safety and Windows `share_mode(1)` rollback lock recovery. `tests/m4_durable_resume_handoffs.rs` verified Windows `File::try_lock()` contention and automatic kernel lock release after abrupt child process termination (`child.kill()`).
- **Unverified / Environment-Dependent:** Windows Developer-Mode `symlink_file` (`os error 1314` without Developer Mode) and Linux (`openat2`) / macOS CI targets.

## Related
- [[Pre-Implementation Experiments]]
- [[Security Model & Threat Analysis]]
- [[Future Roadmap & Deferred Features]]
