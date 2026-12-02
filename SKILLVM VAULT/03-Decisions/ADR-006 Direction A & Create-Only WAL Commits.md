---
title: ADR-006 Direction A & Create-Only WAL Commits
tags: [adr, architecture, staging, decisions]
status: accepted
---

# ADR-006: Direction A Positioning & Create-Only WAL Commits (M3)

- **Status:** Accepted (`2026-12-02`)
- **Context:** Following Milestone 2 and niche analysis across SkVM, Temporal, OpenAI Agents SDK, and MCP, SKILLMCHN needed finalized product positioning and a crash-safe, race-safe commit protocol for Milestone 3 on Windows and POSIX without adding external dependencies or locking daemons.

## Decisions
1. **Product Direction A (Structured Skill Execution Runtime):** SKILLMCHN focuses exclusively on local-first, zero-daemon capability-confined execution of typed `skillmchn/v1` skill workflows rather than distributed orchestration (Direction B) or NL-to-code compilation (Direction C).
2. **Create-Only Commits (`overwrite: false` in `0.1.0`):** `StagingManager` validates target non-existence in staging and places files exclusively via `OpenOptions::create_new(true)`. Because `cap_std::fs::Dir::rename` overwrites existing targets on POSIX, `create_new(true)` closes TOCTOU destination races deterministically across concurrent runs. `overwrite: true` backup/restore remains deferred to `0.2.0` ([[ADR-003 Defer overwrite-true to 0.2]]).
3. **Directory-Handle Staging via `cap_std::fs::Dir`:** Stage files and `commit_wal.json` (`skillmchn/wal/v1`) inside `.skillmchn-stage/<run_id>/` anchored to each `WriteGrant.dir` rather than adding `cap-tempfile`, keeping dependency count minimal and dropping open Windows `Dir` handles before directory deletion.
4. **Three-Tier Receipt Separation (`skillmchn/receipt/v1`):** Receipts separate `runtime_observed`, `operation_reported`, and `agent_claimed`, recording `enforced`/`validated`/`failed`/`not_run` (never `proven`).
5. **Conditional-Step Safety & M4 Boundary:** Retain `{ step_ran: "<id>" }` static validation from [[ADR-004 Strict Path Normalization & Flow-Safe when]]; defer Temporal-style step-output memoization and `resume.lock` durable resumption to Milestone 4.

## Related
- [[Filesystem Staging & Rollback]]
- [[Open Architectural Questions]]
- [[Module Reference (Milestone 3)]]
