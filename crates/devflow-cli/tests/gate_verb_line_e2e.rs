//! End-to-end proof of the one line a gate verb prints (#475, D-13; 54.3 D-04): through
//! the compiled binary, `gate answer`, `gate approve` and `gate reject` each print one
//! stdout line that opens with the answer taken (`<answer> taken at the <stage> gate
//! <id>`) and then, after `; `, the run's next stop as `devflow wait` reports it.
//!
//! The verbs live in the `devflow` binary crate, so these drive the compiled binary,
//! like every other devflow-cli integration test.

mod common;

use devflow_core::gates::{GateKind, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::path::Path;
use std::time::{Duration, Instant};

/// D-02: the window a harness hands commands back after.
const HARNESS_WINDOW: Duration = Duration::from_secs(10);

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

/// `devflow gate <args> --project ROOT` under `home`, run to its end within the harness
/// window plus a margin (killed and reaped past it).
fn gate_verb(home: &common::HermeticHome, root: &Path, args: &[&str]) -> std::process::Output {
    let started = Instant::now();
    let mut child = common::hermetic_devflow(home)
        .arg("gate")
        .args(args)
        .arg("--project")
        .arg(root)
        .current_dir(root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn devflow gate");
    while child.try_wait().expect("poll devflow gate").is_none() {
        if started.elapsed() > HARNESS_WINDOW * 2 {
            common::kill_and_reap(&mut child);
            panic!(
                "devflow gate {args:?} did not end within {:?}",
                HARNESS_WINDOW * 2
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child
        .wait_with_output()
        .expect("collect devflow gate output")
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

/// `output`'s stdout lines.
fn stdout_lines(output: &std::process::Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// D-13: `gate answer` on a live run waiting at a question gate (its waiter registered
/// and its runner lock held by the test, its answer consumed by nobody) prints one line
/// that confirms the option taken, names the gate, and then follows the run: still
/// running, exit 75.
#[test]
fn gate_answer_prints_one_line_confirming_the_option() {
    use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(475);
    save_run(&root, phase, Stage::Code, |_| {});
    let spec = QuestionSpec {
        question_id: devflow_core::question::new_question_id(),
        question: "Which way?".to_string(),
        options: vec![QuestionOption {
            id: "execute".to_string(),
            label: "execute".to_string(),
            description: None,
        }],
        context: None,
        kind: QuestionKind::Decision,
        recommended: None,
    };
    let (opened, registration) =
        Gates::open_question_registered(&root, phase, Stage::Code, &spec).unwrap();
    let _hold = devflow_core::liveness::claim_runner_lock(&root, phase).expect("hold the lock");
    let (phase_arg, gate_id) = (phase.to_string(), opened.gate_id.to_string());
    let output = gate_verb(
        &home,
        &root,
        &[
            "answer",
            &phase_arg,
            "--stage",
            "code",
            "--gate-id",
            &gate_id,
            "--option",
            "execute",
        ],
    );
    let lines = stdout_lines(&output);
    assert_eq!(lines.len(), 1, "one stdout line: {}", describe(&output));
    let line = &lines[0];
    assert!(
        line.starts_with(&format!("phase {phase}: ")),
        "the line opens with the phase: {}",
        describe(&output)
    );
    assert!(
        line.contains("answer \"execute\" taken at the code gate"),
        "the line confirms the option taken: {}",
        describe(&output)
    );
    assert!(
        line.contains(&gate_id),
        "the confirmation names the gate answered: {}",
        describe(&output)
    );
    assert!(
        line.contains("; still running in code"),
        "the follow clause comes after the confirmation: {}",
        describe(&output)
    );
    assert!(
        line.contains(&format!("`devflow wait --phase {phase}`")),
        "the line names the command to call next: {}",
        describe(&output)
    );
    assert_eq!(
        output.status.code(),
        Some(common::STILL_RUNNING),
        "the exit code is the follow's: {}",
        describe(&output)
    );
    registration.finish();
}

/// The e2e helpers read a gate verb's run stop through `the_stop_clause`: the text after
/// the confirmation, re-prefixed with the phase; any other line comes back unchanged.
#[test]
fn the_stop_clause_drops_the_confirmation() {
    let verb = "phase 7: answer \"x\" taken at the code gate g-1; still running in code — \
                call `devflow wait --phase 7`";
    assert_eq!(
        common::the_stop_clause(verb, "7"),
        "phase 7: still running in code — call `devflow wait --phase 7`"
    );
    let wait = "phase 7: still running in code — call `devflow wait --phase 7` again";
    assert_eq!(common::the_stop_clause(wait, "7"), wait);
}

/// A live run of `phase` waiting at a `kind` gate at Validate, whose waiter and runner
/// lock the test holds and whose answer nobody consumes; the gate's id, the waiter's
/// registration and the lock.
fn planted_validate_gate(
    root: &Path,
    phase: PhaseId,
    kind: GateKind,
) -> (
    String,
    devflow_core::gates::WaiterRegistration,
    devflow_core::liveness::Hold,
) {
    save_run(root, phase, Stage::Validate, |state| {
        state.gate_pending = true
    });
    let (opened, registration) =
        Gates::open_registered(root, phase, Stage::Validate, kind, "a planted gate").unwrap();
    let hold = devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the lock");
    (opened.gate_id.to_string(), registration, hold)
}

/// Asserts `output` is one line confirming `taken` at the validate gate `gate_id`, then
/// the follow's still-running clause, exit 75.
fn assert_confirms_at_validate(
    output: &std::process::Output,
    phase: PhaseId,
    taken: &str,
    gate_id: &str,
) {
    let lines = stdout_lines(output);
    assert_eq!(lines.len(), 1, "one stdout line: {}", describe(output));
    let line = &lines[0];
    assert!(
        line.starts_with(&format!("phase {phase}: ")),
        "the line opens with the phase: {}",
        describe(output)
    );
    assert!(
        line.contains(&format!("{taken} taken at the validate gate {gate_id}")),
        "the line confirms the {taken}: {}",
        describe(output)
    );
    assert!(
        line.contains("; still running in validate"),
        "the follow clause comes after the confirmation: {}",
        describe(output)
    );
    assert_eq!(
        output.status.code(),
        Some(common::STILL_RUNNING),
        "the exit code is the follow's: {}",
        describe(output)
    );
}

/// D-13: `gate approve` on a live run at a Validate gate prints one line confirming the
/// approve, then the follow.
#[test]
fn gate_approve_prints_one_line_confirming_the_approve() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(476);
    let (gate_id, registration, _hold) = planted_validate_gate(&root, phase, GateKind::HumanNeeded);
    let phase_arg = phase.to_string();
    let output = gate_verb(
        &home,
        &root,
        &[
            "approve",
            &phase_arg,
            "--stage",
            "validate",
            "--gate-id",
            &gate_id,
        ],
    );
    assert_confirms_at_validate(&output, phase, "approve", &gate_id);
    registration.finish();
}

/// D-13: `gate reject` on a live run at a Validate gate prints one line confirming the
/// reject, then the follow.
#[test]
fn gate_reject_prints_one_line_confirming_the_reject() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(477);
    let (gate_id, registration, _hold) = planted_validate_gate(&root, phase, GateKind::GapsFound);
    let phase_arg = phase.to_string();
    let output = gate_verb(
        &home,
        &root,
        &[
            "reject",
            &phase_arg,
            "--stage",
            "validate",
            "--gate-id",
            &gate_id,
            "--note",
            "x",
        ],
    );
    assert_confirms_at_validate(&output, phase, "reject", &gate_id);
    registration.finish();
}

/// #484 (D-13, D-15): `gate signoff` on a live run at a `human_needed` Validate gate,
/// with GSD reading `human_needed`, prints one line confirming the signoff, then the
/// follow.
#[test]
fn gate_signoff_prints_one_line_confirming_the_signoff() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(478);
    let (gate_id, registration, _hold) = planted_validate_gate(&root, phase, GateKind::HumanNeeded);
    std::fs::create_dir_all(
        root.join(".planning/phases")
            .join(format!("{}-fixture", phase.padded())),
    )
    .unwrap();
    let gsd_logs = tempfile::tempdir().unwrap();
    let human_needed = devflow_core::test_support::gsd_status_json(
        devflow_core::gsd_reader::GsdStatus::HumanNeeded,
    );
    common::stub_gsd_run(&home, &[human_needed], gsd_logs.path());
    let phase_arg = phase.to_string();
    let output = gate_verb(
        &home,
        &root,
        &[
            "signoff",
            &phase_arg,
            "--stage",
            "validate",
            "--gate-id",
            &gate_id,
            "--note",
            "checked the UI",
        ],
    );
    assert_confirms_at_validate(&output, phase, "signoff", &gate_id);
    registration.finish();
}

/// T-54.7-14: `gate approve` on a question gate is refused before anything is written,
/// so it prints no confirmation and leaves no answer.
#[test]
fn a_refused_answer_prints_no_confirmation() {
    use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(478);
    save_run(&root, phase, Stage::Code, |_| {});
    let spec = QuestionSpec {
        question_id: devflow_core::question::new_question_id(),
        question: "Which way?".to_string(),
        options: vec![QuestionOption {
            id: "execute".to_string(),
            label: "execute".to_string(),
            description: None,
        }],
        context: None,
        kind: QuestionKind::Decision,
        recommended: None,
    };
    let (opened, registration) =
        Gates::open_question_registered(&root, phase, Stage::Code, &spec).unwrap();
    let _hold = devflow_core::liveness::claim_runner_lock(&root, phase).expect("hold the lock");
    let (phase_arg, gate_id) = (phase.to_string(), opened.gate_id.to_string());
    let output = gate_verb(
        &home,
        &root,
        &[
            "approve",
            &phase_arg,
            "--stage",
            "code",
            "--gate-id",
            &gate_id,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "refused: {}",
        describe(&output)
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("taken"),
        "a refused answer printed a confirmation: {}",
        describe(&output)
    );
    assert!(
        !Gates::answer_path(&root, phase, Stage::Code, &opened.gate_id).exists(),
        "a refused answer wrote an answer: {}",
        describe(&output)
    );
    registration.finish();
}
