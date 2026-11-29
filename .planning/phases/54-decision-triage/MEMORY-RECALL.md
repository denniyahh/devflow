# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Relevance check: on-topic searches scored 0.49–0.61 similarity against 0.18 for a nonsense-query control. No palace
drawer covers triage itself; the hits are the Phase 53 channel it builds on.

## Prior decisions
- devflow_ask is a stdio MCP tool, and the operator answers each question as a gate from the shell — kg fact `DevFlow Phase 53 decided`, valid_from 2026-11-18
- codex holds a devflow_ask call up to 900 s, then returns `pending` and the agent re-calls — kg fact, 2026-11-18 (it bears on the #330 spike's token cost)
- opencode, hermes and antigravity launches are refused until they have an MCP registration (999.248) — kg fact, 2026-11-18 (this is the refusal #331 lifts or keeps)
- The devflow MCP server is registered on claude, codex and pi launches — kg fact `delivered`, 2026-11-19

## Patterns
- History renders question events as indented sub-lines (`question|options|recommended|answer|closed|ignored`) under the `[ts] describe` line, paired by question_id; only the first answer or close for an id is applied, and a later one is shown as `ignored` — drawer_devflow_milestones_2f749d05cf30b718a97c18cc (53-02-SUMMARY). An override is a later resolution for the same id, so the ledger view must not reuse the "ignored" rule for `question_overridden`.
- A missing field prints `<missing field>`, and an empty text answer is `text "" (empty)`, never "not yet answered" — drawer_devflow_milestones_9eb069e116ecdf8b99e2a56a. This matches criterion 2's absent-not-empty control.
- Fail-safe threshold knobs: an unparsable value and an explicit zero both resolve to the safe default, never to "act on everything" — drawer_devflow_milestones_5e8160a6670874fd38b86591 (23-04-SUMMARY). Note the tension with D-22: there, 0.0 is a legal "always decide" control value, so only an unparsable or out-of-range value falls back.

## Surprises / gotchas
- None recalled specific to triage.
