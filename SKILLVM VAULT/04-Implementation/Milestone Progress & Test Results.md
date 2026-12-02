---
title: Milestone Progress & Test Results
tags: [implementation, milestones, testing]
status: m3-complete
---

# Milestone Progress & Test Results

## Milestone Status

| Milestone | Scope | Status |
|---|---|---|
| **M1** | Package loader, `serde-saphyr` parser, path normalizer, typed IR & static flow validator, `validate`/`inspect` CLI, automation scripts | **Completed & Verified** |
| **M2** | Runtime `cap-std` capability manager, `fs.glob`/`stat`/`read_text`/`sha256`, runtime `expr` eval, `engine.rs`, `run` CLI, GitHub sync | **Completed & Verified** |
| **M3** | Contracts, same-volume `.skillmchn-stage` (`cap_std::fs::Dir`), WAL-before-move `create_new(true)` commit, rollback/recovery, `fs.write_text`, three-tier `skillmchn/receipt/v1` | **Completed & Verified** |
| **M4** | Resumable hybrid handoffs (`agent`/`approval`), `resume.lock`, staged digests, memoized step state | Planned |
| **M5** | Feature-gated `ops-image` (`image-optimizer`), 3-way benchmark harness, release | Planned |

## Observed Milestone 3 Verification Results (`skillmchn 0.1.0`)

Executed on `rustc 1.99.1`, `cargo 1.99.1`, `Windows NT 10.0.26200.0` via `scripts/verify.ps1` and `scripts/test-security.ps1`:

- **`cargo fmt --check`:** Passed (`exit 0`).
- **`cargo clippy --offline --all-targets -- -D warnings`:** Passed (`exit 0`, zero warnings across lib, bin, and all integration tests).
- **`cargo test --offline`:** **24 passed, 0 failed**
  - Unit tests (`src/lib.rs` / `path_norm`): `2 passed`.
  - `tests/package_validation.rs`: `3 passed`.
  - `tests/manifest_and_ir.rs`: `3 passed`.
  - `tests/security_regressions.rs`: `5 passed`.
  - `tests/m2_engine_and_caps.rs`: `3 passed`.
  - `tests/m3_staging_wal_receipts.rs`: `7 passed` (`hello-checksum` e2e & CLI `--json`, read-your-own-writes & `.skillmchn*` glob exclusion, overwrite/duplicate prevention, write capability/path attacks & `max_output_bytes`, postcondition failure rollback, `Barrier` concurrent destination race, `CommitHooks` fault injection + Windows `share_mode(1)` lock WAL retention & idempotent recovery + malformed/unsafe WAL preservation).
  - `tests/windows_junction_probe.rs`: `1 passed` (`mklink /J` created and `cap-std v3.4.6` blocked reading `junc/secret.txt` with `Err(CapabilityDenied("... a path led outside of the filesystem"))`).
- **`cargo build --offline --release`:** Passed (`exit 0`, built `target/release/skillmchn.exe`).
- **CLI Smoke Checks:**
  - `skillmchn --version` -> `skillmchn 0.1.0` (`exit 0`)
  - `validate` & `inspect --json` on `examples/hello-checksum`, `examples/image-optimizer`, `examples/dir-inventory` -> `exit 0`
  - `run examples/dir-inventory --allow-read <tmp> --json` -> `skillmchn/receipt/v1`, `file_count=1` (`exit 0`)
  - `run examples/dir-inventory --json` (omitting `--allow-read`) -> `exit 5` (`CapabilityDenied`)
  - `run examples/hello-checksum --allow-read <tmp> --allow-write <out> --json` -> `skillmchn/receipt/v1`, `1 file committed`, `.skillmchn-stage` cleaned (`exit 0`)
  - `run examples/hello-checksum` collision to same destination -> `exit 1` (`failed`), existing checksum untouched
  - `run examples/hello-checksum` omitting `--allow-write` -> `exit 5` (`CapabilityDenied`)
- **`scripts/check-docs.ps1`:** Passed (`exit 0`, root docs + obsolete-`skillvm` guard + Obsidian WikiLinks + script registry verified).

## Related
- [[Development Automation & Scripts]]
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- Root roadmap: `../ROADMAP.md`
