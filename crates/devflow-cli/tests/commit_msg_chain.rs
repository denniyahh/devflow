//! Behavioural tests for the chain in `scripts/hooks/commit-msg` (#457).
//!
//! The repo's `core.hooksPath` hides the operator's global git hooks, so the
//! repo's commit-msg hook calls the global `core.hooksPath` commit-msg itself.
//! Every subject the local format check lets through, an exempt one or one
//! made under `DEVFLOW_ALLOW_ANY_COMMIT=1` included, must reach that global
//! guard; a subject the local check refuses stops before it.
//!
//! Each test builds a scratch repository whose local `core.hooksPath` holds a
//! byte copy of this checkout's commit-msg hook, and a scratch global git
//! config (`GIT_CONFIG_GLOBAL`) whose `core.hooksPath` names a stub global
//! hooks dir. Every spawned command gets a scratch `HOME` and
//! `XDG_CONFIG_HOME`, no system git config and no inherited repository-local
//! `GIT_*` variable.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use devflow_core::test_support::write_executable;

const HOOK: &str = "scripts/hooks/commit-msg";
const GLOBAL_REFUSAL_PREFIX: &str = "global guard refused: ";
const LOCAL_REFUSAL: &str = "commit-msg error: invalid commit message format.";
/// Name of the marker file a passing stub global hook writes beside itself.
const RAN_MARKER: &str = "ran";

/// A global hook that refuses every commit, naming the subject.
const REFUSING_STUB: &str =
    "#!/bin/sh\nprintf 'global guard refused: %s\\n' \"$(head -n 1 \"$1\")\" >&2\nexit 1\n";
/// A global hook that records it ran and lets the commit through.
const PASSING_STUB: &str = "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\nexit 0\n";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn describe(out: &Output) -> String {
    format!(
        "status {:?}, stdout {:?}, stderr {:?}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A scratch repository with the repo's commit-msg hook installed locally and
/// a stub global commit-msg hook named by the scratch global git config.
struct Fixture {
    scratch: tempfile::TempDir,
}

impl Fixture {
    fn new(global_stub: &str) -> Self {
        let fixture = Self {
            scratch: tempfile::tempdir().expect("create scratch dir"),
        };
        let root = fixture.scratch.path();
        std::fs::create_dir_all(root.join("home/.config")).expect("create scratch home");

        let global_hooks = fixture.global_hooks();
        std::fs::create_dir_all(&global_hooks).expect("create the global hooks dir");
        write_executable(&global_hooks.join("commit-msg"), global_stub);
        std::fs::write(
            fixture.gitconfig(),
            format!("[core]\n\thooksPath = {}\n", global_hooks.display()),
        )
        .expect("write the scratch global git config");

        let source = repo_root().join(HOOK);
        let text = std::fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("read {}: {error}", source.display()));
        let hooks = root.join("hooks");
        std::fs::create_dir_all(&hooks).expect("create the repo hooks dir");
        write_executable(&hooks.join("commit-msg"), &text);

        let init = fixture
            .hermetic(root)
            .args(["init", "-q", "-b", "feature/x", "repo"])
            .output()
            .expect("run git init");
        assert!(init.status.success(), "init repo: {}", describe(&init));
        fixture.git(&["config", "user.email", "test@example.com"]);
        fixture.git(&["config", "user.name", "test"]);
        fixture.git(&["config", "core.hooksPath", &hooks.to_string_lossy()]);
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.scratch.path().join("repo")
    }

    fn global_hooks(&self) -> PathBuf {
        self.scratch.path().join("global-hooks")
    }

    fn gitconfig(&self) -> PathBuf {
        self.scratch.path().join("gitconfig")
    }

    /// A git command that reads no git config or repository state from outside
    /// the scratch directory, with the scratch global config.
    fn hermetic(&self, cwd: &Path) -> Command {
        let home = self.scratch.path().join("home");
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", self.gitconfig())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("DEVFLOW_ALLOW_ANY_COMMIT");
        for name in devflow_core::test_support::REPO_LOCAL_GIT_VARS
            .iter()
            .chain(devflow_core::test_support::ALSO_REDIRECTING_GIT_VARS)
        {
            cmd.env_remove(name);
        }
        cmd
    }

    /// Runs a git command that must succeed and returns its trimmed stdout.
    fn git(&self, args: &[&str]) -> String {
        let out = self
            .hermetic(&self.repo())
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(out.status.success(), "git {args:?}: {}", describe(&out));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Runs an empty commit with `subject`, which runs the hooks, without
    /// asserting success.
    fn commit(&self, subject: &str, envs: &[(&str, &str)]) -> Output {
        self.hermetic(&self.repo())
            .args(["commit", "--allow-empty", "-q", "-m", subject])
            .envs(envs.iter().copied())
            .output()
            .expect("run git commit")
    }

    /// HEAD, or an empty string before the first commit.
    fn head(&self) -> String {
        let out = self
            .hermetic(&self.repo())
            .args(["rev-parse", "--verify", "-q", "HEAD"])
            .output()
            .expect("run git rev-parse");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn stub_ran(&self) -> bool {
        self.global_hooks().join(RAN_MARKER).exists()
    }
}

/// Asserts a commit was refused with `message` and left HEAD at `before`.
fn assert_refused(fixture: &Fixture, out: &Output, before: &str, message: &str) {
    assert!(
        !out.status.success(),
        "the commit landed: {}",
        describe(out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(message),
        "the refusal does not name {message:?}: {}",
        describe(out)
    );
    assert_eq!(fixture.head(), before, "HEAD moved on a refused commit");
}

#[test]
fn a_normal_subject_reaches_the_global_guard() {
    let fixture = Fixture::new(REFUSING_STUB);
    let before = fixture.head();

    let out = fixture.commit("fix: x", &[]);
    assert_refused(
        &fixture,
        &out,
        &before,
        &format!("{GLOBAL_REFUSAL_PREFIX}fix: x"),
    );
}

#[test]
fn an_exempt_fixup_subject_reaches_the_global_guard() {
    let fixture = Fixture::new(REFUSING_STUB);
    let before = fixture.head();

    let out = fixture.commit("fixup! x", &[]);
    assert_refused(
        &fixture,
        &out,
        &before,
        &format!("{GLOBAL_REFUSAL_PREFIX}fixup! x"),
    );
}

#[test]
fn an_allow_any_commit_override_still_reaches_the_global_guard() {
    let fixture = Fixture::new(REFUSING_STUB);
    let before = fixture.head();

    let out = fixture.commit("anything goes", &[("DEVFLOW_ALLOW_ANY_COMMIT", "1")]);
    assert_refused(
        &fixture,
        &out,
        &before,
        &format!("{GLOBAL_REFUSAL_PREFIX}anything goes"),
    );
}

#[test]
fn a_passing_global_guard_lets_an_exempt_subject_through() {
    let fixture = Fixture::new(PASSING_STUB);
    let before = fixture.head();

    let out = fixture.commit("fixup! x", &[]);
    assert!(
        out.status.success(),
        "the commit was refused: {}",
        describe(&out)
    );
    assert_ne!(
        fixture.head(),
        before,
        "HEAD did not move on a landed commit"
    );
    assert!(fixture.stub_ran(), "the global guard did not run");
}

#[test]
fn a_subject_the_local_check_refuses_never_reaches_the_global_guard() {
    let fixture = Fixture::new(PASSING_STUB);
    let before = fixture.head();

    let out = fixture.commit("bad subject", &[]);
    assert_refused(&fixture, &out, &before, LOCAL_REFUSAL);
    assert!(
        !fixture.stub_ran(),
        "the global guard ran on a subject the local check refused"
    );
}
