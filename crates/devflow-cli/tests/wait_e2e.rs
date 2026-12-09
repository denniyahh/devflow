//! End-to-end proof of `devflow wait --phase N` (#376, D-01..D-08): through the
//! compiled binary it reports the run's stop point in one line and one exit code within
//! its 8 s bound, 0 at an open approval gate and 75 while the run is still running.
//!
//! `wait` is `pub(crate)` inside the `devflow` binary crate, so these drive the
//! compiled binary, like every other devflow-cli integration test.

mod common;

use common::HermeticPath;
use devflow_core::gates::{GateKind, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// D-02: the fixed bound `wait` returns within.
const WAIT_BOUND: Duration = Duration::from_secs(8);

/// D-02: the window a harness hands commands back after.
const HARNESS_WINDOW: Duration = Duration::from_secs(10);

/// D-03: the exit code of a run still running at the bound.
const STILL_RUNNING: i32 = 75;

/// How long `wait` sleeps between polls (`wait::WAIT_POLL`).
const WAIT_POLL: Duration = Duration::from_millis(500);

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
    wait_with_args(home, root, phase, &[], note)
}

/// [`wait_noting`] with `extra` arguments after `--phase N`.
fn wait_with_args(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    extra: &[&str],
    note: &dyn Fn() -> String,
) -> (std::process::Output, Duration) {
    let started = Instant::now();
    let mut child = common::hermetic_devflow(home)
        .args(["wait", "--phase", &phase.to_string()])
        .args(extra)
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

/// #477, D-00b: `--for 2` bounds one `wait` at 2 s instead of the default 8 s; a live
/// run that reaches no stop is reported with exit 75 and one line after at least 2 s
/// and before two polls past it.
#[test]
fn wait_for_two_on_a_run_that_never_stops_exits_75_after_two_seconds() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(477);
    save_run(&root, phase, Stage::Code, |_| {});
    let _hold = devflow_core::liveness::claim_runner_lock(&root, phase).expect("hold the lock");
    let bound = Duration::from_secs(2);

    let (output, elapsed) = wait_with_args(&home, &root, phase, &["--for", "2"], &String::new);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    assert!(
        elapsed >= bound,
        "returned early: {elapsed:?}\n{}",
        describe(&output)
    );
    assert!(
        elapsed < bound + WAIT_POLL * 2,
        "overran the --for bound: {elapsed:?}\n{}",
        describe(&output)
    );
}

/// `devflow wait --phase N --for <value>` on a project with no run, which the parser
/// refuses before anything is waited on: its output, asserted to fail with no stdout line.
fn refused_wait_for(value: &str) -> std::process::Output {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let (output, _) = wait_with_args(
        &home,
        &root,
        PhaseId::new(478),
        &["--for", value],
        &String::new,
    );
    assert!(!output.status.success(), "{}", describe(&output));
    assert!(output.stdout.is_empty(), "{}", describe(&output));
    output
}

/// #477, D-00b: `--for 0` is refused with the message naming the range.
#[test]
fn wait_for_zero_is_refused_with_its_message() {
    let output = refused_wait_for("0");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--for must be at least 1 second (1-600)"),
        "{}",
        describe(&output)
    );
}

/// #477, D-00b: `--for 601`, one over the cap, is refused with the message naming the
/// range.
#[test]
fn wait_for_six_hundred_and_one_is_refused_with_its_message() {
    let output = refused_wait_for("601");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "--for is capped at 600 seconds (1-600); call devflow wait again to wait longer"
        ),
        "{}",
        describe(&output)
    );
}

/// #477, D-00b: with `--for 600` a run already at its open Validate gate is reported at
/// once with exit 0, not after the bound.
#[test]
fn wait_for_six_hundred_returns_at_once_at_a_stop() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(479);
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

    let (output, elapsed) = wait_with_args(&home, &root, phase, &["--for", "600"], &String::new);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{}", describe(&output));
    assert_eq!(stdout.lines().count(), 1, "{}", describe(&output));
    assert!(
        elapsed < WAIT_POLL + Duration::from_secs(1),
        "took {elapsed:?}\n{}",
        describe(&output)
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
    let service_bin = home.service_bin();
    let fake = service_bin.join("systemctl");
    std::fs::rename(&fake, service_bin.join("systemctl.hermetic")).unwrap();
    devflow_core::test_support::write_executable(&fake, &format!("#!/bin/sh\n{body}\n"));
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

/// Hermetic `git` invocation for fixture setup (999.37).
fn git(root: &Path, args: &[&str]) {
    let output = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository on `develop` with a roadmap entry for `phase`.
fn init_repo(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    std::fs::create_dir_all(root.join(".planning")).unwrap();
    std::fs::write(root.join("README.md"), "base\n").unwrap();
    std::fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: wait fixture\n"),
    )
    .unwrap();
    git(root, &["add", "README.md", ".planning/ROADMAP.md"]);
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A fake `claude` that answers its health check and delivery canary, then parks in its
/// stage turn until the run is ended.
const PARKED_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
exec sleep 600"#;

/// A repo for `phase` with a parked fake `claude` first on the `PATH` a launching
/// command gets, and the reaper that ends what it launches. The reaper is declared
/// first so it drops before the home and the repo.
struct LaunchRig {
    _reaper: common::LaunchedRunReaper,
    home: common::HermeticHome,
    _repo: tempfile::TempDir,
    fake_bin: common::FakeBin,
    root: PathBuf,
    phase: PhaseId,
}

impl LaunchRig {
    fn new(phase: PhaseId) -> Self {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let fake_bin = common::fake_bin_dir(PARKED_CLAUDE);
        let reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);
        init_repo(&root, phase);
        Self {
            _reaper: reaper,
            home,
            _repo: repo,
            fake_bin,
            root,
            phase,
        }
    }

    /// `devflow <args> ROOT` with the parked agent on `PATH`, run to its end within the
    /// harness window plus a margin (killed and reaped past it), with how long it took.
    fn run(&self, args: &[&str]) -> (std::process::Output, Duration) {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = format!(
            "{}:{}",
            self.fake_bin.path.display(),
            existing.to_string_lossy()
        );
        let started = Instant::now();
        let mut child = common::hermetic_devflow(&self.home)
            .args(args)
            .arg(&self.root)
            .current_dir(&self.root)
            .hermetic_path(path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn devflow");
        while child.try_wait().expect("poll devflow").is_none() {
            if started.elapsed() > HARNESS_WINDOW * 3 {
                common::kill_and_reap(&mut child);
                panic!(
                    "devflow {args:?} did not end within {:?}",
                    HARNESS_WINDOW * 3
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let output = child.wait_with_output().expect("collect devflow output");
        (output, started.elapsed())
    }

    /// `devflow start --phase N --agent claude --mode supervise --no-worktree`.
    fn start(&self) -> (std::process::Output, Duration) {
        let phase = self.phase.to_string();
        self.run(&[
            "start",
            "--phase",
            &phase,
            "--agent",
            "claude",
            "--mode",
            "supervise",
            "--no-worktree",
        ])
    }
}

/// D-04, operator decision 4: `output`'s stdout is exactly one line, the still-running
/// line naming `devflow wait --phase N`, with no launch report; the line.
fn only_the_still_running_line(output: &std::process::Output, phase: PhaseId) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "{}", describe(output));
    let line = lines[0];
    assert!(
        line.starts_with(&format!("phase {phase}: still running in ")),
        "{}",
        describe(output)
    );
    assert!(
        line.contains(&format!("devflow wait --phase {phase}")),
        "{}",
        describe(output)
    );
    for report in [&format!("started phase {phase}"), "status:", "watch live:"] {
        assert!(!stdout.contains(report), "{}", describe(output));
    }
    line.to_string()
}

/// D-09, D-02, D-04: `start` launches, follows its run and, while the agent works,
/// exits 75 inside the harness window with the still-running line as its only stdout
/// line.
#[test]
fn start_returns_75_within_the_bound_while_its_agent_runs() {
    let rig = LaunchRig::new(PhaseId::new(383));
    let (output, elapsed) = rig.start();
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    only_the_still_running_line(&output, rig.phase);
    assert!(elapsed < HARNESS_WINDOW, "took {elapsed:?}");
}

/// Operator decision 3: the follow's bound starts after the launch, so a launch that
/// takes 2 s still gets the whole follow.
#[test]
fn a_slow_launch_still_gets_the_whole_follow_bound() {
    const LAUNCH_DELAY: Duration = Duration::from_secs(2);
    let rig = LaunchRig::new(PhaseId::new(384));
    let marker = Marker::new();
    let service_bin = rig.home.service_bin();
    let fake = service_bin.join("systemd-run");
    let hermetic = service_bin.join("systemd-run.hermetic");
    std::fs::rename(&fake, &hermetic).unwrap();
    devflow_core::test_support::write_executable(
        &fake,
        &format!(
            "#!/bin/sh\necho call >> {}\nsleep {}\nexec {} \"$@\"\n",
            marker.quoted(),
            LAUNCH_DELAY.as_secs(),
            common::sh_quote(hermetic.to_str().expect("a UTF-8 service-bin path"))
        ),
    );
    let (output, elapsed) = rig.start();
    assert!(
        !marker.lines().is_empty(),
        "the slow systemd-run was never reached"
    );
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    only_the_still_running_line(&output, rig.phase);
    assert!(
        elapsed >= LAUNCH_DELAY + WAIT_BOUND,
        "the follow was shortened by the launch: {elapsed:?}"
    );
    assert!(
        elapsed < LAUNCH_DELAY + WAIT_BOUND + Duration::from_secs(2),
        "took {elapsed:?}"
    );
}

/// The launch id the planted stopped runs carry.
const PLANTED_LAUNCH: &str = "00000000000000a0";

/// A prepared Claude run of `phase` in `mode`, stopped at `stage` by its own `--until`
/// cap when `cap` holds (with the cap halt's `workflow_finished` of the planted launch in
/// the log), or by an operator stop otherwise.
fn plant_stopped_run(
    root: &Path,
    phase: PhaseId,
    mode: devflow_core::mode::Mode,
    stage: Stage,
    cap: bool,
) {
    let mut state = devflow_core::state::State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        mode,
        root.to_path_buf(),
    );
    state.verification_baseline_captured = true;
    state.stage = stage;
    state.stopped = true;
    state.launch_id = Some(PLANTED_LAUNCH.to_string());
    if cap {
        state.stop_until = Some(stage);
        state.stop_reason = Some(format!("stopped after {stage} completed (--until {stage})"));
        devflow_core::events::emit(
            root,
            phase,
            "workflow_finished",
            serde_json::json!({ "reason": "stopped_at", "launch_id": PLANTED_LAUNCH }),
        );
    } else {
        state.stop_reason = Some("stopped by the operator (devflow stop)".to_string());
    }
    devflow_core::workflow::save_state(&state).unwrap();
}

/// A `codex` stub beside the parked `claude` in `rig`'s fake bin.
fn add_codex_stub(rig: &LaunchRig) {
    devflow_core::test_support::write_executable(
        &rig.fake_bin.path.join("codex"),
        "#!/bin/sh\nexit 0\n",
    );
}

/// `devflow resume --phase N` with `extra` flags over `rig`.
fn resume(rig: &LaunchRig, extra: &[&str]) -> (std::process::Output, Duration) {
    let phase = rig.phase.to_string();
    let mut args = vec!["resume", "--phase", &phase];
    args.extend_from_slice(extra);
    rig.run(&args)
}

/// D-09: `resume` relaunches, follows the fresh launch and, while the agent works, exits
/// 75 inside the harness window with the still-running line as its only stdout line.
#[test]
fn resume_returns_75_within_the_bound_while_its_agent_runs() {
    let rig = LaunchRig::new(PhaseId::new(385));
    plant_stopped_run(
        &rig.root,
        rig.phase,
        devflow_core::mode::Mode::Supervise,
        Stage::Plan,
        true,
    );
    let (output, elapsed) = resume(&rig, &[]);
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    only_the_still_running_line(&output, rig.phase);
    assert!(elapsed < HARNESS_WINDOW, "took {elapsed:?}");
}

/// R2-C1 end to end: the cap halt the resume cleared is in the log before the resume,
/// and the follow reports the new launch, not that cap.
#[test]
fn a_resume_follows_its_new_launch_not_the_cap_it_cleared() {
    let rig = LaunchRig::new(PhaseId::new(386));
    plant_stopped_run(
        &rig.root,
        rig.phase,
        devflow_core::mode::Mode::Supervise,
        Stage::Plan,
        true,
    );
    let (output, _) = resume(&rig, &[]);
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    let line = only_the_still_running_line(&output, rig.phase);
    assert!(!line.contains("--until"), "{line}");
}

/// D-04, operator decision 4: a `--reviews` resume prints only the follow's line on
/// stdout; its reviews-pass notice goes to stderr.
#[test]
fn a_reviews_resume_prints_exactly_one_stdout_line() {
    let rig = LaunchRig::new(PhaseId::new(387));
    plant_stopped_run(
        &rig.root,
        rig.phase,
        devflow_core::mode::Mode::Supervise,
        Stage::Plan,
        true,
    );
    let padded = rig.phase.padded();
    let phase_dir = rig
        .root
        .join(".planning/phases")
        .join(format!("{padded}-wait-fixture"));
    std::fs::create_dir_all(&phase_dir).unwrap();
    std::fs::write(
        phase_dir.join(format!("{padded}-REVIEWS.md")),
        "# Reviews\n",
    )
    .unwrap();
    let (output, _) = resume(&rig, &["--reviews"]);
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    only_the_still_running_line(&output, rig.phase);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Plan reruns as a reviews pass"),
        "{}",
        describe(&output)
    );
}

/// D-04: a resume that re-arms a fallback agent prints its notice on stderr, and only
/// the follow's line on stdout.
#[test]
fn a_resume_with_a_fallback_agent_prints_its_notice_on_stderr() {
    let rig = LaunchRig::new(PhaseId::new(388));
    add_codex_stub(&rig);
    plant_stopped_run(
        &rig.root,
        rig.phase,
        devflow_core::mode::Mode::Supervise,
        Stage::Plan,
        true,
    );
    let (output, _) = resume(&rig, &["--fallback-agent", "codex"]);
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    only_the_still_running_line(&output, rig.phase);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(
            "fallback agent: codex takes over the Code stage once if claude is rate-limited"
        ),
        "{}",
        describe(&output)
    );
}

/// R3-C5, D-04: a refused `resume --agent` keeps its output as before this phase: the
/// unattended report on stdout, the refusal on stderr, and no follow.
#[test]
fn a_refused_agent_handoff_keeps_its_output() {
    let rig = LaunchRig::new(PhaseId::new(389));
    add_codex_stub(&rig);
    plant_stopped_run(
        &rig.root,
        rig.phase,
        devflow_core::mode::Mode::Auto,
        Stage::Code,
        false,
    );
    assert!(
        !rig.root.join(".planning/config.json").exists(),
        "premise: no GSD config to hold the chain flag"
    );
    let (output, _) = resume(&rig, &["--agent", "codex"]);
    assert_eq!(output.status.code(), Some(1), "{}", describe(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("handoff to codex refused"),
        "{}",
        describe(&output)
    );
    assert!(
        stdout.contains("GSD config can hold the chain flag"),
        "{}",
        describe(&output)
    );
    assert!(!stdout.contains("still running"), "{}", describe(&output));
}

/// `devflow gate <args> --project ROOT` under `home`, run to its end within the harness
/// window plus a margin (killed and reaped past it), with how long it took.
fn gate_verb(
    home: &common::HermeticHome,
    root: &Path,
    args: &[&str],
) -> (std::process::Output, Duration) {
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
    let output = child
        .wait_with_output()
        .expect("collect devflow gate output");
    (output, started.elapsed())
}

/// A live run of `phase` waiting at a `kind` gate at `stage`, whose waiter and runner
/// lock the test holds and whose answer nobody consumes; the gate's id, the waiter's
/// registration and the lock.
fn planted_waiting_gate(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    kind: GateKind,
) -> (
    String,
    devflow_core::gates::WaiterRegistration,
    devflow_core::liveness::Hold,
) {
    save_run(root, phase, stage, |state| state.gate_pending = true);
    let (opened, registration) =
        Gates::open_registered(root, phase, stage, kind, "a planted gate").unwrap();
    let hold = devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the lock");
    (opened.gate_id.to_string(), registration, hold)
}

/// Operator decision 4: `gate approve` writes its answer, follows and, with nobody
/// consuming the answer, exits 75 with the still-running line as its only stdout line.
#[test]
fn gate_approve_prints_exactly_one_stdout_line() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(390);
    let (gate_id, registration, _hold) =
        planted_waiting_gate(&root, phase, Stage::Validate, GateKind::HumanNeeded);
    let phase_arg = phase.to_string();
    let (output, _) = gate_verb(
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
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    assert!(lines[0].contains("still running"), "{}", describe(&output));
    assert!(
        lines[0].contains(&format!("approve taken at the validate gate {gate_id}")),
        "{}",
        describe(&output)
    );
    assert!(
        !common::the_stop_clause(lines[0], &phase_arg).contains(&gate_id),
        "{}",
        describe(&output)
    );
    registration.finish();
}

/// Operator decision 4: `gate reject` at a verification gate prints only the follow's
/// line on stdout.
#[test]
fn gate_reject_prints_exactly_one_stdout_line() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(391);
    let (gate_id, registration, _hold) =
        planted_waiting_gate(&root, phase, Stage::Validate, GateKind::GapsFound);
    let phase_arg = phase.to_string();
    let (output, _) = gate_verb(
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
            "fix",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    assert!(lines[0].contains("still running"), "{}", describe(&output));
    registration.finish();
}

/// Operator decision 4: `gate answer` on a question gate prints only the follow's line
/// on stdout.
#[test]
fn gate_answer_prints_exactly_one_stdout_line() {
    use devflow_core::question::{QuestionKind, QuestionOption, QuestionSpec};
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(392);
    save_run(&root, phase, Stage::Code, |_| {});
    let spec = QuestionSpec {
        question_id: devflow_core::question::new_question_id(),
        question: "Pick a budget".to_string(),
        options: vec![QuestionOption {
            id: "budget-30".to_string(),
            label: "budget-30".to_string(),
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
    let (output, _) = gate_verb(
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
            "budget-30",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(STILL_RUNNING),
        "{}",
        describe(&output)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "{}", describe(&output));
    assert!(lines[0].contains("still running"), "{}", describe(&output));
    registration.finish();
}
