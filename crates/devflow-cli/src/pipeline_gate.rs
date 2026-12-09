//! Pipeline seam C (D-06): stage transitions, gate firing and resolution,
//! loop-backs, workflow completion, and abort. Extracted mechanically
//! (19-08, D-09 pure move) out of `main.rs` — every function below is
//! byte-identical to its pre-move body modulo an added `pub(crate)` and
//! adjusted `use` paths.
//!
//! **This module closes the pipeline's three-way module cycle
//! (19-RESEARCH.md Pattern 1):** [`transition`] and [`loop_back_to_code`]
//! both call [`crate::pipeline_launch::launch_stage`] at their final step —
//! that call is what closes the cycle `pipeline_launch (advance) →
//! pipeline_outcomes (handle_*_outcome) → pipeline_gate (transition/
//! run_gate/finish_run) → pipeline_launch (launch_stage)` back to
//! where it started. This cycle is the state machine's real control flow
//! (Code → Validate, with loop-backs), and Rust permits cyclic
//! module references — only the crate dependency graph must be acyclic —
//! so this compiles cleanly. **A future change to pipeline logic is likely
//! to touch two or three of these files together:** the split buys
//! `pub(crate)` boundaries, reviewability, and wave independence for the
//! *other* clusters, not pipeline-internal parallelism (19-RESEARCH.md
//! Pitfall 1).

use crate::CliError;
use crate::config_parse::gate_timeout_secs;
use crate::pipeline_launch::{GateWaitEnd, StageLaunch, close_gate, commit, launch_stage};
use crate::pipeline_outcomes::{Answer, FinishPermit, truncate_reason};
use crate::wait::StopKind;
use devflow_core::gates::{self, Claim, GateAction, GateFile, GateId, GateKind, GateLabel, Gates};
use devflow_core::mode;
use devflow_core::phase_id::PhaseId;
use devflow_core::prompt::{FixType, ReverifyReport};
use devflow_core::stage::Stage;
use devflow_core::state::State;
use devflow_core::stop::StopToken;
#[cfg(test)]
use devflow_core::workflow;
use devflow_core::{events, registry, reset_time};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tracing::info;

/// The stop reason [`transition`] records when the `--until` cap halts the run after
/// `stage` completed.
pub(crate) fn until_halt_reason(stage: Stage) -> String {
    format!("stopped after {stage} completed (--until {stage})")
}

/// Whether `state` is stopped because its own `--until` cap fired. An operator stop
/// during the capped stage leaves the same `stopped`, `stage` and `stop_until`; only
/// the reason [`transition`] writes ([`until_halt_reason`]) tells the two apart.
///
/// A fired cap resumes at the stage the halted transition was moving to, which the halt
/// records in [`State::until_halt_target`] (#281), so a halt reached through a
/// Plan->Validate transition resumes at Validate. A state without it resumes at
/// [`Stage::next`] of the halted stage (999.251).
pub(crate) fn until_cap_fired(state: &State) -> bool {
    state.stopped
        && state.stop_until == Some(state.stage)
        && state.stop_reason.as_deref() == Some(until_halt_reason(state.stage).as_str())
}

/// The stop reason a pause halt records after `stage` completed (#342, 54.1 D-03).
pub(crate) fn pause_halt_reason(stage: Stage) -> String {
    format!("paused after {stage} completed (devflow pause)")
}

/// The stage a pause halt completed, or `None` when `state` was not halted by a pause.
///
/// Read from the stop reason, never from `state.stage`: the halt at auto mode's
/// loop-back to Code leaves `stage` at Code after Validate completed.
pub(crate) fn paused_after(state: &State) -> Option<Stage> {
    if !state.stopped {
        return None;
    }
    let reason = state.stop_reason.as_deref()?;
    [Stage::Plan, Stage::Code, Stage::Validate]
        .into_iter()
        .find(|stage| pause_halt_reason(*stage) == reason)
}

/// Whether `state` is stopped because a pause request halted it at a boundary.
pub(crate) fn pause_fired(state: &State) -> bool {
    paused_after(state).is_some()
}

/// The halt a boundary makes, for the `--until` cap and for a pause alike: the
/// run stops before entering `target`, which the resume launches (#281). The
/// caller commits it.
fn apply_boundary_halt(s: &mut State, reason: String, target: Stage) {
    s.stopped = true;
    s.stop_reason = Some(reason);
    // #281 (D-09): the resume launches the stage this move was going to.
    s.until_halt_target = Some(target);
    // T-20-03b / doctor gap (D-09): clear gate_pending so doctor does
    // not misreport this intentional stop as a gate with no waiter.
    s.gate_pending = false;
    // D-09: a run halted after its stage is no longer mid-fix, and the
    // fix pass's note goes with it.
    s.code_fix = None;
    s.code_fix_note = None;
    s.code_fix_report = None;
    // U7: the run leaves the stage, so the stage's relaunch note goes.
    s.relaunch_note = None;
    // D-04: a finished reviews pass is spent here, as `enter_stage` would.
    s.reviews_pass = false;
    // #342: a halt at the boundary spends a pending pause, whichever halt it is.
    s.pause_requested = false;
}

/// End a run a pause halted after `completed` (#342, 54.1 D-03): records the
/// run's end with reason `paused`, then notifies once, as the `--until` halt does.
fn end_paused_run(project_root: &Path, state: &State, completed: Stage) {
    events::emit(
        project_root,
        state.phase,
        "workflow_finished",
        serde_json::json!({
            "reason": "paused",
            "stage": completed.to_string(),
            "launch_id": state.launch_id,
        }),
    );
    notify_run_end(
        project_root,
        state,
        completed,
        StopKind::Paused,
        &format!(
            "phase {} paused after {completed} completed (devflow pause); continue it with `devflow resume --phase {}`",
            state.phase, state.phase
        ),
    );
}

/// Halt the run before a gate answer relaunches `stage` when a pause is pending
/// (WR-02, operator decision option b; run-notes decision 7: stop before that stage
/// launches, the answer is saved and resume launches it). Returns whether it halted.
///
/// Who meets this halt: a pause committed after `open_and_await` committed the
/// answer's `gate_pending = false`, since the verb refuses while a gate is pending.
/// It decides on the on-disk state under the write lock. With no pause pending it
/// writes nothing and leaves `state` untouched. On a halt the run stays at `stage`
/// with no halt target, so `devflow resume` relaunches it (`resume_advance`); the
/// answer stays with it: a reject's relaunch note, a fix and the gap-closure and
/// reviews markers are kept.
pub(crate) fn pause_before_relaunch(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
) -> Result<bool, CliError> {
    let halted =
        devflow_core::workflow::update_state_with(project_root, state.phase, |existing| {
            let devflow_core::workflow::Existing::Loaded(mut s) = existing else {
                // Nothing to decide on: the relaunch that follows reports the state.
                return Ok::<_, CliError>((None, None));
            };
            if !s.pause_requested {
                return Ok((None, None));
            }
            s.stopped = true;
            s.stop_reason = Some(pause_halt_reason(stage));
            s.until_halt_target = None;
            s.gate_pending = false;
            s.pause_requested = false;
            Ok((Some(s.clone()), Some(s)))
        })?;
    let Some(halted) = halted else {
        return Ok(false);
    };
    *state = halted;
    println!(
        "pause: phase {phase} paused after {stage} completed (devflow pause); {stage} relaunches when `devflow resume --phase {phase}` runs",
        phase = state.phase
    );
    end_paused_run(project_root, state, stage);
    Ok(true)
}

/// What the one commit at a boundary decided (see [`transition`]).
enum Boundary {
    /// The `--until` cap halted the run; `cleared_pause` says a pending pause went
    /// with it.
    UntilHalt { cleared_pause: bool },
    /// A pending pause halted the run.
    PauseHalt,
    /// The run entered the next stage.
    Entered,
}

/// Persist the new stage `to` and launch its agent.
///
/// `infra_failures` resets unconditionally on every successful transition
/// (CR-01, 17-06 gap closure). Without this, an infra-fault ceiling meant to
/// bound a *stuck loop* (D-08, [`mode::MAX_INFRA_FAILURES`]) instead
/// accumulates across a phase's entire lifetime — several well-spaced,
/// cleanly-resolved infra faults would falsely reach the ceiling and
/// hard-abort a long-running but otherwise healthy phase.
///
/// `consecutive_failures` clears on every transition EXCEPT Code→Validate
/// (18d, [`mode::transition_resets_consecutive_failures`]): that hop is
/// crossed on every single Code↔Validate retry cycle, so unconditionally
/// clearing it there made [`mode::MAX_CONSECUTIVE_FAILURES`] unreachable for
/// the exact loop it bounds. The two counters deliberately no longer share a
/// single reset condition.
pub(crate) fn transition(
    project_root: &Path,
    state: &mut State,
    to: Stage,
) -> Result<Option<StageLaunch>, CliError> {
    let from = state.stage;

    // 20c: `devflow start --until <stage>` halts cleanly once the requested
    // stage has completed — checked here, at the TOP, before anything else
    // runs. `stop_until == Some(from)` means the JUST-COMPLETED stage (the
    // one whose outcome triggered this call) is the requested stop point;
    // checking `to` instead would halt BEFORE the target stage ever ran
    // (review: Codex HIGH off-by-one). This bypasses `state.stage = to`, the normal
    // `"transition"` event, and
    // `launch_stage` — no new monitor is spawned, and `loop_back_to_code`
    // (a retry, not an advance) is untouched by this check.
    //
    // 52-27 (orchestrator decision, reversible): never after Validate. It is
    // the last stage, so its pass ends through `finish_run`, and its only
    // transition is the gap-closure route to Plan (GATE-03), which runs under
    // `--until validate` as the loop-back to Code does: `--until validate`
    // halts nothing.
    //
    // #342 (54.1 D-02): a pause is decided in the same commit, read from the
    // on-disk state under the write lock, so a request another process wrote
    // after this copy loaded is never missed. Unlike the cap it also halts
    // after Validate (operator OQ1). A pause and a cap due at this boundary halt
    // as the cap (operator decision 2026-11-30), and the cleared request is
    // recorded with a `pause_cleared` event.
    let until_due = state.stop_until == Some(from) && from != Stage::Validate;
    let mut boundary = Boundary::Entered;
    commit(state, |s| {
        boundary = if until_due {
            let cleared_pause = s.pause_requested;
            apply_boundary_halt(s, until_halt_reason(from), to);
            Boundary::UntilHalt { cleared_pause }
        } else if s.pause_requested {
            apply_boundary_halt(s, pause_halt_reason(from), to);
            Boundary::PauseHalt
        } else {
            enter_stage(s, from, to);
            Boundary::Entered
        };
    })?;
    match boundary {
        Boundary::UntilHalt { cleared_pause } => {
            if cleared_pause {
                events::emit(
                    project_root,
                    state.phase,
                    "pause_cleared",
                    serde_json::json!({ "stage": from.to_string(), "reason": "until" }),
                );
            }
            events::emit(
                project_root,
                state.phase,
                "workflow_finished",
                serde_json::json!({
                    "reason": "stopped_at",
                    "stage": from.to_string(),
                    "launch_id": state.launch_id,
                }),
            );
            // D-06/D-29: the halt ends the run too, so it notifies once, after
            // `workflow_finished`. `finish_run` is the other end site; one run end
            // reaches only one of them.
            notify_run_end(
                project_root,
                state,
                from,
                StopKind::UntilCap,
                &format!(
                    "phase {} stopped after {from} completed (--until {from})",
                    state.phase
                ),
            );
            Ok(None)
        }
        Boundary::PauseHalt => {
            end_paused_run(project_root, state, from);
            Ok(None)
        }
        Boundary::Entered => {
            events::emit(
                project_root,
                state.phase,
                "transition",
                serde_json::json!({
                    "from": from.to_string(),
                    "to": to.to_string(),
                }),
            );
            launch_stage(state, None, Some(from))
        }
    }
}

/// Enter `to` from `from`: the bookkeeping a stage advance makes, shared by
/// [`transition`] and a resume that advances past a fired `--until` cap, so the
/// two cannot drift. The caller commits it and records the `transition` event.
pub(crate) fn enter_stage(state: &mut State, from: Stage, to: Stage) {
    state.stage = to;
    // GATE-03 / D-09: the move from Validate to Plan is the gap-closure
    // route, the only way out of Validate through here, so it starts a
    // gap-closure pass. #339 (D-04): the move from Code to Plan is the same
    // route taken from a Code gaps gate, and only that route makes it.
    // Nothing in this function clears the marker.
    if matches!(
        (from, to),
        (Stage::Validate, Stage::Plan) | (Stage::Code, Stage::Plan)
    ) {
        state.gap_closure_pass = true;
    }
    if mode::transition_resets_consecutive_failures(from, to, state.gap_closure_pass) {
        state.consecutive_failures = 0;
    }
    state.infra_failures = 0;
    state.gate_pending = false;
    // #281: entering a stage spends an `--until` halt's target, so no later resume
    // reuses it.
    state.until_halt_target = None;
    // D-09: a fix type lives exactly as long as its Code pass, so a later
    // plain Code pass never replays a stale one. Its note goes with it.
    state.code_fix = None;
    state.code_fix_note = None;
    state.code_fix_report = None;
    // U7: a relaunch note is for the stage being left, never the next one.
    state.relaunch_note = None;
    // D-04: a reviews pass lives exactly as long as its Plan stage.
    state.reviews_pass = false;
    // #389: the mark a human_needed Validate-gate reject's quick pass carries
    // survives its move to Validate (and a resume's), and ends with any entry
    // into Plan or into Code from elsewhere.
    if to == Stage::Plan || (to == Stage::Code && from != Stage::Validate) {
        state.validate_reject_quick_pass = false;
    }
}

/// The stop reason a run records when its Validate passes (D-35).
pub(crate) const FINISHED_STOP_REASON: &str =
    "finished: Validate passed; the worktree and branch are kept";

/// End the run after a passing Validate (CUT-02; D-04, D-05, D-29, D-35).
/// Validate is the last stage, so this is how every run that passes it ends:
/// in auto mode on the pass, in supervise mode when the Validate gate is
/// approved.
///
/// The state is kept, recorded `stopped` and `finished` with
/// [`FINISHED_STOP_REASON`], and the supervisor record and `gate_pending` are
/// cleared, as `transition`'s `--until` halt does, so `doctor` never reads the
/// finished run as a crashed one. The phase leaves the machine-global gate
/// registry. It then has GSD mark the phase complete and commit the files GSD
/// wrote, through
/// [`crate::pipeline_outcomes::record_gsd_phase_complete`] (D-10), which
/// records `gsd_phase_complete` and never fails the finish. Nothing else is
/// touched: no merge, push, tag or branch deletion, so apart from GSD's
/// commit the operator gets the tree as Validate left it.
///
/// It takes a [`FinishPermit`] by value, which only
/// [`crate::pipeline_outcomes::can_finish`] makes (D-45 rule 1), so no run is
/// recorded finished without a fresh `passed` and a Validate pass on HEAD.
///
/// It emits `workflow_finished` with `{"reason":"finished","shipped":false}`,
/// then runs GSD's completion, then fires the notify command once and records
/// `notify_fired`. It does not
/// read `stop_until`: with `--until validate` a passing Validate is a finish,
/// not a halt, because Validate is the last stage.
pub(crate) fn finish_run(
    project_root: &Path,
    state: &mut State,
    permit: FinishPermit,
) -> Result<(), CliError> {
    // D-45 rule 1: the permit is the proof `can_finish` held; it is spent here.
    let _ = permit;
    // Operator decision (2026-11-11): a permitted finish wins over a late
    // stop. A stop taken during the advance that reached this finish (after
    // the Validate gate was approved, or while an auto pass advanced) is not
    // honoured here: the run is recorded finished, so `devflow stop` reports
    // the finish, never a hand-off. A stop that lands
    // where no finish is permitted keeps its handling at the next safe point.
    let _ = close_gate(project_root, state.phase, state.stage);
    // D-07 (#342): a finish wins over a pending pause, clearing it in this commit.
    let mut cleared_pause = false;
    commit(state, |s| {
        cleared_pause = s.pause_requested;
        s.pause_requested = false;
        s.stopped = true;
        s.finished = true;
        s.stop_reason = Some(FINISHED_STOP_REASON.to_string());
        s.gate_pending = false;
        s.code_fix = None;
        s.code_fix_note = None;
        s.code_fix_report = None;
        s.relaunch_note = None;
        s.gap_closure_pass = false;
    })?;
    registry::deregister(project_root, state.phase);
    if cleared_pause {
        events::emit(
            project_root,
            state.phase,
            "pause_cleared",
            serde_json::json!({ "stage": "validate", "reason": "finished" }),
        );
    }
    events::emit(
        project_root,
        state.phase,
        "workflow_finished",
        serde_json::json!({
            "reason": "finished",
            "shipped": false,
            "launch_id": state.launch_id,
        }),
    );
    crate::pipeline_outcomes::record_gsd_phase_complete(project_root, state);
    notify_run_end(
        project_root,
        state,
        Stage::Validate,
        StopKind::Finished,
        &format!(
            "phase {} finished: Validate passed; the worktree and branch are kept{}",
            state.phase,
            finish_pause_note(cleared_pause)
        ),
    );
    println!(
        "phase {} finished — Validate passed; the worktree and branch are kept{}",
        state.phase,
        finish_pause_note(cleared_pause)
    );
    Ok(())
}

/// What the finish line and its notify context add when the finish cleared a
/// pending pause (54.1 D-07): nothing when none was pending.
fn finish_pause_note(pause_cleared: bool) -> &'static str {
    if pause_cleared {
        "; its pending pause was cleared because the run finished"
    } else {
        ""
    }
}

/// Fire the notify command once for a run that has stopped at `stage` as `kind`, then
/// record `notify_fired` naming the stop, beside the `reason` older logs carry (D-06,
/// D-10, D-29). Called after the stop's own record: `workflow_finished`, by each site
/// that emits it, `workflow_aborted`, and a failure stop's commit.
pub(crate) fn notify_run_end(
    project_root: &Path,
    state: &State,
    stage: Stage,
    kind: StopKind,
    context: &str,
) {
    crate::gate_notify::fire(state.phase, stage, context, false, None, &|| false);
    events::emit(
        project_root,
        state.phase,
        "notify_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "unexpected": false,
            "reason": run_end_reason(kind),
            "stop": kind.name(),
        }),
    );
}

/// The `reason` a run end's `notify_fired` has carried since D-06, kept for readers of
/// older logs: an `--until` halt's is `stopped_at`, every other stop's its name.
fn run_end_reason(kind: StopKind) -> &'static str {
    match kind {
        StopKind::UntilCap => "stopped_at",
        other => other.name(),
    }
}

/// Why the pipeline is looping back to Code, recorded on the `loop_back`
/// event so `events.jsonl` distinguishes cases that are indistinguishable
/// from the counters alone (IN-02, 999.78).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoopBackReason {
    /// A Validate failure recorded against an existing commit-count baseline
    /// — the ordinary case.
    ValidateFailure,
    /// A Validate failure recorded while NO commit-count baseline existed for
    /// this phase (IN-02). `last_validate_failure_commit_count`'s `None` means
    /// both "genuine first failure of this phase" and "state written by a
    /// binary predating that field", and nothing in `events.jsonl` told the
    /// two apart — so an operator who upgraded a binary mid-phase got no
    /// signal that the failure budget had widened back to its full width.
    /// This reason is that signal.
    ValidateFailureNoBaseline,
    /// A human answered a gate with a loop-back — an ambiguous Validate
    /// adjudication. Makes no
    /// claim about the commit-count baseline, because none was consulted.
    GateResponse,
}

impl LoopBackReason {
    /// The stable string recorded on the `loop_back` event. Distinct per
    /// variant by construction: an operator greps these, so two variants
    /// sharing a string would silently re-merge the cases IN-02 separated.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            LoopBackReason::ValidateFailure => "validate_failure",
            LoopBackReason::ValidateFailureNoBaseline => "validate_failure_no_commit_baseline",
            LoopBackReason::GateResponse => "gate_response",
        }
    }
}

/// Loop the pipeline back to Code with the given fix prompt (`GapsOnly`,
/// `FullExecute` or `StaleReverify` for a Validate rejection). `note` is the
/// operator's note on the rejected gate that asked for the fix (GATE-01), `None`
/// for an unattended loop-back or an approval: the fix pass carries it to its
/// agent. `reverify_report` is what GSD said when the fix is `StaleReverify`
/// (D-32 part 1); it is ignored for every other fix.
///
/// A pending pause halts the loop-back after its commit (#342, operator OQ1): the
/// run stops at Code with the fix committed and launches nothing, so a resume
/// relaunches the fix pass. It applies to every `reason`: an auto loop-back
/// (`ValidateFailure`, `ValidateFailureNoBaseline`) meets a pause accepted while
/// Validate ran; a gate answer's loop-back (`GateResponse`) meets one only when the
/// request was committed after `open_and_await` committed the answer's
/// `gate_pending = false` and before this commit, since `devflow pause` refuses
/// while `gate_pending` is set. Such a request belongs to the boundary the answer's
/// route crosses: the run halts before launching the answered fix, and resume
/// launches it (operator decision 2026-11-30).
pub(crate) fn loop_back_to_code(
    project_root: &Path,
    state: &mut State,
    fix: FixType,
    note: Option<String>,
    reverify_report: Option<ReverifyReport>,
    reason: LoopBackReason,
    validate_reject_quick_pass: bool,
) -> Result<Option<StageLaunch>, CliError> {
    let from = state.stage;
    let prompt = prepare_loop_back_to_code(
        project_root,
        state,
        fix,
        note,
        reverify_report,
        reason,
        validate_reject_quick_pass,
    )?;
    if pause_fired(state) {
        end_paused_run(project_root, state, from);
        return Ok(None);
    }
    launch_stage(state, Some(prompt), Some(from))
}

/// The state-mutating half of `loop_back_to_code`, split out so it's
/// unit-testable without spawning a real agent process (`launch_stage`
/// invokes the actual configured agent CLI). Cleans up the stale gate for
/// the stage the gate fired on (CR-01), moves `state` to Code, persists it,
/// and returns the fix prompt the caller should launch with. The fix type and
/// its `note` are persisted in one commit (`code_fix`, `code_fix_note`), so a
/// replay of the fix pass renders the same note.
///
/// The same commit reads a pending pause on the on-disk state (#342): when one is
/// set it records the run stopped with [`pause_halt_reason`] of the stage that
/// completed and clears the request, keeping the move to Code and the fix, so
/// [`loop_back_to_code`] launches nothing and a resume relaunches the fix pass (see
/// there for who meets this halt).
///
/// The same commit writes `validate_reject_quick_pass` (#389): `true` only for the
/// quick pass of a reject at a `human_needed` Validate gate, `false` for every other
/// loop-back, so the re-verify route consumes the mark in the commit that persists
/// its move to Code.
pub(crate) fn prepare_loop_back_to_code(
    project_root: &Path,
    state: &mut State,
    fix: FixType,
    note: Option<String>,
    reverify_report: Option<ReverifyReport>,
    reason: LoopBackReason,
    validate_reject_quick_pass: bool,
) -> Result<String, CliError> {
    // Only the re-verify pass quotes GSD, so only it keeps the report.
    let reverify_report = reverify_report.filter(|_| fix == FixType::StaleReverify);
    // Capture the stage the gate actually fired on before it's mutated below,
    // so the close targets the right stage's gate files (see CR-01).
    let gate_stage = state.stage;
    let _ = close_gate(project_root, state.phase, gate_stage);
    #[cfg(test)]
    if LOOP_BACK_FAILS_BEFORE_COMMIT.get() {
        return Err(CliError::Message(
            "test fault: the runner died before the loop-back commit".to_string(),
        ));
    }
    commit(state, |s| {
        s.stage = Stage::Code;
        s.gate_pending = false;
        // D-09: the fix pass this Code entry starts, so a same-stage relaunch
        // (failover, resume, re-drive) replays it rather than plain execute.
        s.code_fix = Some(fix);
        s.code_fix_note = note.clone();
        // D-32 part 1: GSD's words for the re-verify pass, in the same commit.
        s.code_fix_report = reverify_report.clone();
        // #389: armed or consumed in the same commit.
        s.validate_reject_quick_pass = validate_reject_quick_pass;
        // GATE-03: another fix route replaces a gap-closure pass, in the same
        // commit; a gaps-only loop-back continues it.
        if fix != FixType::GapsOnly {
            s.gap_closure_pass = false;
        }
        // U7: this leaves Validate without `transition`, so it clears the
        // relaunch note itself; the prompt below is built with none, so the
        // prompt and the persisted state agree.
        s.relaunch_note = None;
        // #342 (operator OQ1): a pending pause halts here, at Code with the fix
        // kept; with no halt target the resume relaunches Code, not an advance.
        if s.pause_requested {
            s.stopped = true;
            s.stop_reason = Some(pause_halt_reason(gate_stage));
            s.until_halt_target = None;
            s.pause_requested = false;
        }
    })?;
    events::emit(
        project_root,
        state.phase,
        "loop_back",
        serde_json::json!({
            "from": gate_stage.to_string(),
            "consecutive_failures": state.consecutive_failures,
            "phase_validate_failures": state.phase_validate_failures,
            "reason": reason.as_str(),
            "fix": format!("{fix:?}"),
        }),
    );
    if pause_fired(state) {
        println!(
            "pause: phase {phase} paused after {gate_stage} completed (devflow pause); its fix pass runs when `devflow resume --phase {phase}` relaunches Code",
            phase = state.phase
        );
    } else {
        println!(
            "looping back to Code ({} validate failure(s) this phase, {} in the current streak)",
            state.phase_validate_failures, state.consecutive_failures
        );
    }
    Ok(devflow_core::agents::driver_for(state.agent).render_prompt(
        &devflow_core::prompt::StageIntent::Code {
            phase: state.phase,
            fix: Some(fix),
            fix_note: note,
            relaunch_note: None,
            reverify_report,
        },
    ))
}

// A gate wait is a plain call in a normal build. The test build routes it through
// the wrapper below, the only path that can hold the write lock across a wait.
#[cfg(not(test))]
use crate::pipeline_launch::wait_for_gate_response as gate_wait_call;

#[cfg(test)]
thread_local! {
    /// Set on a thread to make [`prepare_loop_back_to_code`] fail after it closes
    /// the gate and before its commit: the runner dying between a route's
    /// selection and the write that persists it (#389, R3-M6). A release build has
    /// no such path.
    pub(crate) static LOOP_BACK_FAILS_BEFORE_COMMIT: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Set on a waiter thread to make its gate wait hold the state write lock
    /// (V-12's control). See [`gate_wait_call`].
    static WAIT_HOLDS_WRITE_LOCK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Told once this thread is at its gate wait, after [`gate_wait_call`] has taken
    /// whatever it holds, so a probe never reads the moment before.
    static WAIT_ENTERED: std::cell::RefCell<Option<std::sync::mpsc::Sender<()>>> =
        const { std::cell::RefCell::new(None) };
}

/// The test build's route to a gate wait, and V-12's control (50.1-10): with
/// [`WAIT_HOLDS_WRITE_LOCK`] set, the wait call runs inside a
/// `workflow::update_state_with` closure, the waiter that holds the lock across
/// its wait. `a_gate_wait_never_holds_the_write_lock` runs the same path both ways,
/// which is what shows its probe can see a held lock. A release build has no such
/// path. Every later rewrite of the wait (50.1-14) keeps this wrapper around its
/// wait call.
///
/// The wait writes no state, so the variant cannot deadlock on its own lock; the
/// commits before and after the wait stay outside it.
#[cfg(test)]
fn gate_wait_call(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &GateId,
    timeout_secs: u64,
) -> Result<GateWaitEnd, CliError> {
    let wait = || {
        WAIT_ENTERED.with_borrow_mut(|entered| {
            if let Some(entered) = entered.take() {
                let _ = entered.send(());
            }
        });
        crate::pipeline_launch::wait_for_gate_response(
            project_root,
            phase,
            stage,
            gate_id,
            timeout_secs,
        )
    };
    if WAIT_HOLDS_WRITE_LOCK.get() {
        return workflow::update_state_with(project_root, phase, |_| {
            Ok::<_, workflow::WorkflowError>((None, wait()))
        })
        .expect("the control's waiter takes the write lock");
    }
    wait()
}

/// V-21's view of one approval's two consumers, shared by the threads that install it.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct ClaimProbe {
    pub(crate) claimed: std::sync::atomic::AtomicUsize,
    pub(crate) already_consumed: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
thread_local! {
    /// Set on a consumer's thread to count its claim, see [`note_claim`].
    pub(crate) static CLAIM_PROBE: std::cell::RefCell<Option<std::sync::Arc<ClaimProbe>>> =
        const { std::cell::RefCell::new(None) };
}

/// Count a consumer's claim outcome and hold it until the other consumer has claimed
/// too, with a bound. Without the hold the winner acts at once and closes the gate, and
/// the loser meets a closed gate rather than the other's claim. Does nothing on a
/// thread with no probe installed.
#[cfg(test)]
fn note_claim(claim: &Result<Claim, devflow_core::gates::GateError>) {
    use std::sync::atomic::Ordering::SeqCst;
    const OTHER_CONSUMER_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);
    let Some(probe) = CLAIM_PROBE.with_borrow(Clone::clone) else {
        return;
    };
    match claim {
        Ok(Claim::Claimed) => probe.claimed.fetch_add(1, SeqCst),
        Ok(Claim::AlreadyConsumed) => probe.already_consumed.fetch_add(1, SeqCst),
        Err(_) => 0,
    };
    let started = std::time::Instant::now();
    while probe.claimed.load(SeqCst) + probe.already_consumed.load(SeqCst) < 2
        && started.elapsed() < OTHER_CONSUMER_WITHIN
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// When the rate-limit gate `gate`'s one automatic relaunch wakes, or `None`
/// when no timer is armed (CUT-03, D-16, D-38, D-45 rule 5). The one arming
/// decision every path takes (a first open, a resume, a takeover): armed only
/// for a gate whose file records [`GateKind::RateLimit`] and a not-before time
/// (the reset plus [`reset_time::RATE_LIMIT_RELAUNCH_MARGIN_SECS`]), and only
/// while the run's [`State::rate_limit_auto_relaunch_used`] is false. The wake
/// is that not-before time whatever the gate's lifetime.
pub(crate) fn rate_limit_timer_deadline(state: &State, gate: &GateFile) -> Option<i64> {
    if state.rate_limit_auto_relaunch_used || gate.gate_kind != Some(GateKind::RateLimit) {
        return None;
    }
    gate.not_before
}

/// When `gate`, opened at `opened_at` (epoch seconds), stops waiting for an
/// answer: `timeout_secs` after it opened, or for a rate-limit gate with a
/// not-before time the later of that and the not-before time
/// ([`reset_time::rate_limit_wait_bound`], D-27.2). Saturates instead of
/// overflowing on an absurd timeout.
pub(crate) fn gate_lifetime_deadline(opened_at: i64, gate: &GateFile, timeout_secs: u64) -> i64 {
    let secs = match (gate.gate_kind, gate.not_before) {
        (Some(GateKind::RateLimit), Some(not_before)) => reset_time::rate_limit_wait_bound(
            opened_at,
            not_before.saturating_sub(reset_time::RATE_LIMIT_RELAUNCH_MARGIN_SECS),
            timeout_secs,
        ),
        _ => timeout_secs,
    };
    opened_at.saturating_add(i64::try_from(secs).unwrap_or(i64::MAX))
}

/// Which of a gate wait's two deadlines is due at a poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DueDeadline {
    /// The armed rate-limit timer's wake: the timer answers the gate.
    Wake,
    /// The gate's lifetime: the wait ends unanswered.
    Lifetime,
}

/// The per-poll choice between a gate wait's armed timer `wake` and its
/// `lifetime` at `now` (D-45 rule 5, U8). The wake is checked first, so at
/// equal deadlines (a reset later than the gate timeout, where the lifetime is
/// the wake) the timer answers rather than the wait timing out. `None` while
/// neither is due.
pub(crate) fn due_gate_deadline(now: i64, wake: Option<i64>, lifetime: i64) -> Option<DueDeadline> {
    if wake.is_some_and(|wake| now >= wake) {
        Some(DueDeadline::Wake)
    } else if now >= lifetime {
        Some(DueDeadline::Lifetime)
    } else {
        None
    }
}

/// How long a wait gives an answer already on the gate to be picked up after
/// the timer wrote it (or found an operator's), when the gate's lifetime has
/// come too.
const ANSWER_PICKUP_SECS: u64 = 10;

/// The current time in epoch seconds, the `now` of a gate wait's polls.
fn epoch_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Wait on the gate `gate_id` with its two deadlines kept apart (D-45 rule 5):
/// the armed rate-limit timer's wake ([`rate_limit_timer_deadline`]) and the
/// gate's lifetime ([`gate_lifetime_deadline`]), chosen per poll by
/// [`due_gate_deadline`]. A gate that is not a rate-limit gate waits exactly as
/// before, for `timeout_secs`. When the wake is due the timer answers once
/// ([`answer_as_rate_limit_timer`]) and the wait goes on, so the answer, the
/// timer's or an operator's, is picked up and claimed like any answer.
fn wait_with_rate_limit_timer(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    gate_id: &GateId,
    timeout_secs: u64,
) -> Result<crate::pipeline_launch::GateWaitEnd, CliError> {
    use crate::pipeline_launch::GateWaitEnd;
    let opened_at = epoch_now();
    let gate = read_gate_file(project_root, state.phase, stage).filter(|gate| {
        gate.gate_id == gate_id.as_str() && gate.gate_kind == Some(GateKind::RateLimit)
    });
    let Some(gate) = gate else {
        return gate_wait_call(project_root, state.phase, stage, gate_id, timeout_secs);
    };
    let mut wake = rate_limit_timer_deadline(state, &gate);
    let lifetime = gate_lifetime_deadline(opened_at, &gate, timeout_secs);
    loop {
        let now = epoch_now();
        match due_gate_deadline(now, wake, lifetime) {
            Some(DueDeadline::Wake) => {
                // Round 3: a stop already requested is seen before the timer answers,
                // so a stopped run keeps its one automatic relaunch.
                if crate::pipeline_launch::stop_requested_at_safe_point() {
                    return Ok(GateWaitEnd::Stopped);
                }
                // Disarmed for the rest of this wait whatever the write did: the
                // timer answers a gate at most once.
                wake = None;
                if answer_as_rate_limit_timer(project_root, state, stage, gate_id)? {
                    // An answer is on the gate now, the timer's or an operator's.
                    // Take it before the lifetime is looked at again: at equal
                    // deadlines (U8) the lifetime is due too, and checking it
                    // first would time the gate out over its own answer.
                    let secs = u64::try_from(lifetime.saturating_sub(now))
                        .unwrap_or(0)
                        .max(ANSWER_PICKUP_SECS);
                    match gate_wait_call(project_root, state.phase, stage, gate_id, secs)? {
                        GateWaitEnd::TimedOut => {}
                        end => return Ok(end),
                    }
                }
                continue;
            }
            Some(DueDeadline::Lifetime) => return Ok(GateWaitEnd::TimedOut),
            None => {}
        }
        let next = wake.map_or(lifetime, |wake| wake.min(lifetime));
        let secs = u64::try_from(next.saturating_sub(now)).unwrap_or(0).max(1);
        match gate_wait_call(project_root, state.phase, stage, gate_id, secs)? {
            GateWaitEnd::TimedOut => {}
            end => return Ok(end),
        }
    }
}

/// The timer's one answer to the rate-limit gate `gate_id` (D-38, D-45 rule
/// 5). The run's [`State::rate_limit_auto_relaunch_used`] is committed first,
/// durably, and only then is the approve written
/// ([`Gates::rate_limit_timer_answer`]), so a crash after the commit leaves no
/// automatic relaunch rather than two: nothing re-arms a timer or re-publishes
/// its answer. When an operator answered first (`AlreadyResponded`) the flag is
/// committed back to false, because the operator's answer does not spend it,
/// and the wait takes that answer. Any other failure keeps the flag spent,
/// since this cannot tell whether an answer was written, and says so.
/// Returns whether an answer is on the gate now (the timer's or the
/// operator's).
fn answer_as_rate_limit_timer(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    gate_id: &GateId,
) -> Result<bool, CliError> {
    commit(state, |s| s.rate_limit_auto_relaunch_used = true)?;
    let written = Gates::rate_limit_timer_answer(project_root, state.phase, stage, gate_id);
    let outcome = match written {
        Ok(_) => {
            println!(
                "phase {}: the rate limit's reset has passed; the timer approved the {stage} \
                 gate, so the stage relaunches once on the same agent",
                state.phase
            );
            "answered"
        }
        Err(gates::GateError::AlreadyResponded { .. }) => {
            commit(state, |s| s.rate_limit_auto_relaunch_used = false)?;
            "operator_answered_first"
        }
        Err(err) => {
            eprintln!(
                "phase {}: the rate-limit timer could not answer the {stage} gate {gate_id}: \
                 {err}; the run's automatic relaunch is spent and the gate waits for an operator",
                state.phase
            );
            "failed"
        }
    };
    events::emit(
        project_root,
        state.phase,
        "rate_limit_timer_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "gate_id": gate_id.as_str(),
            "outcome": outcome,
        }),
    );
    Ok(outcome != "failed")
}

/// Open a gate and block (in the detached monitor) until its answer or the long
/// timeout, consuming the answer through its claim. See [`run_gate_with_timeout`].
pub(crate) fn run_gate(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    kind: impl Into<GateLabel>,
    context: &str,
) -> Result<Answer, CliError> {
    run_gate_with_timeout(
        project_root,
        state,
        stage,
        kind,
        context,
        gate_timeout_secs(),
    )
}

/// [`run_gate`] whose `gate_fired` event carries `event_context` instead of the
/// gate's `context`, for a gate whose context holds text an event must not
/// carry: GSD's message or git's stderr, which can name absolute paths
/// (52-22, Pitfall 11). The gate file and the notify command still get
/// `context`.
pub(crate) fn run_gate_with_event_context(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    kind: impl Into<GateLabel>,
    context: &str,
    event_context: &str,
) -> Result<Answer, CliError> {
    open_and_await(
        project_root,
        state,
        stage,
        kind.into(),
        (context, event_context),
        gate_timeout_secs(),
    )
}

/// `run_gate`'s body, parameterized on the wait's timeout (WR-02, phase 20
/// review) so a caller can pass a bounded timeout instead of
/// [`gate_timeout_secs`]'s multi-day production default.
///
/// The bound protocol (D-04, D-05): a fresh gate id with this waiter registered before
/// the gate file is published, that registration held for the whole wait, a wait for
/// that id's answer with no write lock held, and one first-wins claim before anything
/// acts on the answer.
pub(crate) fn run_gate_with_timeout(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    kind: impl Into<GateLabel>,
    context: &str,
    timeout_secs: u64,
) -> Result<Answer, CliError> {
    open_and_await(
        project_root,
        state,
        stage,
        kind.into(),
        (context, context),
        timeout_secs,
    )
}

/// Notify the operator of an opened gate, the one way every gate does (D-11):
/// emit `gate_fired` carrying the opened gate's `gate_id` (R3-M2), run the notify hook (`notify_cmd` unless
/// `DEVFLOW_GATE_NOTIFY_CMD` overrides it), then emit `notify_fired`. The
/// `notify_fired` names the gate's stop ([`StopKind::of_gate`]). The
/// hook run is bounded by [`gates::NOTIFY_HOOK_TIMEOUT`] and killed as soon as
/// `cancel` answers `true`. Only the runner calls it: the `__ask` server
/// records a question gate's `gate_fired` alone (D-12, #321).
#[allow(clippy::too_many_arguments)]
pub(crate) fn fire_gate_notify_events(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    context: &str,
    event_context: &str,
    kind: GateKind,
    gate_id: &str,
    unexpected: bool,
    notify_cmd: Option<&str>,
    cancel: &dyn Fn() -> bool,
) {
    let stop = StopKind::of_gate(kind);
    events::emit(
        project_root,
        phase,
        "gate_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "unexpected": unexpected,
            "context": event_context,
            "gate_kind": kind,
            "gate_id": gate_id,
        }),
    );
    crate::gate_notify::fire(phase, stage, context, unexpected, notify_cmd, cancel);
    events::emit(
        project_root,
        phase,
        "notify_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "unexpected": unexpected,
            "stop": stop.name(),
        }),
    );
}

/// How often [`QuestionNotifyWatch`] looks for its stage's open question gate.
pub(crate) const QUESTION_NOTIFY_POLL: Duration = Duration::from_millis(500);

/// How often a [`QuestionNotifyWatch`] looks at its stop flag while it sleeps, so a
/// drop is prompt.
const QUESTION_NOTIFY_STOP_CHECK: Duration = Duration::from_millis(25);

/// Runs the notify hook once for each question gate an agent opens at the runner's
/// stage (D-10, D-12). The `__ask` server records the gate's `gate_fired` and runs no
/// hook, and its environment carries no notify command (WR-07), so the runner, whose
/// environment does, looks for the gate every [`QUESTION_NOTIFY_POLL`] while its stage
/// runs. A question gate opened and closed between two looks is not notified: the stop
/// no longer exists (D-10's one exception, operator decision 5 of round 2). Dropping
/// the watch stops it, cancelling a hook still running.
pub(crate) struct QuestionNotifyWatch {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(test)]
    polls: Arc<std::sync::atomic::AtomicUsize>,
}

impl QuestionNotifyWatch {
    /// Start watching `stage`'s question gate, or `None` when this process runs no
    /// notify command (not armed, or the variable unset or empty), so no thread runs
    /// for nothing. A thread that
    /// cannot be started is said on stderr and watches nothing.
    pub(crate) fn engage(project_root: &Path, phase: PhaseId, stage: Stage) -> Option<Self> {
        if !crate::gate_notify::command_configured() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let root = project_root.to_path_buf();
        let (thread_stop, thread_polls) = (Arc::clone(&stop), Arc::clone(&polls));
        let spawned = std::thread::Builder::new()
            .name("question-notify".to_string())
            .spawn(move || watch_question_gates(&root, phase, stage, &thread_stop, &thread_polls));
        match spawned {
            Ok(thread) => Some(Self {
                stop,
                thread: Some(thread),
                #[cfg(test)]
                polls,
            }),
            Err(err) => {
                eprintln!(
                    "warning: phase {phase}: the question notify watch could not start: {err}; \
                     a question gate at {stage} runs no notify hook"
                );
                None
            }
        }
    }

    /// How many looks the watch has finished.
    #[cfg(test)]
    fn polls(&self) -> usize {
        self.polls.load(Ordering::SeqCst)
    }
}

impl Drop for QuestionNotifyWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the question notify watch panicked");
        }
    }
}

/// The body of a [`QuestionNotifyWatch`]'s thread: one hook run per question gate id,
/// until `stop` is set. `polls` counts the finished looks.
fn watch_question_gates(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    stop: &AtomicBool,
    polls: &std::sync::atomic::AtomicUsize,
) {
    let mut notified: Option<String> = None;
    while !stop.load(Ordering::SeqCst) {
        if let Some((gate_id, spec)) = open_question(root, phase, stage)
            && notified.as_deref() != Some(gate_id.as_str())
        {
            notify_question_gate(root, phase, stage, &gate_id, &spec, stop);
            notified = Some(gate_id);
        }
        polls.fetch_add(1, Ordering::SeqCst);
        let slept = std::time::Instant::now();
        while slept.elapsed() < QUESTION_NOTIFY_POLL && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(QUESTION_NOTIFY_STOP_CHECK);
        }
    }
}

/// The id and question of `stage`'s gate file, read in one read, or `None` when there
/// is no gate or it carries no question.
fn open_question(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
) -> Option<(String, devflow_core::question::QuestionSpec)> {
    let text = std::fs::read_to_string(Gates::gate_path(root, phase, stage)).ok()?;
    let mut gate: serde_json::Value = serde_json::from_str(&text).ok()?;
    let gate_id = gate.get("gate_id")?.as_str()?.to_string();
    let spec = serde_json::from_value(gate.get_mut("question")?.take()).ok()?;
    Some((gate_id, spec))
}

/// Run the hook for the question gate `gate_id`, cancelled once the watch stops or the
/// gate has closed, then record `notify_fired` with stop `question_open`. The context
/// is the question as [`devflow_core::question::render_question_context`] renders it,
/// passed in the hook's environment, never in its command.
fn notify_question_gate(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &str,
    spec: &devflow_core::question::QuestionSpec,
    stop: &AtomicBool,
) {
    let context = devflow_core::question::render_question_context(spec);
    let cancel = || {
        stop.load(Ordering::SeqCst)
            || !read_gate_file(root, phase, stage).is_some_and(|gate| gate.gate_id == gate_id)
    };
    crate::gate_notify::fire(phase, stage, &context, false, None, &cancel);
    events::emit(
        root,
        phase,
        "notify_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "unexpected": false,
            "stop": StopKind::QuestionOpen.name(),
            "gate_id": gate_id,
        }),
    );
}

/// The body [`run_gate_with_timeout`] and [`run_gate_with_event_context`] share.
/// `contexts` is the gate's context and the one its `gate_fired` event carries.
/// The gate's `label` is required, so no gate opens without a kind (D-39), and
/// it is written by the same atomic write as the rest of the gate file (52-22).
///
/// R10 (52-29): every answer is screened at its pickup, before the claim, the
/// `gate_pending` write and `gate_resolved`, from the gate file and the answer
/// alone ([`crate::pipeline_outcomes::screen_answer`], no GSD read). A refused
/// answer is never claimed: the gate is reopened never-silently with the label
/// this supervisor opened it with (C11), which sets the refused answer aside,
/// `gate_answer_refused` is emitted, and the wait starts again on the reopened
/// gate. Every other answer is claimed and routed, and `gate_resolved` names
/// the route.
fn open_and_await(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    label: GateLabel,
    contexts: (&str, &str),
    timeout_secs: u64,
) -> Result<Answer, CliError> {
    let (question, question_event) = contexts;
    let mut context = question.to_string();
    let mut event_context = question_event.to_string();
    // Operator OQ2 (#342): opening a gate clears a pending pause in the commit that
    // sets `gate_pending`; `devflow pause` is then refused at this gate. This is the
    // only production writer of `gate_pending = true`, so every gate but a question
    // gate (the `__ask` server opens those) passes here.
    let mut cleared_pause = false;
    commit(state, |s| {
        cleared_pause = s.pause_requested;
        s.gate_pending = true;
        s.pause_requested = false;
    })?;
    if cleared_pause {
        // The clear is durable now, so it is recorded whether or not the gate publishes.
        events::emit(
            project_root,
            state.phase,
            "pause_cleared",
            serde_json::json!({ "stage": stage.to_string(), "reason": "gate" }),
        );
    }
    let mut announce_cleared_pause = cleared_pause;
    loop {
        // A crash inside this call before the publish leaves `gate_pending` with no
        // gate file, which `doctor`'s `check_gate_pending_without_gate` reports.
        let (opened, registration) =
            Gates::open_registered(project_root, state.phase, stage, label, &context)?;
        if announce_cleared_pause {
            // Only once the gate is published, so a gate that never opened is never
            // announced.
            println!(
                "pause: the pending pause of phase {} was cleared: the run waits at its {stage} gate",
                state.phase
            );
            announce_cleared_pause = false;
        }
        let gate_id = &opened.gate_id;
        println!(
            "gate written: .devflow/gates/{}-{stage}.json — awaiting response",
            state.phase.padded()
        );
        // A gate is "unexpected" when the active mode would not normally fire
        // one for this stage (e.g. a Define/Plan/Code failure in Auto mode) —
        // WR-11's never-silent path gates unconditionally, independent of mode.
        let unexpected = !state.mode.should_gate(
            stage,
            state.consecutive_failures,
            state.phase_validate_failures,
        );
        if unexpected {
            info!(
                "never-silent gate: {stage} failed in {:?} mode — surfacing an unattended gate this mode would not normally fire",
                state.mode
            );
        }
        let runner_stop = crate::pipeline_launch::with_stop_token(StopToken::clone);
        fire_gate_notify_events(
            project_root,
            state.phase,
            stage,
            &context,
            &event_context,
            label.kind,
            gate_id.as_str(),
            unexpected,
            None,
            // R2-C2: a stop cuts the hook off within one hook poll, so the gate wait's
            // stop arm below records the stop before the unit's stop timeout.
            &|| runner_stop.as_ref().is_some_and(StopToken::stop_requested),
        );
        let wait_end =
            match wait_with_rate_limit_timer(project_root, state, stage, gate_id, timeout_secs) {
                Ok(end) => end,
                Err(err) => {
                    registration.finish();
                    return Err(err);
                }
            };
        match wait_end {
            GateWaitEnd::Answered(response) => {
                // R10: the gate file as it is on disk names the answer's family.
                let gate_file = read_gate_file(project_root, state.phase, stage);
                let recorded_kind = gate_file.as_ref().and_then(|gate| gate.gate_kind);
                if let Err(refusal) =
                    crate::pipeline_outcomes::screen_answer(recorded_kind, &response)
                {
                    registration.finish();
                    events::emit(
                        project_root,
                        state.phase,
                        "gate_answer_refused",
                        serde_json::json!({
                            "stage": stage.to_string(),
                            "gate_id": gate_id.as_str(),
                            "gate_kind": recorded_kind,
                            "answer": refusal.answer,
                        }),
                    );
                    eprintln!(
                        "phase {}: the {} on the {stage} gate was refused: {}",
                        state.phase, refusal.answer, refusal.why
                    );
                    context = refused_answer_context(&refusal, question);
                    event_context = refused_answer_context(&refusal, question_event);
                    continue;
                }
                // #484: the answer's decision (a sign-off) is read before the
                // answer is claimed or an abort recorded, so a read failure
                // consumes nothing and leaves the gate pending, never a silent reject.
                let decision =
                    match Gates::read_gate_decision(project_root, state.phase, stage, gate_id) {
                        Ok(decision) => decision,
                        Err(error) => {
                            registration.finish();
                            return Err(CliError::Message(format!(
                                "phase {}: the decision of the answer to {stage} gate {gate_id} \
                                 could not be read, so nothing was consumed: {error}",
                                state.phase
                            )));
                        }
                    };
                // 54.3 M2, R2-M4: an abort is recorded before its answer is claimed; one
                // that cannot be recorded consumes nothing, as the R-08 branch below.
                if let GateAction::Abort(reason) =
                    GateAction::from_gate_answer(recorded_kind.or(Some(label.kind)), &response)
                    && let Err(err) = record_abort_started(project_root, state, stage, &reason)
                {
                    registration.finish();
                    return Err(CliError::AbortNotRecorded(format!(
                        "phase {phase}: the abort answered at {stage} gate {gate_id} could not be \
                         recorded in the event log ({log}): {err}, so nothing was consumed; run \
                         `devflow resume --phase {phase}` to rerun the stage, and answer its gate \
                         with `devflow gate abort` again",
                        phase = state.phase,
                        log = events::events_path(project_root).display(),
                    )));
                }
                let claim = Gates::claim(project_root, state.phase, stage, gate_id);
                #[cfg(test)]
                note_claim(&claim);
                match claim {
                    Ok(Claim::Claimed) => {}
                    Ok(Claim::AlreadyConsumed) => {
                        registration.finish();
                        return Err(CliError::Message(format!(
                            "phase {}: the answer to {stage} gate {gate_id} was already consumed: \
                             another consumer acted on it, so this wait did nothing",
                            state.phase
                        )));
                    }
                    // R-08: the gate closed or was replaced after the answer was read, or
                    // its lock was held too long. Nothing here records a decision.
                    Err(err) => {
                        registration.finish();
                        return Err(CliError::Message(format!(
                            "phase {}: the answer to {stage} gate {gate_id} could not be claimed, \
                             so nothing was consumed: {err}",
                            state.phase
                        )));
                    }
                }
                registration.finish();
                #[cfg(test)]
                crate::pipeline_launch::test_hold("after_claim");
                // D-08: whatever changed on disk during the wait (a `stop`, an
                // edited notify command) is kept, because this
                // write re-reads the state and sets only this field.
                commit(state, |s| s.gate_pending = false)?;
                // D-45 rule 2: the answer is routed here, after its claim, so
                // `gate_resolved` names the route it runs and the evidence a
                // verification approve was routed on. The screen passed, so the
                // file names a kind.
                let gate_file = gate_file.unwrap_or_else(|| GateFile {
                    phase: state.phase,
                    stage,
                    context: context.clone(),
                    timestamp: String::new(),
                    gate_id: gate_id.to_string(),
                    gate_kind: Some(label.kind),
                    gsd_status: label.gsd_status,
                    not_before: label.not_before,
                });
                // The rate-limit gate's own mapping (52-31): its approve or reject
                // is a relaunch, which `gate_resolved` names as one.
                let action = GateAction::from_gate_answer(gate_file.gate_kind, &response);
                let answer = crate::pipeline_outcomes::route_answer(
                    project_root,
                    state,
                    &gate_file,
                    &response,
                    decision,
                );
                let mut resolved = serde_json::json!({
                    "stage": stage.to_string(),
                    "gate_id": gate_id.as_str(),
                    "gate_kind": gate_file.gate_kind,
                    "approved": response.approved,
                    "action": match &action {
                        GateAction::Advance => "advance",
                        GateAction::LoopBack { .. } => "loop_back",
                        GateAction::Relaunch { .. } => "relaunch",
                        GateAction::Abort(_) => "abort",
                    },
                    "responded_by": response.responded_by,
                });
                if let (Some(resolved), serde_json::Value::Object(route)) =
                    (resolved.as_object_mut(), answer.resolved_fields())
                {
                    resolved.extend(route);
                }
                events::emit(project_root, state.phase, "gate_resolved", resolved);
                // `gate_pending` reads false here, and the caller has not applied the action.
                #[cfg(test)]
                crate::pipeline_launch::test_hold("after_commit");
                return Ok(answer);
            }
            GateWaitEnd::Stopped => {
                // Safe point 4 (50-13, R-2): the supervisor running this advance
                // was stopped during the wait. The gate has no waiter any more, so
                // it is closed (an unconsumed answer is set aside, nothing outlives
                // the run in its slot), the stop is recorded, and an error unwinds
                // every caller through `?`, which releases a foreground process's holder.
                // Deliberately not `GateAction::Abort`: `abort()` deletes the state
                // file, and a stopped run keeps its state for `devflow resume`.
                let _ = close_gate(project_root, state.phase, stage);
                registration.finish();
                crate::pipeline_launch::record_advance_stop(state, 4)?;
                return Err(CliError::Message(format!(
                    "the gate wait for stage {stage} ended: {}",
                    crate::pipeline_launch::ADVANCE_STOP_REASON
                )));
            }
            GateWaitEnd::TimedOut => {
                registration.finish();
                events::emit(
                    project_root,
                    state.phase,
                    "gate_timeout",
                    serde_json::json!({ "stage": stage.to_string() }),
                );
                return Err(CliError::Message(format!(
                    "gate for stage {stage} timed out awaiting a response"
                )));
            }
        }
    }
}

/// The gate file of `phase`'s `stage` gate as it is on disk, or `None` when it
/// cannot be read or parsed. A file with no kind parses with `gate_kind: None`.
pub(crate) fn read_gate_file(
    project_root: &Path,
    phase: devflow_core::phase_id::PhaseId,
    stage: Stage,
) -> Option<GateFile> {
    let text = std::fs::read_to_string(Gates::gate_path(project_root, phase, stage)).ok()?;
    parse_gate_file(&text)
}

/// `text` as a gate file, or `None` when it does not parse.
pub(crate) fn parse_gate_file(text: &str) -> Option<GateFile> {
    serde_json::from_str(text).ok()
}

/// The context of a gate reopened after `refusal` (R10, never silent): what
/// was refused and why, the answers that apply, then the gate's question.
fn refused_answer_context(refusal: &crate::pipeline_outcomes::Refusal, question: &str) -> String {
    format!(
        "[never-silent] The {} was refused and nothing ran: {}. The answers that apply here: \
         {}. The gate asked: {question}",
        refusal.answer, refusal.why, refusal.applies
    )
}

/// Append `abort_started` for an abort of `state`'s launch at `stage`, failing closed: the
/// record of the abort is written before anything it destroys (#376, 54.3 M2).
fn record_abort_started(
    project_root: &Path,
    state: &State,
    stage: Stage,
    reason: &str,
) -> std::io::Result<()> {
    events::try_emit(
        project_root,
        state.phase,
        "abort_started",
        serde_json::json!({
            "reason": truncate_reason(reason),
            "stage": stage.to_string(),
            "launch_id": state.launch_id,
        }),
    )
}

/// Abort the workflow with a reason, clearing state: recorded first with
/// `abort_started`, and refused with nothing closed or cleared when that record cannot be
/// appended (54.3 R3-C4). For the aborts no gate answered: the infra and preflight
/// ceilings and a consumed abort request.
pub(crate) fn abort(project_root: &Path, state: &State, reason: &str) -> Result<(), CliError> {
    if let Err(err) = record_abort_started(project_root, state, state.stage, reason) {
        return Err(CliError::AbortNotRecorded(format!(
            "phase {phase}: the abort ({reason}) could not be recorded in the event log ({log}): \
             {err}; the run is left as it was, with nothing closed or cleared",
            phase = state.phase,
            reason = truncate_reason(reason),
            log = events::events_path(project_root).display(),
        )));
    }
    abort_recorded(project_root, state, reason)
}

/// [`abort`] for an abort answered at a gate, whose `abort_started` the gate wait wrote
/// before it claimed the answer, so one abort writes one record.
pub(crate) fn abort_recorded(
    project_root: &Path,
    state: &State,
    reason: &str,
) -> Result<(), CliError> {
    // See CR-01: an answer for this phase+stage must not outlive the run. An unused
    // one is set aside, never deleted. Each failure is an event too.
    if let Err(err) = close_gate(project_root, state.phase, state.stage) {
        eprintln!(
            "warning: phase {} abort could not close its {} gate: {err}",
            state.phase, state.stage
        );
        events::emit(
            project_root,
            state.phase,
            "abort_gate_not_closed",
            serde_json::json!({ "stage": state.stage.to_string(), "error": err.to_string() }),
        );
    }
    if let Err(err) = devflow_core::workflow::clear_state(project_root, state.phase) {
        events::emit(
            project_root,
            state.phase,
            "abort_state_not_cleared",
            serde_json::json!({ "error": err.to_string() }),
        );
        return Err(CliError::Message(format!(
            "phase {} abort could not remove its state, so the run is not reported finished: {err}",
            state.phase
        )));
    }
    println!("workflow aborted for phase {}: {reason}", state.phase);
    // 23b: an abort also ends the workflow — deregister the same as the
    // success path so an aborted phase does not linger in the registry.
    registry::deregister(project_root, state.phase);
    events::emit(
        project_root,
        state.phase,
        "workflow_aborted",
        serde_json::json!({
            "reason": truncate_reason(reason),
            "launch_id": state.launch_id,
        }),
    );
    // D-10: both abort variants end here, so an abort notifies once.
    notify_run_end(
        project_root,
        state,
        state.stage,
        StopKind::Aborted,
        &format!(
            "phase {} aborted: {}",
            state.phase,
            gates::render_gate_context(reason, gates::GATE_CONTEXT_DISPLAY_CHARS)
        ),
    );
    Ok(())
}

/// Print the full pipeline that a `start` would run, without launching anything.
pub(crate) fn print_dry_run(state: &State) {
    println!(
        "dry run — phase {} | agent {} | mode {}",
        state.phase, state.agent, state.mode
    );
    println!("\nstage pipeline:");
    let mut stage = Some(Stage::Plan);
    while let Some(s) = stage {
        let mut command = s.gsd_command().replace("{N}", &state.phase.to_string());
        // D-04 (#250): a reviews pass runs Plan as `/gsd-plan-phase N --reviews`.
        if s == Stage::Plan && state.reviews_pass {
            command.push_str(" --reviews");
        }
        // F-7: these are PREDICTION probes, not live reads. Every one passes
        // literals rather than `state.consecutive_failures` /
        // `state.phase_validate_failures` on purpose — the preview answers
        // "what will this pipeline do", not "where is this run right now",
        // and a dry run is printed before a run has any position to report.
        // Widening `should_gate` forces these open; closing them with a
        // placeholder would leave `--dry-run` silently no longer predicting
        // the per-phase ceiling gate, which is the operator's only advance
        // account of where a run will stop.
        let unconditional = state.mode.should_gate(s, 0, 0);
        let gate = if unconditional {
            " [GATE]".to_string()
        } else if state.mode.should_gate(s, mode::MAX_CONSECUTIVE_FAILURES, 0) {
            format!(
                " [GATE after {} consecutive failures]",
                mode::MAX_CONSECUTIVE_FAILURES
            )
        } else {
            String::new()
        };
        // The per-phase ceiling probe is a SEPARATE clause, not a third `else
        // if`. As an `else if` after the streak probe it is unreachable for
        // Validate in both modes — Auto's streak probe already returns true
        // and Supervise's unconditional probe already returns true — so the
        // preview would silently never name the new gate, which is precisely
        // the T-35-20c harm F-7 exists to prevent. Measured before the fix:
        // `devflow start --phase 7 --mode auto --dry-run` printed only
        // `[GATE after 3 consecutive failures]` on the Validate line.
        //
        // `!unconditional` suppresses it where it would be noise rather than
        // information: Supervise-mode Validate gates regardless of any
        // failure count, so naming a failure ceiling there tells the operator
        // nothing about where this run will stop.
        let phase_gate = if !unconditional
            && state
                .mode
                .should_gate(s, 0, mode::MAX_PHASE_VALIDATE_FAILURES)
        {
            format!(
                " [GATE at {} validate failures for this phase]",
                mode::MAX_PHASE_VALIDATE_FAILURES
            )
        } else {
            String::new()
        };
        // WR-01 (phase 20 review): annotate the stage matching `--until` so
        // the dry-run preview reflects that a real invocation would halt
        // here instead of always showing the full pipeline.
        let stop_marker = if state.stop_until == Some(s) {
            " [STOPS HERE — --until]"
        } else {
            ""
        };
        println!("  {s:<9} {command}{gate}{phase_gate}{stop_marker}");
        stage = s.next();
    }
    if let Some(until) = state.stop_until {
        println!("\nnote: --until {until} — this run will halt after {until} completes");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline_outcomes::{
        ValidateOutcome, handle_infra_outcome, handle_validate_outcome,
    };
    use crate::test_support::*;
    use devflow_core::gates::GateKind;
    use devflow_core::gates::GateResponse;
    use devflow_core::mode::Mode;
    use devflow_core::state::AgentKind;
    use devflow_core::test_support::{answer_open_gate, gate_answer_files, preanswer_gate};

    macro_rules! enter_path_isolated_child {
        ($name:expr, $path_dir:expr) => {
            if !devflow_core::test_support::in_child_test($name) {
                let path_dir = $path_dir;
                let output =
                    crate::test_support::run_hermetic_test_in_child($name, path_dir.path(), &[]);
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, $name,
                );
                return;
            }
        };
    }

    /// 23-06 Task 1's named blocker regression guard (BLOCKER 1,
    /// cross-AI-review-caught): a phase halted cleanly by `devflow start
    /// --until <stage>` runs `transition`'s `stop_until` clean-stop branch,
    /// which emits `workflow_finished` with a `"stopped_at"` reason and
    /// returns before any hook, stage assignment, or `launch_stage` call —
    /// `workflow_shipped` must never be emitted on this path, while the
    /// `workflow_finished` it does emit carries the `stopped_at` reason.
    #[test]
    fn until_stop_never_emits_workflow_shipped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(24);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        workflow::save_state(&state).unwrap();

        transition(root, &mut state, Stage::Code).unwrap();

        assert!(
            !devflow_core::events::has_event_for_phase(root, phase, "workflow_shipped"),
            "the --until clean-stop branch must never emit workflow_shipped"
        );
        let finished =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "workflow_finished")
                .expect("the --until clean stop emits workflow_finished");
        assert_eq!(finished["reason"], "stopped_at", "{finished}");
    }

    /// D-04 (#250): entering another stage spends the reviews pass, so a later Plan (a
    /// gap-closure pass) is never rendered as one.
    #[test]
    fn entering_another_stage_ends_the_reviews_pass() {
        let mut state = State::new(
            PhaseId::new(5312),
            AgentKind::Claude,
            Mode::Supervise,
            std::path::PathBuf::from("/nonexistent"),
        );
        state.stage = Stage::Plan;
        state.reviews_pass = true;

        enter_stage(&mut state, Stage::Plan, Stage::Code);

        assert!(
            !state.reviews_pass,
            "entering Code left the reviews pass set"
        );
    }

    /// D-04 (#250): the `--until plan` halt after a reviews pass returns before
    /// `enter_stage`, so it spends the reviews pass itself; a halted run carries no
    /// spent flag.
    #[test]
    fn an_until_plan_halt_after_a_reviews_pass_ends_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(5313);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        state.reviews_pass = true;
        workflow::save_state(&state).unwrap();

        transition(root, &mut state, Stage::Code).unwrap();

        let state = workflow::load_state(root, phase).unwrap();
        assert!(
            state.stopped && state.stop_reason == Some(until_halt_reason(Stage::Plan)),
            "premise: the transition halts at the --until cap: {state:?}"
        );
        assert!(
            !state.reviews_pass,
            "the --until plan halt left the reviews pass set: {state:?}"
        );
    }

    /// #389: a Validate-gate reject's mark lives through its move to Validate and
    /// ends with any entry into Plan, or into Code from a stage other than Validate.
    #[test]
    fn entering_plan_or_code_from_elsewhere_clears_the_mark() {
        for (from, to, kept) in [
            (Stage::Validate, Stage::Plan, false),
            (Stage::Plan, Stage::Code, false),
            (Stage::Validate, Stage::Code, true),
            (Stage::Code, Stage::Validate, true),
        ] {
            let mut state = State::new(
                PhaseId::new(5496),
                AgentKind::Claude,
                Mode::Supervise,
                std::path::PathBuf::from("/nonexistent"),
            );
            state.stage = from;
            state.validate_reject_quick_pass = true;

            enter_stage(&mut state, from, to);

            assert_eq!(
                state.validate_reject_quick_pass, kept,
                "{from} -> {to}: the mark is kept only into Validate, or into Code from Validate"
            );
        }
    }

    /// #389: a pause halt at the move to Validate keeps the mark, and so does the
    /// resume's entry into Validate.
    #[test]
    fn a_halt_and_resume_into_validate_keep_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(5497);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.pause_requested = true;
        state.validate_reject_quick_pass = true;
        workflow::save_state(&state).unwrap();

        transition(root, &mut state, Stage::Validate).unwrap();

        let mut state = workflow::load_state(root, phase).unwrap();
        assert!(
            pause_fired(&state) && state.stage == Stage::Code,
            "premise: the move to Validate halts on the pause: {state:?}"
        );
        assert!(
            state.validate_reject_quick_pass,
            "the halt lost the mark: {state:?}"
        );
        let (from, to) = crate::pipeline_launch::resume_advance(&state, false)
            .expect("premise: the resume advances past the pause halt");
        enter_stage(&mut state, from, to);
        assert_eq!(state.stage, Stage::Validate, "premise: {state:?}");
        assert!(
            state.validate_reject_quick_pass,
            "the resume's entry into Validate lost the mark: {state:?}"
        );
    }

    /// An operator's abort answer, as the gate tests write one.
    fn abort_answer(note: &str) -> GateResponse {
        GateResponse {
            approved: false,
            abort: true,
            note: Some(note.to_string()),
            responded_by: Some("test".to_string()),
        }
    }

    /// A Supervise Code state of `phase` carrying launch id `launch`, saved.
    fn saved_launch(root: &Path, phase: PhaseId, launch: &str) -> State {
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.launch_id = Some(launch.to_string());
        workflow::save_state(&state).unwrap();
        state
    }

    /// 54.3 M2, R2-M4: an abort answer is recorded before it is claimed, and the abort
    /// that consumes it adds `workflow_aborted` after that one record.
    #[test]
    fn an_abort_answer_is_recorded_before_its_claim() {
        use std::sync::atomic::Ordering::SeqCst;
        const CLAIM_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let phase = PhaseId::new(5440);
        let state = saved_launch(&root, phase, "00000000000000f1");
        preanswer_gate(
            &root,
            phase,
            Stage::Code,
            &abort_answer("operator ended it"),
        );
        let probe = std::sync::Arc::new(ClaimProbe::default());
        let (gate_probe, gate_root) = (probe.clone(), root.clone());
        let gate = std::thread::spawn(move || {
            CLAIM_PROBE.set(Some(gate_probe));
            let mut state = state;
            let answer = run_gate(
                &gate_root,
                &mut state,
                Stage::Code,
                GateKind::StageFailure,
                "c",
            );
            (answer, state)
        });
        let started = std::time::Instant::now();
        while probe.claimed.load(SeqCst) == 0 && started.elapsed() < CLAIM_WITHIN {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let at_claim = events_named(&root, "abort_started");
        probe.already_consumed.fetch_add(1, SeqCst);
        let (answer, mut state) = gate.join().unwrap();
        assert_eq!(
            probe.claimed.load(SeqCst),
            1,
            "the abort answer was claimed"
        );
        assert_eq!(
            at_claim.len(),
            1,
            "no abort_started at the claim: {at_claim:?}"
        );
        assert_eq!(
            at_claim[0]["launch_id"], "00000000000000f1",
            "{}",
            at_claim[0]
        );
        assert_eq!(at_claim[0]["stage"], "code", "{}", at_claim[0]);
        assert!(
            at_claim[0]["reason"]
                .as_str()
                .is_some_and(|r| r.contains("operator ended it")),
            "{}",
            at_claim[0]
        );
        let answer = answer.expect("the abort answer is routed");
        crate::pipeline_outcomes::dispatch_answer(&root, &mut state, Stage::Code, answer, false)
            .unwrap();
        let names: Vec<String> = std::fs::read_to_string(devflow_core::events::events_path(&root))
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|event| event["event"].as_str().map(str::to_string))
            .filter(|name| name == "abort_started" || name == "workflow_aborted")
            .collect();
        assert_eq!(
            names,
            ["abort_started", "workflow_aborted"],
            "one abort, one record each"
        );
        let aborted = events_named(&root, "workflow_aborted");
        assert_eq!(
            aborted[0]["launch_id"], "00000000000000f1",
            "{}",
            aborted[0]
        );
    }

    /// 54.3 R2-M4: an abort answer whose record cannot be appended consumes nothing: the
    /// answer stays unclaimed in its slot, the gate stays open and the state still waits at
    /// it, and the error names the event log and the resume that reruns the stage.
    #[test]
    fn an_abort_answer_whose_record_cannot_be_appended_consumes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5441);
        let mut state = saved_launch(root, phase, "00000000000000f2");
        std::fs::create_dir_all(devflow_core::events::events_path(root)).unwrap();
        preanswer_gate(root, phase, Stage::Code, &abort_answer("operator ended it"));

        let err = run_gate(root, &mut state, Stage::Code, GateKind::StageFailure, "c")
            .expect_err("an abort it could not record is not consumed");

        assert!(matches!(err, CliError::AbortNotRecorded(_)), "{err:?}");
        let text = err.to_string();
        assert!(text.contains("event log"), "{text}");
        assert!(text.contains("nothing was consumed"), "{text}");
        assert!(
            text.contains(&format!("devflow resume --phase {phase}")),
            "{text}"
        );
        let gate_id = read_gate_file(root, phase, Stage::Code)
            .expect("the gate is still open")
            .gate_id;
        let gate_id = devflow_core::gates::GateId::parse(&gate_id).unwrap();
        assert!(
            matches!(
                Gates::read_answer(root, phase, Stage::Code, &gate_id),
                devflow_core::gates::AnswerRead::Bound(_)
            ),
            "the abort answer is still in its slot"
        );
        assert!(
            !Gates::claim_path(root, phase, Stage::Code, &gate_id).exists(),
            "the answer was not claimed"
        );
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert!(on_disk.gate_pending, "the state still waits at the gate");
        assert_eq!(on_disk.stage, Stage::Code);
    }

    /// #484: an answer whose decision this build cannot read (a value from a
    /// newer build) consumes nothing: the answer stays unclaimed in its slot
    /// and the state still waits at the gate.
    #[test]
    fn an_answer_whose_decision_cannot_be_read_consumes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5443);
        let mut state = saved_launch(root, phase, "00000000000000f4");
        preanswer_gate(root, phase, Stage::Code, &abort_answer("placeholder"));
        std::fs::write(
            Gates::preanswer_path(root, phase, Stage::Code),
            r#"{"approved":false,"abort":false,"note":"n","responded_by":"test","decision":"from_a_newer_build"}"#,
        )
        .unwrap();

        let err = run_gate(root, &mut state, Stage::Code, GateKind::StageFailure, "c")
            .expect_err("an answer whose decision cannot be read is not routed");

        let text = err.to_string();
        assert!(text.contains("could not be read"), "{text}");
        let gate_id = read_gate_file(root, phase, Stage::Code)
            .expect("the gate is still open")
            .gate_id;
        let gate_id = devflow_core::gates::GateId::parse(&gate_id).unwrap();
        assert!(
            !Gates::claim_path(root, phase, Stage::Code, &gate_id).exists(),
            "the answer was not claimed"
        );
        assert!(
            workflow::load_state(root, phase).unwrap().gate_pending,
            "the state still waits at the gate"
        );
    }

    /// 54.3 M2: an abort outside a gate (the infra and preflight ceilings, an abort
    /// request) records itself first, so a clear that fails leaves its record.
    #[test]
    fn an_abort_outside_a_gate_records_itself_before_it_clears_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5442);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.launch_id = Some("00000000000000f3".to_string());
        std::fs::create_dir_all(workflow::state_path(root, phase).join("blocked")).unwrap();

        abort(root, &state, "the ceiling").expect_err("the state is still there");

        let started = events_named(root, "abort_started");
        assert_eq!(started.len(), 1, "{started:?}");
        assert_eq!(
            started[0]["launch_id"], "00000000000000f3",
            "{}",
            started[0]
        );
        assert_eq!(started[0]["reason"], "the ceiling", "{}", started[0]);
        assert_eq!(events_named(root, "workflow_aborted").len(), 0);
    }

    /// 54.3 R3-C4: an abort outside a gate whose record cannot be appended closes and
    /// clears nothing.
    #[test]
    fn an_abort_outside_a_gate_whose_record_cannot_be_appended_leaves_the_run_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5443);
        let state = saved_launch(root, phase, "00000000000000f4");
        Gates::open_gate(root, phase, Stage::Code, GateKind::StageFailure, "g").unwrap();
        std::fs::create_dir_all(devflow_core::events::events_path(root)).unwrap();
        let state_bytes = std::fs::read(workflow::state_path(root, phase)).unwrap();
        let gate_bytes = std::fs::read(Gates::gate_path(root, phase, Stage::Code)).unwrap();

        let err = abort(root, &state, "the ceiling").expect_err("an unrecorded abort is refused");

        assert!(matches!(err, CliError::AbortNotRecorded(_)), "{err:?}");
        assert!(err.to_string().contains("could not be recorded"), "{err}");
        assert_eq!(
            std::fs::read(workflow::state_path(root, phase)).unwrap(),
            state_bytes,
            "the state is unchanged"
        );
        assert_eq!(
            std::fs::read(Gates::gate_path(root, phase, Stage::Code)).unwrap(),
            gate_bytes,
            "the gate is unchanged"
        );
    }

    /// An `abort` whose state cannot be removed says so, on the event a supervisor's
    /// dead stderr cannot carry, and does not report the workflow aborted. The state path
    /// is a directory so the removal fails whichever process runs this.
    #[test]
    fn abort_reports_a_state_it_could_not_remove() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5310);
        let state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        std::fs::create_dir_all(workflow::state_path(root, phase).join("blocked")).unwrap();

        let err = abort(root, &state, "test").expect_err("the state is still there");

        assert!(err.to_string().contains("could not remove"), "{err}");
        assert_eq!(events_named(root, "abort_state_not_cleared").len(), 1);
        assert_eq!(events_named(root, "workflow_aborted").len(), 0);
    }

    /// An `abort` whose gate cannot be closed says so and still removes the state, since
    /// the leftover answer cannot decide a later gate (D-05). Control: the abort finishes.
    #[test]
    fn abort_reports_a_gate_it_could_not_close() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5311);
        let state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        workflow::save_state(&state).unwrap();
        Gates::open_gate(
            root,
            phase,
            state.stage,
            devflow_core::gates::GateKind::StageFailure,
            "g",
        )
        .unwrap();
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .open(root.join(format!(".devflow/.gates-{}.lock", phase.padded())))
            .unwrap();
        lock.lock().unwrap();

        abort(root, &state, "test").unwrap();

        assert_eq!(events_named(root, "abort_gate_not_closed").len(), 1);
        assert_eq!(events_named(root, "workflow_aborted").len(), 1);
        assert!(!workflow::state_path(root, phase).exists());
    }

    /// Regression test for CR-01: `abort()` must clean up the gate's
    /// response/ack files for the stage the gate actually fired on. Without
    /// that cleanup, a later gate for the same phase+stage would find the
    /// old, already-consumed response still on disk and the gate wait
    /// would resolve from it instantly instead of waiting for a fresh human
    /// decision.
    ///
    /// 33-04: the seeded 999.66 forward-progress baseline, the
    /// child-local neutralized PATH and the two branch-pinning assertions below exist
    /// because this test once silently left its intended path — 999.66's
    /// reset-vs-accumulate change reset the directly-seeded streak to 1, so no
    /// gate fired and the test fell through to a real agent launch while every
    /// gate-file assertion it owned still passed (`prepare_loop_back_to_code`
    /// calls the same `Gates::close` that `abort()` does).
    #[test]
    fn abort_cleans_up_gate_files_so_a_later_gate_does_not_reuse_stale_response() {
        const NAME: &str = "pipeline_gate::tests::abort_cleans_up_gate_files_so_a_later_gate_does_not_reuse_stale_response";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let phase = PhaseId::new(23);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        state.consecutive_failures = mode::MAX_CONSECUTIVE_FAILURES - 1;
        // 999.66 (33-03) made the counter reset-vs-accumulate against a
        // persisted baseline. This test seeds the streak directly rather than
        // driving it through repeated `handle_validate_outcome` calls, so it
        // must also seed the baseline — a `None` baseline reads as
        // "first-ever failure" and resets the streak to 1, which drops this
        // test out of the gated path it asserts against and into
        // `loop_back_to_code` -> `launch_stage` (a real agent spawn).
        state.last_validate_failure_commit_count = Some(0);
        workflow::save_state(&state).unwrap();

        // Pre-answer an abort (`abort: true`) so
        // `GateAction::from_response` resolves to `Abort`.
        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &GateResponse {
                approved: false,
                abort: true,
                note: Some("abort: requirements changed".into()),
                responded_by: Some("test".into()),
            },
        );

        handle_validate_outcome(root, &mut state, ValidateOutcome::Failed).unwrap();

        assert!(
            state.consecutive_failures >= mode::MAX_CONSECUTIVE_FAILURES,
            "gate threshold must have been reached (got {}) — a reset means the gate never fired",
            state.consecutive_failures
        );
        assert_eq!(
            state.stage,
            Stage::Validate,
            "gate must have fired and aborted — Stage::Code means it silently looped back and tried to launch an agent"
        );

        // The gate, answer and claim files for the stage the gate fired on
        // (Validate) must all be gone after the Abort path runs, and the answer it
        // consumed is not left set aside either.
        assert!(!Gates::gate_path(root, phase, Stage::Validate).exists());
        assert_eq!(
            gate_answer_files(root, phase, Stage::Validate),
            Vec::<std::path::PathBuf>::new(),
            "no answer may outlive an aborted gate"
        );
        assert_eq!(
            gate_claim_files(root, phase, Stage::Validate),
            Vec::<std::path::PathBuf>::new()
        );
        assert_eq!(Gates::quarantined(root), Vec::new());

        // The phase reaching the same gate again later (e.g. after a restart) waits
        // for a fresh human decision.
        let refired = Gates::open_gate(
            root,
            phase,
            Stage::Validate,
            devflow_core::gates::GateKind::StageFailure,
            "re-fired gate",
        )
        .unwrap();
        let started = std::time::Instant::now();
        let end = crate::pipeline_launch::wait_for_gate_response(
            root,
            phase,
            Stage::Validate,
            &refired.gate_id,
            1,
        )
        .unwrap();
        assert!(
            matches!(end, GateWaitEnd::TimedOut),
            "the re-fired gate must wait for its own answer: {end:?}"
        );
        assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    }

    /// CR-01 regression (17-06 gap closure): `transition()` resets
    /// `infra_failures` to 0 alongside `consecutive_failures` — both in the
    /// in-memory `State` and the persisted `state.json` — and a subsequent
    /// infra fault after a clean transition starts counting from 1, not the
    /// pre-transition count. The test re-executes in a child with only a
    /// `git` symlink on PATH, so `agent_binary_available` has zero possible
    /// agent matches without mutating the parallel parent test process. The
    /// resulting `Err` from `ensure_agent_binary` is expected and ignored:
    /// the counter reset happens earlier in `transition()` and is unaffected
    /// by that downstream failure.
    #[test]
    fn transition_resets_infra_failures() {
        const NAME: &str = "pipeline_gate::tests::transition_resets_infra_failures";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(80);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.infra_failures = mode::MAX_INFRA_FAILURES - 1;
        workflow::save_state(&state).unwrap();

        let _ = transition(root, &mut state, Stage::Validate);

        assert_eq!(
            state.infra_failures, 0,
            "transition() must reset infra_failures in-memory, not just consecutive_failures"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.infra_failures, 0,
            "transition() must persist the infra_failures reset to state.json"
        );

        // A fresh infra fault after the clean transition starts counting
        // from 1, not resuming the pre-transition MAX_INFRA_FAILURES - 1
        // count toward a false premature abort.
        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        handle_infra_outcome(root, &mut state, Stage::Validate, Some("killed".into())).unwrap();

        assert_eq!(state.infra_failures, 1);
    }

    /// 18d idempotency edge: a repeated Code→Validate transition leaves
    /// `consecutive_failures` unchanged rather than zeroing it. `state.stage`
    /// is reset to `Code` before each call so both calls exercise the exact
    /// hop under test.
    #[test]
    fn repeated_code_to_validate_transition_is_idempotent_on_the_counter() {
        const NAME: &str = "pipeline_gate::tests::repeated_code_to_validate_transition_is_idempotent_on_the_counter";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(83);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.consecutive_failures = 2;
        workflow::save_state(&state).unwrap();

        let _ = transition(root, &mut state, Stage::Validate);
        state.stage = Stage::Code;
        let _ = transition(root, &mut state, Stage::Validate);

        assert_eq!(state.consecutive_failures, 2);
    }

    /// A phase parked at Stage::Validate, with its feature branch cut from `develop`.
    fn validate_parked_fixture(root: &Path, phase: PhaseId) {
        init_repo(root);
        let branch = format!("feature/phase-{padded}", padded = phase.padded());
        let branch_created = devflow_core::test_support::git_command(root)
            .args(["branch", &branch, "develop"])
            .status()
            .unwrap()
            .success();
        assert!(branch_created);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        workflow::save_state(&state).unwrap();
    }

    /// The wait for a recovery is bounded: a stuck write-lock holder refuses the claim and
    /// names itself, and the refused process keeps no hold on the phase.
    #[test]
    fn a_foreground_claim_gives_up_on_a_held_write_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(94);
        validate_parked_fixture(root, phase);
        let holder = devflow_core::liveness::phase_holder_path(root, phase);

        let refused = std::thread::scope(|scope| {
            let (in_lock, locked) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel::<()>();
            scope.spawn(move || {
                workflow::update_state_with(root, phase, |_| {
                    in_lock.send(()).unwrap();
                    let _ = released.recv();
                    Ok::<_, CliError>((None, ()))
                })
                .unwrap();
            });
            locked.recv().unwrap();
            let claimed = crate::commands::claim_foreground_holder(root, phase);
            release.send(()).unwrap();
            claimed
        })
        .map(|_hold| ())
        .expect_err("the claim gives up on the held lock");

        let refused = refused.to_string();
        assert!(refused.contains("write lock is still held"), "{refused}");
        // Polled: another test's fork can keep a just-released flock until its exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while devflow_core::liveness::probe(&holder).unwrap() == devflow_core::liveness::Held::Live
        {
            assert!(
                std::time::Instant::now() < deadline,
                "a refused claim keeps no hold"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// 18d concurrency edge: two concurrently-active phases' `consecutive_failures`
    /// counters are independent — a Code→Validate hop on one phase must not
    /// reset a sibling phase's counter.
    #[test]
    fn consecutive_failures_are_independent_across_phases() {
        const NAME: &str =
            "pipeline_gate::tests::consecutive_failures_are_independent_across_phases";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let mut state_a = State::new(
            PhaseId::new(84),
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        );
        state_a.stage = Stage::Code;
        state_a.consecutive_failures = 1;
        workflow::save_state(&state_a).unwrap();

        let mut state_b = State::new(
            PhaseId::new(85),
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        );
        state_b.stage = Stage::Code;
        state_b.consecutive_failures = 2;
        workflow::save_state(&state_b).unwrap();

        let _ = transition(root, &mut state_a, Stage::Validate);

        let reloaded_a = workflow::load_state(root, PhaseId::new(84)).unwrap();
        let reloaded_b = workflow::load_state(root, PhaseId::new(85)).unwrap();

        assert_eq!(
            reloaded_a.consecutive_failures, 1,
            "the Code->Validate hop must not reset consecutive_failures"
        );
        assert_eq!(
            reloaded_b.consecutive_failures, 2,
            "an untouched sibling phase's counter must be unaffected"
        );
    }

    /// R3-M2: a gate opened through `open_and_await`'s publish path records `gate_fired`
    /// with the gate file's id, so a kindless file's kind is matched by id, never by time.
    #[test]
    fn a_gate_fired_record_carries_its_gate_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(7640);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let root_owned = root.to_path_buf();
        let handle = std::thread::spawn(move || {
            let mut state = workflow::load_state(&root_owned, phase).unwrap();
            run_gate_with_timeout(
                &root_owned,
                &mut state,
                Stage::Code,
                GateKind::StageFailure,
                "ctx",
                30,
            )
            .unwrap();
        });
        let fired = || events::last_event_of_kind_for_phase(root, phase, "gate_fired");
        for _ in 0..500 {
            if fired().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let gate_id = read_gate_file(root, phase, Stage::Code)
            .expect("the gate is written")
            .gate_id;
        let event = fired().expect("gate_fired is recorded");
        answer_open_gate(
            root,
            phase,
            Stage::Code,
            &GateResponse {
                approved: true,
                abort: false,
                note: None,
                responded_by: Some("test".into()),
            },
        )
        .unwrap();
        handle.join().unwrap();
        assert_eq!(event["gate_id"].as_str(), Some(gate_id.as_str()), "{event}");
        assert_eq!(event["gate_kind"], "stage_failure", "{event}");
    }

    /// Runs the test `name` in its own child process whose
    /// `DEVFLOW_GATE_NOTIFY_CMD` is `notify`, removed when `None`, and asserts the
    /// child ran it and it passed. The variable is set on the child's `Command`
    /// only, so this process's environment is never changed.
    fn run_in_a_child(name: &str, notify: Option<&str>) {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([name, "--exact", "--test-threads=1"])
            .env(devflow_core::test_support::CHILD_TEST_ENV, name);
        match notify {
            Some(cmd) => command.env(devflow_core::gates::GATE_NOTIFY_CMD_ENV, cmd),
            None => command.env_remove(devflow_core::gates::GATE_NOTIFY_CMD_ENV),
        };
        let output = command.output().unwrap();
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
    }

    /// Opens a Code stage-failure gate for a run saved with `state_cmd` as its
    /// notify command, approves it, and returns once the gate has resolved, with
    /// `gate_fired` and `notify_fired` recorded.
    fn run_a_gate_entry(phase: PhaseId, state_cmd: Option<String>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.gate_notify_cmd = state_cmd;
        workflow::save_state(&state).unwrap();

        let root_owned = root.to_path_buf();
        let handle = std::thread::spawn(move || {
            run_gate_with_timeout(
                &root_owned,
                &mut state,
                Stage::Code,
                GateKind::StageFailure,
                "ctx",
                30,
            )
        });
        let gate_path = Gates::gate_path(root, phase, Stage::Code);
        for _ in 0..500 {
            if gate_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(gate_path.exists(), "the gate must be written");
        answer_open_gate(root, phase, Stage::Code, &approval()).unwrap();
        let action = handle.join().unwrap().expect("the gate resolves");

        assert!(
            matches!(action, crate::pipeline_outcomes::Answer::Approve(_)),
            "{action:?}"
        );
        assert_eq!(events_named(root, "gate_fired").len(), 1, "the gate fired");
        assert_eq!(
            events_named(root, "notify_fired").len(),
            1,
            "the hook step ran"
        );
    }

    /// D-12 (#321): the gate entry never runs a notify command read from the state
    /// file. Its own child with the variable removed, so nothing but the state
    /// could supply a command; the gate fires and the state's marker is absent.
    #[test]
    fn a_notify_command_in_the_state_file_is_never_run() {
        const NAME: &str = "pipeline_gate::tests::a_notify_command_in_the_state_file_is_never_run";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_in_a_child(NAME, None);
            return;
        }
        crate::gate_notify::arm();
        let sentinels = tempfile::tempdir().unwrap();
        let sentinel = sentinels.path().join("state-command-fired");

        run_a_gate_entry(
            PhaseId::new(5191),
            Some(format!("touch {}", sentinel.display())),
        );

        assert!(
            !sentinel.exists(),
            "a notify command read from the state file must never run"
        );
    }

    /// Control for the test above: the command in the runner's own environment,
    /// set by the parent on its child, is the one the gate entry runs.
    #[test]
    fn the_notify_command_in_the_runners_environment_is_run() {
        const NAME: &str =
            "pipeline_gate::tests::the_notify_command_in_the_runners_environment_is_run";
        if !devflow_core::test_support::in_child_test(NAME) {
            let sentinels = tempfile::tempdir().unwrap();
            let sentinel = sentinels.path().join("env-command-fired");
            run_in_a_child(NAME, Some(&format!("touch {}", sentinel.display())));
            assert!(
                sentinel.exists(),
                "the environment's notify command must run"
            );
            return;
        }
        crate::gate_notify::arm();

        run_a_gate_entry(PhaseId::new(5193), None);
    }

    /// A notify command that appends the hook's context as one line to `marker`,
    /// then runs `tail`.
    fn appending_hook(marker: &Path, tail: &str) -> String {
        format!(
            "printf '%s\\n' \"$DEVFLOW_GATE_CONTEXT\" >> '{}'{tail}",
            marker.display()
        )
    }

    /// Runs the test `name` in a child whose notify command is an [`appending_hook`]
    /// on a fresh marker, followed by `tail`.
    fn run_with_an_appending_hook(name: &str, tail: &str) {
        let scratch = tempfile::tempdir().unwrap();
        run_in_a_child(
            name,
            Some(&appending_hook(&scratch.path().join("marker"), tail)),
        );
    }

    /// The marker of the [`appending_hook`] in this child's environment.
    fn the_hooks_marker() -> std::path::PathBuf {
        let cmd = std::env::var(devflow_core::gates::GATE_NOTIFY_CMD_ENV)
            .expect("the child carries the notify command");
        let (_, quoted) = cmd.split_once(">> '").expect("an appending hook");
        let (path, _) = quoted.split_once('\'').expect("a quoted marker");
        std::path::PathBuf::from(path)
    }

    fn marker_lines(marker: &Path) -> Vec<String> {
        std::fs::read_to_string(marker)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// A two-option question asking `question`.
    fn a_question(question: &str) -> devflow_core::question::QuestionSpec {
        use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
        let option = |id: &str| QuestionOption {
            id: id.to_string(),
            label: id.to_string(),
            description: None,
        };
        QuestionSpec {
            question_id: devflow_core::question::new_question_id(),
            question: question.to_string(),
            options: vec![option("one"), option("two")],
            context: None,
            kind: QuestionKind::Decision,
            recommended: None,
        }
    }

    /// Waits until `watch` has finished `more` looks after this call.
    fn wait_for_polls(watch: &QuestionNotifyWatch, more: usize) {
        let target = watch.polls() + more;
        let deadline = std::time::Instant::now() + QUESTION_NOTIFY_POLL * 20;
        while watch.polls() < target {
            assert!(
                std::time::Instant::now() < deadline,
                "the watch finished {} of {target} looks",
                watch.polls()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Waits until `predicate` holds, failing with `what` after ten seconds.
    fn wait_until(what: &str, predicate: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !predicate() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// D-10, D-12: the runner's question watch runs the hook once for an open question
    /// gate at its stage and records `notify_fired` naming the stop and the gate, and
    /// two more looks at the same gate run nothing more.
    #[test]
    fn the_question_watch_fires_the_hook_once_per_open_question() {
        const NAME: &str =
            "pipeline_gate::tests::the_question_watch_fires_the_hook_once_per_open_question";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_with_an_appending_hook(NAME, "");
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (phase, stage) = (PhaseId::new(5541), Stage::Code);
        let watch = QuestionNotifyWatch::engage(root, phase, stage)
            .expect("a set variable engages the watch");
        let spec = a_question("Pick a budget");
        let (opened, registration) =
            Gates::open_question_registered(root, phase, stage, &spec).unwrap();

        wait_until("no notify_fired for the open question", || {
            !events_named(root, "notify_fired").is_empty()
        });
        wait_for_polls(&watch, 2);

        assert_eq!(
            marker_lines(&the_hooks_marker()),
            vec![devflow_core::question::render_question_context(&spec)],
            "one hook run, carrying the question"
        );
        let fired = events_named(root, "notify_fired");
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!(fired[0]["stop"], "question_open", "{fired:?}");
        assert_eq!(fired[0]["gate_id"], opened.gate_id.as_str(), "{fired:?}");
        assert_eq!(fired[0]["stage"], "code", "{fired:?}");
        drop(watch);
        registration.finish();
    }

    /// Control: with no notify command in the environment the watch starts nothing,
    /// and a planted question records no `notify_fired`.
    #[test]
    fn the_question_watch_engages_nothing_without_the_variable() {
        const NAME: &str =
            "pipeline_gate::tests::the_question_watch_engages_nothing_without_the_variable";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_in_a_child(NAME, None);
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (phase, stage) = (PhaseId::new(5542), Stage::Code);

        let watch = QuestionNotifyWatch::engage(root, phase, stage);
        let (_opened, registration) =
            Gates::open_question_registered(root, phase, stage, &a_question("Pick one")).unwrap();
        std::thread::sleep(QUESTION_NOTIFY_POLL * 2);

        assert!(watch.is_none(), "no notify command, no watch thread");
        assert!(events_named(root, "notify_fired").is_empty());
        registration.finish();
    }

    /// A dropped watch looks no more: a question planted after the drop runs no hook.
    #[test]
    fn dropping_the_question_watch_stops_it() {
        const NAME: &str = "pipeline_gate::tests::dropping_the_question_watch_stops_it";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_with_an_appending_hook(NAME, "");
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (phase, stage) = (PhaseId::new(5543), Stage::Code);
        let watch = QuestionNotifyWatch::engage(root, phase, stage)
            .expect("a set variable engages the watch");
        wait_for_polls(&watch, 1);
        drop(watch);

        let (_opened, registration) =
            Gates::open_question_registered(root, phase, stage, &a_question("Pick one")).unwrap();
        std::thread::sleep(QUESTION_NOTIFY_POLL * 2);

        assert!(!the_hooks_marker().exists(), "a dropped watch ran the hook");
        assert!(events_named(root, "notify_fired").is_empty());
        registration.finish();
    }

    /// A drop is prompt while the watch's hook is still running: the drop cancels it.
    #[test]
    fn dropping_the_question_watch_returns_promptly_while_its_hook_runs() {
        const NAME: &str = "pipeline_gate::tests::dropping_the_question_watch_returns_promptly_while_its_hook_runs";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_with_an_appending_hook(NAME, "; sleep 600");
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (phase, stage) = (PhaseId::new(5544), Stage::Code);
        let watch = QuestionNotifyWatch::engage(root, phase, stage)
            .expect("a set variable engages the watch");
        let (_opened, registration) =
            Gates::open_question_registered(root, phase, stage, &a_question("Pick one")).unwrap();
        let marker = the_hooks_marker();
        wait_until("the hook never started", || marker.exists());

        let started = std::time::Instant::now();
        drop(watch);
        let took = started.elapsed();

        assert!(
            took < QUESTION_NOTIFY_POLL * 2,
            "the drop took {took:?} while the hook ran"
        );
        registration.finish();
    }

    /// The one `notify_fired` with stop `stop` and its position, and the position of
    /// `after`, in `root`'s log.
    fn the_notification_after(root: &Path, stop: &str, after: &str) -> (usize, usize) {
        let events: Vec<serde_json::Value> = std::fs::read_to_string(events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let notified: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| event["event"] == "notify_fired" && event["stop"] == stop)
            .map(|(at, _)| at)
            .collect();
        assert_eq!(notified.len(), 1, "one `{stop}` notify_fired: {events:?}");
        let after_at = events
            .iter()
            .position(|event| event["event"] == after)
            .unwrap_or_else(|| panic!("no `{after}`: {events:?}"));
        (notified[0], after_at)
    }

    /// D-10: a direct abort runs the hook once, after `workflow_aborted`, and records
    /// `notify_fired` with stop `aborted`.
    #[test]
    fn an_abort_fires_the_hook_naming_aborted() {
        const NAME: &str = "pipeline_gate::tests::an_abort_fires_the_hook_naming_aborted";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = crate::test_support::notify_lines_from_a_child(NAME, "");
            assert_eq!(
                lines,
                vec!["phase 5561 aborted: the ceiling was reached".to_string()]
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5561);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        abort(root, &state, "the ceiling was reached").unwrap();

        let (notified, aborted) = the_notification_after(root, "aborted", "workflow_aborted");
        assert!(notified > aborted, "notified after workflow_aborted");
    }

    /// R2-M4 follow-through: an abort answered at a gate, which reaches the variant that
    /// skips the `abort_started` record through `dispatch_answer`, fires the hook once,
    /// as a direct abort does.
    #[test]
    fn a_gate_answered_with_abort_fires_the_aborted_hook_once() {
        const NAME: &str =
            "pipeline_gate::tests::a_gate_answered_with_abort_fires_the_aborted_hook_once";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = crate::test_support::notify_lines_from_a_child(NAME, "");
            assert_eq!(
                lines,
                vec!["phase 5562 aborted: abort: wrong approach".to_string()]
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5562);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        crate::pipeline_outcomes::dispatch_answer(
            root,
            &mut state,
            Stage::Code,
            Answer::Abort("abort: wrong approach".to_string()),
            false,
        )
        .unwrap();

        let (notified, aborted) = the_notification_after(root, "aborted", "workflow_aborted");
        assert!(notified > aborted, "notified after workflow_aborted");
    }

    /// D-10: each run end's `notify_fired` names its stop beside the reason older logs
    /// carry: a finish `finished`, an `--until` halt `until_cap`, a pause halt `paused`.
    #[test]
    fn run_end_notifications_name_their_stop_kind() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        finish_a_validate_run(root, PhaseId::new(5563), false);
        let fired = events_named(root, "notify_fired");
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!(fired[0]["stop"], "finished", "{fired:?}");
        assert_eq!(fired[0]["reason"], "finished", "{fired:?}");

        for (phase, until, pause, stop, reason) in [
            (5564, true, false, "until_cap", "stopped_at"),
            (5565, false, true, "paused", "paused"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            init_repo(root);
            let phase = PhaseId::new(phase);
            let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
            state.stage = Stage::Plan;
            state.stop_until = until.then_some(Stage::Plan);
            state.pause_requested = pause;
            workflow::save_state(&state).unwrap();

            transition(root, &mut state, Stage::Code).unwrap();

            let fired = events_named(root, "notify_fired");
            assert_eq!(fired.len(), 1, "{stop}: {fired:?}");
            assert_eq!(fired[0]["stop"], stop, "{fired:?}");
            assert_eq!(fired[0]["reason"], reason, "{fired:?}");
        }
    }

    /// The `notify_fired` a gate of `kind` at Code records at its entry, once the gate
    /// is approved.
    fn gate_entry_notification(phase: PhaseId, kind: GateKind) -> serde_json::Value {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let root_owned = root.to_path_buf();
        let handle = std::thread::spawn(move || {
            run_gate_with_timeout(&root_owned, &mut state, Stage::Code, kind, "ctx", 30)
        });
        let gate_path = Gates::gate_path(root, phase, Stage::Code);
        wait_until("the gate was never written", || gate_path.exists());
        answer_open_gate(root, phase, Stage::Code, &approval()).unwrap();
        handle.join().unwrap().expect("the gate resolves");
        let fired = events_named(root, "notify_fired");
        assert_eq!(fired.len(), 1, "{fired:?}");
        fired[0].clone()
    }

    /// D-10: a stage-failure gate notifies as `stage_failure_gate`; control: a
    /// human-needed gate, an approval gate, notifies as `gate_open`.
    #[test]
    fn a_stage_failure_gate_notifies_as_stage_failure_gate() {
        let failure = gate_entry_notification(PhaseId::new(5566), GateKind::StageFailure);
        assert_eq!(failure["stop"], "stage_failure_gate", "{failure}");
        let approval = gate_entry_notification(PhaseId::new(5567), GateKind::HumanNeeded);
        assert_eq!(approval["stop"], "gate_open", "{approval}");
    }

    /// D-10: a rate-limit gate notifies as `rate_limit_gate`.
    #[test]
    fn a_rate_limit_gate_notifies_as_rate_limit_gate() {
        let fired = gate_entry_notification(PhaseId::new(5568), GateKind::RateLimit);
        assert_eq!(fired["stop"], "rate_limit_gate", "{fired}");
    }

    /// D-10's one exception (operator decision 5 of round 2): a question gate opened
    /// and closed between two looks is not announced, since the stop no longer exists.
    #[test]
    fn a_question_closed_before_the_next_poll_is_not_notified() {
        const NAME: &str =
            "pipeline_gate::tests::a_question_closed_before_the_next_poll_is_not_notified";
        if !devflow_core::test_support::in_child_test(NAME) {
            run_with_an_appending_hook(NAME, "");
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (phase, stage) = (PhaseId::new(5545), Stage::Code);
        let watch = QuestionNotifyWatch::engage(root, phase, stage)
            .expect("a set variable engages the watch");
        wait_for_polls(&watch, 1);

        let (_opened, registration) =
            Gates::open_question_registered(root, phase, stage, &a_question("Pick one")).unwrap();
        registration.finish();
        Gates::close(root, phase, stage).unwrap();
        wait_for_polls(&watch, 2);

        assert!(
            !the_hooks_marker().exists(),
            "a closed question was notified"
        );
        assert!(events_named(root, "notify_fired").is_empty());
        drop(watch);
    }

    /// IN-10 (49-REVIEW.md), reproduced against the gate entry: a state file left
    /// unparseable after the advance loaded its copy is neither rewritten with that
    /// copy nor passed over in silence. The gate reports the unloadable state, its
    /// bytes are unchanged, and no gate is opened.
    #[test]
    fn gate_entry_over_an_unparseable_state_does_not_rewrite_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5192);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let mut loaded = workflow::load_state(root, phase).unwrap();
        let state_file = workflow::state_path(root, phase);
        std::fs::write(&state_file, "{not json").unwrap();

        let err = run_gate_with_timeout(
            root,
            &mut loaded,
            Stage::Code,
            GateKind::StageFailure,
            "ctx",
            30,
        )
        .expect_err("an unparseable state must fail the gate entry");

        let text = err.to_string();
        assert!(
            text.contains("state JSON failed"),
            "the error must say the state did not load: {text}"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            b"{not json",
            "the unparseable state file must not be rewritten"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "no gate may open over an unloadable state"
        );
    }

    /// Runs one waiter on a saved state and answers its gate after `during_wait`.
    /// Returns what `during_wait` returned, once the waiter has finished.
    fn with_a_waiter_at_its_gate<T>(
        root: &Path,
        phase: PhaseId,
        hold_across_wait: bool,
        during_wait: impl FnOnce() -> T,
    ) -> T {
        with_a_waiter_at_the_gate_of(root, phase, hold_across_wait, |_| {}, during_wait)
    }

    /// [`with_a_waiter_at_its_gate`] over a saved state `edit` changed first.
    fn with_a_waiter_at_the_gate_of<T>(
        root: &Path,
        phase: PhaseId,
        hold_across_wait: bool,
        edit: impl FnOnce(&mut State),
        during_wait: impl FnOnce() -> T,
    ) -> T {
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        edit(&mut state);
        workflow::save_state(&state).unwrap();

        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let root_owned = root.to_path_buf();
        let waiter = std::thread::spawn(move || {
            WAIT_HOLDS_WRITE_LOCK.set(hold_across_wait);
            WAIT_ENTERED.set(Some(entered_tx));
            let mut state = workflow::load_state(&root_owned, phase).unwrap();
            run_gate_with_timeout(
                &root_owned,
                &mut state,
                Stage::Code,
                GateKind::StageFailure,
                "ctx",
                30,
            )
            .map(|_| ())
        });
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the waiter reaches its gate wait");
        assert!(
            Gates::gate_path(root, phase, Stage::Code).exists(),
            "the gate is open while the waiter waits"
        );

        let seen = during_wait();
        assert!(
            !waiter.is_finished(),
            "what ran during the wait ran with the waiter still inside it"
        );

        answer_open_gate(
            root,
            phase,
            Stage::Code,
            &GateResponse {
                approved: true,
                abort: false,
                note: None,
                responded_by: Some("test".into()),
            },
        )
        .unwrap();
        waiter.join().unwrap().unwrap();
        seen
    }

    /// D-08's lost update (V-13): a `stop` written while a gate waits survives the
    /// write the waiter makes after its wait, because that write re-reads the state
    /// and sets only `gate_pending`.
    #[test]
    fn a_stop_written_during_a_gate_wait_survives_the_waiters_write() {
        const STOP_REASON: &str = "stopped via `devflow stop`";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(86);

        with_a_waiter_at_its_gate(root, phase, false, || {
            workflow::update_state(root, phase, |state| {
                state.stopped = true;
                state.stop_reason = Some(STOP_REASON.to_string());
                Ok::<(), workflow::WorkflowError>(())
            })
            .unwrap();
        });

        let after = workflow::load_state(root, phase).unwrap();
        assert!(after.stopped, "the stop survives the waiter's write");
        assert_eq!(after.stop_reason.as_deref(), Some(STOP_REASON));
        assert!(!after.gate_pending, "the waiter's own write landed");
    }

    /// Three write-lock probes, 100 ms apart, taken while a waiter is inside its gate
    /// wait. `true` means free. `hold_across_wait` selects V-12's control.
    fn in_wait_write_lock_probes(hold_across_wait: bool) -> Vec<bool> {
        const PROBES: usize = 3;
        const PROBE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(87);
        with_a_waiter_at_its_gate(root, phase, hold_across_wait, || {
            (0..PROBES)
                .map(|probe| {
                    if probe > 0 {
                        std::thread::sleep(PROBE_INTERVAL);
                    }
                    workflow::write_lock_is_free(root, phase)
                })
                .collect()
        })
    }

    /// The assertion V-12 makes, kept apart so its control can show it fails.
    fn no_probe_saw_the_lock_held(probes: &[bool]) -> Result<(), String> {
        if probes.iter().all(|free| *free) {
            Ok(())
        } else {
            Err(format!(
                "the write lock read held during a gate wait: {probes:?}"
            ))
        }
    }

    /// Criterion 3 (V-12): no gate wait holds the write lock, so a `stop` or a
    /// `gate respond` is never blocked for the length of a wait. The control runs the
    /// same waiter with the wait call inside an `update_state_with` closure, and the
    /// same probes then read held, so the check the production path passes fails on
    /// a waiter that holds the lock.
    #[test]
    fn a_gate_wait_never_holds_the_write_lock() {
        let production = in_wait_write_lock_probes(false);
        println!("production in-wait probes (true = free): {production:?}");
        assert_eq!(no_probe_saw_the_lock_held(&production), Ok(()));

        let control = in_wait_write_lock_probes(true);
        println!("control in-wait probes (true = free): {control:?}");
        assert_eq!(
            control,
            vec![false, false, false],
            "control: every probe sees the lock the waiter holds"
        );
        assert!(
            no_probe_saw_the_lock_held(&control).is_err(),
            "control: the check fails on a waiter that holds the lock"
        );
    }

    /// A gate wait on another thread, on a saved Code-stage state.
    fn spawn_code_gate_waiter(
        root: &Path,
        phase: PhaseId,
    ) -> std::thread::JoinHandle<Result<crate::pipeline_outcomes::Answer, CliError>> {
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let root_owned = root.to_path_buf();
        std::thread::spawn(move || {
            let mut state = workflow::load_state(&root_owned, phase).unwrap();
            run_gate_with_timeout(
                &root_owned,
                &mut state,
                Stage::Code,
                GateKind::StageFailure,
                "ctx",
                30,
            )
        })
    }

    /// Wait for the stage's gate file, then return the id it names.
    fn wait_for_open_gate(root: &Path, phase: PhaseId, stage: Stage) -> gates::GateId {
        const GATE_OPENS_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);
        let started = std::time::Instant::now();
        while !Gates::gate_path(root, phase, stage).exists() {
            assert!(
                started.elapsed() < GATE_OPENS_WITHIN,
                "the {stage} gate did not open within {GATE_OPENS_WITHIN:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        live_gate_id(root, phase, stage)
    }

    fn events_named(root: &Path, name: &str) -> Vec<serde_json::Value> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == name)
            .collect()
    }

    fn approval() -> GateResponse {
        GateResponse {
            approved: true,
            abort: false,
            note: None,
            responded_by: Some("test".into()),
        }
    }

    /// D-05, waiter half (V-15 CLI): an answer with no gate id, written to the live
    /// gate's own slot, is set aside with an event and the wait goes on. A valid answer
    /// then decides the gate through the claim, and the registration is gone.
    #[test]
    fn a_gate_wait_quarantines_an_answer_without_a_gate_id_and_accepts_a_valid_one() {
        const SET_ASIDE_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(88);
        let waiter = spawn_code_gate_waiter(root, phase);
        let gate = wait_for_open_gate(root, phase, Stage::Code);

        // Renamed into place, so the waiter never reads a partly written file and the
        // reason below is the missing id alone.
        let slot = Gates::answer_path(root, phase, Stage::Code, &gate);
        let partial = root.join("idless-answer");
        std::fs::write(&partial, br#"{"approved": true}"#).unwrap();
        std::fs::rename(&partial, &slot).unwrap();

        let started = std::time::Instant::now();
        while slot.exists() {
            assert!(
                started.elapsed() < SET_ASIDE_WITHIN,
                "the wait must move an answer with no gate id out of its slot"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // The waiter moves the answer first and logs the move after it.
        let mut quarantined = events_named(root, "gate_answer_quarantined");
        while quarantined.is_empty() {
            assert!(
                started.elapsed() < SET_ASIDE_WITHIN,
                "the wait must log the answer it set aside"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            quarantined = events_named(root, "gate_answer_quarantined");
        }
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(quarantined[0]["reason"], "missing_gate_id");
        assert!(
            !waiter.is_finished(),
            "an answer with no gate id does not end the wait"
        );
        assert!(events_named(root, "gate_resolved").is_empty());

        answer_open_gate(root, phase, Stage::Code, &approval()).unwrap();
        let action = waiter.join().unwrap().unwrap();
        assert!(
            matches!(action, crate::pipeline_outcomes::Answer::Approve(_)),
            "{action:?}"
        );
        assert!(
            Gates::claim_path(root, phase, Stage::Code, &gate).exists(),
            "the answer was consumed through the claim"
        );
        assert_eq!(
            Gates::waiter_status(root, phase, Stage::Code, &gate).unwrap(),
            gates::WaiterStatus::Absent
        );
    }

    /// D-04: a gate's waiter is registered from the first moment the gate file can be
    /// seen until the wait ends. This positive check cannot catch a reordering
    /// deterministically; 50.1-08's
    /// `a_writer_answering_the_instant_the_gate_file_appears_finds_its_waiter_registered`
    /// and its control do.
    #[test]
    fn a_gate_wait_registers_its_waiter_for_the_whole_wait() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(89);
        let waiter = spawn_code_gate_waiter(root, phase);
        let gate = wait_for_open_gate(root, phase, Stage::Code);
        assert_eq!(
            Gates::waiter_status(root, phase, Stage::Code, &gate).unwrap(),
            gates::WaiterStatus::Live,
            "registered as soon as the gate file is visible"
        );

        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!waiter.is_finished());
        assert_eq!(
            Gates::waiter_status(root, phase, Stage::Code, &gate).unwrap(),
            gates::WaiterStatus::Live,
            "registered while it waits"
        );

        answer_open_gate(root, phase, Stage::Code, &approval()).unwrap();
        waiter.join().unwrap().unwrap();
        assert_eq!(
            Gates::waiter_status(root, phase, Stage::Code, &gate).unwrap(),
            gates::WaiterStatus::Absent,
            "not registered once the wait is over"
        );
    }

    /// D-04: when the claim for the live gate already exists as the answer arrives,
    /// another consumer acted on it, and this waiter does nothing but say so.
    #[test]
    fn a_waiter_whose_answer_was_consumed_elsewhere_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(85);
        let waiter = spawn_code_gate_waiter(root, phase);
        let gate = wait_for_open_gate(root, phase, Stage::Code);

        assert_eq!(
            Gates::claim(root, phase, Stage::Code, &gate).unwrap(),
            gates::Claim::Claimed
        );
        answer_open_gate(root, phase, Stage::Code, &approval()).unwrap();

        let err = waiter
            .join()
            .unwrap()
            .expect_err("a consumed answer must not decide this waiter's gate");
        let message = err.to_string();
        assert!(message.contains("another consumer"), "{message}");
        assert!(message.contains(gate.as_str()), "{message}");
        assert!(events_named(root, "gate_resolved").is_empty());
        assert!(
            workflow::load_state(root, phase).unwrap().gate_pending,
            "the waiter recorded nothing about a decision it did not take"
        );
        assert_eq!(
            Gates::waiter_status(root, phase, Stage::Code, &gate).unwrap(),
            gates::WaiterStatus::Absent
        );
    }

    /// R-09, wait arm: a set-aside acts only while the gate file names this gate. When
    /// the gate was replaced or closed, the wait ends with that error and the file
    /// stays where it is.
    #[test]
    fn a_wait_whose_gate_changed_ends_with_the_error_and_moves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(84);
        let old = Gates::open_gate(
            root,
            phase,
            Stage::Code,
            devflow_core::gates::GateKind::StageFailure,
            "g1",
        )
        .unwrap();
        Gates::open_gate(
            root,
            phase,
            Stage::Code,
            devflow_core::gates::GateKind::StageFailure,
            "g2",
        )
        .unwrap();
        let slot = Gates::answer_path(root, phase, Stage::Code, &old.gate_id);
        let idless = br#"{"approved": true}"#;
        std::fs::write(&slot, idless).unwrap();

        let assert_refused = |refusal: &str| {
            let err = crate::pipeline_launch::wait_for_gate_response(
                root,
                phase,
                Stage::Code,
                &old.gate_id,
                5,
            )
            .expect_err("a set-aside the gate refuses ends the wait");
            let message = err.to_string();
            assert!(message.contains(old.gate_id.as_str()), "{message}");
            assert!(message.contains("was not set aside"), "{message}");
            assert!(message.contains(refusal), "{message}");
            assert_eq!(std::fs::read(&slot).unwrap(), idless);
            assert_eq!(Gates::quarantined(root), Vec::new());
        };

        assert_refused(old.gate_id.as_str());
        std::fs::remove_file(Gates::gate_path(root, phase, Stage::Code)).unwrap();
        assert_refused("no open gate");
    }

    /// A field another writer changed after a caller loaded its copy survives that caller's
    /// transition, which writes only the transition's own fields (D-08, T-50.1-34).
    #[test]
    fn transition_commits_only_its_fields() {
        const NAME: &str = "pipeline_gate::tests::transition_commits_only_its_fields";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(88);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.base_branch = Some("workspace/concurrent".to_string());
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        // The launch this ends in fails on the agent-free PATH, which is not this
        // test's subject.
        let _ = transition(root, &mut state, Stage::Validate);

        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.base_branch.as_deref(),
            Some("workspace/concurrent"),
            "the other writer's change survives the transition"
        );
        assert_eq!(after.stage, Stage::Validate, "the transition's own write");
    }

    /// Every event's name in `root`'s log, in the order recorded.
    fn event_names(root: &Path) -> Vec<String> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|event| event["event"].as_str().map(str::to_string))
            .collect()
    }

    /// A state at `stage` saved for `phase`, a copy loaded from it, and then a pause
    /// request committed by a second writer, so the copy predates the request.
    fn a_copy_loaded_before_a_pause(root: &Path, phase: PhaseId, stage: Stage) -> State {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = stage;
        workflow::save_state(&state).unwrap();
        let copy = workflow::load_state(root, phase).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.pause_requested = true;
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();
        assert!(!copy.pause_requested, "the copy predates the request");
        copy
    }

    /// #342 (54.1 D-02): a pause committed by another process after the runner loaded
    /// its copy halts the next boundary: the decision reads the on-disk state inside
    /// the commit that would enter the next stage.
    #[test]
    fn a_pause_committed_after_the_copy_loaded_halts_the_transition() {
        const NAME: &str =
            "pipeline_gate::tests::a_pause_committed_after_the_copy_loaded_halts_the_transition";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5411);
        let mut copy = a_copy_loaded_before_a_pause(root, phase, Stage::Plan);

        let launch = transition(root, &mut copy, Stage::Code);

        assert!(
            matches!(launch, Ok(None)),
            "a pause halts the transition: {launch:?}"
        );
        let after = workflow::load_state(root, phase).unwrap();
        assert!(after.stopped, "the pause stops the run");
        assert_eq!(
            after.stop_reason.as_deref(),
            Some("paused after plan completed (devflow pause)")
        );
        assert_eq!(after.until_halt_target, Some(Stage::Code));
        assert_eq!(after.stage, Stage::Plan, "the halt enters no stage");
        assert!(!after.pause_requested, "the halt clears the request");
        let finished =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "workflow_finished")
                .expect("the pause halt ends the run");
        assert_eq!(finished["reason"], "paused", "{finished}");
        assert_eq!(finished["stage"], "plan", "{finished}");
        assert!(
            !devflow_core::events::has_event_for_phase(root, phase, "transition"),
            "a pause halt records no transition"
        );
    }

    /// The control for the test above: the same transition with no pause request
    /// enters the next stage. Its launch fails on the agent-free PATH after the commit,
    /// which is not this test's subject.
    #[test]
    fn without_a_pause_the_transition_enters_the_next_stage() {
        const NAME: &str =
            "pipeline_gate::tests::without_a_pause_the_transition_enters_the_next_stage";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5412);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();
        let mut copy = workflow::load_state(root, phase).unwrap();

        let _ = transition(root, &mut copy, Stage::Code);

        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(after.stage, Stage::Code, "the transition entered Code");
        assert!(!after.stopped, "no pause, no halt");
        let moved = devflow_core::events::last_event_of_kind_for_phase(root, phase, "transition")
            .expect("the move records a transition");
        assert_eq!(moved["from"], "plan", "{moved}");
        assert_eq!(moved["to"], "code", "{moved}");
    }

    /// A pause and an `--until` cap due at the same boundary halt as the cap (operator
    /// decision 2026-11-30), at the collision `--until code` makes: the pause is
    /// committed while Code runs and Code completes. The cleared request is recorded
    /// with a `pause_cleared` event before the run's end.
    #[test]
    fn a_pause_and_an_until_cap_due_at_one_boundary_halt_as_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5413);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.stop_until = Some(Stage::Code);
        workflow::save_state(&state).unwrap();
        let mut copy = workflow::load_state(root, phase).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.pause_requested = true;
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        let launch = transition(root, &mut copy, Stage::Validate);

        assert!(matches!(launch, Ok(None)), "the cap halts: {launch:?}");
        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.stop_reason.as_deref(),
            Some(until_halt_reason(Stage::Code).as_str())
        );
        assert!(until_cap_fired(&after), "the cap's halt, not a pause's");
        assert_eq!(after.until_halt_target, Some(Stage::Validate));
        assert!(!after.pause_requested, "the cap's halt clears the request");
        let names = event_names(root);
        let cleared_at = names
            .iter()
            .position(|name| name == "pause_cleared")
            .expect("the cleared request is recorded");
        let finished_at = names
            .iter()
            .position(|name| name == "workflow_finished")
            .expect("the cap ends the run");
        assert!(
            cleared_at < finished_at,
            "the clear precedes the end: {names:?}"
        );
        let cleared = events_named(root, "pause_cleared");
        assert_eq!(cleared.len(), 1, "{cleared:?}");
        assert_eq!(cleared[0]["stage"], "code", "{cleared:?}");
        assert_eq!(cleared[0]["reason"], "until", "{cleared:?}");
        let finished = events_named(root, "workflow_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["reason"], "stopped_at", "{finished:?}");
    }

    /// Operator OQ1: a pause halts the gap-closure move from Validate to Plan, which
    /// the `--until` halt never stops.
    #[test]
    fn a_pause_halts_the_gap_closure_move_from_validate_to_plan() {
        const NAME: &str =
            "pipeline_gate::tests::a_pause_halts_the_gap_closure_move_from_validate_to_plan";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5414);
        let mut copy = a_copy_loaded_before_a_pause(root, phase, Stage::Validate);

        let launch = transition(root, &mut copy, Stage::Plan);

        assert!(
            matches!(launch, Ok(None)),
            "a pause halts the gap-closure move: {launch:?}"
        );
        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.stop_reason.as_deref(),
            Some("paused after validate completed (devflow pause)")
        );
        assert_eq!(after.until_halt_target, Some(Stage::Plan));
        assert!(
            !after.gap_closure_pass,
            "the halt starts no gap-closure pass"
        );
    }

    /// `paused_after` names the stage a pause halt completed, read from the stop
    /// reason, so the loop-back halt (stage Code after Validate completed) names
    /// Validate; every other stop and a running state give `None`.
    #[test]
    fn paused_after_names_the_stage_a_pause_halt_completed() {
        let at = |stage: Stage, stopped: bool, reason: &str| {
            let mut state = State::new(
                PhaseId::new(5415),
                AgentKind::Claude,
                Mode::Auto,
                std::path::PathBuf::from("/nonexistent"),
            );
            state.stage = stage;
            state.stopped = stopped;
            state.stop_reason = Some(reason.to_string());
            state
        };
        let loop_back_halt = at(Stage::Code, true, &pause_halt_reason(Stage::Validate));
        assert_eq!(paused_after(&loop_back_halt), Some(Stage::Validate));
        let plan_halt = at(Stage::Plan, true, &pause_halt_reason(Stage::Plan));
        assert_eq!(paused_after(&plan_halt), Some(Stage::Plan));
        let until_halt = at(Stage::Plan, true, &until_halt_reason(Stage::Plan));
        assert_eq!(paused_after(&until_halt), None, "an --until halt");
        let operator_stop = at(Stage::Plan, true, "operator stop");
        assert_eq!(paused_after(&operator_stop), None, "an operator stop");
        let running = at(Stage::Plan, false, &pause_halt_reason(Stage::Plan));
        assert_eq!(paused_after(&running), None, "a running state");
    }

    /// An auto-mode state at Validate for `phase`, saved, with a pause committed to
    /// it when `pause` is set; returns the state as it stands on disk.
    fn an_auto_state_at_validate(root: &Path, phase: PhaseId, pause: bool) -> State {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        workflow::save_state(&state).unwrap();
        if pause {
            workflow::update_state(root, phase, |on_disk| {
                on_disk.pause_requested = true;
                Ok::<(), workflow::WorkflowError>(())
            })
            .unwrap();
        }
        workflow::load_state(root, phase).unwrap()
    }

    /// The re-verify report auto mode's loop-back carries.
    fn stale_report() -> ReverifyReport {
        ReverifyReport {
            status: "stale".to_string(),
            route: "execute-phase".to_string(),
            next_action: None,
        }
    }

    /// Operator OQ1: a pause halts auto mode's re-verify loop-back from Validate to
    /// Code after the loop-back commit, keeping the fix so a resume relaunches it.
    #[test]
    fn a_pause_halts_the_auto_loop_back_from_validate_to_code_keeping_the_fix() {
        const NAME: &str = "pipeline_gate::tests::a_pause_halts_the_auto_loop_back_from_validate_to_code_keeping_the_fix";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5421);
        let mut state = an_auto_state_at_validate(root, phase, true);

        crate::pipeline_launch::LAUNCH_PROBE.set(Some(Vec::new()));
        let launch = loop_back_to_code(
            root,
            &mut state,
            FixType::StaleReverify,
            None,
            Some(stale_report()),
            LoopBackReason::ValidateFailure,
            false,
        );
        let probe = crate::pipeline_launch::LAUNCH_PROBE
            .take()
            .expect("the probe was set");

        assert!(
            matches!(launch, Ok(None)),
            "a pause halts the loop-back: {launch:?}"
        );
        assert!(probe.is_empty(), "the halt launches nothing: {probe:?}");
        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.stage,
            Stage::Code,
            "the loop-back commit moved to Code"
        );
        assert_eq!(
            after.code_fix,
            Some(FixType::StaleReverify),
            "the fix is kept"
        );
        assert_eq!(
            after.code_fix_report,
            Some(stale_report()),
            "its report is kept"
        );
        assert!(after.stopped, "the pause stops the run");
        assert_eq!(
            after.stop_reason.as_deref(),
            Some("paused after validate completed (devflow pause)")
        );
        assert_eq!(after.until_halt_target, None, "resume relaunches Code");
        assert!(!after.pause_requested, "the halt clears the request");
        assert_eq!(paused_after(&after), Some(Stage::Validate));
        let names = event_names(root);
        let loop_back_at = names
            .iter()
            .position(|name| name == "loop_back")
            .expect("the loop-back is recorded");
        let finished_at = names
            .iter()
            .position(|name| name == "workflow_finished")
            .expect("the pause halt ends the run");
        assert!(loop_back_at < finished_at, "{names:?}");
        let loop_back = events_named(root, "loop_back");
        assert_eq!(loop_back[0]["fix"], "StaleReverify", "{loop_back:?}");
        let finished = events_named(root, "workflow_finished");
        assert_eq!(finished[0]["reason"], "paused", "{finished:?}");
        assert_eq!(finished[0]["stage"], "validate", "{finished:?}");
    }

    /// The control for the test above: with no pause the same loop-back launches
    /// Code once. The launch fails on the agent-free PATH after the probe records it.
    #[test]
    fn without_a_pause_the_auto_loop_back_launches_code() {
        const NAME: &str = "pipeline_gate::tests::without_a_pause_the_auto_loop_back_launches_code";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5422);
        let mut state = an_auto_state_at_validate(root, phase, false);

        crate::pipeline_launch::LAUNCH_PROBE.set(Some(Vec::new()));
        let _ = loop_back_to_code(
            root,
            &mut state,
            FixType::StaleReverify,
            None,
            Some(stale_report()),
            LoopBackReason::ValidateFailure,
            false,
        );
        let probe = crate::pipeline_launch::LAUNCH_PROBE
            .take()
            .expect("the probe was set");

        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Claude)],
            "one Code launch"
        );
        let after = workflow::load_state(root, phase).unwrap();
        assert!(!after.stopped, "no pause, no halt");
    }

    /// A PATH dir whose `codex` waits (bounded, about 60 s) for a file that never
    /// appears, with `sleep` for that wait, so a stage launched onto it stays
    /// running and its supervisor writes no state while the test reads it.
    /// Codex is a capture-shape agent, so the launch spends no delivery canary.
    fn waiting_codex_dir() -> tempfile::TempDir {
        let path_dir = agent_free_dir_with_agent_stub("codex");
        let path = path_dir.path().join("codex");
        devflow_core::test_support::write_executable(
            &path,
            "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
             i=0\nwhile [ ! -e never-released ] && [ \"$i\" -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n\
             exit 0\n",
        );
        let real_sleep = ["/usr/bin/sleep", "/bin/sleep"]
            .into_iter()
            .map(Path::new)
            .find(|path| path.is_file())
            .expect("sleep must exist to run this test");
        std::os::unix::fs::symlink(real_sleep, path_dir.path().join("sleep")).unwrap();
        path_dir
    }

    /// D-09: a fix type lives exactly as long as its Code pass. Both of
    /// `transition`'s commits clear it: (a) the `--until` stop after Code (a run
    /// halted after its Code pass is no longer mid-fix) and (b) the ordinary move
    /// to Validate, which then launches Validate.
    #[test]
    fn a_transition_clears_the_persisted_code_fix() {
        const NAME: &str = "pipeline_gate::tests::a_transition_clears_the_persisted_code_fix";
        enter_path_isolated_child!(NAME, waiting_codex_dir());
        let code_state = |root: &Path, phase: PhaseId| {
            init_repo(root);
            let mut state =
                State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
            state.stage = Stage::Code;
            state.code_fix = Some(FixType::GapsOnly);
            state
        };

        let until_dir = tempfile::tempdir().unwrap();
        let until_root = until_dir.path();
        let until_phase = PhaseId::new(5172);
        let mut state = code_state(until_root, until_phase);
        state.stop_until = Some(Stage::Code);
        workflow::save_state(&state).unwrap();
        transition(until_root, &mut state, Stage::Validate).unwrap();
        let halted = workflow::load_state(until_root, until_phase).unwrap();
        assert!(halted.stopped, "the --until stop fired");
        assert_eq!(
            halted.code_fix, None,
            "a run halted after its Code pass is no longer mid-fix"
        );

        let moved_dir = tempfile::tempdir().unwrap();
        let moved_root = moved_dir.path();
        let moved_phase = PhaseId::new(5174);
        let mut state = code_state(moved_root, moved_phase);
        workflow::save_state(&state).unwrap();
        let launch = transition(moved_root, &mut state, Stage::Validate).unwrap();
        let moved = workflow::load_state(moved_root, moved_phase).unwrap();
        assert_eq!(moved.stage, Stage::Validate);
        assert_eq!(
            launch.map(|launch| launch.state.stage),
            Some(Stage::Validate),
            "Validate was launched"
        );
        assert_eq!(
            moved.code_fix, None,
            "the transition out of Code clears the fix pass"
        );
    }

    /// A loop-back writes its stage move and its fix pass, and keeps a field another
    /// writer changed since the caller loaded its copy.
    #[test]
    fn a_loop_back_commits_its_fields() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(89);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        state.gate_pending = true;
        workflow::save_state(&state).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.base_branch = Some("workspace/concurrent".to_string());
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        prepare_loop_back_to_code(
            root,
            &mut state,
            FixType::GapsOnly,
            None,
            None,
            LoopBackReason::GateResponse,
            false,
        )
        .unwrap();

        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.base_branch.as_deref(),
            Some("workspace/concurrent"),
            "the concurrent write is kept"
        );
        assert_eq!(after.stage, Stage::Code);
        assert!(!after.gate_pending);
        assert_eq!(after.code_fix, Some(FixType::GapsOnly));
    }

    // ---- GATE-01 / U7: the relaunch note leaves with its stage ----

    /// The relaunch note the rows below seed: a newline and a tab, so a clear
    /// that kept part of it, or a control that lost part of it, shows.
    const RELAUNCH_NOTE: &str = "relaunch note:\n\tkeep the stage's scope";

    /// A Codex run of `phase` at `root`, at `stage`, in supervise mode, holding
    /// [`RELAUNCH_NOTE`] as its relaunch note. Codex is a capture-shape agent,
    /// so a launch spends no delivery canary.
    fn noted_state(root: &Path, phase: PhaseId, stage: Stage) -> State {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = stage;
        state.relaunch_note = Some(RELAUNCH_NOTE.to_string());
        state
    }

    /// The prompt a no-override launch of `state` gives Codex: the builder a
    /// resume or failover replay uses.
    fn default_prompt(state: &State) -> String {
        let codex = devflow_core::agents::driver_for(AgentKind::Codex);
        crate::pipeline_launch::default_stage_prompt(state, codex.as_ref())
    }

    /// Whether `prompt` carries a relaunch-note block at all.
    fn has_relaunch_block(prompt: &str) -> bool {
        prompt.contains(devflow_core::prompt::RELAUNCH_NOTE_INTRODUCTION)
            || prompt.contains("OPERATOR NOTE")
    }

    /// U7: `relaunch_note` is `None` once the run leaves the stage it was given
    /// for, on each production way out at this wave: `transition` (both of its
    /// commits: the ordinary move and the `--until` halt), the gap-closure
    /// route's `transition` from Validate to Plan (52-27), the Validate
    /// loop-back to Code (`prepare_loop_back_to_code`, which does not call
    /// `transition`) and `finish_run`. Controls, so each cleared assertion can
    /// fail: a stop and resume at the same stage keeps the note, and a Code
    /// state saved and reloaded with no stage change keeps it in the builder the
    /// Validate row asserts on.
    #[test]
    fn leaving_the_relaunched_stage_clears_the_relaunch_note() {
        const NAME: &str =
            "pipeline_gate::tests::leaving_the_relaunched_stage_clears_the_relaunch_note";
        enter_path_isolated_child!(NAME, waiting_codex_dir());

        // `transition` out of Plan and out of Code, each launching the next stage.
        for (number, from, to) in [
            (5280, Stage::Plan, Stage::Code),
            (5281, Stage::Code, Stage::Validate),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let phase = PhaseId::new(number);
            let mut state = noted_state(dir.path(), phase, from);
            workflow::save_state(&state).unwrap();
            let result = transition(dir.path(), &mut state, to);
            let moved = workflow::load_state(dir.path(), phase).unwrap();
            result.unwrap();
            assert_eq!(moved.stage, to);
            assert_eq!(
                moved.relaunch_note, None,
                "{from} -> {to}: the transition clears the relaunch note"
            );
            assert!(
                !has_relaunch_block(&default_prompt(&moved)),
                "{from} -> {to}: the {to} intent carries no relaunch note"
            );
        }

        // Validate -> Plan, the gap-closure route's way out of Validate (52-27):
        // a state at Validate with the note (as a rejected Validate stage-failure
        // gate's relaunch leaves it) and the gap-closure marker set.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5287);
        let mut state = noted_state(dir.path(), phase, Stage::Validate);
        state.gap_closure_pass = true;
        workflow::save_state(&state).unwrap();
        let result = transition(dir.path(), &mut state, Stage::Plan);
        let moved = workflow::load_state(dir.path(), phase).unwrap();
        result.unwrap();
        assert_eq!(moved.stage, Stage::Plan);
        assert_eq!(
            moved.relaunch_note, None,
            "validate -> plan: the gap route's transition clears the relaunch note"
        );
        assert!(
            !has_relaunch_block(&default_prompt(&moved)),
            "validate -> plan: the gaps Plan intent carries no relaunch note"
        );

        // Validate -> Code through the loop-back, which does not call `transition`.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5282);
        let mut state = noted_state(dir.path(), phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        let prompt = prepare_loop_back_to_code(
            dir.path(),
            &mut state,
            FixType::GapsOnly,
            None,
            None,
            LoopBackReason::GateResponse,
            false,
        )
        .unwrap();
        let looped = workflow::load_state(dir.path(), phase).unwrap();
        assert_eq!(looped.stage, Stage::Code);
        assert_eq!(
            looped.relaunch_note, None,
            "the loop-back to Code clears Validate's relaunch note"
        );
        assert!(
            !has_relaunch_block(&prompt),
            "the loop-back's own prompt holds no relaunch note:\n{prompt}"
        );
        assert!(
            !has_relaunch_block(&default_prompt(&looped)),
            "a replay of the fix pass carries no relaunch note"
        );

        // `finish_run` from Validate.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5283);
        let mut state = noted_state(dir.path(), phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        finish_run(dir.path(), &mut state, test_permit()).unwrap();
        let finished = workflow::load_state(dir.path(), phase).unwrap();
        assert!(finished.finished, "the run finished");
        assert_eq!(
            finished.relaunch_note, None,
            "the run's end clears the note"
        );

        // The `--until` halt, `transition`'s early-return commit.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5284);
        let mut state = noted_state(dir.path(), phase, Stage::Plan);
        state.stop_until = Some(Stage::Plan);
        workflow::save_state(&state).unwrap();
        transition(dir.path(), &mut state, Stage::Code).unwrap();
        let halted = workflow::load_state(dir.path(), phase).unwrap();
        assert!(halted.stopped, "the --until halt fired");
        let finished_event = devflow_core::events::last_event_of_kind_for_phase(
            dir.path(),
            phase,
            "workflow_finished",
        )
        .expect("the halt emits workflow_finished");
        assert_eq!(finished_event["reason"], "stopped_at", "{finished_event}");
        assert_eq!(
            halted.relaunch_note, None,
            "the --until halt clears the note"
        );

        // Control: a stop and resume at Plan, with no transition, keeps it.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5285);
        let mut state = noted_state(dir.path(), phase, Stage::Plan);
        state.stopped = true;
        state.stop_reason = Some("stopped by the operator".to_string());
        workflow::save_state(&state).unwrap();
        let result = crate::pipeline_launch::resume(dir.path(), phase, None);
        let resumed = workflow::load_state(dir.path(), phase).unwrap();
        result.unwrap();
        assert_eq!(resumed.stage, Stage::Plan);
        assert_eq!(
            resumed.relaunch_note.as_deref(),
            Some(RELAUNCH_NOTE),
            "control: a stop and resume keeps the note"
        );
        assert!(
            default_prompt(&resumed).contains(RELAUNCH_NOTE),
            "control: the relaunched Plan intent carries the note"
        );

        // Control: Code to Code. A relaunched fix pass, saved and reloaded with
        // no stage change, keeps the note in the builder the Validate row reads.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5286);
        let mut state = noted_state(dir.path(), phase, Stage::Code);
        state.code_fix = Some(FixType::GapsOnly);
        workflow::save_state(&state).unwrap();
        let reloaded = workflow::load_state(dir.path(), phase).unwrap();
        assert_eq!(reloaded.relaunch_note.as_deref(), Some(RELAUNCH_NOTE));
        let prompt = default_prompt(&reloaded);
        assert!(
            prompt.contains(RELAUNCH_NOTE)
                && prompt.contains(devflow_core::prompt::RELAUNCH_NOTE_INTRODUCTION),
            "control: the Code intent keeps the note:\n{prompt}"
        );
    }

    /// One write of `State.stage` the stage-write scan found: the file, the
    /// 1-based line, the function it sits in, and the receiver written through.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct StageWrite {
        file: String,
        line: usize,
        function: String,
        receiver: String,
    }

    /// The stage writes in one file's `source`, under the scan's rule: only the
    /// text before the test-module marker counts, each line from its first
    /// `//` is dropped, and a hit is `\b([A-Za-z_]\w*)\.stage\s*=(?![=>])`,
    /// matched by hand, whose receiver is not `spec`.
    ///
    /// Limits: a write through a struct literal (`State { stage, .. }`),
    /// `std::mem::replace(&mut s.stage, ..)` or a `&mut s.stage` borrow is not
    /// seen, and a `//` inside a string literal ends that line's scanned text
    /// early.
    fn stage_writes_in(file: &str, source: &str) -> Vec<StageWrite> {
        const TEST_MODULE_MARKER: &str = "\n#[cfg(test)]\nmod tests {";
        const FIELD: &str = ".stage";
        let non_test = source
            .find(TEST_MODULE_MARKER)
            .map_or(source, |at| &source[..at]);
        let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        let mut function = String::new();
        let mut writes = Vec::new();
        for (index, raw_line) in non_test.lines().enumerate() {
            let line = raw_line.find("//").map_or(raw_line, |at| &raw_line[..at]);
            if let Some(at) = line.find("fn ") {
                let name: String = line[at + 3..]
                    .chars()
                    .take_while(|character| character.is_alphanumeric() || *character == '_')
                    .collect();
                if !name.is_empty() && (at == 0 || !is_word(line.as_bytes()[at - 1])) {
                    function = name;
                }
            }
            let bytes = line.as_bytes();
            let mut from = 0;
            while let Some(offset) = line[from..].find(FIELD) {
                let dot = from + offset;
                from = dot + FIELD.len();
                let start = (0..dot)
                    .rev()
                    .take_while(|&at| is_word(bytes[at]))
                    .last()
                    .unwrap_or(dot);
                let receiver = &line[start..dot];
                let starts_like_an_identifier = receiver
                    .bytes()
                    .next()
                    .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_');
                let mut after = from;
                while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                    after += 1;
                }
                let assigns = bytes.get(after) == Some(&b'=')
                    && !matches!(bytes.get(after + 1), Some(b'=') | Some(b'>'));
                if starts_like_an_identifier && assigns && receiver != "spec" {
                    writes.push(StageWrite {
                        file: file.to_string(),
                        line: index + 1,
                        function: function.clone(),
                        receiver: receiver.to_string(),
                    });
                }
            }
        }
        writes
    }

    /// Every `.rs` file below `dir`, recursively, sorted.
    fn rust_files_under(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }

    /// U7's sweep pinned (V2): the only production writes of `State.stage`
    /// under `crates/devflow-cli/src` and `crates/devflow-core/src` are
    /// `enter_stage`'s (the advance `transition` and a resume past a fired
    /// `--until` cap share) and `prepare_loop_back_to_code`'s, each of which
    /// clears the relaunch note in the same commit. A plan that adds a third write
    /// fails here and must add that write's clear site. The rule and its limits
    /// are on [`stage_writes_in`]; `State::stage` stays `pub` (published core).
    #[test]
    fn state_stage_is_written_only_by_transition_and_the_code_loop_back() {
        // Controls: any receiver name counts; comments, `spec.stage`, a
        // comparison, a match arm and a `let stage` local do not.
        let planted = "fn planted() {\n    persisted.stage = Stage::Plan;\n}\n";
        assert_eq!(
            stage_writes_in("planted.rs", planted),
            vec![StageWrite {
                file: "planted.rs".to_string(),
                line: 2,
                function: "planted".to_string(),
                receiver: "persisted".to_string(),
            }]
        );
        for control in [
            "    // state.stage = to\n",
            "    spec.stage = a;\n",
            "    if a.stage == b {}\n",
            "    x if x != state.stage => {}\n",
            "    let stage = Stage::Code;\n",
        ] {
            assert_eq!(
                stage_writes_in("control.rs", control),
                Vec::new(),
                "not a stage write: {control:?}"
            );
        }
        // Control: the test-module split. A write after the marker is test code.
        let with_tests = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() { s.stage = x; }\n}\n";
        assert_eq!(stage_writes_in("split.rs", with_tests), Vec::new());

        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut writes = Vec::new();
        for crate_src in [manifest.join("src"), manifest.join("../devflow-core/src")] {
            for file in rust_files_under(&crate_src) {
                let source = std::fs::read_to_string(&file).unwrap();
                let name = file
                    .strip_prefix(manifest)
                    .unwrap_or(&file)
                    .display()
                    .to_string();
                writes.extend(stage_writes_in(&name, &source));
            }
        }
        let functions: Vec<(&str, &str)> = writes
            .iter()
            .map(|write| (write.file.as_str(), write.function.as_str()))
            .collect();
        assert_eq!(
            functions,
            vec![
                ("src/pipeline_gate.rs", "enter_stage"),
                ("src/pipeline_gate.rs", "prepare_loop_back_to_code"),
            ],
            "every production write of State.stage, each needing a relaunch_note clear: {writes:#?}"
        );
    }

    /// One emission of `"workflow_finished"` in a file's non-test text, or a constant
    /// naming it: the file, the function it sits in, and the text from the literal to
    /// the end of its statement.
    #[derive(Debug, Clone)]
    struct FinishedSite {
        file: String,
        function: String,
        payload: String,
        constant: bool,
    }

    /// The emission sites of `"workflow_finished"` in `source`'s non-test text (the
    /// text before the test-module marker, or the whole file when it has none): each
    /// literal inside the argument list of an `emit(` or `try_emit(` call, the nearest
    /// `emit(` before it with no `;` between them, and each literal on a `const` or
    /// `static` line, recorded as a constant. Any other literal reads the event and is
    /// not a site (R3-C1).
    fn workflow_finished_sites(file: &str, source: &str) -> Vec<FinishedSite> {
        const TEST_MODULE_MARKER: &str = "\n#[cfg(test)]\nmod tests {";
        let literal = concat!("\"workflow", "_finished\"");
        let non_test = source
            .find(TEST_MODULE_MARKER)
            .map_or(source, |at| &source[..at]);
        let mut sites = Vec::new();
        let mut from = 0;
        while let Some(offset) = non_test[from..].find(literal) {
            let at = from + offset;
            from = at + literal.len();
            let before = &non_test[..at];
            let function = before
                .rmatch_indices("fn ")
                .find_map(|(index, _)| {
                    let name: String = before[index + 3..]
                        .chars()
                        .take_while(|character| character.is_alphanumeric() || *character == '_')
                        .collect();
                    let boundary = index == 0
                        || !before.as_bytes()[index - 1].is_ascii_alphanumeric()
                            && before.as_bytes()[index - 1] != b'_';
                    (boundary && !name.is_empty()).then_some(name)
                })
                .unwrap_or_default();
            let line_start = before.rfind('\n').map_or(0, |index| index + 1);
            let line = &before[line_start..];
            let constant = ["const ", "static "]
                .iter()
                .any(|keyword| line.contains(keyword));
            let emitted = before
                .rfind("emit(")
                .is_some_and(|call| !before[call..].contains(';'));
            if !constant && !emitted {
                continue;
            }
            let rest = &non_test[at..];
            let payload = rest[..rest.find(");").unwrap_or(rest.len())].to_string();
            sites.push(FinishedSite {
                file: file.to_string(),
                function,
                payload,
                constant,
            });
        }
        sites
    }

    /// Why `sites` breaks the rule, or nothing when exactly three sites exist,
    /// all in `pipeline_gate.rs`: `finish_run` with reason `finished`,
    /// `transition` with reason `stopped_at` and `end_paused_run` with reason
    /// `paused`, and no constant names the event.
    fn workflow_finished_violations(sites: &[FinishedSite]) -> Vec<String> {
        let mut violations: Vec<String> = sites
            .iter()
            .filter(|site| site.constant)
            .map(|site| format!("a constant names the event: {site:?}"))
            .collect();
        let allowed = |site: &FinishedSite| {
            site.file.ends_with("pipeline_gate.rs")
                && ((site.function == "finish_run"
                    && site.payload.contains(r#""reason": "finished""#))
                    || (site.function == "transition"
                        && site.payload.contains(r#""reason": "stopped_at""#))
                    || (site.function == "end_paused_run"
                        && site.payload.contains(r#""reason": "paused""#)))
        };
        violations.extend(sites.iter().filter(|site| !allowed(site)).map(|site| {
            format!("an emission outside finish_run, the --until halt and the pause halt: {site:?}")
        }));
        let functions: std::collections::BTreeSet<&str> =
            sites.iter().map(|site| site.function.as_str()).collect();
        if sites.len() != 3
            || functions
                != ["end_paused_run", "finish_run", "transition"]
                    .into_iter()
                    .collect()
        {
            violations.push(format!(
                "expected exactly three sites (finish_run, transition, end_paused_run), found {}: {sites:?}",
                sites.len()
            ));
        }
        violations
    }

    /// Every `.rs` file under `dir`, recursively, as (path, text).
    fn rust_sources(dir: &std::path::Path) -> Vec<(String, String)> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).expect("read a source dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(rust_sources(&path));
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push((
                    path.display().to_string(),
                    std::fs::read_to_string(&path).expect("read a source file"),
                ));
            }
        }
        files
    }

    /// D-45 rule 1 beside D-29 and #342: outside test code in both crates' `src/`,
    /// the `"workflow_finished"` literal occurs exactly three times, all in
    /// `pipeline_gate.rs`: in `finish_run` (reason `finished`), in `transition`'s
    /// `--until` halt (reason `stopped_at`) and in `end_paused_run` (reason
    /// `paused`). The tree is walked at test time, so a new file is covered.
    /// Only emissions count: a literal a reader matches on (`wait.rs`) is not a site
    /// (R3-C1). Controls in the same test: a planted fourth emission in another
    /// function, a planted `paused` emission in `transition` and a planted constant
    /// naming the event each report a violation; since the real tree must yield
    /// exactly three sites, a walk that reads no file fails too; and a planted reader
    /// reports none.
    #[test]
    fn workflow_finished_is_emitted_only_by_finish_run_the_until_halt_and_the_pause_halt() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut sites = Vec::new();
        for dir in [manifest.join("src"), manifest.join("../devflow-core/src")] {
            for (file, source) in rust_sources(&dir) {
                sites.extend(workflow_finished_sites(&file, &source));
            }
        }
        let violations = workflow_finished_violations(&sites);
        assert!(violations.is_empty(), "{violations:#?}");

        let emit = concat!("\"workflow", "_finished\"");
        let planted_emit = format!(
            "fn elsewhere() {{\n    events::emit(root, phase, {emit}, json!({{ \"reason\": \"finished\" }}));\n}}\n"
        );
        let mut with_third = sites.clone();
        with_third.extend(workflow_finished_sites(
            "src/pipeline_gate.rs",
            &planted_emit,
        ));
        assert!(
            !workflow_finished_violations(&with_third).is_empty(),
            "control: a fourth emission site is a violation"
        );
        let planted_paused = format!(
            "fn transition() {{\n    events::emit(root, phase, {emit}, json!({{ \"reason\": \"paused\" }}));\n}}\n"
        );
        let mut with_paused_in_transition = sites.clone();
        with_paused_in_transition.extend(workflow_finished_sites(
            "src/pipeline_gate.rs",
            &planted_paused,
        ));
        assert!(
            !workflow_finished_violations(&with_paused_in_transition).is_empty(),
            "control: a paused emission outside end_paused_run is a violation"
        );
        let planted_const = format!("const EVENT: &str = {emit};\n");
        let mut with_const = sites.clone();
        with_const.extend(workflow_finished_sites(
            "src/pipeline_launch.rs",
            &planted_const,
        ));
        assert!(
            !workflow_finished_violations(&with_const).is_empty(),
            "control: a constant naming the event is a violation"
        );
        assert!(
            !workflow_finished_violations(&[]).is_empty(),
            "control: a walk that read no file is a violation"
        );
        let planted_reader = format!(
            "fn classify(event: &str) {{\n    match event {{\n        {emit} => {{}}\n        _ => {{}}\n    }}\n}}\n"
        );
        let mut with_reader = sites.clone();
        with_reader.extend(workflow_finished_sites("src/wait.rs", &planted_reader));
        assert!(
            workflow_finished_violations(&with_reader).is_empty(),
            "control: a reader of the event is not a site: {:#?}",
            workflow_finished_violations(&with_reader)
        );
    }

    /// A permit through the one finish check, over evidence that passes it:
    /// GSD's `passed` with the Validate PASS on HEAD over a clean tree.
    fn test_permit() -> FinishPermit {
        let evidence = crate::pipeline_outcomes::Evidence {
            read: Ok(devflow_core::gsd_reader::StatusReport {
                status: devflow_core::gsd_reader::GsdStatus::Passed,
                route: String::new(),
                next_action: None,
                moved_files: Vec::new(),
            }),
            agent_pass_on_head: true,
            no_pass_cause: None,
        };
        crate::pipeline_outcomes::can_finish(&evidence).expect("the evidence passes can_finish")
    }

    /// 54.3 R2-C1: the `--until` halt's and the pause halt's `workflow_finished` name the
    /// launch that halted, beside their existing fields.
    #[test]
    fn until_halt_and_pause_records_carry_the_launch_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5436);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        state.launch_id = Some("00000000000000d1".to_string());
        workflow::save_state(&state).unwrap();
        transition(root, &mut state, Stage::Code).unwrap();
        let halted =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "workflow_finished")
                .expect("the --until halt ends the run");
        assert_eq!(halted["reason"], "stopped_at", "{halted}");
        assert_eq!(halted["launch_id"], "00000000000000d1", "{halted}");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5437);
        init_repo(root);
        let mut launched = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        launched.stage = Stage::Plan;
        launched.launch_id = Some("00000000000000d2".to_string());
        launched.pause_requested = true;
        workflow::save_state(&launched).unwrap();
        transition(root, &mut launched, Stage::Code).unwrap();
        let paused =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "workflow_finished")
                .expect("the pause halt ends the run");
        assert_eq!(paused["reason"], "paused", "{paused}");
        assert_eq!(paused["launch_id"], "00000000000000d2", "{paused}");
    }

    /// 54.3 R2-C1: the finish record names the launch that finished, beside its existing
    /// fields.
    #[test]
    fn a_finish_record_carries_the_launch_id() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(5432));
        let mut state = noted_state(root, phase, Stage::Validate);
        state.launch_id = Some("00000000000000a1".to_string());
        workflow::save_state(&state).unwrap();
        finish_run(root, &mut state, test_permit()).unwrap();
        let finished = events_named(root, "workflow_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(
            finished[0]["launch_id"], "00000000000000a1",
            "{}",
            finished[0]
        );
        assert_eq!(finished[0]["reason"], "finished", "{}", finished[0]);
        assert_eq!(finished[0]["shipped"], false, "{}", finished[0]);
    }

    /// Waits, with an engaged run token whose stop is requested when `stop`, on a
    /// rate-limit gate at Code whose reset passed an hour ago, so its timer is due on
    /// the first look. Returns how the wait ended, the state after it, and whether an
    /// answer is in the gate's slot.
    fn wait_on_a_due_rate_limit_gate(phase: PhaseId, stop: bool) -> (GateWaitEnd, State, bool) {
        use devflow_core::stop::{StopSource, StopToken};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let reset = epoch_now() - 3600;
        let (opened, registration) = Gates::open_registered(
            root,
            phase,
            Stage::Code,
            GateLabel::rate_limit(Some(reset)),
            "rate limited",
        )
        .unwrap();
        let token = StopToken::for_run();
        if stop {
            token.request_stop(StopSource::Socket);
        }
        let guard = crate::pipeline_launch::StopTokenGuard::engage_token(token);

        let end =
            wait_with_rate_limit_timer(root, &mut state, Stage::Code, &opened.gate_id, 30).unwrap();

        drop(guard);
        let answered = Gates::answer_path(root, phase, Stage::Code, &opened.gate_id).exists();
        registration.finish();
        (end, workflow::load_state(root, phase).unwrap(), answered)
    }

    /// Round-3 suspected item: a stop requested while a rate-limit gate's timer is due
    /// is seen before the timer answers, so a stopped run keeps its one automatic
    /// relaunch. Control: with no stop requested the same due timer spends it and
    /// answers the gate.
    #[test]
    fn a_stop_requested_before_a_due_rate_limit_timer_spends_no_relaunch() {
        let (end, state, answered) = wait_on_a_due_rate_limit_gate(PhaseId::new(5554), true);
        assert!(matches!(end, GateWaitEnd::Stopped), "{end:?}");
        assert!(
            !state.rate_limit_auto_relaunch_used,
            "the stop spent the relaunch"
        );
        assert!(!answered, "the timer answered a stopped run's gate");

        let (end, state, answered) = wait_on_a_due_rate_limit_gate(PhaseId::new(5555), false);
        assert!(matches!(end, GateWaitEnd::Answered(_)), "{end:?}");
        assert!(
            state.rate_limit_auto_relaunch_used,
            "control: the timer spends it"
        );
        assert!(answered, "control: the timer answers the gate");
    }

    /// A rate-limit gate file for phase 1's Code stage, recording `not_before`.
    fn rate_limit_gate(not_before: Option<i64>) -> GateFile {
        GateFile {
            phase: PhaseId::new(1),
            stage: Stage::Code,
            context: String::new(),
            timestamp: String::new(),
            gate_id: "g".to_string(),
            gate_kind: Some(GateKind::RateLimit),
            gsd_status: None,
            not_before,
        }
    }

    /// D-45 rule 5, U8, D-27.2: the armed timer wakes at the gate's not-before
    /// time (reset + margin) whatever the gate timeout, and the gate's lifetime
    /// is the later of the timeout and that wake. The per-poll choice returns a
    /// due wake before it looks at the lifetime, so at equal deadlines the wake
    /// wins. Controls: a spent flag arms nothing (the lifetime is unchanged),
    /// and with no armed wake the same `now` returns the lifetime, so the
    /// wake-first row is one that can fail.
    #[test]
    fn the_timer_wakes_at_reset_plus_margin_whatever_the_gate_timeout() {
        const OPENED_AT: i64 = 1_800_000_000;
        const GATE_TIMEOUT: u64 = 600;
        let timeout_end = OPENED_AT + 600;
        let margin = reset_time::RATE_LIMIT_RELAUNCH_MARGIN_SECS;
        let state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Supervise,
            std::path::PathBuf::from("/nonexistent"),
        );
        assert!(!state.rate_limit_auto_relaunch_used);

        // A reset earlier than the gate timeout: the wake is the not-before
        // time, the lifetime is the gate timeout.
        let early = OPENED_AT + 30;
        let gate = rate_limit_gate(Some(early));
        assert_eq!(rate_limit_timer_deadline(&state, &gate), Some(early));
        assert_eq!(
            reset_time::rate_limit_wait_bound(OPENED_AT, early - margin, GATE_TIMEOUT),
            GATE_TIMEOUT
        );
        assert_eq!(
            gate_lifetime_deadline(OPENED_AT, &gate, GATE_TIMEOUT),
            timeout_end
        );
        assert_eq!(
            due_gate_deadline(early, Some(early), timeout_end),
            Some(DueDeadline::Wake),
            "the wake comes at the reset, not when the gate timeout ends"
        );

        // A reset later than the gate timeout: both are the not-before time.
        let late = OPENED_AT + 7200;
        let gate = rate_limit_gate(Some(late));
        assert_eq!(rate_limit_timer_deadline(&state, &gate), Some(late));
        let lifetime = gate_lifetime_deadline(OPENED_AT, &gate, GATE_TIMEOUT);
        assert_eq!(lifetime, late);

        // U8: at a `now` equal to both, the wake wins; before both, neither.
        assert_eq!(
            due_gate_deadline(late, Some(late), lifetime),
            Some(DueDeadline::Wake)
        );
        assert_eq!(due_gate_deadline(late - 1, Some(late), lifetime), None);
        // Control: at the same `now` with no armed wake, the lifetime.
        assert_eq!(
            due_gate_deadline(late, None, lifetime),
            Some(DueDeadline::Lifetime)
        );

        // A spent flag arms nothing; the lifetime is unchanged.
        let mut spent = state.clone();
        spent.rate_limit_auto_relaunch_used = true;
        assert_eq!(rate_limit_timer_deadline(&spent, &gate), None);
        assert_eq!(gate_lifetime_deadline(OPENED_AT, &gate, GATE_TIMEOUT), late);

        // Neither a gate with no reset time nor another kind arms a timer, and
        // another kind's lifetime is the plain gate timeout.
        assert_eq!(
            rate_limit_timer_deadline(&state, &rate_limit_gate(None)),
            None
        );
        let mut other = rate_limit_gate(Some(early));
        other.gate_kind = Some(GateKind::StageFailure);
        assert_eq!(rate_limit_timer_deadline(&state, &other), None);
        let mut other_late = rate_limit_gate(Some(late));
        other_late.gate_kind = Some(GateKind::StageFailure);
        assert_eq!(
            gate_lifetime_deadline(OPENED_AT, &other_late, GATE_TIMEOUT),
            timeout_end
        );
    }

    /// GSD 1.22's `phase.complete` reply when it updated ROADMAP.md and
    /// STATE.md and pruned nothing.
    const PHASE_COMPLETE_REPLY: &str = r#"{"roadmap_updated":true,"state_updated":true,"requirements_updated":false,"auto_pruned":false}"#;

    /// GSD's `roadmap.update-plan-progress` reply when it rewrote the Progress row.
    const PROGRESS_UPDATE_REPLY: &str = r#"{"updated":true}"#;

    /// GSD's `query planning.inspect` reply for `root` resolving its planning
    /// directory to `planning_root`.
    fn planning_inspect_reply(root: &Path, planning_root: &Path) -> String {
        serde_json::json!({
            "generated_from": { "cwd": root, "planning_root": planning_root }
        })
        .to_string()
    }

    /// The position of the last `name` event in `root`'s event log.
    fn last_event_position(root: &Path, name: &str) -> Option<usize> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .enumerate()
            .filter_map(|(index, line)| {
                serde_json::from_str::<serde_json::Value>(line)
                    .ok()
                    .map(|event| (index, event))
            })
            .filter(|(_, event)| event["event"] == name)
            .map(|(index, _)| index)
            .last()
    }

    /// D-10: a finished run asks GSD to mark the phase complete and commits
    /// the files GSD reported writing, through GSD's own tools, in the
    /// evidence root, after `workflow_finished`.
    #[test]
    fn a_finish_runs_gsd_phase_complete_in_the_evidence_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5285);
        let mut state = noted_state(root, phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        let inspect = planning_inspect_reply(root, &root.join(".planning"));
        let gsd = GsdStub::answering(
            root,
            &[
                &inspect,
                PHASE_COMPLETE_REPLY,
                PROGRESS_UPDATE_REPLY,
                r#"{"committed":true,"hash":"abc1234"}"#,
            ],
        );

        finish_run(root, &mut state, test_permit()).unwrap();

        let canonical = root.canonicalize().unwrap();
        let expected = vec![
            (canonical.clone(), "query planning.inspect".to_string()),
            (
                canonical.clone(),
                format!("query phase.complete {phase} --json-errors"),
            ),
            (
                canonical.clone(),
                format!("query roadmap.update-plan-progress {phase} --json-errors"),
            ),
            (
                canonical,
                format!(
                    "query commit docs(phase-{phase}): complete phase execution --json-errors \
                     --files .planning/ROADMAP.md .planning/STATE.md"
                ),
            ),
        ];
        assert_eq!(
            gsd.calls(),
            expected,
            "GSD's planning read, phase.complete, the Progress-row update and commit, in the evidence root"
        );
        let event =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "gsd_phase_complete")
                .expect("the finish records gsd_phase_complete");
        assert_eq!(event["ok"], true, "{event}");
        assert_eq!(event["committed"], true, "{event}");
        assert!(
            last_event_position(root, "workflow_finished")
                < last_event_position(root, "gsd_phase_complete"),
            "gsd_phase_complete comes after workflow_finished"
        );
        assert!(
            workflow::load_state(root, phase).unwrap().finished,
            "the run is finished"
        );
    }

    /// Operator OQ2: opening a gate other than a question gate clears a pending pause
    /// in the commit that sets `gate_pending`, with a `pause_cleared` event.
    #[test]
    fn opening_a_gate_clears_a_pending_pause() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5431);
        let (on_disk, cleared) = with_a_waiter_at_the_gate_of(
            root,
            phase,
            false,
            |state| state.pause_requested = true,
            || {
                (
                    workflow::load_state(root, phase).unwrap(),
                    events_named(root, "pause_cleared"),
                )
            },
        );
        assert!(on_disk.gate_pending, "the gate is pending");
        assert!(!on_disk.pause_requested, "the gate cleared the pause");
        assert_eq!(cleared.len(), 1, "{cleared:?}");
        assert_eq!(cleared[0]["stage"], "code", "{cleared:?}");
        assert_eq!(cleared[0]["reason"], "gate", "{cleared:?}");
    }

    /// D-06, the control for the test above with the gate kind changed: a question
    /// gate, opened the way the `__ask` server opens it, keeps a pending pause.
    #[test]
    fn a_question_gate_keeps_a_pending_pause() {
        use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5432);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.pause_requested = true;
        workflow::save_state(&state).unwrap();
        let option = |id: &str| QuestionOption {
            id: id.to_string(),
            label: id.to_string(),
            description: None,
        };
        let spec = QuestionSpec {
            question_id: devflow_core::question::new_question_id(),
            question: "Pick one".to_string(),
            options: vec![option("one"), option("two")],
            context: None,
            kind: QuestionKind::Decision,
            recommended: None,
        };

        let (_opened, _registration) =
            Gates::open_question_registered(root, phase, Stage::Code, &spec).unwrap();

        assert!(
            workflow::load_state(root, phase).unwrap().pause_requested,
            "a question gate keeps the pending pause"
        );
        assert!(
            !devflow_core::events::has_event_for_phase(root, phase, "pause_cleared"),
            "a question gate clears nothing"
        );
    }

    /// Runs the test `name` in its own child whose `DEVFLOW_GATE_NOTIFY_CMD` writes
    /// the hook's `DEVFLOW_GATE_CONTEXT` to a file, and returns that context. The
    /// parent sets the variable on the child's `Command`, so the child's runner
    /// environment is the only source of the command (D-12).
    fn the_finish_notify_context_from_a_child(name: &str) -> String {
        let sentinels = tempfile::tempdir().unwrap();
        let sentinel = sentinels.path().join("finish-context");
        let cmd = format!(
            "printf '%s' \"$DEVFLOW_GATE_CONTEXT\" > '{}'",
            sentinel.display()
        );
        run_in_a_child(name, Some(&cmd));
        std::fs::read_to_string(&sentinel).expect("the notify command ran")
    }

    /// Finishes a Validate state for `phase` saved with `pause_requested` set as
    /// given.
    fn finish_a_validate_run(root: &Path, phase: PhaseId, pause_requested: bool) {
        let mut state = noted_state(root, phase, Stage::Validate);
        state.pause_requested = pause_requested;
        workflow::save_state(&state).unwrap();
        let inspect = planning_inspect_reply(root, &root.join(".planning"));
        let _gsd = GsdStub::answering(
            root,
            &[
                &inspect,
                PHASE_COMPLETE_REPLY,
                PROGRESS_UPDATE_REPLY,
                r#"{"committed":true,"hash":"abc1234"}"#,
            ],
        );

        finish_run(root, &mut state, test_permit()).unwrap();
    }

    /// D-07: a pause pending when Validate passes loses to the finish, which clears
    /// it with a `pause_cleared` event and says so in the notify context the
    /// operator's hook receives.
    #[test]
    fn a_finish_clears_a_pending_pause_and_says_so() {
        const NAME: &str = "pipeline_gate::tests::a_finish_clears_a_pending_pause_and_says_so";
        if !devflow_core::test_support::in_child_test(NAME) {
            let context = the_finish_notify_context_from_a_child(NAME);
            assert!(
                context.ends_with("; its pending pause was cleared because the run finished"),
                "{context}"
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5433);

        finish_a_validate_run(root, phase, true);

        let after = workflow::load_state(root, phase).unwrap();
        assert!(after.finished, "the run finished");
        assert!(!after.pause_requested, "the finish cleared the pause");
        let cleared = events_named(root, "pause_cleared");
        assert_eq!(cleared.len(), 1, "{cleared:?}");
        assert_eq!(cleared[0]["stage"], "validate", "{cleared:?}");
        assert_eq!(cleared[0]["reason"], "finished", "{cleared:?}");
        assert!(
            last_event_position(root, "pause_cleared")
                < last_event_position(root, "workflow_finished"),
            "the clear precedes the run's end"
        );
    }

    /// The control for the test above with only the request removed: the finish's
    /// notify context is today's text exactly, and nothing is cleared.
    #[test]
    fn a_finish_with_no_pending_pause_says_nothing_of_one() {
        const NAME: &str =
            "pipeline_gate::tests::a_finish_with_no_pending_pause_says_nothing_of_one";
        let phase = PhaseId::new(5434);
        if !devflow_core::test_support::in_child_test(NAME) {
            let context = the_finish_notify_context_from_a_child(NAME);
            assert_eq!(
                context,
                format!(
                    "phase {phase} finished: Validate passed; the worktree and branch are kept"
                )
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        finish_a_validate_run(root, phase, false);

        assert!(
            !devflow_core::events::has_event_for_phase(root, phase, "pause_cleared"),
            "no pending pause, nothing cleared"
        );
    }

    /// Review codex 6: a planning directory GSD resolves under a workstream
    /// scope is refused before any write, so GSD's writer never runs and the
    /// top-level STATE.md the commit would name is untouched.
    #[test]
    fn a_scoped_planning_dir_is_refused_before_phase_complete() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5286);
        let mut state = noted_state(root, phase, Stage::Validate);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/STATE.md"), "# State\n").unwrap();
        let git = |args: &[&str]| {
            let ok = devflow_core::test_support::git_command(root)
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?} failed");
        };
        git(&["add", ".planning/STATE.md"]);
        git(&["commit", "-q", "-m", "state"]);
        let committed = std::fs::read(root.join(".planning/STATE.md")).unwrap();
        workflow::save_state(&state).unwrap();
        let inspect = planning_inspect_reply(root, &root.join(".planning/workstreams/ws1"));
        let gsd = GsdStub::answering(root, &[&inspect]);

        finish_run(root, &mut state, test_permit()).unwrap();

        let calls: Vec<String> = gsd.calls().into_iter().map(|(_, argv)| argv).collect();
        assert_eq!(
            calls,
            vec!["query planning.inspect".to_string()],
            "a scoped planning directory reached GSD's writer"
        );
        let event =
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "gsd_phase_complete")
                .expect("the finish records gsd_phase_complete");
        assert_eq!(event["ok"], false, "{event}");
        assert_eq!(event["failure"], "scoped_planning_dir", "{event}");
        let message = event["message"].as_str().expect("a message");
        assert!(message.contains("./.planning/workstreams/ws1"), "{event}");
        assert!(
            !message.contains(&root.display().to_string()),
            "the event carries an absolute path: {event}"
        );
        assert_eq!(
            std::fs::read(root.join(".planning/STATE.md")).unwrap(),
            committed,
            "a scoped planning directory reached GSD's writer"
        );
        assert!(
            workflow::load_state(root, phase).unwrap().finished,
            "the run is finished"
        );
    }

    /// The last `gsd_phase_complete` event of `phase` at `root`.
    fn completion_event(root: &Path, phase: PhaseId) -> serde_json::Value {
        devflow_core::events::last_event_of_kind_for_phase(root, phase, "gsd_phase_complete")
            .expect("the finish records gsd_phase_complete")
    }

    /// D-10: a refused `phase.complete` (stale verification) is printed and
    /// recorded with GSD's reason and its path-free message, runs no commit
    /// and leaves the run finished. The repository is reached through a
    /// symlink while GSD names the canonical path and its home, so both forms
    /// of each must be replaced (review agy 9).
    #[test]
    fn a_refused_phase_complete_does_not_undo_the_finish() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        let link = tmp.path().join("link");
        std::fs::create_dir_all(real.join(".planning")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let phase = PhaseId::new(5287);
        let mut state = noted_state(&link, phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        let canonical = real.canonicalize().unwrap();
        let inspect = planning_inspect_reply(&canonical, &canonical.join(".planning"));
        let gsd = GsdStub::answering(&link, &[&inspect, "!exit 1"]);
        let home = gsd.home();
        let refusal = serde_json::json!({
            "ok": false,
            "reason": "phase_verification_incomplete",
            "message": format!(
                "Phase {phase} verification is incomplete: Verification is stale — covered \
                 source files changed after the verifier last ran: {}/crates/x.rs (GSD at {}/.claude)",
                canonical.display(),
                home.display()
            ),
        });
        gsd.script_reply(2, &format!("!exit 1\n{refusal}"));

        finish_run(&link, &mut state, test_permit()).unwrap();

        assert!(
            workflow::load_state(&link, phase).unwrap().finished,
            "the run is finished"
        );
        assert_eq!(events_named(&link, "workflow_finished").len(), 1);
        let calls: Vec<String> = gsd.calls().into_iter().map(|(_, argv)| argv).collect();
        assert_eq!(
            calls,
            vec![
                "query planning.inspect".to_string(),
                format!("query phase.complete {phase} --json-errors"),
            ],
            "no commit after a refusal"
        );
        let event = completion_event(&link, phase);
        assert_eq!(event["ok"], false, "{event}");
        assert_eq!(event["failure"], "gsd_reader_nonzero_exit", "{event}");
        assert_eq!(event["reason"], "phase_verification_incomplete", "{event}");
        let message = event["message"].as_str().expect("GSD's message");
        assert!(message.contains("verification is incomplete"), "{event}");
        let text = event.to_string();
        for path in [
            &real,
            &canonical,
            &link,
            &home,
            &home.canonicalize().unwrap(),
        ] {
            assert!(
                !text.contains(&path.display().to_string()),
                "the event carries an absolute path: {event}"
            );
        }
    }

    /// Review agy 9: a GSD commit that fails after a successful
    /// `phase.complete` is recorded as not committed, never as a refusal.
    #[test]
    fn a_failed_gsd_commit_after_phase_complete_is_recorded_as_not_committed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5288);
        let mut state = noted_state(root, phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        let inspect = planning_inspect_reply(root, &root.join(".planning"));
        let _gsd = GsdStub::answering(
            root,
            &[
                &inspect,
                PHASE_COMPLETE_REPLY,
                PROGRESS_UPDATE_REPLY,
                "!exit 1\n{\"ok\":false,\"reason\":\"commit_outside_worktree\",\"message\":\"refused\"}",
            ],
        );

        finish_run(root, &mut state, test_permit()).unwrap();

        assert!(workflow::load_state(root, phase).unwrap().finished);
        let event = completion_event(root, phase);
        let reported_as_refusal =
            format!("a failed commit was reported as a phase.complete refusal: {event}");
        assert_eq!(event["ok"], true, "{reported_as_refusal}");
        assert_eq!(event["committed"], false, "{reported_as_refusal}");
        assert_eq!(
            event["commit_failure"], "gsd_reader_nonzero_exit",
            "{reported_as_refusal}"
        );
    }

    /// Review agy 9: a GSD commit that commits nothing is `committed: false`
    /// with no failure label.
    #[test]
    fn a_gsd_commit_that_commits_nothing_is_recorded_as_not_committed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5289);
        let mut state = noted_state(root, phase, Stage::Validate);
        workflow::save_state(&state).unwrap();
        let inspect = planning_inspect_reply(root, &root.join(".planning"));
        let _gsd = GsdStub::answering(
            root,
            &[
                &inspect,
                PHASE_COMPLETE_REPLY,
                PROGRESS_UPDATE_REPLY,
                r#"{"committed":false,"hash":null,"reason":"nothing_to_commit"}"#,
            ],
        );

        finish_run(root, &mut state, test_permit()).unwrap();

        let event = completion_event(root, phase);
        assert_eq!(event["ok"], true, "{event}");
        assert_eq!(event["committed"], false, "{event}");
        assert_eq!(event["commit_failure"], serde_json::Value::Null, "{event}");
    }

    /// Review agy 9: with no GSD launcher the finish records the failure's
    /// label and no message, so the home it searched never reaches an event.
    #[test]
    fn a_missing_gsd_launcher_at_finish_records_its_label_without_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5290);
        let mut state = noted_state(root, phase, Stage::Validate);
        workflow::save_state(&state).unwrap();

        finish_run(root, &mut state, test_permit()).unwrap();

        let event = completion_event(root, phase);
        assert_eq!(event["ok"], false, "{event}");
        assert_eq!(event["failure"], "gsd_launcher_not_found", "{event}");
        assert_eq!(event["message"], serde_json::Value::Null, "{event}");
        let text = event.to_string();
        assert!(!text.contains("$HOME"), "{event}");
        if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
            assert!(
                !text.contains(&*home.to_string_lossy()),
                "the event carries the home: {event}"
            );
        }
    }
}
