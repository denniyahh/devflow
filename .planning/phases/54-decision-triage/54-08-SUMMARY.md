---
phase: 54-decision-triage
plan: 08
subsystem: prompt, history, pipeline launch
status: complete
tags: [triage, override, prompt, D-17, TRIAGE-03, TRIAGE-01]
requires: ["54-02 (OVERRIDES_DELIVERED event)", "54-03 (answerer_kind)", "54-05 (ledger)", "54-07 (devflow decisions override)"]
provides:
  - devflow_core::history::{PendingOverride, pending_overrides}
  - devflow_core::prompt::{override_block, OVERRIDE_INTRODUCTION}
  - StageLaunch::overrides (crate-private) and the overrides_delivered emit in run_one_stage
  - ASK_POLICY heading "## Questions go through `devflow_ask`" plus one answerer sentence
affects: [every stage launch prompt, the seven question-policy prompt snapshots]
tech-stack:
  added: []
  patterns: ["delivery recorded by id after the agent ran, never inferred from stage_launched", "override text sealed with note_block's numbered markers"]
key-files:
  created:
    - crates/devflow-core/src/snapshots/devflow_core__prompt__tests__override_block.snap
  modified:
    - crates/devflow-core/src/history.rs
    - crates/devflow-core/src/prompt.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-core/src/snapshots/devflow_core__prompt__tests__claude_style_full_execute_fix_prompt_snapshot.snap
    - crates/devflow-core/src/snapshots/devflow_core__prompt__tests__full_execute_fix_prompt_{claude,opencode,hermes,antigravity,codex,pi}.snap
decisions:
  - "An override line without an override_id, a readable answer, or an operator overridden_by is not pending: it cannot be delivered truthfully or matched for delivery"
  - "Question and text answers are rendered with Rust debug quoting inside the block, so an embedded newline cannot fake a separate override line"
metrics:
  duration: 11min
  completed: 2026-11-25
actuals:
  tokens: 14400
  tasks: 3
  commits: 3
plan_head_before: 59fccec07e461395bef2791aa093c91fdbf6ff54
plan_head_after: a7a3c72b8f118baa440a4a28b9d3b3cc4c41cb65
---

# Phase 54 Plan 08: Overrides reach the next launch Summary

An operator override made since the last launch is appended to the next stage prompt as a sealed, one-line-per-question section, recorded delivered by `override_id` only after the agent actually ran; the question policy now says the operator or DevFlow triage answers and `answered_by` names which.

## What was built

- `history::pending_overrides(root, phase, run_started_at)`: the run's `question_overridden` lines (events.jsonl line order, operator-kind only) whose `override_id` no `overrides_delivered` line of the same run names; merged per question (latest `now`, `was` from the first, all ids), with the last `question_asked` text.
- `prompt::override_block`: `OVERRIDE_INTRODUCTION` plus one line per question inside `note_block`; `None` when empty, so a launch without overrides renders exactly what it did.
- `prepare_stage_launch` appends the block last and sets `StageLaunch::overrides`; `run_one_stage` emits `overrides_delivered` with those ids when `monitor::run_stage` returned `Ok`; the spawn-failure arm emits nothing.
- `ask_policy!`: heading reworded, one answerer sentence after "Wait for the answer and apply exactly that answer.", doc comment updated; `code_stage_prompt_is_unchanged_single_command_template` asserts the new heading.

## Verification

- Task 1: `the_next_launch_carries_the_override` RED (assertion: prompt lacked `q1`) then GREEN; `every_no_override_launch_renders_through_default_stage_prompt` passes unchanged.
- Task 2: all eight named tests pass with `INSTA_UPDATE=no`; `cargo semver-checks ... --baseline-rev origin/develop --release-type minor` exit 0, 202 checks pass.
- Task 3: `the_ask_policy_says_who_may_answer` RED (all four fragments missing) then GREEN; the other four named tests pass with `INSTA_UPDATE=no`; no `Questions go to the operator` left under `crates/`.
- Plan verification: `cargo nextest run -p devflow-core --lib` 1019/1019 passed; `cargo nextest run -p devflow --bin devflow` 603 passed, 3 skipped; clippy `-D warnings` clean; fmt clean.

## Deviations from Plan

1. [Rule 3 - Blocking] `cargo insta accept` is not installed here. Each pending `.snap.new` was read, and a script confirmed each of the seven re-accepted diffs is exactly the heading change plus the one sentence; the `.snap.new` files were then removed and the snapshots written with `INSTA_UPDATE=always`, and every snapshot test re-run with `INSTA_UPDATE=no`.
2. Task 2's tests passed on first run, because the plan places the implementation in Task 1. Negative control instead of a RED: with the `ran.is_ok()` guard removed, `a_failed_spawn_delivers_nothing` failed on its `overrides_delivered` assertion; the guard was restored.
3. Plan-level `cargo test -p ...` runs were done with `cargo nextest run -p ... --no-tests=fail`: the operator's bash-command-guard hook refuses `cargo test -p devflow-core --lib`, reading the package names as test-name filters.

## Known Stubs

None.

## TDD Gate Compliance

RED recorded for Tasks 1 and 3 (failing assertions before the change); Task 2 covered by the mutation control above.
