//! Behavioural tests for the workspace-only pre-commit drop-in
//! `scripts/hooks/pre-commit.d/30-nyquist-signoff.sh`, which refuses a staged
//! phase VALIDATION.md that ticks the `nyquist_compliant: true` sign-off box
//! while its frontmatter field is not `true`.
//!
//! Each test builds a scratch repository, commits a base before any hook is
//! installed, then installs a byte copy of the drop-in alone as the scratch
//! repository's `pre-commit` through `core.hooksPath`. Every commit is a plain
//! `git commit`. The must-trip case is the 54.1-VALIDATION.md of commit
//! 4e19ac9, and the must-pass case its hand-fixed version from 99afcd5, both
//! vendored byte for byte as fixtures.
//!
//! Every spawned command gets a scratch `HOME` and `XDG_CONFIG_HOME`, no global
//! or system git config and no inherited repository-local `GIT_*` variable.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use devflow_core::test_support::write_executable;

const DROPIN: &str = "scripts/hooks/pre-commit.d/30-nyquist-signoff.sh";
const FIXTURES: &str = "crates/devflow-cli/tests/fixtures/nyquist-signoff";
const VALIDATION: &str = ".planning/phases/54.1-pause-at-the-stage-boundary/54.1-VALIDATION.md";
const OTHER_PATH: &str = ".planning/notes/54.1-VALIDATION.md";
const REFUSAL: &str = ".planning/phases/54.1-pause-at-the-stage-boundary/54.1-VALIDATION.md ticks the `nyquist_compliant: true` sign-off but its frontmatter reads `nyquist_compliant: false`";
const ABSENT_REFUSAL: &str = ".planning/phases/54.1-pause-at-the-stage-boundary/54.1-VALIDATION.md ticks the `nyquist_compliant: true` sign-off but its frontmatter reads `nyquist_compliant: absent`";
const FIX_LINE: &str = "pre-commit: nyquist-signoff: set the frontmatter field to true, or untick the box, stage it, and commit again";
const TICKED_BOX: &str = "- [x] `nyquist_compliant: true` set in frontmatter";
const UNTICKED_BOX: &str = "- [ ] `nyquist_compliant: true` set in frontmatter";
const FALSE_FIELD: &str = "\nnyquist_compliant: false\n";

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

/// A repository with an empty base commit and the drop-in installed after it.
fn installed() -> Fixture {
    let fixture = Fixture::new();
    fixture.write("README.md", "base\n");
    fixture.commit_base();
    fixture.install_hook();
    fixture
}

/// Stages `text` at `rel` and commits it, returning HEAD before and the output.
fn commit_file(fixture: &Fixture, rel: &str, text: &str) -> (String, Output) {
    let before = fixture.head();
    fixture.write(rel, text);
    fixture.git(&["add", "-A"]);
    (before, fixture.commit(&["-q", "-m", "x"]))
}

/// The 4e19ac9 fixture with `from` replaced by `to`, which it holds exactly once.
fn edited_false_fixture(from: &str, to: &str) -> String {
    let text = fixture_text("signoff-ticked-field-false.md");
    assert_eq!(
        text.matches(from).count(),
        1,
        "the 4e19ac9 fixture does not hold {from:?} exactly once"
    );
    text.replace(from, to)
}

#[test]
fn the_files_of_4e19ac9_are_refused() {
    let fixture = installed();
    let (before, out) = commit_file(
        &fixture,
        VALIDATION,
        &fixture_text("signoff-ticked-field-false.md"),
    );
    assert_refused(&fixture, &out, &before, REFUSAL);
    assert_refused(&fixture, &out, &before, FIX_LINE);
}

#[test]
fn the_hand_fixed_file_of_99afcd5_passes() {
    let fixture = installed();
    let (before, out) = commit_file(
        &fixture,
        VALIDATION,
        &fixture_text("signoff-ticked-field-true.md"),
    );
    assert_committed(&fixture, &out, &before);
}

#[test]
fn an_unticked_signoff_with_a_false_field_passes() {
    let fixture = installed();
    let text = edited_false_fixture(TICKED_BOX, UNTICKED_BOX);
    let (before, out) = commit_file(&fixture, VALIDATION, &text);
    assert_committed(&fixture, &out, &before);
}

#[test]
fn a_ticked_signoff_with_no_field_is_refused_naming_absent() {
    let fixture = installed();
    let text = edited_false_fixture(FALSE_FIELD, "\n");
    let (before, out) = commit_file(&fixture, VALIDATION, &text);
    assert_refused(&fixture, &out, &before, ABSENT_REFUSAL);
}

#[test]
fn a_file_outside_a_phase_validation_path_is_not_judged() {
    let fixture = installed();
    let (before, out) = commit_file(
        &fixture,
        OTHER_PATH,
        &fixture_text("signoff-ticked-field-false.md"),
    );
    assert_committed(&fixture, &out, &before);
}
