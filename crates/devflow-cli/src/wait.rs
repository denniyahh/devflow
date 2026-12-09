//! `devflow wait --phase N` (#376): the one primitive an agent loops on to learn of
//! every stop point of a run (D-01). It only reads (D-08): liveness, then the run's
//! state, its open gate and the event log, on a bounded poll, and returns within
//! [`WAIT_BOUND`] with one line and one exit code (D-02, D-04): 0 at an expected stop,
//! 1 at a failure, [`STILL_RUNNING_EXIT_CODE`] while the run is still running (D-03).
//!
//! The exit map for the stops D-03 left open is the operator's (Q1 = A, 2026-12-02): a
//! `stage_failure` gate exits 1, a `devflow stop`ped run exits 0, an abort exits 1; a
//! rate-limit gate exits 1 (operator decision 1, 54.3-REVIEWS.md round 2), and so does a
//! gate whose kind cannot be read.
//!
//! Each poll reads liveness first, then the state (C2a), and a terminal state wins over
//! liveness (C2c): a run that finished or stopped is reported with its own code while its
//! runner is still exiting.

use crate::commands::{self, LivenessError, PendingGate, RunnerLiveness};
use crate::pipeline_gate::{
    pause_fired, paused_after, read_gate_file, until_cap_fired, until_halt_reason,
};
use devflow_core::events;
use devflow_core::gates::{GateId, GateKind, Gates, render_gate_context};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::state::State;
use devflow_core::workflow;
use std::path::Path;
use std::time::{Duration, Instant};

/// D-02: how long one `wait` may take by default, under the 10 s after which a harness
/// hands a command back; `wait --for` replaces it for one call (D-00b, #477). The follow
/// inside start, resume and the gate verbs always uses it: no flag or environment
/// variable changes their bound.
pub(crate) const WAIT_BOUND: Duration = Duration::from_secs(8);

/// D-03: the exit code of a run still running at the bound (`EX_TEMPFAIL`).
pub(crate) const STILL_RUNNING_EXIT_CODE: i32 = 75;

/// How long `wait` sleeps between polls.
pub(crate) const WAIT_POLL: Duration = Duration::from_millis(500);

/// The longest stop or abort reason a line carries (T-54.3-05).
const REASON_CHARS: usize = 300;

/// What a line about a terminal state ends with while its runner still holds its lock.
const STILL_EXITING: &str = " (its runner is still exiting)";

/// The one list of a run's stop points (D-10), read by `wait` and by the notify hook
/// sites. Each stop whose hook fires names the test that proves its notification in
/// the test module's `kind_proof`, an exhaustive match a new variant must join.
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
    /// The launch a follow watched was replaced by a later launch.
    Superseded,
}

impl StopKind {
    /// Every stop point, once.
    #[allow(dead_code, reason = "the notify hook sites read it")]
    pub(crate) const ALL: [StopKind; 13] = [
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
        StopKind::Superseded,
    ];

    /// The stop an open approval gate of `kind` is, for `wait` and for the hook the
    /// runner fires as it opens the gate: a question gate is read before this, by
    /// its own path.
    pub(crate) fn of_gate(kind: GateKind) -> StopKind {
        match kind {
            GateKind::StageFailure => StopKind::StageFailureGate,
            GateKind::RateLimit => StopKind::RateLimitGate,
            _ => StopKind::GateOpen,
        }
    }

    /// The exit code `wait` reports this stop with: the operator's map (Q1 = A,
    /// 2026-12-02; round-2 decision 1), and a failure stop is 1 by D-03.
    pub(crate) fn exit_code(self) -> i32 {
        match self {
            StopKind::GateOpen
            | StopKind::QuestionOpen
            | StopKind::Finished
            | StopKind::UntilCap
            | StopKind::Paused
            | StopKind::Stopped => 0,
            StopKind::StageFailureGate
            | StopKind::RateLimitGate
            | StopKind::UnknownGate
            | StopKind::Failed
            | StopKind::Aborted
            | StopKind::RunnerDead
            | StopKind::Superseded => 1,
        }
    }

    /// The stop's stable snake_case name, as an event records it.
    #[allow(dead_code, reason = "the notify hook sites read it")]
    pub(crate) fn name(self) -> &'static str {
        match self {
            StopKind::GateOpen => "gate_open",
            StopKind::QuestionOpen => "question_open",
            StopKind::StageFailureGate => "stage_failure_gate",
            StopKind::RateLimitGate => "rate_limit_gate",
            StopKind::UnknownGate => "unknown_gate",
            StopKind::Finished => "finished",
            StopKind::UntilCap => "until_cap",
            StopKind::Paused => "paused",
            StopKind::Stopped => "stopped",
            StopKind::Failed => "failed",
            StopKind::Aborted => "aborted",
            StopKind::RunnerDead => "runner_dead",
            StopKind::Superseded => "superseded",
        }
    }

    /// Whether the run's notify hook fires at this stop. Not at a dead runner, which has
    /// nothing left to run it, and not at an unknown gate, which is `wait`'s reading of a
    /// gate whose hook the runner fired with the kind it opened it with.
    #[allow(dead_code, reason = "the notify hook sites read it")]
    pub(crate) fn hook_fires(self) -> bool {
        match self {
            StopKind::RunnerDead | StopKind::UnknownGate | StopKind::Superseded => false,
            StopKind::GateOpen
            | StopKind::QuestionOpen
            | StopKind::StageFailureGate
            | StopKind::RateLimitGate
            | StopKind::Finished
            | StopKind::UntilCap
            | StopKind::Paused
            | StopKind::Stopped
            | StopKind::Failed
            | StopKind::Aborted => true,
        }
    }

    /// This stop's outcome with `line`.
    fn outcome(self, line: String) -> WaitOutcome {
        WaitOutcome {
            code: self.exit_code(),
            line,
        }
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
    /// The launch `launch` from `cursor` on, taken before a verb launched or answered
    /// (D-09, D-05); `answered` is the gate that verb just answered.
    After {
        /// The event log position before the launch or answer.
        cursor: LogCursor,
        /// The launch followed; `None` for a state that carries no launch id.
        launch: Option<String>,
        /// The gate the verb answered, never reported back as the stop.
        answered: Option<GateId>,
    },
}

/// What one poll's reads show.
enum Observation {
    /// A stop to report now.
    Stop(WaitOutcome),
    /// A terminal state whose runner still holds its lock or unit: reported once the
    /// runner exits, or at the deadline with [`STILL_EXITING`] (C2c).
    Exiting(WaitOutcome),
    /// Still running, in the stage when the state names one; `slow` when the user
    /// manager did not answer in time (C3).
    Running {
        /// The state's stage, when it was read.
        stage: Option<Stage>,
        /// Whether the liveness read ran out of time.
        slow: bool,
    },
    /// The state file exists and does not load.
    Unloadable(String),
    /// The deadline passed between two reads of a poll after the first (R3-M4).
    Late,
}

/// A read phase of one poll, named to the `on_read` seam at its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadPhase {
    /// The runner lock and, with it free, the user manager and the unit.
    Liveness,
    /// The run's state file.
    State,
    /// The pending gate's file, answer and claim.
    Gate,
    /// The question gate at the state's stage.
    Question,
    /// The event log.
    EventLog,
}

/// The deadline passed between two reads of a poll after the first.
struct Late;

/// One poll's reads: names each read phase to the seam at its start and, in every
/// poll after the first, ends the poll there once the deadline has passed, so no read
/// starts after it (R3-M4). The first poll runs every read it needs, so a stop already
/// reached is reported even with the deadline passed.
struct Reads<'a> {
    deadline: Instant,
    first_poll: bool,
    on_read: &'a mut dyn FnMut(ReadPhase),
}

impl Reads<'_> {
    /// Start `phase`'s read, or [`Late`].
    fn begin(&mut self, phase: ReadPhase) -> Result<(), Late> {
        (self.on_read)(phase);
        self.check()
    }

    /// [`Late`] once the deadline has passed after the first poll.
    fn check(&self) -> Result<(), Late> {
        if !self.first_poll && Instant::now() >= self.deadline {
            Err(Late)
        } else {
            Ok(())
        }
    }
}

/// The bound one systemctl call inside a wait may take at `now`: the time left before
/// `deadline`, at most [`crate::service::SYSTEMCTL_CALL_BOUND`]; `None` once it has
/// passed (C3).
pub(crate) fn call_bound(deadline: Instant, now: Instant) -> Option<Duration> {
    let left = deadline.checked_duration_since(now)?;
    (!left.is_zero()).then(|| left.min(crate::service::SYSTEMCTL_CALL_BOUND))
}

/// Wait until `deadline` for `phase`'s next stop point (D-01..D-04).
pub(crate) fn wait(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    deadline: Instant,
) -> WaitOutcome {
    wait_with(project_root, phase, from, deadline, &mut |_| {})
}

/// [`wait`] with `on_read` called at the start of each read phase, so a test can force
/// what happens between reads.
pub(crate) fn wait_with(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    deadline: Instant,
    on_read: &mut dyn FnMut(ReadPhase),
) -> WaitOutcome {
    wait_noting(project_root, phase, from, deadline, on_read, &mut |note| {
        eprintln!("{note}");
    })
}

/// What the poll loop carries from one poll to the next.
#[derive(Default)]
struct Carried {
    /// Consecutive polls whose state did not load.
    failed_loads: u32,
    /// The last load error.
    load_error: Option<String>,
    /// The last stage a state named.
    last_stage: Option<Stage>,
    /// Whether the last liveness read ran out of time.
    slow: bool,
    /// A terminal stop whose runner was still exiting, as of the latest poll.
    exiting: Option<WaitOutcome>,
}

impl Carried {
    /// What to report when the deadline has passed with no stop found: the terminal stop
    /// still exiting, a state that did not load, or still running.
    fn at_deadline(&self, phase: PhaseId) -> WaitOutcome {
        if let Some(outcome) = &self.exiting {
            return WaitOutcome {
                line: format!("{}{STILL_EXITING}", outcome.line),
                ..outcome.clone()
            };
        }
        if let Some(error) = self.load_error.as_deref().filter(|_| self.failed_loads > 0) {
            return unloadable(phase, error);
        }
        still_running(phase, self.last_stage, self.slow)
    }
}

/// [`wait_with`] handing the user manager's note to `on_note`, at most once per wait.
/// Every poll is classified before the deadline is looked at; the sleep between polls
/// is clamped to the time left (R3-M4).
fn wait_noting(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    deadline: Instant,
    on_read: &mut dyn FnMut(ReadPhase),
    on_note: &mut dyn FnMut(&str),
) -> WaitOutcome {
    let mut carried = Carried::default();
    let mut noted = false;
    let mut reads = Reads {
        deadline,
        first_poll: true,
        on_read,
    };
    loop {
        let observation = match reads.begin(ReadPhase::Liveness) {
            Err(Late) => Observation::Late,
            Ok(()) => {
                let (liveness, note) =
                    commands::runner_liveness_within(project_root, phase, &mut || {
                        call_bound(deadline, Instant::now())
                    });
                if let Some(note) = note.filter(|_| !noted) {
                    on_note(&note);
                    noted = true;
                }
                observe(project_root, phase, from, &liveness, &mut reads)
            }
        };
        let at_deadline = Instant::now() >= deadline;
        match observation {
            Observation::Stop(outcome) => return outcome,
            Observation::Late => return carried.at_deadline(phase),
            Observation::Exiting(outcome) => {
                carried.failed_loads = 0;
                carried.exiting = Some(outcome);
            }
            Observation::Running { stage, slow } => {
                carried.failed_loads = 0;
                carried.exiting = None;
                carried.last_stage = stage.or(carried.last_stage);
                carried.slow = slow;
            }
            Observation::Unloadable(error) => {
                carried.exiting = None;
                carried.failed_loads += 1;
                if carried.failed_loads >= 2 {
                    return unloadable(phase, &error);
                }
                carried.load_error = Some(error);
            }
        }
        if at_deadline {
            return carried.at_deadline(phase);
        }
        reads.first_poll = false;
        std::thread::sleep(WAIT_POLL.min(deadline.saturating_duration_since(Instant::now())));
    }
}

/// The line of a state file that does not load.
fn unloadable(phase: PhaseId, error: &str) -> WaitOutcome {
    WaitOutcome {
        code: 1,
        line: format!(
            "phase {phase}: its state file does not load ({error}); remove it with \
             `devflow discard --phase {phase}`"
        ),
    }
}

/// One poll's observation from `liveness`, read first, and the reads after it.
fn observe(
    project_root: &Path,
    phase: PhaseId,
    from: &WaitFrom,
    liveness: &Result<RunnerLiveness, LivenessError>,
    reads: &mut Reads<'_>,
) -> Observation {
    let observed = match from {
        WaitFrom::Now => observe_reads(project_root, phase, liveness, reads),
        WaitFrom::After {
            cursor,
            launch,
            answered,
        } => follow_reads(
            project_root,
            phase,
            Followed {
                cursor,
                launch: launch.as_deref(),
                answered: answered.as_ref(),
            },
            liveness,
            reads,
        ),
    };
    observed.unwrap_or(Observation::Late)
}

/// Whether `liveness` shows the runner holding its lock or its unit stopping.
fn runner_held(liveness: &Result<RunnerLiveness, LivenessError>) -> bool {
    matches!(
        liveness,
        Ok(RunnerLiveness::Live { .. } | RunnerLiveness::Stopping { .. })
    )
}

/// `outcome` now, or held as [`Observation::Exiting`] while the runner still holds its
/// lock or unit (C2c).
fn once_exited(held: bool, outcome: WaitOutcome) -> Observation {
    if held {
        Observation::Exiting(outcome)
    } else {
        Observation::Stop(outcome)
    }
}

/// [`observe`] from now, ended by [`Late`] between two reads.
fn observe_reads(
    project_root: &Path,
    phase: PhaseId,
    liveness: &Result<RunnerLiveness, LivenessError>,
    reads: &mut Reads<'_>,
) -> Result<Observation, Late> {
    reads.begin(ReadPhase::State)?;
    if !workflow::state_path(project_root, phase).exists() {
        reads.begin(ReadPhase::EventLog)?;
        // C2c: the record is read before the lock, so an abort whose runner still holds
        // it is an abort; like every terminal stop it is held until the runner exits.
        if let Some(outcome) = recorded_end(project_root, phase, reads)? {
            return Ok(once_exited(runner_held(liveness), outcome));
        }
        return Ok(no_run(phase, liveness));
    }
    match workflow::load_state(project_root, phase) {
        Ok(state) => state_observation(project_root, &state, None, liveness, reads),
        Err(error) => Ok(Observation::Unloadable(error.to_string())),
    }
}

/// [`observe`] following `launch` from `cursor` (D-09, D-05): that launch's own
/// terminal record after the cursor, else the state while it is that launch's, else
/// [`StopKind::Superseded`]. "Its own" is a state whose `launch_id` is `launch`, `None`
/// included (R3-C3). An intent record with the state present is no record (R3-C4). A
/// record of a launch whose state is gone or still its own waits for the runner to exit;
/// one whose state names a later launch is reported at once (R3-C2).
fn follow_reads(
    project_root: &Path,
    phase: PhaseId,
    followed: Followed<'_>,
    liveness: &Result<RunnerLiveness, LivenessError>,
    reads: &mut Reads<'_>,
) -> Result<Observation, Late> {
    let Followed {
        cursor,
        launch,
        answered,
    } = followed;
    reads.begin(ReadPhase::State)?;
    let state = if workflow::state_path(project_root, phase).exists() {
        match workflow::load_state(project_root, phase) {
            Ok(state) => Some(state),
            Err(error) => return Ok(Observation::Unloadable(error.to_string())),
        }
    } else {
        None
    };
    reads.begin(ReadPhase::EventLog)?;
    let record = terminal_record_within(project_root, phase, cursor, launch, &|| reads.check())?
        .filter(|record| !(record.is_intent() && state.is_some()));
    let own = state
        .as_ref()
        .is_none_or(|state| state.launch_id.as_deref() == launch);
    Ok(match (record, &state) {
        (Some(record), Some(_)) if !own => Observation::Stop(launch_record_outcome(phase, &record)),
        (Some(record), state) => {
            let outcome = match state {
                Some(state) => {
                    terminal_stop(state).unwrap_or_else(|| launch_record_outcome(phase, &record))
                }
                None => recorded_outcome(phase, &record.record),
            };
            once_exited(runner_held(liveness), outcome)
        }
        (None, Some(_)) if !own => Observation::Stop(superseded(phase)),
        (None, Some(state)) => {
            let held = match answered {
                Some(gate) if !released(project_root, phase, cursor, gate, &|| reads.check())? => {
                    Some(gate)
                }
                _ => None,
            };
            state_observation(project_root, state, held, liveness, reads)?
        }
        (None, None) => no_run(phase, liveness),
    })
}

/// What a follow follows: its cursor, its launch and the gate its verb answered.
#[derive(Clone, Copy)]
struct Followed<'a> {
    cursor: &'a LogCursor,
    launch: Option<&'a str>,
    answered: Option<&'a GateId>,
}

/// Whether the log records, after `cursor`, that the runner is done with the answered
/// `gate`: `gate_resolved`, `question_answered` or `question_closed` naming it (Pitfall
/// 1, M3). `gate_answer_refused` does not release it: the runner reopens the stage's
/// gate with a fresh id, and until then the refused id is still the open one (R2-C3).
fn released(
    project_root: &Path,
    phase: PhaseId,
    cursor: &LogCursor,
    gate: &GateId,
    check: &dyn Fn() -> Result<(), Late>,
) -> Result<bool, Late> {
    let found = first_after(project_root, phase, cursor, true, check, |record| {
        matches!(
            record["event"].as_str(),
            Some("gate_resolved" | events::QUESTION_ANSWERED | events::QUESTION_CLOSED)
        ) && record["gate_id"] == gate.as_str()
    })?;
    Ok(found.is_some())
}

/// The observation of a phase with no state and no terminal record to report.
fn no_run(phase: PhaseId, liveness: &Result<RunnerLiveness, LivenessError>) -> Observation {
    let slow = matches!(liveness, Err(LivenessError::OutOfTime(_)));
    match liveness {
        Err(LivenessError::Failed(why)) => Observation::Stop(liveness_error(phase, why)),
        _ if runner_held(liveness) || slow => Observation::Running { stage: None, slow },
        _ => Observation::Stop(WaitOutcome {
            code: 1,
            line: format!("phase {phase}: no run and no record of one"),
        }),
    }
}

/// The observation of `state` with `liveness`: its terminal stop (C2c), the stop a live
/// run waits at, a dead runner, or still running.
fn state_observation(
    project_root: &Path,
    state: &State,
    held: Option<&GateId>,
    liveness: &Result<RunnerLiveness, LivenessError>,
    reads: &mut Reads<'_>,
) -> Result<Observation, Late> {
    let phase = state.phase;
    if let Some(outcome) = terminal_stop(state) {
        return Ok(once_exited(runner_held(liveness), outcome));
    }
    let running = Observation::Running {
        stage: Some(state.stage),
        slow: matches!(liveness, Err(LivenessError::OutOfTime(_))),
    };
    Ok(match liveness {
        Err(LivenessError::OutOfTime(_)) | Ok(RunnerLiveness::Stopping { .. }) => running,
        Err(LivenessError::Failed(why)) => Observation::Stop(liveness_error(phase, why)),
        Ok(RunnerLiveness::NotLive) => Observation::Stop(runner_dead(state)),
        Ok(RunnerLiveness::Live { .. }) => {
            live_stop(project_root, state, held, reads)?.map_or(running, Observation::Stop)
        }
    })
}

/// The line of a followed launch whose state was replaced by a later launch's and that
/// left no terminal record after the cursor (R3-C3): never the later launch's stop.
fn superseded(phase: PhaseId) -> WaitOutcome {
    StopKind::Superseded.outcome(format!(
        "phase {phase}: the launch this command followed was replaced by a later launch — \
         call `devflow wait --phase {phase}` to follow the run now"
    ))
}

/// The stop a followed launch's own terminal `record` reports while the run's state is
/// present and records no terminal stop of that launch.
fn launch_record_outcome(phase: PhaseId, record: &TerminalRecord) -> WaitOutcome {
    let reason = record.record["reason"]
        .as_str()
        .map(|reason| format!(" ({})", render_gate_context(reason, REASON_CHARS)))
        .unwrap_or_default();
    let what = match record.stop {
        StopKind::UntilCap => "stopped at its --until cap".to_string(),
        StopKind::Paused => "paused".to_string(),
        StopKind::Finished => "finished".to_string(),
        StopKind::Aborted => format!("was aborted{reason}"),
        StopKind::Stopped => format!("was stopped{reason}"),
        _ => format!("stopped by a failure{reason}"),
    };
    record.stop.outcome(format!(
        "phase {phase}: the launch this command followed {what} — call \
         `devflow wait --phase {phase}` to follow the run now"
    ))
}

/// The stop a finished or stopped state records, `None` for a run that is neither.
fn terminal_stop(state: &State) -> Option<WaitOutcome> {
    let phase = state.phase;
    let discard = format!("`devflow discard --phase {phase}`");
    if state.finished {
        return Some(StopKind::Finished.outcome(format!(
            "phase {phase}: finished — close the phase out, then remove its run with {discard}"
        )));
    }
    if !state.stopped {
        return None;
    }
    let resume = commands::resume_verb(state);
    let stage = state.stage;
    // 54.3 R3-M1: a launch that failed to start is a failure, ahead of the Plan cap a
    // failed `resume --reviews` restores.
    if let Some(failure) = state.launch_failure.as_deref() {
        let reviews = if state.stop_reason.as_deref() == Some(&until_halt_reason(Stage::Plan)) {
            " --reviews"
        } else {
            ""
        };
        return Some(StopKind::Failed.outcome(format!(
            "phase {phase}: its last launch failed to start ({failure}) — retry it with \
             `{resume}{reviews}`, or remove it with {discard}",
            failure = render_gate_context(failure, REASON_CHARS),
        )));
    }
    if until_cap_fired(state) {
        return Some(StopKind::UntilCap.outcome(format!(
            "phase {phase}: stopped after {stage} completed (--until {stage}) — continue it \
             with `{resume}`"
        )));
    }
    if pause_fired(state) {
        let completed = paused_after(state).unwrap_or(stage);
        return Some(StopKind::Paused.outcome(format!(
            "phase {phase}: paused after {completed} completed (devflow pause) — continue it \
             with `{resume}`"
        )));
    }
    let reason = render_gate_context(
        state.stop_reason.as_deref().unwrap_or("no reason recorded"),
        REASON_CHARS,
    );
    Some(if crate::pipeline_launch::operator_stop_recorded(state) {
        StopKind::Stopped.outcome(format!(
            "phase {phase}: stopped ({reason}) — continue it with `{resume}`, or remove it \
             with {discard}"
        ))
    } else {
        StopKind::Failed.outcome(format!(
            "phase {phase}: stopped by a failure ({reason}) — continue it with `{resume}`, or \
             remove it with {discard}"
        ))
    })
}

/// The stop of a run whose runner is gone and whose state is neither finished nor
/// stopped.
fn runner_dead(state: &State) -> WaitOutcome {
    let phase = state.phase;
    StopKind::RunnerDead.outcome(format!(
        "phase {phase}: its runner is gone in {stage}{gate} and nothing advances it — \
         continue it with `{resume}`, or remove it with `devflow discard --phase {phase}`",
        stage = state.stage,
        gate = if state.gate_pending {
            " with a gate pending"
        } else {
            ""
        },
        resume = commands::resume_verb(state),
    ))
}

/// The line of a liveness read that failed.
fn liveness_error(phase: PhaseId, why: &str) -> WaitOutcome {
    WaitOutcome {
        code: 1,
        line: format!("phase {phase}: whether a run is live could not be read: {why}"),
    }
}

/// The stop a live run waits at: its pending gate, or a question open at its stage;
/// `None` while it waits at neither (C2b) or its gate is answered (R3-M3). Only the
/// phase's own gate paths are read, never a listing of the gates directory.
fn live_stop(
    project_root: &Path,
    state: &State,
    held: Option<&GateId>,
    reads: &mut Reads<'_>,
) -> Result<Option<WaitOutcome>, Late> {
    let phase = state.phase;
    if !state.gate_pending {
        reads.begin(ReadPhase::Question)?;
        return Ok(open_question(project_root, state, held));
    }
    reads.begin(ReadPhase::Gate)?;
    let gate = commands::read_pending_gate(project_root, phase, Some(state.stage));
    let (stage, kind, gate_id) = match &gate {
        PendingGate::NotWritten | PendingGate::StageUnknown => return Ok(None),
        PendingGate::Unreadable => {
            return Ok(Some(gate_outcome(
                StopKind::UnknownGate,
                phase,
                state.stage,
                &gate,
            )));
        }
        PendingGate::Read {
            stage,
            kind,
            gate_id,
        } => (*stage, *kind, gate_id),
    };
    if answered(project_root, phase, stage, gate_id) || is_held(held, gate_id) {
        return Ok(None);
    }
    let kind = match kind {
        Some(kind) => Some(kind),
        None => {
            reads.begin(ReadPhase::EventLog)?;
            fired_kind(project_root, phase, stage, gate_id, reads)?
        }
    };
    let stop = kind.map_or(StopKind::UnknownGate, StopKind::of_gate);
    let gate = PendingGate::Read {
        stage,
        kind,
        gate_id: gate_id.clone(),
    };
    Ok(Some(gate_outcome(stop, phase, stage, &gate)))
}

/// The line of a gate stop: what the gate is, then the answers its kind accepts.
fn gate_outcome(stop: StopKind, phase: PhaseId, stage: Stage, gate: &PendingGate) -> WaitOutcome {
    let what = match stop {
        StopKind::StageFailureGate => format!("its {stage} stage failed and waits at its gate"),
        StopKind::RateLimitGate => format!("rate-limited in {stage}, waiting at its gate"),
        StopKind::UnknownGate => {
            format!("waiting at its {stage} gate, whose kind could not be read")
        }
        _ => format!("waiting at its {stage} gate"),
    };
    stop.outcome(format!(
        "phase {phase}: {what} — {}",
        commands::gate_answer_clause(gate, phase)
    ))
}

/// The question gate open at `state`'s stage, read from that stage's gate file alone,
/// reported unless its answer is on disk (R3-M3). The answer command is
/// [`commands::question_answer_line`]'s, never one of `wait`'s own (R3-M5).
fn open_question(project_root: &Path, state: &State, held: Option<&GateId>) -> Option<WaitOutcome> {
    let (phase, stage) = (state.phase, state.stage);
    let gate = read_gate_file(project_root, phase, stage)?;
    if gate.gate_kind != Some(GateKind::Question)
        || answered(project_root, phase, stage, &gate.gate_id)
        || is_held(held, &gate.gate_id)
    {
        return None;
    }
    let gate_id = GateId::parse(&gate.gate_id).ok()?;
    Some(StopKind::QuestionOpen.outcome(format!(
        "phase {phase}: waiting at its {stage} question gate {gate_id} — answer it with \
         `{answer}`; end it with `devflow stop --phase {phase}`",
        answer = commands::question_answer_line(phase, stage, &gate_id),
    )))
}

/// Whether `gate_id` is the gate a following verb answered and the runner is not yet
/// done with: it counts as still running, never as the stop (#376, Pitfall 1).
fn is_held(held: Option<&GateId>, gate_id: &str) -> bool {
    held.is_some_and(|held| held.as_str() == gate_id)
}

/// Whether the answer or the claim of gate `gate_id` is on disk: the runner has its
/// answer and has not yet committed `gate_pending = false` (R3-M3).
fn answered(project_root: &Path, phase: PhaseId, stage: Stage, gate_id: &str) -> bool {
    GateId::parse(gate_id).is_ok_and(|id| {
        Gates::answer_path(project_root, phase, stage, &id).exists()
            || Gates::claim_path(project_root, phase, stage, &id).exists()
    })
}

/// The kind the `gate_fired` for `phase`'s `stage` carrying `gate_id` recorded; `None`
/// when no such event is recorded. Matched by id, never by time (R2-M1, R3-M2).
fn fired_kind(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &str,
    reads: &Reads<'_>,
) -> Result<Option<GateKind>, Late> {
    let stage = stage.to_string();
    let fired = last_phase_event(project_root, phase, reads, |event| {
        event["event"] == "gate_fired"
            && event["stage"] == stage.as_str()
            && event["gate_id"] == gate_id
    })?;
    Ok(fired.and_then(|fired| serde_json::from_value(fired["gate_kind"].clone()).ok()))
}

/// The end the event log records for a phase whose state is gone (D-06): its last
/// terminal event, `None` when it records none.
fn recorded_end(
    project_root: &Path,
    phase: PhaseId,
    reads: &Reads<'_>,
) -> Result<Option<WaitOutcome>, Late> {
    let event = last_phase_event(project_root, phase, reads, |event| {
        terminal_kind(event).is_some()
    })?;
    Ok(event.map(|event| recorded_outcome(phase, &event)))
}

/// The stop a terminal event records for a phase whose state is gone. An
/// `abort_started` with the state gone is an abort: the abort cleared it (C2c).
fn recorded_outcome(phase: PhaseId, event: &serde_json::Value) -> WaitOutcome {
    let start = format!("`devflow start --phase {phase}`");
    let gone = "its run state is gone";
    match event["event"].as_str() {
        Some("workflow_aborted" | "abort_started") => {
            let reason = render_gate_context(
                event["reason"].as_str().unwrap_or("no reason recorded"),
                REASON_CHARS,
            );
            StopKind::Aborted.outcome(format!(
                "phase {phase}: aborted ({reason}) — start it again with {start}"
            ))
        }
        Some("workflow_finished") => match event["reason"].as_str() {
            Some("stopped_at") => StopKind::UntilCap.outcome(format!(
                "phase {phase}: stopped at its --until cap and {gone}; start it again with {start}"
            )),
            Some("paused") => StopKind::Paused.outcome(format!(
                "phase {phase}: paused and {gone}; start it again with {start}"
            )),
            _ => StopKind::Finished.outcome(format!(
                "phase {phase}: finished and {gone}; close the phase out"
            )),
        },
        Some("gate_relaunch_refused" | "resume_launch_failed") => StopKind::Failed.outcome(
            format!("phase {phase}: stopped by a failure and {gone}; start it again with {start}"),
        ),
        _ => StopKind::Stopped.outcome(format!(
            "phase {phase}: stopped and {gone}; start it again with {start}"
        )),
    }
}

/// How much of the event log one read takes before the deadline is checked again.
const EVENT_LOG_CHUNK: usize = 64 * 1024;

/// The last event of `phase` in the project's event log for which `wanted` holds, read
/// in [`EVENT_LOG_CHUNK`]s with the deadline checked between them after the first poll.
/// A torn or unparsable line is skipped; a missing log has none.
fn last_phase_event(
    project_root: &Path,
    phase: PhaseId,
    reads: &Reads<'_>,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> Result<Option<serde_json::Value>, Late> {
    use std::io::Read as _;
    let Ok(mut file) = std::fs::File::open(events::events_path(project_root)) else {
        return Ok(None);
    };
    let mut last = None;
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0; EVENT_LOG_CHUNK];
    let take = |line: &[u8], last: &mut Option<serde_json::Value>| {
        if let Ok(event) = serde_json::from_slice::<serde_json::Value>(line)
            && phase.matches_json(event.get("phase"))
            && wanted(&event)
        {
            *last = Some(event);
        }
    };
    loop {
        let read = match file.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        pending.extend_from_slice(&chunk[..read]);
        if let Some(end) = pending.iter().rposition(|byte| *byte == b'\n') {
            for line in pending[..end].split(|byte| *byte == b'\n') {
                take(line, &mut last);
            }
            pending.drain(..=end);
        }
        reads.check()?;
    }
    take(&pending, &mut last);
    Ok(last)
}

/// A position in the event log a follow reads on from (#376, 54.3 R2-C1, R3-C3): the
/// byte offset, the log file's identity (device, inode) and a digest of every byte
/// before the offset. A log that was replaced, shortened or changed anywhere before the
/// offset no longer matches, and is read from its start. The digest detects change; it
/// does not authenticate, since any local writer can append a record anyway (T-54.3-28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogCursor {
    offset: u64,
    file_id: Option<(u64, u64)>,
    prefix_digest: u64,
}

impl LogCursor {
    /// The cursor at the end of `project_root`'s event log as it is now; offset 0, no
    /// identity and the empty digest when there is no log.
    pub(crate) fn at_end(project_root: &Path) -> LogCursor {
        let empty = LogCursor {
            offset: 0,
            file_id: None,
            prefix_digest: unchecked_digest(&mut std::io::empty(), 0).unwrap_or_default(),
        };
        let Ok(mut file) = std::fs::File::open(events::events_path(project_root)) else {
            return empty;
        };
        let Ok(metadata) = file.metadata() else {
            return empty;
        };
        let offset = metadata.len();
        match unchecked_digest(&mut file, offset) {
            Ok(prefix_digest) => LogCursor {
                offset,
                file_id: Some(file_id(&metadata)),
                prefix_digest,
            },
            Err(_) => empty,
        }
    }

    /// Whether `file`, with `metadata`, is still the log this cursor was taken on, with
    /// every byte before the offset unchanged; [`Late`] when `check` ends the digest.
    fn still_holds(
        &self,
        file: &mut std::fs::File,
        metadata: &std::fs::Metadata,
        check: &dyn Fn() -> Result<(), Late>,
    ) -> Result<bool, Late> {
        if self.file_id != Some(file_id(metadata)) || metadata.len() < self.offset {
            return Ok(false);
        }
        Ok(prefix_digest(file, self.offset, check)?
            .is_ok_and(|digest| digest == self.prefix_digest))
    }
}

/// A file's (device, inode).
fn file_id(metadata: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt as _;
    (metadata.dev(), metadata.ino())
}

/// [`prefix_digest`] with no deadline.
fn unchecked_digest(source: &mut dyn std::io::Read, len: u64) -> std::io::Result<u64> {
    prefix_digest(source, len, &|| Ok(()))
        .unwrap_or_else(|Late| Err(std::io::ErrorKind::TimedOut.into()))
}

/// The digest of the first `len` bytes of `source`, read in [`EVENT_LOG_CHUNK`]s with
/// `check` run after each; an error when it holds fewer, [`Late`] when `check` says so.
fn prefix_digest(
    source: &mut dyn std::io::Read,
    len: u64,
    check: &dyn Fn() -> Result<(), Late>,
) -> Result<std::io::Result<u64>, Late> {
    use std::hash::Hasher as _;
    use std::io::Read as _;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut chunk = vec![0; EVENT_LOG_CHUNK];
    let mut left = source.take(len);
    let mut read_total = 0;
    loop {
        let read = match left.read(&mut chunk) {
            Ok(read) => read,
            Err(error) => return Ok(Err(error)),
        };
        if read == 0 {
            break;
        }
        hasher.write(&chunk[..read]);
        read_total += read as u64;
        check()?;
    }
    if read_total < len {
        return Ok(Err(std::io::ErrorKind::UnexpectedEof.into()));
    }
    hasher.write_u64(len);
    Ok(Ok(hasher.finish()))
}

/// One terminal record of the event log: a record that ends, or means to end, a launch.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TerminalRecord {
    /// The record's event name.
    pub(crate) event: String,
    /// The stop it records.
    pub(crate) stop: StopKind,
    /// The parsed line.
    pub(crate) record: serde_json::Value,
}

impl TerminalRecord {
    /// Whether this record is an intent, not a completion: `abort_started` alone. A
    /// reader that finds an intent record while the run's state is present treats it as
    /// no record (54.3 R3-C4): the abort may have been refused after it, leaving the run.
    pub(crate) fn is_intent(&self) -> bool {
        self.event == "abort_started"
    }
}

/// The stop a terminal event records, `None` for an event that is not terminal.
fn terminal_kind(event: &serde_json::Value) -> Option<StopKind> {
    Some(match event["event"].as_str()? {
        "workflow_finished" => match event["reason"].as_str() {
            Some("stopped_at") => StopKind::UntilCap,
            Some("paused") => StopKind::Paused,
            _ => StopKind::Finished,
        },
        "workflow_aborted" | "abort_started" => StopKind::Aborted,
        "runner_stopped" | "advance_stopped" => StopKind::Stopped,
        "gate_relaunch_refused" | "resume_launch_failed" => StopKind::Failed,
        _ => return None,
    })
}

/// The first terminal record of `phase` after `cursor` that belongs to launch `launch`
/// (#376, 54.3 R2-C1, R3-C3). The log is read from the cursor's offset while the cursor
/// still holds ([`LogCursor::still_holds`]), and from its start otherwise. `Some(id)`
/// matches records carrying that `launch_id`, which no other launch's record does, so a
/// read from the start is safe; it never matches a record without one. `None` (a state
/// written before launch ids, or a `State::new` fixture) matches only a record without a
/// `launch_id` after a cursor that still holds, and nothing once it had to be discarded.
/// Torn and unparsable lines are skipped.
#[cfg(test)]
pub(crate) fn terminal_record_after(
    project_root: &Path,
    phase: PhaseId,
    cursor: &LogCursor,
    launch: Option<&str>,
) -> Option<TerminalRecord> {
    terminal_record_within(project_root, phase, cursor, launch, &|| Ok(())).unwrap_or(None)
}

/// [`terminal_record_after`] with `check` run between the digest's chunks and after
/// each line, so a poll after the first starts no read past its deadline (R3-M4).
fn terminal_record_within(
    project_root: &Path,
    phase: PhaseId,
    cursor: &LogCursor,
    launch: Option<&str>,
    check: &dyn Fn() -> Result<(), Late>,
) -> Result<Option<TerminalRecord>, Late> {
    let record = first_after(
        project_root,
        phase,
        cursor,
        launch.is_some(),
        check,
        |record| {
            let id = record.get("launch_id").filter(|id| !id.is_null());
            let ours = match launch {
                Some(launch) => id.and_then(serde_json::Value::as_str) == Some(launch),
                None => id.is_none(),
            };
            ours && terminal_kind(record).is_some()
        },
    )?;
    Ok(record.and_then(|record| {
        terminal_kind(&record).map(|stop| TerminalRecord {
            event: record["event"].as_str().unwrap_or_default().to_string(),
            stop,
            record,
        })
    }))
}

/// The first record of `phase` after `cursor` for which `wanted` holds. The log is read
/// from the cursor's offset while the cursor still holds; otherwise from its start when
/// `restart` allows it, and not at all when it does not. `check` runs between the
/// digest's chunks and after each line (R3-M4). Torn and unparsable lines are skipped.
fn first_after(
    project_root: &Path,
    phase: PhaseId,
    cursor: &LogCursor,
    restart: bool,
    check: &dyn Fn() -> Result<(), Late>,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> Result<Option<serde_json::Value>, Late> {
    use std::io::{BufRead as _, Seek as _};
    let Ok(mut file) = std::fs::File::open(events::events_path(project_root)) else {
        return Ok(None);
    };
    let Ok(metadata) = file.metadata() else {
        return Ok(None);
    };
    let from = if cursor.still_holds(&mut file, &metadata, check)? {
        cursor.offset
    } else if restart {
        0
    } else {
        return Ok(None);
    };
    if file.seek(std::io::SeekFrom::Start(from)).is_err() {
        return Ok(None);
    }
    for line in std::io::BufReader::new(file).split(b'\n') {
        check()?;
        let Ok(line) = line else {
            break;
        };
        let Ok(record) = serde_json::from_slice::<serde_json::Value>(&line) else {
            continue;
        };
        if phase.matches_json(record.get("phase")) && wanted(&record) {
            return Ok(Some(record));
        }
    }
    Ok(None)
}

/// The line and code of a run still running at the deadline (D-03, D-04); `slow` when
/// the user manager did not answer within the bound (C3).
fn still_running(phase: PhaseId, stage: Option<Stage>, slow: bool) -> WaitOutcome {
    let at = stage
        .map(|stage| format!(" in {stage}"))
        .unwrap_or_default();
    let why = if slow {
        " — the user service manager did not answer within the bound;"
    } else {
        " —"
    };
    WaitOutcome {
        code: STILL_RUNNING_EXIT_CODE,
        line: format!(
            "phase {phase}: still running{at}{why} call `devflow wait --phase {phase}` again"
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

    /// `wait` from now until `deadline`, running `hook` at the start of each poll's state
    /// read, after its liveness read.
    fn wait_between(
        root: &Path,
        phase: PhaseId,
        deadline: Instant,
        hook: &mut dyn FnMut(),
    ) -> WaitOutcome {
        wait_with(root, phase, &WaitFrom::Now, deadline, &mut |read| {
            if read == ReadPhase::State {
                hook();
            }
        })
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
                (StopKind::Superseded, 1),
            ]
        );
    }

    /// A case of the agreement test: its name, how it stops the run, the runner's code
    /// and wait's code.
    type Agreement = (&'static str, Box<dyn Fn(&mut State)>, i32, i32);

    #[test]
    fn runner_exit_code_and_wait_agree_except_on_an_operator_stop() {
        let cases: [Agreement; 5] = [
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

    #[test]
    fn the_call_bound_is_the_time_left_under_the_systemctl_bound() {
        let now = Instant::now();
        let systemctl = crate::service::SYSTEMCTL_CALL_BOUND;
        let short = Duration::from_millis(700);
        assert_eq!(call_bound(now + short, now), Some(short));
        assert_eq!(call_bound(now + systemctl * 2, now), Some(systemctl));
        assert_eq!(call_bound(now, now), None);
        assert_eq!(call_bound(now, now + short), None);
    }

    #[test]
    fn the_manager_note_prints_at_most_once_per_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7650));
        save_run(root, phase, Stage::Code, |_| {});
        std::fs::write(workflow::state_path(root, phase), BROKEN_STATE).unwrap();
        crate::service::double::set_manager(Some(crate::service::ManagerUnavailableKind::Absent));
        let mut polls = 0;
        let mut notes = Vec::new();
        let outcome = wait_noting(
            root,
            phase,
            &WaitFrom::Now,
            Instant::now() + AT_ONCE,
            &mut |read| polls += usize::from(read == ReadPhase::Liveness),
            &mut |note| notes.push(note.to_string()),
        );
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert_eq!(polls, 2, "premise: two polls read liveness");
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn a_manager_double_that_times_out_reads_as_still_running() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7651));
        save_run(root, phase, Stage::Code, |_| {});
        crate::service::double::set_timed_out(true);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        assert!(outcome.line.contains("service manager"), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow wait --phase {phase}")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn the_last_sleep_is_clamped_to_the_time_left() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7652));
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let bound = Duration::from_millis(150);
        let started = Instant::now();
        let outcome = wait(root, phase, &WaitFrom::Now, started + bound);
        let elapsed = started.elapsed();
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        assert!(elapsed >= bound, "returned early: {elapsed:?}");
        assert!(
            elapsed < Duration::from_millis(400),
            "slept past the deadline: {elapsed:?}"
        );
    }

    #[test]
    fn no_read_starts_after_the_deadline_once_the_first_poll_is_done() {
        /// How far past the deadline the stalled read phase sleeps.
        const STALL_PAST: Duration = Duration::from_millis(200);
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7653));
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let deadline = Instant::now() + SHORT;
        let mut polls = 0;
        let mut after_stall: Vec<ReadPhase> = Vec::new();
        let mut stall_end: Option<Instant> = None;
        let outcome = wait_with(root, phase, &WaitFrom::Now, deadline, &mut |read| {
            if stall_end.is_some() {
                after_stall.push(read);
                return;
            }
            if read == ReadPhase::Liveness {
                polls += 1;
                if polls == 2 {
                    std::thread::sleep(
                        deadline.saturating_duration_since(Instant::now()) + STALL_PAST,
                    );
                    stall_end = Some(Instant::now());
                }
            }
        });
        let returned = Instant::now();
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        let stall_end = stall_end.expect("premise: a second poll stalled");
        assert!(
            after_stall.is_empty(),
            "reads after the deadline: {after_stall:?}"
        );
        assert!(
            returned.duration_since(stall_end) < Duration::from_millis(100),
            "returned {:?} after the stall",
            returned.duration_since(stall_end)
        );
    }

    /// `wait` with its deadline already passed over `phase`'s abort, with `lines` event
    /// lines and `gates` gate files of other phases before it; the outcome, how long it
    /// took, and how long one read-and-parse pass over the same event log took.
    fn wait_over_history(lines: usize, gates: u32) -> (WaitOutcome, Duration, Duration) {
        use std::fmt::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7654));
        let log = events::events_path(root);
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let mut history = String::new();
        for line in 0..lines {
            writeln!(
                history,
                r#"{{"v":1,"ts":1,"phase":{},"event":"gate_fired","stage":"code","gate_id":"g{line}","gate_kind":"human_needed"}}"#,
                1 + line % 50
            )
            .unwrap();
        }
        std::fs::write(&log, history).unwrap();
        for other in 0..gates {
            let path = Gates::gate_path(root, PhaseId::new(8000 + other), Stage::Code);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        events::emit(
            root,
            phase,
            "workflow_aborted",
            serde_json::json!({ "reason": "ended" }),
        );
        let one_pass = one_log_pass(&log);
        let started = Instant::now();
        let outcome = wait(root, phase, &WaitFrom::Now, started);
        (outcome, started.elapsed(), one_pass)
    }

    /// How long reading `log` and parsing each of its lines once takes on this machine.
    fn one_log_pass(log: &Path) -> Duration {
        let started = Instant::now();
        let text = std::fs::read_to_string(log).unwrap();
        let parsed = text
            .lines()
            .filter(|line| serde_json::from_str::<serde_json::Value>(line).is_ok())
            .count();
        assert_eq!(parsed, text.lines().count(), "premise: every line parses");
        started.elapsed()
    }

    #[test]
    fn a_large_history_does_not_delay_the_first_poll() {
        /// The first poll may cost a few passes over the log, never one per gate or line.
        const MAX_PASSES: u32 = 3;
        /// Fixed costs no history causes (the state check, the gate directory).
        const FIXED_COST: Duration = Duration::from_millis(250);
        let (large, large_took, one_pass) = wait_over_history(100_000, 2_000);
        let (empty, empty_took, _) = wait_over_history(0, 0);
        eprintln!(
            "large history: {large_took:?}; one pass over it: {one_pass:?}; empty history: {empty_took:?}"
        );
        assert_eq!(large.code, 1, "{}", large.line);
        assert_eq!(large, empty, "the same stop over both histories");
        assert!(
            large_took < one_pass * MAX_PASSES + FIXED_COST,
            "the large history took {large_took:?}, over {MAX_PASSES} passes of {one_pass:?}"
        );
    }

    /// Append a `workflow_finished` of `phase` with `reason`, carrying `launch` when it
    /// is `Some`.
    fn finished_of(root: &Path, phase: PhaseId, reason: &str, launch: Option<&str>) {
        let mut fields = serde_json::json!({ "reason": reason });
        if let Some(launch) = launch {
            fields["launch_id"] = serde_json::json!(launch);
        }
        events::emit(root, phase, "workflow_finished", fields);
    }

    /// Replace the event log with a new file (a new inode) holding `lines`.
    fn replace_log(root: &Path, lines: &[serde_json::Value]) {
        let path = events::events_path(root);
        let fresh = path.with_extension("new");
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(&fresh, text).unwrap();
        std::fs::rename(&fresh, &path).unwrap();
    }

    #[test]
    fn the_cursor_reader_finds_its_launchs_stop_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7670));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "stopped_at", Some("L0"));
        finished_of(root, phase, "finished", Some("L1"));
        let found =
            terminal_record_after(root, phase, &cursor, Some("L1")).expect("L1's stop is found");
        assert_eq!(found.record["launch_id"], "L1", "{:?}", found.record);
        assert_eq!(found.stop, StopKind::Finished);
        assert_eq!(found.event, "workflow_finished");
        assert_eq!(
            terminal_record_after(root, phase, &cursor, Some("L2")),
            None,
            "no record of another launch is L2's"
        );
    }

    #[test]
    fn a_follow_with_no_launch_id_matches_only_records_without_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7671));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "stopped_at", Some("L1"));
        finished_of(root, phase, "finished", None);
        let found =
            terminal_record_after(root, phase, &cursor, None).expect("the id-less stop is found");
        assert_eq!(found.record["reason"], "finished", "{:?}", found.record);
        assert!(
            found.record.get("launch_id").is_none(),
            "{:?}",
            found.record
        );

        let all: Vec<serde_json::Value> = std::fs::read_to_string(events::events_path(root))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        replace_log(root, &all);
        assert_eq!(
            terminal_record_after(root, phase, &cursor, None),
            None,
            "a discarded cursor matches nothing for a follow without a launch id"
        );
    }

    /// A `workflow_finished` line of `phase` as the log holds it, padded with a `pad`
    /// field to `len` bytes when `len` is given.
    fn finished_line(phase: PhaseId, reason: &str, launch: &str, len: Option<usize>) -> String {
        let mut record = serde_json::json!({
            "v": 1, "ts": 1, "phase": phase.to_string().parse::<u64>().unwrap(),
            "event": "workflow_finished", "reason": reason, "launch_id": launch, "pad": "",
        });
        let bare = record.to_string().len();
        if let Some(len) = len {
            record["pad"] = serde_json::json!("x".repeat(len - bare));
        }
        record.to_string()
    }

    /// `count` unrelated lines of `phase`, each `width` bytes with its newline.
    fn filler(phase: PhaseId, count: usize, width: usize) -> String {
        (0..count)
            .map(|index| {
                let mut line = serde_json::json!({
                    "v": 1, "ts": index, "phase": phase.to_string().parse::<u64>().unwrap(),
                    "event": "transition", "pad": "",
                });
                let bare = line.to_string().len() + 1;
                line["pad"] = serde_json::json!("y".repeat(width - bare));
                format!("{line}\n")
            })
            .collect()
    }

    /// Overwrite the event log in place (same inode) with `text`, truncating it first
    /// when `truncate` holds.
    fn rewrite_in_place(root: &Path, text: &str, truncate: bool) {
        use std::io::Write as _;
        let path = events::events_path(root);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(truncate)
            .open(&path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// The log's inode.
    fn inode(root: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(events::events_path(root)).unwrap().ino()
    }

    #[test]
    fn an_earlier_record_of_the_same_run_in_a_replaced_log_is_not_this_launchs_stop() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7672));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        let earlier: serde_json::Value =
            serde_json::from_str(&finished_line(phase, "stopped_at", "L0", None)).unwrap();
        replace_log(root, &[earlier]);
        assert_eq!(
            terminal_record_after(root, phase, &cursor, Some("L1")),
            None,
            "an earlier launch's cap halt of the same run is not L1's stop"
        );
        assert!(
            terminal_record_after(root, phase, &cursor, Some("L0")).is_some(),
            "control: the replaced log is read from its start"
        );
    }

    #[test]
    fn a_follow_finds_its_launchs_stop_after_a_second_resume_moved_the_state_on() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7673));
        save_run(root, phase, Stage::Plan, |s| {
            s.launch_id = Some("L1".to_string())
        });
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "stopped_at", Some("L1"));
        save_run(root, phase, Stage::Plan, |s| {
            s.launch_id = Some("L2".to_string())
        });
        finished_of(root, phase, "stopped_at", Some("L2"));
        let found = terminal_record_after(root, phase, &cursor, Some("L1"))
            .expect("L1's cap halt is still found");
        assert_eq!(found.stop, StopKind::UntilCap);
        assert_eq!(found.record["launch_id"], "L1", "{:?}", found.record);
    }

    #[test]
    fn two_starts_in_the_same_second_have_distinct_identities() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7674));
        let first = commands::fresh_state_carrying_phase_failures(
            &mut std::io::stdout(),
            root,
            phase,
            AgentKind::Claude,
            Mode::Auto,
        );
        let mut second = commands::fresh_state_carrying_phase_failures(
            &mut std::io::stdout(),
            root,
            phase,
            AgentKind::Claude,
            Mode::Auto,
        );
        second.started_at = first.started_at.clone();
        let (first_id, second_id) = (first.launch_id.unwrap(), second.launch_id.unwrap());
        assert_ne!(
            first_id, second_id,
            "two starts in one second share an identity"
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "finished", Some(&first_id));
        assert_eq!(
            terminal_record_after(root, phase, &cursor, Some(&second_id)),
            None,
            "the first start's record is not the second's"
        );
        assert!(
            terminal_record_after(root, phase, &cursor, Some(&first_id)).is_some(),
            "control: the first start's record is its own"
        );
    }

    #[test]
    fn a_log_truncated_and_refilled_in_place_is_read_from_its_start() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7675));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        std::fs::OpenOptions::new()
            .append(true)
            .open(events::events_path(root))
            .and_then(|mut file| {
                use std::io::Write as _;
                file.write_all(filler(phase, 8, 512).as_bytes())
            })
            .unwrap();
        let cursor = LogCursor::at_end(root);
        let before = inode(root);
        let refill = format!(
            "{}\n{}",
            finished_line(phase, "finished", "L1", None),
            filler(phase, 16, 512)
        );
        rewrite_in_place(root, &refill, true);
        assert_eq!(inode(root), before, "the same file");
        assert!(
            refill.len() as u64 > cursor.offset,
            "refilled past the offset"
        );
        let found = terminal_record_after(root, phase, &cursor, Some("L1"))
            .expect("this launch's stop before the offset is found");
        assert_eq!(found.stop, StopKind::Finished);
    }

    #[test]
    fn a_record_inserted_before_an_unchanged_suffix_is_found() {
        const WIDTH: usize = 512;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7676));
        let original = filler(phase, 24, WIDTH);
        std::fs::create_dir_all(events::events_path(root).parent().unwrap()).unwrap();
        std::fs::write(events::events_path(root), &original).unwrap();
        assert!(original.len() > 8 * 1024, "a log longer than 8 KiB");
        let cursor = LogCursor::at_end(root);
        let before = inode(root);
        let stop = finished_line(phase, "finished", "L1", Some(WIDTH - 1));
        let rewritten = format!("{}\n{}", stop, &original[WIDTH..]);
        assert_eq!(rewritten.len(), original.len(), "the length is unchanged");
        assert_eq!(
            rewritten[rewritten.len() - 4096..],
            original[original.len() - 4096..],
            "the last 4 KiB before the offset are byte-identical"
        );
        rewrite_in_place(root, &rewritten, false);
        assert_eq!(inode(root), before, "the same file");
        let found = terminal_record_after(root, phase, &cursor, Some("L1"))
            .expect("the stop inserted before the unchanged suffix is found");
        assert_eq!(found.record["launch_id"], "L1", "{:?}", found.record);
    }

    #[test]
    fn a_replaced_shorter_log_does_not_re_report_another_launchs_stop() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7677));
        for _ in 0..4 {
            events::emit(
                root,
                phase,
                "transition",
                serde_json::json!({ "to": "code" }),
            );
        }
        let cursor = LogCursor::at_end(root);
        let other: serde_json::Value =
            serde_json::from_str(&finished_line(phase, "finished", "L0", None)).unwrap();
        replace_log(root, &[other]);
        assert!(
            std::fs::metadata(events::events_path(root)).unwrap().len() < cursor.offset,
            "the replacement is shorter"
        );
        assert_eq!(
            terminal_record_after(root, phase, &cursor, Some("L1")),
            None
        );
    }

    #[test]
    fn a_stop_appended_after_the_cursor_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7678));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "paused", Some("L1"));
        let found = terminal_record_after(root, phase, &cursor, Some("L1"))
            .expect("the appended stop is found");
        assert_eq!(found.stop, StopKind::Paused);
    }

    #[test]
    fn a_refused_relaunch_record_is_a_failed_terminal_record() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7679));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        events::emit(
            root,
            phase,
            "gate_relaunch_refused",
            serde_json::json!({ "stage": "code", "agent": "codex", "reason": "r", "launch_id": "L1" }),
        );
        let found = terminal_record_after(root, phase, &cursor, Some("L1"))
            .expect("a refused relaunch is a terminal record");
        assert_eq!(found.stop, StopKind::Failed);
        assert_eq!(found.event, "gate_relaunch_refused");
    }

    /// Append an `abort_started` of `phase` with `reason`.
    fn abort_started(root: &Path, phase: PhaseId, reason: &str) {
        events::emit(
            root,
            phase,
            "abort_started",
            serde_json::json!({ "reason": reason, "stage": "code", "launch_id": "L1" }),
        );
    }

    #[test]
    fn an_abort_in_progress_with_the_runner_lock_held_reports_aborted() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7680));
        let _hold = liveness::claim_runner_lock(root, phase).expect("hold the runner lock");
        abort_started(root, phase, "operator ended it");
        let outcome = wait(
            root,
            phase,
            &WaitFrom::Now,
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("aborted (operator ended it)"),
            "{}",
            outcome.line
        );
        assert!(outcome.line.ends_with(STILL_EXITING), "{}", outcome.line);
    }

    #[test]
    fn an_abort_is_reported_once_its_runner_has_exited() {
        const RELEASE_AT_POLL: u32 = 3;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7681));
        let mut hold = Some(liveness::claim_runner_lock(root, phase).expect("hold the lock"));
        abort_started(root, phase, "operator ended it");
        let mut polls = 0;
        let started = Instant::now();
        let outcome = wait_with(
            root,
            phase,
            &WaitFrom::Now,
            Instant::now() + Duration::from_secs(5),
            &mut |read| {
                if read == ReadPhase::Liveness {
                    polls += 1;
                    if polls == RELEASE_AT_POLL {
                        hold.take();
                    }
                }
            },
        );
        let elapsed = started.elapsed();
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("aborted (operator ended it)"),
            "{}",
            outcome.line
        );
        assert!(!outcome.line.contains(STILL_EXITING), "{}", outcome.line);
        assert!(
            elapsed >= 2 * WAIT_POLL,
            "reported after {elapsed:?}, before the runner exited"
        );
    }

    /// A live Code run at `phase` whose state records a stop the runner is still exiting
    /// from; the runner lock is held in this process.
    fn exiting_stop(root: &Path, phase: PhaseId) -> liveness::Hold {
        live_run(root, phase, Stage::Code, |s| {
            s.stopped = true;
            s.stop_reason = Some("the stage failed".to_string());
        })
    }

    #[test]
    fn a_held_stop_is_dropped_once_a_later_poll_sees_the_run_running() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7790));
        let _hold = exiting_stop(root, phase);
        let mut state_reads = 0;
        let outcome = wait_between(root, phase, Instant::now() + 3 * WAIT_POLL, &mut || {
            state_reads += 1;
            if state_reads == 2 {
                save_run(root, phase, Stage::Code, |_| {});
            }
        });
        assert!(state_reads >= 2, "premise: a second poll read the state");
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        assert!(outcome.line.contains("still running"), "{}", outcome.line);
    }

    #[test]
    fn a_held_stop_still_exiting_at_the_deadline_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7791));
        let _hold = exiting_stop(root, phase);
        let outcome = wait(root, phase, &WaitFrom::Now, Instant::now() + 3 * WAIT_POLL);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("the stage failed"),
            "{}",
            outcome.line
        );
        assert!(outcome.line.ends_with(STILL_EXITING), "{}", outcome.line);
    }

    #[test]
    fn an_abort_whose_final_record_is_missing_is_still_reported_aborted() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7682));
        abort_started(root, phase, "operator ended it");
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("aborted (operator ended it)"),
            "{}",
            outcome.line
        );
        assert!(!outcome.line.contains("no run"), "{}", outcome.line);
    }

    #[test]
    fn an_abort_started_with_the_run_state_still_present_is_not_aborted() {
        let abort = GateResponse {
            approved: false,
            abort: true,
            note: Some("operator ended it".to_string()),
            responded_by: Some("test".to_string()),
        };
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7683));
        let hold = live_run(root, phase, Stage::Code, |s| s.gate_pending = true);
        let id = gate_of(root, phase, Stage::Code, GateKind::StageFailure);
        Gates::answer(root, phase, Stage::Code, &id, &abort).unwrap();
        abort_started(root, phase, "operator ended it");
        let held = wait_short(root, phase);
        assert_eq!(held.code, STILL_RUNNING_EXIT_CODE, "{}", held.line);
        assert!(held.line.contains("still running"), "{}", held.line);

        drop(hold);
        let free = wait_short(root, phase);
        assert_eq!(free.code, 1, "{}", free.line);
        assert!(free.line.contains("its runner is gone"), "{}", free.line);
        assert!(
            free.line
                .contains(&format!("devflow resume --phase {phase}")),
            "{}",
            free.line
        );
    }

    /// A Plan state stopped at its `--until plan` cap, with `launch_failure` as given.
    fn save_cap_halt(root: &Path, phase: PhaseId, launch_failure: Option<&str>) {
        save_run(root, phase, Stage::Plan, |s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Plan);
            s.stop_reason = Some(until_halt_reason(Stage::Plan));
            s.launch_failure = launch_failure.map(str::to_string);
        });
    }

    #[test]
    fn a_failed_reviews_resume_launch_reads_as_failed_not_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7684));
        save_cap_halt(root, phase, Some("systemd-run could not start the unit"));
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains("systemd-run could not start the unit"),
            "{}",
            outcome.line
        );
        assert!(
            outcome
                .line
                .contains(&format!("devflow resume --phase {phase} --reviews")),
            "{}",
            outcome.line
        );
    }

    #[test]
    fn a_cap_halt_of_the_current_launch_still_reads_as_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7685));
        save_cap_halt(root, phase, None);
        let outcome = wait_short(root, phase);
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("--until plan"), "{}", outcome.line);
    }

    /// A follow of `launch` from `cursor`, answering no gate.
    fn follow(cursor: &LogCursor, launch: Option<&str>) -> WaitFrom {
        WaitFrom::After {
            cursor: cursor.clone(),
            launch: launch.map(str::to_string),
            answered: None,
        }
    }

    /// The superseded line's mark.
    const REPLACED: &str = "replaced by a later launch";

    #[test]
    fn a_stop_record_before_the_cursor_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7690));
        finished_of(root, phase, "finished", Some("L1"));
        let cursor = LogCursor::at_end(root);
        let after = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + SHORT,
        );
        assert_eq!(after.code, 1, "{}", after.line);
        assert!(
            after.line.contains("no run and no record of one"),
            "{}",
            after.line
        );
        let now = wait(root, phase, &WaitFrom::Now, Instant::now());
        assert_eq!(now.code, 0, "control: {}", now.line);
        assert!(now.line.contains("finished"), "control: {}", now.line);
    }

    #[test]
    fn a_stop_record_after_the_cursor_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7691));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "finished", Some("L1"));
        let after = wait(root, phase, &follow(&cursor, Some("L1")), Instant::now());
        assert_eq!(after.code, 0, "{}", after.line);
        assert!(after.line.contains("finished"), "{}", after.line);
    }

    #[test]
    fn a_follow_reports_its_own_launchs_stop_after_a_second_resume() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7692));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        finished_of(root, phase, "stopped_at", Some("L1"));
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L2".to_string())
        });
        let outcome = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + SHORT,
        );
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("--until cap"), "{}", outcome.line);
    }

    #[test]
    fn a_follow_of_a_superseded_launch_returns_one_naming_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7693));
        let cursor = LogCursor::at_end(root);
        let _hold = live_run(root, phase, Stage::Validate, |s| {
            s.launch_id = Some("L2".to_string());
            s.gate_pending = true;
        });
        let id = gate_of(root, phase, Stage::Validate, GateKind::HumanNeeded);
        assert_eq!(
            wait_short(root, phase).code,
            0,
            "premise: L2 waits at an actionable gate"
        );
        let outcome = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + SHORT,
        );
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(outcome.line.contains(REPLACED), "{}", outcome.line);
        assert!(
            outcome
                .line
                .contains(&format!("devflow wait --phase {phase}")),
            "{}",
            outcome.line
        );
        assert!(!outcome.line.contains(id.as_str()), "{}", outcome.line);
        assert!(!outcome.line.contains("gate approve"), "{}", outcome.line);
    }

    #[test]
    fn a_follow_with_no_launch_id_follows_a_state_without_one() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7694));
        let cursor = LogCursor::at_end(root);
        let _hold = live_run(root, phase, Stage::Code, |_| {});
        let own = wait(root, phase, &follow(&cursor, None), Instant::now() + SHORT);
        assert_eq!(own.code, STILL_RUNNING_EXIT_CODE, "{}", own.line);
        assert!(own.line.contains("still running"), "{}", own.line);

        save_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L2".to_string())
        });
        let other = wait(root, phase, &follow(&cursor, None), Instant::now() + SHORT);
        assert_eq!(other.code, 1, "{}", other.line);
        assert!(other.line.contains(REPLACED), "{}", other.line);
    }

    #[test]
    fn a_follow_over_an_abort_started_with_the_state_present_reports_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7695));
        let cursor = LogCursor::at_end(root);
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L1".to_string());
            s.gate_pending = true;
        });
        abort_started(root, phase, "operator ended it");
        let id = gate_of(root, phase, Stage::Code, GateKind::StageFailure);
        let outcome = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + SHORT,
        );
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        names_approve_and_reject(&outcome.line, phase, Stage::Code, &id);
        assert!(!outcome.line.contains("aborted"), "{}", outcome.line);
        assert!(!outcome.line.contains("devflow start"), "{}", outcome.line);
    }

    #[test]
    fn a_follow_over_an_abort_started_with_the_state_gone_reports_aborted() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7696));
        events::emit(
            root,
            phase,
            "transition",
            serde_json::json!({ "to": "code" }),
        );
        let cursor = LogCursor::at_end(root);
        abort_started(root, phase, "operator ended it");
        let outcome = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + SHORT,
        );
        assert_eq!(outcome.code, 1, "{}", outcome.line);
        assert!(
            outcome.line.contains("aborted (operator ended it)"),
            "{}",
            outcome.line
        );
    }

    /// A finished state of launch L1 at Validate, its `workflow_finished` after a cursor
    /// taken before it; the cursor.
    fn finished_launch(root: &Path, phase: PhaseId) -> LogCursor {
        let cursor = LogCursor::at_end(root);
        save_run(root, phase, Stage::Validate, |s| {
            s.launch_id = Some("L1".to_string());
            s.finished = true;
            s.stopped = true;
        });
        finished_of(root, phase, "finished", Some("L1"));
        cursor
    }

    #[test]
    fn a_follow_whose_runner_is_still_exiting_waits_for_it() {
        const RELEASE_AT_POLL: u32 = 3;
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7697));
        let mut hold = Some(liveness::claim_runner_lock(root, phase).expect("hold the lock"));
        let cursor = finished_launch(root, phase);
        let mut polls = 0;
        let started = Instant::now();
        let outcome = wait_with(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + Duration::from_secs(5),
            &mut |read| {
                if read == ReadPhase::Liveness {
                    polls += 1;
                    if polls == RELEASE_AT_POLL {
                        hold.take();
                    }
                }
            },
        );
        let elapsed = started.elapsed();
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("finished"), "{}", outcome.line);
        assert!(!outcome.line.contains(STILL_EXITING), "{}", outcome.line);
        assert!(
            elapsed >= 2 * WAIT_POLL,
            "reported after {elapsed:?}, before the runner exited"
        );
    }

    #[test]
    fn a_follow_whose_runner_never_exits_reports_at_the_deadline_with_the_note() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7698));
        let _hold = liveness::claim_runner_lock(root, phase).expect("hold the lock");
        let cursor = finished_launch(root, phase);
        let outcome = wait(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(outcome.code, 0, "{}", outcome.line);
        assert!(outcome.line.contains("finished"), "{}", outcome.line);
        assert!(outcome.line.ends_with(STILL_EXITING), "{}", outcome.line);
    }

    #[test]
    fn a_stalled_read_on_the_follow_path_starts_no_read_after_the_deadline() {
        /// How far past the deadline the stalled read phase sleeps.
        const STALL_PAST: Duration = Duration::from_millis(200);
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7699));
        let cursor = LogCursor::at_end(root);
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L1".to_string())
        });
        // Long enough for a second poll to reach its event-log read.
        let deadline = Instant::now() + WAIT_POLL + SHORT;
        let mut polls = 0;
        let mut after_stall: Vec<ReadPhase> = Vec::new();
        let mut stall_end: Option<Instant> = None;
        let outcome = wait_with(
            root,
            phase,
            &follow(&cursor, Some("L1")),
            deadline,
            &mut |read| {
                if stall_end.is_some() {
                    after_stall.push(read);
                    return;
                }
                if read == ReadPhase::Liveness {
                    polls += 1;
                }
                if polls == 2 && read == ReadPhase::EventLog {
                    std::thread::sleep(
                        deadline.saturating_duration_since(Instant::now()) + STALL_PAST,
                    );
                    stall_end = Some(Instant::now());
                }
            },
        );
        assert_eq!(outcome.code, STILL_RUNNING_EXIT_CODE, "{}", outcome.line);
        stall_end.expect("premise: poll 2's event-log read stalled");
        assert!(
            after_stall.is_empty(),
            "reads after the deadline: {after_stall:?}"
        );
    }

    /// A follow of launch L1 from `cursor` that answered `gate`.
    fn answered_follow(cursor: &LogCursor, gate: &GateId) -> WaitFrom {
        WaitFrom::After {
            cursor: cursor.clone(),
            launch: Some("L1".to_string()),
            answered: Some(gate.clone()),
        }
    }

    /// Append an event `name` of `phase` at `stage` naming `gate`.
    fn gate_event(root: &Path, phase: PhaseId, stage: Stage, name: &str, gate: &GateId) {
        events::emit(
            root,
            phase,
            name,
            serde_json::json!({ "stage": stage.to_string(), "gate_id": gate.as_str() }),
        );
    }

    /// A live run of launch L1 at `stage` with `gate_pending`.
    fn live_pending_run(root: &Path, phase: PhaseId, stage: Stage) -> liveness::Hold {
        live_run(root, phase, stage, |s| {
            s.launch_id = Some("L1".to_string());
            s.gate_pending = true;
        })
    }

    #[test]
    fn the_gate_just_answered_is_not_reported_as_the_stop() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7700));
        let _hold = live_pending_run(root, phase, Stage::Validate);
        let id = gate_of(root, phase, Stage::Validate, GateKind::HumanNeeded);
        let cursor = LogCursor::at_end(root);
        let from = answered_follow(&cursor, &id);
        let held = wait(root, phase, &from, Instant::now() + SHORT);
        assert_eq!(held.code, STILL_RUNNING_EXIT_CODE, "{}", held.line);
        assert!(!held.line.contains(id.as_str()), "{}", held.line);

        gate_event(root, phase, Stage::Validate, "gate_resolved", &id);
        save_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L1".to_string());
            s.gate_pending = true;
        });
        let next = gate_of(root, phase, Stage::Code, GateKind::HumanNeeded);
        let moved = wait(root, phase, &from, Instant::now() + SHORT);
        assert_eq!(moved.code, 0, "{}", moved.line);
        names_approve_and_reject(&moved.line, phase, Stage::Code, &next);
    }

    /// The refusal sequence at a `kind` gate: G1 answered, refused, then G2 reopened at
    /// the same stage; the outcomes while G1 is refused and once G2 is open.
    fn refused_then_reopened(
        phase: PhaseId,
        kind: GateKind,
    ) -> (WaitOutcome, WaitOutcome, GateId, GateId) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _hold = live_pending_run(root, phase, Stage::Code);
        let first = gate_of(root, phase, Stage::Code, kind);
        let cursor = LogCursor::at_end(root);
        let from = answered_follow(&cursor, &first);
        gate_event(root, phase, Stage::Code, "gate_answer_refused", &first);
        let refused = wait(root, phase, &from, Instant::now() + SHORT);
        let second = gate_of(root, phase, Stage::Code, kind);
        assert_ne!(first, second, "premise: the reopened gate has a fresh id");
        let reopened = wait(root, phase, &from, Instant::now() + SHORT);
        (refused, reopened, first, second)
    }

    #[test]
    fn a_refused_answer_reports_only_the_reopened_gate() {
        let (refused, reopened, first, second) =
            refused_then_reopened(PhaseId::new(7701), GateKind::HumanNeeded);
        assert_eq!(refused.code, STILL_RUNNING_EXIT_CODE, "{}", refused.line);
        assert!(!refused.line.contains(first.as_str()), "{}", refused.line);
        assert_eq!(reopened.code, 0, "{}", reopened.line);
        names_approve_and_reject(&reopened.line, PhaseId::new(7701), Stage::Code, &second);
    }

    #[test]
    fn a_refused_answer_at_a_stage_failure_gate_reports_the_reopened_gate_with_one() {
        let (refused, reopened, first, second) =
            refused_then_reopened(PhaseId::new(7702), GateKind::StageFailure);
        assert_eq!(refused.code, STILL_RUNNING_EXIT_CODE, "{}", refused.line);
        assert!(!refused.line.contains(first.as_str()), "{}", refused.line);
        assert_eq!(reopened.code, 1, "{}", reopened.line);
        names_approve_and_reject(&reopened.line, PhaseId::new(7702), Stage::Code, &second);
    }

    #[test]
    fn an_answered_question_is_reported_only_after_its_question_answered_event() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7703));
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L1".to_string())
        });
        let (question, registration) = open_question(root, phase, Stage::Code);
        let cursor = LogCursor::at_end(root);
        let from = answered_follow(&cursor, &question.gate_id);
        let held = wait(root, phase, &from, Instant::now() + SHORT);
        assert_eq!(held.code, STILL_RUNNING_EXIT_CODE, "{}", held.line);
        registration.finish();

        gate_event(
            root,
            phase,
            Stage::Code,
            events::QUESTION_ANSWERED,
            &question.gate_id,
        );
        let (next, next_registration) = open_question(root, phase, Stage::Code);
        let reported = wait(root, phase, &from, Instant::now() + SHORT);
        assert_eq!(reported.code, 0, "{}", reported.line);
        assert!(
            reported.line.contains(next.gate_id.as_str()),
            "{}",
            reported.line
        );
        next_registration.finish();
    }

    #[test]
    fn a_closed_question_is_no_longer_held_as_answered() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(7704));
        let _hold = live_run(root, phase, Stage::Code, |s| {
            s.launch_id = Some("L1".to_string())
        });
        let (question, registration) = open_question(root, phase, Stage::Code);
        let cursor = LogCursor::at_end(root);
        let from = answered_follow(&cursor, &question.gate_id);
        let held = wait(root, phase, &from, Instant::now() + SHORT);
        assert_eq!(held.code, STILL_RUNNING_EXIT_CODE, "control: {}", held.line);

        gate_event(
            root,
            phase,
            Stage::Code,
            events::QUESTION_CLOSED,
            &question.gate_id,
        );
        let closed = wait(root, phase, &from, Instant::now() + SHORT);
        assert_ne!(closed.code, STILL_RUNNING_EXIT_CODE, "{}", closed.line);
        assert!(
            closed.line.contains(question.gate_id.as_str()),
            "the run's next state is its question gate as on disk: {}",
            closed.line
        );
        registration.finish();
    }

    /// The test that proves `kind`'s notification (C4, D-10).
    fn kind_proof(kind: StopKind) -> Option<&'static str> {
        match kind {
            StopKind::GateOpen | StopKind::StageFailureGate => {
                Some("a_stage_failure_gate_notifies_as_stage_failure_gate")
            }
            StopKind::QuestionOpen => {
                Some("the_question_watch_fires_the_hook_once_per_open_question")
            }
            StopKind::RateLimitGate => Some("a_rate_limit_gate_notifies_as_rate_limit_gate"),
            StopKind::UnknownGate => None,
            StopKind::Finished | StopKind::UntilCap | StopKind::Paused => {
                Some("run_end_notifications_name_their_stop_kind")
            }
            StopKind::Stopped => Some("a_runner_stopped_at_an_open_gate_notifies_once"),
            StopKind::Failed => Some("a_failed_resume_launch_fires_the_hook_naming_failed"),
            StopKind::Aborted => Some("an_abort_fires_the_hook_naming_aborted"),
            StopKind::RunnerDead => None,
            StopKind::Superseded => None,
        }
    }

    /// The sources that declare the proofs [`kind_proof`] names.
    const PROOF_SOURCES: [&str; 4] = [
        include_str!("pipeline_gate.rs"),
        include_str!("pipeline_launch.rs"),
        include_str!("pipeline_outcomes.rs"),
        include_str!("../tests/stop_notify_e2e.rs"),
    ];

    /// The `proofs` no line of `sources` declares as `fn <name>(` outside a `//`
    /// comment. A line is cut at its first `//`, so a `//` inside a string literal
    /// earlier on a line can only hide a declaration, never invent one.
    fn undeclared_proofs<'a>(proofs: &[&'a str], sources: &[&str]) -> Vec<&'a str> {
        proofs
            .iter()
            .copied()
            .filter(|name| {
                let declaration = format!("fn {name}(");
                !sources.iter().any(|source| {
                    source.lines().any(|line| {
                        let code = line.split_once("//").map_or(line, |(code, _)| code);
                        code.contains(&declaration)
                    })
                })
            })
            .collect()
    }

    /// C4, D-10: every stop whose hook fires names a proof test, and only those do,
    /// and each named proof is declared in the sources; the plan's verify runs each by
    /// name.
    #[test]
    fn every_notifiable_stop_kind_names_its_proof_test() {
        for kind in StopKind::ALL {
            assert_eq!(
                kind_proof(kind).is_some(),
                kind.hook_fires(),
                "{kind:?} names a proof exactly when its hook fires"
            );
        }
        let proofs: Vec<&str> = StopKind::ALL.into_iter().filter_map(kind_proof).collect();
        assert_eq!(
            undeclared_proofs(&proofs, &PROOF_SOURCES),
            Vec::<&str>::new()
        );
    }

    /// Negative controls for the declaration check: a proof absent from the sources and
    /// one declared only inside `//` comments are reported; a declared one is not.
    #[test]
    fn a_proof_test_missing_from_the_sources_is_reported() {
        let planted =
            "fn present() {}\n// fn commented() {}\n    /// a doc naming fn doc_only( here\n";
        assert_eq!(
            undeclared_proofs(&["present", "commented", "absent", "doc_only"], &[planted]),
            ["commented", "absent", "doc_only"]
        );
    }
}
