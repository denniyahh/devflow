# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Hits scored 0.48–0.74 similarity against a nonsense-query control of 0.23–0.27. The palace KG has no facts under the entity `auto-answer` (only 54.4 plan-title candidates).

## Prior decisions
- Calibration runs from the ask server's `after_reply` hook, after the operator's answer is sent and the ask lock is released. A proposal write waits at most 5 s for the calibration lock, then skips; the next label retries it. `calibration approve` keeps the blocking wait. (Bears on #425, #428, #429.) — 54.4-17-SUMMARY.md (WR-02), 54.4-LEARNINGS.md; drawers `drawer_devflow_milestones_4b994c19381f1a61cd7deadb`, `drawer_devflow_milestones_f56311fdcf2d80b6b33a324c`
- Threshold precedence: explicit `devflow.toml` keys, then the approved calibration for the configured model, then the defaults 0.92 and 0.37. `.devflow/calibration.jsonl` is append-only, survives `devflow discard` and holds no question text; `.devflow/.calibration.lock` is the one lock proposals and approval share. (Bears on #426, #427, #428.) — 54.4-10-PLAN.md; drawer `drawer_devflow_planning_6d5dbe72f3016934dcfa61b1`
- An invalid `audit_rate` becomes rate 1.0, not escalate-all; `jev_agreed` is recorded only when the operator answered the audit first. — 54.4-LEARNINGS.md; drawer `drawer_devflow_milestones_f56311fdcf2d80b6b33a324c`
- `cut-pr-branch.sh` got its scope regex, the pre-replay skipped-commit listing on stderr and the repeatable `--include <sha>` option in Phase 52.1, with its first behavioural tests. Phase 50's close-out had dropped nine review commits. (The contract D-09 leaves unchanged.) — 52.1-03-PLAN.md; drawers `drawer_devflow_planning_12c85106730c9edb8f1e08ca`, `drawer_devflow_planning_1c026518867e797352e240e4`

## Patterns
- Each fix is a `test(...)` commit that fails, then a `fix(...)` commit that passes; a test-only task that passes first time carries a must-trip showing it fails for the right reason. — 54.4-17-SUMMARY.md (TDD Gate Compliance)
- A regex or gate string goes into a plan as the exact bytes research tested in both directions. — 52.1-03-PLAN.md

## Surprises / gotchas
- The palace's copy of `54.6-CONTEXT.md` predates today's two operator answers: its D-09 still has `close-phase.sh` passing `$WORKSPACE_BRANCH` to the cutter, and its D-04 does not cover the agent prompt. The file in this phase directory is the current one. — drawer `drawer_devflow_decisions_601b50d1cb21d3c242360093`
