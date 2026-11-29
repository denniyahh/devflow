---
phase: 54-decision-triage
plan: 14
subsystem: agents
tags: [antigravity, mcp, devflow_ask, spike]
status: complete

requires:
  - phase: 54-13
    provides: the in-Plan discuss route proven for codex, claude and pi
provides:
  - spike record — `agy --settings` cannot register an MCP server for one launch; antigravity keeps its named refusal
affects: [antigravity ACP driver follow-up (#353)]

actuals:
  tokens: 0
  tasks: 1
  commits: 1

tech-stack:
  added: []
  patterns: []

key-files:
  created: []
  modified: []

key-decisions:
  - "agy --settings takes settings.json keys only; it rejects mcpServers, so there is no per-launch MCP registration for antigravity. Tasks 2-3 skipped per the plan's not-registered branch; refusal kept; ACP route filed as #353"

requirements-completed: []
---

# Phase 54 Plan 14: antigravity devflow_ask registration probe — Summary

antigravity cannot register `devflow_ask` through `agy --settings`, so it keeps its named refusal for the in-Plan discuss route. Taking it through the route needs the ACP transport, a larger driver change filed as #353.

## Task 1 — registration probe (checkpoint, run by the Code-stage agent)

- Operator approved the two paid launches through `devflow_ask` (blocking-human, 18e194e2596bc838, `approve`).
- Scratch build: `devflow 4.0.0-alpha.2 (cea2f1d9eb6eca7c188a9054434a1e06224fcbca, clean)`, worktree HEAD cea2f1d, under `$HOME/.cache/devflow-54-scratch/54-14/install`. agy 1.5.18.
- `~/.gemini/antigravity/mcp_config.json` sha256 before: `c45663c5ded24e21c402bbaa54616a2ba717c13d2e3e5567a7549a8682e647bf`; after: the same (unchanged).
- With `--settings '{"mcpServers":{"devflow":{"command":"<scratch>/mcp-wrap.sh","args":[…]}}}'` plus the driver argv (`--input-format stream-json --output-format stream-json --print-timeout 60m`) and the one-message stream-json prompt: agy exited 1 with `Error: --settings: unknown setting "mcpServers"`. The wrapper never ran, so `mcp-in.jsonl` was never created: no JSON-RPC methods were logged (no `initialize`, no `tools/list`).
- Control without `--settings`: exit 0; reply: "No MCP server named `devflow` is configured or available in this session, so there are 0 tools to list." No `mcp-in.jsonl`.
- `agy --help`: `--settings` is "a JSON object of settings.json keys"; MCP servers are managed only by the persistent `agy mcp add/remove` (mcp_config.json). That is global config, not per launch.
- Resume-signal "not registered" sent through `devflow_ask` (blocking-human, 18e79515d85ad5e0); the operator signed off `not-registered`.
- The wrapper, its (never-created) log and the scratch root `$HOME/.cache/devflow-54-scratch/54-14` were deleted by recorded path.

## Tasks 2-3 — skipped

Skipped per the plan's resume-signal branch ("not registered"): no driver change and no live antigravity discuss spike. The antigravity refusal and its OPERATIONS.md wording (no MCP registration) stay as they are.

## Follow-up

- #353: drive antigravity over ACP (`agy acp`), passing `devflow_ask` in the session's MCP server list. The first step is a probe that `session/new` with an `mcpServers` entry reaches the server.

## Deviations from Plan

The orchestrator, not an executor, wrote this SUMMARY, because the plan's only executed task is the Code-stage agent's checkpoint and the branch it took writes no code.

## Self-Check: PASSED

No source files were changed. Issue #353 exists. The scratch root no longer exists.
