//! Shared `#[cfg(test)]` fixtures for `devflow-cli`'s test suite (19-06).
//!
//! Declared as `#[cfg(test)] mod test_support;` on the `mod` item in
//! `main.rs`, not `#![cfg(test)]` inside this file, so the non-test binary
//! build never sees this module at all (Pitfall 5 — a binary-only crate
//! compiles without `#[cfg(test)]`, so a mid-split item used only by test
//! code would otherwise trip a `dead_code` lint under `-D warnings`).
//!
//! Every item here is a mechanical, byte-for-byte relocation out of
//! `main.rs`'s `mod tests` — no body was retyped or edited. These
//! fixtures are used by exactly one shared `mod tests` today and by
//! every future sibling cluster's own test module once the split lands
//! (19c–19f), so they live in a module every future cluster can import
//! rather than inside any one cluster.

use devflow_core::agents;
use devflow_core::gates::{GateFile, GateId, GateResponse, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::state::State;
use devflow_core::workflow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Run `handler` on another thread until it opens `stage`'s gate, read the state on
/// disk at that moment, then answer the gate with an abort and wait for `handler`.
///
/// An abort clears the state file, so a handler that gates cannot show what it
/// committed any other way: the state is read while the handler is held at its gate.
pub(crate) fn state_on_disk_at_gate(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    handler: impl FnOnce() + Send,
) -> State {
    const GATE_OPENS_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);
    const POLL: std::time::Duration = std::time::Duration::from_millis(10);
    std::thread::scope(|scope| {
        let waiter = scope.spawn(handler);
        let started = std::time::Instant::now();
        while !Gates::gate_path(root, phase, stage).exists() {
            assert!(
                !waiter.is_finished(),
                "the handler returned without opening the {stage} gate"
            );
            assert!(
                started.elapsed() < GATE_OPENS_WITHIN,
                "the {stage} gate did not open within {GATE_OPENS_WITHIN:?}"
            );
            std::thread::sleep(POLL);
        }
        let on_disk = workflow::load_state(root, phase).unwrap();
        devflow_core::test_support::answer_open_gate(
            root,
            phase,
            stage,
            &GateResponse {
                approved: false,
                abort: true,
                note: Some("abort: test cleanup".into()),
                responded_by: Some("test".into()),
            },
        )
        .unwrap();
        waiter.join().unwrap();
        on_disk
    })
}

/// The id the stage's gate file names right now, as a test reads the gate it sees.
pub(crate) fn live_gate_id(root: &Path, phase: PhaseId, stage: Stage) -> GateId {
    let gate: GateFile =
        serde_json::from_slice(&std::fs::read(Gates::gate_path(root, phase, stage)).unwrap())
            .unwrap();
    GateId::parse(&gate.gate_id).unwrap()
}

/// The ack and claim files of a stage, in either layout: the unkeyed
/// `NN-{stage}.ack.json` and each keyed `NN-{stage}.{id}.ack.json`, sorted.
pub(crate) fn gate_claim_files(root: &Path, phase: PhaseId, stage: Stage) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(Gates::dir(root)) else {
        return Vec::new();
    };
    let prefix = format!("{}-{stage}.", phase.padded());
    let mut files: Vec<PathBuf> = entries
        .map(|entry| entry.expect("read a gates directory entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(std::ffi::OsStr::to_str)
                .and_then(|name| name.strip_prefix(&prefix))
                .is_some_and(|rest| rest == "ack.json" || rest.ends_with(".ack.json"))
        })
        .collect();
    files.sort();
    files
}

/// Build a real git repo (main + develop, with a Cargo.toml committed) so
/// the terminal-path hooks (`VersionBump`, `BranchCleanup`) exercised below
/// have real git plumbing to operate on rather than an empty directory.
pub(crate) fn init_repo(root: &Path) {
    let git = |args: &[&str]| {
        let ok = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?} failed");
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "devflow@example.com"]);
    git(&["config", "user.name", "DevFlow Tests"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "tag.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "/dev/null"]);
    std::fs::write(root.join("Cargo.toml"), "[package]\nversion = \"2.0.0\"\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    git(&["branch", "-M", "main"]);
    git(&["checkout", "-q", "-b", "develop"]);
}

/// Land one real commit on `feature/phase-{phase:02}`, creating the branch
/// from the current `HEAD` if it does not already exist. Designed to be
/// called repeatedly within one test, so each call adds exactly one commit
/// to the `develop..branch` range — assumes [`init_repo`] has already run.
/// The file it commits sits at the repository root, outside `.planning/`, so
/// the commit is progress for the Validate failure streak (D-34, 52-27).
///
/// Uses plain `checkout`, never `checkout -B`, when the branch already
/// exists: `-B` resets an existing branch to `HEAD`, which would silently
/// discard the commits an earlier call in the same test already made.
pub(crate) fn commit_on_feature_branch(root: &Path, phase: PhaseId, label: &str) {
    let git = |args: &[&str]| {
        let ok = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?} failed");
    };
    let branch = format!("feature/phase-{padded}", padded = phase.padded());
    let branch_exists = devflow_core::test_support::git_command(root)
        .args(["rev-parse", "--verify", &branch])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if branch_exists {
        git(&["checkout", &branch]);
    } else {
        git(&["checkout", "-b", &branch]);
    }
    let file_name = format!("{label}.txt");
    std::fs::write(root.join(&file_name), label).unwrap();
    git(&["add", &file_name]);
    git(&["commit", "-m", label]);
}

/// TEST-ONLY adapter (module-scope so any test can reach it — hoisted
/// from a test-function-local `AlwaysRejectAdapter`, 18f Task 1) whose
/// `preflight` fails unconditionally, with no interior mutability. Two
/// module-scope fixtures that both mean "always fails preflight" would
/// drift, so this is the single one; `run_preflight_adapter_hook_override_fires`
/// (above) and 18f's new wedge-reproduction tests (below) both use it.
///
/// `FailOnceAdapter`, just below, explicitly documents that an
/// unconditionally-failing adapter would recurse into a second gate no
/// pre-18f test seeds a response for (CR-01, 17-08). That is no longer
/// true here: 18f's persisted `preflight_retries` ceiling
/// (`mode::MAX_PREFLIGHT_RETRIES`) bounds the recursion regardless, so
/// an unconditionally-failing preflight now terminates in a logged
/// `abort` instead of blocking forever on a second gate's
/// `Gates::await_answer`.
pub(crate) struct AlwaysFailAdapter;

impl agents::AgentDriver for AlwaysFailAdapter {
    fn name(&self) -> &'static str {
        "test-always-fail"
    }
    fn build_command(
        &self,
        _phase: PhaseId,
        _prompt: &str,
        _roots: &[PathBuf],
    ) -> (&'static str, Vec<String>) {
        ("true", Vec::new())
    }
    fn health(&self, _state: &State) -> Result<(), String> {
        Err("test adapter always rejects".to_string())
    }
    fn render_prompt(&self, intent: &devflow_core::prompt::StageIntent) -> String {
        devflow_core::prompt::render_claude_style(intent)
    }
}

/// TEST-ONLY adapter whose `preflight` fails on the first call only —
/// modeled on `AlwaysFailAdapter` above, but with a `Cell<bool>` flag
/// so any SECOND call through this specific adapter reference would
/// pass. An adapter that fails unconditionally would make a recursive
/// `launch_stage` retry fail its OWN preflight check too, recursing into
/// a second gate this test never seeds a response for — blocking on
/// `Gates::await_answer` instead of asserting.
pub(crate) struct FailOnceAdapter {
    failed_once: std::cell::Cell<bool>,
}

impl FailOnceAdapter {
    pub(crate) fn new() -> Self {
        Self {
            failed_once: std::cell::Cell::new(false),
        }
    }
}

impl agents::AgentDriver for FailOnceAdapter {
    fn name(&self) -> &'static str {
        "test-fail-once"
    }
    fn build_command(
        &self,
        _phase: PhaseId,
        _prompt: &str,
        _roots: &[PathBuf],
    ) -> (&'static str, Vec<String>) {
        ("true", Vec::new())
    }
    fn health(&self, _state: &State) -> Result<(), String> {
        if self.failed_once.get() {
            Ok(())
        } else {
            self.failed_once.set(true);
            Err("test adapter fails on the first preflight call only".to_string())
        }
    }
    fn render_prompt(&self, intent: &devflow_core::prompt::StageIntent) -> String {
        devflow_core::prompt::render_claude_style(intent)
    }
}

/// Create a harmless, always-succeeding executable named `name` in a
/// fresh tempdir — used to satisfy `ensure_agent_binary` and let a
/// stage's agent spawn safely resolve to a no-op instead of a real agent
/// CLI. This host has real
/// `claude`/`codex`/`opencode` binaries on PATH (the identical concern
/// documented on `transition_resets_infra_failures`), so any real
/// `launch_stage` completion here — both the recursive retry inside
/// `run_preflight` and this test's own simulated caller continuation —
/// must never resolve `state.agent`'s adapter program name to a real
/// CLI.
/// A PATH directory containing ONLY a `git` symlink — no agent CLIs.
///
/// For tests that must guarantee `launch_stage` can never find and spawn
/// a real `claude`/`codex`/`opencode` binary, without also making `git`
/// unresolvable process-wide (19i). Unlike `prepend_path`, which layers a
/// stub on top of the real PATH, this REPLACES PATH entirely — the real
/// PATH's entries (which contain the agent CLIs on a dev host) must not
/// be searched at all, only this curated directory.
pub(crate) fn agent_free_git_only_path_dir() -> tempfile::TempDir {
    let real_git = std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths).find_map(|dir| {
                let candidate = dir.join("git");
                candidate.is_file().then_some(candidate)
            })
        })
        .expect("git must be resolvable on PATH to run this test");
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&real_git, dir.path().join("git")).unwrap();
    dir
}

/// Name of the environment variable that puts a re-executed test binary into
/// CHILD mode: present means this process was spawned by
/// [`run_test_without_git`], and its value is the fixture root the parent
/// built before emptying the child's `PATH`.
///
/// One shared name rather than one constant per test: each child runs exactly
/// one test (`--exact`), so there is nothing to disambiguate. A hand-exported
/// value puts a test into child mode with no parent and no emptied `PATH` —
/// documented rather than defended against, since a test that takes the inner
/// branch without the hostile `PATH` fails loudly rather than passing
/// vacuously.
pub(crate) const CHILD_NO_GIT_ROOT: &str = "DEVFLOW_CHILD_NO_GIT_ROOT";

/// `Some(root)` when this process is the CHILD half of a
/// [`run_test_without_git`] pair, `None` when it is the parent.
///
/// Reading this BEFORE any re-exec is what makes recursion impossible: the
/// child takes its inner branch and returns long before it could reach the
/// spawn in the outer branch.
pub(crate) fn child_no_git_root() -> Option<PathBuf> {
    std::env::var_os(CHILD_NO_GIT_ROOT).map(PathBuf::from)
}

/// Re-executes THIS test binary for exactly one test, with `PATH` pointing at
/// an empty directory — so `git`, and every other binary, is unresolvable for
/// the duration of that one test, **inside a child process where the emptied
/// `PATH` is invisible to every sibling test in the parent**.
///
/// This replaces the former process-global empty-`PATH` experiment (46-06,
/// review finding C-01). Every test thread in the same binary used to see the
/// emptied `PATH`, which is why `d525f9a` added the former env lock to 47 siblings
/// and still missed tests that reach `git` only through a helper. Moving the
/// window into a child removes the hazard instead of serialising around it.
///
/// Three details are load-bearing:
///
/// - `PATH` and the child-mode variable are set **on the `Command` only**.
///   `std::env::set_var` is unsound under a threaded test runner (`unsafe`
///   since Rust 2024) and is precisely what this helper exists to stop doing.
/// - `PATH` is set to an EMPTY DIRECTORY, not removed. Some resolvers fall
///   back to a built-in default path when `PATH` is absent, which would leave
///   `git` resolvable and quietly change the experiment.
/// - the `TempDir` is held in a local binding across the whole `.output()`
///   call. Dropping it earlier would delete the directory `PATH` names while
///   the child is still running.
///
/// No `--nocapture`: the child's libtest summary line is what
/// [`assert_child_ran_exactly_one_passing_test`] parses, and `--nocapture`
/// interleaves the test's own output with it.
pub(crate) fn run_test_without_git(test_name: &str, root: &Path) -> std::process::Output {
    // Deliberately empty. Nothing is written into it, by design.
    let empty = tempfile::tempdir().unwrap();
    // 50-10 (D-07): a launch inside this child registers here, never under
    // the developer's real HOME.
    let cache = hermetic_cache_dir();
    let exe = std::env::current_exe().expect("current_exe for child test re-invocation");
    let output = std::process::Command::new(&exe)
        .arg(test_name)
        .arg("--exact")
        .arg("--test-threads=1")
        .env("PATH", empty.path())
        .env(CHILD_NO_GIT_ROOT, root)
        .env("DEVFLOW_CACHE_DIR", cache.path())
        .output()
        .expect("spawn child test process with an empty PATH");
    // Explicit, not incidental: both directories must outlive the child.
    drop(empty);
    drop(cache);
    output
}

/// A parent-owned DevFlow cache dir for one child test process (50-10, D-07):
/// short and under `/tmp`, so 50-11's socket paths inside it stay under the
/// 107-byte `sun_path` limit.
pub(crate) fn hermetic_cache_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("dfu")
        .tempdir_in("/tmp")
        .expect("create a hermetic DevFlow cache dir under /tmp")
}

/// [`devflow_core::test_support::run_test_in_child`] with a fresh
/// [`hermetic_cache_dir`] passed as the child's `DEVFLOW_CACHE_DIR` (50-10,
/// D-07). Every in-crate test that may launch a stage runs its child through
/// this, so the launch registers (and, from 50-11, binds its socket) inside
/// that dir and never under the developer's real HOME. The cache dir lives
/// until the child has exited. A `DEVFLOW_CACHE_DIR` in `extra_env` wins.
pub(crate) fn run_hermetic_test_in_child(
    test_name: &str,
    path_dir: &Path,
    extra_env: &[(&str, &std::ffi::OsStr)],
) -> std::process::Output {
    let cache = hermetic_cache_dir();
    let mut env: Vec<(&str, &std::ffi::OsStr)> =
        vec![("DEVFLOW_CACHE_DIR", cache.path().as_os_str())];
    env.extend_from_slice(extra_env);
    let output = devflow_core::test_support::run_test_in_child(test_name, path_dir, &env);
    drop(cache);
    output
}

/// Asserts that a [`run_test_without_git`] child actually RAN the one test it
/// was asked to run, and that the test passed.
///
/// Four assertions, because each catches a vacuity the others do not:
///
/// - `status.success()` alone is satisfied by a run that executed nothing at
///   all — a libtest filter matching no test exits 0. This repo has already
///   paid for that: `cargo test --exact <name>` is a false green on a
///   misspelled name.
/// - `test {name} ... ok` proves this specific test ran and passed, rather
///   than some other test the filter happened to match.
/// - `1 passed` proves exactly one did. A misspelled filter yields
///   `0 passed`, which the line above would not catch on its own if the name
///   were also absent from the summary.
/// - a NON-ZERO `filtered out` count proves the binary contained other tests
///   that the filter excluded. A count of zero is consistent with a binary
///   holding only this one test, in which case the filter proved nothing.
///
/// The child's full stdout and stderr are printed in every failure message:
/// libtest captured the child's output, so a child failure is otherwise
/// invisible from the parent.
pub(crate) fn assert_child_ran_exactly_one_passing_test(
    out: &std::process::Output,
    test_name: &str,
) {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let context = format!(
        "\n--- child stdout ---\n{stdout}\n--- child stderr ---\n{stderr}\
         \n--- end child output ---"
    );

    assert!(
        out.status.success(),
        "child test process must exit 0; status {status:?}{context}",
        status = out.status
    );
    assert!(
        stdout.contains(&format!("test {test_name} ... ok")),
        "child stdout must carry `test {test_name} ... ok` — without it the \
         child may have run some other test, or none{context}"
    );
    assert!(
        stdout.contains("1 passed"),
        "child must report exactly `1 passed`{context}"
    );

    let words: Vec<&str> = stdout.split_whitespace().collect();
    let filtered_out: u64 = words
        .windows(3)
        .find(|w| w[1] == "filtered" && w[2].starts_with("out"))
        .and_then(|w| w[0].parse().ok())
        .unwrap_or_else(|| {
            panic!("child stdout must carry a parseable `N filtered out` count{context}")
        });
    assert!(
        filtered_out > 0,
        "child must report a NON-ZERO `filtered out` count — zero is \
         consistent with a binary containing only this test, in which case \
         the filter proved nothing; got {filtered_out}{context}"
    );
}

/// [`agent_free_git_only_path_dir`], extended with a real `sh` symlink
/// (for fixtures whose stubs are shell scripts) and a
/// harmless no-op stub for `program` (needed by `ensure_agent_binary`),
/// so a preflight-resolved relaunch through `launch_stage`/
/// `launch_stage_inner` can run to completion under a REPLACED PATH
/// instead of merely failing at `ensure_agent_binary`. 18f's
/// wedge-reproduction tests need the relaunch to actually happen (to
/// prove the fix), not merely to error out before reaching it —
/// `program` is always the STUBBED binary, never the real
/// `claude`/`codex`/`opencode` CLI, since PATH still never includes the
/// real system directories that hold it (19i's replace-not-prepend
/// requirement is preserved).
pub(crate) fn agent_free_dir_with_agent_stub(program: &str) -> tempfile::TempDir {
    let dir = agent_free_git_only_path_dir();
    let real_sh = std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths).find_map(|d| {
                let candidate = d.join("sh");
                candidate.is_file().then_some(candidate)
            })
        })
        .expect("sh must be resolvable on PATH to run this test");
    std::os::unix::fs::symlink(&real_sh, dir.path().join("sh")).unwrap();
    let path = dir.path().join(program);
    devflow_core::test_support::write_executable(&path, "#!/bin/sh\nexit 0\n");
    dir
}

/// Add a second no-op agent stub, `program`, to a directory made by
/// [`agent_free_dir_with_agent_stub`], for a test whose run names two agents
/// (a primary and its fallback) and so needs both binaries resolvable.
pub(crate) fn add_agent_stub(path_dir: &Path, program: &str) {
    let path = path_dir.join(program);
    devflow_core::test_support::write_executable(&path, "#!/bin/sh\nexit 0\n");
}

/// An agent `program` stand-in that answers `--version`, then waits for `go`
/// in its working directory (the project root) and exits 0, with `sleep`
/// linked beside it so the wait works under the replaced PATH. A capture-shape
/// test names `codex`, because a Claude launch takes the stream shape.
pub(crate) fn go_waiting_agent_dir(program: &str) -> tempfile::TempDir {
    let path_dir = agent_free_dir_with_agent_stub(program);
    std::fs::write(
        path_dir.path().join(program),
        "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
         while [ ! -e go ]; do sleep 0.05; done\nexit 0\n",
    )
    .unwrap();
    let real_sleep = ["/usr/bin/sleep", "/bin/sleep"]
        .into_iter()
        .map(Path::new)
        .find(|path| path.is_file())
        .expect("sleep must exist to run this test");
    std::os::unix::fs::symlink(real_sleep, path_dir.path().join("sleep")).unwrap();
    path_dir
}

/// Count `stage_launched` events recorded for `phase` across the WHOLE
/// event log — `last_event_for_phase` only sees the most recent line and
/// cannot distinguish one launch from two.
pub(crate) fn stage_launched_count(root: &Path, phase: PhaseId) -> usize {
    std::fs::read_to_string(devflow_core::events::events_path(root))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| {
            phase.matches_json(event.get("phase"))
                && event.get("event").and_then(serde_json::Value::as_str) == Some("stage_launched")
        })
        .count()
}

/// The child-process seam for GSD's home (52-22): a test that runs stages in
/// spawned child processes passes a stub home to its child through this
/// variable, and every process the child starts inherits it. Read only by the
/// test build; a release build reads `HOME`.
pub(crate) const TEST_GSD_HOME_ENV: &str = "DEVFLOW_TEST_GSD_HOME";

/// The GSD stub home registered for each evidence root by a live [`GsdStub`].
/// Keyed by root, not by thread, so a read on any thread of this process (an
/// `advance` a test runs on a scoped thread) finds the stub its test installed.
static GSD_HOMES: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());

/// The GSD home a test build reads under for `evidence_root`: the stub a
/// [`GsdStub`] registered for that root, else the home named by
/// [`TEST_GSD_HOME_ENV`]. With neither, `None`, so the read fails closed as a
/// missing launcher and never reaches a real GSD install.
pub(crate) fn test_gsd_home(evidence_root: &Path) -> Option<PathBuf> {
    let registered = GSD_HOMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .rev()
        .find(|(root, _)| root == evidence_root)
        .map(|(_, home)| home.clone());
    registered.or_else(|| std::env::var_os(TEST_GSD_HOME_ENV).map(PathBuf::from))
}

/// A `gsd_run` stub (`devflow_core::test_support::plant_gsd_run_stub`) under a
/// temp home, registered as the GSD home for one evidence root until dropped.
/// Its replies answer that root's verification-status reads in order, one per
/// read.
pub(crate) struct GsdStub {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl GsdStub {
    /// A stub answering `responses`, registered for `evidence_root`.
    pub(crate) fn answering(evidence_root: &Path, responses: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("create the GSD stub's temp dir");
        let home = dir.path().join("home");
        devflow_core::test_support::plant_gsd_run_stub(&home, responses, &dir.path().join("logs"));
        GSD_HOMES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((evidence_root.to_path_buf(), home));
        Self {
            dir,
            root: evidence_root.to_path_buf(),
        }
    }

    /// The stub's home, for a child process's [`TEST_GSD_HOME_ENV`].
    pub(crate) fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// Replace the stub's `number`th reply (1-based) with `reply`, for a reply
    /// that must name the stub's own home, known only once the stub exists.
    pub(crate) fn script_reply(&self, number: usize, reply: &str) {
        std::fs::write(
            self.dir.path().join(format!("logs/gsd-response-{number}")),
            format!("{reply}\n"),
        )
        .expect("rewrite a scripted GSD reply");
    }

    /// Script the stub's out-of-band `query init.execute-phase` reply. A reply
    /// for a found phase carries `"phase_found":true` and a non-empty
    /// `phase_dir`; unscripted, the stub answers a found phase with an empty
    /// incomplete set.
    pub(crate) fn script_init_execute_phase(&self, json: &str) {
        std::fs::write(
            self.dir.path().join("logs/gsd-init-execute-phase"),
            format!("{json}\n"),
        )
        .expect("script the GSD init.execute-phase reply");
    }

    /// The calls the stub logged, as `(working directory, argv)`.
    pub(crate) fn calls(&self) -> Vec<(PathBuf, String)> {
        devflow_core::test_support::gsd_run_calls(&self.dir.path().join("logs"))
    }
}

impl Drop for GsdStub {
    fn drop(&mut self) {
        let home = self.home();
        GSD_HOMES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|(root, registered)| !(root == &self.root && registered == &home));
    }
}

/// GSD's status JSON for `status`, one reply of a [`GsdStub`].
pub(crate) fn gsd_says(status: devflow_core::gsd_reader::GsdStatus) -> &'static str {
    devflow_core::test_support::gsd_status_json(status)
}

/// `phase`'s directory under `evidence_root` (`.planning/phases/NN-fixture`),
/// created, so `gsd_reader::phase_dir` finds it.
pub(crate) fn phase_dir_fixture(evidence_root: &Path, phase: PhaseId) -> PathBuf {
    let dir = evidence_root
        .join(".planning/phases")
        .join(format!("{}-fixture", phase.padded()));
    std::fs::create_dir_all(&dir).expect("create the phase dir fixture");
    dir
}

/// Make `root` a git repository with one commit if it is not one already, so a
/// Validate agent PASS there can be recorded against its HEAD. Returns HEAD.
pub(crate) fn repo_with_head(root: &Path) -> String {
    let git = |args: &[&str]| {
        let output = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(output.status.success(), "git {args:?} failed: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    if !root.join(".git").exists() {
        git(&["init", "-q"]);
        git(&["config", "user.email", "devflow@example.com"]);
        git(&["config", "user.name", "DevFlow Tests"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        git(&["commit", "-q", "--allow-empty", "-m", "evidence root"]);
    }
    git(&["rev-parse", "HEAD"])
}

/// A phase directory for `phase` under `evidence_root` and a GSD stub there
/// answering `gaps_found` to each of `reads` status reads: what an agent-FAIL
/// Validate outcome reads (no HEAD read) when a test's subject is the counters
/// and the auto loop, not GSD's status.
pub(crate) fn gsd_gaps_found(evidence_root: &Path, phase: PhaseId, reads: usize) -> GsdStub {
    phase_dir_fixture(evidence_root, phase);
    let gaps = gsd_says(devflow_core::gsd_reader::GsdStatus::GapsFound);
    GsdStub::answering(evidence_root, &vec![gaps; reads])
}

/// Everything a Validate outcome reads in `evidence_root` for `phase`: a phase
/// directory, a git HEAD, and this thread's GSD stub answering `responses`.
pub(crate) fn validate_evidence(
    evidence_root: &Path,
    phase: PhaseId,
    responses: &[&str],
) -> GsdStub {
    phase_dir_fixture(evidence_root, phase);
    repo_with_head(evidence_root);
    GsdStub::answering(evidence_root, responses)
}

/// Every gate kind, then a file with no kind (C11). The `match` has no
/// wildcard, so a kind added later fails the build here until its row is
/// written.
pub(crate) fn every_gate_kind() -> Vec<Option<devflow_core::gates::GateKind>> {
    use devflow_core::gates::GateKind;
    let all = [
        GateKind::CleanPass,
        GateKind::GapsFound,
        GateKind::ReverifyNeeded,
        GateKind::HumanNeeded,
        GateKind::DisagreementOverPassed,
        GateKind::DisagreementOverHumanNeeded,
        GateKind::ReaderFailure,
        GateKind::AmbiguousVerdict,
        GateKind::FailureCap,
        GateKind::NoGapClosurePlan,
        GateKind::StageFailure,
        GateKind::RateLimit,
        GateKind::Preflight,
        GateKind::Question,
    ];
    let listed = |kind: GateKind| match kind {
        GateKind::CleanPass
        | GateKind::GapsFound
        | GateKind::ReverifyNeeded
        | GateKind::HumanNeeded
        | GateKind::DisagreementOverPassed
        | GateKind::DisagreementOverHumanNeeded
        | GateKind::ReaderFailure
        | GateKind::AmbiguousVerdict
        | GateKind::FailureCap
        | GateKind::NoGapClosurePlan
        | GateKind::StageFailure
        | GateKind::RateLimit
        | GateKind::Preflight
        | GateKind::Question => all.contains(&kind),
    };
    assert!(all.iter().all(|kind| listed(*kind)));
    all.into_iter().map(Some).chain([None]).collect()
}

/// Runs the test `name` in a child whose `DEVFLOW_GATE_NOTIFY_CMD` appends the
/// hook's context as one line to a fresh marker and then runs `tail`, and returns
/// the marker's lines once the child passed. The variable is set on the child's
/// `Command` only.
pub(crate) fn notify_lines_from_a_child(name: &str, tail: &str) -> Vec<String> {
    let scratch = tempfile::tempdir().unwrap();
    let marker = scratch.path().join("marker");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--test-threads=1"])
        .env(devflow_core::test_support::CHILD_TEST_ENV, name)
        .env(
            devflow_core::gates::GATE_NOTIFY_CMD_ENV,
            format!(
                "printf '%s\\n' \"$DEVFLOW_GATE_CONTEXT\" >> '{}'{tail}",
                marker.display()
            ),
        )
        .output()
        .unwrap();
    devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
    std::fs::read_to_string(&marker)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NC-1 (35-VALIDATION.md), relocated into a CHILD PROCESS by 46-06
    /// (review finding C-01), and the reason it is load-bearing rather than
    /// ceremony: several tests assert on behaviour that occurs ONLY when
    /// `git` cannot be executed. If the mechanism that hides `git` silently
    /// failed to take effect — wrong `PATH` ordering, a child that never ran,
    /// an absolute-path `git` invocation — every downstream assertion would
    /// still run and every one of them would pass for the wrong reason. This
    /// test is the only thing standing between that and a green suite over an
    /// unfixed defect, which is why it must pass before any result that
    /// depends on unrunnable `git` is believed.
    ///
    /// **Named for the property, not the former mechanism.** The deleted
    /// guard's name remains only in git history, so the source-tree scan for
    /// it stays a true zero.
    ///
    /// **The proof is in BOTH directions, and one direction alone is not a
    /// measurement.** The child asserts `git` does NOT resolve; the parent
    /// asserts it DOES, both before the child is spawned and after it
    /// returns. A child that failed to spawn `git` for some unrelated reason,
    /// or a helper that ran nothing at all, would look identical from the
    /// failing side — and a parent whose own `PATH` had been mutated would
    /// look identical from the passing side.
    ///
    /// **`ErrorKind::NotFound` specifically, not merely `is_err()`.**
    /// `Command::output()` returns `Err(NotFound)` when the program cannot be
    /// SPAWNED, whereas a `git` that runs and exits non-zero returns
    /// `Ok(status)`. Accepting any error kind would accept a guard that
    /// blocked `git` for the wrong reason.
    ///
    /// `git` is invoked through `devflow_core::test_support::git_command`, the
    /// same PATH-resolved constructor production code uses (`git.rs`'s
    /// `git_command` -> `hermetic_command` -> `Command::new("git")`), so this
    /// measures the harness against the real spawn path rather than an
    /// approximation of it.
    ///
    /// The PARENT half resolves `git` through the process `PATH` twice and
    /// asserts that `PATH` is byte-identical across the child run. It once
    /// took the former env lock because sibling tests replaced `PATH`
    /// process-wide (999.38); no test mutates the environment now (54.5 #286).
    #[test]
    fn an_empty_path_child_cannot_resolve_git_while_the_parent_still_can() {
        const NAME: &str = "test_support::tests::\
                            an_empty_path_child_cannot_resolve_git_while_the_parent_still_can";

        if let Some(root) = child_no_git_root() {
            // CHILD half: `PATH` is an empty directory, set by the parent on
            // this process's `Command` only.
            let err = devflow_core::test_support::git_command(&root)
                .arg("--version")
                .output()
                .expect_err("the child's empty PATH must make `git` unresolvable");
            assert_eq!(
                err.kind(),
                std::io::ErrorKind::NotFound,
                "the spawn must fail because the binary cannot be FOUND — any \
                 other kind means `git` was blocked for the wrong reason"
            );
            return;
        }

        // PARENT half.
        let dir = tempfile::tempdir().unwrap();
        let path_before = std::env::var_os("PATH");

        assert!(
            devflow_core::test_support::git_command(dir.path())
                .arg("--version")
                .output()
                .is_ok(),
            "control: `git` must be resolvable in the parent BEFORE the child \
             is spawned, otherwise the child's failure proves nothing"
        );

        let out = run_test_without_git(NAME, dir.path());
        assert_child_ran_exactly_one_passing_test(&out, NAME);

        assert!(
            devflow_core::test_support::git_command(dir.path())
                .arg("--version")
                .output()
                .is_ok(),
            "control: `git` must still be resolvable in the parent AFTER the \
             child returns — the whole point of the child is that the parent's \
             own PATH is never touched"
        );
        assert_eq!(
            std::env::var_os("PATH"),
            path_before,
            "the parent's PATH must be byte-identical across the child run"
        );
    }

    #[test]
    fn a_scripted_init_execute_phase_reply_reaches_gsd_s_plan_progress() {
        let root = tempfile::tempdir().unwrap();
        let stub = GsdStub::answering(root.path(), &[]);
        stub.script_init_execute_phase(
            r#"{"phase_found":true,"phase_dir":"p","plans":["07-02-PLAN.md"],"summaries":[],"incomplete_plans":["07-02-PLAN.md"]}"#,
        );

        let progress =
            devflow_core::plan_snapshot::read_progress(&stub.home(), root.path(), PhaseId::new(7))
                .unwrap();

        assert!(progress.is_incomplete("07-02-PLAN.md"));
    }
}
