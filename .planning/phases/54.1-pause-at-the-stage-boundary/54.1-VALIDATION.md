---
phase: "54.1"
slug: "pause-at-the-stage-boundary"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: validated
nyquist_compliant: true
wave_0_complete: true
created: "2026-11-29"
---

# Phase 54.1 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | Rust `#[test]` run by cargo-nextest |
| **Config file** | workspace Cargo.toml (no nextest profile) |
| **Quick run command** | `cargo nextest run -p <pkg> (--lib, --bin devflow or --test <file>) --no-tests=fail -E 'test(=<module::tests::name>)'` |
| **Full suite command** | `scripts/check.sh all`, then `scripts/check-in-container.sh` |
| **Estimated runtime** | not measured (one named test per gate; full suite runs minutes) |

---

## Sampling Rate

- **After every task commit:** Run the task's named tests (quick command)
- **After every plan wave:** Run `cargo nextest run -p devflow-core --lib`, `cargo nextest run -p devflow --bin devflow`, and the touched integration test files
- **Before `/gsd-verify-work`:** Full suite must be green
- **Max feedback latency:** one named test per task

---

## Per-Task Verification Map

| Task ID | Plan | Wave | Requirement | Threat Ref | Secure Behavior | Test Type | Automated Command | File Exists | Status |
|---------|------|------|-------------|------------|-----------------|-----------|-------------------|-------------|--------|
| 54.1-01-01 | 01 | 1 | #342 | T-54.1-01, T-54.1-02 | a request written by another process is read under the write lock; a tie's clear is recorded | unit (the stale-copy, no-pause and gap-closure tests in a git-only child) | `state::tests::pause_requested_round_trips_and_defaults_to_false`, `pipeline_gate::tests::{a_pause_committed_after_the_copy_loaded_halts_the_transition, without_a_pause_the_transition_enters_the_next_stage, a_pause_and_an_until_cap_due_at_one_boundary_halt_as_the_cap, a_pause_halts_the_gap_closure_move_from_validate_to_plan, paused_after_names_the_stage_a_pause_halt_completed, workflow_finished_is_emitted_only_by_finish_run_the_until_halt_and_the_pause_halt}`, `pipeline_launch::tests::the_runner_exit_code_is_zero_only_for_a_finished_until_halted_or_paused_run`; semver gate | ✅ | ✅ green |
| 54.1-01-02 | 01 | 1 | #342 | T-54.1-01 | the loop-back halt keeps the fix and launches nothing | unit | `pipeline_gate::tests::{a_pause_halts_the_auto_loop_back_from_validate_to_code_keeping_the_fix, without_a_pause_the_auto_loop_back_launches_code, state_stage_is_written_only_by_transition_and_the_code_loop_back}` | ✅ | ✅ green |
| 54.1-01-03 | 01 | 1 | #342 | T-54.1-02, T-54.1-03, T-54.1-15 | every clear is recorded; question gates keep the request; the finish says so on the notify channel | unit | `pipeline_gate::tests::{opening_a_gate_clears_a_pending_pause, a_question_gate_keeps_a_pending_pause, a_finish_clears_a_pending_pause_and_says_so, a_finish_with_no_pending_pause_says_nothing_of_one, a_finish_runs_gsd_phase_complete_in_the_evidence_root}` | ✅ | ✅ green |
| 54.1-02-01 | 02 | 2 | #342 | T-54.1-04, T-54.1-07, T-54.1-16 | not-live refusals write nothing and create no file | e2e + unit | runner_e2e `{a_pause_from_a_second_process_mid_stage_halts_after_that_stage, without_a_pause_the_runner_advances_past_the_stage, a_sigterm_to_the_runner_mid_stage_records_stopped}`; `commands::tests::{pause_on_a_stopped_run_is_refused, pause_on_a_live_run_is_accepted, pause_on_a_finished_run_is_refused, pause_on_a_crashed_run_is_refused, pause_with_no_run_is_refused, pause_while_another_verb_holds_the_phase_is_refused, status_prints_a_paused_runs_stop_reason_verbatim}`; help snapshot; doc_check | ✅ | ✅ green |
| 54.1-02-02 | 02 | 2 | #342 | T-54.1-06 | the pause never answers or closes a question; a gate answer is kept | unit (the five pipeline_launch tests in a git-only child) | `commands::tests::{pause_at_a_pending_gate_is_refused, pause_with_an_open_question_is_accepted, a_second_pause_is_a_no_op}`, `pipeline_launch::tests::{a_pause_during_an_open_question_halts_once_the_answered_stage_ends, a_pause_with_no_question_halts_at_the_same_stage_end, without_a_pause_the_stage_end_launches_the_next_stage, a_pause_after_a_gate_answer_halts_before_the_answered_fix_launches, without_a_pause_a_gate_answer_launches_its_fix}` | ✅ | ✅ green |
| 54.1-03-01 | 03 | 3 | #342 | T-54.1-08 | resume launches the halted move's target, a gap-closure Plan pass after Validate; the capture is archived under the completed stage | unit (child) | `pipeline_launch::tests::{resume_after_a_pause_launches_the_next_stage, resume_after_a_loop_back_pause_relaunches_code_with_its_fix, resume_after_a_gap_closure_pause_launches_the_gap_closure_plan, resume_after_an_until_plan_halt_reached_through_validate_again_launches_validate, resume_after_an_until_plan_halt_launches_code}` | ✅ | ✅ green |
| 54.1-03-02 | 03 | 3 | #342 | T-54.1-08, T-54.1-10 | a pause never removes an operator's cap; a pending request is cleared with a record | unit (child) | `pipeline_launch::tests::{resume_after_a_pause_keeps_the_until_cap, resume_clears_a_pause_left_pending_by_a_stopped_run, resume_after_a_pause_and_cap_tie_at_code_spends_the_cap, resume_after_an_until_plan_halt_launches_code}` | ✅ | ✅ green |
| 54.1-03-03 | 03 | 3 | #342 | T-54.1-09 | a live runner is refused | unit (child) | `pipeline_launch::tests::{a_paused_run_whose_lock_holders_exited_resumes_at_the_next_stage, resume_of_a_paused_run_with_a_live_runner_is_refused, a_resumed_run_can_be_paused_again}` | ✅ | ✅ green |
| 54.1-04-01 | 04 | 1 | #363 | T-54.1-11 | ROADMAP text is data, never evaluated | integration | progress_row_hook `{the_files_of_3807310_are_refused, the_files_of_3807310_with_the_row_complete_pass, an_in_progress_row_without_a_verification_passes}`; `bash -n` and shellcheck | ✅ | ✅ green |
| 54.1-04-02 | 04 | 1 | #363 | T-54.1-13, T-54.1-14 | a missing awk refuses; only the index is read | integration | progress_row_hook `{a_missing_awk_refuses_the_commit_naming_awk, a_changed_row_of_a_passed_phase_is_refused, a_pathspec_commit_is_judged_on_its_temporary_index, a_pathspec_commit_of_another_file_is_not_judged_on_the_working_tree, an_in_progress_row_with_gaps_found_passes, an_unchanged_older_row_is_not_judged}` | ✅ | ✅ green |
| 54.1-04-03 | 04 | 1 | #363 | T-54.1-12 | DevFlow's commit carries no hook bypass and a refusal is recorded, not routed around | unit | `pipeline_outcomes::tests::{the_completion_commit_never_skips_the_commit_hooks, a_completion_commit_the_hook_refuses_is_recorded_as_a_commit_failure}` | ✅ | ✅ green |
| 54.1-05-01 | 05 | 3 | #342 | T-54.1-05, T-54.1-17 | a runner that exits during the lock wait is refused and nothing is written | unit | `commands::tests::{pause_refuses_a_runner_that_exits_while_it_waits_for_the_state_lock, pause_waiting_on_the_state_lock_of_a_live_runner_is_accepted}` | ✅ | ✅ green |
| 54.1-05-02 | 05 | 3 | #342 | T-54.1-18 | the request event precedes the runner's halt | unit (git-only child) | `commands::tests::the_pause_request_event_precedes_a_halt_made_right_after_the_commit` | ✅ | ✅ green |

Each test runs as its own `cargo nextest run -p <pkg> (--lib | --bin devflow | --test <file>) --no-tests=fail -E 'test(=<path>)'`; the exact commands are in each PLAN.md `<verify>`.

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

Existing infrastructure covers all phase requirements: cargo-nextest, the child-test helpers, `GsdStub`, `LAUNCH_PROBE`, `RunnerFixture` and the post_commit_marker fixture shape exist; every task writes its own tests first (TDD), so no separate Wave 0 stubs are needed.

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| DevFlow's real completion commit runs `20-progress-row.sh` | #363 (D-13, last clause) | A phase worktree runs the primary checkout's hooks (`core.hooksPath`), whose `pre-commit.d/` has the drop-in only after this phase merges; operator decision, run notes Q5 | At Phase 54.2's first DevFlow completion commit, confirm the hook ran (its refusal or a pass on a Complete row); tracked as GitHub issue #373; not claimed by 54.1 |

---

## Validation Sign-Off

- [x] All tasks have `<automated>` verify or Wave 0 dependencies
- [x] Sampling continuity: no 3 consecutive tasks without automated verify
- [x] Wave 0 covers all MISSING references
- [x] No watch-mode flags
- [x] Feedback latency: one named test per task
- [x] `nyquist_compliant: true` set in frontmatter

**Approval:** approved 2026-11-30 (validate-phase at verify:post: all 59 named tests in the map passed in one nextest run; a bogus control name was reported not run; re-run at 2a58fea: 59/59 passed, control not run; frontmatter `nyquist_compliant` corrected to true)

## Validation Audit 2026-11-30

| Metric | Count |
|---|---|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |
