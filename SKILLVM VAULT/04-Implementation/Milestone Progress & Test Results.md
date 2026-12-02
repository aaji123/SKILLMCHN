---
title: Milestone Progress & Test Results
tags: [implementation, milestones, testing]
status: m2-complete
---

# Milestone Progress & Test Results

## Milestone Status

| Milestone | Scope | Status |
|---|---|---|
| **M1** | Package loader, `serde-saphyr` parser, path normalizer, typed IR & static flow validator, `validate`/`inspect` CLI, automation scripts | **Completed & Verified** |
| **M2** | Runtime `cap-std` capability manager, `fs.glob`/`stat`/`read_text`/`sha256`, runtime `expr` eval, `engine.rs`, `run` CLI, GitHub sync | **Completed & Verified** |
| **M3** | Contracts, same-volume `.skillmchn-stage`, WAL-before-move commit, `skillmchn/receipt/v1` | Planned (awaiting approval) |
| **M4** | Resumable hybrid handoffs (`agent`/`approval`), `resume.lock`, staged digests | Planned |
| **M5** | Feature-gated `ops-image` (`image-optimizer`), 3-way benchmark harness, release | Planned |

## Observed Milestone 2 & Post-Rename Verification Results (`skillmchn 0.1.0`)

Executed on `rustc 1.99.1`, `cargo 1.99.1`, `Windows NT 10.0.26200.0` via `scripts/verify.ps1`, `scripts/test-security.ps1`, and unsandboxed `windows_junction_probe` after the `SKILLVM` → `SKILLMCHN` rename:

- **`cargo fmt --check`:** Passed (`exit 0`).
- **`cargo clippy --offline --all-targets -- -D warnings`:** Passed (`exit 0`).
- **`cargo test --offline`:** **17 passed, 0 failed**
  - Unit tests (`src/lib.rs` / `path_norm`): `2 passed`.
  - `tests/package_validation.rs`: `3 passed`.
  - `tests/manifest_and_ir.rs`: `3 passed`.
  - `tests/security_regressions.rs`: `5 passed`.
  - `tests/m2_engine_and_caps.rs`: `3 passed` (`dir-inventory` w/ and w/o hashes + sorted globs + `.skillmchn*` exclusion; capability intersection denial & exit `5`; `max_output_bytes`, `max_items`, `ContractFailed`, and M3 `UnsupportedInMilestone`).
  - `tests/windows_junction_probe.rs`: `1 passed` (inside sandbox: `mklink /J` denied by sandbox ACLs; **outside sandbox on native Windows 11:** `mklink /J` created and `cap-std v3.4.6` blocked reading `junc/secret.txt` with `Err(CapabilityDenied("... a path led outside of the filesystem"))`).
- **`cargo build --offline --release`:** Passed (`exit 0`, built `target/release/skillmchn.exe`).
- **CLI Smoke Checks:**
  - `skillmchn --version` -> `skillmchn 0.1.0` (`exit 0`)
  - `validate` & `inspect --json` on `examples/hello-checksum`, `examples/image-optimizer`, `examples/dir-inventory` -> `exit 0`
  - `run examples/dir-inventory --allow-read <tmp> --json` -> `file_count=1` (`exit 0`)
  - `run examples/dir-inventory --json` (without `--allow-read`) -> `exit 5` (`CapabilityDenied`)
- **`scripts/check-docs.ps1`:** Passed (`exit 0`, root docs + obsolete-`skillvm` guard + Obsidian WikiLinks + script registry verified).

## Related
- [[Development Automation & Scripts]]
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- Root roadmap: `../ROADMAP.md`
