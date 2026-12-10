//! Behavioural tests for the workspace-only phase close-out script
//! `scripts/close-phase.sh`: its `pr` and `finish` modes against a scratch origin, a
//! scratch main checkout on a workspace branch with a registered phase
//! worktree, and fake `gh`, `cargo`, `devflow` and `sleep` commands that log their
//! arguments and answer from files the test writes. The cut script is replaced
//! through `CLOSE_PHASE_CUTTER`.
//!
//! Every spawned command gets scratch `HOME`, `XDG_*`, no global or system git
//! config and no inherited repository-local `GIT_*` variable.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use devflow_core::test_support::{
    ALSO_REDIRECTING_GIT_VARS, REPO_LOCAL_GIT_VARS, write_executable,
};

const SCRIPT: &str = "scripts/close-phase.sh";
const SYNC_SCRIPT: &str = "scripts/sync-workspace.sh";
const PHASE: &str = "7.1";
const PHASE_BRANCH: &str = "feature/phase-7.1";
const PR_BRANCH: &str = "feature/phase-7.1-pr";
const VERIFICATION: &str = ".planning/phases/7.1-pause/7.1-VERIFICATION.md";
const ROADMAP: &str = ".planning/ROADMAP.md";
const ROADMAP_TEXT: &str =
    "# Roadmap\n\n### Phase 7.1: Pause thing\n\n**Goal**: Do the thing\n\n### Phase 8: Other\n";
const PRIOR_HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const STALE_VERSION: &str = "devflow 4.0.0 (0000000000000000000000000000000000000000, clean)";

const FAKE_GH: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/gh.log"
resolve() {
    case "$1" in
        @pr-tip) git -C "$FAKE_REPO" rev-parse refs/heads/feature/phase-7.1-pr ;;
        @develop) git -C "$FAKE_REPO" rev-parse refs/remotes/origin/develop ;;
        *) printf '%s\n' "$1" ;;
    esac
}
emit() {
    if [ -f "$FAKE_DIR/$1" ]; then resolve "$(cat "$FAKE_DIR/$1")"; fi
    return 0
}
case "$1 $2" in
    "pr list") emit gh-pr-list ;;
    "pr create")
        if [ -f "$FAKE_DIR/gh-pr-list-after-create" ]; then cp "$FAKE_DIR/gh-pr-list-after-create" "$FAKE_DIR/gh-pr-list"; fi
        echo https://example.invalid/pull/7 ;;
    "pr checks")
        case "$*" in
            *--watch*) exit 0 ;;
            *workflow,bucket*) emit gh-workflow-checks ;;
            *) emit gh-checks ;;
        esac ;;
    "pr view")
        case "$*" in
            *mergeCommit*) emit gh-view-merge ;;
            *headRefOid*) emit gh-view-head ;;
            *state*) emit gh-view-state ;;
        esac ;;
    "api "*)
        case "$*" in
            *check-runs*) emit gh-checkruns ;;
            *reviews*) emit gh-reviews ;;
            *rules/branches*) emit gh-rules ;;
            *repositories/*) emit gh-repo ;;
            *contents/*) emit gh-workflow-content ;;
        esac ;;
    *) echo "fake gh: unexpected arguments: $*" >&2; exit 2 ;;
esac
"#;

const FAKE_CARGO: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/cargo.log"
if [ "$1" = install ] && [ -f "$FAKE_DIR/cargo-updates" ]; then
    echo @head-clean > "$FAKE_DIR/devflow-version"
fi
"#;

const FAKE_DEVFLOW: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/devflow.log"
if [ "$1" = --version ]; then
    version="$(cat "$FAKE_DIR/devflow-version")"
    if [ "$version" = @head-clean ]; then
        echo "devflow 4.0.0 ($(git -C "$FAKE_REPO" rev-parse HEAD), clean)"
    else
        echo "$version"
    fi
fi
"#;

const FAKE_SLEEP: &str = "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> \"$FAKE_DIR/sleep.log\"\n";

const FAKE_CUTTER: &str = r#"#!/usr/bin/env bash
printf '%s|%s\n' "$PWD" "$*" >> "$FAKE_DIR/cutter.log"
if [ -f "$FAKE_DIR/cutter-replay" ]; then
    replayed="$(git commit-tree 'feature/phase-7.1^{tree}' -p 'feature/phase-7.1^' -m 'feat(7.1-01): phase work, replayed')"
    git branch -f feature/phase-7.1-pr "$replayed"
else
    git branch -f feature/phase-7.1-pr feature/phase-7.1
fi
if [ -f "$FAKE_DIR/cutter-out" ]; then cat "$FAKE_DIR/cutter-out"; fi
if [ -f "$FAKE_DIR/cutter-log-to-dir" ]; then
    log="$(cat "$FAKE_DIR/cutter-log-to-dir")"
    rm -f "$log" && mkdir "$log"
fi
if [ -f "$FAKE_DIR/cutter-exit" ]; then exit "$(cat "$FAKE_DIR/cutter-exit")"; fi
"#;

const PRE_PUSH_COUNTER: &str = r#"#!/bin/sh
cat > /dev/null
if [ -f "$FAKE_DIR/pre-push-exit" ]; then exit "$(cat "$FAKE_DIR/pre-push-exit")"; fi
echo pushed >> "$FAKE_DIR/push-count"
"#;

/// How long a `pr` run whose cut log is lost may take before the test calls it hung.
const LOST_LOG_RUN_LIMIT: Duration = Duration::from_secs(60);
/// `timeout` exits 124 when the limit expires and 137 when it has to SIGKILL.
const TIMEOUT_EXPIRED_CODES: [i32; 2] = [124, 137];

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

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Asserts the run failed and printed `needle` on stdout or stderr.
fn assert_refused(out: &Output, needle: &str) {
    assert!(
        !out.status.success(),
        "expected a refusal: {}",
        describe(out)
    );
    assert!(
        combined(out).contains(needle),
        "expected {needle:?} in: {}",
        describe(out)
    );
}

fn assert_succeeded(out: &Output) {
    assert!(out.status.success(), "expected success: {}", describe(out));
}

/// A scratch origin, main checkout on `workspace/x` and phase worktree, plus fakes.
struct Fixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    /// The phase branch's VERIFICATION.md carries `phase_status`; the workspace's copy says passed.
    fn new(phase_status: &str) -> Self {
        let scratch = tempfile::tempdir().expect("create scratch dir");
        let root = scratch.path().canonicalize().expect("canonicalize scratch");
        let fixture = Self {
            _scratch: scratch,
            root,
        };
        fixture.build_origin_and_repo();
        fixture.build_phase_branch(phase_status);
        fixture.build_fakes();
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn ctl_dir(&self) -> PathBuf {
        self.root.join("ctl")
    }

    fn worktree(&self) -> PathBuf {
        self.repo().join(".worktrees/phase-7.1")
    }

    fn build_origin_and_repo(&self) {
        std::fs::create_dir_all(self.root.join("home/.config")).expect("create scratch home");
        std::fs::create_dir_all(self.ctl_dir()).expect("create ctl dir");
        self.git_in(
            &self.root,
            &["init", "-q", "--bare", "-b", "develop", "origin.git"],
        );
        self.git_in(&self.root, &["init", "-q", "-b", "develop", "repo"]);
        let repo = self.repo();
        self.git_in(&repo, &["config", "user.email", "test@example.com"]);
        self.git_in(&repo, &["config", "user.name", "test"]);
        for script in [SCRIPT, SYNC_SCRIPT] {
            self.write(script, &read_repo_file(script));
        }
        self.write(ROADMAP, ROADMAP_TEXT);
        self.write(VERIFICATION, "---\nstatus: passed\n---\n");
        self.write("f.txt", "base\n");
        self.git_in(&repo, &["add", "-A"]);
        self.git_in(&repo, &["commit", "-q", "-m", "chore: base"]);
        let origin = self.root.join("origin.git");
        self.git_in(
            &repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        self.git_in(&repo, &["push", "-q", "origin", "develop"]);
        self.git_in(&repo, &["checkout", "-q", "-b", "workspace/x"]);
        std::fs::write(repo.join(".git/info/exclude"), ".worktrees/\n").expect("write exclude");
        let hooks = self.root.join("hooks");
        std::fs::create_dir_all(&hooks).expect("create hooks dir");
        write_executable(&hooks.join("pre-push"), PRE_PUSH_COUNTER);
        self.git_in(
            &repo,
            &["config", "core.hooksPath", &hooks.to_string_lossy()],
        );
    }

    fn build_phase_branch(&self, phase_status: &str) {
        let repo = self.repo();
        self.git_in(&repo, &["branch", PHASE_BRANCH]);
        self.git_in(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                ".worktrees/phase-7.1",
                PHASE_BRANCH,
            ],
        );
        let worktree = self.worktree();
        std::fs::write(worktree.join("phase.txt"), "phase work\n").expect("write phase work");
        std::fs::write(
            worktree.join(VERIFICATION),
            format!("---\nstatus: {phase_status}\n---\n"),
        )
        .expect("write phase verification");
        self.git_in(&worktree, &["add", "-A"]);
        self.git_in(
            &worktree,
            &["commit", "-q", "-m", "feat(7.1-01): phase work"],
        );
        self.git_in(
            &worktree,
            &[
                "notes",
                "--ref=external-review",
                "add",
                "-m",
                "lanes: codex",
                "HEAD",
            ],
        );
        self.git_in(
            &worktree,
            &[
                "push",
                "-q",
                "--no-verify",
                "origin",
                "refs/notes/external-review",
            ],
        );
    }

    fn build_fakes(&self) {
        let fakes = self.root.join("fakes");
        std::fs::create_dir_all(&fakes).expect("create fakes dir");
        for (name, body) in [
            ("gh", FAKE_GH),
            ("cargo", FAKE_CARGO),
            ("devflow", FAKE_DEVFLOW),
            ("sleep", FAKE_SLEEP),
            ("cutter", FAKE_CUTTER),
        ] {
            write_executable(&fakes.join(name), body);
        }
        self.ctl("gh-pr-list-after-create", "7");
        self.ctl("gh-view-head", "@pr-tip");
        self.ctl("gh-checks", "ci\tpass");
        self.ctl("gh-checkruns", "completed");
        self.ctl("devflow-version", STALE_VERSION);
    }

    /// Sets what a fake answers with (a file under the ctl dir).
    fn ctl(&self, name: &str, content: &str) {
        std::fs::write(self.ctl_dir().join(name), content).expect("write ctl file");
    }

    fn ctl_log(&self, name: &str) -> String {
        std::fs::read_to_string(self.ctl_dir().join(name)).unwrap_or_default()
    }

    fn log_lines(&self, name: &str) -> usize {
        self.ctl_log(name).lines().count()
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        std::fs::write(path, text).expect("write file");
    }

    /// A command that reads no config or repository state from outside the scratch directory.
    fn hermetic(&self, program: &str, cwd: &Path) -> Command {
        let home = self.root.join("home");
        let original_path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.root.join("fakes")).chain(std::env::split_paths(&original_path)),
        )
        .expect("join PATH");
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd)
            .env("PATH", path)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("FAKE_DIR", self.ctl_dir())
            .env("FAKE_REPO", self.repo())
            .env("CLOSE_PHASE_CUTTER", self.root.join("fakes/cutter"));
        for name in REPO_LOCAL_GIT_VARS.iter().chain(ALSO_REDIRECTING_GIT_VARS) {
            cmd.env_remove(name);
        }
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_CONFIG",
            "GIT_PREFIX",
        ] {
            cmd.env_remove(name);
        }
        cmd
    }

    fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let out = self
            .hermetic("git", dir)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(out.status.success(), "git {args:?}: {}", describe(&out));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.repo(), args)
    }

    fn run(&self, mode: &str) -> Output {
        self.hermetic("bash", &self.repo())
            .args([SCRIPT, mode, PHASE])
            .output()
            .expect("run close-phase.sh")
    }

    /// `run` bounded by `limit`: `timeout` signals the script's whole process group, so a
    /// `grep` it started dies with it. Panics when the bound expired.
    fn run_within(&self, mode: &str, limit: Duration) -> Output {
        let out = self
            .hermetic("timeout", &self.repo())
            .args(["--kill-after=5", &limit.as_secs().to_string(), "bash"])
            .args([SCRIPT, mode, PHASE])
            .output()
            .expect("run close-phase.sh under timeout");
        let code = out.status.code();
        assert!(
            !code.is_some_and(|c| TIMEOUT_EXPIRED_CODES.contains(&c)),
            "close-phase.sh {mode} did not finish within {limit:?}: cut_step read a lost cut.log back without end; {}",
            describe(&out)
        );
        out
    }

    /// The state dir's `cut.log`, created before the run so the script finds it in place.
    fn cut_log_path(&self) -> PathBuf {
        let state = self.state_dir();
        std::fs::create_dir_all(&state).expect("create state dir");
        state.join("cut.log")
    }

    /// Where the script keeps this phase's state, outside the repository.
    fn state_dir(&self) -> PathBuf {
        let hashed = self
            .hermetic("sh", &self.root)
            .args(["-c", "printf %s \"$1\" | sha256sum | cut -c1-12", "sh"])
            .arg(self.repo())
            .output()
            .expect("hash the repo path");
        let hash = String::from_utf8_lossy(&hashed.stdout).trim().to_owned();
        self.root
            .join("home/state/devflow-close-out")
            .join(hash)
            .join(PHASE)
    }

    /// Records a verified PR (what a successful `pr` run leaves) and sets gh to report it merged.
    fn record_merged_pr(&self, recorded_head: &str, reported_head: &str) {
        let state = self.state_dir();
        std::fs::create_dir_all(&state).expect("create state dir");
        let tip = self.git(&["rev-parse", PHASE_BRANCH]);
        std::fs::write(
            state.join("pr"),
            format!("number=7\nhead={recorded_head}\nphase_tip={tip}\n"),
        )
        .expect("write pr state");
        self.ctl("gh-view-state", "MERGED");
        self.ctl("gh-view-head", reported_head);
        self.ctl("gh-view-merge", "@develop");
    }

    fn cargo_updates_version(&self) {
        self.ctl("cargo-updates", "yes");
    }
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

#[test]
fn pr_refuses_when_the_phase_branch_verification_needs_a_human() {
    let fixture = Fixture::new("human_needed");
    let out = fixture.run("pr");
    assert_refused(&out, "status 'human_needed', expected 'passed'");
    assert!(
        fixture.ctl_log("cutter.log").is_empty(),
        "the cutter must not run: {}",
        describe(&out)
    );
}

#[test]
fn pr_runs_the_cutter_for_the_phase_when_verification_passed() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    let cutter_log = fixture.ctl_log("cutter.log");
    assert!(
        cutter_log.contains("--phase 7.1"),
        "cutter log {cutter_log:?}: {}",
        describe(&out)
    );
    assert!(
        cutter_log.contains(".worktrees/phase-7.1|"),
        "the cutter runs in the phase worktree: {cutter_log:?}"
    );
}

#[test]
fn pr_reads_a_passed_status_from_a_report_larger_than_a_pipe_buffer() {
    const PIPE_BUFFER_OVERRUN_BYTES: usize = 256 * 1024;
    let body = "evidence line\n".repeat(PIPE_BUFFER_OVERRUN_BYTES / "evidence line\n".len());
    let fixture = Fixture::new(&format!("passed\n---\n{body}"));
    let out = fixture.run("pr");
    let cutter_log = fixture.ctl_log("cutter.log");
    assert!(
        cutter_log.contains("--phase 7.1"),
        "a large passed report still reaches the cutter: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_on_a_skipped_commit_line_and_pushes_nothing() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    let out = fixture.run("pr");
    assert_refused(&out, "skipped abc1234 fix(x): y");
    assert!(
        !fixture.state_dir().join("cut.ok").exists(),
        "cut.ok must be absent"
    );
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_stops_on_a_skipped_commit_made_on_the_phase_branch() {
    let fixture = Fixture::new("passed");
    let phase_commit = fixture.git(&["rev-parse", "--short", PHASE_BRANCH]);
    let line = format!("  skipped {} fix(x): y", phase_commit.trim());
    fixture.ctl("cutter-out", &format!("{line}\n"));
    let out = fixture.run("pr");
    assert_refused(&out, &line);
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_ignores_a_skipped_commit_made_before_the_phase_forked() {
    let fixture = Fixture::new("passed");
    let fork = fixture.git(&["merge-base", "HEAD", PHASE_BRANCH]);
    let short = &fork.trim()[..7];
    fixture.ctl(
        "cutter-out",
        &format!("  skipped {short} chore: workspace history\n"),
    );
    let out = fixture.run("pr");
    assert!(
        fixture.state_dir().join("cut.ok").exists(),
        "an inherited workspace commit must not stop the cut: {}",
        describe(&out)
    );
}

#[test]
fn pr_rerun_refuses_a_pr_branch_it_did_not_approve() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    assert_refused(&fixture.run("pr"), "skipped abc1234");
    let out = fixture.run("pr");
    assert_refused(&out, "exists that this script did not approve");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_eq!(
        fixture.log_lines("cutter.log"),
        1,
        "the cutter must not run again"
    );
}

#[test]
fn pr_stops_when_the_pr_head_differs_from_the_local_pr_branch() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-pr-list", "7");
    fixture.ctl("gh-view-head", OTHER_HEAD);
    let out = fixture.run("pr");
    assert_refused(&out, "does not match local feature/phase-7.1-pr tip");
    assert!(!fixture.ctl_log("gh.log").contains("pr checks"));
}

#[test]
fn pr_fails_when_no_required_checks_are_reported() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-checks", "");
    assert_refused(&fixture.run("pr"), "no required checks");
}

#[test]
fn pr_fails_when_a_required_check_is_failing() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-checks", "ci\tfail");
    assert_refused(&fixture.run("pr"), "required checks not passing");
}

/// Asserts the `pr` run was refused for `needle` and pushed nothing.
fn assert_refused_before_push(fixture: &Fixture, out: &Output, needle: &str) {
    assert_refused(out, needle);
    assert_refused(out, "record-external-review");
    assert!(
        fixture.ctl_log("push-count").is_empty(),
        "nothing may be pushed: {}",
        describe(out)
    );
    assert!(!fixture.ctl_log("gh.log").contains("pr create"));
}

#[test]
fn pr_refuses_before_push_when_the_review_note_exists_only_locally() {
    let fixture = Fixture::new("passed");
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        ":refs/notes/external-review",
    ]);
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "origin has no refs/notes/external-review");
}

#[test]
fn pr_refuses_before_push_when_the_only_note_is_outside_the_pr_range() {
    let fixture = Fixture::new("passed");
    fixture.git(&["notes", "--ref=external-review", "remove", PHASE_BRANCH]);
    fixture.git(&[
        "notes",
        "--ref=external-review",
        "add",
        "-m",
        "lanes: codex",
        "develop",
    ]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "--force",
        "origin",
        "refs/notes/external-review",
    ]);
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "carries an external-review note on origin");
}

#[test]
fn pr_refuses_before_push_when_the_note_is_on_a_phase_commit_the_cut_replayed() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-replay", "");
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "carries an external-review note on origin");
}

#[test]
fn pr_pushes_when_a_pr_commit_carries_a_review_note_on_origin() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(&format!("External review: recorded on origin for {tip}")),
        "{}",
        describe(&out)
    );
    assert!(
        !fixture.ctl_log("push-count").is_empty(),
        "{}",
        describe(&out)
    );
}

/// Makes develop's rules require the org workflow `merge-guard`, whose check reports `bucket`.
fn require_merge_guard(fixture: &Fixture, bucket: &str) {
    fixture.ctl(
        "gh-rules",
        "1\t.github/workflows/merge-guard.yml\trefs/heads/main",
    );
    fixture.ctl("gh-repo", "org/merge-guard");
    fixture.ctl("gh-workflow-content", "bmFtZTogbWVyZ2UtZ3VhcmQK");
    fixture.ctl("gh-workflow-checks", bucket);
}

#[test]
fn pr_fails_when_a_ruleset_workflow_check_is_failing() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "fail");
    let out = fixture.run("pr");
    assert_refused(&out, "ruleset workflow 'merge-guard' is not passing");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("gh pr merge"));
}

#[test]
fn pr_fails_when_a_ruleset_workflow_never_reports_a_check() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "");
    let out = fixture.run("pr");
    assert_refused(&out, "ruleset workflow 'merge-guard' reported no check");
}

#[test]
fn pr_reports_a_passing_ruleset_workflow_before_the_merge_command() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "pass");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Ruleset workflow 'merge-guard' passed"),
        "{}",
        describe(&out)
    );
    assert!(stdout.contains("gh pr merge 7"), "{}", describe(&out));
}

#[test]
fn pr_prints_the_merge_command_for_the_head_without_running_it() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(&format!("gh pr merge 7 --merge --match-head-commit {tip}")),
        "{}",
        describe(&out)
    );
    let gh_log = fixture.ctl_log("gh.log");
    assert!(gh_log.contains("pr create"), "gh log {gh_log:?}");
    assert!(gh_log.contains("pr checks"), "gh log {gh_log:?}");
    assert!(!gh_log.contains("pr merge"), "gh log {gh_log:?}");
    assert!(!fixture.ctl_log("devflow.log").contains("discard"));
}

#[test]
fn finish_refuses_a_pr_that_is_not_merged() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.ctl("gh-view-state", "OPEN");
    assert_refused(&fixture.run("finish"), "PR #7 is OPEN, expected MERGED");
}

#[test]
fn finish_refuses_a_pr_merged_at_a_different_head() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, OTHER_HEAD);
    assert_refused(&fixture.run("finish"), "merged at head bbbb");
}

#[test]
fn finish_stops_on_a_merge_conflict_and_leaves_head_alone() {
    let fixture = Fixture::new("passed");
    let worktree = fixture.worktree();
    std::fs::write(worktree.join("f.txt"), "phase\n").expect("write phase f.txt");
    fixture.git_in(
        &worktree,
        &["commit", "-q", "-am", "feat(7.1-02): change f"],
    );
    fixture.write("f.txt", "workspace\n");
    fixture.git(&["commit", "-q", "-am", "chore: change f"]);
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let out = fixture.run("finish");
    assert_refused(&out, "conflicts in");
    assert!(combined(&out).contains("f.txt"), "{}", describe(&out));
    assert_eq!(
        fixture.git(&["rev-parse", "HEAD"]),
        head,
        "HEAD must not move"
    );
}

#[test]
fn finish_fails_when_the_installed_devflow_names_another_commit() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    let out = fixture.run("finish");
    assert_refused(&out, "installed devflow reports");
    assert!(combined(&out).contains(STALE_VERSION), "{}", describe(&out));
    assert_eq!(
        fixture.log_lines("cargo.log"),
        1,
        "the install must have run"
    );
}

#[test]
fn finish_passes_when_the_installed_devflow_already_names_head() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.ctl("devflow-version", "@head-clean");
    let out = fixture.run("finish");
    assert_succeeded(&out);
    assert!(
        combined(&out).contains("Install: skipped"),
        "{}",
        describe(&out)
    );
    assert_eq!(fixture.log_lines("cargo.log"), 0);
}

#[test]
fn finish_twice_merges_pushes_and_installs_only_once() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.cargo_updates_version();
    let before = fixture.git(&["rev-parse", "HEAD"]);
    assert_succeeded(&fixture.run("finish"));
    let merged = fixture.git(&["rev-parse", "HEAD"]);
    assert_ne!(merged, before, "the first run must merge the phase back");
    assert_eq!(fixture.log_lines("push-count"), 1);
    assert_eq!(fixture.log_lines("cargo.log"), 1);

    let second = fixture.run("finish");
    assert_succeeded(&second);
    assert_eq!(
        fixture.git(&["rev-parse", "HEAD"]),
        merged,
        "no second merge"
    );
    assert!(
        combined(&second).contains("Merge back: skipped"),
        "{}",
        describe(&second)
    );
    assert_eq!(fixture.log_lines("push-count"), 1, "no second push");
    assert_eq!(fixture.log_lines("cargo.log"), 1, "no second install");
}

#[test]
fn finish_dies_naming_a_failed_push_before_install() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.cargo_updates_version();
    fixture.ctl("pre-push-exit", "1");
    let out = fixture.run("finish");
    assert_refused(&out, "pushing workspace/x exited 1");
    assert_eq!(
        fixture.log_lines("cargo.log"),
        0,
        "no install after a failed push: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_before_push_when_the_cut_log_cannot_be_written() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    std::os::unix::fs::symlink("/dev/full", &cut_log).expect("link cut.log to /dev/full");
    let out = fixture.run_within("pr", LOST_LOG_RUN_LIMIT);
    assert_refused(&out, "could not write");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_stops_before_push_when_the_cut_log_cannot_be_created() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    std::fs::create_dir(&cut_log).expect("make cut.log a directory");
    let out = fixture.run_within("pr", LOST_LOG_RUN_LIMIT);
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "could not write");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_when_the_cutter_exits_non_zero() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: failed\n");
    fixture.ctl("cutter-exit", "3");
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "the cut exited 3");
}

#[test]
fn pr_proceeds_when_a_silent_cutter_exits_zero() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_eq!(
        fixture.log_lines("push-count"),
        1,
        "the push after the cut ran: {}",
        describe(&out)
    );
    let cut_log = std::fs::metadata(fixture.state_dir().join("cut.log")).expect("cut.log exists");
    assert_eq!(cut_log.len(), 0, "a silent step leaves an empty log");
}

#[test]
fn pr_stops_when_a_silent_cutter_exits_three() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-exit", "3");
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "the cut exited 3");
}

#[test]
fn pr_stops_when_the_cut_log_cannot_be_read_back() {
    // The cutter swaps cut.log for a directory once it has written: the directory stands
    // in for any log the script cannot read back after the cut exited 0.
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    fixture.ctl("cutter-log-to-dir", &cut_log.display().to_string());
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "could not read");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
}
