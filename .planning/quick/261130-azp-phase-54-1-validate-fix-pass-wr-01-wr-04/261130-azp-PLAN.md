---
phase: quick-261130-azp
plan: 01
type: execute
wave: 1
depends_on: []
files_modified:
  - crates/devflow-core/src/workflow.rs
  - crates/devflow-cli/src/commands.rs
  - crates/devflow-cli/src/pipeline_gate.rs
  - crates/devflow-cli/src/pipeline_outcomes.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - scripts/hooks/pre-commit.d/20-progress-row.sh
  - crates/devflow-cli/tests/progress_row_hook.rs
  - OPERATIONS.md
  - .planning/user/DEV-SETUP-CHECKLIST.md
  - .planning/phases/54.1-pause-at-the-stage-boundary/54.1-UAT.md
  - .planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW-DISPOSITION.md
autonomous: true
requirements: [QUICK-261130-azp]

estimate:
  tokens: 70000
  raw_tokens: 140000
  tasks: 3
  confidence: high

must_haves:
  truths:
    - "WR-01 (operator option a): `devflow pause` on a live supervise-mode run in Validate with no gate pending is refused; the line says Validate ends at a gate in supervise mode and names `devflow gate approve N`, `devflow gate reject N --note <reason>` and `devflow stop --phase N`; nothing is written and no pause_requested event is recorded"
    - "WR-01 controls: a pause on a live auto-mode run in Validate is accepted (its line also says a passing Validate finishes the run and clears the pause), and a pause on a live supervise-mode run in Code is still accepted"
    - "WR-03: pause_requested is appended only after the state write landed, while the state write lock is still held; a pause whose state write fails returns `nothing was paused` and leaves no pause_requested event; the D-03 order test (event before a halt made right after the commit) still passes"
    - "WR-02 (operator option b, run-notes decision 7): a pause committed after a gate answer whose route relaunches the same stage (RetryStage/RelaunchNow, RelaunchWithNote, and relaunch_or_refuse for ValidateAgain at Validate and GapLoop at a gaps Plan gate) stops the run before the relaunch: no launch, stopped with `paused after <stage> completed (devflow pause)`, until_halt_target None, the reject's note and the gap-closure marker kept; `devflow resume` then relaunches that stage with the note"
    - "WR-02 controls: the same answers with no pause pending relaunch the stage exactly once"
    - "WR-04: the Progress-row hook refuses a stale row whose VERIFICATION.md path git quotes (non-ASCII directory), both when ROADMAP.md is staged and when only that VERIFICATION.md is staged; a Complete row at the same quoted path still commits"
    - "54.1-UAT.md records tests 1 and 2 as decided by the operator (WR-01 option a, WR-02 option b); 54.1-REVIEW-DISPOSITION.md records WR-01..WR-04 fixed with 2 findings open"
  artifacts:
    - path: crates/devflow-core/src/workflow.rs
      provides: "pub fn update_state_with_within_after_write: update_state_with_within plus an after_write callback run once the state is written, lock still held"
    - path: crates/devflow-cli/src/commands.rs
      provides: "pause_report: supervise-Validate refusal (WR-01), auto-Validate accepted-line caveat, pause_requested emitted after the write (WR-03)"
    - path: crates/devflow-cli/src/pipeline_gate.rs
      provides: "pause_before_relaunch(project_root, state, stage): the same-stage pause halt (WR-02)"
    - path: crates/devflow-cli/src/pipeline_outcomes.rs
      provides: "relaunch_or_refuse and run_status_less_step's relaunch arms consult pause_before_relaunch before launch_stage"
    - path: scripts/hooks/pre-commit.d/20-progress-row.sh
      provides: "NUL-delimited staged and indexed path listings (git -z)"
    - path: crates/devflow-cli/tests/progress_row_hook.rs
      provides: "quoted-path refusal tests and the Complete-row control"
  key_links:
    - from: crates/devflow-cli/src/commands.rs
      to: crates/devflow-core/src/workflow.rs
      via: "pause_report calls workflow::update_state_with_within_after_write; its after_write emits pause_requested for an Accepted outcome"
    - from: crates/devflow-cli/src/pipeline_outcomes.rs
      to: crates/devflow-cli/src/pipeline_gate.rs
      via: "relaunch_or_refuse and the RetryStage/RelaunchNow and RelaunchWithNote arms call pause_before_relaunch, which ends the run through end_paused_run"
    - from: scripts/hooks/pre-commit.d/20-progress-row.sh
      to: crates/devflow-cli/tests/progress_row_hook.rs
      via: "the integration tests install a byte copy of the drop-in and commit a non-ASCII phase directory"
---

<objective>
Close the four warnings of the Phase 54.1 code review (WR-01..WR-04 in `.planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW.md`) exactly as the operator decided on 2026-11-30, each with a named test and a control that must still fail or refuse, and record the outcome in the phase's UAT and review-disposition files.

Operator decisions (locked, verbatim intent):
- WR-01 option (a): `devflow pause` is refused while a supervise-mode run is in Validate; the refusal says Validate ends at a gate in supervise mode and names `devflow gate approve`/`reject` and `devflow stop`.
- WR-02 option (b): a pause made after a gate answer whose route relaunches the same stage (RelaunchWithNote, RetryStage/RelaunchNow, ValidateAgain, GapLoop) stops the run before the relaunch, matching OPERATIONS.md and run-notes decision 7 ("stop before that stage launches; the answer is saved and resume launches it").
- WR-03: write the state before appending pause_requested, so a failed write leaves no event.
- WR-04: the hook reads staged paths NUL-separated (`-z`), so paths git quotes are checked.

Purpose: the pause verb and OPERATIONS.md stop promising halts the code does not make, the event log stops recording pauses that were never persisted, and the Progress-row guard stops passing commits it never checked.
Output: code and tests in devflow-core, devflow (CLI) and the hook; OPERATIONS.md, DEV-SETUP-CHECKLIST.md, 54.1-UAT.md and 54.1-REVIEW-DISPOSITION.md updated.

Shape: quick mode, orchestrator-fixed three-task breakdown. No tracer task: these are four independent defect fixes on paths Phase 54.1 already built and proved end to end; there is no new path to prove.

Run everything from the phase-54.1 worktree root; before the first commit check `git rev-parse --abbrev-ref HEAD` prints `feature/phase-54.1`. Commit code, tests, OPERATIONS.md, DEV-SETUP-CHECKLIST.md, 54.1-UAT.md and 54.1-REVIEW-DISPOSITION.md. Do NOT commit the SUMMARY, STATE.md or this PLAN (the orchestrator does).
</objective>

<execution_context>
@~/.claude/gsd-core/workflows/execute-plan.md
@~/.claude/gsd-core/templates/summary.md
</execution_context>

<context>
@CLAUDE.md
@.planning/STATE.md
@.planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW.md
@.planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW-DISPOSITION.md
@.planning/phases/54.1-pause-at-the-stage-boundary/54.1-UAT.md

Source anchors (read in bounded ranges; `graphify explain "<symbol>"` locates each):
- crates/devflow-core/src/workflow.rs: `update_state_with` (~405), `update_state_with_within` (~419), private `update_state_with_wait` (~437, writes via `write_state_atomic` under `_lock`), test-only `write_lock_is_free` (~548), `mod tests` (~719).
- crates/devflow-cli/src/commands.rs: `PauseOutcome` (~4860), `pause_report` (~4884-5060), `PAUSE_AFTER_COMMIT` / `set_pause_after_commit` (~5062-5074). Tests: `save_run` / `live_run` / `state_bytes` / `pause_requested_events` (~17290-17330), `pause_on_a_live_run_is_accepted` (~17377), `pause_at_a_pending_gate_is_refused` (~17489), `the_pause_request_event_precedes_a_halt_made_right_after_the_commit` (~17674).
- crates/devflow-cli/src/pipeline_gate.rs: `pause_halt_reason` (~59), `paused_after` / `pause_fired` (~67-80), `end_paused_run` (~108), `prepare_loop_back_to_code` pause branch (~519-524, the pattern to mirror: halt with `until_halt_target = None`, keep the fix).
- crates/devflow-cli/src/pipeline_outcomes.rs: `dispatch_answer` (~1939), `run_status_less_step` (~1987-2020), `run_step` GapLoop / ValidateAgain (~2034-2066), `relaunch_or_refuse` (~2658).
- crates/devflow-cli/src/pipeline_launch.rs: `resume_advance` (~2830: a pause halt with no target relaunches the saved stage), `save_live_supervise_run` (~8842), `gate_answer_after` and its two tests (~9041-9140), `resume_after_a_loop_back_pause_relaunches_code_with_its_fix` (~4653, the resume-test pattern), `a_rejected_stage_failure_relaunches_the_stage_with_the_note` (~9752).
- scripts/hooks/pre-commit.d/20-progress-row.sh lines 63-79 (staged listing) and 110-129 (indexed listing).
- crates/devflow-cli/tests/progress_row_hook.rs: `Fixture::new`, `write`, `commit_base`, `install_hook`, `git`, `commit`, `assert_refused`, `assert_committed`, constants `NOT_STARTED_541_ROW`, `IN_PROGRESS_541_ROW`, `PHASE_541_REFUSAL`, `PASSED_VERIFICATION`, `GAPS_VERIFICATION`, `synthetic_roadmap`, test `a_changed_row_of_a_passed_phase_is_refused` (~297).
- OPERATIONS.md line 51 (the `devflow pause` row) and the paragraph after the `workflow_finished` table (~801-812).
</context>

<tasks>

<task type="auto" tdd="true">
  <name>Task 1: WR-01 refuse pause in supervise-mode Validate; WR-03 emit pause_requested only after the write lands</name>
  <files>crates/devflow-core/src/workflow.rs, crates/devflow-cli/src/commands.rs, crates/devflow-cli/src/pipeline_launch.rs, OPERATIONS.md</files>
  <behavior>
    - workflow::tests::after_write_runs_after_the_write_with_the_lock_held: inside after_write, `load_state` returns the state apply returned (a changed field is visible on disk) and `write_lock_is_free` is false; after_write runs exactly once and receives apply's value.
    - workflow::tests::after_write_does_not_run_when_the_write_fails: with the phase's state path replaced by a directory, apply returns a valid state for the phase; the call returns Err (rename of a file onto a directory fails even as root) and after_write never ran.
    - commands::tests::pause_in_validate_under_supervise_mode_is_refused: live supervise run (`live_run`, which saves Mode::Supervise) at Stage::Validate, gate_pending false: Err whose text contains `Validate ends at a gate in supervise mode`, `devflow gate approve {phase}`, `devflow gate reject {phase} --note <reason>`, `devflow stop --phase {phase}` and `nothing was paused`, and not `devflow gate answer`; state bytes unchanged; `pause_requested_events` empty.
    - commands::tests::pause_in_validate_under_auto_mode_is_accepted (control): same setup with `state.mode = Mode::Auto` in the adjust closure: Ok line contains `will stop after validate completes` and `finishes the run`; on-disk pause_requested true; one pause_requested event at validate.
    - commands::tests::a_pause_whose_state_write_fails_records_no_pause_requested: live supervise run at Code; a test hook run inside pause's state closure, after the request is decided and before the closure returns, replaces the state file with a directory; result is Err containing `nothing was paused`; `pause_requested_events` is empty. RED on the current code (the event is emitted before the write).
    - commands::tests::a_pause_whose_state_write_lands_records_one_pause_requested (control): the same helper with the sabotage switched off: Ok, one pause_requested event, on-disk pause_requested true.
    - Unchanged and still green: commands::tests::pause_on_a_live_run_is_accepted (supervise Code accepted), commands::tests::pause_at_a_pending_gate_is_refused, commands::tests::the_pause_request_event_precedes_a_halt_made_right_after_the_commit (D-03 order), pipeline_launch::tests::a_pause_after_a_gate_answer_halts_before_the_answered_fix_launches and pipeline_launch::tests::without_a_pause_a_gate_answer_launches_its_fix (fixture moved to auto mode, below).
  </behavior>
  <action>
Write the tests above first and run them to see the new refusal, auto-control-line and write-failure tests fail for the stated reason (RED), then implement.

WR-03, devflow-core (crates/devflow-core/src/workflow.rs): add `pub fn update_state_with_within_after_write<T, E: From<WorkflowError>>(project_root: &Path, phase: PhaseId, wait: Duration, apply: impl FnOnce(Existing) -> Result<(Option<State>, T), E>, after_write: impl FnOnce(&T)) -> Result<T, E>`. Give private `update_state_with_wait` an `after_write: impl FnOnce(&T)` parameter, called after `write_state_atomic` returns Ok and only when apply returned `Some(state)`, while `_lock` is still held; `update_state_with` and `update_state_with_within` pass a no-op closure, so their behaviour is unchanged. Doc comment: after_write runs with the write lock held, after the state apply returned was written durably; it is not run when apply writes nothing or when the write fails; like apply it must not block, spawn or take another lock. Add the two named core tests in `mod tests`. This is an additive pub item of a published crate: run the semver gate in `<verify>` before committing (CLAUDE.md).

WR-03, CLI (crates/devflow-cli/src/commands.rs `pause_report`): switch the call from `workflow::update_state_with_within` to `workflow::update_state_with_within_after_write` with the same wait. Remove the `events::emit(.., "pause_requested", ..)` from inside the closure; the after_write callback emits it (payload unchanged: `{"stage": stage}`) when the outcome is `PauseOutcome::Accepted { stage }`. This keeps D-03: the event is still recorded under the write lock, so no runner commit acting on the request can precede it, and it now follows the write, so a failed write records nothing. Update the `pause_report` doc comment (it says the event is recorded "before that write") and the D-03 comment in the closure to say "after the write, under the lock". Add a cfg(test) thread-local hook beside `PAUSE_AFTER_COMMIT` (for example `PAUSE_BEFORE_WRITE` with a `set_pause_before_write(effect)` setter, same shape and doc style) and run it in the accepting branch just before the closure returns `Ok((Some(s), PauseOutcome::Accepted { stage }))`. The two WR-03 tests share one helper taking `write_fails: bool`; the sabotage removes the state file at `workflow::state_path(root, phase)` and creates a directory at that path.

WR-01 (crates/devflow-cli/src/commands.rs `pause_report` closure): after the D-05 `gate_pending` refusal and before the `pause_requested` already-pending check, refuse when `s.stage == Stage::Validate && s.mode == Mode::Supervise`, returning `(None, PauseOutcome::Refused(..))` with this text (operator decision WR-01 option a): "pause: phase {phase} is in validate under supervise mode; Validate ends at a gate in supervise mode and that gate clears a pause, so there is no boundary to stop at; answer the gate with `devflow gate approve {phase}` or `devflow gate reject {phase} --note <reason>`, or end the run with `devflow stop --phase {phase}`; nothing was paused". Mode::Supervise always gates Validate (crates/devflow-core/src/mode.rs `should_gate`) and `open_and_await` clears a pending pause at that gate. In auto mode a pause in Validate stays accepted; carry the mode out of the closure in `PauseOutcome::Accepted` (add a field) so the accepted line for an auto-mode Validate reads "pause: phase {phase} will stop after validate completes unless Validate passes, which finishes the run and clears the pause; {resume}" (the review's WR-01 note on the auto-mode line; every other accepted line is unchanged). Applied literally, the refusal also covers the instant after a supervise Validate gate's answer while the run is still at Validate: a pause there is refused, and decision 7's halt still holds at Plan and Code gates and in auto mode.

Fixture fallout (crates/devflow-cli/src/pipeline_launch.rs): `gate_answer_after` pauses a supervise run at Validate, which WR-01 now refuses. Run it on an auto-mode run instead (auto mode gates Validate at the failure-streak ceiling, so an answered auto Validate gate is real), for example through a `save_live_run(root, phase, stage, mode)` that `save_live_supervise_run` delegates to. Keep both dependent tests' assertions unchanged and update `gate_answer_after`'s doc comment.

OPERATIONS.md: in the `devflow pause` row (line 51), add after the gate refusal sentence that a supervise-mode run in Validate is refused in one line saying Validate ends at a gate in supervise mode, naming the same approve, reject and stop commands; say that in auto mode a pause in Validate is cleared if Validate passes, because the run finishes. In the paragraph after the `workflow_finished` table (~806), add that in supervise mode a pause is refused for the whole of Validate. No new env var or Command variant, so doc_check needs nothing.

Commit (conventional, scope 54.1) once the verify command passes, e.g. `fix(54.1): refuse pause in supervise Validate, emit after the write`.
  </action>
  <verify>
    <automated>cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=workflow::tests::after_write_runs_after_the_write_with_the_lock_held)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=workflow::tests::after_write_does_not_run_when_the_write_fails)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::pause_in_validate_under_supervise_mode_is_refused)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::pause_in_validate_under_auto_mode_is_accepted)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::pause_on_a_live_run_is_accepted)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::a_pause_whose_state_write_fails_records_no_pause_requested)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::a_pause_whose_state_write_lands_records_one_pause_requested)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::the_pause_request_event_precedes_a_halt_made_right_after_the_commit)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::pause_at_a_pending_gate_is_refused)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::a_pause_after_a_gate_answer_halts_before_the_answered_fix_launches)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::without_a_pause_a_gate_answer_launches_its_fix)' && out="$(cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor 2>&1)" && printf '%s\n' "$out" | rg -q 'Checked \[ *[0-9.]+s\] [1-9][0-9]* checks'</automated>
  </verify>
  <done>The eleven named tests pass, each in its own nextest call; the refusal, auto-line and write-failure tests were seen failing before the fix; semver-checks exits 0 with a check count of 1 or more; OPERATIONS.md states the supervise-Validate refusal; the change is committed on feature/phase-54.1.</done>
</task>

<task type="auto" tdd="true">
  <name>Task 2: WR-02 a pause after a same-stage relaunch answer stops the run before the relaunch</name>
  <files>crates/devflow-cli/src/pipeline_gate.rs, crates/devflow-cli/src/pipeline_outcomes.rs, crates/devflow-cli/src/pipeline_launch.rs, OPERATIONS.md</files>
  <behavior>
    - pipeline_launch::tests::a_pause_after_a_reject_with_a_note_halts_before_the_relaunch: live supervise run at Code (`save_live_supervise_run`), `crate::commands::pause_report` accepted, then `dispatch_answer(root, &mut copy, Stage::Code, Answer::Reject(RejectRoute::StatusLess(StatusLessStep::RelaunchWithNote(note))), false)`: returns Ok(None), LAUNCH_PROBE empty; on disk stage Code, stopped true, stop_reason `paused after code completed (devflow pause)`, until_halt_target None, pause_requested false, relaunch_note Some(note); a `workflow_finished` event with reason `paused`.
    - pipeline_launch::tests::a_pause_after_a_retry_answer_halts_before_the_relaunch: same with `Answer::Approve(ApproveRoute::StatusLess(StatusLessStep::RetryStage))`: Ok(None), no launch, stopped with the same reason.
    - pipeline_launch::tests::a_pause_after_a_gap_loop_answer_at_a_gaps_plan_gate_halts_before_the_relaunch: live supervise run at Plan with gap_closure_pass true, pause accepted, `Answer::Reject(RejectRoute::Verification(Step::GapLoop))` at Stage::Plan (the `relaunch_or_refuse` path): Ok(None), no launch, stopped `paused after plan completed (devflow pause)`, gap_closure_pass still true.
    - pipeline_launch::tests::without_a_pause_a_reject_with_a_note_relaunches_the_stage (control): the first scenario with no pause: LAUNCH_PROBE == [(Code, Codex)], not stopped.
    - pipeline_launch::tests::without_a_pause_a_gap_loop_answer_relaunches_the_gaps_plan (control): the third scenario with no pause: LAUNCH_PROBE == [(Plan, Codex)], not stopped.
    - pipeline_launch::tests::resume_after_a_relaunch_pause_relaunches_the_stage_with_its_note: a saved state exactly as the first test leaves it (stage Code, relaunch_note set, stopped, stop_reason pause_halt_reason(Code), until_halt_target None), lock holders gone, `resume(root, phase, None)`: the first step launches Code once (not Validate), the launched state keeps the relaunch note, and no `transition` event is recorded (decision 7: the answer is saved and resume launches it).
  </behavior>
  <action>
Write the six tests first, following `gate_answer_after` and its two tests exactly for the dispatch tests (hermetic child via `devflow_core::test_support::in_child_test(NAME)` + `agent_free_git_only_path_dir()` + `crate::test_support::run_hermetic_test_in_child` + `assert_child_ran_exactly_one_passing_test`, `env_lock()`, `LAUNCH_PROBE`), with one shared helper parameterised by stage, answer and `pause: bool`. Follow `resume_after_a_loop_back_pause_relaunches_code_with_its_fix` for the resume test (`agent_free_dir_with_agent_stub("codex")`, `init_repo`, runner lock and phase holder claimed then dropped, `resume`, `first_step_after_resume`, `events_named`). Fresh PhaseIds not used elsewhere in these test modules. Run the halt tests to see them launch (RED), then implement.

crates/devflow-cli/src/pipeline_gate.rs: add `pub(crate) fn pause_before_relaunch(project_root: &Path, state: &mut State, stage: Stage) -> Result<bool, CliError>` next to `end_paused_run`. Decide on the on-disk state under the write lock (one `workflow::update_state_with` call, the primitive `commit` wraps): when `pause_requested` is set, set `stopped = true`, `stop_reason = Some(pause_halt_reason(stage))`, `until_halt_target = None`, `gate_pending = false`, `pause_requested = false`, write it, and replace the caller's copy with the written state; leave `relaunch_note`, `code_fix`, `code_fix_note`, `code_fix_report`, `gap_closure_pass` and `reviews_pass` as they are (unlike `apply_boundary_halt`, the run does not leave the stage, so the answer stays for resume, which relaunches the saved stage because the target is None, see `resume_advance`). When no pause is pending, return None from the closure so nothing is written and the caller's copy is untouched; existing relaunch tests then see byte-identical state. On a halt, print one line in the style of `prepare_loop_back_to_code`'s pause line ("pause: phase N paused after <stage> completed (devflow pause); <stage> relaunches when `devflow resume --phase N` runs"), call `end_paused_run(project_root, state, stage)` (the only `workflow_finished` "paused" site, so `workflow_finished_is_emitted_only_by_finish_run_the_until_halt_and_the_pause_halt` stays green), and return true. Doc comment: names WR-02, run-notes decision 7, and who meets this halt (a request committed after `open_and_await` committed the answer's `gate_pending = false`, since the verb refuses while a gate is pending).

crates/devflow-cli/src/pipeline_outcomes.rs (operator decision WR-02 option b):
- `relaunch_or_refuse` (ValidateAgain at Validate, GapLoop at a gaps Plan gate): keep the canary refusal first (that route already stops the run and names `resume --agent`; a pending pause is then cleared by the resume with reason `resume`), then `if pause_before_relaunch(project_root, state, stage)? { return Ok(None) }`, then `launch_stage`. Update its doc comment.
- `run_status_less_step`: in the `RetryStage | RelaunchNow` arm and in the `RelaunchWithNote` arm (after `record_relaunch_note`, so the note is on disk for resume), check `pause_before_relaunch` before `launch_stage` the same way. Leave `RelaunchRefused` and `PreflightOverride` unchanged.

OPERATIONS.md `devflow pause` row (line 51): extend the gate-answer sentence so it says the halt also applies when the answer relaunches the same stage (a retry or relaunch, a reject with a note, Validate again, the gaps Plan pass again): the run stops before that relaunch, keeping a reject's note, and `devflow resume --phase N` relaunches that stage. Keep Task 1's supervise-Validate sentence.

Commit when the verify command passes, e.g. `fix(54.1): stop a paused run before a same-stage relaunch`.
  </action>
  <verify>
    <automated>cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::a_pause_after_a_reject_with_a_note_halts_before_the_relaunch)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::a_pause_after_a_retry_answer_halts_before_the_relaunch)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::a_pause_after_a_gap_loop_answer_at_a_gaps_plan_gate_halts_before_the_relaunch)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::without_a_pause_a_reject_with_a_note_relaunches_the_stage)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::without_a_pause_a_gap_loop_answer_relaunches_the_gaps_plan)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::resume_after_a_relaunch_pause_relaunches_the_stage_with_its_note)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_launch::tests::a_rejected_stage_failure_relaunches_the_stage_with_the_note)' && cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=pipeline_gate::tests::workflow_finished_is_emitted_only_by_finish_run_the_until_halt_and_the_pause_halt)'</automated>
  </verify>
  <done>The eight named tests pass, each in its own nextest call; the three halt tests were seen launching before the fix; OPERATIONS.md's pause row matches the code; the change is committed on feature/phase-54.1.</done>
</task>

<task type="auto" tdd="true">
  <name>Task 3: WR-04 NUL-delimited paths in the Progress-row hook; record the fix pass in UAT and the disposition ledger</name>
  <files>scripts/hooks/pre-commit.d/20-progress-row.sh, crates/devflow-cli/tests/progress_row_hook.rs, .planning/user/DEV-SETUP-CHECKLIST.md, .planning/phases/54.1-pause-at-the-stage-boundary/54.1-UAT.md, .planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW-DISPOSITION.md</files>
  <behavior>
    - a_stale_row_whose_verification_path_git_quotes_is_refused: base commit has ROADMAP with `NOT_STARTED_541_ROW` and `.planning/phases/54.1-café/54.1-VERIFICATION.md` = `PASSED_VERIFICATION`; hook installed; ROADMAP rewritten with `IN_PROGRESS_541_ROW` and staged; commit refused with `PHASE_541_REFUSAL`, HEAD unmoved. RED on the current hook (the indexed listing is quoted, so the commit lands).
    - a_reverified_verification_at_a_path_git_quotes_is_refused: base has ROADMAP with `IN_PROGRESS_541_ROW` and the café VERIFICATION = `GAPS_VERIFICATION`; hook installed; only the VERIFICATION rewritten to `PASSED_VERIFICATION` and staged; commit refused with `PHASE_541_REFUSAL`. RED on the current hook (the staged listing is quoted, so nothing is judged).
    - a_complete_row_whose_verification_path_git_quotes_passes (control): the first scenario with the staged row Complete (a new constant such as `| 54.1 | 7/7 | Complete | 2026-11-30 |`): commit lands.
    - Unchanged and green: a_changed_row_of_a_passed_phase_is_refused (ASCII path) and the rest of the file.
  </behavior>
  <action>
Add the three tests to crates/devflow-cli/tests/progress_row_hook.rs using the existing `Fixture` helpers and a new path constant for the non-ASCII directory (`.planning/phases/54.1-café/54.1-VERIFICATION.md`). The fixture's git runs with `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`, so `core.quotePath` is at its default (true) and git quotes the path; do not set it. Run the two refusal tests against the current hook to see the commit land (RED).

Then fix scripts/hooks/pre-commit.d/20-progress-row.sh (operator decision WR-04): read both git listings NUL-delimited. Add `shopt -s lastpipe` after `set -euo pipefail` (the hook runs non-interactively, so job control is off and the last pipeline element runs in the current shell). Replace the `staged_paths="$(git diff --cached --name-only)"` capture and its here-string loop with `git diff --cached --name-only -z | while IFS= read -r -d '' path; do ... done`, keeping the `case` body as is, so `touches` and `reverified` survive the loop. Replace `indexed_phase_files="$(git ls-files -- "$PHASES_DIR")"` with `git ls-files -z -- "$PHASES_DIR" | mapfile -d '' -t indexed_phase_files` and make `verification_passed` iterate `"${indexed_phase_files[@]}"`. Under `pipefail` with lastpipe a failing git in either listing fails the pipeline and `set -e` exits non-zero, so the hook still refuses on a git error, as the command substitutions did (probed: a failing producer piped into a lastpipe `while read -d ''` loop exits 1 under `set -euo pipefail`). Update the header comment where it describes what the script reads. The hook still runs no program besides git and awk (`shopt`, `mapfile`, `read` are builtins).

.planning/user/DEV-SETUP-CHECKLIST.md line ~125 (the 20-progress-row entry, required in the same commit as a hook change): add that it reads staged and indexed paths NUL-delimited (`-z`), so a path git quotes (non-ASCII, quote, backslash, control character) is still checked.

.planning/phases/54.1-pause-at-the-stage-boundary/54.1-UAT.md (operator-directed record, the `resolution:` field the global rules name for sign-offs): test 1 gets `result: pass` and `resolution:` "Decided by the operator 2026-11-30: option (a). `devflow pause` on a supervise-mode run in Validate is refused, saying Validate ends at a gate in supervise mode and naming `devflow gate approve`/`reject` and `devflow stop`; fixed in quick task 261130-azp (commands::tests::pause_in_validate_under_supervise_mode_is_refused; control commands::tests::pause_in_validate_under_auto_mode_is_accepted)." Test 2 gets `result: pass` and `resolution:` "Decided by the operator 2026-11-30: option (b). A pause committed after a gate answer whose route relaunches the same stage stops the run before the relaunch, keeping the answer for `devflow resume` (run-notes decision 7); fixed in quick task 261130-azp (pipeline_launch::tests::a_pause_after_a_reject_with_a_note_halts_before_the_relaunch and its siblings; controls pipeline_launch::tests::without_a_pause_a_reject_with_a_note_relaunches_the_stage, pipeline_launch::tests::without_a_pause_a_gap_loop_answer_relaunches_the_gaps_plan)." Then, per the GSD UAT template: frontmatter `status: complete` and `updated:` to the current UTC time; `## Current Test` body becomes `[testing complete]`; Summary `passed: 3`, `pending: 0`. Check that every test name written there exists in the tree before committing.

.planning/phases/54.1-pause-at-the-stage-boundary/54.1-REVIEW-DISPOSITION.md (a ledger GSD invites humans to edit; the table cell is read first): set WR-01..WR-04 `disposition: fixed` in frontmatter, `open: 2`, and in the table change each of those four rows' Disposition cell to `fixed` and its Source cell to `54.1-REVIEW.md; fixed by quick task 261130-azp (operator decision 2026-11-30)`. IN-01 and IN-02 stay `open`.

Commit hook, tests, checklist, UAT and disposition together, e.g. `fix(54.1): read hook paths NUL-delimited; record WR-01..WR-04 fixed`. The post-commit checklist warning should not fire because the checklist is in the commit.
  </action>
  <verify>
    <automated>bash -n scripts/hooks/pre-commit.d/20-progress-row.sh && shellcheck scripts/hooks/pre-commit.d/20-progress-row.sh && cargo nextest run -p devflow --test progress_row_hook --no-tests=fail -E 'test(=a_stale_row_whose_verification_path_git_quotes_is_refused)' && cargo nextest run -p devflow --test progress_row_hook --no-tests=fail -E 'test(=a_reverified_verification_at_a_path_git_quotes_is_refused)' && cargo nextest run -p devflow --test progress_row_hook --no-tests=fail -E 'test(=a_complete_row_whose_verification_path_git_quotes_passes)' && cargo nextest run -p devflow --test progress_row_hook --no-tests=fail -E 'test(=a_changed_row_of_a_passed_phase_is_refused)' && cargo nextest run -p devflow --test progress_row_hook --no-tests=fail</automated>
  </verify>
  <done>The hook passes bash -n and shellcheck; the two quoted-path refusal tests were seen landing the commit before the fix and refuse it after; the Complete-row control commits; the whole progress_row_hook suite passes; UAT tests 1-2 are resolved as operator decisions with status complete; the disposition ledger shows WR-01..WR-04 fixed and open: 2; all committed on feature/phase-54.1.</done>
</task>

</tasks>

<threat_model>
## Trust Boundaries

| Boundary | Description |
|----------|-------------|
| operator CLI -> run state | `devflow pause` writes `.devflow/state-NN.json` and `events.jsonl` while a live runner reads them |
| git index -> pre-commit hook | staged and indexed file names are untrusted data the hook parses |

## STRIDE Threat Register

| Threat ID | Category | Component | Severity | Disposition | Mitigation Plan |
|-----------|----------|-----------|----------|-------------|-----------------|
| T-54.1-19 | Repudiation | pause_report event log | medium | mitigate | pause_requested emitted from after_write, after the state write lands and under the write lock (WR-03); test a_pause_whose_state_write_fails_records_no_pause_requested with its landing control |
| T-54.1-20 | Tampering | 20-progress-row.sh path listings | medium | mitigate | NUL-delimited `git -z` listings so a quoted path is still judged (WR-04); refusal tests on a non-ASCII phase directory; pipefail with lastpipe keeps a git failure a refusal |
| T-54.1-21 | Denial of Service | pause verb in supervise Validate | low | mitigate | refused with approve/reject/stop named instead of accepting a request the Validate gate always clears (WR-01) |
| T-54.1-22 | Tampering | same-stage relaunch routes ignoring a pending pause | low | mitigate | pause_before_relaunch halts before launch_stage in relaunch_or_refuse and the RetryStage/RelaunchNow and RelaunchWithNote arms (WR-02), with no-pause controls |
| T-54.1-SC | Tampering | npm/pip/cargo installs | low | accept | no package is added or installed by this plan |
</threat_model>

<verification>
After the three tasks, in order:
1. `cargo test -p devflow-core --lib`
2. `cargo test -p devflow --bin devflow`
3. `cargo nextest run -p devflow --test progress_row_hook --no-tests=fail`
4. `scripts/check.sh all` (fmt, clippy, the full suites including doc_check) as the final gate.
Report each command's result as run; a command not run is reported as not run.
</verification>

<success_criteria>
- WR-01: supervise-mode Validate pause refused with the operator's wording; auto-mode Validate and supervise-mode Code pauses accepted.
- WR-02: every same-stage relaunch route halts before launching when a pause is pending, keeps the answer, and resume relaunches it; without a pause each relaunches once.
- WR-03: no pause_requested event without a landed state write; D-03 ordering test still green.
- WR-04: quoted phase paths are judged and a stale row there is refused; a Complete row there commits.
- 54.1-UAT.md tests 1-2 resolved as operator decisions (status complete, 3 passed, 0 pending); 54.1-REVIEW-DISPOSITION.md: WR-01..WR-04 fixed, open: 2.
- `scripts/check.sh all` passes; semver-checks reports the devflow-core change as additive.
</success_criteria>

<output>
Create `.planning/quick/261130-azp-phase-54-1-validate-fix-pass-wr-01-wr-04/261130-azp-SUMMARY.md` when done (the orchestrator commits it).
</output>
