# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp · Control: nonsense query scored distance ~0.80; hits below are 0.35–0.50_

## Prior decisions
- 54.7 CONTEXT.md D-03/D-04/D-05 are already filed (this phase's own decisions; CONTEXT.md is authoritative) — drawer_devflow_decisions_d993a06e1d9a9a794ebfbfb3
- 53.2-01 D-05 record: the plain Plan route short-circuits on any existing PLAN.md (`idempotent_stage_prompt`, prompt.rs ~448-464), so `/gsd-plan-phase` step 6 (Add more / View / Replan) is never reached; the gaps route (`gaps_plan_prompt`) has no short-circuit and reaches step 6 as a `decision` question — drawer_devflow_milestones_92b9955c4716637539c63c93 (2026-11-23). Directly relevant to #460.
- 53.1-06 D-06: the `human_needed` Validate gate and its reopen name the post-run sign-off route; a `gaps_found` gate does not carry it — drawer_devflow_planning_ea1f92a926cdec69a82b8487 (2026-11-21). Relevant to #484's `signoff` route.
- 54.3-09: after a reject at a `human_needed` gate whose `/gsd-quick` pass completed, a Validate reading `stale` goes straight to the re-verify pass with no gate and no counted failure; only that gate's reject arms the route — drawer_devflow_milestones_b4df34415d01a713a682d1b9 (2026-12-03). #484's reject→quick route must not break this.

## Patterns
- 53.2-01: one shared private fn for Plan prompt text across both renderers keeps instruction text from drifting; RED evidence via a scratch nextest config under ignored `.gsd/tdd-evidence/` — drawer_devflow_milestones_92b9955c4716637539c63c93

## Surprises / gotchas
- 48-03: an isolated hanging-agent fixture with an empty PATH needed `/usr/bin/sleep` linked into the stub dir — drawer_devflow_milestones_943e0625537ca58e50dc3db4. Relevant to #378 hang tests.
