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
