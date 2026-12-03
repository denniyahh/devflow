//! #200 regression: the same gate answer command (`gate abort`, which ends
//! the run) must tell a gate left by an interrupted foreground driver apart
//! from a live consumer of that gate. The file also pins that a rejection never
//! ends a run, whatever its note says, and that `gate abort` does.
//!
//! The file pins both drivers:
//! - the `start_*` arms cover criterion 4's shape after D-11: `devflow start`
//!   returns once it has launched the runner unit, and the runner, parked at its
//!   Plan preflight gate, is that gate's registered waiter and holds its runner
//!   lock;
//! - the `advance_*` arms cover a `devflow __runner` parked at the Code gate
//!   its failed Code stage opened.

mod common;

use common::HermeticPath;
use devflow_core::gates::{GateFile, GateId, Gates, WaiterStatus};
use devflow_core::mode::Mode;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::state::{AgentKind, State};
use devflow_core::test_support::{gate_answer_files, write_executable};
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

fn init_repo(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    std::fs::write(root.join("README.md"), "base\n").unwrap();
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let branch = format!("feature/phase-{}", phase.padded());
    git(root, &["checkout", "-q", "-b", &branch]);
    std::fs::write(root.join("work.txt"), "agent work\n").unwrap();
    git(root, &["add", "work.txt"]);
    git(root, &["commit", "-q", "-m", "agent work"]);
}

/// [`init_repo`], plus what an unattended Code launch's preflight reads: a
/// `.planning/config.json` that can hold the chain flag and one plan with no
/// checkpoint, committed on the phase branch. Without them a relaunched Code
/// stage stops at its preflight gate and no agent starts.
fn init_launchable_repo(root: &Path, phase: PhaseId) {
    init_repo(root, phase);
    let padded = phase.padded();
    let plan = format!(".planning/phases/{padded}-fixture/{padded}-01-PLAN.md");
    fs::create_dir_all(root.join(format!(".planning/phases/{padded}-fixture"))).unwrap();
    fs::write(
        root.join(".planning/config.json"),
        "{\n  \"workflow\": {\n    \"auto_advance\": true,\n    \"_auto_chain_active\": false\n  }\n}\n",
    )
    .unwrap();
    fs::write(
        root.join(&plan),
        format!(
            "---\nphase: {padded}-fixture\nplan: 01\ntype: execute\nautonomous: true\n---\n\n<tasks>\n<task type=\"auto\"><name>stub</name></task>\n</tasks>\n"
        ),
    )
    .unwrap();
    git(root, &["add", ".planning/config.json", &plan]);
    git(root, &["commit", "-q", "-m", "auto config and plan"]);
}

fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let start = Instant::now();
    while !predicate() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The stub `claude` a gated runner launches when the test brings none: it
/// answers `--version` (the launch's health check) and exits 1 with no result,
/// so its Code stage fails and the runner opens the Code stage-failure gate.
const FAILING_CLAUDE: &str =
    "if [ \"$1\" = \"--version\" ]; then echo \"2.1.220 (Claude Code)\"; exit 0; fi\nexit 1";

fn spawn_gated_runner(home: &common::HermeticHome, root: &Path, phase: PhaseId) -> GatedRunner {
    let stub = common::fake_bin_dir(FAILING_CLAUDE);
    spawn_gated_runner_as(home, root, phase, &stub.path, AgentKind::Claude, |_| {}).with_stub(stub)
}

/// A `devflow __runner` started directly over a saved Code-stage state, parked
/// at its Code gate, and the stub dir its agent came from. Dropped, it SIGKILLs
/// and reaps the runner if it still runs.
struct GatedRunner {
    child: Child,
    _stub: Option<common::FakeBin>,
}

impl GatedRunner {
    fn with_stub(mut self, stub: common::FakeBin) -> Self {
        self._stub = Some(stub);
        self
    }
}

impl Drop for GatedRunner {
    fn drop(&mut self) {
        common::kill_and_reap(&mut self.child);
    }
}

/// Start `devflow __runner` for a run of `agent` saved at Code, with `bin_first`
/// first on its PATH so the Code agent it launches is that dir's stub, and
/// `seed` applied to the saved state first. The stub's Code stage fails, so the
/// runner opens the Code stage-failure gate; this returns once the runner is that
/// gate's registered, live waiter. The repo must be launchable
/// ([`init_launchable_repo`]) so the Code preflight passes.
fn spawn_gated_runner_as(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    bin_first: &Path,
    agent: AgentKind,
    seed: impl FnOnce(&mut State),
) -> GatedRunner {
    let mut state = State::new(phase, agent, Mode::Auto, root.to_path_buf());
    state.verification_baseline_captured = true;
    state.stage = Stage::Code;
    // A recorded, confirmed delivery canary: the Code launch runs no canary of its
    // own, so the stub's first turn is the Code stage's.
    state.canary = Some(devflow_core::canary::CanaryOutcome::Confirmed);
    seed(&mut state);
    devflow_core::workflow::save_state(&state).unwrap();
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut command = common::hermetic_devflow(home);
    command
        .hermetic_path(format!(
            "{}:{}",
            bin_first.display(),
            existing.to_string_lossy()
        ))
        .env_remove("NOTIFY_SOCKET")
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "15")
        .current_dir(root)
        .arg("__runner")
        .arg("--project")
        .arg(root)
        .arg("--phase")
        .arg(phase.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    let runner = GatedRunner {
        child: command.spawn().expect("spawn devflow __runner"),
        _stub: None,
    };
    wait_for(
        || Gates::gate_path(root, phase, Stage::Code).exists(),
        "Code gate",
    );
    let gate = GateId::parse(
        &Gates::list_open(root)
            .into_iter()
            .find(|gate| gate.phase == phase && gate.stage == Stage::Code)
            .expect("the runner's Code gate is listed")
            .gate_id,
    )
    .expect("the runner's gate has a gate id");
    wait_for(
        || {
            Gates::waiter_status(root, phase, Stage::Code, &gate)
                .is_ok_and(|status| status == WaiterStatus::Live)
        },
        "the runner's registration at its Code gate",
    );
    runner
}

/// End the run at the phase's Code gate with `devflow gate abort`.
fn abort_code_gate(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
) -> std::process::Output {
    answer_code_gate(home, root, phase, "abort", "#200 e2e")
}

/// Run `devflow gate <verb> <phase> --stage code --note <note>` against `root`.
fn answer_code_gate(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    verb: &str,
    note: &str,
) -> std::process::Output {
    common::hermetic_devflow(home)
        .args([
            "gate",
            verb,
            &phase.to_string(),
            "--stage",
            "code",
            "--note",
            note,
            "--project",
        ])
        .arg(root)
        .output()
        .unwrap_or_else(|error| panic!("run gate {verb}: {error}"))
}

/// Rule case 3 (#376): `devflow gate reject <phase> --stage code --note <note>` on the
/// live runner's Code gate, followed to the run's next stop. The loop-back relaunches
/// the same failing stub, so that stop is a new Code stage-failure gate (exit 1), never
/// the gate just answered.
fn reject_and_follow(home: &common::HermeticHome, root: &Path, phase: PhaseId, note: &str) {
    let gate: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(Gates::gate_path(root, phase, Stage::Code))
            .expect("the open Code gate file"),
    )
    .expect("the Code gate file parses");
    let answered = gate["gate_id"].as_str().expect("the answered gate's id");
    let output = answer_code_gate(home, root, phase, "reject", note);
    let (code, line) =
        common::follow_to_a_stop(home, root, &phase.to_string(), output, Some(answered));
    assert_eq!(code, 1, "{line}");
    assert!(
        line.starts_with(&format!(
            "phase {phase}: its code stage failed and waits at its gate — "
        )),
        "{line}"
    );
    assert!(
        line.contains(&format!(
            "`devflow gate approve {phase} --stage code --gate-id "
        )),
        "{line}"
    );
}

/// Every event line in `root`'s log named `event`, parsed.
fn events_named(root: &Path, event: &str) -> Vec<serde_json::Value> {
    let Ok(contents) = fs::read_to_string(devflow_core::events::events_path(root)) else {
        return Vec::new();
    };
    contents
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["event"] == event)
        .collect()
}

/// A rejection is never an abort, whatever its note says: a note reading "do
/// not abort, fix the test" resolves the live runner's Code gate as a
/// loop-back, and the run is not aborted.
#[test]
fn a_note_saying_do_not_abort_keeps_the_run_alive() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4821);
    init_launchable_repo(root, phase);
    // The loop-back relaunches Code in the runner: the agent it finds is the
    // same failing stub, never a real one.
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let _runner = spawn_gated_runner(&home, root, phase);

    reject_and_follow(&home, root, phase, "do not abort, fix the test");
    common::wait_for(
        || !events_named(root, "gate_resolved").is_empty(),
        Duration::from_secs(20),
        "the runner to resolve its Code gate",
    );
    let resolved = events_named(root, "gate_resolved");
    assert_eq!(
        resolved[0]["action"], "loop_back",
        "a rejection whose note says `do not abort` must loop back: {resolved:?}"
    );
    assert!(
        events_named(root, "workflow_aborted").is_empty(),
        "a rejection must not abort the run: {:?}",
        events_named(root, "workflow_aborted")
    );
}

/// A rejection note with a newline, a tab, double quotes, a `$HOME` and a
/// backtick: the characters a shell or a prompt template would most easily
/// mangle on the way to the agent.
const REJECTION_NOTE: &str = "fix the flaky test first,\n\tthen rerun \"cargo test\" with $HOME unset\nand leave `scripts/` alone";

/// A fake stream-shape `claude`: it answers `--version` (the launch's health
/// check), appends the one stdin turn the stream launch writes to
/// `logs/`[`common::AGENT_STDIN_LOG`], and exits 1 without a result, so the
/// relaunched stage fails again and nothing more is launched.
fn stream_agent_logging_stdin(logs: &Path) -> common::FakeBin {
    let logs = logs.to_str().expect("a UTF-8 logs path");
    assert!(
        !logs.contains('\''),
        "the logs path is single-quoted: {logs}"
    );
    common::fake_bin_dir(&format!(
        "if [ \"$1\" = \"--version\" ]; then echo \"2.1.220 (Claude Code)\"; exit 0; fi\n\
         IFS= read -r turn\n\
         printf '%s\\n' \"$turn\" >> '{logs}/{}'\n\
         exit 1",
        common::AGENT_STDIN_LOG
    ))
}

/// The prompt text of each stream turn logged in `logs`: the `content` string
/// of each `{"type":"user","message":{...}}` line, decoded from its JSON, so
/// it holds the bytes the agent was given rather than their JSON escaping.
fn logged_stream_prompts(logs: &Path) -> Vec<String> {
    let Ok(contents) = fs::read_to_string(logs.join(common::AGENT_STDIN_LOG)) else {
        return Vec::new();
    };
    contents
        .lines()
        .map(|line| {
            let turn: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("a stream turn is one JSON line ({error}): {line}"));
            turn["message"]["content"]
                .as_str()
                .unwrap_or_else(|| panic!("a stream turn carries its prompt as a string: {line}"))
                .to_string()
        })
        .collect()
}

/// The run's state file as JSON, so a test can see which fields it holds.
fn state_json(root: &Path, phase: PhaseId) -> serde_json::Value {
    let path = devflow_core::workflow::state_path(root, phase);
    serde_json::from_slice(&fs::read(&path).expect("the run's state file"))
        .expect("the state file is JSON")
}

/// GATE-01 / D-14 on the stream shape: a runner's failed Code stage on Claude,
/// whose Code stage-failure gate is rejected with [`REJECTION_NOTE`], relaunches
/// Code with the note in the prompt the agent reads on stdin, byte for byte.
/// The note is the operator's word for that relaunch, so the state holds it as
/// `relaunch_note`, and never as the fix request's `code_fix_note`.
#[test]
fn a_rejection_note_reaches_the_stream_prompt_verbatim() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let logs = tempfile::tempdir().unwrap();
    let phase = PhaseId::new(4824);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let fake_bin = stream_agent_logging_stdin(logs.path());
    // The fake logs one turn per launch: the first Code launch's, then the
    // relaunch's.
    let _runner = spawn_gated_runner_as(
        &home,
        root,
        phase,
        &fake_bin.path,
        AgentKind::Claude,
        |_| {},
    );
    let first_launch = logged_stream_prompts(logs.path());
    assert_eq!(
        first_launch.len(),
        1,
        "the first Code launch logged one turn"
    );

    reject_and_follow(&home, root, phase, REJECTION_NOTE);
    common::wait_for(
        || logged_stream_prompts(logs.path()).len() > 1,
        Duration::from_secs(20),
        "the relaunched Code agent to read its stdin turn",
    );
    let prompts = logged_stream_prompts(logs.path());
    assert!(
        !first_launch[0].contains(REJECTION_NOTE),
        "control: the first launch's prompt holds no note:\n{}",
        first_launch[0]
    );
    assert!(
        prompts[1].contains(REJECTION_NOTE),
        "the relaunched agent's prompt must hold the note byte for byte:\n{}",
        prompts[1]
    );
    let state = state_json(root, phase);
    assert_eq!(
        state["relaunch_note"], REJECTION_NOTE,
        "a stage-failure reject's note is the relaunch note: {state}"
    );
    assert!(
        state.get("code_fix_note").is_none(),
        "a stage-failure reject must not write the fix request's note: {state}"
    );
}

/// GATE-01 / D-14 on the capture shape: the same rejection on a Codex run,
/// whose prompt travels as argv. The relaunched agent's logged argv holds
/// [`REJECTION_NOTE`] byte for byte.
#[test]
fn a_rejection_note_reaches_the_capture_prompt_verbatim() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let logs = tempfile::tempdir().unwrap();
    let phase = PhaseId::new(4825);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    // Each Code launch logs its argv and stdin, then fails, so the runner opens
    // its stage-failure gate after the first and again after the relaunch.
    let fake_bin = common::capture_agent_bin_then(logs.path(), "exit 1");
    let _runner = spawn_gated_runner_as(
        &home,
        root,
        phase,
        &fake_bin.path,
        AgentKind::Codex,
        // Supervise: auto mode refuses an unattended Code stage on the capture
        // shape before any agent starts.
        |state| state.mode = Mode::Supervise,
    );
    let argv_log = logs.path().join(common::AGENT_ARGV_LOG);
    let first_launch = fs::read_to_string(&argv_log).expect("the first launch logged its argv");

    reject_and_follow(&home, root, phase, REJECTION_NOTE);
    common::wait_for(
        || {
            fs::read_to_string(&argv_log)
                .is_ok_and(|argv| argv[first_launch.len()..].contains("execute-phase"))
        },
        Duration::from_secs(20),
        "the relaunched Code agent to log its argv",
    );
    let argv = fs::read_to_string(&argv_log).unwrap()[first_launch.len()..].to_string();
    assert!(
        !first_launch.contains(REJECTION_NOTE),
        "control: the first launch's argv holds no note:\n{first_launch}"
    );
    assert!(
        argv.contains(REJECTION_NOTE),
        "the relaunched agent's argv must hold the note byte for byte:\n{argv}"
    );
    let state = state_json(root, phase);
    assert_eq!(state["relaunch_note"], REJECTION_NOTE, "{state}");
    assert!(state.get("code_fix_note").is_none(), "{state}");
}

/// D-26 / D-37 on the capture shape, at a rate-limit gate: a codex run with no
/// fallback, whose capture fake reports a usage limit with no reset time on its
/// first launch, waits at a rate-limit gate (no timer: there is no reset).
/// `gate reject --note` relaunches codex for the same stage, and that relaunch's
/// logged argv holds the note byte for byte. Control: the first launch's argv
/// does not hold it.
#[test]
fn a_rate_limit_rejection_note_reaches_the_capture_prompt_verbatim() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let logs = tempfile::tempdir().unwrap();
    let phase = PhaseId::new(4827);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let logs_path = logs.path().to_str().expect("a UTF-8 logs path");
    // The first launch reports a usage limit with no reset time; the relaunch
    // fails, so nothing more is launched after it.
    let fake_bin = common::capture_agent_bin_then(
        logs.path(),
        &format!(
            "if [ ! -e '{logs_path}/launched-once' ]; then\n\
             : > '{logs_path}/launched-once'\n\
             echo \"You've hit your usage limit. Upgrade to Pro.\"\n\
             exit 0\n\
             fi\n\
             exit 1"
        ),
    );
    // The runner launches codex for the saved Code stage: the first launch.
    let _runner = spawn_gated_runner_as(
        &home,
        root,
        phase,
        &fake_bin.path,
        AgentKind::Codex,
        |state| state.mode = Mode::Supervise,
    );
    let gate: GateFile = serde_json::from_str(
        &fs::read_to_string(Gates::gate_path(root, phase, Stage::Code)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        gate.gate_kind,
        Some(devflow_core::gates::GateKind::RateLimit),
        "the usage limit opened a rate-limit gate: {}",
        gate.context
    );
    assert_eq!(gate.not_before, None, "no reset time, no not-before time");
    let argv_log = logs.path().join(common::AGENT_ARGV_LOG);
    let first_launch = fs::read_to_string(&argv_log).expect("the first launch logged its argv");
    assert!(
        first_launch.contains("execute-phase"),
        "the first launch ran Code:\n{first_launch}"
    );

    reject_and_follow(&home, root, phase, REJECTION_NOTE);
    common::wait_for(
        || {
            fs::read_to_string(&argv_log)
                .is_ok_and(|argv| argv[first_launch.len()..].contains("execute-phase"))
        },
        Duration::from_secs(20),
        "the relaunched Code agent to log its argv",
    );
    let relaunch = fs::read_to_string(&argv_log).unwrap()[first_launch.len()..].to_string();
    assert!(
        !first_launch.contains(REJECTION_NOTE),
        "control: the first launch's argv holds no note:\n{first_launch}"
    );
    assert!(
        relaunch.contains(REJECTION_NOTE),
        "the relaunch's argv must hold the note byte for byte:\n{relaunch}"
    );
}

/// `devflow gate abort` writes an answer whose `abort` field is `true`: the
/// field, not the note, is what ends the run.
#[test]
fn gate_abort_writes_an_answer_with_the_abort_field_set() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4823);
    let gate = Gates::open_gate(
        root,
        phase,
        Stage::Code,
        devflow_core::gates::GateKind::StageFailure,
        "an open Code gate",
    )
    .unwrap()
    .gate_id;
    let _waiter = Gates::register_waiter(root, phase, Stage::Code, &gate).unwrap();

    let output = answer_code_gate(&home, root, phase, "abort", "operator stop");
    assert!(
        output.status.success(),
        "gate abort failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with(&format!("aborted gate for phase {phase} code")),
        "gate abort must report the abort: {stdout}"
    );
    let path = Gates::answer_path(root, phase, Stage::Code, &gate);
    let answer: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("gate abort wrote the answer file"))
            .expect("the answer file is JSON");
    assert_eq!(answer["abort"], true, "{answer}");
    assert_eq!(answer["approved"], false, "{answer}");
    assert_eq!(answer["note"], "operator stop", "{answer}");
}

/// `devflow gate abort` ends a live runner parked at its Code gate: the
/// runner resolves the gate as an abort, records `workflow_aborted`, and exits 1,
/// its exit for a run that did not finish.
#[test]
fn gate_abort_ends_the_run() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4822);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let mut runner = spawn_gated_runner(&home, root, phase);

    let output = answer_code_gate(&home, root, phase, "abort", "operator stop");
    assert!(
        output.status.success(),
        "gate abort failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let before = Instant::now();
    let status = loop {
        if let Some(status) = runner.child.try_wait().expect("poll the runner") {
            break status;
        }
        assert!(
            before.elapsed() < Duration::from_secs(20),
            "the live runner did not act on the abort within 20s"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        status.code(),
        Some(1),
        "the runner must exit on the abort, with its unfinished-run code: {status:?}"
    );
    let resolved = events_named(root, "gate_resolved");
    assert_eq!(resolved.len(), 1, "{resolved:?}");
    assert_eq!(resolved[0]["action"], "abort", "{resolved:?}");
    assert_eq!(
        events_named(root, "workflow_aborted").len(),
        1,
        "gate abort must end the run"
    );
    assert!(
        !devflow_core::workflow::state_path(root, phase).exists(),
        "an aborted run clears its state"
    );
}

/// A `develop`-only repo whose ROADMAP names `phase` and which has no
/// `.planning/config.json`, so `start --mode auto` parks at its Plan
/// preflight gate. Same shape as start_lock_e2e.rs `init_repo`.
fn init_start_repo(root: &Path, phase: PhaseId) {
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
        format!("# Roadmap\n\n### Phase {phase}: lock fixture\n"),
    )
    .unwrap();
    let context = common::write_phase_context(root, phase);
    git(
        root,
        &["add", "README.md", ".planning/ROADMAP.md", &context],
    );
    git(root, &["commit", "-q", "-m", "base"]);
}

struct FakeBin {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn fake_bin_dir(agent_body: &str) -> FakeBin {
    let dir = tempfile::tempdir().unwrap();
    let codex = dir.path().join("codex");
    write_executable(&codex, &format!("#!/bin/sh\n{agent_body}\n"));
    for program in ["git", "sh"] {
        symlink(format!("/usr/bin/{program}"), dir.path().join(program)).unwrap();
    }
    FakeBin {
        path: dir.path().to_path_buf(),
        _dir: dir,
    }
}

/// A foreground `devflow start --mode auto` with the fake agent first on the
/// child's PATH. PATH is set on the child only (TEST-01).
fn start_child(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &FakeBin,
) -> Command {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    let mut command = common::hermetic_devflow(home);
    command
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            "codex",
            "--mode",
            "auto",
            "--no-worktree",
        ])
        .arg(root)
        .current_dir(root)
        .hermetic_path(path);
    command
}

/// The phase's unit name as the binary derives it (`service::unit_name`).
fn unit_name(root: &Path, phase: PhaseId) -> String {
    format!(
        "devflow-{:016x}-{}.service",
        devflow_core::registry::path_digest(root),
        phase.padded()
    )
}

/// The runner pid the fake `systemd-run` recorded for `phase`'s unit under `home`.
fn recorded_runner_pid(home: &common::HermeticHome, root: &Path, phase: PhaseId) -> u32 {
    let record = home
        .service_bin()
        .join(format!("{}.pid", unit_name(root, phase)));
    fs::read_to_string(&record)
        .unwrap_or_else(|error| panic!("read the runner pid at {}: {error}", record.display()))
        .trim()
        .parse()
        .expect("the recorded runner pid parses")
}

/// Runs `start` to its return (D-11: it launches the runner unit through the fake
/// `systemd-run`, then follows the run to its Plan preflight gate and exits 0, #376),
/// then waits up to 20 s for the runner to be that gate's registered, live waiter.
/// Returns the runner's pid.
fn start_parked_runner(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    fake_bin: &FakeBin,
    gate_timeout_secs: &str,
) -> u32 {
    let start = start_child(home, root, phase, fake_bin)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", gate_timeout_secs)
        .output()
        .expect("run start");
    // Rule case 3 (#376): start follows its run to the Plan preflight gate (exit 0).
    let (code, line) = common::follow_to_a_stop(home, root, &phase.to_string(), start, None);
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with(&format!("phase {phase}: waiting at its plan gate — "))
            && line.contains(&format!(
                "`devflow gate approve {phase} --stage plan --gate-id "
            )),
        "{line}"
    );
    let runner = recorded_runner_pid(home, root, phase);
    let waited = Instant::now();
    loop {
        let parked = Gates::gate_path(root, phase, Stage::Plan).exists()
            && Gates::live_waiter_holders(root)
                .iter()
                .any(|(pid, _)| *pid == runner);
        if parked {
            return runner;
        }
        assert!(
            common::runs_the_runner_verb(runner),
            "the runner (pid {runner}) exited before parking at its Plan gate"
        );
        assert!(
            waited.elapsed() < Duration::from_secs(20),
            "timed out after 20s waiting for the runner's Plan gate"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether `pid` has stopped running the runner verb within `within`.
fn runner_exited_within(pid: u32, within: Duration) -> bool {
    let waited = Instant::now();
    while common::runs_the_runner_verb(pid) {
        if waited.elapsed() >= within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// End the run at the phase's Plan gate with `devflow gate abort`.
fn abort_plan_gate(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
) -> std::process::Output {
    common::hermetic_devflow(home)
        .args([
            "gate",
            "abort",
            &phase.to_string(),
            "--stage",
            "plan",
            "--note",
            "#200 start e2e",
            "--project",
        ])
        .arg(root)
        .output()
        .expect("run gate abort for the Plan gate")
}

/// Names of entries in `dir` accepted by `keep`; a missing directory is empty.
fn dir_entries(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<String> {
    match dir.read_dir() {
        Ok(entries) => entries
            .map(|entry| {
                entry
                    .expect("directory entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| keep(name))
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("read {}: {error}", dir.display()),
    }
}

fn phase_gate_entries(root: &Path, phase: PhaseId) -> Vec<String> {
    let prefix = format!("{}-", phase.padded());
    dir_entries(&Gates::dir(root), |name| name.starts_with(&prefix))
}

#[test]
fn advance_wedge_arm_killed_advance_leaves_a_code_gate_that_reject_reports_honestly() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4816);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let mut runner = spawn_gated_runner(&home, root, phase);
    runner.child.kill().expect("kill the runner");
    runner.child.wait().expect("reap the runner");

    let output = abort_code_gate(&home, root, phase);
    assert!(
        !output.status.success(),
        "wedge reject unexpectedly succeeded: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        gate_answer_files(root, phase, Stage::Code),
        Vec::<PathBuf>::new(),
        "a wedged gate must receive no stale response"
    );
    let output_text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output_text.contains("no registered waiter"),
        "unexpected output: {output_text}"
    );

    // The fixture's phase branch is checked out in the primary checkout with commits
    // of its own, so discard needs `develop` checked out and the branch named.
    git(root, &["switch", "-q", "develop"]);
    let branch = format!("feature/phase-{}", phase.padded());
    let recovery = common::hermetic_devflow(&home)
        .args(["discard", "--phase", &phase.to_string()])
        .args(["--delete-unmerged-branch", &branch])
        .arg(root)
        .output()
        .expect("discard the wedge");
    assert!(
        recovery.status.success(),
        "discard failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&recovery.stdout),
        String::from_utf8_lossy(&recovery.stderr)
    );
    assert!(
        !devflow_core::workflow::state_path(root, phase).exists(),
        "discard must remove the wedged state"
    );
    assert!(
        !Gates::dir(root)
            .read_dir()
            .expect("gates directory")
            .any(|entry| entry
                .expect("gate entry")
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{}-", phase.padded()))),
        "discard must remove every gate artifact for the wedged phase once its waiter is dead"
    );
    assert!(
        !root
            .join(".devflow")
            .read_dir()
            .expect("devflow directory")
            .any(|entry| {
                entry
                    .expect("devflow entry")
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            }),
        "discard must remove orphaned temporary files"
    );
}

#[test]
fn advance_self_resolving_arm_live_advance_consumes_the_code_rejection() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4817);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let mut runner = spawn_gated_runner(&home, root, phase);
    let before = Instant::now();
    let output = abort_code_gate(&home, root, phase);
    assert!(
        output.status.success(),
        "live reject failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = loop {
        if let Some(status) = runner.child.try_wait().expect("poll the runner") {
            break status;
        }
        assert!(
            before.elapsed() < Duration::from_secs(20),
            "the live runner did not consume the answer"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let pickup_ms = before.elapsed().as_millis();
    println!("runner_pickup_ms={pickup_ms}");
    assert_eq!(
        status.code(),
        Some(1),
        "the runner must exit after consuming the abort, with its unfinished-run code: \
         {status:?}"
    );
    assert_eq!(
        events_named(root, "workflow_aborted").len(),
        1,
        "the runner ran its own abort path"
    );
    assert!(
        !Gates::gate_path(root, phase, Stage::Code).exists(),
        "consuming the response clears the gate"
    );
}

#[test]
fn dry_run_sweep_reports_no_waiter_gates_as_left_alone() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4818);
    let validate_phase = PhaseId::new(4819);
    let live_validate_phase = PhaseId::new(4820);
    Gates::write_gate(
        root,
        phase,
        Stage::Code,
        devflow_core::gates::GateKind::StageFailure,
        "abandoned",
    )
    .unwrap();
    Gates::write_gate(
        root,
        validate_phase,
        Stage::Validate,
        devflow_core::gates::GateKind::StageFailure,
        "release",
    )
    .unwrap();
    let live_validate_gate = Gates::open_gate(
        root,
        live_validate_phase,
        Stage::Validate,
        devflow_core::gates::GateKind::StageFailure,
        "live poller",
    )
    .unwrap()
    .gate_id;
    let _live_validate_waiter = Gates::register_waiter(
        root,
        live_validate_phase,
        Stage::Validate,
        &live_validate_gate,
    )
    .unwrap();

    let output = common::hermetic_devflow(&home)
        .args([
            "gate",
            "sweep",
            "--dry-run",
            "--max-age-secs",
            "0",
            "--root",
        ])
        .arg(root)
        .output()
        .expect("run dry-run sweep");
    assert!(
        output.status.success(),
        "dry-run sweep failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("left phase {phase} code alone")),
        "no-waiter gate must be left alone: {stdout}"
    );
    assert!(
        !stdout.contains(&format!("would reap phase {phase} code")),
        "no-waiter dry-run must not claim it would reap the Code gate: {stdout}"
    );
    assert!(
        stdout.contains(&format!("left phase {validate_phase} validate alone")),
        "a no-waiter Validate gate must also be left alone: {stdout}"
    );
    assert!(
        !stdout.contains(&format!("would reap phase {validate_phase} validate")),
        "a no-waiter dry-run must not claim it would reap the Validate gate: {stdout}"
    );
    assert!(
        stdout.contains(&format!("would reap phase {live_validate_phase} validate")),
        "a registered Validate waiter must remain the positive would-reap control: {stdout}"
    );
    assert!(
        stdout.contains("1 would be reaped"),
        "summary must count only the confirmed-live would-reap decision: {stdout}"
    );
    assert_eq!(
        gate_answer_files(root, phase, Stage::Code),
        Vec::<PathBuf>::new(),
        "dry-run sweep must not write a response"
    );
}

/// The id of the phase's parked Plan gate.
fn plan_gate_id(root: &Path, phase: PhaseId) -> GateId {
    let gate = fs::read(Gates::gate_path(root, phase, Stage::Plan)).expect("read the Plan gate");
    let gate: GateFile = serde_json::from_slice(&gate).expect("parse the Plan gate");
    GateId::parse(&gate.gate_id).expect("the Plan gate has a gate id")
}

/// The parked runner is the Plan gate's registered waiter: every gate wait
/// registers before it publishes, so `gate reject` will find it. The runner lock
/// is asserted beside that, never instead of it: the runner takes it first.
fn assert_parked_runner_is_the_plan_gates_waiter(root: &Path, phase: PhaseId, runner_pid: u32) {
    let gate_id = plan_gate_id(root, phase);
    assert_eq!(
        Gates::waiter_status(root, phase, Stage::Plan, &gate_id).unwrap(),
        WaiterStatus::Live,
        "the parked runner must be registered on its Plan gate"
    );
    assert!(
        Gates::live_waiter_holders(root)
            .iter()
            .any(|(pid, _)| *pid == runner_pid),
        "the Plan gate's waiter must be the parked runner, pid {runner_pid}"
    );
    assert_eq!(
        devflow_core::liveness::probe(&devflow_core::liveness::runner_lock_path(root, phase))
            .unwrap(),
        devflow_core::liveness::Held::Live,
        "the parked runner holds its runner lock"
    );
}

#[test]
fn start_wedge_arm_interrupted_start_leaves_a_plan_gate_nothing_answers() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(93);
    init_start_repo(root, phase);
    let fake_bin = fake_bin_dir("sleep 60");
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let runner = start_parked_runner(&home, root, phase, &fake_bin, "30");

    assert_parked_runner_is_the_plan_gates_waiter(root, phase, runner);
    let gate_id = plan_gate_id(root, phase);

    // SAFETY: `runner` is the pid the fake launcher recorded for this test's unit,
    // and it was just seen running the runner verb.
    unsafe { libc::kill(libc::pid_t::try_from(runner).unwrap(), libc::SIGKILL) };
    assert!(
        runner_exited_within(runner, Duration::from_secs(10)),
        "the SIGKILLed runner (pid {runner}) is gone"
    );
    assert!(
        Gates::gate_path(root, phase, Stage::Plan).exists(),
        "the interrupted runner must leave its Plan gate behind"
    );

    let output = abort_plan_gate(&home, root, phase);
    let output_text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "reject against an interrupted runner unexpectedly succeeded: {output_text}"
    );
    assert!(
        output_text.contains("no registered waiter"),
        "reject must say no registered waiter: {output_text}"
    );
    let recovery_hint = format!("devflow discard --phase {phase}");
    assert!(
        output_text.contains(&recovery_hint),
        "reject must name `{recovery_hint}`: {output_text}"
    );
    assert_eq!(
        gate_answer_files(root, phase, Stage::Plan),
        Vec::<PathBuf>::new(),
        "an unanswerable Plan gate must receive no response"
    );

    assert!(
        !phase_gate_entries(root, phase).is_empty(),
        "control: the gate scan must see the wedged phase's gate before recovery"
    );
    // The SIGKILL lands in a gate wait with no write in flight, so no temp
    // exists on its own (48-REVIEW WR-06). Plant one orphaned write temp per
    // directory in the shape `unique_temp_path_with` builds:
    // `.{target name}.{pid}.{sequence}.tmp`.
    let devflow_dir = root.join(".devflow");
    let gates_dir = Gates::dir(root);
    let state_path = devflow_core::workflow::state_path(root, phase);
    let state_temp = devflow_dir.join(format!(
        ".{}.1.0.tmp",
        state_path.file_name().unwrap().to_string_lossy()
    ));
    let gate_temp = gates_dir.join(format!(
        ".{}.1.0.tmp",
        Gates::gate_path(root, phase, Stage::Plan)
            .file_name()
            .unwrap()
            .to_string_lossy()
    ));
    fs::write(&state_temp, b"orphaned state write").unwrap();
    fs::write(&gate_temp, b"orphaned gate write").unwrap();
    let waiter_path = Gates::waiter_path(root, phase, Stage::Plan, &gate_id);
    for precondition in [&state_temp, &gate_temp, &state_path, &waiter_path] {
        assert!(
            precondition.exists(),
            "precondition: {} must exist before recovery, or its removal proves nothing",
            precondition.display()
        );
    }
    assert_eq!(
        Gates::waiter_status(root, phase, Stage::Plan, &gate_id).unwrap(),
        WaiterStatus::Absent,
        "precondition: the killed runner's registration must be unheld"
    );
    assert_eq!(
        devflow_core::liveness::probe(&devflow_core::liveness::runner_lock_path(root, phase))
            .unwrap(),
        devflow_core::liveness::Held::Abandoned,
        "precondition: the killed runner no longer holds its runner lock"
    );

    // `start` checked the phase branch out in the primary checkout, which discard
    // refuses to delete a branch from.
    git(root, &["switch", "-q", "develop"]);
    let recovery = common::hermetic_devflow(&home)
        .args(["discard", "--phase", &phase.to_string()])
        .arg(root)
        .output()
        .expect("discard the interrupted run");
    assert!(
        recovery.status.success(),
        "discard failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&recovery.stdout),
        String::from_utf8_lossy(&recovery.stderr)
    );
    assert!(
        !state_path.exists(),
        "discard must remove the interrupted run's state"
    );
    let gates_left = phase_gate_entries(root, phase);
    assert!(
        gates_left.is_empty(),
        "discard must remove every gate file for the phase once its waiter is dead: {gates_left:?}"
    );
    for temp_dir in [&devflow_dir, &gates_dir] {
        let temps_left = dir_entries(temp_dir, |name| name.ends_with(".tmp"));
        assert!(
            temps_left.is_empty(),
            "discard must remove orphaned write temps in {}: {temps_left:?}",
            temp_dir.display()
        );
    }
}

#[test]
fn start_self_resolving_arm_live_start_consumes_the_plan_rejection() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(94);
    init_start_repo(root, phase);
    let fake_bin = fake_bin_dir("sleep 60");
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let runner = start_parked_runner(&home, root, phase, &fake_bin, "60");

    assert_parked_runner_is_the_plan_gates_waiter(root, phase, runner);

    let before = Instant::now();
    let output = abort_plan_gate(&home, root, phase);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "live reject failed\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // `gate_respond` re-checks the waiter after publishing: a runner that has
    // already consumed the answer and finished its registration yields the no-waiter
    // wording. That is accepted only because the runner must then be seen to
    // record the abort and exit below.
    let reject_wording = if stdout.contains("a registered waiter may pick up this response") {
        "live"
    } else if stdout.contains("response was written, but no registered waiter will act") {
        "no_waiter_after_exit"
    } else {
        panic!("reject reported neither a registered waiter nor a post-exit no-waiter: {stdout}");
    };
    println!("reject_wording={reject_wording}");

    assert!(
        runner_exited_within(runner, Duration::from_secs(30)),
        "the live runner did not consume the abort"
    );
    let pickup_ms = before.elapsed().as_millis();
    println!("pickup_ms={pickup_ms}");
    assert_eq!(
        events_named(root, "workflow_aborted").len(),
        1,
        "the runner must run its own abort path after consuming the answer"
    );
    assert!(
        !devflow_core::workflow::state_path(root, phase).exists(),
        "the aborted run must clear its state"
    );
    assert!(
        !Gates::gate_path(root, phase, Stage::Plan).exists(),
        "consuming the response clears the Plan gate request"
    );
}

/// The unique end of [`long_failure_reason`]: if `gate show` prints it, the
/// reason was stored whole.
const LONG_REASON_MARKER: &str = "END-OF-THE-WHOLE-REASON-4826";

/// A 1000-character failure reason that ends in [`LONG_REASON_MARKER`]. Plain
/// words only, so it passes through a shell `printf` and a JSON string as is.
fn long_failure_reason() -> String {
    let words =
        "the code stage could not finish its work because a check kept failing; ".repeat(20);
    let head: String = words
        .chars()
        .take(1000 - LONG_REASON_MARKER.len() - 1)
        .collect();
    let reason = format!("{head} {LONG_REASON_MARKER}");
    assert_eq!(reason.chars().count(), 1000);
    reason
}

/// GATE-04 (999.206): a stage failure whose reason is longer than the display
/// bound reaches `devflow gate show` whole, end to end. A runner's Code stage on
/// Claude fails with a 1000-character reason and its gate is rejected; the
/// relaunched agent fails with the same reason, and the failure gate it leaves
/// prints that reason in full in `gate show`. `gate list` still shows a bounded line that leads with the way-on
/// sentence, so the display cut is unchanged: it is the control that the
/// marker's presence in `gate show` is not a display that never cuts.
#[test]
fn a_long_failure_reason_reaches_gate_show_whole() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(4826);
    init_launchable_repo(root, phase);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let reason = long_failure_reason();
    // A stream-shape `claude`: it answers `--version`, reads the one stdin
    // turn, reports an error result carrying the long reason, and exits 1.
    let fake_bin = common::fake_bin_dir(&format!(
        "if [ \"$1\" = \"--version\" ]; then echo \"2.1.220 (Claude Code)\"; exit 0; fi\n\
         IFS= read -r turn\n\
         printf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"result\":\"{reason}\"}}'\n\
         exit 1"
    ));
    let _runner = spawn_gated_runner_as(
        &home,
        root,
        phase,
        &fake_bin.path,
        AgentKind::Claude,
        |_| {},
    );

    reject_and_follow(&home, root, phase, "relaunch it");
    common::wait_for(
        || events_named(root, "gate_fired").len() >= 2,
        Duration::from_secs(30),
        "the relaunched Code stage to fail and fire its gate",
    );
    common::wait_for(
        || Gates::gate_path(root, phase, Stage::Code).exists(),
        Duration::from_secs(10),
        "the failure gate's file",
    );

    let shown = common::hermetic_devflow(&home)
        .args(["gate", "show", &phase.to_string(), "--stage", "code"])
        .arg(root)
        .output()
        .expect("run devflow gate show");
    let shown_text = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown.status.success(),
        "gate show failed: {}",
        String::from_utf8_lossy(&shown.stderr)
    );
    assert!(
        shown_text.contains(&reason),
        "gate show must print the whole reason, marker included: {shown_text}"
    );

    let listed = common::hermetic_devflow(&home)
        .args(["gate", "list"])
        .arg(root)
        .output()
        .expect("run devflow gate list");
    assert!(
        listed.status.success(),
        "gate list failed: {}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let listed_text = String::from_utf8_lossy(&listed.stdout);
    let contexts: Vec<&str> = listed_text
        .lines()
        .filter_map(|line| line.find("[never-silent] ").map(|at| &line[at..]))
        .collect();
    assert_eq!(
        contexts.len(),
        1,
        "one failure gate is listed: {listed_text}"
    );
    for context in contexts {
        // The banner's and `gate list`'s display bound,
        // `GATE_CONTEXT_DISPLAY_CHARS` in `commands.rs`.
        assert!(
            context.chars().count() <= 450,
            "a gate list context exceeds the display bound: {context}"
        );
        assert!(
            context.starts_with("[never-silent] Answers — ") && context.contains("; abort: "),
            "a gate list context must lead with the way-on sentence: {context}"
        );
        assert!(
            !context.contains(LONG_REASON_MARKER)
                && context.ends_with("… [truncated; full output in .devflow/]"),
            "control: gate list still cuts a long context: {context}"
        );
    }
}
