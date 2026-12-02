//! `devflow wait --phase N` (#376): the one primitive an agent loops on to learn of
//! every stop point of a run (D-01). It only reads (D-08): liveness, then the run's
//! state, its open gate and the event log, on a bounded poll, and returns within
//! [`WAIT_BOUND`] with one line and one exit code (D-02, D-04): 0 at an expected stop,
//! 1 at a failure, [`STILL_RUNNING_EXIT_CODE`] while the run is still running (D-03).
//!
//! The exit map for the stops D-03 left open is the operator's (Q1 = A, 2026-12-02): a
//! `stage_failure` gate exits 1, a `devflow stop`ped run exits 0, an abort exits 1.

use crate::commands::{self, PendingGate, RunnerLiveness};
use devflow_core::phase_id::PhaseId;
use devflow_core::state::State;
use devflow_core::workflow;
use std::path::Path;
use std::time::{Duration, Instant};

/// D-02: how long one `wait` may take, under the 10 s after which a harness hands a
/// command back. Fixed: no flag or environment variable reads it.
pub(crate) const WAIT_BOUND: Duration = Duration::from_secs(8);

/// D-03: the exit code of a run still running at the bound (`EX_TEMPFAIL`).
pub(crate) const STILL_RUNNING_EXIT_CODE: i32 = 75;

/// How long `wait` sleeps between polls.
pub(crate) const WAIT_POLL: Duration = Duration::from_millis(500);

/// The one list of a run's stop points (D-10), read by `wait` and by the notify hook
/// sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopKind {
    /// An approval gate whose kind takes an answer.
    GateOpen,
    /// A question gate an agent asked through `devflow_ask`.
    QuestionOpen,
    /// The gate of a failed stage.
    StageFailureGate,
    /// The gate of a rate limit no fallback can take.
    RateLimitGate,
    /// An open gate whose kind cannot be read.
    UnknownGate,
    /// The run finished.
    Finished,
    /// The run halted at its `--until` cap.
    UntilCap,
    /// The run halted at a boundary after `devflow pause`.
    Paused,
    /// The run was stopped by the operator.
    Stopped,
    /// The run stopped for any other recorded reason.
    Failed,
    /// The run was aborted.
    Aborted,
    /// The runner is gone and the run neither finished nor stopped.
    RunnerDead,
}

impl StopKind {
    /// Every stop point, once.
    pub(crate) const ALL: [StopKind; 12] = [
        StopKind::GateOpen,
        StopKind::QuestionOpen,
        StopKind::StageFailureGate,
        StopKind::RateLimitGate,
        StopKind::UnknownGate,
        StopKind::Finished,
        StopKind::UntilCap,
        StopKind::Paused,
        StopKind::Stopped,
        StopKind::Failed,
        StopKind::Aborted,
        StopKind::RunnerDead,
    ];

    /// The exit code `wait` reports this stop with.
    pub(crate) fn exit_code(self) -> i32 {
        0
    }
}

/// What one `wait` reports: the line it prints and the code it exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WaitOutcome {
    /// The process exit code.
    pub(crate) code: i32,
    /// The one line printed to stdout.
    pub(crate) line: String,
}

/// Where a `wait` starts reading the run from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WaitFrom {
    /// The run as it is now: a stop already reached is reported at once (D-05).
    Now,
}

/// Wait until `deadline` for `phase`'s next stop point (D-01..D-04).
pub(crate) fn wait(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    deadline: Instant,
) -> WaitOutcome {
    wait_with(project_root, phase, from, deadline, &mut || {})
}

/// [`wait`] with `between_reads` run after each poll's liveness read and before its
/// state read, so a test can force what happens between the two.
pub(crate) fn wait_with(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    deadline: Instant,
    between_reads: &mut dyn FnMut(),
) -> WaitOutcome {
    let WaitFrom::Now = from;
    loop {
        let liveness = commands::runner_liveness(project_root, phase);
        between_reads();
        let state = workflow::load_state(project_root, phase).ok();
        if let Some(outcome) = classify(project_root, phase, &liveness, state.as_ref()) {
            return outcome;
        }
        if Instant::now() >= deadline {
            return still_running(phase, state.as_ref());
        }
        std::thread::sleep(WAIT_POLL);
    }
}

/// The stop one poll's reads show, `None` while the run is still running.
fn classify(
    project_root: &Path,
    phase: PhaseId,
    liveness: &Result<RunnerLiveness, String>,
    state: Option<&State>,
) -> Option<WaitOutcome> {
    let Ok(RunnerLiveness::Live { .. }) = liveness else {
        return None;
    };
    let state = state.filter(|state| state.gate_pending)?;
    let gate = commands::read_pending_gate(project_root, phase, Some(state.stage));
    let PendingGate::Read { stage, .. } = &gate else {
        return None;
    };
    Some(WaitOutcome {
        code: 0,
        line: format!(
            "phase {phase}: waiting at its {stage} gate — {}",
            commands::gate_answer_clause(&gate, phase)
        ),
    })
}

/// The line and code of a run still running at the deadline (D-03, D-04).
fn still_running(phase: PhaseId, state: Option<&State>) -> WaitOutcome {
    let at = state
        .map(|state| format!(" in {}", state.stage))
        .unwrap_or_default();
    WaitOutcome {
        code: STILL_RUNNING_EXIT_CODE,
        line: format!(
            "phase {phase}: still running{at} — call `devflow wait --phase {phase}` again"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline_gate::{pause_halt_reason, until_halt_reason};
    use crate::pipeline_launch::{
        ADVANCE_STOP_REASON, operator_stop_recorded, runner_exit_code, runner_stop_reason,
    };
    use devflow_core::events;
    use devflow_core::gates::{AnswerRead, GateId, GateKind, GateResponse, Gates};
    use devflow_core::liveness;
    use devflow_core::mode::Mode;
    use devflow_core::stage::Stage;
    use devflow_core::state::AgentKind;
    use devflow_core::stop::StopSource;

    /// A deadline short enough for a test, long enough for two polls.
    const SHORT: Duration = Duration::from_millis(300);

    /// How long a stop already on disk may take to report.
    const AT_ONCE: Duration = Duration::from_secs(2);

    /// A Claude Supervise state for `phase` at `stage`, prepared and neither stopped nor
    /// finished, with `adjust` applied before it is saved.
    fn save_run(root: &Path, phase: PhaseId, stage: Stage, adjust: impl FnOnce(&mut State)) {
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, root.into());
        state.verification_baseline_captured = true;
        state.stage = stage;
        adjust(&mut state);
        workflow::save_state(&state).unwrap();
    }

    /// [`save_run`] with its runner lock claimed in this process, so the run reads live.
    fn live_run(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        adjust: impl FnOnce(&mut State),
    ) -> liveness::Hold {
        save_run(root, phase, stage, adjust);
        liveness::claim_runner_lock(root, phase).expect("hold the runner lock")
    }

    /// `wait` from now with the [`SHORT`] deadline.
    fn wait_short(root: &Path, phase: PhaseId) -> WaitOutcome {
        wait(root, phase, &WaitFrom::Now, Instant::now() + SHORT)
    }

    /// `wait` from now until `deadline`, running `hook` between each poll's liveness and
    /// state reads.
    fn wait_between(
        root: &Path,
        phase: PhaseId,
        deadline: Instant,
        hook: &mut dyn FnMut(),
    ) -> WaitOutcome {
        wait_with(root, phase, &WaitFrom::Now, deadline, hook)
    }

    /// Open a gate of `kind` at `stage`, as a fixture opens one; its id.
    fn gate_of(root: &Path, phase: PhaseId, stage: Stage, kind: GateKind) -> GateId {
        Gates::open_gate(root, phase, stage, kind, "a gate")
            .unwrap()
            .gate_id
    }

    /// A readable gate file at `stage` that records no kind; its id.
    fn kindless_gate(root: &Path, phase: PhaseId, stage: Stage) -> GateId {
        let id = gate_of(root, phase, stage, GateKind::HumanNeeded);
        let path = Gates::gate_path(root, phase, stage);
        let mut gate: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        gate.as_object_mut().unwrap().remove("gate_kind");
        std::fs::write(&path, serde_json::to_string_pretty(&gate).unwrap()).unwrap();
        id
    }

    /// Record a `gate_fired` for `phase`'s `stage` carrying `gate_id` and `kind`.
    fn gate_fired(root: &Path, phase: PhaseId, stage: Stage, gate_id: &str, kind: &str) {
        events::emit(
            root,
            phase,
            "gate_fired",
            serde_json::json!({
                "stage": stage.to_string(),
                "unexpected": false,
                "context": "ctx",
                "gate_kind": kind,
                "gate_id": gate_id,
            }),
        );
    }

    /// A stopped state's reason the canary refusal writes (`refuse_relaunch`).
    fn refused_relaunch_reason(phase: PhaseId, stage: Stage) -> String {
        format!(
            "the {stage} stage cannot relaunch under claude: the delivery canary recorded for \
             this run refuses it (no canary); run `devflow resume --phase {phase} --agent \
             <other>` to continue on another agent"
        )
    }

    /// The approve and reject commands of `gate_id` at `stage`, as the clause renders them.
    fn names_approve_and_reject(line: &str, phase: PhaseId, stage: Stage, gate_id: &GateId) {
        let target = format!("{phase} --stage {stage} --gate-id {gate_id}");
        assert!(
            line.contains(&format!("devflow gate approve {target}")),
            "{line}"
        );
        assert!(
            line.contains(&format!("devflow gate reject {target}")),
            "{line}"
        );
    }

    #[test]
    fn an_open_approval_gate_returns_zero_with_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7601));
        let _hold = live_run(root, phase, Stage::Validate, |s| s.gate_pending = true);
        let id = gate_of(root, phase, Stage::Validate, GateKind::HumanNeeded);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            outcome.line.starts_with(&format!("phase {phase}: ")),
            "{}",
            outcome.line
        );
        names_approve_and_reject(&outcome.line, phase, Stage::Validate, &id);
    }

    /// A question gate at `stage` offering `budget-30` and `budget-120`, its waiter
    /// registration held.
    fn open_question(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> (
        devflow_core::gates::OpenedGate,
        devflow_core::gates::WaiterRegistration,
    ) {
        use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
        let option = |id: &str| QuestionOption {
            id: id.to_string(),
            label: id.to_string(),
            description: None,
        };
        let spec = QuestionSpec {
            question_id: devflow_core::question::new_question_id(),
            question: "Pick a budget".to_string(),
            options: vec![option("budget-30"), option("budget-120")],
            context: None,
            kind: QuestionKind::Decision,
            recommended: None,
        };
        Gates::open_question_registered(root, phase, stage, &spec).unwrap()
    }

    #[test]
    fn an_open_question_gate_returns_zero_naming_gate_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7602));
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let (question, registration) = open_question(root, phase, Stage::Code);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            outcome.line.contains(&format!(
                "devflow gate answer {phase} --stage code --gate-id {}",
                question.gate_id
            )),
            "{}",
            outcome.line
        );
        registration.finish();
    }

    #[test]
    fn the_question_answer_wait_prints_runs_verbatim_with_an_old_gate_at_another_stage() {
        use clap::Parser as _;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7603));
        let old = gate_of(root, phase, Stage::Plan, GateKind::StageFailure);
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let (question, registration) = open_question(root, phase, Stage::Code);
        let outcome = wait(root, phase, &WaitFrom::Now, Instant::now() + SHORT);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        let command = outcome
            .line
            .split('`')
            .find(|part| part.starts_with("devflow gate answer "))
            .unwrap_or_else(|| panic!("no answer command: {}", outcome.line))
            .replace("(--option <id> | --text <answer>)", "--option budget-120");
        let parsed = |command: &str| {
            let cli =
                crate::Cli::try_parse_from(command.split_whitespace()).expect("the command parses");
            let crate::Command::Gate {
                action:
                    crate::GateCmd::Answer {
                        phase,
                        stage,
                        gate_id,
                        option,
                        text,
                        ..
                    },
            } = cli.command
            else {
                panic!("not a gate answer: {command}");
            };
            (
                phase,
                stage,
                gate_id,
                crate::answer_choice(option, text).unwrap(),
            )
        };
        // Failing direction: the same command without its stage is refused.
        let (p, stage, gate_id, choice) = parsed(&command.replace(" --stage code", ""));
        let refused = crate::commands::gate_answer_report(root, p, stage, &gate_id, &choice)
            .expect_err("an answer without its stage is refused")
            .to_string();
        assert!(refused.contains("has several open gates"), "{refused}");

        let (p, stage, gate_id, choice) = parsed(&command);
        crate::commands::gate_answer_report(root, p, stage, &gate_id, &choice)
            .expect("the printed answer is accepted");
        assert!(
            matches!(
                Gates::read_answer(root, phase, Stage::Code, &question.gate_id),
                AnswerRead::Bound(_)
            ),
            "the question was not answered"
        );
        assert_eq!(
            Gates::read_answer(root, phase, Stage::Plan, &old),
            AnswerRead::None,
            "the printed answer answered the Plan gate"
        );
        registration.finish();
    }

    #[test]
    fn a_stage_failure_gate_returns_one_naming_its_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7604));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let id = gate_of(root, phase, Stage::Code, GateKind::StageFailure);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        names_approve_and_reject(&outcome.line, phase, Stage::Code, &id);
    }

    #[test]
    fn a_rate_limit_gate_returns_one_naming_its_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7605));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let id = gate_of(root, phase, Stage::Code, GateKind::RateLimit);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        names_approve_and_reject(&outcome.line, phase, Stage::Code, &id);
    }

    #[test]
    fn a_kindless_gate_file_takes_its_kind_from_the_gate_fired_with_its_id() {
        for (kind, code) in [("stage_failure", 1), ("human_needed", 0)] {
            let dir = tempfile::tempdir().unwrap();
            let (root, phase) = (dir.path(), PhaseId::new(7606));
            let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
            let id = kindless_gate(root, phase, Stage::Code);
            gate_fired(root, phase, Stage::Code, id.as_str(), kind);
            let outcome = wait_short(root, phase);
            assert_eq!(outcome.code, code, "{kind}: {}", outcome.line);
            assert!(
                !outcome.line.contains("kind could not be read"),
                "{}",
                outcome.line
            );
        }
    }

    #[test]
    fn a_gate_fired_for_another_gate_id_lends_no_kind() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7607));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let replaced = GateId::new();
        let _id = kindless_gate(root, phase, Stage::Code);
        gate_fired(root, phase, Stage::Code, replaced.as_str(), "human_needed");
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("kind could not be read"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn an_unreadable_gate_file_is_an_unknown_gate() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7608));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let path = Gates::gate_path(root, phase, Stage::Code);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        gate_fired(
            root,
            phase,
            Stage::Code,
            GateId::new().as_str(),
            "human_needed",
        );
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("kind could not be read"),
            "{}",
            outcome.line
        );
        assert!(
            !outcome.line.contains("devflow gate approve"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn an_open_gate_whose_kind_cannot_be_recovered_returns_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7609));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let id = kindless_gate(root, phase, Stage::Code);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("kind could not be read"),
            "{}",
            outcome.line
        );
        let clause = crate::commands::gate_answer_clause(
            &PendingGate::Read {
                stage: Stage::Code,
                kind: None,
                gate_id: id.to_string(),
            },
            phase,
        );
        assert!(outcome.line.ends_with(&clause), "{}", outcome.line);
    }

    #[test]
    fn a_gate_whose_answer_is_on_disk_is_still_running() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7610));
        let _hold = live_run(root, phase, Stage::Validate, |s| s.gate_pending = true);
        let id = gate_of(root, phase, Stage::Validate, GateKind::HumanNeeded);
        let before = wait_short(root, phase);
        assert_eq!(before.code, 0, "control: {}", before.line);
        assert!(
            before.line.contains(id.as_str()),
            "control: {}",
            before.line
        );
        Gates::answer(
            root,
            phase,
            Stage::Validate,
            &id,
            &GateResponse {
                approved: true,
                abort: false,
                note: None,
                responded_by: Some("test".into()),
            },
        )
        .unwrap();
        let after = wait_short(root, phase);
        assert_eq!(after.code, STILL_RUNNING_EXIT_CODE, "{}", after.line);
        assert!(!after.line.contains(id.as_str()), "{}", after.line);
    }

    #[test]
    fn a_plain_wait_with_the_runner_held_after_its_claim_does_not_report_the_answered_gate() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path().to_path_buf(), PhaseId::new(7611));
        let _hold = live_run(&root, phase, Stage::Validate, |_| {});
        let probe = std::sync::Arc::new(crate::pipeline_gate::ClaimProbe::default());
        let runner = {
            let (root, probe) = (root.clone(), std::sync::Arc::clone(&probe));
            std::thread::spawn(move || {
                crate::pipeline_gate::CLAIM_PROBE.set(Some(probe));
                let mut state = workflow::load_state(&root, phase).unwrap();
                let _ = crate::pipeline_gate::run_gate_with_timeout(
                    &root,
                    &mut state,
                    Stage::Validate,
                    GateKind::HumanNeeded,
                    "sign off",
                    30,
                );
            })
        };
        let gate_path = Gates::gate_path(&root, phase, Stage::Validate);
        let opened = Instant::now();
        while !(gate_path.exists() && workflow::load_state(&root, phase).unwrap().gate_pending) {
            assert!(
                opened.elapsed() < Duration::from_secs(10),
                "the gate never opened"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let id = GateId::parse(
            &crate::pipeline_gate::read_gate_file(&root, phase, Stage::Validate)
                .unwrap()
                .gate_id,
        )
        .unwrap();
        let before = wait_short(&root, phase);
        assert_eq!(before.code, 0, "control: {}", before.line);
        assert!(
            before.line.contains(id.as_str()),
            "control: {}",
            before.line
        );

        Gates::answer(
            &root,
            phase,
            Stage::Validate,
            &id,
            &GateResponse {
                approved: false,
                abort: true,
                note: Some("end it".into()),
                responded_by: Some("test".into()),
            },
        )
        .unwrap();
        let answered = Instant::now();
        while probe.claimed.load(SeqCst) == 0 {
            assert!(
                answered.elapsed() < Duration::from_secs(10),
                "the runner never claimed"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let held = wait_short(&root, phase);
        probe.already_consumed.fetch_add(1, SeqCst);
        runner.join().unwrap();
        assert!(
            workflow::load_state(&root, phase).is_err()
                || Gates::claim_path(&root, phase, Stage::Validate, &id).exists(),
            "premise: the runner claimed the answer"
        );
        assert_eq!(held.code, STILL_RUNNING_EXIT_CODE, "{}", held.line);
        assert!(!held.line.contains(id.as_str()), "{}", held.line);
    }

    /// Bytes no state parses from.
    const BROKEN_STATE: &str = "{ not a state";

    #[test]
    fn a_state_that_fails_to_load_on_one_poll_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7612));
        save_run(root, phase, Stage::Validate, |_| {});
        let path = workflow::state_path(root, phase);
        let mut polls = 0;
        let outcome = wait_between(root, phase, Instant::now() + AT_ONCE, &mut || {
            polls += 1;
            if polls == 1 {
                std::fs::write(&path, BROKEN_STATE).unwrap();
            } else if polls == 2 {
                save_run(root, phase, Stage::Validate, |s| {
                    s.finished = true;
                    s.stopped = true;
                });
            }
        });
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("finished"), "{}", outcome.line);
    }

    #[test]
    fn a_state_that_never_loads_returns_one_with_its_error() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7613));
        save_run(root, phase, Stage::Validate, |_| {});
        let path = workflow::state_path(root, phase);
        let outcome = wait_between(root, phase, Instant::now() + AT_ONCE, &mut || {
            std::fs::write(&path, BROKEN_STATE).unwrap();
        });
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(outcome.line.contains("does not load"), "{}", outcome.line);
    }

    #[test]
    fn a_finished_run_returns_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7614));
        save_run(root, phase, Stage::Validate, |s| {
            s.finished = true;
            s.stopped = true;
            s.stop_reason = Some(crate::pipeline_gate::FINISHED_STOP_REASON.to_string());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            outcome.line.contains("close the phase out"),
            "{}",
            outcome.line
        );
        assert!(
            outcome
                .line
                .contains(&format!("devflow discard --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_run_at_its_until_cap_returns_zero_naming_resume() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7615));
        save_run(root, phase, Stage::Plan, |s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Plan);
            s.stop_reason = Some(until_halt_reason(Stage::Plan));
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("--until plan"), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow resume --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_paused_run_returns_zero_naming_resume() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7616));
        save_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some(pause_halt_reason(Stage::Code));
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            outcome.line.contains("paused after code"),
            "{}",
            outcome.line
        );
        assert!(
            outcome
                .line
                .contains(&format!("devflow resume --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    /// The stop reason `devflow stop` makes the runner record (SIGTERM from the unit stop).
    fn operator_stop_reason() -> String {
        runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM)))
    }

    #[test]
    fn a_stopped_run_returns_zero_naming_resume() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7617));
        save_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some(operator_stop_reason());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("stopped ("), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow resume --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_run_stopped_by_a_refused_relaunch_returns_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7618));
        let reason = refused_relaunch_reason(phase, Stage::Code);
        save_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some(reason.clone());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("cannot relaunch under claude"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_run_stopped_by_a_failed_resume_launch_returns_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7619));
        save_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some(format!(
                "resume launch failed: resume: phase {phase} was not launched: no manager"
            ));
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("resume launch failed"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_crashed_run_returns_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7620));
        save_run(root, phase, Stage::Code, |_| {});
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(outcome.line.contains("runner is gone"), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow resume --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn an_aborted_run_with_no_state_is_reported_from_the_event_log() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7621));
        events::emit(
            root,
            phase,
            "workflow_aborted",
            serde_json::json!({ "reason": "operator said\u{1b}[31m no" }),
        );
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(outcome.line.contains("aborted"), "{}", outcome.line);
        assert!(outcome.line.contains("operator said"), "{}", outcome.line);
        assert!(!outcome.line.contains('\u{1b}'), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow start --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn no_run_and_no_record_returns_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7622));
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("no run and no record"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn an_operator_stop_during_the_capped_stage_reads_as_stopped_not_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7623));
        save_run(root, phase, Stage::Plan, |s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Plan);
            s.stop_reason = Some(ADVANCE_STOP_REASON.to_string());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("stopped ("), "{}", outcome.line);
        assert!(!outcome.line.contains("--until"), "{}", outcome.line);
    }

    #[test]
    fn a_refused_relaunch_at_the_capped_stage_returns_one_from_wait_and_the_runner() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7624));
        let reason = refused_relaunch_reason(phase, Stage::Plan);
        save_run(root, phase, Stage::Plan, |s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Plan);
            s.stop_reason = Some(reason.clone());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(runner_exit_code(Some(&state)), 1);
    }

    #[test]
    fn a_finish_committed_between_the_liveness_and_state_reads_is_finished() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7625));
        let mut hold = Some(live_run(root, phase, Stage::Validate, |_| {}));
        let outcome = wait_between(root, phase, Instant::now() + AT_ONCE, &mut || {
            if let Some(hold) = hold.take() {
                save_run(root, phase, Stage::Validate, |s| {
                    s.finished = true;
                    s.stopped = true;
                });
                drop(hold);
            }
        });
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("finished"), "{}", outcome.line);
        assert!(!outcome.line.contains("runner is gone"), "{}", outcome.line);
    }

    #[test]
    fn a_pending_gate_whose_file_is_not_written_yet_is_still_running() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7626));
        let _hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        assert!(
            outcome.line.contains("still running in code"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_finished_run_whose_runner_still_holds_its_lock_returns_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7627));
        let _hold = live_run(root, phase, Stage::Validate, |s| {
            s.finished = true;
            s.stopped = true;
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            outcome.line.contains("close the phase out"),
            "{}",
            outcome.line
        );
        assert!(
            outcome.line.ends_with("(its runner is still exiting)"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn an_operator_stopped_run_whose_runner_still_holds_its_lock_returns_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7628));
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some(operator_stop_reason());
        });
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("stopped ("), "{}", outcome.line);
        assert!(
            outcome.line.ends_with("(its runner is still exiting)"),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_run_that_never_stops_returns_75_within_the_bound() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7629));
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let bound = Duration::from_millis(600);
        let started = Instant::now();
        let outcome = wait(root, phase, &WaitFrom::Now, started + bound);
        let elapsed = started.elapsed();
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        assert!(elapsed >= bound, "returned early: {elapsed:?}");
        assert!(
            elapsed < bound + 2 * WAIT_POLL,
            "returned late: {elapsed:?}"
        );
    }

    #[test]
    fn the_wait_bound_is_eight_seconds() {
        assert_eq!(WAIT_BOUND, Duration::from_secs(8));
        assert!(WAIT_BOUND < Duration::from_secs(10));
    }

    #[test]
    fn a_stop_recorded_before_the_follow_starts_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7630));
        save_run(root, phase, Stage::Validate, |s| {
            s.finished = true;
            s.stopped = true;
        });
        let started = Instant::now();
        let outcome = wait(root, phase, &WaitFrom::Now, started + WAIT_BOUND);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(
            started.elapsed() < WAIT_BOUND / 4,
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn waiting_again_at_the_same_gate_reports_it_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7631));
        let _hold = live_run(root, phase, Stage::Validate, |s| s.gate_pending = true);
        let _id = gate_of(root, phase, Stage::Validate, GateKind::HumanNeeded);
        let started = Instant::now();
        let first = wait(root, phase, &WaitFrom::Now, started + WAIT_BOUND);
        let second = wait(root, phase, &WaitFrom::Now, Instant::now() + WAIT_BOUND);
        assert_eq!((first.code, second.code), (0, 0), "{first:?} {second:?}");
        assert_eq!(first.line, second.line);
        assert!(
            started.elapsed() < WAIT_BOUND / 4,
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_follow_whose_deadline_has_passed_still_reports_a_stop() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7632));
        save_run(root, phase, Stage::Validate, |s| {
            s.finished = true;
            s.stopped = true;
        });
        let passed = Instant::now();
        std::thread::sleep(Duration::from_millis(5));
        let outcome = wait(root, phase, &WaitFrom::Now, passed);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
    }

    #[test]
    fn stop_kind_exit_codes_follow_the_operators_map() {
        let codes: Vec<(StopKind, i32)> = StopKind::ALL
            .iter()
            .map(|kind| (*kind, kind.exit_code()))
            .collect();
        assert_eq!(
            codes,
            vec![
                (StopKind::GateOpen, 0),
                (StopKind::QuestionOpen, 0),
                (StopKind::StageFailureGate, 1),
                (StopKind::RateLimitGate, 1),
                (StopKind::UnknownGate, 1),
                (StopKind::Finished, 0),
                (StopKind::UntilCap, 0),
                (StopKind::Paused, 0),
                (StopKind::Stopped, 0),
                (StopKind::Failed, 1),
                (StopKind::Aborted, 1),
                (StopKind::RunnerDead, 1),
            ]
        );
    }

    #[test]
    fn runner_exit_code_and_wait_agree_except_on_an_operator_stop() {
        let cases: [(&str, Box<dyn Fn(&mut State)>, i32, i32); 5] = [
            (
                "finished",
                Box::new(|s: &mut State| {
                    s.finished = true;
                    s.stopped = true;
                }),
                0,
                0,
            ),
            (
                "cap",
                Box::new(|s: &mut State| {
                    s.stopped = true;
                    s.stop_until = Some(Stage::Code);
                    s.stop_reason = Some(until_halt_reason(Stage::Code));
                }),
                0,
                0,
            ),
            (
                "pause",
                Box::new(|s: &mut State| {
                    s.stopped = true;
                    s.stop_reason = Some(pause_halt_reason(Stage::Code));
                }),
                0,
                0,
            ),
            (
                "refused relaunch",
                Box::new(|s: &mut State| {
                    s.stopped = true;
                    s.stop_reason = Some(refused_relaunch_reason(s.phase, Stage::Code));
                }),
                1,
                1,
            ),
            (
                "operator stop",
                Box::new(|s: &mut State| {
                    s.stopped = true;
                    s.stop_reason = Some(operator_stop_reason());
                }),
                1,
                0,
            ),
        ];
        for (what, adjust, runner, waited) in cases {
            let dir = tempfile::tempdir().unwrap();
            let (root, phase) = (dir.path(), PhaseId::new(7633));
            save_run(root, phase, Stage::Code, |s| adjust(s));
            let state = workflow::load_state(root, phase).unwrap();
            assert_eq!(runner_exit_code(Some(&state)), runner, "{what}: runner");
            assert_eq!(wait_short(root, phase).code, waited, "{what}: wait");
            assert_eq!(
                operator_stop_recorded(&state),
                what == "operator stop",
                "{what}: operator stop"
            );
        }
    }
}
