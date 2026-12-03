//! A stopped runner notifies the operator exactly once, with stop `stopped`, from
//! the one Stopped site at its exit (54.3 C4, D-10), however it was waiting: at an
//! open gate, during a gate-entry hook that never exits, or while its agent works.
//!
//! Each run is launched by `devflow start` as a runner unit through the
//! `HermeticHome`'s fake `systemd-run`, with `DEVFLOW_GATE_NOTIFY_CMD` set on the
//! `start` child only, so the runner unit carries it (D-12). `devflow stop` stops the
//! unit through the fake `systemctl --user stop`, which SIGTERMs the runner and
//! SIGKILLs it after the unit's 10 s stop timeout, as the manager does.

mod common;

use common::HermeticPath;
use devflow_core::gates::{GATE_NOTIFY_CMD_ENV, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

/// How long `devflow stop` may take, end to end, for a runner stopped during a hook
/// that never exits: the unit's stop timeout (`TIMEOUT_STOP_SEC`, 10 s, service.rs)
/// minus the headroom the runner's stop path keeps (`STOP_HEADROOM`, 2 s,
/// pipeline_launch.rs).
const STOP_WITHIN: Duration = Duration::from_secs(8);

/// How long a run takes to reach the point a test stops it at.
const REACH_WAIT: Duration = Duration::from_secs(60);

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

/// A `develop`-only repo whose ROADMAP names `phase`. With `context` it also carries
/// the phase's CONTEXT.md and no `.planning/config.json`, so `start --mode auto` parks
/// at its Plan preflight gate (gate_notify_persist_e2e.rs `init_start_repo`); without
/// it, it is stop_e2e.rs's supervised-run repo.
fn init_repo(root: &Path, phase: PhaseId, context: bool) {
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
        format!("# Roadmap\n\n### Phase {phase}: stop notify fixture\n"),
    )
    .unwrap();
    git(root, &["add", "README.md", ".planning/ROADMAP.md"]);
    if context {
        let context = common::write_phase_context(root, phase);
        git(root, &["add", &context]);
    }
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A fake `claude` that answers its health check and delivery canary as
/// stop_e2e.rs's does, and for the stage turn works until it is killed.
const WORKING_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
: > "$(dirname "$0")/working"
while :; do sleep 0.05; done"#;

/// One live run launched by `devflow start` with an appending notify hook. Its reaper
/// is declared first so it drops before the home and repository it needs.
struct Run {
    _reaper: common::LaunchedRunReaper,
    home: common::HermeticHome,
    _repo: tempfile::TempDir,
    fake_bin: common::FakeBin,
    _scratch: tempfile::TempDir,
    root: PathBuf,
    phase: PhaseId,
    marker: PathBuf,
}

impl Run {
    /// A run parked at its Plan preflight gate, whose notify hook appends the hook's
    /// context to the marker and then runs `tail`. Returns once the gate's file is
    /// there.
    fn at_its_plan_gate(phase: u32, tail: &str) -> Self {
        let run = Self::new(phase, "codex", "sleep 60", true);
        let output = run.start(&["--agent", "codex", "--mode", "auto"], tail);
        let (code, line) =
            common::follow_to_a_stop(&run.home, &run.root, &phase.to_string(), output, None);
        assert_eq!(code, 0, "{line}");
        assert!(
            line.starts_with(&format!("phase {phase}: waiting at its plan gate — ")),
            "{line}"
        );
        common::wait_for(
            || Gates::gate_path(&run.root, run.phase, Stage::Plan).exists(),
            REACH_WAIT,
            "the runner's Plan gate",
        );
        run
    }

    /// A supervised run whose agent is working at Plan when this returns.
    fn with_its_agent_working(phase: u32) -> Self {
        let run = Self::new(phase, "claude", WORKING_CLAUDE, false);
        let output = run.start(
            &[
                "--agent",
                "claude",
                "--mode",
                "supervise",
                "--until",
                "code",
            ],
            "",
        );
        common::the_still_running_line(&output, &phase.to_string());
        common::wait_for(
            || run.fake_bin.path.join("working").exists(),
            REACH_WAIT,
            "the agent's stage turn",
        );
        run
    }

    fn new(phase: u32, agent: &str, body: &str, context: bool) -> Self {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let phase = PhaseId::new(phase);
        init_repo(&root, phase, context);
        let scratch = tempfile::tempdir().unwrap();
        Self {
            _reaper: common::LaunchedRunReaper::for_home(&home, &root, phase),
            home,
            _repo: repo,
            fake_bin: common::fake_bin_dir_for(agent, body),
            marker: scratch.path().join("marker"),
            _scratch: scratch,
            root,
            phase,
        }
    }

    /// `devflow start` for the run's phase with `args`, `--no-worktree` and the
    /// appending hook followed by `tail` in its environment.
    fn start(&self, args: &[&str], tail: &str) -> Output {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = format!(
            "{}:{}",
            self.fake_bin.path.display(),
            existing.to_string_lossy()
        );
        common::hermetic_devflow(&self.home)
            .args(["start", "--phase", &self.phase.to_string()])
            .args(args)
            .arg("--no-worktree")
            .arg(&self.root)
            .current_dir(&self.root)
            .hermetic_path(path)
            .env(
                GATE_NOTIFY_CMD_ENV,
                format!(
                    "printf '%s\\n' \"$DEVFLOW_GATE_CONTEXT\" >> '{}'{tail}",
                    self.marker.display()
                ),
            )
            .output()
            .expect("run devflow start")
    }

    /// `devflow stop --phase N` and how long it took; asserts it reported the unit
    /// stopped.
    fn stop(&self) -> Duration {
        let started = Instant::now();
        let output = common::hermetic_devflow(&self.home)
            .args(["stop", "--phase", &self.phase.to_string()])
            .current_dir(&self.root)
            .output()
            .expect("run devflow stop");
        let took = started.elapsed();
        let shown = format!(
            "exit {:?}\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "devflow stop: {shown}");
        assert!(
            shown.contains(&format!("stop: phase {} stopped (", self.phase)),
            "devflow stop reports the recorded stop: {shown}"
        );
        took
    }

    fn events(&self) -> Vec<Value> {
        std::fs::read_to_string(devflow_core::events::events_path(&self.root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }

    /// The marker's lines.
    fn marker_lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.marker)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Exactly one `notify_fired` with stop `stopped`, after the run's `recorded`
    /// event, and exactly one marker line naming the stop.
    fn assert_one_stop_notification(&self, recorded: &str) {
        let events = self.events();
        let names: Vec<&str> = events
            .iter()
            .map(|event| event["event"].as_str().unwrap_or_default())
            .collect();
        let recorded_at = names
            .iter()
            .position(|name| *name == recorded)
            .unwrap_or_else(|| panic!("no `{recorded}` event: {names:?}"));
        let stops: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| event["event"] == "notify_fired" && event["stop"] == "stopped")
            .map(|(at, _)| at)
            .collect();
        assert_eq!(stops.len(), 1, "one stop notification: {names:?}");
        assert!(
            stops[0] > recorded_at,
            "notified after `{recorded}`: {names:?}"
        );
        let prefix = format!("phase {} stopped at ", self.phase);
        let lines = self.marker_lines();
        let stop_lines: Vec<&String> = lines
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .collect();
        assert_eq!(
            stop_lines.len(),
            1,
            "one stop line in the hook's marker: {lines:?}"
        );
    }
}

/// C4: a runner stopped while it waits at an open gate, whose stop the gate wait
/// records (`advance_stopped`), sends one `stopped` notification.
#[test]
fn a_runner_stopped_at_an_open_gate_notifies_once() {
    let run = Run::at_its_plan_gate(141, "");
    common::wait_for(
        || !run.marker_lines().is_empty(),
        REACH_WAIT,
        "the gate entry's hook line",
    );

    run.stop();

    run.assert_one_stop_notification("advance_stopped");
}

/// R2-C2, R3-M9: a stop during a gate-entry hook that never exits cuts the hook off,
/// the gate wait records the stop, the one `stopped` notification is cut off at its
/// bound, and `devflow stop` returns well inside the unit's stop timeout.
#[test]
fn a_runner_stopped_during_a_hanging_gate_hook_records_its_stop_and_notifies_once() {
    let run = Run::at_its_plan_gate(142, "; sleep 30");
    common::wait_for(
        || !run.marker_lines().is_empty(),
        REACH_WAIT,
        "the gate entry's hook line",
    );

    let took = run.stop();

    assert!(
        took < STOP_WITHIN,
        "devflow stop took {took:?} with a hanging hook"
    );
    run.assert_one_stop_notification("advance_stopped");
}

/// C4: a runner stopped while its agent works, whose stop the runner records
/// (`runner_stopped`), sends one `stopped` notification.
#[test]
fn a_runner_stopped_while_its_agent_works_notifies_once() {
    let run = Run::with_its_agent_working(143);

    run.stop();

    run.assert_one_stop_notification("runner_stopped");
}
