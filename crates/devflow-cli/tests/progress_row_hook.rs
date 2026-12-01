//! Behavioural tests for the workspace-only pre-commit drop-in
//! `scripts/hooks/pre-commit.d/20-progress-row.sh` (#363, #381), which
//! refuses a commit that completes a phase (STATE.md newly records `Phase N
//! complete`, or a ROADMAP.md row for N newly reads Complete) while that
//! phase's `## Progress` row is not Complete and its VERIFICATION.md says
//! `status: passed`. Any other commit, GSD's verification commit included, is
//! not judged.
//!
//! Each test builds a scratch repository, commits a base before any hook is
//! installed, then installs a byte copy of the drop-in alone as the scratch
//! repository's `pre-commit` through `core.hooksPath`. The main hook's
//! gitleaks, bashism and worktree checks are not part of what these tests
//! prove, so the dispatcher is not installed. Every commit is a plain
//! `git commit`, the way any committer (an agent, gsd-tools, DevFlow's runner)
//! makes one. The must-trip case is the ROADMAP.md and 54-VERIFICATION.md of
//! commit 3807310 over its parent, vendored byte for byte as fixtures.
//!
//! Every spawned command gets a scratch `HOME` and `XDG_CONFIG_HOME`, no global
//! or system git config and no inherited repository-local `GIT_*` variable.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use devflow_core::test_support::write_executable;

const DROPIN: &str = "scripts/hooks/pre-commit.d/20-progress-row.sh";
const FIXTURES: &str = "crates/devflow-cli/tests/fixtures/progress-row";
const ROADMAP: &str = ".planning/ROADMAP.md";
const PHASE_54_VERIFICATION: &str = ".planning/phases/54-decision-triage/54-VERIFICATION.md";
const PHASE_54_IN_PROGRESS_ROW: &str = "| 54 | 16/16 | In Progress | — |";
const PHASE_54_COMPLETE_ROW: &str = "| 54 | 16/16 | Complete | 2026-11-27 |";
const REFUSAL: &str = ".planning/ROADMAP.md Progress row for phase 54 reads `In Progress` but its VERIFICATION.md is `status: passed`";
const FIX_LINE: &str = "set the row's status to Complete with its date in .planning/ROADMAP.md, stage it, and commit again";
const NOT_STARTED_541_ROW: &str = "| 54.1 | 0/0 | Not started | - |";
const IN_PROGRESS_541_ROW: &str = "| 54.1 | 3/7 | In Progress | - |";
const PHASE_541_VERIFICATION: &str = ".planning/phases/54.1-pause/54.1-VERIFICATION.md";
const PHASE_541_REFUSAL: &str = ".planning/ROADMAP.md Progress row for phase 54.1 reads `In Progress` but its VERIFICATION.md is `status: passed`";
const IN_PROGRESS_532_ROW: &str = "| 53.2. Older phase | 19/19 | In Progress | - |";
const PHASE_532_VERIFICATION: &str = ".planning/phases/53.2-older/53.2-VERIFICATION.md";
const PASSED_VERIFICATION: &str = "---\nphase: x\nstatus: passed\n---\n\n# Report\n";
const GAPS_VERIFICATION: &str = "---\nphase: x\nstatus: gaps_found\n---\n";
const AWK_REFUSAL: &str = "awk is required";
const STATE: &str = ".planning/STATE.md";
const STATE_EXECUTING_541: &str = "---\ngsd_state_version: \"1.0\"\ncurrent_phase: \"54.1\"\nstatus: executing\nstopped_at: Completed 54.1-05-PLAN.md\nlast_activity_desc: Phase 54.1 execution started\n---\n\n# Project State\n";
const STATE_VERIFYING_541: &str = "---\ngsd_state_version: \"1.0\"\ncurrent_phase: \"54.1\"\nstatus: verifying\nstopped_at: Completed 54.1-05-PLAN.md\nlast_activity_desc: Phase 54.1 execution started\n---\n\n# Project State\n";
const STATE_COMPLETED_541: &str = "---\ngsd_state_version: \"1.0\"\ncurrent_phase: \"54.2\"\nstatus: planning\nstopped_at: Phase 54.1 complete, ready to plan Phase 54.2\nlast_activity_desc: Phase 54.1 complete, transitioned to Phase 54.2\n---\n\n# Project State\n";
/// The 54.1 row as `roadmap.update-plan-progress` writes it (GSD pads the cell).
const UPDATED_541_ROW: &str = "| 54.1 | 7/7 | Complete    | 2026-11-30 |";
/// The one line 07a031f changed in ROADMAP.md, which left the Progress row stale.
const PLANS_COMPLETE_LINE: &str = "**Plans:** 7/7 plans complete";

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

/// A small ROADMAP whose `## Progress` table holds `row`, below another
/// phase-numbered table the rule must not read.
fn synthetic_roadmap(row: &str) -> String {
    format!(
        "# Roadmap\n\n| Phase | Name | Status |\n|---|---|---|\n| 54.1 | Pause | Not started |\n\n\
         ## Progress\n\n| Phase | Plans | Status | Completed |\n|---|---|---|---|\n{row}\n\n## Later\n"
    )
}

/// Symlinks, in a new scratch dir, to only the named tools, resolved from this
/// test's own `PATH`.
fn tools_dir(tools: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("create the tools dir");
    let path = std::env::var_os("PATH").unwrap_or_default();
    for tool in tools {
        let found = std::env::split_paths(&path)
            .map(|entry| entry.join(tool))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| panic!("`{tool}` is not on this test's PATH"));
        std::os::unix::fs::symlink(found, dir.path().join(tool)).expect("link a tool");
    }
    dir
}

/// A scratch repository with no hook installed until `install_hook`.
struct Fixture {
    scratch: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            scratch: tempfile::tempdir().expect("create scratch dir"),
        };
        let root = fixture.scratch.path();
        std::fs::create_dir_all(root.join("home/.config")).expect("create scratch home");
        let init = fixture
            .hermetic("git", root)
            .args(["init", "-q", "-b", "workspace/x", "repo"])
            .output()
            .expect("run git init");
        assert!(init.status.success(), "init repo: {}", describe(&init));
        fixture.git(&["config", "user.email", "test@example.com"]);
        fixture.git(&["config", "user.name", "test"]);
        fixture
    }

    /// A repository whose base commit holds the parent side of 3807310, with
    /// the drop-in installed after it.
    fn at_the_parent_of_3807310() -> Self {
        let fixture = Self::new();
        fixture.write(ROADMAP, &fixture_text("head-roadmap.md"));
        fixture.write(
            PHASE_54_VERIFICATION,
            &fixture_text("head-54-verification.md"),
        );
        fixture.commit_base();
        fixture.install_hook();
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.scratch.path().join("repo")
    }

    /// Commits everything written so far, before the hook is installed.
    fn commit_base(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "chore: base"]);
    }

    /// Installs a byte copy of the drop-in as the repository's only pre-commit.
    fn install_hook(&self) {
        let source = repo_root().join(DROPIN);
        let text = std::fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("read {}: {error}", source.display()));
        let hooks_dir = self.scratch.path().join("hook-checkout/scripts/hooks");
        std::fs::create_dir_all(&hooks_dir).expect("create the hook checkout");
        write_executable(&hooks_dir.join("pre-commit"), &text);
        self.git(&["config", "core.hooksPath", &hooks_dir.to_string_lossy()]);
    }

    /// A command that reads no git config or repository state from outside
    /// the scratch directory.
    fn hermetic(&self, program: &str, cwd: &Path) -> Command {
        let home = self.scratch.path().join("home");
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd)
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
            .hermetic("git", &self.repo())
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(out.status.success(), "git {args:?}: {}", describe(&out));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Runs `git commit <args>`, which runs the hook, without asserting success.
    fn commit(&self, args: &[&str]) -> Output {
        self.hermetic("git", &self.repo())
            .arg("commit")
            .args(args)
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

    /// Writes the staged side of 3807310 to the working tree.
    fn write_3807310(&self, roadmap: &str) {
        self.write(ROADMAP, roadmap);
        self.write(
            PHASE_54_VERIFICATION,
            &fixture_text("staged-54-verification.md"),
        );
    }
}

/// Asserts a commit was refused with `message` and left HEAD at `before`.
fn assert_refused(fixture: &Fixture, out: &Output, before: &str, message: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "the commit landed: {}",
        describe(out)
    );
    assert!(
        stderr.contains(message),
        "the refusal does not name {message:?}: {}",
        describe(out)
    );
    assert_eq!(fixture.head(), before, "HEAD moved on a refused commit");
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
fn the_files_of_3807310_are_refused() {
    let fixture = Fixture::at_the_parent_of_3807310();
    let before = fixture.head();
    fixture.write_3807310(&fixture_text("staged-roadmap.md"));
    fixture.git(&["add", "-A"]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_refused(&fixture, &out, &before, REFUSAL);
    assert_refused(&fixture, &out, &before, FIX_LINE);
}

#[test]
fn the_files_of_3807310_with_the_row_complete_pass() {
    let fixture = Fixture::at_the_parent_of_3807310();
    let before = fixture.head();
    let staged = fixture_text("staged-roadmap.md");
    assert_eq!(
        staged.matches(PHASE_54_IN_PROGRESS_ROW).count(),
        1,
        "the staged ROADMAP fixture does not hold the phase 54 row exactly once"
    );
    fixture.write_3807310(&staged.replace(PHASE_54_IN_PROGRESS_ROW, PHASE_54_COMPLETE_ROW));
    fixture.git(&["add", "-A"]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn an_in_progress_row_without_a_verification_passes() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(NOT_STARTED_541_ROW));
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", "-A"]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn a_missing_awk_refuses_the_commit_naming_awk() {
    let fixture = Fixture::at_the_parent_of_3807310();
    let before = fixture.head();
    fixture.write_3807310(&fixture_text("staged-roadmap.md"));
    fixture.git(&["add", "-A"]);
    let tools = tools_dir(&["git", "bash"]);

    let out = fixture
        .hermetic("git", &fixture.repo())
        .env("PATH", tools.path())
        .args(["commit", "-q", "-m", "x"])
        .output()
        .expect("run git commit");
    assert_refused(&fixture, &out, &before, AWK_REFUSAL);
}

#[test]
fn a_changed_row_outside_a_completion_commit_is_not_judged() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(NOT_STARTED_541_ROW));
    fixture.write(PHASE_541_VERIFICATION, PASSED_VERIFICATION);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.git(&["add", ROADMAP]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn a_pathspec_commit_is_judged_on_its_temporary_index() {
    let fixture = Fixture::at_the_parent_of_3807310();
    let before = fixture.head();
    fixture.write_3807310(&fixture_text("staged-roadmap.md"));

    let out = fixture.commit(&["-q", "-m", "x", "--", ROADMAP, PHASE_54_VERIFICATION]);
    assert_refused(&fixture, &out, &before, REFUSAL);
}

#[test]
fn a_pathspec_commit_of_another_file_is_not_judged_on_the_working_tree() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &fixture_text("head-roadmap.md"));
    fixture.write(
        PHASE_54_VERIFICATION,
        &fixture_text("head-54-verification.md"),
    );
    fixture.write("other.txt", "base\n");
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write_3807310(&fixture_text("staged-roadmap.md"));
    fixture.write("other.txt", "changed\n");

    let out = fixture.commit(&["-q", "-m", "x", "--", "other.txt"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn an_in_progress_row_with_gaps_found_passes() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(NOT_STARTED_541_ROW));
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(PHASE_541_VERIFICATION, GAPS_VERIFICATION);
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", "-A"]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn an_unchanged_older_row_is_not_judged() {
    let fixture = Fixture::new();
    fixture.write(
        ROADMAP,
        &synthetic_roadmap(&format!("{IN_PROGRESS_532_ROW}\n{NOT_STARTED_541_ROW}")),
    );
    fixture.write(PHASE_532_VERIFICATION, PASSED_VERIFICATION);
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(
        ROADMAP,
        &synthetic_roadmap(&format!("{IN_PROGRESS_532_ROW}\n{COMPLETE_541_ROW}")),
    );
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", "-A"]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

const PHASE_541_QUOTED_VERIFICATION: &str = ".planning/phases/54.1-café/54.1-VERIFICATION.md";
const COMPLETE_541_ROW: &str = "| 54.1 | 7/7 | Complete | 2026-11-30 |";

#[test]
fn a_stale_row_whose_verification_path_git_quotes_is_refused() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(NOT_STARTED_541_ROW));
    fixture.write(PHASE_541_QUOTED_VERIFICATION, PASSED_VERIFICATION);
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", ROADMAP, STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_refused(&fixture, &out, &before, PHASE_541_REFUSAL);
}

#[test]
fn a_verification_commit_passes() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(PHASE_541_QUOTED_VERIFICATION, GAPS_VERIFICATION);
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(PHASE_541_QUOTED_VERIFICATION, PASSED_VERIFICATION);
    fixture.write(STATE, STATE_VERIFYING_541);
    fixture.git(&["add", PHASE_541_QUOTED_VERIFICATION, STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn a_complete_row_whose_verification_path_git_quotes_passes() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(NOT_STARTED_541_ROW));
    fixture.write(PHASE_541_QUOTED_VERIFICATION, PASSED_VERIFICATION);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(COMPLETE_541_ROW));
    fixture.git(&["add", ROADMAP]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

/// A base holding the 54.1 row In Progress, a passed 54.1 report and a STATE.md
/// mid-execution, with the drop-in installed after it.
fn before_the_541_completion() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(PHASE_541_VERIFICATION, PASSED_VERIFICATION);
    fixture.write(STATE, STATE_EXECUTING_541);
    fixture.commit_base();
    fixture.install_hook();
    fixture
}

#[test]
fn a_completion_commit_that_leaves_the_row_stale_is_refused() {
    let fixture = before_the_541_completion();
    let before = fixture.head();
    let roadmap = synthetic_roadmap(IN_PROGRESS_541_ROW).replace(
        "## Later\n",
        &format!("## Later\n\n{PLANS_COMPLETE_LINE}\n"),
    );
    fixture.write(ROADMAP, &roadmap);
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", ROADMAP, STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_refused(&fixture, &out, &before, PHASE_541_REFUSAL);
    assert_refused(&fixture, &out, &before, FIX_LINE);
}

#[test]
fn a_completion_recorded_only_in_state_is_judged_on_the_indexed_roadmap() {
    let fixture = before_the_541_completion();
    let before = fixture.head();
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_refused(&fixture, &out, &before, PHASE_541_REFUSAL);
}

#[test]
fn a_completion_commit_after_update_plan_progress_passes() {
    let fixture = before_the_541_completion();
    let before = fixture.head();
    fixture.write(ROADMAP, &synthetic_roadmap(UPDATED_541_ROW));
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.git(&["add", ROADMAP, STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn a_completion_already_recorded_at_head_is_not_judged_again() {
    let fixture = Fixture::new();
    fixture.write(ROADMAP, &synthetic_roadmap(IN_PROGRESS_541_ROW));
    fixture.write(PHASE_541_VERIFICATION, PASSED_VERIFICATION);
    fixture.write(STATE, STATE_COMPLETED_541);
    fixture.commit_base();
    fixture.install_hook();
    let before = fixture.head();
    let restaged = STATE_COMPLETED_541.replace("status: planning", "status: executing");
    assert_ne!(
        restaged, STATE_COMPLETED_541,
        "the STATE text did not change"
    );
    fixture.write(STATE, &restaged);
    fixture.git(&["add", STATE]);

    let out = fixture.commit(&["-q", "-m", "x"]);
    assert_committed(&fixture, &out, &before);
}
