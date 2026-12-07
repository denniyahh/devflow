//! The dirty flag `build.rs` embeds as `DEVFLOW_BUILD_DIRTY`, tested against a
//! temp repository through the same `build_dirty` module the build script
//! compiles, so no crate rebuild is needed (#453).

#[path = "../build_dirty.rs"]
mod build_dirty;

use std::path::Path;

use tempfile::TempDir;

/// Run `git` in `dir` with every redirecting variable scrubbed, returning its
/// stdout, or `None` on a non-zero exit, as `build.rs`'s `run_git` does.
fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let output = devflow_core::test_support::hermetic_command("git", dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to run git {args:?}: {e}"));
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn git(dir: &Path, args: &[&str]) {
    assert!(
        git_stdout(dir, args).is_some(),
        "git {args:?} failed in {}",
        dir.display()
    );
}

/// A repository holding one committed file, `a.txt`, and nothing else.
fn committed_repo() -> TempDir {
    let repo = TempDir::new().expect("create temp repo");
    let dir = repo.path();
    git(dir, &["init", "--quiet"]);
    git(dir, &["config", "user.name", "DevFlow Test"]);
    git(
        dir,
        &["config", "user.email", "devflow-test@example.invalid"],
    );
    std::fs::write(dir.join("a.txt"), "committed\n").expect("write a.txt");
    git(dir, &["add", "a.txt"]);
    git(dir, &["commit", "--quiet", "-m", "seed"]);
    repo
}

fn build_is_dirty(dir: &Path) -> bool {
    build_dirty::dirty_from(|args| git_stdout(dir, args))
}

#[test]
fn an_untracked_file_does_not_mark_the_build_dirty() {
    let repo = committed_repo();
    std::fs::write(repo.path().join("scratch.log"), "untracked\n").expect("write scratch.log");

    assert!(
        !build_is_dirty(repo.path()),
        "an untracked file marked the build dirty"
    );
}

#[test]
fn an_edited_tracked_file_marks_the_build_dirty() {
    let repo = committed_repo();
    std::fs::write(repo.path().join("a.txt"), "edited\n").expect("edit a.txt");

    assert!(
        build_is_dirty(repo.path()),
        "an edited tracked file left the build clean"
    );
}

#[test]
fn a_staged_new_file_marks_the_build_dirty() {
    let repo = committed_repo();
    std::fs::write(repo.path().join("b.txt"), "staged\n").expect("write b.txt");
    git(repo.path(), &["add", "b.txt"]);

    assert!(
        build_is_dirty(repo.path()),
        "a staged new file left the build clean"
    );
}

#[test]
fn a_directory_outside_any_git_repository_leaves_the_build_clean() {
    let outside = TempDir::new().expect("create temp dir");
    let dir = outside.path();
    let ceiling = dir.parent().expect("a temp dir has a parent");
    // `git_stdout`, with git barred from searching above the temp dir, so no
    // enclosing repository is found wherever TMPDIR is.
    let run = |args: &[&str]| {
        let output = devflow_core::test_support::hermetic_command("git", dir)
            .env("GIT_CEILING_DIRECTORIES", ceiling)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("failed to run git {args:?}: {e}"));
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };

    assert_eq!(
        run(build_dirty::DIRTY_STATUS_ARGS),
        None,
        "precondition: git must not find a repository"
    );
    assert!(
        !build_dirty::dirty_from(run),
        "a directory outside any git repository marked the build dirty"
    );
}
