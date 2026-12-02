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
    wait_noting(home, root, phase, &String::new)
}

/// [`wait_over`], whose failure past the margin carries `note()`.
fn wait_noting(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    note: &dyn Fn() -> String,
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
            panic!(
                "devflow wait did not end within {:?}{}",
                HARNESS_WINDOW * 2,
                note()
            );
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

/// A file in a test's scratch dir where its fake `systemctl` records one pid or call per
/// line; on drop, every pid it holds is killed, so a fake left running by a failed test
/// does not outlive it.
struct Marker {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
}

impl Marker {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("marker");
        Self { _dir: dir, path }
    }

    /// The marker's path, single-quoted for a shell script.
    fn quoted(&self) -> String {
        common::sh_quote(self.path.to_str().expect("a UTF-8 scratch path"))
    }

    /// The marker's lines; none before the fake first ran.
    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The pids recorded in the marker.
    fn pids(&self) -> Vec<libc::pid_t> {
        self.lines()
            .iter()
            .filter_map(|line| line.trim().parse().ok())
            .collect()
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        for pid in self.pids() {
            // SAFETY: a pid this test's own fake recorded.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

/// Whether `pid` no longer exists.
fn gone(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only checks that `pid` exists; nothing is delivered.
    let found = unsafe { libc::kill(pid, 0) };
    found == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// Replace the fake `systemctl` first on the hermetic `PATH` (`home.service_bin()`)
/// with `body`; the hermetic fake is kept beside it as `systemctl.hermetic`, which
/// [`delegate`] execs (R3-M7).
fn replace_systemctl(home: &common::HermeticHome, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let service_bin = home.service_bin();
    let fake = service_bin.join("systemctl");
    std::fs::rename(&fake, service_bin.join("systemctl.hermetic")).unwrap();
    std::fs::write(&fake, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The line that hands a call to the hermetic fake `systemctl`.
fn delegate(home: &common::HermeticHome) -> String {
    let hermetic = home.service_bin().join("systemctl.hermetic");
    format!(
        "exec {} \"$@\"",
        common::sh_quote(hermetic.to_str().expect("a UTF-8 service-bin path"))
    )
}

/// A run at Code that is neither finished nor stopped, with its runner lock free, so
/// `wait` reads the user manager.
fn unheld_run_at_code(root: &Path, phase: PhaseId) {
    save_run(root, phase, Stage::Code, |_| {});
}

/// C3: a user manager that does not answer reads as still running, within the bound.
#[test]
fn a_manager_that_does_not_answer_returns_75_within_the_bound() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(378);
    let marker = Marker::new();
    replace_systemctl(
        &home,
        &format!("echo $$ >> {}\nexec sleep 60", marker.quoted()),
    );
    unheld_run_at_code(&root, phase);

    let reached = || format!("; the test's systemctl recorded {:?}", marker.pids());
    let (output, elapsed) = wait_noting(&home, &root, phase, &reached);
    assert!(
        !marker.pids().is_empty(),
        "the test's systemctl was never reached"
    );
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("service manager"), "{}", describe(&output));
    assert!(
        stdout.contains(&format!("devflow wait --phase {phase}")),
        "{}",
        describe(&output)
    );
    assert!(elapsed < HARNESS_WINDOW, "took {elapsed:?}");
    for pid in marker.pids() {
        assert!(gone(pid), "the fake systemctl {pid} outlived wait");
    }
}

/// R2-C5: a manager whose grandchild keeps the output pipe open reads as still running,
/// within the bound.
#[test]
fn a_manager_whose_grandchild_holds_the_pipe_returns_75_within_the_bound() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(379);
    let marker = Marker::new();
    replace_systemctl(
        &home,
        &format!("sleep 60 &\necho $! >> {}\nexit 0", marker.quoted()),
    );
    unheld_run_at_code(&root, phase);

    let reached = || format!("; the test's systemctl recorded {:?}", marker.pids());
    let (output, elapsed) = wait_noting(&home, &root, phase, &reached);
    assert!(
        !marker.pids().is_empty(),
        "the test's systemctl was never reached"
    );
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    assert!(elapsed < HARNESS_WINDOW, "took {elapsed:?}");
}

/// The control for the delay: a manager that answers at once reads the dead runner.
#[test]
fn a_manager_that_answers_reports_the_dead_runner() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(380);
    let marker = Marker::new();
    replace_systemctl(
        &home,
        &format!("echo call >> {}\n{}", marker.quoted(), delegate(&home)),
    );
    unheld_run_at_code(&root, phase);

    let (output, _) = wait_over(&home, &root, phase);
    assert!(
        !marker.lines().is_empty(),
        "the test's systemctl was never reached"
    );
    assert_eq!(output.status.code(), Some(1), "{}", describe(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("runner is gone"),
        "{}",
        describe(&output)
    );
}

/// R2-C5: a manager that fails at once is an error carrying its message, told apart
/// from one that ran out of time.
#[test]
fn a_manager_that_fails_at_once_is_an_error_not_still_running() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(381);
    let marker = Marker::new();
    replace_systemctl(
        &home,
        &format!(
            "echo call >> {}\ncase \"$*\" in *ActiveState*) echo 'Failed to get properties: \
             fake-manager-refusal' >&2; exit 1;; esac\n{}",
            marker.quoted(),
            delegate(&home)
        ),
    );
    unheld_run_at_code(&root, phase);

    let (output, _) = wait_over(&home, &root, phase);
    assert!(
        !marker.lines().is_empty(),
        "the test's systemctl was never reached"
    );
    assert_eq!(output.status.code(), Some(1), "{}", describe(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("fake-manager-refusal"),
        "{}",
        describe(&output)
    );
}

/// The `phase N:` line `devflow status` prints for `phase`.
fn status_line(home: &common::HermeticHome, root: &Path, phase: PhaseId) -> String {
    let output = common::hermetic_devflow(home)
        .arg("status")
        .arg(root)
        .current_dir(root)
        .output()
        .expect("run devflow status");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find(|line| line.starts_with(&format!("phase {phase}:")))
        .unwrap_or_else(|| panic!("no status line for phase {phase}: {}", describe(&output)))
        .to_string()
}

/// D-08: killing `devflow wait` inside its poll loop leaves the run's state and status
/// as they were.
#[test]
fn killing_wait_leaves_the_run_untouched() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(382);
    let marker = Marker::new();
    replace_systemctl(
        &home,
        &format!(
            "echo call >> {}\ncase \"$*\" in *ActiveState*) echo activating; exit 0;; esac\n{}",
            marker.quoted(),
            delegate(&home)
        ),
    );
    unheld_run_at_code(&root, phase);
    let state_path = devflow_core::workflow::state_path(&root, phase);
    let state_before = std::fs::read(&state_path).unwrap();
    let status_before = status_line(&home, &root, phase);
    let calls_before = marker.lines().len();

    let mut child = common::hermetic_devflow(&home)
        .args(["wait", "--phase", &phase.to_string()])
        .arg(&root)
        .current_dir(&root)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn devflow wait");
    let polled = Instant::now();
    while marker.lines().len() < calls_before + 2 {
        if polled.elapsed() > HARNESS_WINDOW {
            common::kill_and_reap(&mut child);
            panic!("wait never polled the manager");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    common::kill_and_reap(&mut child);

    assert!(
        marker.lines().len() >= calls_before + 2,
        "control: wait polled the manager"
    );
    assert_eq!(
        std::fs::read(&state_path).unwrap(),
        state_before,
        "the state changed"
    );
    let state = devflow_core::workflow::load_state(&root, phase).unwrap();
    assert!(
        !state.finished && !state.stopped,
        "control: the run is still the running one"
    );
    assert_eq!(status_line(&home, &root, phase), status_before);
}
