---
title: ADR-001 Single-File skillvm.yaml
tags: [adr, packaging, agentskills]
status: accepted
---

# ADR-001: Use `SKILL.md` + Single `skillvm.yaml` (Drop `skill.yaml` + `workflow.yaml`)

## Context
The initial concept proposed three root files per skill: `SKILL.md`, `skill.yaml`, and `workflow.yaml`. Meanwhile, the official Agent Skills specification (`agentskills.io`) already standardizes `SKILL.md` frontmatter for `name`, `description`, `license`, `compatibility`, `metadata`, and `allowed-tools`.

## Decision
Keep `SKILL.md` as the **single source of truth** for package identity and human metadata. Executable and Hybrid skills add **one** optional file: `skillvm.yaml` (`schema: skillvm/v1`). `skillvm.yaml` must not redefine `name` or `description`.

## Why
- Eliminates three-way metadata drift (`name`, `description`, `version`).
- Preserves 100% compatibility with existing `agentskills.io` Knowledge skills (`SKILL.md` only).
- Simplifies canonical fingerprinting in `package.rs`.

## Trade-offs
- Requires `package.rs` to parse both `SKILL.md` YAML frontmatter and `skillvm.yaml` during package load.

## Related
- [[Core Concepts & Terminology]]
- [[Language & Schema Design]]
