# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Control: a nonsense query scored similarity 0.15–0.17; topic hits scored 0.45–0.60. Most hits are this phase's own
54.4-CONTEXT.md (already in the planner's required reading), so recall adds little beyond it.

## Prior decisions
- Phase 54 D-22 removed Laya/`route: auto`; Jev is the one model, measured, and a `blocking-human` question always reaches the operator — drawer_devflow_planning_14798aaa49f65283a68a391a (54-06-PLAN.md, 2026-11-24)

## Patterns
- Phase 54 plans renamed user-facing text (ROADMAP, REQUIREMENTS) in the same plan as the code change — 54-06-PLAN.md (same drawer)

## Surprises / gotchas
- KG entity names only (no facts returned) hint at two Phase 54 findings worth checking in the code: "Phase 54 triage decided a single-option question from the pre-check" and "Phase 54 recommendation reached Jev through question and context text" (D-10: Jev never sees the recommendation). Unverified: the KG returned no facts for them this run.
