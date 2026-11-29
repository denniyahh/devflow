---
phase: 54-decision-triage
plan: 03
status: complete
subsystem: gate answer provenance
tags: [provenance, gates, cli, tdd, "#343"]
requires: []
provides:
  - devflow_core::question::{AnswererKind, answerer_kind}
  - commands::answerer / answerer_from (DEVFLOW_ANSWERED_BY resolver, crate-private)
  - commands::gate_show_report with the `answered by <who> (waiting to be claimed)` line
  - crates/devflow-cli/tests/answer_provenance_e2e.rs
affects: [54-04]
tech-stack:
  added: []
  patterns:
    - "answerer kind is a string prefix on the existing answered_by/responded_by fields, classified through question::answerer_kind"
    - "gate_*_report wraps a gate_*_report_by that takes the resolver's Result, so tests drive the answerer without touching process env"
key-files:
  created:
    - crates/devflow-cli/tests/answer_provenance_e2e.rs
  modified:
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-core/src/question.rs
    - crates/devflow-core/src/history.rs
    - OPERATIONS.md
decisions:
  - "gate_respond_report and gate_answer_report keep their signatures and delegate to *_report_by(answerer: Result<String, CliError>), so the twelve existing test callers are unchanged and the refusal path is testable without setting process env"
  - "gate show sanitizes the answered-by name through render_gate_context, because the answer slot is a file any process can write"
  - "answered-unclaimed gates are found by walking Stage::next from Plan, so a new stage is covered without editing a list"
metrics:
  duration: ~12min (start not recorded; measured from the 54-02 close commit)
  completed: 2026-11-25
actuals:
  tokens: 7010
  tasks: 2
  commits: 4
commits: 4
plan_head_before: 012babc2d5cb18d15055f71c787c9dd8e47cdc7a
plan_head_after: bb651397c65017f0f17d35192c680564f6c719fc
---

# Phase 54 Plan 03: Answer Provenance Summary

A gate answered with `DEVFLOW_ANSWERED_BY=agent:<name>` is now recorded as that agent's in the gate response, the `question_answered` event, the `devflow_ask` reply, `devflow history` and `gate show`; without the marker it stays the operator's `$USER`, and the shell cannot claim a `triage:*` answer.

## Tasks

| Task | Name | Commits | Files |
|------|------|---------|-------|
| 1 (tracer) | Agent-marked answer recorded end to end, unmarked control | 583f83a (RED), 88a8d1b (GREEN) | tests/answer_provenance_e2e.rs, commands.rs, OPERATIONS.md |
| 2 | Refusals, classification, `gate show`, stage-gate verbs | 8d0181c (RED), bb65139 (GREEN) | question.rs, history.rs, commands.rs |

## Verification

- Task 1 verify chain: both e2e tests and `doc_check::source_devflow_env_vars_and_subcommands_are_documented` pass. RED: `an_agent_marked_answer_records_the_agent` failed with `left: "denniyahh"`, `right: "agent:claude"` before the resolver existed. The unmarked control passed at RED too, as a control should.
- doc_check negative control: with the OPERATIONS.md row removed, doc_check failed with "source-read environment variable `DEVFLOW_ANSWERED_BY` is missing"; the row was then restored.
- Task 2 verify chain: all seven named tests pass; `cargo semver-checks ... --release-type minor` ran 202 checks, all passed, "no semver update required".
- `gate show` negative control: with the answered-gate fallback stubbed to return nothing, `gate_show_names_who_answered_an_unclaimed_answer` failed with `no open gate for phase 54 stage plan`; the stub was then reverted.
- Plan-level: `devflow` bin 577/577, `devflow-core` lib 981/981, and `answer_provenance_e2e` + `ask_e2e` + `test_home_isolation` + `hermetic_spawn_sites` 33/33 pass. `cargo clippy -p devflow-core -p devflow --all-targets -D warnings` and `cargo fmt --check` are clean.
- `history::tests::an_agent_answer_shows_its_agent_in_history` was already green before any change: it pins existing rendering, as the plan expected.

## Deviations from Plan

**1. [TDD order] Task 2's five CLI tests were written after their implementation**
- **Found during:** Task 2
- **Issue:** The resolver came in with Task 1, and I wrote `gate_show_report`, the answered-gate fallback and the `*_report_by` variants before the five `commands::tests`, so those tests never had a RED run. Only the core classifier test (`answerers_are_classified_by_prefix`) had a recorded RED (8d0181c).
- **Compensation:** the negative control above shows the `gate show` test fails without the fallback. The refusal tests check message text (`only DevFlow's triage`, `DEVFLOW_ANSWERED_BY`, `agent:<name>`), not only `is_err()`.
- **Commit:** bb65139 holds both the implementation and those tests.

**2. [Rule 2 - Security] The answered-by name is sanitized in `gate show`**
- The `responded_by` string is read from an answer file and printed through `render_gate_context` (terminal-safe), the same way `gate show` already prints other text that comes from files.

**3. Testable seam:** `gate_respond_report_by` / `gate_answer_report_by` take the resolver's `Result`. The plan's `the_cli_cannot_claim_triage` hands the report the resolver's result, and the global rule forbids setting env in the test process, so the seam was needed for both.

## Known Stubs

None.

## Threat Flags

None. T-54-07 is mitigated: the resolver refuses `triage:*` before anything is written, and `the_cli_cannot_claim_triage` checks that the answer slot stays `AnswerRead::None`. T-54-08 is accepted and documented in OPERATIONS.md: the marker is cooperative.

## Self-Check: PASSED

- FOUND: crates/devflow-cli/tests/answer_provenance_e2e.rs
- FOUND commits: 583f83a, 88a8d1b, 8d0181c, bb65139 (all ancestors of HEAD)
