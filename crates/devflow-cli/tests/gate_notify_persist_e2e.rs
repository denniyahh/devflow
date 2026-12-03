//! 49-REVIEW.md WR-01/WR-02/WR-07: the persisted gate notify command, pinned
//! at the CLI boundary.
//!
//! - `start_*` arms: `devflow start` captures `DEVFLOW_GATE_NOTIFY_CMD` into the
//!   state file, and an empty value captures nothing.
//! - `advance_*` arms: a gate fired by the runner `devflow resume` launches runs
//!   the persisted command when the variable is unset, an empty variable
//!   disables it, and a set variable overrides it; each also checks what is
//!   saved afterwards.
//! - `resume_*` arms: `devflow resume` replaces or clears the saved command,
//!   and keeps it when the variable is unset (read after the first
//!   `stage_launched` event, with an empty-variable control on that waiter).
//! - `agent_*` arms: the coding agent never receives the variable. The capture
//!   arm (`codex`) reaches the agent through the detached monitor, so it also
//!   shows that chain does not carry it; the default (pipe-owning, `claude`) arm
//!   reaches the first agent process `start` launches, which is the delivery
//!   canary.
//!
//! Not covered here: the pipe-owning `__monitor` re-exec and its agent spawn
//! (reached only after the canary, which this fixture's agent never answers)
//! and the build-staleness gate's
//! call site (`staleness.rs`), which only fires against a stale self-dogfood
//! build.
//!
//! The variable is set or removed on each spawned child only (TEST-01), so the
//! developer's own shell hook never reaches these runs.

mod common;

use common::HermeticPath;
use devflow_core::gates::{GATE_NOTIFY_CMD_ENV, Gates};
use devflow_core::mode::Mode;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::state::{AgentKind, State};
use devflow_core::test_support::write_executable;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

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

fn base_repo(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
}

/// A `develop`-only repo whose ROADMAP names `phase` and which has no
/// `.planning/config.json`, so `start --mode auto` parks at its Plan
/// preflight gate. Same shape as gate_wedge_e2e.rs `init_start_repo`.
fn init_start_repo(root: &Path, phase: PhaseId) {
    base_repo(root);
    fs::create_dir_all(root.join(".planning")).unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: notify fixture\n"),
    )
    .unwrap();
    let context = common::write_phase_context(root, phase);
    git(
        root,
        &["add", "README.md", ".planning/ROADMAP.md", &context],
    );
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A repo on the phase branch with one agent commit and no `.planning/config.json`,
/// so a runner resumed at Code parks at the Code preflight gate. Same shape as
/// gate_wedge_e2e.rs `init_repo`.
fn init_advance_repo(root: &Path, phase: PhaseId) {
    base_repo(root);
    fs::write(root.join("README.md"), "base\n").unwrap();
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let branch = format!("feature/phase-{}", phase.padded());
    git(root, &["checkout", "-q", "-b", &branch]);
    fs::write(root.join("work.txt"), "agent work\n").unwrap();
    git(root, &["add", "work.txt"]);
    git(root, &["commit", "-q", "-m", "agent work"]);
}

/// The agent a run launches in the capture shape: codex gets its prompt as
/// argv.
const CAPTURE_AGENT: &str = "codex";

/// The agent a run launches in the stream shape, through the delivery canary.
const STREAM_AGENT: &str = "claude";

struct FakeBin {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

/// A fake `codex` (the capture-shape agent) and a fake `claude` (the stream
/// shape), each of which sleeps.
fn fake_bin_dir() -> FakeBin {
    let dir = tempfile::tempdir().unwrap();
    for agent in [CAPTURE_AGENT, STREAM_AGENT] {
        let script = dir.path().join(agent);
        write_executable(&script, "#!/bin/sh\nsleep 60\n");
    }
    for program in ["git", "sh"] {
        symlink(format!("/usr/bin/{program}"), dir.path().join(program)).unwrap();
    }
    FakeBin {
        path: dir.path().to_path_buf(),
        _dir: dir,
    }
}

/// Owns a spawned `devflow` process so a panicking assertion never leaks a
/// parked process for the length of its gate timeout: dropping it kills and
/// reaps the child through [`common::kill_and_reap`]. The child is built by
/// [`common::hermetic_devflow`], so its root registration lands in the test's
/// [`common::HermeticHome`], which each test binds before this guard and so
/// outlives it.
struct ParkedChild(Child);

impl Drop for ParkedChild {
    fn drop(&mut self) {
        common::kill_and_reap(&mut self.0);
    }
}

/// How a test sets `DEVFLOW_GATE_NOTIFY_CMD` on the spawned child.
enum NotifyEnv<'a> {
    Unset,
    Set(&'a str),
}

fn apply_notify_env(command: &mut Command, notify: NotifyEnv<'_>) {
    match notify {
        NotifyEnv::Unset => command.env_remove(GATE_NOTIFY_CMD_ENV),
        NotifyEnv::Set(value) => command.env(GATE_NOTIFY_CMD_ENV, value),
    };
}

/// `notify_fired` is emitted after the hook has run (it runs synchronously),
/// so once the event is on disk a sentinel the hook would create must exist.
fn wait_for_notify_fired(root: &Path) {
    let events = root.join(".devflow").join("events.jsonl");
    let waited = Instant::now();
    loop {
        if fs::read_to_string(&events).is_ok_and(|text| text.contains("\"notify_fired\"")) {
            return;
        }
        assert!(
            waited.elapsed() < Duration::from_secs(20),
            "timed out after 20s waiting for notify_fired in {}",
            events.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Runs `start` to its return (D-11: it launches the runner unit through the fake
/// `systemd-run` and exits 0), then waits for the runner to park at its Plan
/// preflight gate. The caller binds a [`common::LaunchedRunReaper`] first.
fn spawn_parked_start(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &FakeBin,
    notify: NotifyEnv<'_>,
) {
    spawn_parked_start_with(home, root, phase, fake_bin, notify, CAPTURE_AGENT);
}

fn spawn_parked_start_with(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &FakeBin,
    notify: NotifyEnv<'_>,
    agent: &str,
) {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    let mut command = common::hermetic_devflow(home);
    command
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            agent,
            "--mode",
            "auto",
            "--no-worktree",
        ])
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "30")
        .env(TEST_MARKER_ENV, root);
    apply_notify_env(&mut command, notify);
    let start = command.output().expect("run start");
    assert!(
        start.status.success(),
        "start must launch the runner and return 0\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&start.stdout),
        String::from_utf8_lossy(&start.stderr)
    );
    common::wait_for(
        || Gates::gate_path(root, phase, Stage::Plan).exists(),
        Duration::from_secs(20),
        "the runner's Plan gate",
    );
}

/// `devflow resume` of a run saved at Code with `persisted` as its notify command,
/// with `notify` applied to the `resume` child only. `resume` commits the variable
/// to the state and launches the runner unit through the fake `systemd-run`, which
/// inherits `resume`'s environment, and returns (D-11). The repo has no
/// `.planning/config.json`, so the runner's Code launch parks at its preflight gate
/// before any agent starts; this returns once that gate exists, with the reaper
/// that ends the runner.
fn resume_to_a_parked_runner(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    persisted: Option<&str>,
    notify: NotifyEnv<'_>,
) -> common::LaunchedRunReaper {
    let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
    state.verification_baseline_captured = true;
    state.stage = Stage::Code;
    state.stopped = true;
    state.gate_notify_cmd = persisted.map(str::to_owned);
    devflow_core::workflow::save_state(&state).unwrap();
    let reaper = common::LaunchedRunReaper::for_home(home, root, phase);
    let mut command = common::hermetic_devflow(home);
    command
        .args(["resume", "--phase", &phase.to_string()])
        .arg(root)
        .current_dir(root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "30");
    apply_notify_env(&mut command, notify);
    let resumed = command.output().expect("run resume");
    // Rule case 3 (#376): resume follows its run to the Code preflight gate (exit 0).
    let (code, line) = common::follow_to_a_stop(home, root, &phase.to_string(), resumed, None);
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!("phase {phase}: waiting at its code gate — ")),
        "{line}"
    );
    common::wait_for(
        || Gates::gate_path(root, phase, Stage::Code).exists(),
        Duration::from_secs(20),
        "the runner's Code gate",
    );
    reaper
}

fn persisted_cmd(root: &Path, phase: PhaseId) -> Option<String> {
    devflow_core::workflow::load_state(root, phase)
        .expect("load state")
        .gate_notify_cmd
}

#[test]
fn start_persists_the_notify_command_from_the_environment() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(94);
    init_start_repo(root, phase);
    let sentinel = tempfile::tempdir().unwrap();
    let cmd = format!("touch {}", sentinel.path().join("fired").display());
    let fake_bin = fake_bin_dir();
    let _run_reaper = common::LaunchedRunReaper::for_home(&home, root, phase);

    spawn_parked_start(&home, root, phase, &fake_bin, NotifyEnv::Set(&cmd));

    assert_eq!(persisted_cmd(root, phase).as_deref(), Some(cmd.as_str()));
}

#[test]
fn start_with_an_empty_notify_variable_persists_nothing() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(94);
    init_start_repo(root, phase);
    let fake_bin = fake_bin_dir();
    let _run_reaper = common::LaunchedRunReaper::for_home(&home, root, phase);

    spawn_parked_start(&home, root, phase, &fake_bin, NotifyEnv::Set(""));

    assert_eq!(persisted_cmd(root, phase), None);
}

/// Whether the run's event log holds an event named `name`.
fn has_event(root: &Path, name: &str) -> bool {
    let events = root.join(".devflow").join("events.jsonl");
    fs::read_to_string(&events).is_ok_and(|text| text.contains(&format!("\"{name}\"")))
}

/// D-12 (#321): a command in the state file is never run. The runner `resume`
/// launched with the variable unset reaches its Code gate (`gate_fired` and,
/// after the hook step, `notify_fired` are recorded), and the state's
/// marker-writing command has not run.
#[test]
fn a_command_in_the_state_file_is_never_run_when_the_variable_is_unset() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(95);
    init_advance_repo(root, phase);
    let sentinel_dir = tempfile::tempdir().unwrap();
    let sentinel = sentinel_dir.path().join("fired");
    let cmd = format!("touch {}", sentinel.display());

    let _runner = resume_to_a_parked_runner(&home, root, phase, Some(&cmd), NotifyEnv::Unset);
    wait_for_notify_fired(root);

    assert!(has_event(root, "gate_fired"), "the gate must have opened");
    assert!(
        !sentinel.exists(),
        "a notify command read from the state file must never run"
    );
}

/// Control for the test above, and the ordering edge (#321): with the variable
/// set in the runner's environment and a command also in the state file, the
/// gate runs the variable's command and only that.
#[test]
fn a_set_variable_is_the_command_the_gate_runs() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(95);
    init_advance_repo(root, phase);
    let sentinel_dir = tempfile::tempdir().unwrap();
    let from_state = sentinel_dir.path().join("from-state");
    let from_env = sentinel_dir.path().join("from-env");
    let state_cmd = format!("touch {}", from_state.display());
    let env_cmd = format!("touch {}", from_env.display());

    let _runner = resume_to_a_parked_runner(
        &home,
        root,
        phase,
        Some(&state_cmd),
        NotifyEnv::Set(&env_cmd),
    );
    wait_for_notify_fired(root);

    assert!(from_env.exists(), "the variable's command must run");
    assert!(
        !from_state.exists(),
        "the state file's command must not also run"
    );
}

/// The adjacency edge (#321): an empty variable runs nothing, the same as unset,
/// with a command in the state file.
#[test]
fn an_empty_variable_runs_no_hook() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(95);
    init_advance_repo(root, phase);
    let sentinel_dir = tempfile::tempdir().unwrap();
    let sentinel = sentinel_dir.path().join("fired");
    let cmd = format!("touch {}", sentinel.display());

    let _runner = resume_to_a_parked_runner(&home, root, phase, Some(&cmd), NotifyEnv::Set(""));
    wait_for_notify_fired(root);

    assert!(has_event(root, "gate_fired"), "the gate must have opened");
    assert!(!sentinel.exists(), "an empty variable must run no hook");
}

/// The shared `devflow resume` fixture: a run saved in `mode` with
/// `gate_notify_cmd = Some("old")` and `stopped == false`, resumed with
/// `notify` applied to the spawned child only. `observe` runs while the child,
/// its launched run and every marked process are still owned, and its result
/// is returned once they are reaped.
///
/// In `Mode::Auto` this fixture (no `.planning/config.json`, capture launch)
/// parks at the Plan preflight gate (D-07) before any stage is launched; in
/// `Mode::Supervise` the same preflight reports and proceeds (D-08), so the
/// stage launches and `stage_launched` is emitted.
fn with_spawned_resume<T>(
    mode: Mode,
    notify: NotifyEnv<'_>,
    observe: impl FnOnce(&Path, PhaseId, &mut ParkedChild) -> T,
) -> T {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(97);
    init_start_repo(root, phase);
    let mut state = State::new(phase, AgentKind::Codex, mode, root.to_path_buf());
    state.gate_notify_cmd = Some("old".to_string());
    state.verification_baseline_captured = true;
    devflow_core::workflow::save_state(&state).unwrap();
    // The post-commit waiter's marker must not be stale: nothing in the
    // fixture has launched a stage before `resume` is spawned.
    assert_eq!(
        stage_launched_events(root),
        0,
        "the fixture must hold no stage_launched event before resume is spawned"
    );
    let fake_bin = fake_bin_dir();
    let _reaper = MarkedReaper(root.to_string_lossy().into_owned());
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    let mut command = common::hermetic_devflow(&home);
    command
        .args(["resume", "--phase", &phase.to_string()])
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "30")
        .env(TEST_MARKER_ENV, root);
    apply_notify_env(&mut command, notify);
    let _run_reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let mut resume = ParkedChild(command.spawn().expect("spawn resume"));
    observe(root, phase, &mut resume)
}

/// CR-03 (49-REVIEW.md): `devflow resume` applies the variable to the run's
/// persisted command, so a command exported (or emptied) after `start`
/// reaches the chain it launches.
fn resume_with(notify: NotifyEnv<'_>) -> Option<String> {
    with_spawned_resume(Mode::Auto, notify, |root, phase, resume| {
        let waited = Instant::now();
        loop {
            let saved = persisted_cmd(root, phase);
            if saved.as_deref() != Some("old") {
                return saved;
            }
            if let Some(status) = resume.0.try_wait().expect("poll resume") {
                // The save may land just before the exit; read once more.
                let saved = persisted_cmd(root, phase);
                if saved.as_deref() != Some("old") {
                    return saved;
                }
                panic!("resume exited ({status:?}) without updating the persisted command");
            }
            assert!(
                waited.elapsed() < Duration::from_secs(20),
                "timed out waiting for resume to update the persisted command"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    })
}

/// The `stage_launched` events in the run's event log (none when the log does
/// not exist yet).
fn stage_launched_events(root: &Path) -> usize {
    let events = root.join(".devflow").join("events.jsonl");
    let Ok(text) = fs::read_to_string(&events) else {
        return 0;
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["event"] == "stage_launched")
        .count()
}

/// Waits (bounded, 20 s) for the first `stage_launched` event. The runner
/// `resume` launched emits it when it starts the stage, after `resume` has passed
/// `commit_notify_env` and returned (D-11), so a read after this returns sees
/// whatever `resume` saved. A `resume` that exits non-zero, or an event that never
/// appears, panics with the event log.
fn wait_for_first_stage_launched(root: &Path, resume: &mut ParkedChild) {
    let events = root.join(".devflow").join("events.jsonl");
    let log = || fs::read_to_string(&events).unwrap_or_else(|err| format!("<unreadable: {err}>"));
    let waited = Instant::now();
    loop {
        if stage_launched_events(root) > 0 {
            return;
        }
        if let Some(status) = resume.0.try_wait().expect("poll resume")
            && !status.success()
        {
            panic!(
                "resume exited ({status:?}) before any stage_launched event; events:\n{}",
                log()
            );
        }
        assert!(
            waited.elapsed() < Duration::from_secs(20),
            "timed out after 20s waiting for stage_launched; events:\n{}",
            log()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The saved notify command, read once `resume` has launched its stage (in
/// supervise mode, so the fixture's Plan stage launches rather than parks).
fn saved_after_first_stage_launched(notify: NotifyEnv<'_>) -> Option<String> {
    with_spawned_resume(Mode::Supervise, notify, |root, phase, resume| {
        wait_for_first_stage_launched(root, resume);
        persisted_cmd(root, phase)
    })
}

#[test]
fn resume_replaces_the_persisted_command_with_a_set_variable() {
    assert_eq!(resume_with(NotifyEnv::Set("new")).as_deref(), Some("new"));
}

#[test]
fn resume_with_an_empty_variable_clears_the_persisted_command() {
    assert_eq!(resume_with(NotifyEnv::Set("")), None);
}

/// 49-REVIEW.md WR-13: the arm a scheduled rate-limit resume takes. With the
/// variable unset, `resume` keeps the run's saved command.
#[test]
fn resume_with_the_variable_unset_keeps_the_saved_command() {
    assert_eq!(
        saved_after_first_stage_launched(NotifyEnv::Unset).as_deref(),
        Some("old"),
        "resume with DEVFLOW_GATE_NOTIFY_CMD unset must keep the saved notify command"
    );
}

/// Control for the waiter above: the same waiter sees an empty variable's
/// clear, so it reads after `resume`'s save rather than before it.
#[test]
fn resume_with_an_empty_variable_is_seen_cleared_by_the_post_commit_waiter() {
    assert_eq!(saved_after_first_stage_launched(NotifyEnv::Set("")), None);
}

/// Set on every spawned `start` to the fixture root, so the processes that
/// test launched can be found (and reaped) by their environment.
const TEST_MARKER_ENV: &str = "DEVFLOW_NOTIFY_E2E_MARKER";

/// Kills every process carrying the marker when dropped, so a failing
/// assertion never leaves a detached monitor or fake agent running.
struct MarkedReaper(String);

impl Drop for MarkedReaper {
    fn drop(&mut self) {
        for (pid, _, _) in marked_processes(&self.0) {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

/// Every live process whose environment carries `marker`, with its argv and
/// environment entries.
fn marked_processes(marker: &str) -> Vec<(u32, String, Vec<String>)> {
    let wanted = format!("{TEST_MARKER_ENV}={marker}");
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc").expect("read /proc").flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(environ) = fs::read(entry.path().join("environ")) else {
            continue;
        };
        let entries: Vec<String> = environ
            .split(|byte| *byte == 0)
            .map(|item| String::from_utf8_lossy(item).into_owned())
            .collect();
        if entries.contains(&wanted) {
            let argv = fs::read(entry.path().join("cmdline"))
                .map(|raw| String::from_utf8_lossy(&raw).replace('\0', " "))
                .unwrap_or_default();
            found.push((pid, argv, entries));
        }
    }
    found
}

/// Approve the parked Plan gate, wait for the runner to launch the fake agent,
/// and return the agent's environment from `/proc`. Every marked
/// process is killed before returning.
fn agent_environment_after_plan_gate(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &FakeBin,
    agent: &str,
) -> Vec<String> {
    let approve = common::hermetic_devflow(home)
        .args(["gate", "approve", &phase.to_string(), "--stage", "plan"])
        .arg("--project")
        .arg(root)
        .output()
        .expect("run gate approve");
    // A fast waiter can consume the answer and close its gate before the writer's re-check,
    // which reports a closed gate for an applied answer (backlog 999.177). The launch below
    // decides whether it was applied.
    let approve_stderr = String::from_utf8_lossy(&approve.stderr);
    assert!(
        approve.status.success() || approve_stderr.contains("published after that gate closed"),
        "approve failed: {approve_stderr}"
    );
    let marker = root.to_string_lossy().into_owned();
    let _reaper = MarkedReaper(marker.clone());
    let agent = fake_bin.path.join(agent).to_string_lossy().into_owned();
    let waited = Instant::now();
    let environment = loop {
        if let Some((_, _, entries)) = marked_processes(&marker)
            .into_iter()
            .find(|(_, argv, _)| argv.contains(&agent))
        {
            break entries;
        }
        assert!(
            waited.elapsed() < Duration::from_secs(20),
            "timed out waiting for the runner to launch the agent"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = common::hermetic_devflow(home)
        .args(["stop", "--phase", &phase.to_string(), "--root"])
        .arg(root)
        .output();
    environment
}

fn assert_chain_has_no_notify_variable(agent: &str) {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(96);
    init_start_repo(root, phase);
    let fake_bin = fake_bin_dir();
    // Approving the Plan preflight gate below runs the stage in the same runner
    // (52.2-11), so the runners the fake `systemd-run` recorded are all there is to end.
    let _run_reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    spawn_parked_start_with(
        &home,
        root,
        phase,
        &fake_bin,
        NotifyEnv::Set("touch /nonexistent/notify-sentinel"),
        agent,
    );

    let environment = agent_environment_after_plan_gate(&home, root, phase, &fake_bin, agent);

    // Control: a variable set on `start` the same way does reach the agent,
    // so an absent entry below means stripped, not unread.
    assert!(
        environment
            .iter()
            .any(|entry| entry == "DEVFLOW_GATE_TIMEOUT_SECS=30"),
        "control variable missing from the agent environment"
    );
    let prefix = format!("{GATE_NOTIFY_CMD_ENV}=");
    assert!(
        !environment.iter().any(|entry| entry.starts_with(&prefix)),
        "the agent must not carry {GATE_NOTIFY_CMD_ENV}"
    );
}

#[test]
fn agent_via_legacy_monitor_never_receives_the_notify_variable() {
    assert_chain_has_no_notify_variable(CAPTURE_AGENT);
}

#[test]
fn agent_via_default_launch_canary_never_receives_the_notify_variable() {
    assert_chain_has_no_notify_variable(STREAM_AGENT);
}
