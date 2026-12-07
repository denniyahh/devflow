//! Behavioural tests proving the real `scripts/hooks/pre-commit` dispatcher
//! runs the workspace-only Progress-row drop-in
//! `scripts/hooks/pre-commit.d/20-progress-row.sh` (#363).
//!
//! `progress_row_hook.rs` installs the drop-in alone; these tests install this
//! checkout's whole `scripts/hooks` as a scratch repository's `core.hooksPath`,
//! so every commit goes through the dispatcher (protected-branch check,
//! bashism scanner, worktree guard, secret scan, then each drop-in in name
//! order), the way any committer (an agent, gsd-tools, DevFlow's runner) makes
//! one. The must-trip case is the ROADMAP.md and 54-VERIFICATION.md of commit
//! 3807310 over its parent, read from the fixtures `progress_row_hook.rs`
//! vendors. The control removes the drop-in from a scratch copy of the hooks
//! dir and shows the same files then land, so the refusal comes from the
//! drop-in through the dispatcher.
//!
//! Every spawned command gets a scratch `HOME` and `XDG_CONFIG_HOME`, no global
//! or system git config (so no machine-wide hook runs), no inherited
//! repository-local `GIT_*` variable, and a `PATH` of a stand-in `gitleaks`
//! that passes, then the system directories.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use devflow_core::test_support::write_executable;

const HOOKS: &str = "scripts/hooks";
const DROPIN_NAME: &str = "20-progress-row.sh";
/// The scripts the dispatcher finds beside its hooks dir when the hooks dir is
/// borrowed from another checkout.
const SIBLING_SCRIPTS: &[&str] = &["lint-plan-bashisms.sh", "lint-phase-worktree.sh"];
const FIXTURES: &str = "crates/devflow-cli/tests/fixtures/progress-row";
const ROADMAP: &str = ".planning/ROADMAP.md";
const PHASE_54_VERIFICATION: &str = ".planning/phases/54-decision-triage/54-VERIFICATION.md";
const PHASE_54_IN_PROGRESS_ROW: &str = "| 54 | 16/16 | In Progress | — |";
const PHASE_54_COMPLETE_ROW: &str = "| 54 | 16/16 | Complete | 2026-11-27 |";
const REFUSAL: &str = ".planning/ROADMAP.md Progress row for phase 54 reads `In Progress` but its VERIFICATION.md is `status: passed`";
/// The dispatcher's own line when a drop-in fails, naming the drop-in.
const DISPATCHER_DROPIN_FAILED: &str = "20-progress-row.sh' failed.";
/// The subject of commit 3807310.
const SUBJECT: &str = "docs(phase-54): complete phase execution";
/// Directories the hooks need (git, bash, awk, grep, sed), after the stand-in.
const SYSTEM_PATH: &str = "/usr/bin:/bin";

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

/// The text of one vendored fixture.
fn fixture_text(name: &str) -> String {
    let path = repo_root().join(FIXTURES).join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// Copies `source` to `dest` as an executable.
fn copy_executable(source: &Path, dest: &Path) {
    let text = std::fs::read_to_string(source)
        .unwrap_or_else(|error| panic!("read {}: {error}", source.display()));
    write_executable(dest, &text);
}

/// A scratch repository whose base commit holds the parent side of 3807310.
struct Fixture {
    scratch: tempfile::TempDir,
}

impl Fixture {
    fn at_the_parent_of_3807310() -> Self {
        let fixture = Self {
            scratch: tempfile::tempdir().expect("create scratch dir"),
        };
        let root = fixture.scratch.path();
        std::fs::create_dir_all(root.join("home/.config")).expect("create scratch home");
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).expect("create the stand-in bin dir");
        write_executable(&bin.join("gitleaks"), "#!/bin/sh\nexit 0\n");

        let init = fixture
            .hermetic(root)
            .args(["init", "-q", "-b", "workspace/x", "repo"])
            .output()
            .expect("run git init");
        assert!(init.status.success(), "init repo: {}", describe(&init));
        fixture.git(&["config", "user.email", "test@example.com"]);
        fixture.git(&["config", "user.name", "test"]);
        fixture.write(ROADMAP, &fixture_text("head-roadmap.md"));
        fixture.write(
            PHASE_54_VERIFICATION,
            &fixture_text("head-54-verification.md"),
        );
        fixture.git(&["add", "-A"]);
        fixture.git(&["commit", "-q", "-m", "chore: base"]);
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.scratch.path().join("repo")
    }

    /// Installs `hooks` as the repository's `core.hooksPath`.
    fn install_hooks(&self, hooks: &Path) {
        self.git(&["config", "core.hooksPath", &hooks.to_string_lossy()]);
    }

    /// A scratch copy of this checkout's hooks dir, with the scripts it finds
    /// beside it, minus the Progress-row drop-in.
    fn hooks_without_the_dropin(&self) -> PathBuf {
        let scripts = self.scratch.path().join("hook-copy/scripts");
        let hooks = scripts.join("hooks");
        let dropins = hooks.join("pre-commit.d");
        std::fs::create_dir_all(&dropins).expect("create the hooks copy");
        let source_scripts = repo_root().join("scripts");
        for name in SIBLING_SCRIPTS {
            copy_executable(&source_scripts.join(name), &scripts.join(name));
        }
        let source_hooks = repo_root().join(HOOKS);
        for entry in std::fs::read_dir(&source_hooks).expect("list the hooks dir") {
            let path = entry.expect("read a hooks dir entry").path();
            if path.is_file() {
                copy_executable(&path, &hooks.join(path.file_name().expect("a file name")));
            }
        }
        let mut copied_dropins = 0;
        for entry in std::fs::read_dir(source_hooks.join("pre-commit.d")).expect("list drop-ins") {
            let path = entry.expect("read a drop-in entry").path();
            let name = path.file_name().expect("a file name");
            if name != DROPIN_NAME {
                copy_executable(&path, &dropins.join(name));
                copied_dropins += 1;
            }
        }
        assert!(
            copied_dropins > 0,
            "the copy holds no other drop-in, so the dispatcher's drop-in loop is not exercised"
        );
        assert!(
            !dropins.join(DROPIN_NAME).exists(),
            "the Progress-row drop-in is still in the copy"
        );
        hooks
    }

    /// A git command that reads no git config or repository state from outside
    /// the scratch directory, with the stand-in gitleaks first on `PATH`.
    fn hermetic(&self, cwd: &Path) -> Command {
        let root = self.scratch.path();
        let home = root.join("home");
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd)
            .env(
                "PATH",
                format!("{}:{SYSTEM_PATH}", root.join("bin").display()),
            )
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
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

    /// Runs `git commit` with 3807310's subject, which runs the hooks, without
    /// asserting success.
    fn commit(&self) -> Output {
        self.hermetic(&self.repo())
            .args(["commit", "-q", "-m", SUBJECT])
            .output()
            .expect("run git commit")
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        std::fs::create_dir_all(path.parent().expect("a file path has a parent"))
            .expect("create parent dir");
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("write {rel}: {error}"));
    }

    /// Writes and stages the staged side of 3807310.
    fn stage_3807310(&self, roadmap: &str) {
        self.write(ROADMAP, roadmap);
        self.write(
            PHASE_54_VERIFICATION,
            &fixture_text("staged-54-verification.md"),
        );
        self.git(&["add", "-A"]);
    }
}

/// The staged ROADMAP of 3807310, checked to hold the phase 54 row once.
fn staged_roadmap() -> String {
    let staged = fixture_text("staged-roadmap.md");
    assert_eq!(
        staged.matches(PHASE_54_IN_PROGRESS_ROW).count(),
        1,
        "the staged ROADMAP fixture does not hold the phase 54 row exactly once"
    );
    staged
}

/// Asserts a commit landed and moved HEAD off `before`.
fn assert_committed(fixture: &Fixture, out: &Output, before: &str) {
    assert!(
        out.status.success(),
        "the commit was refused: {}",
        describe(out)
    );
    assert_ne!(
        fixture.head(),
        before,
        "HEAD did not move on a landed commit"
    );
}

#[test]
fn the_dispatcher_refuses_the_files_of_3807310() {
    let fixture = Fixture::at_the_parent_of_3807310();
    fixture.install_hooks(&repo_root().join(HOOKS));
    let before = fixture.head();
    fixture.stage_3807310(&staged_roadmap());

    let out = fixture.commit();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "the commit landed: {}",
        describe(&out)
    );
    assert!(
        stderr.contains(REFUSAL),
        "the refusal does not name the Progress row: {}",
        describe(&out)
    );
    assert!(
        stderr.contains(DISPATCHER_DROPIN_FAILED),
        "the dispatcher did not report the drop-in's failure: {}",
        describe(&out)
    );
    assert_eq!(fixture.head(), before, "HEAD moved on a refused commit");
}

#[test]
fn the_dispatcher_lets_the_files_of_3807310_with_the_row_complete_through() {
    let fixture = Fixture::at_the_parent_of_3807310();
    fixture.install_hooks(&repo_root().join(HOOKS));
    let before = fixture.head();
    fixture
        .stage_3807310(&staged_roadmap().replace(PHASE_54_IN_PROGRESS_ROW, PHASE_54_COMPLETE_ROW));

    let out = fixture.commit();
    assert_committed(&fixture, &out, &before);
}

#[test]
fn without_the_progress_row_dropin_the_dispatcher_lets_3807310_through() {
    let fixture = Fixture::at_the_parent_of_3807310();
    let hooks = fixture.hooks_without_the_dropin();
    fixture.install_hooks(&hooks);
    let before = fixture.head();
    fixture.stage_3807310(&staged_roadmap());

    let out = fixture.commit();
    assert_committed(&fixture, &out, &before);
}
