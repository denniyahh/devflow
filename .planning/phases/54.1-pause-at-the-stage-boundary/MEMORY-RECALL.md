# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp · Control: nonsense query scored distance 0.80; hits below at 0.26–0.46_

## Prior decisions
- `--until <stage>` halts inside `pipeline_gate::transition` when `stop_until == Some(from)` (not `Some(to)`), placed
  before `state.stage = to`; it sets `stopped`/`stop_reason`, clears `monitor_pid` and `gate_pending`, saves state,
  emits `workflow_finished {reason: "stopped_at"}`, and launches nothing. `loop_back_to_code` was deliberately left
  uninterrupted then (Phase 20 D-07). Phase 54.1's operator answer to OQ1 now halts a pending *pause* at the
  loop-back too, so the pause branch must not inherit that exclusion — drawer_devflow_planning_031e7588…,
  drawer_devflow_planning_2f82eb69… (20-03-PLAN.md, 2026-08-04)
- Phase 20 resume semantics: `devflow resume` CLEARS `stopped`/`stop_reason`/`stop_until` before relaunch. That is the
  code path RESEARCH.md flags: a paused `--until code` run would lose its cap on resume, so resume-after-pause must
  keep `stop_until` (D-02) — drawer_devflow_planning_465bc788… (20-03-PLAN.md)
- Doctor must not misreport a stopped phase: both `check_dead_agent` and `check_dead_monitor` recognise the stop
  marker. A paused run must land in the same recognised state — drawer_devflow_planning_465bc788…
- KG (valid from 2026-11-29): `devflow pause` records the request in its own state field; the `--until` cap survives
  the pause; it halts via the `--until` halt path in `transition()` and resume launches `until_halt_target`; during a
  `devflow_ask` question it is accepted and takes effect when the stage finishes. The KG's `at_a_gate` fact still
  names "gate answer"; that verb was corrected to approve/reject by the operator on 2026-11-29 (RESEARCH.md OQ3) —
  kg `devflow pause`

## Patterns
- New `State` fields are `#[serde(default)]` with a doc comment on what an absent value means, initialised in
  `State::new` — 20-03-PLAN.md (field-addition idiom)
- Progress-row hook rule (D-12) comes from `~/.config/agents/bin/gsd_progress_check.py`; the repo copy must be
  self-contained and workspace-only (`.workspace-divergence`) — 54.1-CONTEXT.md drawer

## Surprises / gotchas
- Phase 20's off-by-one: the stop must fire when advancing AWAY from the target stage, after it ran — 20-03-PLAN.md
  (Codex HIGH review finding)
