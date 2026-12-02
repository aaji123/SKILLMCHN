---
title: SKILLVM Knowledge Base
tags: [skillvm, index]
status: active
---

# SKILLVM Vault

> **Let agents reason. Let the runtime execute. Verify what happened.**

This Obsidian vault is the living engineering knowledge base for **SKILLVM** (`0.1.0`), tracking architecture, ADRs, implementation details, security boundaries, empirical experiments, and milestone verification.

- **Current Stage:** Milestone 2 Complete (`run` for `op`/`assert`, `cap-std` capability enforcement, `fs.*` read ops, GitHub sync)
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
- [[ADR-001 Single-File skillvm.yaml]]
- [[ADR-002 Single Crate & Dependencies]]
- [[ADR-003 Defer overwrite-true to 0.2]]
- [[ADR-004 Strict Path Normalization & Flow-Safe when]]

## 4. Implementation & Automation
- [[Module Reference (Milestone 1)]]
- [[Module Reference (Milestone 2)]]
- [[CLI Reference & Usage]]
- [[Development Automation & Scripts]]
- [[Milestone Progress & Test Results]]

## 5. Research, Experiments & Boundaries
- [[Pre-Implementation Experiments]]
- [[Known Limitations & Impossible Boundaries]]
- [[Future Roadmap & Deferred Features]]
