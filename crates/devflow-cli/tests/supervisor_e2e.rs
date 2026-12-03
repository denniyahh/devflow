//! End-to-end proof that a run `devflow start` launches runs its stages to
//! their end (50-11, criteria 2 and 3, on the runner unit since 52.2-06).
//!
//! The launch path is `commands::start` → `systemd-run --user` (faked by
//! [`common::HermeticHome`]) → the hidden `__runner` subcommand, all inside the
//! `devflow` BINARY crate (no `lib.rs`), so integration tests cannot call any of
//! it in-process. Like `stop_e2e.rs`, this drives the real compiled binary
//! through `common::hermetic_devflow` and observes what an operator can: the
//! persisted state, the event log, and the files the runner writes.
//!
//! Every `devflow` child gets a tempdir `HOME` and `DEVFLOW_CACHE_DIR`, so no
//! launch writes under the operator's real `~/.cache/devflow`.

mod common;

use common::HermeticPath;
use devflow_core::gsd_reader::GsdStatus;
use devflow_core::phase_id::PhaseId;
use std::fs;
use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

/// Hermetic `git` for fixture setup (999.37), never a bare `Command::new("git")`.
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

/// A repository on `develop` with a roadmap entry for `phase` and its
/// CONTEXT.md, which `start` requires before it launches codex.
fn init_repo(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::create_dir_all(root.join(".planning")).unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: supervisor fixture\n"),
    )
    .unwrap();
    let context = common::write_phase_context(root, phase);
    git(
        root,
        &["add", "README.md", ".planning/ROADMAP.md", &context],
    );
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A fake `claude` that answers `--version` (the launch's health check), the
/// delivery canary's planted token (so a stream launch passes
/// `canary_gate`), and otherwise stays running until it is ended. Under the
/// capture shape its stdin is `/dev/null`, so the `read` yields nothing and
/// it goes straight to waiting.
const WAITING_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
sleep 120"#;

/// One launch shape as `devflow start` selects it.
#[derive(Debug, Clone, Copy)]
enum Shape {
    /// The default Claude launch: the stream shape.
    Stream,
    /// A capture-shape agent: `codex`, which gets its prompt as argv.
    Capture,
}

/// What a shape's fake agent does once launched.
#[derive(Debug, Clone, Copy)]
enum AgentRun {
    /// Stays running until it is ended.
    Waiting,
    /// Commits one empty commit, reports success and exits 0.
    Finishing,
}

impl Shape {
    fn label(self) -> &'static str {
        match self {
            Shape::Stream => "stream",
            Shape::Capture => "capture",
        }
    }

    /// The `--agent` value that selects this shape.
    fn agent(self) -> &'static str {
        match self {
            Shape::Stream => "claude",
            Shape::Capture => "codex",
        }
    }

    /// This shape's fake agent doing `run`. A capture agent logs its argv and
    /// stdin under `logs`.
    fn fake_bin(self, logs: &Path, run: AgentRun) -> common::FakeBin {
        match (self, run) {
            (Shape::Stream, AgentRun::Waiting) => common::fake_bin_dir(WAITING_CLAUDE),
            (Shape::Stream, AgentRun::Finishing) => common::fake_bin_dir(FINISHING_CLAUDE),
            (Shape::Capture, AgentRun::Waiting) => common::waiting_capture_agent_bin(logs),
            (Shape::Capture, AgentRun::Finishing) => common::capture_agent_bin(logs),
        }
    }
}

/// `devflow start` for `phase` in supervise mode, with `fake_bin` first on PATH.
fn run_start(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &common::FakeBin,
    shape: Shape,
) -> Output {
    run_start_with(home, root, phase, fake_bin, shape, &[])
}

/// [`run_start`] with `extra` start flags (for example `--until plan`).
fn run_start_with(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &common::FakeBin,
    shape: Shape,
    extra: &[&str],
) -> Output {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    common::hermetic_devflow(home)
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            shape.agent(),
            "--mode",
            "supervise",
            "--no-worktree",
        ])
        .args(extra)
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .output()
        .expect("run devflow start")
}

/// How long the tests below wait for a supervisor to act on a signal, or a
/// stage chain to reach its stop point.
const RUN_WAIT: Duration = Duration::from_secs(60);

/// A `(code, line)` stop at a run's `--until <stage>` cap (#376, D-03): exit 0 and
/// the cap's line.
fn assert_until_cap(phase: PhaseId, stage: &str, (code, line): (i32, String)) {
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!(
            "phase {phase}: stopped after {stage} completed (--until {stage}) — "
        )),
        "{line}"
    );
}

/// A `(code, line)` stop at a finished run (#376, D-03): exit 0 and the finish line.
fn assert_finished(phase: PhaseId, (code, line): (i32, String)) {
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!("phase {phase}: finished — ")),
        "{line}"
    );
}

/// A fake `claude` that answers `--version` and the canary like
/// [`WAITING_CLAUDE`], commits one empty commit as its "work", prints the
/// success marker and exits 0 on its own.
const FINISHING_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
git commit -q --allow-empty -m "fake stage work"
printf 'work done\nDEVFLOW_RESULT: {"status":"success","commits":1}\n'
exit 0"#;

/// The `stage_launched` events recorded for `phase`.
fn stage_launched_count(root: &Path, phase: PhaseId) -> usize {
    fs::read_to_string(devflow_core::events::events_path(root))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| {
            phase.matches_json(event.get("phase"))
                && event["event"].as_str() == Some("stage_launched")
        })
        .count()
}

/// The pids of the live members of process group `pgid`. Zombies do not
/// count: a CI job container's PID 1 never reaps an orphaned one
/// (`test_support::live_group_members`).
fn group_members(pgid: u32) -> Vec<u32> {
    devflow_core::test_support::live_group_members(pgid)
}

/// Poll `done` every 25 ms until it holds or `within` elapses.
fn holds_within(within: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The stop reason the runner records for a SIGTERM (`runner_stop_reason`).
const RUNNER_SIGTERM_REASON: &str = "stopped by SIGTERM to the runner";

/// The phase's unit name as the binary derives it (`service::unit_name`).
fn unit_name(root: &Path, phase: PhaseId) -> String {
    format!(
        "devflow-{:016x}-{}.service",
        devflow_core::registry::path_digest(root),
        phase.padded()
    )
}

/// The runner pid the fake `systemd-run` recorded for `phase`'s unit under `home`.
fn recorded_runner_pid(home: &common::HermeticHome, root: &Path, phase: PhaseId) -> Option<u32> {
    fs::read_to_string(
        home.service_bin()
            .join(format!("{}.pid", unit_name(root, phase))),
    )
    .ok()
    .and_then(|text| text.trim().parse().ok())
}

/// Every runner pid the fake `systemd-run` recorded under `home`.
fn recorded_runner_pids(home: &common::HermeticHome) -> Vec<u32> {
    let Ok(entries) = fs::read_dir(home.service_bin()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pid"))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| text.trim().parse::<u32>().ok())
        .collect()
}

/// The recorded runners under `home` that still run the runner verb.
fn live_runners(home: &common::HermeticHome) -> Vec<u32> {
    recorded_runner_pids(home)
        .into_iter()
        .filter(|pid| common::runs_the_runner_verb(*pid))
        .collect()
}

/// Whether every runner the fake `systemd-run` recorded under `home` has exited
/// within `within`. Ends nothing: a run still live reads `false`, so a caller can
/// count a run's events only once nothing can add to them.
fn runners_exited_within(home: &common::HermeticHome, within: Duration) -> bool {
    holds_within(within, || live_runners(home).is_empty())
}

/// A fake agent for `shape` that writes its pid (its group's leader) to `pid_file`
/// and stays running until it is ended.
fn waiting_bin_recording_pid(shape: Shape, logs: &Path, pid_file: &Path) -> common::FakeBin {
    let record = format!("echo $$ > '{}'\nsleep 120", pid_file.display());
    match shape {
        Shape::Stream => common::fake_bin_dir(&WAITING_CLAUDE.replace("sleep 120", &record)),
        Shape::Capture => common::capture_agent_bin_then(logs, &record),
    }
}

/// D-05 at the CLI level (999.134) for one shape: SIGTERM to the runner the unit
/// runs ends the run. The agent group is gone, `state.stopped` carries the runner's
/// SIGTERM reason, and no further `stage_launched` is recorded.
fn sigterm_stops_for(shape: Shape, phase: PhaseId) {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    init_repo(&root, phase);
    let logs = tempfile::tempdir().unwrap();
    let agent_pid_file = logs.path().join("agent.pid");
    let fake_bin = waiting_bin_recording_pid(shape, logs.path(), &agent_pid_file);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);

    let output = run_start(&home, &root, phase, &fake_bin, shape);
    // Rule case 2 (#376): the agent parks by design, so start follows to 75.
    common::the_still_running_line(&output, &phase.to_string());
    let pid = recorded_runner_pid(&home, &root, phase)
        .unwrap_or_else(|| panic!("{shape:?}: start launched no runner"));
    assert!(
        common::runs_the_runner_verb(pid),
        "{shape:?}: the recorded pid {pid} runs the runner verb"
    );
    assert!(
        holds_within(RUN_WAIT, || agent_pid_file.is_file()),
        "{shape:?}: the agent starts"
    );
    let agent_pgid: u32 = fs::read_to_string(&agent_pid_file)
        .expect("read the agent's pid")
        .trim()
        .parse()
        .expect("a pid");
    assert_eq!(
        stage_launched_count(&root, phase),
        1,
        "{shape:?}: one launch"
    );
    assert!(
        !group_members(agent_pgid).is_empty(),
        "{shape:?}: the agent group is running before the signal"
    );

    let signed = libc::pid_t::try_from(pid).expect("pid fits pid_t");
    assert!(signed > 1, "refusing to signal pid {signed}");
    // SAFETY: `signed > 1` names the runner this test's fake launcher recorded,
    // whose argv was just checked.
    assert_eq!(
        unsafe { libc::kill(signed, libc::SIGTERM) },
        0,
        "SIGTERM {pid}"
    );

    assert!(
        holds_within(RUN_WAIT, || !common::runs_the_runner_verb(pid)),
        "{shape:?}: the runner {pid} exits after SIGTERM"
    );
    assert_eq!(
        group_members(agent_pgid),
        Vec::<u32>::new(),
        "{shape:?}: the agent group {agent_pgid} is gone"
    );
    let state = devflow_core::workflow::load_state(&root, phase).expect("reload state");
    assert!(state.stopped, "{shape:?}: state.stopped after the signal");
    assert_eq!(
        state.stop_reason.as_deref(),
        Some(RUNNER_SIGTERM_REASON),
        "{shape:?}: the runner's stop reason"
    );
    assert_eq!(
        stage_launched_count(&root, phase),
        1,
        "{shape:?}: no stage_launched after the signal"
    );
}

/// The control for [`sigterm_stops_for`]: the same launch, whose fake agent
/// exits 0 on its own, advances in-process and launches the next stage, so a
/// following `stage_launched` names Plan (the launched stage was passed to the
/// advance). `--until plan` stops the chain at the Plan boundary.
fn finishing_run_advances_for(shape: Shape, phase: PhaseId) {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    init_repo(&root, phase);
    let logs = tempfile::tempdir().unwrap();
    let fake_bin = shape.fake_bin(logs.path(), AgentRun::Finishing);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);

    let output = run_start_with(&home, &root, phase, &fake_bin, shape, &["--until", "code"]);
    // Rule case 3 (#376): the chain stops at its cap, perhaps after a 75.
    assert_until_cap(
        phase,
        "code",
        common::follow_to_a_stop(&home, &root, &phase.to_string(), output, None),
    );
    assert!(
        holds_within(RUN_WAIT, || stage_launched_count(&root, phase) >= 2),
        "{shape:?} control: a completed agent must advance and launch the next stage\n{}",
        fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default()
    );
    let events = fs::read_to_string(devflow_core::events::events_path(&root)).unwrap();
    let launched: Vec<serde_json::Value> = events
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["event"].as_str() == Some("stage_launched"))
        .collect();
    assert_eq!(launched[0]["stage"], "plan", "{shape:?}: {launched:?}");
    assert_eq!(launched[1]["stage"], "code", "{shape:?}: {launched:?}");
    assert_eq!(
        launched[1]["launch"],
        shape.label(),
        "{shape:?}: {launched:?}"
    );
    assert!(
        holds_within(RUN_WAIT, || devflow_core::workflow::load_state(
            &root, phase
        )
        .is_ok_and(|state| state.stopped)),
        "{shape:?} control: the chain stops at --until code"
    );
}

#[test]
fn sigterm_to_a_live_supervisor_ends_the_run_without_advancing() {
    sigterm_stops_for(Shape::Stream, PhaseId::new(63));
    sigterm_stops_for(Shape::Capture, PhaseId::new(64));
    finishing_run_advances_for(Shape::Stream, PhaseId::new(65));
    finishing_run_advances_for(Shape::Capture, PhaseId::new(66));
}

/// Re-homed from `devflow-core/tests/monitor_e2e.rs` (50-11): a library test
/// binary cannot re-exec the binary, so the capture-result check runs on the
/// real binary. A capture-shape run, launched by `start` as a runner unit, whose
/// fake agent prints a `DEVFLOW_RESULT` marker and exits 0: Layers 1–2 evaluate
/// to Success from the files the runner wrote, and the runner's own advance
/// recorded the same verdict.
#[test]
fn capture_supervisor_owns_a_fake_agent_and_records_devflow_result() {
    let phase = PhaseId::new(67);
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    init_repo(&root, phase);
    let logs = tempfile::tempdir().unwrap();
    let fake_bin = Shape::Capture.fake_bin(logs.path(), AgentRun::Finishing);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);

    let output = run_start_with(
        &home,
        &root,
        phase,
        &fake_bin,
        Shape::Capture,
        &["--until", "plan"],
    );
    assert_until_cap(
        phase,
        "plan",
        common::follow_to_a_stop(&home, &root, &phase.to_string(), output, None),
    );
    assert!(
        holds_within(RUN_WAIT, || devflow_core::workflow::load_state(
            &root, phase
        )
        .is_ok_and(|state| state.stopped)),
        "the run stops at --until plan once its runner advanced"
    );

    let stdout = fs::read_to_string(devflow_core::agent_result::stdout_path(&root, phase)).unwrap();
    assert!(
        stdout.contains("DEVFLOW_RESULT"),
        "captured stdout missing marker: {stdout:?}"
    );
    let exit = fs::read_to_string(devflow_core::agent_result::exit_code_path(&root, phase))
        .expect("the runner records the exit code");
    assert_eq!(exit.trim(), "0");

    let state = devflow_core::workflow::load_state(&root, phase).unwrap();
    let git_flow = devflow_core::config::git_flow_for_run(&root, state.base_branch.as_deref());
    let result = devflow_core::agent_result::evaluate_agent_result(&root, &state, &git_flow)
        .expect("evaluate the runner's files");
    assert_eq!(
        result.status,
        devflow_core::agent_result::AgentStatus::Success,
        "{result:?}"
    );
    let events = fs::read_to_string(devflow_core::events::events_path(&root)).unwrap();
    assert!(
        events
            .lines()
            .any(|line| line.contains("\"advance_evaluated\"")
                && line.contains("\"status\":\"success\"")),
        "the runner's in-process advance evaluated the stage as success:\n{events}"
    );
    // The assertions above hold for a stream launch too: a stream-shape
    // stage also writes the stdout and exit-code files. This one is the
    // shape check.
    let launches: Vec<serde_json::Value> = events
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["event"].as_str() == Some("stage_launched"))
        .map(|event| event["launch"].clone())
        .collect();
    assert_eq!(
        launches,
        vec![serde_json::Value::from(Shape::Capture.label())],
        "the one launch ran in the capture shape:\n{events}"
    );

    // The fake codex ran with the codex driver's argv, and the capture shape
    // gave it no stdin: the prompt travels as argv.
    let argv = fs::read_to_string(logs.path().join(common::AGENT_ARGV_LOG))
        .expect("the fake codex logs its argv");
    let argv: Vec<&str> = argv.lines().collect();
    assert!(
        argv.contains(&"exec") && argv.contains(&"--json"),
        "the fake codex got the codex driver's argv: {argv:?}"
    );
    let stdin = fs::read_to_string(logs.path().join(common::AGENT_STDIN_LOG))
        .expect("the fake codex logs its stdin");
    assert_eq!(stdin, "", "the capture shape gives the agent no stdin");
}

// ---------------------------------------------------------------------------
// 50-15 (R-1, V-12): two `devflow start` launches racing for one phase yield
// exactly one live runner and one agent group.
// ---------------------------------------------------------------------------

/// Bounds any gate a launched run parks at, as the 48-19 refusal tests do.
const RACE_GATE_TIMEOUT_SECS: &str = "15";

/// A spawned `devflow start` for `phase` with the arguments the 48-19
/// live-run refusal tests use (supervise mode, `--no-worktree`, the capture
/// shape), so a loser fails only at a live-run refusal, never at an earlier
/// one.
fn spawn_start(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &common::FakeBin,
) -> std::process::Child {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    common::hermetic_devflow(home)
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            Shape::Capture.agent(),
            "--mode",
            "supervise",
            "--no-worktree",
        ])
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", RACE_GATE_TIMEOUT_SECS)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn devflow start")
}

/// Whether `phase`'s runner lock under `root` probes Live.
fn runner_lock_live(root: &Path, phase: PhaseId) -> bool {
    devflow_core::liveness::probe(&devflow_core::liveness::runner_lock_path(root, phase))
        .is_ok_and(|held| held == devflow_core::liveness::Held::Live)
}

#[test]
fn two_concurrent_starts_yield_exactly_one_live_supervisor() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(63);
    init_repo(&root, phase);
    let logs = tempfile::tempdir().unwrap();
    let agent_pid_file = logs.path().join("agent.pid");
    let fake_bin = waiting_bin_recording_pid(Shape::Capture, logs.path(), &agent_pid_file);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);

    let first = spawn_start(&home, &root, phase, &fake_bin);
    let second = spawn_start(&home, &root, phase, &fake_bin);
    let outputs = [
        common::output_within_the_follow(first, "the first start"),
        common::output_within_the_follow(second, "the second start"),
    ];

    let report = |output: &Output| {
        format!(
            "status {:?}\nstdout: {}\nstderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    // Rule case 2 (#376): the winner's agent parks, so it follows to 75.
    let winners: Vec<&Output> = outputs
        .iter()
        .filter(|output| output.status.code() == Some(common::STILL_RUNNING))
        .collect();
    assert_eq!(
        winners.len(),
        1,
        "exactly one racing start must launch and follow its run\nfirst: {}\nsecond: {}",
        report(&outputs[0]),
        report(&outputs[1])
    );
    common::the_still_running_line(winners[0], &phase.to_string());
    let loser = outputs
        .iter()
        .find(|output| output.status.code() != Some(common::STILL_RUNNING))
        .expect("one start lost");
    assert!(
        !loser.status.success(),
        "the loser is refused\n{}",
        report(loser)
    );
    let stderr = String::from_utf8_lossy(&loser.stderr);
    // While the winner launches its unit, its phase holder decides, and the loser is
    // told to run again once that verb returns; once its runner holds the runner lock,
    // the lock does, and the loser is told to stop the live run first. Either is a
    // correct refusal, and which one depends on the timing of this run.
    let refused_by = if stderr.contains(&format!("another DevFlow verb holds phase {phase}")) {
        "the holder"
    } else if stderr.contains(&format!("devflow stop --phase {phase}")) {
        "the runner lock"
    } else {
        panic!(
            "the loser must be refused by the holder or by the runner lock naming \
             `devflow stop`\n{}",
            report(loser)
        );
    };
    println!("the loser was refused by {refused_by}");

    let runners = live_runners(&home);
    assert_eq!(
        runners.len(),
        1,
        "exactly one runner may run: {runners:?}\nloser: {}",
        report(loser)
    );
    assert!(
        runner_lock_live(&root, phase),
        "the winner's runner holds the runner lock"
    );
    assert!(
        holds_within(RUN_WAIT, || agent_pid_file.is_file()),
        "the winner's agent starts"
    );
    let agent_pgid: u32 = fs::read_to_string(&agent_pid_file)
        .expect("read the agent's pid")
        .trim()
        .parse()
        .expect("a pid");
    assert!(
        !group_members(agent_pgid).is_empty(),
        "the one agent group {agent_pgid} must be live"
    );
}

#[test]
fn two_starts_for_different_phases_yield_two_live_supervisors() {
    let home = common::HermeticHome::new();
    let repos = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let roots: Vec<std::path::PathBuf> = repos
        .iter()
        .map(|repo| repo.path().canonicalize().unwrap())
        .collect();
    let phases = [PhaseId::new(64), PhaseId::new(65)];
    for (root, phase) in roots.iter().zip(phases) {
        init_repo(root, phase);
    }
    let logs = tempfile::tempdir().unwrap();
    let fake_bin = Shape::Capture.fake_bin(logs.path(), AgentRun::Waiting);
    let _reapers: Vec<common::LaunchedRunReaper> = roots
        .iter()
        .zip(phases)
        .map(|(root, phase)| common::LaunchedRunReaper::for_home(&home, root, phase))
        .collect();

    let first = spawn_start(&home, &roots[0], phases[0], &fake_bin);
    let second = spawn_start(&home, &roots[1], phases[1], &fake_bin);
    for (child, phase) in [first, second].into_iter().zip(phases) {
        let output = common::output_within_the_follow(child, &format!("phase {phase}'s start"));
        // Rule case 2 (#376): a start with no rival launches, and its parked agent
        // makes the follow exit 75.
        common::the_still_running_line(&output, &phase.to_string());
    }

    let runners = live_runners(&home);
    assert_eq!(
        runners.len(),
        2,
        "the counting must see both live runners: {runners:?}"
    );
    for (root, phase) in roots.iter().zip(phases) {
        assert!(
            runner_lock_live(root, phase),
            "phase {phase}: its runner holds its runner lock"
        );
    }
}

// ---- 50-26: WR-03 on the real `devflow __runner` binary ------------------
//
// A completed stream run whose agent left a process holding its stdout must
// reach its advance. Each run is a `__runner` started directly (no unit), over
// a seeded Code-stage state that halts at `--until code`.

/// A repository on `develop` with `feature/phase-NN` one commit ahead of it.
/// Named apart from [`init_repo`] (develop only, with a ROADMAP entry, used by
/// the `start` tests): the commit ahead is what lets Layer 2 classify the
/// Code run `Success`, so the advance reaches `transition`'s `--until` halt
/// (as `auto_chain_flag_e2e.rs`'s `init_repo` makes it).
fn init_repo_with_feature_branch(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::write(root.join("README.md"), "base\n").unwrap();
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-q", "-m", "base"]);

    let branch = format!("feature/phase-{padded}", padded = phase.padded());
    git(root, &["checkout", "-q", "-b", &branch]);
    fs::write(root.join("work.txt"), "agent work\n").unwrap();
    git(root, &["add", "work.txt"]);
    git(root, &["commit", "-q", "-m", "agent work"]);
}

/// The Claude top-level result line the held-stdout agent prints.
const HELD_RESULT_LINE: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"DEVFLOW_RESULT: {\"status\":\"success\"}"}"#;

/// The holder record `<pid> <start>` at `record`, when it exists and parses.
fn read_holder_record(record: &Path) -> Option<(u32, u64)> {
    let text = fs::read_to_string(record).ok()?;
    let mut fields = text.split_whitespace();
    let pid = fields.next()?.parse().ok()?;
    let start = fields.next()?.parse().ok()?;
    fields.next().is_none().then_some((pid, start))
}

/// A `devflow __runner` started directly over a seeded Code-stage state
/// (`Mode::Supervise`, `stop_until = Some(Stage::Code)`), with production's
/// idle timeout, running a fake `claude`: it reads one line, prints
/// [`HELD_RESULT_LINE`], starts its holder as a background job, records it
/// (`<pid> <start>` while the holder is its unreaped child, as the core tests'
/// fixture rule says) and exits 0.
///
/// Dropped, it SIGKILLs and reaps the runner through its own `Child` if it
/// still runs, then SIGKILLs the holder by its recorded pid only while
/// [`devflow_core::agent::is_same_process`] holds. It signals nothing else.
struct HeldStdoutRun {
    runner: Option<std::process::Child>,
    root: std::path::PathBuf,
    phase: PhaseId,
    record: std::path::PathBuf,
    hold: std::path::PathBuf,
    log: std::path::PathBuf,
    aux_path: std::path::PathBuf,
    _fake_bin: common::FakeBin,
    _repo: tempfile::TempDir,
    _aux: tempfile::TempDir,
    /// Every `devflow` child's `HOME` and cache. Declared last so it drops
    /// after the rest of the fixture.
    _home: common::HermeticHome,
}

impl HeldStdoutRun {
    /// Seed the repository and state for `phase`, then spawn the runner with
    /// `holder` as the agent's leftover. `hold` sets
    /// `DEVFLOW_TEST_STREAM_WAIT_HOLD` on the runner.
    fn spawn(phase: PhaseId, holder: &str, hold: bool) -> Self {
        let repo = tempfile::tempdir().unwrap();
        let aux = tempfile::tempdir().unwrap();
        // The binary canonicalizes `--project`, so the fixture must too.
        let root = repo.path().canonicalize().unwrap();
        init_repo_with_feature_branch(&root, phase);
        fs::create_dir_all(root.join(".planning")).unwrap();
        fs::write(
            root.join(".planning/config.json"),
            r#"{"workflow":{"_auto_chain_active":false}}"#,
        )
        .unwrap();
        let mut state = devflow_core::state::State::new(
            phase,
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Supervise,
            root.clone(),
        );
        state.stage = devflow_core::stage::Stage::Code;
        state.stop_until = Some(devflow_core::stage::Stage::Code);
        state.stopped = false;
        devflow_core::workflow::save_state(&state).unwrap();

        let aux_path = aux.path().to_path_buf();
        let record = aux_path.join("holder");
        let hold_path = aux_path.join("hold");
        let log = aux_path.join("runner.stderr");
        let fake_bin = common::fake_bin_dir(&format!(
            "if [ \"$1\" = \"--version\" ]; then echo \"2.1.220 (Claude Code)\"; exit 0; fi\n\
             PATH=/usr/bin:/bin\n\
             IFS= read -r turn || exit 91\n\
             case \"$turn\" in\n\
               *DEVFLOW_DELIVERY_CANARY_*)\n\
                 token=$(printf '%s' \"$turn\" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)\n\
                 printf '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"session_id\":\"s-fake\",\"result\":\"%s\"}}\\n' \"$token\"\n\
                 exit 0\n\
                 ;;\n\
             esac\n\
             printf '%s\\n' '{HELD_RESULT_LINE}'\n\
             {holder} &\n\
             holder=$!\n\
             echo \"$holder $(cut -d' ' -f22 /proc/$holder/stat)\" > '{record}.tmp'\n\
             mv '{record}.tmp' '{record}'\n\
             exit 0",
            record = record.display()
        ));

        let home = common::HermeticHome::new();
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
        let mut command = common::hermetic_devflow(&home);
        command
            .hermetic_path(path)
            .env_remove("NOTIFY_SOCKET")
            .current_dir(&root)
            .arg("__runner")
            .arg("--project")
            .arg(&root)
            .arg("--phase")
            .arg(phase.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(fs::File::create(&log).expect("create the runner's stderr log"));
        if hold {
            command.env("DEVFLOW_TEST_STREAM_WAIT_HOLD", &hold_path);
        }
        let runner = command.spawn().expect("spawn devflow __runner");
        Self {
            runner: Some(runner),
            root,
            phase,
            record,
            hold: hold_path,
            log,
            aux_path,
            _fake_bin: fake_bin,
            _repo: repo,
            _aux: aux,
            _home: home,
        }
    }

    /// The holder the agent recorded, waited for up to 30 s and required to
    /// name a live process.
    fn holder(&self) -> (u32, u64) {
        if !holds_within(Duration::from_secs(30), || {
            read_holder_record(&self.record).is_some()
        }) {
            panic!(
                "FIXTURE: no holder record at {} within 30 s; runner stderr: {}",
                self.record.display(),
                self.stderr_log()
            );
        }
        let (pid, start) = read_holder_record(&self.record).expect("the record parses");
        if pid <= 1 || devflow_core::agent::process_start_time(pid) != Some(start) {
            panic!("FIXTURE: the holder record ({pid} {start}) names no live process");
        }
        (pid, start)
    }

    /// The runner's exit status, polled for up to `within`.
    fn wait_exit(&mut self, within: Duration) -> Option<std::process::ExitStatus> {
        let runner = self.runner.as_mut().expect("the runner is still owned");
        let mut status = None;
        holds_within(within, || {
            status = runner.try_wait().expect("poll the runner");
            status.is_some()
        });
        status
    }

    fn stderr_log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn state(&self) -> devflow_core::state::State {
        devflow_core::workflow::load_state(&self.root, self.phase).expect("load the phase's state")
    }

    fn exit_file(&self) -> String {
        fs::read_to_string(devflow_core::agent_result::exit_code_path(
            &self.root, self.phase,
        ))
        .expect("read the exit file")
        .trim()
        .to_string()
    }

    /// Every `name` event for this phase, each as its JSON object. Fields are
    /// indexed on the map, so a missing one panics instead of reading as a
    /// default.
    fn events(&self, name: &str) -> Vec<serde_json::Map<String, serde_json::Value>> {
        let phase = serde_json::json!(self.phase);
        fs::read_to_string(devflow_core::events::events_path(&self.root))
            .unwrap_or_default()
            .lines()
            .map(
                |line| match serde_json::from_str::<serde_json::Value>(line) {
                    Ok(serde_json::Value::Object(map)) => map,
                    other => panic!("an event line is not a JSON object: {line:?} ({other:?})"),
                },
            )
            .filter(|map| map["event"] == name && map["phase"] == phase)
            .collect()
    }

    /// Exactly one `stream_wait_bounded` event, naming only the reader, with
    /// the capture closed.
    fn assert_one_reader_bound(&self) {
        let bounded = self.events("stream_wait_bounded");
        assert!(
            bounded.len() == 1,
            "WR-03: expected exactly one stream_wait_bounded event, found {bounded:?}"
        );
        assert_eq!(bounded[0]["unfinished"], serde_json::json!(["reader"]));
        assert_eq!(bounded[0]["capture_closed"], serde_json::json!(true));
    }

    /// E1 and E2 after the runner exited 0: the run reached its advance and
    /// halted at `--until code`.
    fn assert_reached_advance(&self, holder: (u32, u64), stdout_held: bool) {
        assert!(
            devflow_core::agent::is_same_process(holder.0, holder.1),
            "the holder still runs: the runner's wait ended, not the holder"
        );
        assert_eq!(self.exit_file(), "0");
        let state = self.state();
        assert!(state.stopped, "the run halted at --until code: {state:?}");
        assert_eq!(
            state.stop_reason,
            Some(format!(
                "stopped after {} completed (--until {})",
                devflow_core::stage::Stage::Code,
                devflow_core::stage::Stage::Code
            ))
        );
        let finished: Vec<_> = self
            .events("workflow_finished")
            .into_iter()
            .filter(|event| event["reason"] == "stopped_at")
            .collect();
        assert_eq!(finished.len(), 1, "one stopped_at halt: {finished:?}");
        if stdout_held {
            self.assert_one_reader_bound();
        } else {
            let bounded = self.events("stream_wait_bounded");
            assert!(
                bounded.is_empty(),
                "a released stdout is not a bounded wait: {bounded:?}"
            );
        }
    }
}

impl Drop for HeldStdoutRun {
    fn drop(&mut self) {
        if let Some(mut runner) = self.runner.take()
            && matches!(runner.try_wait(), Ok(None))
        {
            let _ = runner.kill();
            let _ = runner.wait();
        }
        if let Some((pid, start)) = read_holder_record(&self.record)
            && let Ok(signed) = libc::pid_t::try_from(pid)
            && signed > 1
            && devflow_core::agent::is_same_process(pid, start)
        {
            // SAFETY: `signed > 1` is the holder this run's agent recorded,
            // confirmed by its start time to still be that process.
            unsafe { libc::kill(signed, libc::SIGKILL) };
        }
    }
}

/// E1 (fail-first): a completed stream run whose agent left `sleep 300`
/// holding its stdout reaches its advance on the real binary, under the
/// production idle timeout.
#[test]
fn a_completed_stream_run_reaches_its_advance_while_a_leftover_process_holds_stdout() {
    let mut run = HeldStdoutRun::spawn(PhaseId::new(72), "sleep 300", false);
    let holder = run.holder();
    let Some(status) = run.wait_exit(Duration::from_secs(30)) else {
        panic!(
            "WR-03: the __runner still runs 30 s after its agent exited while holder {} holds \
             its stdout; stderr: {}",
            holder.0,
            run.stderr_log()
        );
    };
    assert!(
        status.success(),
        "runner exited {status:?}; stderr: {}",
        run.stderr_log()
    );
    run.assert_reached_advance(holder, true);
}

/// E2 (control): with the holder on `/dev/null`, the hold before the stream
/// thread wait is reached on the unfixed and the fixed code alike, so this
/// proves the binary under test honours the test-support hold (agy-4), and
/// the run then reaches its advance with no bounded wait.
#[test]
fn a_completed_stream_run_reaches_its_advance_once_its_leftover_process_released_stdout() {
    let mut run = HeldStdoutRun::spawn(
        PhaseId::new(73),
        "sleep 300 </dev/null >/dev/null 2>&1",
        true,
    );
    let holder = run.holder();
    let held = run.aux_path.join("hold.held");
    if !holds_within(Duration::from_secs(30), || held.exists()) {
        panic!(
            "HOLD-UNREACHABLE: the runner never reached the stream-wait hold within 30 s, so \
             this binary lacks the test-support hold; stderr: {}",
            run.stderr_log()
        );
    }
    fs::write(&run.hold, "").expect("release the hold");
    let Some(status) = run.wait_exit(Duration::from_secs(30)) else {
        panic!(
            "WR-03: the released __runner still runs 30 s later; stderr: {}",
            run.stderr_log()
        );
    };
    assert!(
        status.success(),
        "runner exited {status:?}; stderr: {}",
        run.stderr_log()
    );
    run.assert_reached_advance(holder, false);
}

// ---- 52-08: a run whose Validate passes ends as finished (CUT-02) ---------
//
// Validate is the last stage. A passing Validate ends the run through
// `finish_run`: one `workflow_finished` with `{"reason":"finished",
// "shipped":false}`, one notify, the state kept and marked finished, the
// worktree and branch kept. The `--until plan` halt is the opposite case.

/// [`FINISHING_CLAUDE`] whose marker also reports `"verdict":"pass"`, so its
/// Validate pass reads as Layer 1 Success plus a Pass verdict.
fn passing_claude() -> String {
    FINISHING_CLAUDE.replace(
        r#"{"status":"success","commits":1}"#,
        r#"{"status":"success","commits":1,"verdict":"pass"}"#,
    )
}

/// How long a finished run's runners get to exit before the events are
/// counted. Counting earlier could miss a second notify still to come.
const EXIT_WAIT: Duration = Duration::from_secs(30);

/// One auto run's fixture: a hermetic home, a repository with the
/// `.planning/config.json` auto mode's unattended check reads, a passing fake
/// `claude` first on PATH, a notify command that appends one line per call to
/// a log outside the repository, and a `gsd_run` stub under the home that
/// answers GSD's verification status `passed` (52-22: Validate passes only
/// when GSD reports `passed` too).
struct FinishRig {
    home: common::HermeticHome,
    _repo: tempfile::TempDir,
    root: std::path::PathBuf,
    phase: PhaseId,
    fake_bin: common::FakeBin,
    notify: tempfile::TempDir,
    gsd_logs: tempfile::TempDir,
}

impl FinishRig {
    fn new(phase: PhaseId) -> Self {
        Self::with_claude(phase, |_| passing_claude())
    }

    /// [`new`](Self::new) with the fake `claude` body `agent(notify_dir)`
    /// returns, for an agent that writes a log beside the notify log.
    fn with_claude(phase: PhaseId, agent: impl FnOnce(&Path) -> String) -> Self {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        init_repo(&root, phase);
        fs::write(
            root.join(".planning/config.json"),
            "{\n  \"workflow\": {\n    \"auto_advance\": true,\n    \"_auto_chain_active\": false\n  }\n}\n",
        )
        .unwrap();
        // A pre-written plan with no checkpoint, so auto mode's unattended
        // Code preflight has a plan to read.
        let padded = phase.padded();
        let plan = format!(".planning/phases/{padded}-fixture/{padded}-01-PLAN.md");
        fs::write(
            root.join(&plan),
            format!(
                "---\nphase: {padded}-fixture\nplan: 01\ntype: execute\nautonomous: true\n---\n\n<tasks>\n<task type=\"auto\"><name>stub</name></task>\n</tasks>\n"
            ),
        )
        .unwrap();
        git(&root, &["add", ".planning/config.json", &plan]);
        git(&root, &["commit", "-q", "-m", "auto config and plan"]);
        let notify = tempfile::tempdir().unwrap();
        let rig = Self {
            home,
            _repo: repo,
            root,
            phase,
            fake_bin: common::fake_bin_dir(&agent(notify.path())),
            notify,
            gsd_logs: tempfile::tempdir().unwrap(),
        };
        rig.stub_gsd(&[devflow_core::test_support::gsd_status_json(
            GsdStatus::Passed,
        )]);
        rig
    }

    /// Replace the run's `gsd_run` stub with one answering `responses`, one per
    /// verification-status read.
    fn stub_gsd(&self, responses: &[&str]) {
        common::stub_gsd_run(&self.home, responses, self.gsd_logs.path());
    }

    /// The calls the `gsd_run` stub logged, as `(working directory, argv)`.
    fn gsd_calls(&self) -> Vec<(std::path::PathBuf, String)> {
        common::gsd_run_calls(self.gsd_logs.path())
    }

    fn notify_log(&self) -> std::path::PathBuf {
        self.notify.path().join("notify.log")
    }

    /// `devflow start --phase N --agent claude --mode auto`, plus `extra`, in
    /// a phase worktree. The start follows its run (#376), so the caller passes
    /// the output to [`follow`](Self::follow) and asserts the stop it expects.
    fn start(&self, extra: &[&str]) -> Output {
        self.start_in("auto", extra)
    }

    /// [`start`](Self::start) in `mode` (`auto` or `supervise`).
    fn start_in(&self, mode: &str, extra: &[&str]) -> Output {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = format!(
            "{}:{}",
            self.fake_bin.path.display(),
            existing.to_string_lossy()
        );
        let notify_cmd = format!(
            "printf 'notify stage=%s\\n' \"$DEVFLOW_GATE_STAGE\" >> '{}'",
            self.notify_log().display()
        );
        common::hermetic_devflow(&self.home)
            .args([
                "start",
                "--phase",
                &self.phase.to_string(),
                "--agent",
                "claude",
                "--mode",
                mode,
            ])
            .args(extra)
            .arg(&self.root)
            .current_dir(&self.root)
            .hermetic_path(path)
            .env("DEVFLOW_GATE_NOTIFY_CMD", notify_cmd)
            .output()
            .expect("run devflow start")
    }

    /// Rule case 3 (#376): `output`, a following verb's, followed to the run's next
    /// stop with `devflow wait`; that stop's code and line. `answered` is the gate the
    /// verb answered, which the stop must not name.
    fn follow(&self, output: Output, answered: Option<&str>) -> (i32, String) {
        common::follow_to_a_stop(
            &self.home,
            &self.root,
            &self.phase.to_string(),
            output,
            answered,
        )
    }

    /// A `(code, line)` stop at the run's open Validate gate (#376, D-03): exit 0
    /// and the gate line naming its approve command with the gate file's
    /// `--gate-id` (Plan 02).
    fn assert_at_validate_gate(&self, (code, line): (i32, String)) {
        let phase = self.phase;
        assert_eq!(code, 0, "{line}");
        assert!(
            line.starts_with(&format!("phase {phase}: waiting at its validate gate — ")),
            "{line}"
        );
        let gate = self.validate_gate();
        let gate_id = gate["gate_id"].as_str().expect("a gate id");
        assert!(
            line.contains(&format!(
                "`devflow gate approve {phase} --stage validate --gate-id {gate_id}`"
            )),
            "{line}"
        );
    }

    fn events(&self) -> Vec<serde_json::Value> {
        fs::read_to_string(devflow_core::events::events_path(&self.root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .collect()
    }

    fn events_text(&self) -> String {
        fs::read_to_string(devflow_core::events::events_path(&self.root)).unwrap_or_default()
    }

    fn positions(&self, name: &str) -> Vec<usize> {
        self.events()
            .iter()
            .enumerate()
            .filter(|(_, event)| event["event"] == name)
            .map(|(index, _)| index)
            .collect()
    }

    /// Wait until the run ends (a `workflow_finished` or a gate), then until
    /// every runner it started has exited, so nothing can add an event. A
    /// run that ends at a gate fails here: no run under test should gate.
    fn wait_for_end(&self) {
        common::wait_for(
            || {
                self.events().iter().any(|event| {
                    event["event"] == "workflow_finished" || event["event"] == "gate_fired"
                })
            },
            RUN_WAIT,
            &format!("the run of phase {} to end", self.phase),
        );
        assert!(
            self.positions("gate_fired").is_empty(),
            "the run ended at a gate, not finished; events:\n{}",
            self.events_text()
        );
        assert!(
            runners_exited_within(&self.home, EXIT_WAIT),
            "the run's runners did not exit after it ended; events:\n{}",
            self.events_text()
        );
    }

    fn notify_lines(&self) -> Vec<String> {
        fs::read_to_string(self.notify_log())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn state(&self) -> devflow_core::state::State {
        devflow_core::workflow::load_state(&self.root, self.phase).expect("the run's state")
    }

    fn git_out(&self, args: &[&str]) -> String {
        let output = devflow_core::test_support::git_command(&self.root)
            .args(args)
            .output()
            .expect("spawn git");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

#[test]
fn a_run_that_passes_validate_finishes_and_keeps_its_worktree() {
    let phase = PhaseId::new(81);
    let rig = FinishRig::new(phase);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_finished(phase, rig.follow(rig.start(&[]), None));
    rig.wait_for_end();
    let log = rig.events_text();
    let events = rig.events();

    let finished = rig.positions("workflow_finished");
    assert_eq!(finished.len(), 1, "one workflow_finished; events:\n{log}");
    let finish = &events[finished[0]];
    assert_eq!(
        payload_fields(finish),
        serde_json::json!({"reason": "finished", "shipped": false}),
        "the terminal payload; events:\n{log}"
    );

    assert_eq!(
        rig.notify_lines().len(),
        1,
        "notify fired exactly once: {:?}\nevents:\n{log}",
        rig.notify_lines()
    );
    let notified = rig.positions("notify_fired");
    assert_eq!(notified.len(), 1, "one notify_fired; events:\n{log}");
    assert!(
        notified[0] > finished[0],
        "notify_fired follows workflow_finished; events:\n{log}"
    );
    assert_eq!(events[notified[0]]["reason"], "finished", "{log}");

    for absent in ["workflow_shipped", "hook_run"] {
        assert!(
            rig.positions(absent).is_empty(),
            "no {absent} event; events:\n{log}"
        );
    }

    let state_file = devflow_core::workflow::state_path(&rig.root, phase);
    let raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_file).unwrap_or_else(|err| {
            panic!("the state file {} is kept: {err}", state_file.display())
        }))
        .expect("the kept state file parses");
    assert_eq!(raw["stopped"], true, "the kept state is stopped: {raw}");
    assert_eq!(raw["finished"], true, "the kept state is finished: {raw}");
    let state = rig.state();
    let worktree = state
        .worktree_path
        .clone()
        .expect("the run used a phase worktree");
    assert!(
        worktree.is_dir(),
        "the worktree {} is kept",
        worktree.display()
    );
    let branch = format!("feature/phase-{}", phase.padded());
    assert_eq!(
        rig.git_out(&["branch", "--list", &branch])
            .trim_start_matches(['*', '+', ' ']),
        branch,
        "the branch is kept"
    );

    let cache = rig.home.cache_dir();
    assert!(
        devflow_core::registry::roots_dir_in(&cache).is_dir(),
        "control: the launch registered the phase in this registry directory"
    );
    assert!(
        !devflow_core::registry::entry_path_in(&cache, &rig.root, phase).exists(),
        "the finished phase is deregistered"
    );
}

/// The `workflow_finished` events of `rig`'s run, payload fields only.
fn finished_payloads(rig: &FinishRig) -> Vec<serde_json::Value> {
    rig.events()
        .into_iter()
        .filter(|event| event["event"] == "workflow_finished")
        .map(|event| payload_fields(&event))
        .collect()
}

/// A `workflow_finished` event's payload fields. Its `launch_id` (Plan 12: every stop
/// record names its launch) must be a 16-digit hex id and is left out, because each
/// run draws a fresh one.
fn payload_fields(event: &serde_json::Value) -> serde_json::Value {
    let launch = event["launch_id"]
        .as_str()
        .unwrap_or_else(|| panic!("the stop record names its launch: {event}"));
    assert!(
        launch.len() == 16 && launch.chars().all(|digit| digit.is_ascii_hexdigit()),
        "a 16-digit hex launch id: {event}"
    );
    serde_json::Value::Object(
        event
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| !["v", "ts", "phase", "event", "launch_id"].contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}

/// The kept state file of `rig`'s run, read as JSON so an absent field fails
/// instead of reading as a default.
fn raw_state(rig: &FinishRig) -> serde_json::Value {
    let state_file = devflow_core::workflow::state_path(&rig.root, rig.phase);
    serde_json::from_str(
        &fs::read_to_string(&state_file)
            .unwrap_or_else(|err| panic!("the state file {} is kept: {err}", state_file.display())),
    )
    .expect("the kept state file parses")
}

/// The opposite case of the finish: `--until plan` halts with `stopped_at`,
/// notifies exactly once after `workflow_finished`, and is not finished.
#[test]
fn an_until_halt_finishes_with_stopped_at_and_notifies_once() {
    let phase = PhaseId::new(82);
    let rig = FinishRig::new(phase);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_until_cap(
        phase,
        "plan",
        rig.follow(rig.start(&["--until", "plan"]), None),
    );
    rig.wait_for_end();
    let log = rig.events_text();

    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "stopped_at", "stage": "plan"})],
        "one --until halt; events:\n{log}"
    );
    assert_eq!(
        rig.notify_lines().len(),
        1,
        "the halt notified exactly once: {:?}\nevents:\n{log}",
        rig.notify_lines()
    );
    let finished = rig.positions("workflow_finished");
    let notified = rig.positions("notify_fired");
    assert_eq!(notified.len(), 1, "one notify_fired; events:\n{log}");
    assert!(
        notified[0] > finished[0],
        "notify_fired follows workflow_finished; events:\n{log}"
    );
    assert_eq!(rig.events()[notified[0]]["reason"], "stopped_at", "{log}");
    let raw = raw_state(&rig);
    assert_eq!(raw["stopped"], true, "{raw}");
    assert_eq!(raw["finished"], false, "a halt is not a finish: {raw}");
}

/// Validate is the last stage, so `--until validate` on a run whose Validate
/// passes ends as finished, exactly like a run without `--until`: it never
/// reports `stopped_at` for Validate. [`an_until_halt_finishes_with_stopped_at_and_notifies_once`]
/// is its opposite case on the same harness.
#[test]
fn an_until_validate_run_that_passes_finishes_as_finished() {
    let phase = PhaseId::new(83);
    let rig = FinishRig::new(phase);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_finished(phase, rig.follow(rig.start(&["--until", "validate"]), None));
    rig.wait_for_end();
    let log = rig.events_text();

    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "finished", "shipped": false})],
        "one finish and no stopped_at; events:\n{log}"
    );
    assert_eq!(
        rig.notify_lines().len(),
        1,
        "notify fired exactly once: {:?}\nevents:\n{log}",
        rig.notify_lines()
    );
    let raw = raw_state(&rig);
    assert_eq!(raw["finished"], true, "{raw}");
}

/// D-35: a finished run stays inspectable. `cleanup` without `--force` keeps
/// its worktree, and `resume` refuses it, naming `devflow discard` and not
/// `devflow start` (52.1 D-09.1), without launching a stage that already passed.
#[test]
fn a_finished_run_is_kept_by_cleanup_and_refused_by_resume() {
    let phase = PhaseId::new(84);
    let rig = FinishRig::new(phase);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_finished(phase, rig.follow(rig.start(&[]), None));
    rig.wait_for_end();
    let state = rig.state();
    assert!(state.finished, "premise: the run finished: {state:?}");
    let worktree = state
        .worktree_path
        .clone()
        .expect("the run used a phase worktree");

    let cleanup = common::hermetic_devflow(&rig.home)
        .arg("cleanup")
        .arg(&rig.root)
        .current_dir(&rig.root)
        .output()
        .expect("run devflow cleanup");
    assert!(
        cleanup.status.success(),
        "cleanup exits 0\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cleanup.stdout),
        String::from_utf8_lossy(&cleanup.stderr)
    );
    assert!(
        worktree.is_dir(),
        "cleanup without --force keeps the finished run's worktree {}\nstdout: {}",
        worktree.display(),
        String::from_utf8_lossy(&cleanup.stdout)
    );

    let launched_before = stage_launched_count(&rig.root, phase);
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!(
        "{}:{}",
        rig.fake_bin.path.display(),
        existing.to_string_lossy()
    );
    let resume = common::hermetic_devflow(&rig.home)
        .args(["resume", "--phase", &phase.to_string()])
        .arg(&rig.root)
        .current_dir(&rig.root)
        .hermetic_path(path)
        .output()
        .expect("run devflow resume");
    let stderr = String::from_utf8_lossy(&resume.stderr).to_string();
    assert!(
        !resume.status.success(),
        "resume refuses a finished run\nstdout: {}\nstderr: {stderr}",
        String::from_utf8_lossy(&resume.stdout)
    );
    // 52.1 D-09.1: nothing re-runs a finished phase, so the refusal names the close-out
    // and `discard`, never `start`.
    assert!(
        stderr.contains(&format!("devflow discard --phase {phase}")),
        "the refusal names `devflow discard`: {stderr}"
    );
    assert!(
        !stderr.contains("devflow start"),
        "the refusal names `devflow start`, which refuses a finished phase: {stderr}"
    );
    assert_eq!(
        stage_launched_count(&rig.root, phase),
        launched_before,
        "resume launched nothing; events:\n{}",
        rig.events_text()
    );
    assert!(
        rig.state().finished,
        "the refused resume leaves the finished state as it was"
    );
}

// ---- 52-22: Validate passes only when GSD reports `passed` (GATE-02, GATE-03)

/// GATE-03's never-lies rule for one gate context: a context names GSD's
/// `status`, and says `passed` only when GSD returned `passed`. `Err` names
/// the lie. The rule reads how the gate reports GSD's status, the cause after
/// the way-on sentence: that sentence's finish rule names `passed` on every
/// verification gate (GATE-04, U10), whatever GSD returned.
fn never_lies(context: &str, status: &str) -> Result<(), String> {
    let body = context.strip_prefix("[never-silent] ").unwrap_or(context);
    let context = body.strip_prefix(VERIFICATION_WAY_ON).unwrap_or(context);
    if !context.contains(status) {
        return Err(format!(
            "the context does not name GSD's status {status}: {context}"
        ));
    }
    if status != "passed" && context.contains("passed") {
        return Err(format!(
            "the context says passed while GSD reports {status}: {context}"
        ));
    }
    Ok(())
}

/// D-08 / GATE-03: a supervise run whose Validate agent reports pass while GSD
/// reports `gaps_found` does not finish. The Validate gate names `gaps_found`
/// and never says passed, and GSD was asked about the phase directory under
/// the worktree, from the worktree. Control in the same test: a planted
/// context that says passed beside the same `gaps_found` status fails the
/// never-lies check.
#[test]
fn a_gaps_found_report_never_reads_as_passed() {
    let phase = PhaseId::new(85);
    let rig = FinishRig::new(phase);
    rig.stub_gsd(&[devflow_core::test_support::gsd_status_json(
        GsdStatus::GapsFound,
    )]);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    rig.assert_at_validate_gate(rig.follow(rig.start_in("supervise", &[]), None));
    common::wait_for(
        || {
            rig.events().iter().any(|event| {
                event["event"] == "workflow_finished"
                    || (event["event"] == "gate_fired" && event["stage"] == "validate")
            })
        },
        RUN_WAIT,
        "the run to finish or reach the Validate gate",
    );
    let log = rig.events_text();
    assert!(
        rig.positions("workflow_finished").is_empty(),
        "a gaps_found report must not finish the run; events:\n{log}"
    );

    let gate_path = devflow_core::gates::Gates::gate_path(
        &rig.root,
        phase,
        devflow_core::stage::Stage::Validate,
    );
    let gate: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&gate_path)
            .unwrap_or_else(|err| panic!("the Validate gate file {}: {err}", gate_path.display())),
    )
    .expect("the gate file parses");
    let context = gate["context"]
        .as_str()
        .expect("a gate context")
        .to_string();
    never_lies(&context, "gaps_found").unwrap_or_else(|lie| panic!("{lie}\nevents:\n{log}"));
    for mut event in rig.events() {
        if event["event"] == "gate_fired" {
            let fired = event["context"].as_str().unwrap_or_default().to_string();
            never_lies(&fired, "gaps_found").unwrap_or_else(|lie| panic!("{lie}\nevents:\n{log}"));
            event.as_object_mut().unwrap().remove("context");
        }
        if event["event"] == "gate_fired" || event["event"] == "gsd_verification" {
            assert!(
                !event.to_string().contains("passed"),
                "no event may say passed while GSD reports gaps_found: {event}"
            );
        }
    }

    let worktree = rig
        .state()
        .worktree_path
        .expect("the run used a phase worktree")
        .canonicalize()
        .expect("the worktree exists");
    let phase_dir = worktree.join(format!(".planning/phases/{}-fixture", phase.padded()));
    let calls = rig.gsd_calls();
    let read = format!("query verification status {}", phase_dir.display());
    assert!(
        calls
            .iter()
            .any(|(cwd, argv)| argv == &read && cwd == &worktree),
        "GSD was asked `{read}` from {}; calls: {calls:?}",
        worktree.display()
    );

    // Control: the check bites on a planted lie, after the way-on sentence too.
    assert!(
        never_lies("GSD verification: passed", "gaps_found").is_err(),
        "a context saying passed beside gaps_found must fail the never-lies check"
    );
    assert!(
        never_lies(
            &format!("{VERIFICATION_WAY_ON} GSD verification: passed. gaps_found"),
            "gaps_found"
        )
        .is_err(),
        "a cause saying passed after the way-on sentence must fail the never-lies check"
    );

    let abort = common::hermetic_devflow(&rig.home)
        .args([
            "gate",
            "abort",
            &phase.to_string(),
            "--stage",
            "validate",
            "--note",
            "test teardown",
        ])
        .arg("--project")
        .arg(&rig.root)
        .output()
        .expect("run devflow gate abort");
    assert!(
        abort.status.success(),
        "gate abort exits 0\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&abort.stdout),
        String::from_utf8_lossy(&abort.stderr)
    );
    assert!(
        runners_exited_within(&rig.home, EXIT_WAIT),
        "the aborted run's runners exit; events:\n{}",
        rig.events_text()
    );
}

/// A fake `claude` for the gap loop (GATE-03): it logs every turn it receives
/// to `prompts.log` in `log_dir`, and acts on the stage its prompt names. The
/// Validate pass writes the phase's `NN-VERIFICATION.md`; the gaps Plan pass
/// (`/gsd-plan-phase N --gaps`) writes and commits `NN-02-PLAN.md`, a gap
/// plan with `gap_closure: true` and no checkpoint, newer than the report;
/// every other pass commits an empty commit. Each reports success with a pass
/// verdict, so GSD's stub alone decides each Validate's route.
fn gap_loop_claude(log_dir: &Path, phase: PhaseId) -> String {
    let log = log_dir.join("prompts.log");
    let log = log.to_str().expect("a UTF-8 log path");
    assert!(!log.contains('\''), "the log path is single-quoted: {log}");
    let padded = phase.padded();
    format!(
        r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}}\n' "$token"
    exit 0
    ;;
esac
printf '%s\n' "$turn" >> '{log}'
dir='.planning/phases/{padded}-fixture'
case "$turn" in
  *gsd-validate-phase*)
    printf -- '---\nstatus: gaps_found\n---\n' > "$dir/{padded}-VERIFICATION.md"
    git add "$dir/{padded}-VERIFICATION.md"
    git commit -q -m "fake verification report"
    ;;
  *"gsd-plan-phase {phase} --gaps"*)
    printf -- '---\nphase: {padded}-fixture\nplan: 02\ntype: execute\nautonomous: true\ngap_closure: true\n---\n\n<tasks>\n<task type="auto"><name>gap</name></task>\n</tasks>\n' > "$dir/{padded}-02-PLAN.md"
    git add "$dir/{padded}-02-PLAN.md"
    git commit -q -m "fake gap plan"
    ;;
  *)
    git commit -q --allow-empty -m "fake stage work"
    ;;
esac
printf 'work done\nDEVFLOW_RESULT: {{"status":"success","commits":1,"verdict":"pass"}}\n'
exit 0"#
    )
}

/// The turns [`gap_loop_claude`] logged, one per launched stage pass, in order.
fn logged_prompts(rig: &FinishRig) -> Vec<String> {
    fs::read_to_string(rig.notify.path().join("prompts.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The GSD replies of one gap round: `gaps_found` at the first Validate, the
/// gap plan's `gap_closure` read after the gaps Plan pass (the only plan newer
/// than the report), `passed` at the second Validate.
fn gap_round_replies() -> [&'static str; 3] {
    [
        devflow_core::test_support::gsd_status_json(GsdStatus::GapsFound),
        r#"{"gap_closure": true}"#,
        devflow_core::test_support::gsd_status_json(GsdStatus::Passed),
    ]
}

/// The index of the first prompt in `prompts` holding `needle`.
fn first_prompt_with(prompts: &[String], needle: &str) -> Option<usize> {
    prompts.iter().position(|prompt| prompt.contains(needle))
}

/// GATE-03 / D-09: an auto run whose first Validate reads `gaps_found` goes to
/// Plan with `/gsd-plan-phase N --gaps`, then to Code with
/// `/gsd-execute-phase N --gaps-only` (and not the full execute command), then
/// to Validate, which reads `passed`, and the run finishes inside the same run.
#[test]
fn a_gaps_found_validate_runs_plan_gaps_then_execute_gaps_only_then_passes() {
    let phase = PhaseId::new(86);
    let rig = FinishRig::with_claude(phase, |dir| gap_loop_claude(dir, phase));
    rig.stub_gsd(&gap_round_replies());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_finished(phase, rig.follow(rig.start(&[]), None));
    rig.wait_for_end();
    let log = rig.events_text();
    let prompts = logged_prompts(&rig);

    let first_validate = first_prompt_with(&prompts, "/gsd-validate-phase 86")
        .unwrap_or_else(|| panic!("a Validate ran; prompts: {prompts:?}\nevents:\n{log}"));
    let gaps_plan = first_prompt_with(&prompts, "/gsd-plan-phase 86 --gaps")
        .unwrap_or_else(|| panic!("the gaps Plan ran; prompts: {prompts:?}\nevents:\n{log}"));
    let gaps_code = first_prompt_with(&prompts, "/gsd-execute-phase 86 --gaps-only")
        .unwrap_or_else(|| panic!("the gaps-only Code ran; prompts: {prompts:?}\nevents:\n{log}"));
    assert!(
        first_validate < gaps_plan && gaps_plan < gaps_code,
        "Validate, then Plan --gaps, then Code --gaps-only; prompts: {prompts:?}"
    );
    assert!(
        !prompts[gaps_code].contains("/gsd-execute-phase 86 --auto"),
        "the gaps Code pass runs no full execute: {}",
        prompts[gaps_code]
    );
    assert!(
        prompts[gaps_code + 1..]
            .iter()
            .any(|prompt| prompt.contains("/gsd-validate-phase 86")),
        "Validate runs again after the gaps Code pass; prompts: {prompts:?}"
    );
    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "finished", "shipped": false})],
        "the run finishes once; events:\n{log}"
    );
    assert!(
        !raw_state(&rig)
            .get("gap_closure_pass")
            .is_some_and(|value| value == true),
        "the passed Validate cleared the gap-closure marker: {}",
        raw_state(&rig)
    );
}

/// The `--until validate` notice's wording, as `devflow start` prints it.
const UNTIL_VALIDATE_NOTICE: &str = "--until validate halts nothing";

/// `--until validate` halts nothing in v4 (Validate is the last stage): an
/// auto run started with it whose first Validate reads `gaps_found` runs the
/// gap loop and finishes, records no `stopped_at`, prints one notice line and
/// records one `until_noop` event. Control in the same test, on a fresh rig
/// with the same stubs: `--until plan` halts at Plan, launches no Code, prints
/// no notice and records no `until_noop` event.
#[test]
fn an_until_validate_run_with_gaps_runs_the_gap_loop() {
    let phase = PhaseId::new(87);
    let rig = FinishRig::with_claude(phase, |dir| gap_loop_claude(dir, phase));
    rig.stub_gsd(&gap_round_replies());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    let output = rig.start(&["--until", "validate"]);
    let start_stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_finished(phase, rig.follow(output, None));
    rig.wait_for_end();
    let log = rig.events_text();
    let prompts = logged_prompts(&rig);
    let first_validate = first_prompt_with(&prompts, "/gsd-validate-phase 87")
        .unwrap_or_else(|| panic!("a Validate ran; prompts: {prompts:?}\nevents:\n{log}"));
    let gaps_plan = first_prompt_with(&prompts, "/gsd-plan-phase 87 --gaps")
        .unwrap_or_else(|| panic!("the gaps Plan ran; prompts: {prompts:?}\nevents:\n{log}"));
    let gaps_code = first_prompt_with(&prompts, "/gsd-execute-phase 87 --gaps-only")
        .unwrap_or_else(|| panic!("the gaps-only Code ran; prompts: {prompts:?}\nevents:\n{log}"));
    assert!(
        first_validate < gaps_plan && gaps_plan < gaps_code,
        "Validate, then Plan --gaps, then Code --gaps-only; prompts: {prompts:?}"
    );
    assert!(
        !log.contains("\"stopped_at\""),
        "no workflow_finished is stopped_at; events:\n{log}"
    );
    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "finished", "shipped": false})],
        "exactly one finish; events:\n{log}"
    );
    // Plan 13: start writes its pre-follow notes on stderr.
    assert_eq!(
        start_stderr.matches(UNTIL_VALIDATE_NOTICE).count(),
        1,
        "start prints the notice once, on stderr:\n{start_stderr}"
    );
    let noop: Vec<_> = rig
        .events()
        .into_iter()
        .filter(|event| event["event"] == "until_noop")
        .collect();
    assert_eq!(noop.len(), 1, "one until_noop event; events:\n{log}");
    assert_eq!(noop[0]["until"], "validate", "{}", noop[0]);

    // Control: `--until plan` halts at Plan, with no notice.
    let control_phase = PhaseId::new(88);
    let control = FinishRig::with_claude(control_phase, |dir| gap_loop_claude(dir, control_phase));
    control.stub_gsd(&gap_round_replies());
    let _control_reaper =
        common::LaunchedRunReaper::for_home(&control.home, &control.root, control_phase);
    let control_output = control.start(&["--until", "plan"]);
    let control_stderr = String::from_utf8_lossy(&control_output.stderr).into_owned();
    assert_until_cap(control_phase, "plan", control.follow(control_output, None));
    control.wait_for_end();
    let control_log = control.events_text();
    assert_eq!(
        finished_payloads(&control),
        vec![serde_json::json!({"reason": "stopped_at", "stage": "plan"})],
        "control: --until plan halts at Plan; events:\n{control_log}"
    );
    let control_prompts = logged_prompts(&control);
    assert!(
        first_prompt_with(&control_prompts, "/gsd-execute-phase").is_none(),
        "control: no Code launched; prompts: {control_prompts:?}"
    );
    assert!(
        !control_stderr.contains(UNTIL_VALIDATE_NOTICE),
        "control: --until plan prints no notice: {control_stderr}"
    );
    assert!(
        !control_log.contains("until_noop"),
        "control: no until_noop event; events:\n{control_log}"
    );
}

// ---- 52-29 (D-45 rules 1 and 2, D-46): a finish needs a Validate PASS on HEAD ----

impl FinishRig {
    /// The run's phase worktree.
    fn worktree(&self) -> std::path::PathBuf {
        self.state()
            .worktree_path
            .expect("the run used a phase worktree")
            .canonicalize()
            .expect("the worktree exists")
    }

    /// `devflow gate <answer> N --stage validate`, followed to the run's next stop
    /// (#376, rule case 3), which must not name the gate it answered; that stop.
    fn answer_validate(&self, answer: &str) -> (i32, String) {
        let answered = self.validate_gate()["gate_id"]
            .as_str()
            .expect("the answered gate's id")
            .to_string();
        let output = common::hermetic_devflow(&self.home)
            .args([
                "gate",
                answer,
                &self.phase.to_string(),
                "--stage",
                "validate",
            ])
            .arg("--project")
            .arg(&self.root)
            .output()
            .expect("run devflow gate");
        self.follow(output, Some(&answered))
    }

    /// The Validate gates fired so far.
    fn validate_gates(&self) -> usize {
        self.events()
            .iter()
            .filter(|event| event["event"] == "gate_fired" && event["stage"] == "validate")
            .count()
    }

    /// Wait until `count` Validate gates have fired.
    fn wait_for_validate_gates(&self, count: usize) {
        common::wait_for(
            || self.validate_gates() >= count || !self.positions("workflow_finished").is_empty(),
            RUN_WAIT,
            &format!("Validate gate {count} of phase {}", self.phase),
        );
        assert_eq!(
            self.validate_gates(),
            count,
            "Validate gate {count} fired; events:\n{}",
            self.events_text()
        );
    }

    /// The `gate_resolved` events, in order.
    fn resolved(&self) -> Vec<serde_json::Value> {
        self.events()
            .into_iter()
            .filter(|event| event["event"] == "gate_resolved")
            .collect()
    }

    /// The Validate gate file's JSON.
    fn validate_gate(&self) -> serde_json::Value {
        let path = devflow_core::gates::Gates::gate_path(
            &self.root,
            self.phase,
            devflow_core::stage::Stage::Validate,
        );
        serde_json::from_str(&fs::read_to_string(&path).expect("the Validate gate file"))
            .expect("the gate file parses")
    }

    /// The Validate agent launches so far.
    fn validate_launches(&self) -> usize {
        self.events()
            .iter()
            .filter(|event| event["event"] == "stage_launched" && event["stage"] == "validate")
            .count()
    }
}

/// GSD's `passed` for every status read a supervise run makes.
fn always_passed() -> Vec<&'static str> {
    vec![devflow_core::test_support::gsd_status_json(GsdStatus::Passed); 12]
}

/// D-45 rule 1: a supervise run whose GSD stub answers `passed` to every
/// read and whose Validate agent reports pass. At the first Validate gate the
/// test commits one file on the phase branch in the run's worktree, then
/// approves: no `workflow_finished`, and a second Validate launch. The second
/// gate is approved: one `workflow_finished` `{"reason":"finished",
/// "shipped":false}`. The first approve's `gate_resolved` names the
/// Validate-again route with `agent_pass_on_head: false`, the second names
/// finish with `true`. Control in the same test: the second approve, over the
/// same `passed` stub with the PASS on HEAD, finishes, so the no-finish
/// assertion is one that can fail.
#[test]
fn approving_a_clean_pass_after_a_new_commit_runs_validate_again() {
    let phase = PhaseId::new(91);
    let rig = FinishRig::new(phase);
    rig.stub_gsd(&always_passed());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    rig.assert_at_validate_gate(rig.follow(rig.start_in("supervise", &[]), None));
    rig.wait_for_validate_gates(1);
    let worktree = rig.worktree();
    fs::write(worktree.join("after-validate.txt"), "new\n").unwrap();
    git(&worktree, &["add", "after-validate.txt"]);
    git(
        &worktree,
        &["commit", "-q", "-m", "a commit after Validate"],
    );
    rig.assert_at_validate_gate(rig.answer_validate("approve"));
    rig.wait_for_validate_gates(2);
    let log = rig.events_text();
    assert!(
        rig.positions("workflow_finished").is_empty(),
        "an approve after a new commit does not finish; events:\n{log}"
    );
    assert_eq!(
        rig.validate_launches(),
        2,
        "Validate runs again; events:\n{log}"
    );
    let first = rig.resolved()[0].clone();
    assert_eq!(first["route"], "validate_again", "{first}");
    assert_eq!(first["agent_pass_on_head"], false, "{first}");
    assert_eq!(first["gsd_status"], "passed", "{first}");

    // Control: the same approve over the PASS on HEAD finishes.
    assert_finished(phase, rig.answer_validate("approve"));
    common::wait_for(
        || !rig.positions("workflow_finished").is_empty(),
        RUN_WAIT,
        "the second approve to finish the run",
    );
    let log = rig.events_text();
    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "finished", "shipped": false})],
        "events:\n{log}"
    );
    let second = rig.resolved()[1].clone();
    assert_eq!(second["route"], "finish", "{second}");
    assert_eq!(second["agent_pass_on_head"], true, "{second}");
    assert!(
        runners_exited_within(&rig.home, EXIT_WAIT),
        "the finished run's runners exit; events:\n{log}"
    );
}

/// D-46 (U3) and its 2026-11-10 amendment: the same supervise run; at the
/// first Validate gate the test writes one untracked file in the worktree and
/// commits nothing, then approves: no finish, a second Validate launch, and
/// the approve's `gate_resolved` names Validate again with
/// `agent_pass_on_head: false`. The second gate names the untracked path in a
/// `[never-silent]` line, and the state at that gate holds no
/// `validate_pass_head` (that Validate read the dirty tree, so it recorded no
/// PASS). The test deletes the file and approves: still no finish, a third
/// Validate launch, Validate again with `false` (cleaning the tree does not
/// revive a PASS). The third gate, whose Validate ran over the clean tree, is
/// approved: one `workflow_finished`. Control in the same test: that last
/// approve, over the same stub, HEAD and clean tree, finishes because a
/// Validate examined the clean tree.
#[test]
fn approving_a_clean_pass_over_an_uncommitted_change_runs_validate_again() {
    let phase = PhaseId::new(92);
    let rig = FinishRig::new(phase);
    rig.stub_gsd(&always_passed());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    rig.assert_at_validate_gate(rig.follow(rig.start_in("supervise", &[]), None));
    rig.wait_for_validate_gates(1);
    let worktree = rig.worktree();
    let loose = worktree.join("uncommitted.txt");
    fs::write(&loose, "not committed\n").unwrap();
    rig.assert_at_validate_gate(rig.answer_validate("approve"));
    rig.wait_for_validate_gates(2);
    let log = rig.events_text();
    assert!(
        rig.positions("workflow_finished").is_empty(),
        "an approve over an uncommitted file does not finish; events:\n{log}"
    );
    assert_eq!(
        rig.validate_launches(),
        2,
        "Validate runs again; events:\n{log}"
    );
    let first = rig.resolved()[0].clone();
    assert_eq!(first["route"], "validate_again", "{first}");
    assert_eq!(first["agent_pass_on_head"], false, "{first}");
    let context = rig.validate_gate()["context"]
        .as_str()
        .expect("a gate context")
        .to_string();
    assert!(
        context
            .lines()
            .chain(context.split(". "))
            .any(|line| line.contains("[never-silent]") && line.contains("uncommitted.txt")),
        "the second gate names the untracked path never-silently: {context}"
    );
    assert!(
        rig.state().validate_pass_head.is_none(),
        "a Validate over a dirty tree records no PASS: {:?}",
        rig.state()
    );

    fs::remove_file(&loose).unwrap();
    rig.assert_at_validate_gate(rig.answer_validate("approve"));
    rig.wait_for_validate_gates(3);
    let log = rig.events_text();
    assert!(
        rig.positions("workflow_finished").is_empty(),
        "cleaning the tree does not revive a PASS; events:\n{log}"
    );
    assert_eq!(
        rig.validate_launches(),
        3,
        "a third Validate; events:\n{log}"
    );
    let second = rig.resolved()[1].clone();
    assert_eq!(second["route"], "validate_again", "{second}");
    assert_eq!(second["agent_pass_on_head"], false, "{second}");

    // Control: after a Validate over the clean tree, the same approve finishes.
    assert_finished(phase, rig.answer_validate("approve"));
    common::wait_for(
        || !rig.positions("workflow_finished").is_empty(),
        RUN_WAIT,
        "the approve after a clean Validate to finish the run",
    );
    let log = rig.events_text();
    assert_eq!(
        finished_payloads(&rig),
        vec![serde_json::json!({"reason": "finished", "shipped": false})],
        "events:\n{log}"
    );
    assert!(
        runners_exited_within(&rig.home, EXIT_WAIT),
        "the finished run's runners exit; events:\n{log}"
    );
}

/// GATE-02 / D-10: a supervise run whose GSD stub answers `passed`; its
/// Validate gate is rejected with a note. The next Code prompt runs
/// `/gsd-quick` with the note, and runs neither the gaps-only nor the full
/// execute command; Validate runs after it.
#[test]
fn rejecting_a_clean_validate_pass_runs_gsd_quick_with_the_note() {
    const NOTE: &str = "rename the quiet flag to silent and keep the old name";
    let phase = PhaseId::new(93);
    let rig = FinishRig::with_claude(phase, |dir| gap_loop_claude(dir, phase));
    rig.stub_gsd(&always_passed());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    rig.assert_at_validate_gate(rig.follow(rig.start_in("supervise", &[]), None));
    rig.wait_for_validate_gates(1);
    let answered = rig.validate_gate()["gate_id"]
        .as_str()
        .expect("the answered gate's id")
        .to_string();
    let output = common::hermetic_devflow(&rig.home)
        .args(["gate", "reject", &phase.to_string(), "--stage", "validate"])
        .args(["--note", NOTE])
        .arg("--project")
        .arg(&rig.root)
        .output()
        .expect("run devflow gate reject");
    // Rule case 3 (#376): the reject follows to the next Validate gate.
    rig.assert_at_validate_gate(rig.follow(output, Some(&answered)));
    rig.wait_for_validate_gates(2);
    let log = rig.events_text();
    let prompts = logged_prompts(&rig);
    let quick = prompts
        .iter()
        .find(|prompt| prompt.contains("/gsd-quick"))
        .unwrap_or_else(|| panic!("a Code prompt runs /gsd-quick; prompts: {prompts:?}"));
    assert!(quick.contains(NOTE), "the note, verbatim: {quick}");
    assert!(!quick.contains("--gaps-only"), "not the gaps pass: {quick}");
    assert!(
        !quick.contains("/gsd-execute-phase"),
        "not the full execute command: {quick}"
    );
    assert_eq!(
        rig.validate_launches(),
        2,
        "Validate runs after it; events:\n{log}"
    );
    assert!(rig.positions("workflow_finished").is_empty(), "{log}");

    let abort = common::hermetic_devflow(&rig.home)
        .args(["gate", "abort", &phase.to_string(), "--stage", "validate"])
        .args(["--note", "test teardown"])
        .arg("--project")
        .arg(&rig.root)
        .output()
        .expect("run devflow gate abort");
    assert!(abort.status.success(), "gate abort exits 0: {abort:?}");
    assert!(
        runners_exited_within(&rig.home, EXIT_WAIT),
        "the aborted run's runners exit; events:\n{}",
        rig.events_text()
    );
}

/// The sentence the way-on helper renders for every verification gate
/// (GATE-04, U10): approve states the finish rule rather than a route chosen
/// from the evidence the gate was opened over, reject runs `/gsd-quick` with
/// the note, abort ends the run. The unit test
/// `pipeline_outcomes::tests::every_gate_names_only_the_routes_its_answers_run`
/// pins the helper to the routers; this copy pins what a live gate file says.
const VERIFICATION_WAY_ON: &str = "Answers — approve: reads GSD's verification status again \
     and finishes the run only on `passed` with a Validate pass on this commit over a clean \
     tree, otherwise taking the route the fresh read names; reject with a note: runs \
     `/gsd-quick` with the note, then Validate; abort: ends the run.";

/// The answer files written under `rig`'s gates directory.
fn response_files(rig: &FinishRig) -> Vec<String> {
    fs::read_dir(devflow_core::gates::Gates::dir(&rig.root))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".response.json"))
                .collect()
        })
        .unwrap_or_default()
}

/// D-10, GATE-04: a supervise run whose GSD stub answers `passed` and whose
/// Validate agent passes reaches a `clean_pass` gate whose context leads with
/// the way-on sentence. A reject with a whitespace-only note is refused before
/// anything is written: it exits non-zero, names the answers that apply,
/// writes no response file, and the gate stays pending. That refused answer is
/// the control, the same command with only the note changed. The reject with
/// a note then follows the run to its next Validate gate (#376: exit 0 and that
/// gate's line, no route report), its `gate_resolved` records the `quick` route,
/// and the next Code prompt runs `/gsd-quick` with that note byte for byte: the
/// recorded route is the route run.
#[test]
fn a_validate_gate_names_the_route_its_reject_records_and_runs() {
    const NOTE: &str = "keep the --quiet alias and document it in the help";
    let phase = PhaseId::new(94);
    let rig = FinishRig::with_claude(phase, |dir| gap_loop_claude(dir, phase));
    rig.stub_gsd(&always_passed());
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);
    let reject = |note: &str| {
        common::hermetic_devflow(&rig.home)
            .args(["gate", "reject", &phase.to_string(), "--stage", "validate"])
            .args(["--note", note])
            .arg("--project")
            .arg(&rig.root)
            .output()
            .expect("run devflow gate reject")
    };

    rig.assert_at_validate_gate(rig.follow(rig.start_in("supervise", &[]), None));
    rig.wait_for_validate_gates(1);
    let gate = rig.validate_gate();
    assert_eq!(gate["gate_kind"], "clean_pass", "{gate}");
    let context = gate["context"].as_str().unwrap_or_default();
    assert!(
        context.starts_with(VERIFICATION_WAY_ON),
        "the gate leads with its way on: {context}"
    );

    let refused = reject(" \t ");
    let refused_err = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success(),
        "a whitespace-only reject exits non-zero\nstdout: {}\nstderr: {refused_err}",
        String::from_utf8_lossy(&refused.stdout)
    );
    assert!(
        refused_err.contains("refused") && refused_err.contains("devflow gate reject --note"),
        "the refusal names the answers that apply: {refused_err}"
    );
    assert_eq!(
        response_files(&rig),
        Vec::<String>::new(),
        "a refused reject writes no response file"
    );
    assert!(
        rig.positions("gate_response_written").is_empty(),
        "{}",
        rig.events_text()
    );
    assert_eq!(
        rig.validate_gate()["gate_id"],
        gate["gate_id"],
        "the gate stays pending"
    );

    let answered = gate["gate_id"].as_str().expect("the answered gate's id");
    let output = reject(NOTE);
    // D-04 (#376): the reject's one stdout line is its follow's, not a route report;
    // the route it ran is the one `gate_resolved` records.
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        !stdout.contains("route:"),
        "the reject prints no route report: {stdout}"
    );
    rig.assert_at_validate_gate(rig.follow(output, Some(answered)));
    let resolved = rig.resolved()[0].clone();
    assert_eq!(resolved["route"], "quick", "{resolved}");
    rig.wait_for_validate_gates(2);
    let prompts = logged_prompts(&rig);
    let quick = prompts
        .iter()
        .find(|prompt| prompt.contains("/gsd-quick"))
        .unwrap_or_else(|| panic!("a Code prompt runs /gsd-quick; prompts: {prompts:?}"));
    assert!(quick.contains(NOTE), "the note, byte for byte: {quick}");

    let abort = common::hermetic_devflow(&rig.home)
        .args(["gate", "abort", &phase.to_string(), "--stage", "validate"])
        .args(["--note", "test teardown"])
        .arg("--project")
        .arg(&rig.root)
        .output()
        .expect("run devflow gate abort");
    assert!(abort.status.success(), "gate abort exits 0: {abort:?}");
    assert!(
        runners_exited_within(&rig.home, EXIT_WAIT),
        "the aborted run's runners exit; events:\n{}",
        rig.events_text()
    );
}

// ---- 52-08 backstop: a --no-worktree run finishes the same way -----------
//
// When DevFlow runs in no-worktree mode the agent operates in the primary
// checkout on a feature branch rather than a separate worktree directory.
// `finish_run` has no worktree-specific branch, so the finish path is the
// same as a worktree run, but the fact was only established by code reading.
// This test pins the observable finish facts for the no-worktree mode so that
// any future divergence between the two paths is caught immediately.

/// A run started with `--no-worktree` finishes the same way as a worktree
/// run when Validate passes: one `workflow_finished` with
/// `{"reason":"finished","shipped":false}`, `state.finished: true`,
/// `notify_fired` once, no git mutation (no merge/push/tag/branch delete).
/// `state.worktree_path` is `None`; the feature branch and HEAD are unchanged
/// by the finish.
#[test]
fn a_no_worktree_run_that_passes_validate_finishes_the_same_way() {
    let phase = PhaseId::new(95);
    let rig = FinishRig::new(phase);
    let _reaper = common::LaunchedRunReaper::for_home(&rig.home, &rig.root, phase);

    assert_finished(phase, rig.follow(rig.start(&["--no-worktree"]), None));
    rig.wait_for_end();
    let log = rig.events_text();
    let events = rig.events();

    // One workflow_finished with the same payload as a worktree run.
    let finished = rig.positions("workflow_finished");
    assert_eq!(finished.len(), 1, "one workflow_finished; events:\n{log}");
    let finish = &events[finished[0]];
    assert_eq!(
        payload_fields(finish),
        serde_json::json!({"reason": "finished", "shipped": false}),
        "the terminal payload; events:\n{log}"
    );

    // Notify fired exactly once, after workflow_finished.
    assert_eq!(
        rig.notify_lines().len(),
        1,
        "notify fired exactly once: {:?}\nevents:\n{log}",
        rig.notify_lines()
    );
    let notified = rig.positions("notify_fired");
    assert_eq!(notified.len(), 1, "one notify_fired; events:\n{log}");
    assert!(
        notified[0] > finished[0],
        "notify_fired follows workflow_finished; events:\n{log}"
    );
    assert_eq!(events[notified[0]]["reason"], "finished", "{log}");

    // No ship or hook events.
    for absent in ["workflow_shipped", "hook_run"] {
        assert!(
            rig.positions(absent).is_empty(),
            "no {absent} event; events:\n{log}"
        );
    }

    // State kept: stopped and finished.
    let state_file = devflow_core::workflow::state_path(&rig.root, phase);
    let raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_file).unwrap_or_else(|err| {
            panic!("the state file {} is kept: {err}", state_file.display())
        }))
        .expect("the kept state file parses");
    assert_eq!(raw["stopped"], true, "the kept state is stopped: {raw}");
    assert_eq!(raw["finished"], true, "the kept state is finished: {raw}");

    // No worktree was created: state.worktree_path must be absent/null.
    let state = rig.state();
    assert!(
        state.worktree_path.is_none(),
        "--no-worktree run has no worktree_path: {state:?}"
    );

    // The feature branch exists and HEAD is still on it (finish_run made no
    // git mutations in the primary checkout).
    let branch = format!("feature/phase-{}", phase.padded());
    assert_eq!(
        rig.git_out(&["branch", "--list", &branch])
            .trim_start_matches(['*', '+', ' ']),
        branch,
        "the feature branch is kept after finish"
    );
    assert_eq!(
        rig.git_out(&["rev-parse", "--abbrev-ref", "HEAD"]),
        branch,
        "HEAD is still on the feature branch after finish (no git mutation)"
    );

    // The phase was deregistered.
    let cache = rig.home.cache_dir();
    assert!(
        devflow_core::registry::roots_dir_in(&cache).is_dir(),
        "control: the launch registered the phase in this registry directory"
    );
    assert!(
        !devflow_core::registry::entry_path_in(&cache, &rig.root, phase).exists(),
        "the finished phase is deregistered"
    );
}
