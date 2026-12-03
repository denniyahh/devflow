//! The gate notify command, pinned at the CLI boundary (#321, D-12): it comes
//! only from `DEVFLOW_GATE_NOTIFY_CMD` in the runner's own environment, never
//! from the state file, and DevFlow never writes it into the state file.
//!
//! - `start_*` and `resume_*` arms: neither verb saves the variable, and a
//!   resume from a shell without it runs the resumed run with no hook.
//! - gate arms: a gate fired by the runner `devflow resume` launches never runs
//!   the state file's command, runs the variable's command when it is set, and
//!   runs nothing when it is empty; a state file from an earlier binary, with
//!   the field absent, null or set, still loads.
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

/// Waits (bounded, 20 s) until the run's event log holds `count` `notify_fired`
/// events; each is emitted after its gate's hook step.
fn wait_for_notify_fired_count(root: &Path, count: usize) {
    common::wait_for(
        || events_named(root, "notify_fired") >= count,
        Duration::from_secs(20),
        "notify_fired",
    );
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

/// Runs `start`, which launches the runner unit through the fake `systemd-run`
/// and follows it to its Plan preflight gate (exit 0), then waits for that gate's
/// file. The caller binds a [`common::LaunchedRunReaper`] first.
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
    // Rule case 3 (#376): start follows its run to the Plan preflight gate (exit 0).
    let (code, line) = common::follow_to_a_stop(home, root, &phase.to_string(), start, None);
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!("phase {phase}: waiting at its plan gate — ")),
        "{line}"
    );
    common::wait_for(
        || Gates::gate_path(root, phase, Stage::Plan).exists(),
        Duration::from_secs(20),
        "the runner's Plan gate",
    );
}

/// Saves a run stopped at Code with `persisted` in its state file's
/// `gate_notify_cmd`, then [`resume_parked`]s it.
fn resume_to_a_parked_runner(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    persisted: Option<&str>,
    notify: NotifyEnv<'_>,
) -> common::LaunchedRunReaper {
    save_stopped_at_code(root, phase, persisted);
    resume_parked(home, root, phase, notify)
}

/// Saves a run of `phase` stopped at Code with `persisted` as the state file's
/// `gate_notify_cmd`.
fn save_stopped_at_code(root: &Path, phase: PhaseId, persisted: Option<&str>) {
    let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
    state.verification_baseline_captured = true;
    state.stage = Stage::Code;
    state.stopped = true;
    state.gate_notify_cmd = persisted.map(str::to_owned);
    devflow_core::workflow::save_state(&state).unwrap();
}

/// `devflow resume` of the run saved for `phase`, with `notify` applied to the
/// `resume` child only. `resume` launches the runner unit through the fake
/// `systemd-run`, which inherits `resume`'s environment, and follows it (D-11).
/// The repo has no `.planning/config.json`, so the runner's Code launch parks at
/// its preflight gate before any agent starts; this returns once that gate
/// exists, with the reaper that ends the runner.
fn resume_parked(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    notify: NotifyEnv<'_>,
) -> common::LaunchedRunReaper {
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

/// D-12 (#321): `start` with the variable set saves no notify command: the
/// state file has no `gate_notify_cmd` key.
#[test]
fn start_saves_no_notify_command_in_the_state_file() {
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

    let saved = fs::read_to_string(devflow_core::workflow::state_path(root, phase)).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert!(
        saved.get("phase").is_some(),
        "a run state was read: {saved}"
    );
    assert!(
        saved.get("gate_notify_cmd").is_none(),
        "start must not save the notify command: {saved}"
    );
}

/// The concurrency edge (#321, D-12): a run started with the variable, stopped,
/// and resumed from a shell without it runs the resumed run with no hook. The
/// start's own gate running the command is the control.
#[test]
fn resume_without_the_variable_runs_no_hook() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(98);
    init_start_repo(root, phase);
    let sentinel_dir = tempfile::tempdir().unwrap();
    let sentinel = sentinel_dir.path().join("fired");
    let cmd = format!("touch {}", sentinel.display());
    let fake_bin = fake_bin_dir();
    let _run_reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    spawn_parked_start(&home, root, phase, &fake_bin, NotifyEnv::Set(&cmd));
    wait_for_notify_fired_count(root, 1);
    assert!(
        sentinel.exists(),
        "control: the started run's gate ran the variable's command"
    );
    let stop = common::hermetic_devflow(&home)
        .args(["stop", "--phase", &phase.to_string(), "--root"])
        .arg(root)
        .output()
        .expect("run devflow stop");
    assert!(
        stop.status.success(),
        "devflow stop failed: {}",
        String::from_utf8_lossy(&stop.stderr)
    );
    // D-10: the stopped runner notifies its stop too, before its unit is down.
    assert_eq!(
        events_named(root, "notify_fired"),
        2,
        "the gate's and the stop's"
    );
    fs::remove_file(&sentinel).unwrap();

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
    apply_notify_env(&mut command, NotifyEnv::Unset);
    let resumed = command.output().expect("run resume");
    let (code, line) = common::follow_to_a_stop(&home, root, &phase.to_string(), resumed, None);
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!("phase {phase}: waiting at its plan gate — ")),
        "{line}"
    );
    wait_for_notify_fired_count(root, 3);

    assert!(!sentinel.exists(), "the resumed run must run no hook");
}

/// The empty edge (#321): a state file from an earlier binary loads whether its
/// `gate_notify_cmd` is absent, null or a command; resume proceeds to the run's
/// Code gate, and the command never runs.
#[test]
fn an_old_state_file_with_a_notify_command_still_loads() {
    let sentinel_dir = tempfile::tempdir().unwrap();
    let sentinel = sentinel_dir.path().join("fired");
    let cmd = format!("touch {}", sentinel.display());
    for saved in [
        None,
        Some(serde_json::Value::Null),
        Some(serde_json::Value::String(cmd.clone())),
    ] {
        let home = common::HermeticHome::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(99);
        init_advance_repo(root, phase);
        save_stopped_at_code(root, phase, None);
        let path = devflow_core::workflow::state_path(root, phase);
        let mut state: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(state.get("gate_notify_cmd").is_none(), "{state}");
        if let Some(value) = saved.clone() {
            state["gate_notify_cmd"] = value;
        }
        fs::write(&path, serde_json::to_string(&state).unwrap()).unwrap();

        let _runner = resume_parked(&home, root, phase, NotifyEnv::Unset);
        wait_for_notify_fired(root);

        assert!(
            !sentinel.exists(),
            "a state file with gate_notify_cmd {saved:?} must run no command"
        );
    }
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

    assert!(
        events_named(root, "gate_fired") > 0,
        "the gate must have opened"
    );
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

    assert!(
        events_named(root, "gate_fired") > 0,
        "the gate must have opened"
    );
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

/// The `stage_launched` events in the run's event log (none when the log does
/// not exist yet).
fn stage_launched_events(root: &Path) -> usize {
    events_named(root, "stage_launched")
}

/// The events named `name` in the run's event log (none when the log does not
/// exist yet).
fn events_named(root: &Path, name: &str) -> usize {
    let events = root.join(".devflow").join("events.jsonl");
    let Ok(text) = fs::read_to_string(&events) else {
        return 0;
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["event"] == name)
        .count()
}

/// Waits (bounded, 20 s) for the first `stage_launched` event. The runner
/// `resume` launched emits it when it starts the stage, after `resume` has made
/// its last commit before the launch (D-11), so a read after this returns sees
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

/// D-12 (#321): `resume` with the variable set writes nothing into the run's
/// saved notify command.
#[test]
fn resume_with_a_set_variable_leaves_the_saved_command_unchanged() {
    assert_eq!(
        saved_after_first_stage_launched(NotifyEnv::Set("new")).as_deref(),
        Some("old"),
        "resume must not save DEVFLOW_GATE_NOTIFY_CMD into the state file"
    );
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
    // Rule case 2 (#376): the approve follows its run, whose agent sleeps, so it exits 75
    // with the still-running line. A fast waiter can consume the answer and close its
    // gate before the writer's re-check, which reports a closed gate for an applied
    // answer (backlog 999.177). The launch below decides whether it was applied.
    let approve_stderr = String::from_utf8_lossy(&approve.stderr);
    if !approve_stderr.contains("published after that gate closed") {
        common::the_still_running_line(&approve, &phase.to_string());
    }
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
