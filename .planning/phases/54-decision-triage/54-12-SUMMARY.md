---
phase: 54-decision-triage
plan: 12
subsystem: core triage defaults, phase bake-off record, repo devflow.toml
status: complete
tags: [triage, TRIAGE-01, "#343", D-01, D-05, D-07, D-10, D-23, D-24]
requires: ["54-11 (devflow __triage-score, choose_thresholds, render_report)"]
provides:
  - ".planning/phases/54-decision-triage/54-BAKEOFF.md (counts and scores only)"
  - "triage::DEFAULT_PRE_CHECK_THRESHOLD = Some(0.37), DEFAULT_THRESHOLD = Some(0.92), DEFAULT_MODEL = jev-1.14.0 (unchanged)"
  - "triage::tests::the_shipped_defaults_are_the_measured_ones"
  - "devflow.toml [triage] exclude_label_phases = [\"53.1\", \"53.2\"], enabled absent"
affects: [54-13, 54-14, docs/guides/configuration.md]
tech-stack:
  added: []
  patterns: ["shipped defaults pinned to the report's literals by a named test"]
key-files:
  created:
    - .planning/phases/54-decision-triage/54-BAKEOFF.md
  modified:
    - crates/devflow-core/src/triage.rs
    - devflow.toml
    - docs/guides/configuration.md
decisions:
  - "Phase 54 ships triage defaults pre-check 0.37 and option 0.92 on jev-1.14.0, measured on 338 operator answers across seven projects; agreement 99/104 (95.2%) beats the recommendation baseline 8/9 (88.9%) on the same answered set, so the D-10 operator decision was not triggered"
metrics:
  duration: "~6 min (Task 2 only; Task 1 was operator-attended)"
  completed: 2026-11-25
estimate:
  tokens: 20000
actuals:
  tokens: 2125
  tasks: 2
  commits: 2
plan_head_before: 18306ea87cf93122ed3c161e4bb2fd7eb94d30dc
plan_head_after: dec88af453604563b8b70e67d163d2938919ce42
---

# Phase 54 Plan 12: Jev measurement and measured defaults Summary

Measured Jev (`jev-1.14.0`) on 338 operator-answered questions from seven projects; the fixed D-24 rule chose
pre-check 0.37 and option 0.92, which now ship as triage's defaults, with a counts-only bake-off record.

## Task 1 (operator-attended, checkpoint:human-action) — facts

- Scratch binary: `$HOME/.cache/devflow-54-scratch/54-12/install/bin/devflow`; `devflow --version` =
  `devflow 4.0.0-alpha.2 (18306ea87cf93122ed3c161e4bb2fd7eb94d30dc, clean)`; worktree HEAD at build `18306ea`.
- Project list confirmed by the operator through `devflow_ask` (kind `blocking-human`, question id
  `18e9538a4a339f09`, answer `measured-seven`, answered_by `denniyahh`): devflow, wsx, trading_bot,
  universal-dev-env, homebase, icloudpd_plasmoid, gsd-core-personal-workspace. Present but not included: gsd-core,
  hermes-agent, icloudds.
- Exact command the operator ran:
  `$HOME/.cache/devflow-54-scratch/54-12/install/bin/devflow __triage-score --project devflow=$HOME/Github/devflow --project wsx=$HOME/Github/wsx --project trading_bot=$HOME/Github/trading_bot --project universal-dev-env=$HOME/Github/universal-dev-env --project homebase=$HOME/Github/homebase --project icloudpd_plasmoid=$HOME/Github/icloudpd_plasmoid --project gsd-core-personal-workspace=$HOME/Github/gsd-core-personal-workspace --exclude devflow:53.1 --exclude devflow:53.2 --exclude wsx:7`
- Report: `~/.local/share/devflow/triage/report.md`, mode 600 (checked by the orchestrator and again here with
  `stat`). Requests 338 = corpus total 339 less 1 `blocking-human`; errors 0. Corpus total counted a second way:
  event-log 22 + DISCUSSION-LOG 317 = 339.
- Extraction sanity (executor): every project has non-zero DISCUSSION-LOG entries; `unparsed` is below log entries
  everywhere (devflow 2/232, wsx 1/12, others 0). Passed, so no operator stop before Task 2.

## Task 2 — what shipped

- `DEFAULT_PRE_CHECK_THRESHOLD = Some(0.37)`, `DEFAULT_THRESHOLD = Some(0.92)`; `DEFAULT_MODEL` already
  `jev-1.14.0`, the report's model. Pinned by `triage::tests::the_shipped_defaults_are_the_measured_ones`.
- D-10 check (executor's own reading of report.md and `corpus.rs` `MeasurementReport::new`): the 104 answered
  questions and the baseline's 9 are the same `answered_at(0.37, 0.92)` set; Jev 99/104 = 95.2% > baseline 8/9 =
  88.9%. Decision not triggered; no `devflow_ask` sent. The answered-set baseline rests on 9 questions.
- 54-BAKEOFF.md written from report.md only. Corpus-leak check: every string of 12+ characters in `corpus.jsonl`
  (2325, read in place, nothing copied) was searched for in the record; the 4 hits are the kind `blocking-human` and
  three project names, both allowed. Control: a planted corpus string was found.
- `devflow.toml`: `[triage] exclude_label_phases = ["53.1", "53.2"]`, `enabled` absent (parses, tomllib).
- Scratch install root `$HOME/.cache/devflow-54-scratch/54-12/install` deleted by its recorded path; the then-empty
  `54-12/` directory removed with `rmdir`.

## Verification

- RED: the pin test failed on `left: None, right: Some(0.37)` before the consts changed (commit 3690536).
- GREEN (plan's `<automated>` chain, exit 0): pin test 1 passed; `config::tests::a_configured_threshold_overrides_the_default`
  1 passed; `devflow-core --lib` 1031 passed; `devflow --bin devflow` 612 passed, 3 skipped.
- `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`: exit 0,
  202 checks pass, no semver update required.

## Commits

- 3690536 test(54-12): pin the shipped triage defaults to the measured ones
- dec88af feat(54-12): ship the measured triage thresholds and the bake-off record

## Deviations from Plan

**1. [Rule 2 - Missing critical] docs/guides/configuration.md defaults**
- **Found during:** Task 2
- **Issue:** the key table listed both thresholds as `unset` and said they stay unset until a measured value ships;
  shipping the values made that false.
- **Fix:** table defaults 0.92 / 0.37 and a sentence pointing to 54-BAKEOFF.md.
- **Files modified:** docs/guides/configuration.md
- **Commit:** dec88af

## Operator action items

- In wsx's own `devflow.toml`, in the same edit that sets `enabled = true` there, add (D-23; run-time exclusions are
  read only from the run project's devflow.toml, D-04/D-09):

  ```toml
  [triage]
  exclude_label_phases = ["7"]
  ```

## Self-Check: PASSED

- FOUND: .planning/phases/54-decision-triage/54-BAKEOFF.md, crates/devflow-core/src/triage.rs, devflow.toml
- FOUND commits: 3690536, dec88af (ancestors of HEAD)
