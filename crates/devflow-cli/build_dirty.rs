//! The build's dirty flag, shared by two users: `build.rs`, which embeds it
//! as `DEVFLOW_BUILD_DIRTY`, and `tests/build_dirty_flag.rs`, which includes
//! this file through a `#[path]` module to test the flag in a temp repository
//! without rebuilding the crate.

/// The `git` arguments whose output decides the dirty flag: tracked files
/// only, since no build can contain an untracked file (D-10, #453).
pub const DIRTY_STATUS_ARGS: &[&str] = &["status", "--porcelain", "--untracked-files=no"];

/// Whether the working tree is dirty: `run` executes `git` with
/// [`DIRTY_STATUS_ARGS`] and returns its stdout, or `None` when git could not
/// run. Any non-blank output is dirty; `None` is clean, so missing git
/// metadata never fails the build (D-20, Phase 17d).
pub fn dirty_from(run: impl FnOnce(&[&str]) -> Option<String>) -> bool {
    run(DIRTY_STATUS_ARGS).is_some_and(|status| !status.trim().is_empty())
}
