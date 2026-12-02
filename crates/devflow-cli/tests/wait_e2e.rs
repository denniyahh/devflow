//! End-to-end proof of `devflow wait --phase N` (#376, D-01..D-08): through the
//! compiled binary it reports the run's stop point in one line and one exit code within
//! its 8 s bound, 0 at an open approval gate and 75 while the run is still running.
//!
//! `wait` is `pub(crate)` inside the `devflow` binary crate, so these drive the
//! compiled binary, like every other devflow-cli integration test.

mod common;

use devflow_core::gates::{GateKind, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::path::Path;
use std::time::{Duration, Instant};

/// D-02: the fixed bound `wait` returns within.
const WAIT_BOUND: Duration = Duration::from_secs(8);

/// D-02: the window a harness hands commands back after.
const HARNESS_WINDOW: Duration = Duration::from_secs(10);

/// D-03: the exit code of a run still running at the bound.
const STILL_RUNNING: i32 = 75;

/// A state for `phase` at `stage` under `root`, the baseline captured so it reads as a
/// prepared run, adjusted by `adjust`, saved.
fn save_run(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    adjust: impl FnOnce(&mut devflow_core::state::State),
) {
    let mut state = devflow_core::state::State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Supervise,
        root.to_path_buf(),
    );
    state.verification_baseline_captured = true;
    state.stage = stage;
    adjust(&mut state);
    devflow_core::workflow::save_state(&state).unwrap();
}

/// `devflow wait --phase N ROOT` under `home`, run to its end within the harness
/// window plus a margin (killed and reaped past it), with how long it took.
fn wait_over(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
) -> (std::process::Output, Duration) {
    let started = Instant::now();
    let mut child = common::hermetic_devflow(home)
        .args(["wait", "--phase", &phase.to_string()])
        .arg(root)
        .current_dir(root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn devflow wait");
    while child.try_wait().expect("poll devflow wait").is_none() {
        if started.elapsed() > HARNESS_WINDOW * 2 {
            common::kill_and_reap(&mut child);
            panic!("devflow wait did not end within {:?}", HARNESS_WINDOW * 2);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child
        .wait_with_output()
        .expect("collect devflow wait output");
    (output, started.elapsed())
}

/// The exit code, stdout and stderr of `output`, for a failure message.
fn describe(output: &std::process::Output) -> String {
    format!(
        "code {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// D-01, D-03, D-04, D-11: a live run waiting at its Validate approval gate is reported
/// at once with exit 0 and one line naming the gate and the approve and reject commands
/// with its stage and id.
#[test]
fn wait_at_an_open_gate_exits_zero_with_its_line() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(376);
    save_run(&root, phase, Stage::Validate, |state| {
        state.gate_pending = true
    });
    Gates::write_gate(
        &root,
        phase,
        Stage::Validate,
        GateKind::HumanNeeded,
        "sign off",
    )
    .unwrap();
    let _hold = devflow_core::liveness::claim_runner_lock(&root, phase).expect("hold the lock");

    let (output, elapsed) = wait_over(&home, &root, phase);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(output.status.code(), Some(0), "{}", describe(&output));
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    let line = lines[0];
    assert!(line.contains("validate"), "{line}");
    assert!(
        line.contains(&format!(
            "devflow gate approve {phase} --stage validate --gate-id"
        )),
        "{line}"
    );
    assert!(
        line.contains(&format!(
            "devflow gate reject {phase} --stage validate --gate-id"
        )),
        "{line}"
    );
    assert!(elapsed < WAIT_BOUND / 2, "took {elapsed:?}");
}

/// D-02, D-03, D-04: a live run that reaches no stop is reported at the bound with exit
/// 75 and one line naming its stage and `devflow wait --phase N`, after at least the
/// bound and inside the harness window.
#[test]
fn wait_on_a_run_that_never_stops_exits_75_within_the_bound() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(377);
    save_run(&root, phase, Stage::Code, |_| {});
    let _hold = devflow_core::liveness::claim_runner_lock(&root, phase).expect("hold the lock");

    let (output, elapsed) = wait_over(&home, &root, phase);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    assert!(lines[0].contains("code"), "{}", lines[0]);
    assert!(
        lines[0].contains(&format!("devflow wait --phase {phase}")),
        "{}",
        lines[0]
    );
    assert!(elapsed >= WAIT_BOUND, "returned early: {elapsed:?}");
    assert!(
        elapsed < HARNESS_WINDOW,
        "outlived the harness window: {elapsed:?}"
    );
}
