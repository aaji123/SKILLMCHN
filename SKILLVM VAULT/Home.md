---
title: SKILLMCHN Knowledge Base
tags: [skillmchn, index]
status: active
---

# SKILLMCHN Vault

> **Pronounced:** *"skill machine"* — **Let agents reason. Let the runtime execute. Verify what happened.**

This Obsidian vault is the living engineering knowledge base for **SKILLMCHN** (renamed pre-1.0 from `SKILLVM` on `2026-12-02`), tracking architecture, ADRs, niche research, implementation details, security boundaries, empirical experiments, and milestone verification.

- **Current Stage:** Milestones 1–4 Implemented (`skillmchn` CLI, `cap-std` confinement, `fs.glob`/`stat`/`read_text`/`sha256`/`write_text`, WAL-first create-only staging/rollback, durable `skillmchn/state/v1`, OS `resume.lock`, memoization, `agent`/`approval` handoffs, `status`/`cancel`, `skillmchn/receipt/v1`)
- **Root Documents:** `../README.md` | `../ARCHITECTURE.md` | `../SPECIFICATION.md` | `../ROADMAP.md` | `../RESEARCH.md` | `../PRE_IMPLEMENTATION_AUDIT.md` | `../IMPOSSIBLE.md`

---

## 1. Overview
- [[Project Vision & Philosophy]]
- [[Core Concepts & Terminology]]

## 2. Architecture & Design
- [[System Architecture]]
- [[Execution Model & State Machine]]
- [[Language & Schema Design]]
- [[Security Model & Threat Analysis]]
- [[Filesystem Staging & Rollback]]

## 3. Architectural Decision Records (ADRs)
- [[ADR-001 Single-File skillmchn.yaml]]
- [[ADR-002 Single Crate & Dependencies]]
- [[ADR-003 Defer overwrite-true to 0.2]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]
- [[ADR-005 Rename SKILLVM to SKILLMCHN]]
- [[ADR-006 Direction A & Create-Only WAL Commits]]
- [[ADR-007 Durable State, OS File Locking & Crash-Window Memoization]]

## 4. Implementation & Automation
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[Module Reference (Milestone 3)]]
- [[Module Reference (Milestone 4)]]
- [[CLI Reference & Usage]]
- [[Development Automation & Scripts]]
- [[Milestone Progress & Test Results]]

## 5. Research, Market Landscape & Boundaries
- [[Agent Execution Niche & Market Analysis]]
- [[SkVM (SOSP 2026) Comparison]]
- [[Adjacent Runtimes (AX, Temporal, OpenAI, Sandboxes)]]
- [[Open Architectural Questions]]
- [[Pre-Implementation Experiments]]
- [[Known Limitations & Impossible Boundaries]]
- [[Future Roadmap & Deferred Features]]
