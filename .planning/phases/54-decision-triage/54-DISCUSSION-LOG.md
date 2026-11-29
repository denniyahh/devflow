# Phase 54: Decision Triage - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2026-11-24
**Phase:** 54-decision-triage
**Areas discussed:** B Model runtime (settled up front), A Bake-off and corpus, C What triage may decide, D Ledger and override

Every question went through `devflow_ask` (kind `discuss`), and the operator answered each one (answered_by `denniyahh`).

---

## Area selection

| Option | Description | Selected |
|--------|-------------|----------|
| all | A, B, C, D | |
| abc | A, B, C | |
| ab | A and B only | |
| ad | A and D only | |

**User's choice (text):** "<areas, e.g. A, C, D>. B is decided: use the Jev API; Laya is not realistic on this hardware."
**Notes:** The area list was an unfilled placeholder, so I asked again: chose `acd` (A, C and D). Options offered: acd, ac, cd, a.

## A. Bake-off and corpus

| Option | Description | Selected |
|--------|-------------|----------|
| shadow | Jev scores beside operator answers; default escalates all until the record justifies a threshold | |
| score-existing | One scoring pass on today's few questions sets the threshold | |
| wait | Planning waits for N operator-answered discuss questions | |

**User's choice (text):** "Mine all my previous answers (gates I answered and the DISCUSSION-LOG.md files, excluding [auto] picks) into a labelled corpus. Use it to test Jev (agreement and calibration) and set the threshold from that. Jev has no training endpoint, so 'train' means passing relevant past answers to Jev as precedent with each question. Sending those answers to TypeSafe's API is approved."

| Option | Description | Selected |
|--------|-------------|----------|
| all-mined-same-project-precedent | Mine every project for scoring; run-time precedents from the same project | ✓ |
| all-projects | Cross-project corpus and precedent | |
| devflow-only | DevFlow only | |

| Option | Description | Selected |
|--------|-------------|----------|
| local | Raw corpus local only; commit the record (repo is public) | ✓ |
| commit-devflow-only | Commit DevFlow's slice as a fixture | |
| commit-all | Commit everything | |

| Option | Description | Selected |
|--------|-------------|----------|
| precision-95 | ≥95% agreement over ≥20 answered; escalate-all if none qualifies | ✓ |
| precision-99 | ≥99% over ≥50 | |
| you-pick | Operator picks from the curve at close-out | |

Leave-one-out scoring was stated as my call and not contested. More on A: chose "next".

## C. What triage may decide

| Option | Description | Selected |
|--------|-------------|----------|
| discuss-decision | discuss + decision; never blocking-human | ✓ |
| discuss-only | discuss only | |
| all-kinds | threshold alone decides | |

| Option | Description | Selected |
|--------|-------------|----------|
| opt-in-flag | Off; per-run `--triage` flag | |
| project-config | Off; per-project config key, flag to disable per run | ✓ |
| on-when-key | On whenever a key is present | |

| Option | Description | Selected |
|--------|-------------|----------|
| hidden | Jev never sees `recommended`; report the recommendation baseline | ✓ |
| shown | Pass `recommended` to Jev | |
| measure-both | Score both ways, ship the better | |

| Option | Description | Selected |
|--------|-------------|----------|
| count-as-miss | Free-text answer counts as a miss | |
| exclude | Leave text answers out | |
| noul-gate | Miss, plus a yes/no "would accept an option?" pre-check at run time | ✓ |

More on C: chose "next". answered_by `triage:jev` was stated as my call and not contested.

## D. Ledger and override

| Option | Description | Selected |
|--------|-------------|----------|
| event-view | View over events.jsonl; `ledger` / `ledger override` | ✓ |
| own-file | Separate ledger file | |
| gate-verbs | Reuse history and gate answer | |

**User's choice (text):** "event-view with the discard test". Clarified next:

| Option | Description | Selected |
|--------|-------------|----------|
| survive-discard | Ledger survives discard (tested); overriding a discarded run's question is refused naming discard | ✓ |
| rebuildable | Ledger rebuilds from events alone (tested) | |
| discard-clears | Discard clears the run's ledger (tested) | |

| Option | Description | Selected |
|--------|-------------|----------|
| next-launch-prompt | Carried into the next launch's prompt; no automatic rerun | ✓ |
| rerun-asking-stage | Rerun the stage that asked | |
| refuse-after-stage | Only while the asking stage is current | |

Final check: chose "ready" (write CONTEXT.md).

## Claude's Discretion

Stated to the operator in the final question and not contested: overriding an open escalated question is refused,
naming `gate answer`; an override becomes the corpus label; answered_by is operator / `agent:<name>` /
`triage:jev`; #330 and #331 are run as the roadmap's criterion 5; fallback escalates on every model failure.
Left to the planner: names, formats, precedent selection, HTTP client, and the scoring tool's shape.

## Deferred Ideas

- Laya as a local alternative (hardware).
- REMOTE-01/02 (later milestone).
