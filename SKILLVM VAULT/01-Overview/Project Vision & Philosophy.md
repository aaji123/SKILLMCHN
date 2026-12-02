---
title: Project Vision & Philosophy
tags: [overview, philosophy]
status: active
---

# Project Vision & Philosophy

SKILLMCHN is a lightweight, local-first Rust execution runtime for [Agent Skills (`agentskills.io`)](https://agentskills.io). Its core thesis is:

> **Let agents reason. Let the runtime execute. Verify what happened.**

## Why SKILLMCHN Exists
Traditional Agent Skills rely on an LLM reading Markdown instructions and improvising shell/tool invocations every run. That wastes tokens, creates inconsistent error handling, lacks strict capability boundaries, and leaves partial writes behind on failure.

SKILLMCHN shifts deterministic work into a typed, capability-enforced runtime while preserving explicit pause/resume handoffs for reasoning and subjective evaluation.

## What SKILLMCHN Is Not
- Not an agent framework or LLM wrapper (contains zero built-in LLM logic).
- Not a custom bytecode VM (interprets a statically validated typed IR).
- Not an MCP replacement (stays transport-agnostic in `0.1.0`; MCP adapter planned for `0.2.0`).
- Not a daemon or container platform (single zero-daemon binary using `cap-std`).

## Related
- [[Core Concepts & Terminology]]
- [[System Architecture]]
- [[Future Roadmap & Deferred Features]]
- Root context: `../RESEARCH.md`
