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
5. **Preventing external mutations during multi-minute pauses** (cannot hold exclusive directory-tree locks across exited CLI runs; mitigated by detecting tampering via staged SHA-256 digests).

## Unverified / Environment-Dependent
- **Live NTFS directory junctions (`mklink /J`) and Developer-Mode symlinks under `cap-std`:** Blocked by terminal sandbox ACLs during pre-implementation experiments; must be verified outside the sandbox in Milestone 2.
- **Linux (`openat2`) and macOS behavior:** Only Windows NT `10.0.26200.0` has been executed so far.

## Related
- [[Pre-Implementation Experiments]]
- [[Security Model & Threat Analysis]]
- [[Future Roadmap & Deferred Features]]
