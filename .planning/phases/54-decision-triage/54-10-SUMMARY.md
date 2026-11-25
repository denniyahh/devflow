---
phase: 54-decision-triage
plan: 10
subsystem: cli (start, resume)
status: complete
tags: [triage, D-09, TRIAGE-01, restrictive-verbs]
requires: ["54-02 ([triage] enabled key, State::triage_off)", "54-07", "54-08 (shared files)"]
provides:
  - "--no-triage on devflow start and devflow resume"
  - "commands::no_triage_refusal (crate-private)"
  - "no_triage parameter on pipeline_launch::{resume_with_fallback, resume_loaded} and commands::start"
affects: [OPERATIONS.md start and resume rows, 54-09 (prints the flag)]
tech-stack:
  added: []
  patterns: ["resume refusal judged beside --reviews before any write", "e2e agent stub copies state-NN.json when the relaunched stage starts it"]
key-files:
  created:
    - crates/devflow-cli/tests/no_triage_flag_e2e.rs
  modified:
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - OPERATIONS.md
decisions:
  - "When devflow.toml does not enable triage, that refusal wins over 'already off' on resume: it names the cause the operator can change"
  - "start's --no-triage refusal sits after the fallback checks and before the dry-run return, so start --dry-run --no-triage prints the same refusal"
metrics:
  duration: 11min
  completed: 2026-11-25
actuals:
  tokens: 10300
  tasks: 2
  commits: 2
plan_head_before: b36a46fa9fa6f433b57dd5a3386514767a8e1d80
plan_head_after: ce1e8d6067900f0331bbbb60c0f1bc0352935ec9
---

# Phase 54 Plan 10: `--no-triage` per-run switch Summary

`devflow start --no-triage` and `devflow resume --no-triage` save `triage_off: true` in the run's state (the field `__ask` reads before any Jev request), and both refuse the flag where it would change nothing: a project whose devflow.toml does not set `[triage] enabled = true`, and, on resume, a run that already has triage off.

## Tasks

| Task | Name | Commit |
|------|------|--------|
| 1 (tracer) | `start --no-triage` saves triage off; resume plumbing through `resume_with_fallback` → `resume_loaded` | 4c7b4bb |
| 2 | Refusals on start (dry run included) and resume, resume e2e tests | ce1e8d6 |

## Verification

- Task 1 gates: `start_with_no_triage_saves_it_in_the_run_state`, `start_without_no_triage_leaves_triage_on`, `doc_check::doc_referenced_identifiers_exist_in_source`: 3/3 passed. RED recorded first: the binary refused the then-unknown `--no-triage` argument.
- Task 2 gates: the three e2e tests, the two `pipeline_launch::tests::resume_no_triage_*` unit tests and `help_output_matches_committed_snapshot`: 6/6 passed; the top-level help snapshot is unchanged. RED was recorded for the three refusal tests (each failed at its `expect_err` or refusal assertion).
- Negative control: with `s.triage_off = true` removed from resume's commit, `resume_with_no_triage_turns_triage_off_for_the_run` failed on its `triage_off` assertion (the stage's state read `"triage_off":false`), then the line was restored.
- Acceptance: `fallback_agent_config`, `start_refusals_e2e` and `no_triage_flag_e2e` together: 37/37 passed. Full `devflow` bin suite: 605/605 passed. `cargo clippy -p devflow --all-targets -D warnings` clean.

## Deviations from Plan

- **TDD order on resume:** Task 1's action plumbs `no_triage` through `resume_loaded` and sets `triage_off`, so the two resume e2e tests written in Task 2 were green on first run. The negative control above stands in for their RED. The refusals themselves were held back to Task 2 so that their tests did go RED first.
- **Test runner:** gates ran with `cargo nextest run ... --no-tests=fail` as the plan specifies. Acceptance used nextest instead of `cargo test`, because of the operator's bash-guard hook.

## Self-Check: PASSED

- Created file `crates/devflow-cli/tests/no_triage_flag_e2e.rs` exists (its tests ran).
- Commits 4c7b4bb and ce1e8d6 are on `feature/phase-54` (`git log --oneline -2`).
