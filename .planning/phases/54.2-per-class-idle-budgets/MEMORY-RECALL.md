# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp · Hits at cosine distance 0.46–0.52 against a nonsense-query control at 0.88–0.89; KG query "idle timeout" returned 0 facts._

## Prior decisions
- Phase 53-13: `StageSpec::question_wait` holds the stream idle window for an open question gate for at most 960 s of continuous silence, measured from the last stream line, not the gate's age. Codex launches with `--hold-cap-secs 900` and `tool_timeout_sec=960`; Claude has no hold cap. — drawer_devflow_milestones_d0dc4ad0d2188f5b9ae83bca, _649e698f…, 53-13-SUMMARY.md (2026-11-19)
- The 960 s question bound is a planner/orchestrator decision tied to OD-1 (b) via review concern 13, not an operator decision. — 53-13-SUMMARY.md key-decisions
- Phase 31-02: an idle timeout writes an fsynced on-disk `idle_timeout` verdict before the child's process group is signalled, read ahead of the capture parser so a stale `result` event cannot shadow it; it rolls back no commits. — drawer_devflow_milestones_d549f83a383385c7bf7c194d (2026-08-04)

## Patterns
- Every stream line resets the idle window (monitor.rs, cited at 53-13 as lines 942–947). — drawer_devflow_planning_46f1eb9decac3e6c4bd767bb
- Every new behaviour carries a mutation check that must produce the opposite result. — 31-02-SUMMARY.md

## Surprises / gotchas
- The idle arm is checked once per idle window, so a silence past a bound trips up to one idle window late (960–1080 s with a 120 s floor). Per-class budgets should state this granularity or tighten the tick. — drawer_devflow_milestones_cd3cb1692ca17c78445931f2
- Not measured at 53-13: whether Claude keeps its 30 s `tool_progress` heartbeat past 900 s while a call is held; if it stops, a longer Claude hold is killed as a hang. — 53-13-SUMMARY.md Notes
