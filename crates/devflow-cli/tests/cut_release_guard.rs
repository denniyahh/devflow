//! Structural guards for the release-signing guard in `scripts/cut-release.sh`.
//!
//! `scripts/cut-release.sh` hand-cuts the release tag. Before `tag -s` it must
//! resolve `devflow.releaseSigningKey` and fail loudly when the key is unset or
//! its file is unreadable — otherwise `git config --get` returns empty and the
//! tag silently signs with whatever `user.signingkey` defaults to (the agent's
//! key, not the maintainer's) — the wrong-identity trap 999.104 catalogues.
//!
//! These tests assert on the script's *source*, in the same idiom as
//! `pre_push_signing_policy.rs` / `ci_parity_guards.rs`, rather than executing
//! it. Executing `cut-release.sh` would need a real remote, a merged PR, and a
//! real signing key; the properties that actually matter are statically
//! checkable and cost nothing to run on every build.

use std::path::{Path, PathBuf};

/// Cargo test binaries run with cwd = the crate dir; the script lives at the
/// repo root.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn script() -> String {
    read(&repo_root().join("scripts/cut-release.sh"))
}

/// The unset-key guard must run BEFORE the `tag -s` invocation. `git config
/// --get` on a missing key returns empty under `|| true`, so the guard is the
/// only thing standing between a silent wrong-identity signature and a loud
/// failure. (999.104.)
#[test]
fn unset_signing_key_fails_loudly_before_tagging() {
    let source = script();

    assert!(
        source.contains("devflow.releaseSigningKey is not set"),
        "cut-release.sh must print a 'devflow.releaseSigningKey is not set' \
         diagnostic when the key is unset"
    );

    // The `|| true` keeps `set -e` from aborting at the assignment before the
    // guard can explain itself (the same trap `pre_push_signing_policy.rs`
    // guards for the hook).
    let resolve_line = source
        .lines()
        .find(|l| l.contains("local release_key; release_key="))
        .expect("cut-release.sh must resolve devflow.releaseSigningKey via git config --get");
    assert!(
        resolve_line.contains("|| true"),
        "the release-key resolution must tolerate an unset key (`|| true`), \
         otherwise `set -e` aborts at the assignment and the guard never \
         explains itself\n  offending line: {}",
        resolve_line.trim()
    );

    // Ordering: the guard's `exit 1` must precede the `tag -s` line.
    let unset_guard = source
        .find("if [ -z \"$release_key\" ]")
        .expect("cut-release.sh must guard the unset-key case");
    let tag = source
        .find("tag -s")
        .expect("cut-release.sh must invoke tag -s");
    assert!(
        unset_guard < tag,
        "the unset-key guard must fire before `tag -s` so a missing key fails \
         loudly rather than silently signing with the wrong identity"
    );
}

/// An unreadable key file must fail just as loudly as an unset key — a present
/// but unreadable path would otherwise be handed to `git -c user.signingkey=`
/// and fail later (or worse, silently fall back).
#[test]
fn unreadable_key_file_fails_loudly() {
    let source = script();
    assert!(
        source.contains(r#"[ ! -r "$release_key_expanded" ]"#),
        "cut-release.sh must guard against an unreadable key file with a \
         readability test on the tilde-expanded path"
    );
    assert!(
        source.contains("points at an unreadable file"),
        "cut-release.sh must name the unreadable-file failure mode in its \
         diagnostic"
    );
}

/// The guard is additive: it must not change the sign invocation's format. The
/// deterministic `git -c user.signingkey=` override is what pins the maintainer
/// key to the tag.
#[test]
fn deterministic_override_is_preserved() {
    let source = script();
    assert!(
        source.contains(r#"git -c user.signingkey="$release_key_expanded""#),
        "the tag must still be signed with the resolved maintainer key via the \
         in-code `git -c user.signingkey=` override"
    );
}

/// The body of the shell function `name` in `source`: from its `name() {`
/// line to the first line that is exactly `}`.
fn function_body<'a>(source: &'a str, name: &str) -> &'a str {
    let header = format!("{name}() {{\n");
    let start = source
        .find(&header)
        .unwrap_or_else(|| panic!("cut-release.sh must define {name}()"))
        + header.len();
    let len = source[start..]
        .find("\n}\n")
        .unwrap_or_else(|| panic!("{name}() in cut-release.sh has no closing brace"));
    &source[start..start + len]
}

/// The release preflight left the runner in v4 (Phase 52, D-01/D-02): the
/// script's `check` and `verify` steps run the unpublished
/// `tools/release-preflight` workspace tool, and nothing in the script may
/// call the removed `devflow release --check`/`--verify` again.
#[test]
fn cut_release_runs_the_release_preflight_tool() {
    let source = script();

    assert!(
        function_body(&source, "step_check").contains("cargo run -q -p release-preflight -- check"),
        "step_check must run `cargo run -q -p release-preflight -- check`"
    );
    assert!(
        function_body(&source, "step_verify")
            .contains("cargo run -q -p release-preflight -- verify"),
        "step_verify must run `cargo run -q -p release-preflight -- verify`"
    );
    for removed in ["release --check", "release --verify"] {
        assert!(
            !source.contains(removed),
            "cut-release.sh must not call the removed `devflow {removed}`"
        );
    }
}

fn clean_cmd(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    for (k, _) in std::env::vars() {
        if k.starts_with("GIT_") && k != "GIT_EXEC_PATH" && k != "GIT_TRACE" {
            cmd.env_remove(&k);
        }
    }
    cmd
}

fn run_branch_step_with_commit(message: &str) -> String {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let root = dir.path();

    let git = |args: &[&str]| {
        let out = clean_cmd("git")
            .current_dir(root)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    git(&["init", "-b", "develop"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "tag.gpgsign", "false"]);

    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.2.3\"\n",
    )
    .expect("write Cargo.toml");
    std::fs::create_dir_all(root.join("scripts")).expect("mkdir scripts");
    std::fs::copy(
        repo_root().join("scripts/cut-release.sh"),
        root.join("scripts/cut-release.sh"),
    )
    .expect("copy cut-release.sh");

    git(&["add", "Cargo.toml", "scripts/cut-release.sh"]);
    git(&["commit", "-m", "chore: baseline"]);
    git(&["tag", "v1.2.3"]);

    std::fs::write(root.join("change.txt"), "changed\n").expect("write change");
    git(&["add", "change.txt"]);
    git(&["commit", "-m", message]);

    let out = clean_cmd("bash")
        .current_dir(root)
        .arg(root.join("scripts/cut-release.sh"))
        .arg("branch")
        .output()
        .expect("run cut-release.sh branch");
    assert!(
        out.status.success(),
        "cut-release.sh branch failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A breaking change declared only in a commit footer (`BREAKING CHANGE:` or
/// `BREAKING-CHANGE:`) must trigger a major bump, while prose mentioning
/// "BREAKING CHANGE" mid-sentence must stay a minor bump.
#[test]
fn breaking_change_footer_triggers_major_bump() {
    let footer_space = run_branch_step_with_commit(
        "feat(core): replace parser\n\nBREAKING CHANGE: removed legacy format",
    );
    assert!(
        footer_space.contains("detected major bump (target: v2.0.0"),
        "expected major bump for BREAKING CHANGE footer, got:\n{footer_space}"
    );

    let footer_hyphen = run_branch_step_with_commit(
        "feat(core): replace parser\n\nBREAKING-CHANGE: removed legacy format",
    );
    assert!(
        footer_hyphen.contains("detected major bump (target: v2.0.0"),
        "expected major bump for BREAKING-CHANGE footer, got:\n{footer_hyphen}"
    );

    let prose_only = run_branch_step_with_commit(
        "feat(core): document policy\n\nExplains when a BREAKING CHANGE footer is required.",
    );
    assert!(
        prose_only.contains("detected minor bump (target: v1.3.0"),
        "prose mentioning BREAKING CHANGE mid-line must not trigger major bump, got:\n{prose_only}"
    );
}
