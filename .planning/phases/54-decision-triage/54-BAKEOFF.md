# Phase 54 — Jev measurement record (criterion 1)

Counts and scores only (D-05): no question, option or answer text from the corpus is recorded here.

- **Date:** 2026-11-25
- **Model that answered:** `jev-1.14.0` (the versioned id in the responses)
- **Tool:** `devflow __triage-score`, `devflow 4.0.0-alpha.2 (18306ea, clean)`, built into a scratch install root
- **Corpus:** operator-answered questions only; `blocking-human` questions mined but never sent or counted
- **Rule fixed before scoring (D-07, D-24):** the lowest observed score t at which at least 20 questions score >= t
  and at least 95% of them agree. It was written and tested in 54-11, before this run.

## Corpus per project

| Project | decision | discuss | blocking-human | event-log entries | DISCUSSION-LOG entries |
|---|---|---|---|---|---|
| devflow | 5 | 248 | 1 | 22 | 232 |
| wsx | 0 | 12 | 0 | 0 | 12 |
| trading_bot | 0 | 13 | 0 | 0 | 13 |
| universal-dev-env | 0 | 15 | 0 | 0 | 15 |
| homebase | 0 | 12 | 0 | 0 | 12 |
| icloudpd_plasmoid | 0 | 27 | 0 | 0 | 27 |
| gsd-core-personal-workspace | 0 | 6 | 0 | 0 | 6 |
| **Total** | **5** | **333** | **1** | **22** | **317** |

Corpus total 339; requests sent 338 (339 less 1 `blocking-human`); errors 0; input tokens 618753.

## Left out of the corpus

D-23 exclusions are the `excluded_phase` column: devflow phases 53.1 and 53.2 (10 entries), wsx phase 7 (20 entries).

| Project | non_operator | unanswered | excluded_phase | auto | delegation | multi_select | duplicate_log | unparsed | unreadable_event_lines |
|---|---|---|---|---|---|---|---|---|---|
| devflow | 0 | 1 | 10 | 24 | 2 | 8 | 0 | 2 | 0 |
| wsx | 0 | 1 | 20 | 0 | 4 | 0 | 0 | 1 | 0 |
| trading_bot | 0 | 0 | 0 | 0 | 0 | 5 | 0 | 0 | 0 |
| universal-dev-env | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| homebase | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| icloudpd_plasmoid | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gsd-core-personal-workspace | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

Extraction sanity (per source): every project has DISCUSSION-LOG entries (none zero), and `unparsed` is below its
log entries everywhere (devflow 2 of 232, wsx 1 of 12, others 0). Only devflow has event-log entries (22).

## Requests

- Free-text answers: 16 (a miss for the option score and a negative for the pre-check, D-11)
- Option answers: 322

## Calibration — pre-check (`accept`; positive: an offered option was chosen)

| Bucket | n | positives |
|---|---|---|
| [0.0, 0.1) | 0 | 0 |
| [0.1, 0.2) | 0 | 0 |
| [0.2, 0.3) | 0 | 0 |
| [0.3, 0.4) | 2 | 2 |
| [0.4, 0.5) | 3 | 3 |
| [0.5, 0.6) | 16 | 16 |
| [0.6, 0.7) | 28 | 25 |
| [0.7, 0.8) | 55 | 54 |
| [0.8, 0.9) | 59 | 52 |
| [0.9, 1.0] | 175 | 170 |

## Calibration — option (top probability; positive: the operator chose Jev's pick)

| Bucket | n | positives |
|---|---|---|
| [0.0, 0.1) | 0 | 0 |
| [0.1, 0.2) | 0 | 0 |
| [0.2, 0.3) | 0 | 0 |
| [0.3, 0.4) | 2 | 0 |
| [0.4, 0.5) | 17 | 9 |
| [0.5, 0.6) | 50 | 23 |
| [0.6, 0.7) | 40 | 22 |
| [0.7, 0.8) | 44 | 30 |
| [0.8, 0.9) | 65 | 43 |
| [0.9, 1.0] | 120 | 109 |

## Thresholds chosen

| Threshold | Value | Answered at it | Agreeing |
|---|---|---|---|
| Pre-check | 0.37 | 338 | 322 option answers |
| Option (among questions passing the pre-check) | 0.92 | 104 | 99 (95.2%) |

Result: pre-check **0.37**, option **0.92** (not `escalate-all`).

## Recommendation baseline (D-10)

- Overall: the operator picked the agent's recommendation on 38 of 50 questions with a known recommendation (76.0%).
- On the 104 questions both thresholds would answer: 8 of 9 with a known recommendation (88.9%).
- Jev's agreement on those 104 questions (95.2%) exceeds the baseline on them (88.9%), so the D-10 operator decision
  was not triggered. The baseline on the answered set rests on 9 questions.

## Shipped

`triage::DEFAULT_MODEL = "jev-1.14.0"`, `DEFAULT_PRE_CHECK_THRESHOLD = Some(0.37)`, `DEFAULT_THRESHOLD = Some(0.92)`,
pinned by `triage::tests::the_shipped_defaults_are_the_measured_ones`. Triage stays off by default (D-09).
