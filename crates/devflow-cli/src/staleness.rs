//! Build staleness/provenance (17d/18c, shaped by 18-06): deciding whether
//! the running `devflow` binary is stale relative to the tree under test
//! (the ancestry half of D-19's composite check plus the live dirty-tree
//! arm, CR-02/17-11), and enforcing that decision as a hard self-dogfood
//! block or a soft warning (D-17/D-18, 18c worktree-aware execution root).
//! Extracted mechanically (19-07, D-09 pure move) out of `main.rs` — every
//! function below is byte-identical to its pre-move body modulo an added
//! `pub(crate)` and adjusted `use` paths.

use devflow_core::events;
use devflow_core::git::git_command;
use devflow_core::state::State;
use std::path::Path;

use crate::CliError;

/// 45-02 (AUTO-02 / D-02): the directory prefix every Cargo workspace member
/// of DevFlow's own root manifest lives under (`crates/devflow-core`,
/// `crates/devflow-cli` — the same two paths `is_self_dogfood_workspace`
/// matches). The trailing separator is load-bearing, not cosmetic: it makes
/// this a path-SEGMENT prefix, so `crates-extras/foo/src/lib.rs` and
/// `vendor/crates/devflow-core/src/lib.rs` cannot satisfy it (T-45-10).
const WORKSPACE_MEMBER_PREFIX: &str = "crates/";

/// Whether the build embedded in `embedded_commit` is stale relative to
/// `execution_root`'s current `HEAD` — the tree where the code under test
/// actually lives (18c: the phase's worktree when one is set, else
/// `project_root` — see `enforce_build_staleness`) — the ancestry half of
/// D-19's composite definition. Per git's documented exit-code contract for
/// `merge-base --is-ancestor` (exit 0 = ancestor, exit 1 = not, other =
/// error/unknown commit — Pitfall 4), exit 1 is treated as definitively
/// Stale; any other outcome (including an empty `embedded_commit` — D-20:
/// absence of provenance is not staleness) is Indeterminate, never a false
/// block. WR-01 (17-06 gap closure): exit 0 alone is NOT sufficient for
/// Fresh — `merge-base --is-ancestor` also exits 0 when `embedded_commit` is
/// a STRICT ancestor of HEAD (HEAD moved forward since the build), which is
/// exactly the "committed new commits, forgot to rebuild" incident class
/// this fix closes. An EXACT match to the current HEAD commit is genuinely
/// Fresh; so, per 23g, is a strict-ancestor OR a genuinely divergent
/// (mutually non-ancestor) range whose committed diff touches no
/// build-affecting file (`ancestry_range_affects_build`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Staleness {
    Fresh,
    Stale,
    /// The embedded commit is a strict DESCENDANT of `execution_root`'s
    /// HEAD: the binary is newer than the source it drives. Not the
    /// "committed, forgot to rebuild" incident this gate exists to catch,
    /// so it never blocks — but it is still a build/source mismatch worth
    /// surfacing.
    Ahead,
    Indeterminate,
}

fn embedded_commit_is_stale(
    execution_root: &Path,
    embedded_commit: &str,
    workspace_scoped: bool,
) -> Staleness {
    if embedded_commit.is_empty() {
        return Staleness::Indeterminate;
    }
    let output = git_command(execution_root)
        .args(["merge-base", "--is-ancestor", embedded_commit, "HEAD"])
        .output();
    match output.map(|o| o.status.code()) {
        Ok(Some(0)) => match run_git_stdout(execution_root, &["rev-parse", "HEAD"]) {
            Some(head) if head.trim() == embedded_commit.trim() => Staleness::Fresh,
            Some(_) => {
                if ancestry_range_affects_build(execution_root, embedded_commit, workspace_scoped) {
                    Staleness::Stale
                } else {
                    Staleness::Fresh
                }
            }
            None => Staleness::Indeterminate,
        },
        // Exit 1 only says "not an ancestor" — which is true both for a
        // genuinely older/divergent commit AND for a descendant. Probe the
        // reverse direction to tell them apart, or an ahead build gets
        // reported as stale and hard-blocked.
        Ok(Some(1)) => {
            let reverse = git_command(execution_root)
                .args(["merge-base", "--is-ancestor", "HEAD", embedded_commit])
                .output();
            match reverse.map(|o| o.status.code()) {
                Ok(Some(0)) => Staleness::Ahead,
                // 23g (2026-07-26 acceptance-run false block): genuine
                // divergence — neither commit is an ancestor of the other —
                // is content-checked exactly like the strict-ancestor arm
                // above, reusing `ancestry_range_affects_build` verbatim. A
                // divergent range that touches nothing build-affecting
                // (e.g. only `.planning/` docs) must not hard-block.
                Ok(Some(1)) => {
                    if ancestry_range_affects_build(
                        execution_root,
                        embedded_commit,
                        workspace_scoped,
                    ) {
                        Staleness::Stale
                    } else {
                        Staleness::Fresh
                    }
                }
                _ => Staleness::Indeterminate,
            }
        }
        _ => Staleness::Indeterminate,
    }
}

/// 21d/D-07 (999.29), extended by 23g: whether the committed range between
/// `embedded_commit` and `execution_root`'s current `HEAD` touches at least
/// one build-affecting file — the content-aware narrowing of
/// `embedded_commit_is_stale`'s strict-ancestor arm AND (23g) its
/// divergent-lineage arm. DevFlow's own primary workflow commits docs
/// (`.planning/`) constantly; a docs-only commit must not re-arm a hard
/// block after every build, whether the resulting relationship is linear
/// staleness or genuine divergence. Reuses `affects_compiled_binary`
/// verbatim (D-07 — not forked or reimplemented). On any git failure,
/// returns `true` (fail toward Stale) so a git error is never a false Fresh
/// — mirrors `tree_has_modified_build_inputs`'s `None => Indeterminate`
/// posture, adapted here to "assume the worse outcome" since this helper
/// only returns a `bool`, not a tri-state.
///
/// 45-02 (AUTO-02): `workspace_scoped` is threaded straight through to
/// `affects_compiled_binary` — this helper applies no rule of its own.
fn ancestry_range_affects_build(
    execution_root: &Path,
    embedded_commit: &str,
    workspace_scoped: bool,
) -> bool {
    run_git_stdout(
        execution_root,
        &["diff", "--name-only", embedded_commit, "HEAD"],
    )
    .map(|out| {
        out.lines()
            .any(|line| affects_compiled_binary(line, workspace_scoped))
    })
    .unwrap_or(true)
}

/// Shell `git` in `project_root`, returning `None` on any failure (missing
/// binary, non-git directory, non-zero exit) — same argv-array idiom as
/// `build.rs`'s `run_git`.
pub(crate) fn run_git_stdout(project_root: &Path, args: &[&str]) -> Option<String> {
    let output = git_command(project_root).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).to_string())
}

/// The live half of D-19's composite staleness (CR-02, 17-11): whether
/// `execution_root`'s working tree — the tree where the code under test
/// actually lives (18c) — CURRENTLY has any tracked, modified file that can
/// change the compiled binary (`affects_compiled_binary`, reused from
/// 17-10 — not duplicated). No timestamp is available any more (`build.rs`
/// no longer embeds one — CR-02), so this cannot itself distinguish
/// "modified after the build" from "modified before the build, still
/// uncommitted"; combined with the build's own `build_dirty` flag in
/// `combined_staleness`, it distinguishes "built clean, source changed
/// since" (definitely Stale) from "built dirty, source still dirty"
/// (Indeterminate — cannot tell "same dirt" from "more dirt" without a
/// timestamp, Pitfall 4). Returns `None` when git itself is unavailable, so
/// the composite check falls back to the ancestry arm alone.
fn tree_has_modified_build_inputs(execution_root: &Path, workspace_scoped: bool) -> Option<bool> {
    let status = run_git_stdout(execution_root, &["status", "--porcelain"])?;
    if status.trim().is_empty() {
        return Some(false);
    }
    // WR-03: enumerate from `--porcelain` itself rather than `git ls-files -m`.
    // `ls-files -m` compares worktree-vs-INDEX, so a *staged* source edit
    // (`git add src/lib.rs`) reports nothing while porcelain reports `M `.
    // That fell through to the ancestry arm as Fresh, letting a stale binary
    // drive its own workspace — the exact false-evidence class this gate exists
    // to catch. Untracked files stay excluded, as under `ls-files -m`.
    Some(status.lines().any(|line| {
        porcelain_tracked_path(line)
            .is_some_and(|path| affects_compiled_binary(path, workspace_scoped))
    }))
}

/// The repo-relative path a `git status --porcelain` line refers to, or `None`
/// for untracked (`??`) entries. Porcelain v1 lines are `XY<space>PATH`, with
/// renames/copies rendered as `ORIG -> PATH`; the destination is the path that
/// exists in the worktree. Paths containing special characters are quoted by
/// git, so surrounding quotes are stripped.
///
/// 45-02 (REVIEWS finding 2, `./`-prefix sub-item — REJECTED with a reason
/// rather than implemented): a leading `./` is deliberately NOT stripped.
/// Neither producer feeding `affects_compiled_binary` emits one — `git status
/// --porcelain` and `git diff --name-only` both emit repo-relative paths
/// without a `./` prefix — so a stripping branch here would be speculative
/// code that no test could reach in the failing direction. Recorded so a
/// future reader does not re-raise it as an oversight.
fn porcelain_tracked_path(line: &str) -> Option<&str> {
    if line.len() < 4 || line.starts_with("??") {
        return None;
    }
    let path = &line[3..];
    let path = path.rsplit(" -> ").next().unwrap_or(path);
    Some(path.trim_matches('"'))
}

/// Whether a repo-relative path can change the compiled binary. The live
/// dirty-tree arm of the staleness check must consider ONLY these: a dirty
/// `CHANGELOG.md` or `.planning/` file says nothing about whether the
/// binary matches its source.
///
/// Found live — DevFlow's own `ChangelogAppend` hook dirtied `CHANGELOG.md`
/// during the Validate→Ship transition, which an unfiltered check read as
/// a stale build, hard-blocking Ship on a file the pipeline had just written.
///
/// 45-02 (AUTO-02 / D-02): `workspace_scoped` selects between two rules.
///
/// - `false` — every project DevFlow drives that is NOT DevFlow's own
///   workspace. The pre-Phase-45 rule, preserved byte-for-byte: any path
///   ending in `.rs`, or equal to / suffixed by a separator plus one of the
///   four build-affecting names. Standard Cargo layout keeps its sources in
///   `src/`, not `crates/`, so narrowing here would silently delete the
///   stale-build warning for every downstream project (T-45-11).
/// - `true` — DevFlow's own workspace, as decided by
///   `is_self_dogfood_workspace`, the only place a Stale verdict hard-BLOCKS
///   (D-18). Only Cargo workspace members (`WORKSPACE_MEMBER_PREFIX`) and the
///   four root build files can change the compiled binary, so
///   `.planning/spikes/foo/src/main.rs` — throwaway probe code no
///   `cargo build` of this workspace can reach — is no longer a build input.
///
/// **Fail direction.** This predicate fails toward Stale everywhere it is
/// uncertain: its callers treat a git failure as build-affecting
/// (`ancestry_range_affects_build`'s `unwrap_or(true)`) and an unreadable
/// tree as Indeterminate, never Fresh. The scoped branch deliberately trades
/// a narrower true-positive surface for eliminating the `.planning/spikes/`
/// false positive; the surface it gives up is limited to paths a `cargo
/// build` of this workspace cannot reach, so no give-up path can make a real
/// build stale. A narrowing that lost a reachable true positive would be
/// worse than the false positive it fixes (T-45-09, the Phase 16
/// false-evidence incident).
fn affects_compiled_binary(rel_path: &str, workspace_scoped: bool) -> bool {
    const BUILD_AFFECTING_FILES: [&str; 4] = [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "rust-toolchain.toml",
    ];

    if !workspace_scoped {
        // Pre-Phase-45 rule, unchanged. No parent-segment rejection here:
        // adding one would change behaviour for every non-DevFlow project,
        // which the zero-regression prohibition forbids.
        return rel_path.ends_with(".rs")
            || BUILD_AFFECTING_FILES
                .iter()
                .any(|name| rel_path == *name || rel_path.ends_with(&format!("/{name}")));
    }

    // 1. Reject any path carrying a parent-directory SEGMENT, evaluated
    //    first and unconditionally. `crates/../foo.rs` satisfies both halves
    //    of the prefix rule below, so without this it would classify as a
    //    workspace member while escaping the workspace entirely (T-45-10).
    //    Compared segment-wise, never via `str::contains`, which would also
    //    reject a legitimately-named file such as
    //    `crates/devflow-core/src/a..b.rs`.
    if rel_path.split('/').any(|segment| segment == "..") {
        return false;
    }

    // 2. The four root build files, by EXACT equality — a root `Cargo.toml`
    //    changes the build; `.planning/spikes/foo/Cargo.toml` does not.
    if BUILD_AFFECTING_FILES.contains(&rel_path) {
        return true;
    }

    // 2b. `.cargo/config.toml` sets rustflags, the linker and the default
    //     target: it changes the compiled binary without touching a single
    //     `.rs` file or manifest, so a build after editing it is genuinely
    //     stale. It is outside `crates/` and is not one of the four names,
    //     so both rules above miss it. Added to the SCOPED branch only —
    //     widening the unscoped rule would change behaviour for every
    //     downstream project DevFlow drives, which T-45-11's zero-regression
    //     prohibition forbids. The widening is in this predicate's stated
    //     fail direction (toward Stale), so it cannot mask a real staleness.
    if rel_path == ".cargo/config.toml" || rel_path == ".cargo/config" {
        return true;
    }

    // 3. Otherwise a workspace member: the prefix carries its own trailing
    //    separator, so this is a path-SEGMENT prefix — `crates-extras/` and
    //    `vendor/crates/` cannot satisfy it.
    rel_path.starts_with(WORKSPACE_MEMBER_PREFIX)
        && (rel_path.ends_with(".rs")
            || rel_path
                .rsplit('/')
                .next()
                .is_some_and(|last| BUILD_AFFECTING_FILES.contains(&last)))
}

/// D-19: composite staleness (CR-02, 17-11: the dirty-flag arm replaces the
/// old mtime arm; the ancestry arm below is unchanged). Evaluates
/// `execution_root` — the tree where the code under test actually lives
/// (18c). Decision table for the second signal, evaluated only once
/// ancestry alone hasn't already settled Stale:
///
/// | build was dirty | tree has modified build inputs now | result |
/// |---|---|---|
/// | `false` | yes | **Stale** — built clean, source changed since (CR-02) |
/// | `true` | yes | **Indeterminate** — can't distinguish "same dirt" from |
/// |         |     | "more dirt" without a timestamp; warn, never block |
/// |         |     | (Pitfall 4) |
/// | either | no | fall through to the ancestry result unchanged |
fn combined_staleness(
    execution_root: &Path,
    embedded_commit: &str,
    build_dirty: bool,
    workspace_scoped: bool,
) -> Staleness {
    let ancestry = embedded_commit_is_stale(execution_root, embedded_commit, workspace_scoped);
    if ancestry == Staleness::Stale {
        return Staleness::Stale;
    }
    match tree_has_modified_build_inputs(execution_root, workspace_scoped) {
        Some(true) if build_dirty => Staleness::Indeterminate,
        Some(true) => Staleness::Stale,
        _ => ancestry,
    }
}

/// D-17: whether `project_root` IS the DevFlow workspace itself (as opposed
/// to some other project being driven by a devflow binary) — deterministic,
/// offline, no config. Scans the `members = [...]` array of the root
/// `Cargo.toml` for BOTH exact member-path strings, never a package `name`
/// (the CLI crate's package is named `devflow`, not `devflow-cli` — a name
/// match would never fire on the incident workspace; review consensus #2 +
/// Plan 05 MEDIUM OpenCode). No TOML parser is used here: locating the
/// `members` array's bounds first, then scanning within it, is the
/// sanctioned middle ground and is unlikely to false-positive on an
/// unrelated project.
fn is_self_dogfood_workspace(project_root: &Path) -> bool {
    let Ok(contents) = std::fs::read_to_string(project_root.join("Cargo.toml")) else {
        return false;
    };
    // WR-05: anchor on the `members` KEY, not the first substring hit.
    // `default-members` contains `members`, so a bare `find` would scan that
    // array instead and silently degrade the self-dogfood hard block to a
    // warning the moment the root manifest gains a `default-members` key
    // above `members`.
    let Some(members_start) = contents.match_indices("members").find_map(|(idx, _)| {
        let preceded_by_ident = contents[..idx]
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-');
        (!preceded_by_ident).then_some(idx)
    }) else {
        return false;
    };
    let rest = &contents[members_start..];
    let Some(open_rel) = rest.find('[') else {
        return false;
    };
    let after_open = &rest[open_rel + 1..];
    let Some(close_rel) = after_open.find(']') else {
        return false;
    };
    let members = &after_open[..close_rel];
    // WR-02: compare each array element for exact equality rather than
    // substring-matching the whole array. `str::contains` would classify a
    // workspace whose members are `crates/devflow-core-extras` /
    // `crates/devflow-cli-plugin` as self-dogfood, and self-dogfood + Stale
    // hard-blocks the pipeline — the one outcome this must never inflict on
    // an unrelated project.
    let has_member = |wanted: &str| {
        members
            .split(',')
            .any(|entry| entry.trim().trim_matches(['"', '\'']).trim() == wanted)
    };
    has_member("crates/devflow-core") && has_member("crates/devflow-cli")
}

/// The outcome of the self-dogfood staleness gate (D-18): `Block` only when
/// the project IS DevFlow's own workspace AND its build is confirmed Stale —
/// everything else (an ordinary project, or an Indeterminate result on any
/// project, Pitfall 4) only warns or is silent. Kept pure so the
/// self-dogfood-blocks vs. ordinary-warns split is directly unit-testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StalenessOutcome {
    Block,
    Warn,
    Ok,
}

fn staleness_outcome(is_self_dogfood: bool, staleness: Staleness) -> StalenessOutcome {
    match (is_self_dogfood, staleness) {
        (true, Staleness::Stale) => StalenessOutcome::Block,
        (false, Staleness::Stale) => StalenessOutcome::Warn,
        (_, Staleness::Ahead) => StalenessOutcome::Warn,
        (_, Staleness::Indeterminate) => StalenessOutcome::Warn,
        (_, Staleness::Fresh) => StalenessOutcome::Ok,
    }
}

/// D-17/D-18/D-19 (17d), execution_root (18c): the self-dogfood
/// build-staleness gate, called from `launch_stage` before
/// `monitor::spawn_monitor`. A Stale build against DevFlow's OWN workspace
/// is a hard block — deliberately NOT an approvable gate, because approving
/// it would reintroduce the exact Phase 16 false-evidence incident — but it
/// is never SILENT: notify + an event fire before the blocking error is
/// returned, so an unattended cron run still sees it (reconciling D-15's
/// never-silent idiom with D-18's hard block). An Indeterminate or Ahead
/// result on DevFlow's own workspace only warns and proceeds; an ordinary
/// project proceeds with no output at all (OPS-03).
///
/// 18c: ancestry/dirty-tree checks run against `execution_root` — the
/// phase's worktree when `state.worktree_path` is set, else `project_root`
/// — because that is the tree where the code under test actually lives.
/// Evaluating a worktree-based phase against `project_root` alone is Round
/// 4 CR-01's root cause: a binary behind the worktree branch can still be a
/// descendant of `project_root`'s HEAD and misclassify `Ahead` (warn only).
///
/// `is_self_dogfood_workspace` deliberately stays anchored on `project_root`
/// (Assumption A3, 18-RESEARCH.md Pitfall 4): it answers "is this workspace
/// DevFlow's own repo at all", not "is the binary stale relative to tree X"
/// — DevFlow's bookkeeping (`.planning/`, `.devflow/`) always lives in the
/// main checkout even when execution does not, and `events::emit` keeps
/// writing there too. A git worktree shares the same tracked files as the
/// commit it is checked out to, so in practice both roots agree; the
/// residual risk is a PLAN that modified the root `Cargo.toml`'s `members`
/// array on the feature branch mid-flight, making the two roots disagree.
pub(crate) fn enforce_build_staleness(
    project_root: &Path,
    state: &State,
    embedded_commit: &str,
    build_dirty: bool,
) -> Result<(), CliError> {
    enforce_build_staleness_to(
        &mut std::io::stderr(),
        project_root,
        state,
        embedded_commit,
        build_dirty,
    )
}

/// [`enforce_build_staleness`] with its operator output sent to `out`
/// instead of stdout, so a test can assert what the operator sees.
fn enforce_build_staleness_to(
    out: &mut dyn std::io::Write,
    project_root: &Path,
    state: &State,
    embedded_commit: &str,
    build_dirty: bool,
) -> Result<(), CliError> {
    let execution_root = state.worktree_path.as_deref().unwrap_or(project_root);
    // 45-02 (AUTO-02): this ordering is now LOAD-BEARING — `self_dogfood` is
    // no longer only the Block-vs-Warn selector, it is also the
    // `workspace_scoped` flag threaded down into `affects_compiled_binary`,
    // so it must be computed BEFORE `combined_staleness`, not after.
    //
    // `is_self_dogfood_workspace` deliberately stays anchored on
    // `project_root`, NOT `execution_root` — the reorder must not quietly
    // change which root decides the scope. The reason is unchanged and
    // documented above (Assumption A3): it answers "is this workspace
    // DevFlow's own repo at all", which is a property of the main checkout's
    // root manifest, not of whichever tree the code under test lives in.
    let self_dogfood = is_self_dogfood_workspace(project_root);
    let staleness = combined_staleness(execution_root, embedded_commit, build_dirty, self_dogfood);
    match staleness_outcome(self_dogfood, staleness) {
        StalenessOutcome::Block => {
            let message = format!(
                "self-dogfood stale build blocked for stage {}: a build-relevant file \
                 (.rs/Cargo.toml/Cargo.lock/build.rs/rust-toolchain.toml) changed in {}'s \
                 tracked source since this devflow binary was built, or its embedded commit \
                 is not an ancestor of current HEAD at all — rebuild devflow before driving \
                 its own workspace (D-18; the Phase 16 false-evidence incident){}",
                state.stage,
                execution_root.display(),
                if state.worktree_path.is_some() {
                    " — evaluated against this phase's WORKTREE HEAD, not the main checkout; \
                     rebuild and reinstall the binary before resuming"
                } else {
                    ""
                }
            );
            crate::gate_notify::fire(state.phase, state.stage, &message, true, None, &|| false);
            // WR-02 (18-fix): `message` embeds `execution_root.display()` —
            // an absolute filesystem path (and, on a typical Linux/macOS
            // path, the operator's OS username). `fire_gate_notify` and the
            // returned `Err` below are the only places that path-bearing
            // string is allowed to reach — `events::emit` persists to
            // `.devflow/events.jsonl`, which `OPERATIONS.md` advertises as
            // safe to "tail from any tool", so it must never carry a path.
            // A bare, path-free label plus the two structured facts an
            // operator actually needs (which stage, and whether a worktree
            // was involved) are enough to explain the event without leaking
            // anything.
            events::emit(
                project_root,
                state.phase,
                "self_dogfood_stale_blocked",
                serde_json::json!({
                    "stage": state.stage.to_string(),
                    "reason": "stale_build_blocked",
                    "worktree": state.worktree_path.is_some(),
                }),
            );
            Err(CliError::Message(message))
        }
        // OPS-03: the provenance of the devflow binary is only news on
        // DevFlow's own checkout. An ordinary project proceeds silently; the
        // warn path never emitted an event, so there is none to keep.
        StalenessOutcome::Warn if !self_dogfood => Ok(()),
        StalenessOutcome::Warn => {
            // Best-effort operator output: a closed stdout must not turn a
            // warn-and-proceed verdict into a failure.
            let _ = writeln!(
                out,
                "warning: build provenance staleness check did not confirm a fresh build for \
                 stage {} — proceeding (only DevFlow's own workspace is ever hard-blocked, D-18)",
                state.stage
            );
            Ok(())
        }
        StalenessOutcome::Ok => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline_launch::launch_stage_inner;
    use crate::test_support::*;
    use devflow_core::mode::Mode;
    use devflow_core::phase_id::PhaseId;
    use devflow_core::stage::Stage;
    use devflow_core::state::AgentKind;
    use devflow_core::workflow;
    use std::path::PathBuf;

    // -----------------------------------------------------------------
    // 27-01 (D-03): run_git_stdout holds under a hostile GIT_DIR
    // -----------------------------------------------------------------

    /// D-03: `run_git_stdout` produces correct answers under a hostile
    /// `GIT_DIR` where it previously did not. Proven the same way
    /// `devflow_core::git`'s own hostile-`GIT_DIR` tests prove it (no
    /// process-global env mutation, Rust 2024 `unsafe`/unsound — Phase 25
    /// D-14): (a) a real spawn of the exact argv `run_git_stdout` issues,
    /// through the scrubbed `devflow_core::git::git_command`, with a
    /// foreign `GIT_DIR` chained on top of the scrub (hostile injection
    /// applied on top, the strongest form of the claim — `--show-toplevel`
    /// is immune via its own `GIT_WORK_TREE`-absent fallback to cwd), still
    /// resolves `root`; (b) the actual production function, called
    /// normally with nothing re-adding `GIT_DIR` afterward, returns the
    /// same answer.
    #[test]
    fn run_git_stdout_ignores_a_hostile_git_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        let foreign = tempfile::tempdir().unwrap();
        let foreign_root = foreign.path();
        assert!(
            devflow_core::test_support::git_command(foreign_root)
                .args(["init", "-q"])
                .output()
                .unwrap()
                .status
                .success(),
            "git init failed in foreign repo"
        );

        // (a) the exact argv run_git_stdout issues, spawned through the
        // scrubbed constructor with a hostile GIT_DIR chained on top.
        let output = git_command(root)
            .args(["rev-parse", "--show-toplevel"])
            .env("GIT_DIR", foreign_root.join(".git"))
            .output()
            .expect("spawn git");
        let resolved = std::fs::canonicalize(String::from_utf8_lossy(&output.stdout).trim())
            .expect("canonicalize resolved toplevel");
        let expected = std::fs::canonicalize(root).expect("canonicalize root");
        assert_eq!(
            resolved, expected,
            "the argv run_git_stdout issues must resolve root even with a foreign GIT_DIR set"
        );

        // (b) the actual production function returns the same answer.
        let via_run_git_stdout = run_git_stdout(root, &["rev-parse", "--show-toplevel"])
            .expect("run_git_stdout must succeed");
        let resolved_prod = std::fs::canonicalize(via_run_git_stdout.trim())
            .expect("canonicalize run_git_stdout's result");
        assert_eq!(resolved_prod, expected);
    }

    /// D-17: matches only when BOTH exact member paths appear inside the
    /// `members = [...]` array — never a package `name` match.
    #[test]
    fn is_self_dogfood_workspace_matches_both_member_paths_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n]\n",
        )
        .unwrap();
        assert!(is_self_dogfood_workspace(root));

        let name_only = tempfile::tempdir().unwrap();
        std::fs::write(
            name_only.path().join("Cargo.toml"),
            "[package]\nname = \"devflow-cli\"\n",
        )
        .unwrap();
        assert!(
            !is_self_dogfood_workspace(name_only.path()),
            "a package NAME match must never fire — the CLI package is named `devflow`"
        );

        let partial = tempfile::tempdir().unwrap();
        std::fs::write(
            partial.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\"]\n",
        )
        .unwrap();
        assert!(!is_self_dogfood_workspace(partial.path()));

        let missing = tempfile::tempdir().unwrap();
        assert!(!is_self_dogfood_workspace(missing.path()));
    }

    /// WR-02: member paths that merely *contain* the real member names must
    /// not classify an unrelated workspace as self-dogfood — that combination
    /// hard-blocks the project's entire pipeline when its build reads Stale.
    #[test]
    fn is_self_dogfood_workspace_requires_exact_member_paths_not_substrings() {
        let lookalike = tempfile::tempdir().unwrap();
        std::fs::write(
            lookalike.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core-extras\",\n    \"crates/devflow-cli-plugin\",\n]\n",
        )
        .unwrap();
        assert!(
            !is_self_dogfood_workspace(lookalike.path()),
            "`devflow-core-extras`/`devflow-cli-plugin` are not the real members — \
             a substring match here would hard-block an unrelated project"
        );

        let prefixed = tempfile::tempdir().unwrap();
        std::fs::write(
            prefixed.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"vendor/crates/devflow-core\",\n    \"vendor/crates/devflow-cli\",\n]\n",
        )
        .unwrap();
        assert!(
            !is_self_dogfood_workspace(prefixed.path()),
            "vendored copies at a different path are not DevFlow's own workspace"
        );
    }

    /// AUTO-02 / T-45-09 + T-45-10: only this workspace's members and root
    /// build inputs may make its own binary stale. The FALSE table carries
    /// the safety cost of each miss: a false positive here hard-blocks an
    /// unattended DevFlow run on source `cargo build` cannot reach.
    #[test]
    fn affects_compiled_binary_in_workspace_scope_accepts_only_members_and_root_build_files() {
        for path in [
            "crates/devflow-core/src/lib.rs",
            "crates/devflow-cli/src/main.rs",
            "crates/devflow-core/Cargo.toml",
            "crates/devflow-cli/build.rs",
            "Cargo.toml",
            "Cargo.lock",
            "build.rs",
            "rust-toolchain.toml",
        ] {
            assert!(
                affects_compiled_binary(path, true),
                "workspace build input {path:?} must remain build-affecting, or a stale binary \\
                 can report green against its own source"
            );
        }

        for (path, cost) in [
            (
                ".planning/spikes/foo/Cargo.toml",
                "a spike manifest false positive hard-blocks probe-only work",
            ),
            (
                ".planning/spikes/foo/src/main.rs",
                "a spike source false positive hard-blocks probe-only work",
            ),
            (
                ".planning/45-PLAN.md",
                "a planning-document false positive blocks an unattended phase",
            ),
            (
                "vendor/crates/devflow-core/src/lib.rs",
                "a vendored substring match blocks code outside this workspace",
            ),
            (
                "crates-extras/foo/src/lib.rs",
                "a near-prefix match blocks a non-member crate",
            ),
            (
                "crates/../foo.rs",
                "a parent-segment escape must not bypass the workspace boundary",
            ),
            (
                "README.md",
                "documentation must not make the binary appear stale",
            ),
            (
                "CHANGELOG.md",
                "release notes must not make the binary appear stale",
            ),
            (
                "docs/guides/quickstart.md",
                "guide edits must not hard-block a dogfood run",
            ),
            (
                "scripts/hooks/pre-push",
                "a hook outside Cargo members must not hard-block the run",
            ),
            (
                "src/main.rs",
                "the standard-Cargo-layout path is outside this workspace's members",
            ),
        ] {
            assert!(
                !affects_compiled_binary(path, true),
                "{cost}: {path:?} must not classify as a workspace build input"
            );
        }

        assert!(
            affects_compiled_binary("crates/devflow-core/src/a..b.rs", true),
            "a filename containing two dots is not a parent-directory segment; substring \\
             matching would incorrectly discard a real workspace source file"
        );
    }

    /// T-45-11: the scoped rule must not change what DevFlow reports for
    /// downstream projects, whose conventional Cargo layout uses `src/`.
    /// codex + agy (external review, 2026-09-02, CR-45-05): `.cargo/config.toml`
    /// sets rustflags, the linker and the default target — it changes the
    /// compiled binary without touching a `.rs` file or any of the four
    /// manifest names, and it lives outside `crates/`, so both the prefix
    /// rule and the exact-name rule missed it. That is the UNSAFE direction:
    /// the scoped branch is the one place a Stale verdict hard-BLOCKS (D-18),
    /// so a miss here reports a genuinely stale binary as Fresh.
    #[test]
    fn affects_compiled_binary_in_workspace_scope_accepts_root_cargo_config() {
        for path in [".cargo/config.toml", ".cargo/config"] {
            assert!(
                affects_compiled_binary(path, true),
                "{path:?} changes the compiler invocation; a build after editing it is stale"
            );
        }

        // NEGATIVE CONTROL: the widening must be anchored at the ROOT, not a
        // `contains`. A spike carrying its own `.cargo/config.toml` is not a
        // build input for THIS workspace, and accepting it would re-open the
        // `.planning/spikes/` false positive AUTO-02 exists to remove.
        for path in [
            ".planning/spikes/probe/.cargo/config.toml",
            "crates/devflow-cli/.cargo/config.toml",
        ] {
            assert!(
                !affects_compiled_binary(path, true),
                "{path:?} is not the root cargo configuration and must not be build-affecting"
            );
        }

        // ZERO-REGRESSION CONTROL (T-45-11): the widening is scoped-branch
        // only. Every other project DevFlow drives keeps the pre-Phase-45
        // rule byte-for-byte, so this same path must stay FALSE unscoped.
        // Without this half the test also passes against a change that
        // widened both branches.
        assert!(
            !affects_compiled_binary(".cargo/config.toml", false),
            "the unscoped rule is frozen; widening it changes behaviour for every downstream project"
        );
    }

    #[test]
    fn affects_compiled_binary_unscoped_preserves_the_pre_phase_45_rule() {
        for path in [
            ".planning/spikes/foo/src/main.rs",
            "vendor/crates/devflow-core/src/lib.rs",
            "src/main.rs",
            "crates/../foo.rs",
        ] {
            assert!(
                affects_compiled_binary(path, false),
                "the pre-Phase-45 unscoped rule must still classify {path:?} as build-affecting"
            );
        }

        for path in [
            ".planning/45-PLAN.md",
            "README.md",
            "docs/guides/quickstart.md",
        ] {
            assert!(
                !affects_compiled_binary(path, false),
                "the pre-Phase-45 unscoped rule must still ignore {path:?}"
            );
        }
    }

    /// 45-02 / REVIEWS finding 2: status normalization happens before the
    /// build-input predicate, including the tracked/untracked distinction.
    #[test]
    fn porcelain_tracked_path_normalizes_status_bytes_renames_and_quotes() {
        assert_eq!(
            porcelain_tracked_path(" M crates/devflow-cli/src/main.rs"),
            Some("crates/devflow-cli/src/main.rs")
        );
        assert_eq!(
            porcelain_tracked_path("M  crates/devflow-cli/src/main.rs"),
            Some("crates/devflow-cli/src/main.rs")
        );
        assert_eq!(
            porcelain_tracked_path("R  old-name.rs -> crates/devflow-cli/src/main.rs"),
            Some("crates/devflow-cli/src/main.rs"),
            "renames must evaluate the destination, the path now present in the worktree"
        );
        assert_eq!(
            porcelain_tracked_path(" M \"docs/a path.md\""),
            Some("docs/a path.md")
        );
        assert_eq!(
            porcelain_tracked_path("?? .planning/spikes/foo/src/main.rs"),
            None,
            "untracked files must remain outside the stale-build signal"
        );
        assert_eq!(
            porcelain_tracked_path("M  "),
            None,
            "short porcelain lines must not be treated as tracked paths"
        );
    }

    /// WR-05: `"default-members"` contains `"members"`. A bare
    /// `contents.find("members")` locks onto that key's array instead, so the
    /// real member list is never scanned and the self-dogfood hard block
    /// silently degrades to a warning — with every existing test still green,
    /// because their fixtures all put `members = [...]` first.
    #[test]
    fn is_self_dogfood_workspace_anchors_on_members_not_default_members() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[workspace]\n\
             default-members = [\"crates/devflow-cli\"]\n\
             members = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        assert!(
            is_self_dogfood_workspace(dir.path()),
            "a `default-members` key ahead of `members` must not hide the real \
             member list — that turns the D-18 hard block into a warning"
        );
    }

    /// Build a real `git worktree add` fixture for the 18c wrong-tree defect
    /// (Round 4 CR-01): a `develop` branch with one commit (the "embedded"
    /// commit, recorded before the worktree diverges) at
    /// `<tempdir>/project`, and a feature-branch worktree checked out from
    /// it as a SIBLING directory at `<tempdir>/worktree` — deliberately NOT
    /// nested under `project`, so a test can assert unambiguously on which
    /// of the two paths a message names (a nested worktree path would
    /// contain `project_root`'s path as a string prefix, making "worktree
    /// path present" and "project_root path absent" mutually exclusive
    /// assertions). Two further commits are made INSIDE the worktree, each
    /// touching a `.rs` file (build-affecting), so `project_root`'s HEAD
    /// never moves and the worktree's HEAD advances two commits past the
    /// recorded hash. Mirrors
    /// `worktree::tests::add_creates_worktree_on_new_branch`'s construction
    /// (`git worktree add -b <branch> <path> <start_point>`) — the closest
    /// existing precedent for a real worktree fixture.
    ///
    /// Returns `(tempdir_guard, worktree_path, embedded_commit)`.
    /// `project_root` is `tempdir_guard.path().join("project")`. The guard
    /// must be kept alive for the duration of the test.
    fn worktree_staleness_fixture() -> (tempfile::TempDir, PathBuf, String) {
        let outer = tempfile::tempdir().unwrap();
        let project_root = outer.path().join("project");
        std::fs::create_dir_all(&project_root).unwrap();
        let worktree_path = outer.path().join("worktree");

        let git = |args: &[&str], cwd: &Path| {
            assert!(
                devflow_core::test_support::git_command(cwd)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} in {cwd:?} failed"
            );
        };

        git(&["init", "-q", "-b", "develop"], &project_root);
        git(&["config", "user.email", "t@e.st"], &project_root);
        git(&["config", "user.name", "t"], &project_root);
        git(&["config", "commit.gpgsign", "false"], &project_root);
        git(&["config", "core.hooksPath", "/dev/null"], &project_root);
        // This is a DevFlow-workspace fixture when callers add the matching
        // root manifest below, so its source must live in a real workspace
        // member rather than the ordinary-project `src/` layout.
        std::fs::create_dir_all(project_root.join("crates/devflow-core/src")).unwrap();
        std::fs::write(
            project_root.join("crates/devflow-core/src/lib.rs"),
            "// base\n",
        )
        .unwrap();
        git(&["add", "."], &project_root);
        git(&["commit", "-q", "-m", "base"], &project_root);
        let embedded_commit = run_git_stdout(&project_root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        git(
            &[
                "worktree",
                "add",
                "-b",
                "feature/phase-90",
                worktree_path.to_str().unwrap(),
                "develop",
            ],
            &project_root,
        );

        // Two build-affecting commits, made ONLY inside the worktree —
        // project_root's HEAD (develop) never moves. This asymmetry (Fresh
        // against project_root, Stale against the worktree) is exactly the
        // Round 4 CR-01 mechanism.
        std::fs::write(
            worktree_path.join("crates/devflow-core/src/lib.rs"),
            "// wt commit 1\n",
        )
        .unwrap();
        git(&["add", "."], &worktree_path);
        git(&["commit", "-q", "-m", "wt commit 1"], &worktree_path);
        std::fs::write(
            worktree_path.join("crates/devflow-core/src/lib.rs"),
            "// wt commit 2\n",
        )
        .unwrap();
        git(&["add", "."], &worktree_path);
        git(&["commit", "-q", "-m", "wt commit 2"], &worktree_path);

        (outer, worktree_path, embedded_commit)
    }

    /// 18c (Round 4 CR-01 root cause): the SAME embedded commit is
    /// simultaneously `Fresh` against `project_root` and `Stale` against the
    /// worktree HEAD. Evaluating a worktree-based phase against
    /// `project_root` alone is exactly the bug — a binary two commits behind
    /// the worktree branch reads as if it were built from the current
    /// source. Both halves are asserted in one test: a single assertion
    /// would pass for the wrong reason if the fixture were built
    /// incorrectly.
    ///
    /// This test is already GREEN pre-fix — both calls are already
    /// parameterized by a root, so this proves the fixture is correct, not
    /// that the defect is fixed. The RED proof of the actual defect (the
    /// real entry point, `enforce_build_staleness`, evaluated against the
    /// wrong root) lives in
    /// `enforce_build_staleness_blocks_self_dogfood_behind_worktree_head`.
    ///
    /// (18-fix) `worktree_staleness_fixture` spawns real `git` subprocesses;
    /// under concurrent load this once raced this file's PATH-mutating tests
    /// (the 19i flake class of `transition_resets_infra_failures`),
    /// reproduced at roughly 1-in-8 to 1-in-10, and took the former env lock.
    /// No test mutates the environment now (54.5 #286).
    #[test]
    fn embedded_commit_is_stale_uses_worktree_head() {
        let (outer, worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");

        assert_eq!(
            embedded_commit_is_stale(&project_root, &embedded_commit, false),
            Staleness::Fresh,
            "project_root's HEAD never moved, so the embedded commit is still an exact match"
        );
        assert_eq!(
            embedded_commit_is_stale(&worktree_path, &embedded_commit, false),
            Staleness::Stale,
            "the worktree branch advanced two commits past the embedded commit — Round 4 \
             CR-01's mechanism: evaluated against the wrong tree, this same commit reads Fresh"
        );
    }

    /// 18c GREEN: `enforce_build_staleness` now evaluates ancestry against
    /// the worktree HEAD (via `execution_root`) rather than `project_root`,
    /// so a self-dogfood binary behind the worktree branch is a hard
    /// BLOCK — closing Round 4 CR-01, where the identical scenario
    /// evaluated against `project_root` alone classified `Ahead` (warn
    /// only) because the embedded commit was still a descendant of
    /// `develop`.
    #[test]
    fn enforce_build_staleness_blocks_self_dogfood_behind_worktree_head() {
        let (outer, worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        assert!(is_self_dogfood_workspace(&project_root));

        let phase = PhaseId::new(90);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, project_root.clone());
        state.stage = Stage::Code;
        state.worktree_path = Some(worktree_path.clone());

        let err =
            enforce_build_staleness(&project_root, &state, &embedded_commit, false).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains(&worktree_path.display().to_string()),
            "block message must name the worktree that was actually evaluated: {message}"
        );
        assert!(
            !message.contains(&project_root.display().to_string()),
            "block message must not name project_root when a worktree was evaluated: {message}"
        );

        // WR-02 (18-fix): the persisted event's `worktree` flag mirrors
        // `state.worktree_path.is_some()`, path-free.
        let last = devflow_core::events::last_event_for_phase(&project_root, phase)
            .expect("staleness block must record an event before returning the error");
        assert_eq!(last["reason"], "stale_build_blocked");
        assert_eq!(last["worktree"], true);
    }

    /// The armed staleness refusal runs the notify hook once, naming the stale build, so
    /// the unarmed test below proves the process was unarmed, not that the refusal never
    /// reached the hook.
    #[test]
    fn an_armed_staleness_refusal_runs_the_notify_command_once() {
        const NAME: &str =
            "staleness::tests::an_armed_staleness_refusal_runs_the_notify_command_once";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = notify_lines_from_a_child(NAME, "");
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(
                lines[0].contains("self-dogfood stale build blocked"),
                "{lines:?}"
            );
            return;
        }
        crate::gate_notify::arm();
        let (outer, worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        let mut state = State::new(
            PhaseId::new(90),
            AgentKind::Claude,
            Mode::Auto,
            project_root.clone(),
        );
        state.stage = Stage::Code;
        state.worktree_path = Some(worktree_path);

        enforce_build_staleness(&project_root, &state, &embedded_commit, false)
            .expect_err("the stale self-dogfood build is refused");
    }

    /// #372: an in-process test never runs `main()`, so it is unarmed, and a staleness
    /// refusal in it runs no notify command even with the variable set in its
    /// environment. The child drives the refusal of
    /// `enforce_build_staleness_blocks_self_dogfood_behind_worktree_head` without arming.
    #[test]
    fn an_unarmed_staleness_refusal_never_runs_the_notify_command() {
        const NAME: &str =
            "staleness::tests::an_unarmed_staleness_refusal_never_runs_the_notify_command";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = notify_lines_from_a_child(NAME, "");
            assert!(
                lines.is_empty(),
                "an unarmed process ran the notify command: {lines:?}"
            );
            return;
        }
        let (outer, worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        let mut state = State::new(
            PhaseId::new(90),
            AgentKind::Claude,
            Mode::Auto,
            project_root.clone(),
        );
        state.stage = Stage::Code;
        state.worktree_path = Some(worktree_path);

        enforce_build_staleness(&project_root, &state, &embedded_commit, false)
            .expect_err("the stale self-dogfood build is refused");
    }

    /// 25-03 (Task 2, D-03/D-04/D-05 regression): the staleness adjudication
    /// now happens exactly once, in `commands::start` — a mid-run stage
    /// transition (`pipeline_launch::launch_stage_inner`, the exact function
    /// 25b's Task 1 deleted the `enforce_build_staleness` call from) must not
    /// re-invoke it.
    ///
    /// Proven behaviourally, not structurally — a test that merely grepped
    /// `pipeline_launch.rs` for the absent call would pass against a
    /// re-introduction anywhere else in the launch path. Instead the SAME
    /// fixture, whose worktree HEAD is build-affecting-ahead of the embedded
    /// commit, is adjudicated twice: once the way `start` adjudicates it (a
    /// direct `enforce_build_staleness` call, which still refuses — the
    /// Phase 16 protection is intact, D-05), and once the way a mid-run
    /// stage transition adjudicates it (`launch_stage_inner`, driven with a
    /// stubbed `claude` binary so it can actually complete rather than fail
    /// for the unrelated reason of a missing agent binary). If the check
    /// were re-invoked anywhere in `launch_stage_inner`'s path, this second
    /// call would fail with the identical block error the first call just
    /// produced — instead it must succeed, and exactly one
    /// `self_dogfood_stale_blocked` event (the first call's) must exist for
    /// this phase afterward.
    ///
    /// Also re-asserts WR-02 on the first call's persisted event: the
    /// `reason` field stays a bare, path-free label even though the
    /// returned `CliError` (terminal-only) still names the worktree path.
    ///
    /// The launch half runs in a child process with a directory-only PATH.
    /// The parent builds and proves the staleness fixture first, then passes
    /// its root to that child so no test mutates process-global PATH.
    #[test]
    fn mid_run_stage_transition_does_not_readjudicate_staleness() {
        const NAME: &str =
            "staleness::tests::mid_run_stage_transition_does_not_readjudicate_staleness";
        const ROOT_ENV: &str = "DEVFLOW_STALENESS_TEST_ROOT";

        if devflow_core::test_support::in_child_test(NAME) {
            let project_root = PathBuf::from(
                std::env::var_os(ROOT_ENV)
                    .expect("child test must receive its parent-built fixture root"),
            );
            let project_root = project_root.as_path();
            let phase = PhaseId::new(94);
            let mut state = workflow::load_state(project_root, phase)
                .expect("parent-built state must be available to the child");

            let launch = launch_stage_inner(&mut state, None, None).expect(
                "a mid-run stage transition must not re-invoke the staleness adjudication — this \
                 same fixture just refused via the direct start-shaped call above",
            );
            assert_eq!(
                launch.state.stage, state.stage,
                "the transition resolves the launch of the stage it moved to"
            );

            let all_events =
                std::fs::read_to_string(devflow_core::events::events_path(project_root)).unwrap();
            let blocked_count = all_events
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|e| {
                    phase.matches_json(e.get("phase")) && e["event"] == "self_dogfood_stale_blocked"
                })
                .count();
            assert_eq!(
                blocked_count, 1,
                "exactly one self_dogfood_stale_blocked event must exist — the direct \
                 start-shaped call's, not a second one from the mid-run stage transition"
            );
            return;
        }

        let (outer, worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        assert!(is_self_dogfood_workspace(&project_root));

        // On top of the fixture's two committed "ahead" commits, leave an
        // UNCOMMITTED build-affecting edit in the worktree too. This makes
        // `combined_staleness`'s dirty-flag arm independently reach `Stale`
        // (`tree_has_modified_build_inputs` sees a modified `.rs` file) even
        // when a call site's `embedded_commit` is unrelated to this
        // fixture's own throwaway history — which is exactly what the REAL
        // production call sites use (`env!("DEVFLOW_BUILD_COMMIT")`, this
        // binary's own build commit, not this fixture's). Without this, the
        // RED discrimination check below (reverting Task 1's deletion)
        // would silently classify `Indeterminate` via a foreign-SHA
        // ancestry lookup and never actually reproduce the pre-fix block.
        std::fs::write(
            worktree_path.join("crates/devflow-core/src/lib.rs"),
            "// wt uncommitted dirty change (not committed)\n",
        )
        .unwrap();

        let phase = PhaseId::new(94);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, project_root.clone());
        state.stage = Stage::Code;
        state.worktree_path = Some(worktree_path.clone());
        // 31-03: Code is the stage widened to the `stream-json` transport, so
        // the `launch_stage_inner` call in part 2 below passes the D-15
        // delivery-canary gate. Recording an already-`Confirmed` outcome keeps
        // this test measuring what it was written to measure — that the
        // STALENESS check is not re-adjudicated mid-run — instead of failing on
        // an unrelated guard. The canary's own refusal path is covered by
        // `pipeline_launch::tests::launch_stage_inner_refuses_at_code_when_the_canary_cannot_confirm`.
        state.canary = Some(devflow_core::canary::CanaryOutcome::Confirmed);

        // 1. The `start`-shaped adjudication: called directly, exactly the
        // way `commands::start` now calls it — once, before any stage is
        // launched. The Phase 16 protection must still fire on a fresh
        // start.
        let err =
            enforce_build_staleness(&project_root, &state, &embedded_commit, false).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains(&worktree_path.display().to_string()),
            "block message must name the worktree that was actually evaluated: {message}"
        );
        assert!(
            !message.contains(&project_root.display().to_string()),
            "block message must not name project_root when a worktree was evaluated: {message}"
        );
        let blocked_event = devflow_core::events::last_event_for_phase(&project_root, phase)
            .expect(
                "the start-shaped adjudication must record an event before returning the error",
            );
        assert_eq!(blocked_event["event"], "self_dogfood_stale_blocked");
        assert_eq!(blocked_event["reason"], "stale_build_blocked");
        assert_eq!(blocked_event["worktree"], true);
        let reason_str = blocked_event["reason"].as_str().unwrap();
        assert!(
            !reason_str.contains(&worktree_path.display().to_string())
                && !reason_str.contains(&project_root.display().to_string()),
            "persisted reason must never carry an absolute filesystem path (WR-02): {reason_str}"
        );

        // 2. The SAME fixture, driven through a mid-run stage transition in
        // a child whose PATH contains only the required `git`, `sh`, and a
        // stubbed `claude`. `launch_stage_inner` is the exact function 25b's
        // Task 1 deleted `enforce_build_staleness` from — if the check were
        // re-invoked anywhere in this path, the child would fail with the
        // identical "self-dogfood stale build blocked" error produced above.
        workflow::save_state(&state).unwrap();
        let path_dir = agent_free_dir_with_agent_stub("claude");
        let output = crate::test_support::run_hermetic_test_in_child(
            NAME,
            path_dir.path(),
            &[(ROOT_ENV, project_root.as_os_str())],
        );
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
    }

    /// 18c (T-18-26): the SAME fixture with `worktree_path: None` must fall
    /// back to `project_root` and produce `Ok` — proving the
    /// `unwrap_or(project_root)` fallback preserves existing behavior for
    /// non-worktree phases and that this fix cannot start blocking them.
    #[test]
    fn staleness_without_worktree_is_unchanged() {
        let (outer, _worktree_path, embedded_commit) = worktree_staleness_fixture();
        let project_root = outer.path().join("project");
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();

        let phase = PhaseId::new(91);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, project_root.clone());
        state.stage = Stage::Code;
        assert!(
            state.worktree_path.is_none(),
            "fixture precondition: no worktree recorded on this state"
        );

        assert!(
            enforce_build_staleness(&project_root, &state, &embedded_commit, false).is_ok(),
            "no worktree recorded must fall back to project_root, which the fixture never \
             advances past embedded_commit"
        );
    }

    /// Build a repo with a `base` commit, a diverged `side`-branch commit
    /// that is NOT an ancestor of the final `trunk` HEAD, then return to
    /// `trunk` — exercises all three `embedded_commit_is_stale` outcomes
    /// against a real git history.
    fn init_repo_with_diverged_commit(root: &Path) -> (String, String) {
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        let rev_parse = || {
            let out = devflow_core::test_support::git_command(root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        git(&["init", "-q", "-b", "trunk"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        std::fs::write(root.join("a.txt"), "one").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        let base = rev_parse();

        git(&["checkout", "-q", "-b", "side"]);
        std::fs::write(root.join("side.txt"), "s").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "side"]);
        let side = rev_parse();

        git(&["checkout", "-q", "trunk"]);
        // 21d/D-07: a build-affecting `.rs` file, not a bare `.txt` — `base`
        // must stay a build-affecting strict ancestor of the final HEAD, or
        // the content-aware ancestry arm would (correctly) reclassify
        // `base -> Stale` as Fresh, breaking
        // `embedded_commit_is_stale_maps_ancestry_exit_codes`'s assertion.
        std::fs::write(root.join("trunk2.rs"), "// t2\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "trunk2"]);

        (base, side)
    }

    /// Pitfall 4 / WR-01: exit 1 -> Stale, and anything else (unknown
    /// commit, empty embedded commit) -> Indeterminate, never a false block.
    /// Exit 0 (merge-base --is-ancestor) splits further: a strict ancestor
    /// of HEAD -> Stale (WR-01 fix — `base` here is an ancestor of the
    /// fixture's final `trunk2` HEAD but is NOT HEAD itself, which is
    /// exactly the "committed, forgot to rebuild" incident class), and only
    /// an EXACT match to HEAD -> Fresh.
    #[test]
    fn embedded_commit_is_stale_maps_ancestry_exit_codes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (base, side) = init_repo_with_diverged_commit(root);
        let head = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // `base` is a strict ancestor of the fixture's final `trunk2` HEAD —
        // this previously asserted Fresh, which encoded the WR-01 bug (a
        // clean-tree binary built from `base` would have been misclassified
        // Fresh even though two commits landed on top of it since).
        assert_eq!(
            embedded_commit_is_stale(root, &base, false),
            Staleness::Stale
        );
        // The genuine Fresh case: an exact match to the current HEAD.
        assert_eq!(
            embedded_commit_is_stale(root, &head, false),
            Staleness::Fresh
        );
        assert_eq!(
            embedded_commit_is_stale(root, &side, false),
            Staleness::Stale
        );
        assert_eq!(
            embedded_commit_is_stale(root, "", false),
            Staleness::Indeterminate
        );
        assert_eq!(
            embedded_commit_is_stale(root, "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef", false),
            Staleness::Indeterminate
        );
    }

    // -----------------------------------------------------------------
    // 27-04 (D-01/D-03): embedded_commit_is_stale's two remaining direct
    // sites (base-commit lines 51, 72) now scrubbed via the git_command
    // constructor, called with execution_root
    // -----------------------------------------------------------------

    /// D-01/D-03: `embedded_commit_is_stale` produces the correct staleness
    /// verdict for `execution_root` even when a hostile `GIT_DIR` points at
    /// an unrelated repository. `GIT_DIR` is genuinely present in a
    /// process's environment for this proof — never via
    /// `std::env::set_var` on THIS test's own process (Rust 2024 `unsafe`,
    /// unsound under threaded tests — Phase 25 D-14, and the plan's own
    /// instruction). Instead it is set only on a freshly spawned CHILD
    /// process: this same test binary, re-invoked filtered to just this one
    /// test, with the hostile variable scoped to that one child's
    /// `Command::env()` call and nothing else — the literal "spawned child
    /// only" shape 27-01 established for its own hostile-`GIT_DIR` proofs
    /// (`git.rs`, `run_git_stdout_ignores_a_hostile_git_dir` above),
    /// extended here from "one child git process" to "one child test
    /// process" because `embedded_commit_is_stale` is a private function
    /// with no injection point of its own to chain `.env()` onto directly —
    /// and because (27-01-SUMMARY.md Deviation 1, empirically verified,
    /// git 2.55.0) chaining `.env("GIT_DIR", foreign)` directly onto a
    /// `git_command`-built Command genuinely redirects `merge-base
    /// --is-ancestor`'s ref resolution, so a literal reproduction of that
    /// shape would prove nothing about this function specifically.
    #[test]
    fn embedded_commit_is_stale_resolves_execution_root_under_a_hostile_git_dir() {
        const INNER_ROOT: &str = "DEVFLOW_27_04_STALE_INNER_ROOT";
        const INNER_COMMIT: &str = "DEVFLOW_27_04_STALE_INNER_COMMIT";

        if let Ok(root) = std::env::var(INNER_ROOT) {
            // Inner mode: this process was spawned by the outer half below
            // with GIT_DIR pointed at an unrelated foreign repository —
            // scoped to this child process only.
            let commit = std::env::var(INNER_COMMIT).expect("inner commit env set by parent");
            assert_eq!(
                embedded_commit_is_stale(Path::new(&root), &commit, false),
                Staleness::Stale,
                "a hostile GIT_DIR pointed at an unrelated repository must not \
                 change embedded_commit_is_stale's verdict for execution_root"
            );
            return;
        }

        // Outer mode: build the real repository (reusing
        // init_repo_with_diverged_commit's `base` — a build-affecting
        // strict ancestor of HEAD, a definite Stale verdict, same fixture
        // as embedded_commit_is_stale_maps_ancestry_exit_codes above) and a
        // second, unrelated foreign repository whose history does NOT
        // contain `base` at all.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (base, _side) = init_repo_with_diverged_commit(root);

        let foreign = tempfile::tempdir().unwrap();
        let foreign_root = foreign.path();
        assert!(
            devflow_core::test_support::git_command(foreign_root)
                .args(["init", "-q"])
                .output()
                .unwrap()
                .status
                .success(),
            "git init failed in foreign repo"
        );

        let exe = std::env::current_exe().expect("current_exe for child re-invocation");
        let status = std::process::Command::new(&exe)
            .arg("embedded_commit_is_stale_resolves_execution_root_under_a_hostile_git_dir")
            .arg("--test-threads=1")
            .env(INNER_ROOT, root.to_str().unwrap())
            .env(INNER_COMMIT, &base)
            .env("GIT_DIR", foreign_root.join(".git"))
            .status()
            .expect("spawn hostile child test process");
        assert!(
            status.success(),
            "child test process (hostile GIT_DIR pointed at an unrelated \
             foreign repository) must still report embedded_commit_is_stale \
             == Stale for execution_root's own history; child exit status {status:?}"
        );
    }

    /// WR-01 regression (17-06 gap closure): reproduces the verifier's exact
    /// live-reproduction narrative (17-VERIFICATION.md Gap 2 / Truth 10) — a
    /// LINEAR, clean-tree, two-commit fixture where the embedded commit
    /// legitimately IS an ancestor of the new HEAD, so `merge-base
    /// --is-ancestor` exits 0 and the mtime arm never runs on a clean tree.
    /// Before the WR-01 fix, this was misclassified Fresh; it must now be
    /// Stale, and `enforce_build_staleness` must hard-block a self-dogfood
    /// workspace in exactly this scenario — the Phase 16 "committed,
    /// forgot to rebuild" incident class this gate exists to catch.
    #[test]
    fn wr01_clean_tree_strict_ancestor_build_is_stale_and_hard_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        // First commit: a workspace Cargo.toml (both crate member paths) plus
        // one other tracked file.
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        std::fs::write(root.join("a.txt"), "one").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "workspace init"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // Second commit on top: a NEW build-affecting `.rs` file — no
        // modifications to already-committed files, so the tree stays clean.
        // 21d/D-07: this must stay a genuine code change after the build, or
        // the content-aware ancestry arm would (correctly) reclassify this
        // fixture Fresh, breaking this test's Stale/hard-block intent.
        //
        // 45-02 (AUTO-02): the file lives under `crates/devflow-cli/` — a
        // real member of the `members` array this fixture declares two
        // commits above — rather than at a root `src/`. The assertions are
        // unchanged; the path is. A self-dogfood workspace by definition
        // keeps its sources in its declared members, so a root `src/main.rs`
        // in a workspace whose members are `crates/*` is a shape DevFlow's
        // own repo cannot have, and under the scoped rule it is correctly
        // not a build input.
        std::fs::create_dir_all(root.join("crates/devflow-cli/src")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "unrelated follow-up"]);

        // Clean-tree property: this is what makes the mtime arm never run,
        // leaving the ancestry arm as the sole signal — exactly the gap the
        // WR-01 fix closes.
        let status = run_git_stdout(root, &["status", "--porcelain"]).unwrap();
        assert!(
            status.trim().is_empty(),
            "fixture must have a clean working tree"
        );

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Stale
        );
        assert_eq!(
            combined_staleness(root, &embedded_commit, false, false),
            Staleness::Stale
        );
        assert!(is_self_dogfood_workspace(root));

        let phase = PhaseId::new(66);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;

        let err = enforce_build_staleness(root, &state, &embedded_commit, false).unwrap_err();
        assert!(
            err.to_string().contains("self-dogfood stale build blocked"),
            "{err}"
        );

        let last = devflow_core::events::last_event_for_phase(root, phase)
            .expect("staleness block must record an event before returning the error");
        assert_eq!(last["event"], "self_dogfood_stale_blocked");
    }

    /// A binary built from a branch AHEAD of `project_root`'s HEAD is newer
    /// than the source it drives — the inverse of the "committed, forgot to
    /// rebuild" incident. `merge-base --is-ancestor <embedded> HEAD` exits 1
    /// for BOTH a descendant and a genuinely divergent/older commit, so the
    /// bare `Ok(Some(1)) => Stale` mapping hard-blocked a fresher build. Found
    /// live: this phase's own Validate stage was blocked by a binary built
    /// from `feature/phase-17` while the checkout sat on `develop`.
    ///
    /// (999.38 / D-14, 25-03 Task 3) This test previously drove its fixture
    /// reads through the production helper `run_git_stdout`, which resolves
    /// `git` through the ambient PATH — unguarded, this raced this file's
    /// PATH-mutating tests under concurrent `cargo test --workspace`
    /// (the 19i flake class, e.g. `embedded_commit_is_stale_uses_
    /// worktree_head`). Fixed then by taking the former env lock, and every
    /// fixture read now goes through `devflow_core::test_support::git_command`'s
    /// hermetic builder (matching the `git(&[...])` closure this test already uses
    /// for its other fixture calls) instead of the production
    /// `run_git_stdout` helper.
    ///
    /// **Deliberate residual, recorded rather than silently narrowed:**
    /// 999.38's broader ambition — converting the five PATH-mutating call
    /// sites in `pipeline_launch.rs`/`pipeline_outcomes.rs`/`preflight.rs`
    /// from process-global `std::env::set_var` to per-`Command` `env`,
    /// which would let the former env lock shrink or disappear — is explicitly out
    /// of this fold-in's scope (D-14: "one pass over one module"). Per
    /// 25-RESEARCH.md Pitfall 3, the idiom does NOT transfer cleanly to
    /// `ensure_agent_binary`/`agent_binary_available`, which read
    /// `std::env::var_os("PATH")` directly with no `Command` to attach to
    /// and would need a signature change to accept an injected search path.
    /// That remainder is scoped out on purpose, not missed — see
    /// `25-03-SUMMARY.md` for re-filing.
    #[test]
    fn ahead_build_from_descendant_commit_warns_instead_of_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        // 999.38 (D-14): fixture stdout reads, hermetic like `git` above —
        // never the production `run_git_stdout` helper, which resolves
        // `git` through the ambient PATH.
        let git_stdout = |args: &[&str]| -> String {
            let output = devflow_core::test_support::git_command(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?} failed");
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        std::fs::write(root.join("a.txt"), "one").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "workspace init"]);
        let base_commit = git_stdout(&["rev-parse", "HEAD"]);

        // The build is made from the LATER commit...
        std::fs::write(root.join("b.txt"), "two").unwrap();
        git(&["add", "."]);
        git(&[
            "commit",
            "-q",
            "-m",
            "newer work the checkout does not have",
        ]);
        let embedded_commit = git_stdout(&["rev-parse", "HEAD"]);

        // ...while the checkout is moved BACK, leaving the embedded commit a
        // strict descendant of HEAD on a clean tree (so the mtime arm stays
        // out of it and ancestry is the sole signal).
        git(&["reset", "--hard", "-q", &base_commit]);
        let status = git_stdout(&["status", "--porcelain"]);
        assert!(
            status.trim().is_empty(),
            "fixture must have a clean working tree"
        );

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Ahead,
            "a descendant embedded commit is newer than HEAD, not stale"
        );
        assert_eq!(
            staleness_outcome(true, Staleness::Ahead),
            StalenessOutcome::Warn,
            "an ahead build must warn, never hard-block, even for self-dogfood"
        );

        let phase = PhaseId::new(67);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        assert!(
            enforce_build_staleness(root, &state, &embedded_commit, false).is_ok(),
            "ahead build must not block a self-dogfood workspace"
        );
    }

    /// The live dirty-tree arm must only consider files that can change the
    /// compiled binary. Found live: DevFlow's own `ChangelogAppend` hook
    /// dirtied `CHANGELOG.md` during the Validate->Ship transition, an
    /// unfiltered check read that as a stale build, and the self-dogfood
    /// gate hard-blocked Ship — the pipeline blocking itself on a markdown
    /// file it had just written. A modified `.rs` file must still flag
    /// Stale (when the build was clean), or the gate stops catching the
    /// real "committed, forgot to rebuild" case (CR-02, 17-11: rewritten
    /// against the dirty-flag rule — the fixture's guarantees are
    /// unchanged, only the timestamp mechanism is gone).
    #[test]
    fn dirty_flag_arm_ignores_non_build_files_but_still_flags_sources() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-cli/src")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "workspace init"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // This binary was built from a CLEAN tree (the CR-02 incident
        // scenario): `build_dirty` is false throughout.
        let build_dirty = false;

        // Only a doc is dirty — exactly the live Ship-block condition.
        std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n\n## 1.4.26\n").unwrap();
        assert_eq!(
            run_git_stdout(root, &["ls-files", "-m"]).unwrap().trim(),
            "CHANGELOG.md",
            "fixture must have exactly one dirty tracked file"
        );
        assert_eq!(
            tree_has_modified_build_inputs(root, false),
            Some(false),
            "a dirty CHANGELOG.md cannot change the compiled binary"
        );
        assert_eq!(
            combined_staleness(root, &embedded_commit, build_dirty, false),
            Staleness::Fresh,
            "a doc-only dirty tree must not be Stale"
        );

        let phase = PhaseId::new(68);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        assert!(
            enforce_build_staleness(root, &state, &embedded_commit, build_dirty).is_ok(),
            "a doc-only dirty tree must not block Validate"
        );

        // Converse: a dirty source file, on a build that was clean, IS
        // stale — the CR-02 case this whole plan exists to fix.
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() { /* edited after build */ }\n",
        )
        .unwrap();
        assert_eq!(
            tree_has_modified_build_inputs(root, false),
            Some(true),
            "a modified .rs file is genuine staleness input"
        );

        // WR-03: the same edit, STAGED, must read identically. `git ls-files -m`
        // compares worktree-vs-index and goes silent once the edit is staged,
        // which let a stale binary certify itself as Fresh.
        git(&["add", "crates/devflow-cli/src/main.rs"]);
        assert!(
            !run_git_stdout(root, &["ls-files", "-m"])
                .unwrap()
                .lines()
                .any(|line| line.ends_with(".rs")),
            "fixture precondition: `ls-files -m` is blind to the staged .rs edit"
        );
        assert_eq!(
            tree_has_modified_build_inputs(root, false),
            Some(true),
            "a STAGED source edit is just as much a staleness input as an unstaged one"
        );
        assert_eq!(
            combined_staleness(root, &embedded_commit, build_dirty, false),
            Staleness::Stale,
            "a staged, uncommitted source edit on a clean build is Stale"
        );
        git(&["reset", "-q"]);
        assert_eq!(
            combined_staleness(root, &embedded_commit, build_dirty, false),
            Staleness::Stale
        );
        assert!(
            enforce_build_staleness(root, &state, &embedded_commit, build_dirty).is_err(),
            "a stale source build must still hard-block a self-dogfood workspace"
        );
    }

    /// D-19 composite/OR: a clean tree whose embedded commit IS an ancestor
    /// (HEAD itself) is Fresh regardless of `build_dirty`; but once a
    /// TRACKED, build-affecting file is modified (dirty tree) on a build
    /// that was made from a CLEAN tree, the dirty-flag arm flips the
    /// composite result to Stale even though ancestry alone says Fresh —
    /// this is the CR-02 case itself. CR-02 (17-11): renamed and rewritten
    /// against the dirty-flag rule (no more timestamp/mtime comparison);
    /// the test's *intent* — a second signal can flip an ancestry-Fresh
    /// result to Stale — survives unchanged.
    #[test]
    fn combined_staleness_dirty_flag_arm_flags_modified_tree_when_build_was_clean() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        // 17-10: the dirty file must be a BUILD-AFFECTING one. This fixture
        // used `a.txt`, which encoded the over-broad mtime arm that hard-blocked
        // Ship on a dirty CHANGELOG.md. The test's intent — a second signal
        // flips an ancestry-Fresh result to Stale — is unchanged; only the
        // fixture is corrected to a file that can actually change the binary.
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);
        let head = {
            let out = devflow_core::test_support::git_command(root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        assert_eq!(
            embedded_commit_is_stale(root, &head, false),
            Staleness::Fresh
        );
        assert_eq!(
            combined_staleness(root, &head, false, false),
            Staleness::Fresh
        );

        std::fs::write(root.join("src/lib.rs"), "// modified after build\n").unwrap();
        assert_eq!(
            combined_staleness(root, &head, false, false),
            Staleness::Stale
        );
    }

    /// 21d/D-07 (999.29): a strict-ancestor range whose ONLY intervening
    /// commit touches a non-build file (here, `.planning/x.md`) must read
    /// `Fresh`, not `Stale` — the false-positive hard-block observed live
    /// during this very phase's launch (binary embedded commit a strict
    /// ancestor of HEAD, delta `.planning/*` only, yet hard-blocked).
    /// Written RED first against the unmodified `Some(_) =>
    /// Staleness::Stale` arm to confirm it fails Stale, then GREEN once
    /// `ancestry_range_affects_build` narrows that arm.
    #[test]
    fn docs_only_range_is_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // The only intervening commit touches a doc, never a build input.
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/x.md"), "docs only\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "docs only"]);

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Fresh,
            "a docs-only strict-ancestor range must not hard-block (999.29)"
        );
        assert_eq!(
            combined_staleness(root, &embedded_commit, false, false),
            Staleness::Fresh
        );
    }

    /// 21d/D-07: real-change protection preserved — a mixed range that
    /// touches BOTH a doc (`.planning/x.md`) AND a NESTED `.rs` file
    /// (`crates/devflow-cli/src/main.rs`, proving nested-path routing
    /// through `affects_compiled_binary`, not just a top-level `.rs`) must
    /// still read `Stale` (Phase 16 false-evidence protection preserved).
    #[test]
    fn mixed_range_docs_and_source_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::create_dir_all(root.join("crates/devflow-cli/src")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // One intervening commit touches BOTH a doc and a nested .rs file.
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/x.md"), "docs\n").unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() { /* changed */ }\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "docs + nested source"]);

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Stale,
            "a mixed docs+source range must still hard-block (real-change protection preserved)"
        );
        assert_eq!(
            combined_staleness(root, &embedded_commit, false, false),
            Staleness::Stale
        );
    }

    /// 21d/D-07 (Codex + OpenCode LOW): the stated-but-previously-untested
    /// fail-toward-Stale safety posture. Forces `git diff --name-only` to
    /// fail over the ancestry range while leaving `git merge-base
    /// --is-ancestor` (pure commit-graph traversal, no tree access) able to
    /// succeed: the embedded commit's root TREE object is deleted from the
    /// local object store while its COMMIT object stays intact. A git
    /// failure in the ancestry arm must never read as a false `Fresh`.
    #[test]
    fn git_error_range_fails_toward_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();
        let embedded_tree =
            run_git_stdout(root, &["rev-parse", &format!("{embedded_commit}^{{tree}}")])
                .expect("rev-parse tree")
                .trim()
                .to_string();

        // Advance HEAD so the embedded commit is a strict ancestor.
        std::fs::write(root.join("src/lib.rs"), "// second\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "second"]);

        assert!(
            devflow_core::test_support::git_command(root)
                .args(["merge-base", "--is-ancestor", &embedded_commit, "HEAD"])
                .status()
                .unwrap()
                .success(),
            "fixture precondition: embedded commit must be a strict ancestor of HEAD"
        );

        // Delete the embedded commit's root tree object — its commit object
        // stays intact (merge-base keeps working, needing only commit
        // objects) but `git diff --name-only` can no longer read the tree it
        // needs to enumerate changed paths.
        let object_path = root
            .join(".git/objects")
            .join(&embedded_tree[..2])
            .join(&embedded_tree[2..]);
        assert!(
            object_path.exists(),
            "fixture precondition: tree object must exist as a loose object at {object_path:?}"
        );
        std::fs::remove_file(&object_path).unwrap();

        assert!(
            run_git_stdout(root, &["diff", "--name-only", &embedded_commit, "HEAD"]).is_none(),
            "fixture precondition: git diff must fail once the embedded commit's tree object is gone"
        );

        assert!(
            ancestry_range_affects_build(root, &embedded_commit, false),
            "a git failure in the ancestry arm must fail toward Stale (true), never a false Fresh"
        );
        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Stale,
            "a git diff failure over the ancestry range must never yield a false Fresh"
        );
    }

    /// The Indeterminate branch of the decision table (must_haves truth 5,
    /// 17-11): a build made from an ALREADY-dirty tree, run against a tree
    /// that STILL has modified build inputs, cannot tell "same dirt" from
    /// "more dirt" without a timestamp — so it must be Indeterminate, never
    /// Stale, even though ancestry alone says Fresh. Pitfall 4: Indeterminate
    /// must never hard-block, even for a self-dogfood workspace.
    #[test]
    fn combined_staleness_dirty_flag_arm_is_indeterminate_when_build_was_already_dirty() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);
        let head = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();
        assert!(is_self_dogfood_workspace(root));

        // The tree is dirty NOW (a build-affecting file is modified) — but
        // the embedded build's own dirty flag says it was ALSO built from a
        // dirty tree. Ancestry alone says Fresh (embedded_commit == HEAD).
        std::fs::write(root.join("src/lib.rs"), "// modified\n").unwrap();
        assert_eq!(
            embedded_commit_is_stale(root, &head, false),
            Staleness::Fresh
        );
        assert_eq!(
            tree_has_modified_build_inputs(root, false),
            Some(true),
            "fixture must have a dirty, build-affecting tree"
        );

        let build_was_dirty = true;
        assert_eq!(
            combined_staleness(root, &head, build_was_dirty, false),
            Staleness::Indeterminate,
            "cannot distinguish \"same dirt\" from \"more dirt\" without a timestamp"
        );

        let phase = PhaseId::new(71);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        assert!(
            enforce_build_staleness(root, &state, &head, build_was_dirty).is_ok(),
            "Indeterminate must never hard-block, even for a self-dogfood workspace (Pitfall 4)"
        );
    }

    /// D-18: a self-dogfood workspace (matching `members = [...]`) with a
    /// confirmed-Stale embedded commit is a HARD block — but never silent:
    /// notify fires (best-effort; no `DEVFLOW_GATE_NOTIFY_CMD` is set here so
    /// it's a no-op) and an event is recorded BEFORE the blocking error is
    /// returned.
    #[test]
    fn enforce_build_staleness_blocks_self_dogfood_and_records_event_before_erroring() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_base, side) = init_repo_with_diverged_commit(root);
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "add workspace cargo toml"]);
        assert!(is_self_dogfood_workspace(root));

        let phase = PhaseId::new(63);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;

        let err = enforce_build_staleness(root, &state, &side, false).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("self-dogfood stale build blocked"),
            "{message}"
        );
        assert!(
            message.contains(&root.display().to_string()),
            "the returned CliError (terminal-only) must still name the path: {message}"
        );

        let last = devflow_core::events::last_event_for_phase(root, phase)
            .expect("staleness block must record an event before returning the error");
        assert_eq!(last["event"], "self_dogfood_stale_blocked");
        // WR-02 (18-fix): the persisted event's reason must be a bare,
        // path-free label — the full path-bearing message is for
        // fire_gate_notify/the returned Err only, never events.jsonl.
        assert_eq!(last["reason"], "stale_build_blocked");
        assert_eq!(last["worktree"], false);
        let reason_str = last["reason"].as_str().unwrap();
        assert!(
            !reason_str.contains(&root.display().to_string()),
            "persisted reason must never carry the project root path: {reason_str}"
        );
    }

    /// OPS-03: DevFlow's build provenance only matters on DevFlow's own
    /// checkout. An ordinary (non-self-dogfood) project with a confirmed-
    /// Stale embedded commit proceeds with no operator output at all — no
    /// warning, no event, no error.
    #[test]
    fn enforce_build_staleness_is_silent_for_an_ordinary_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_base, side) = init_repo_with_diverged_commit(root);
        assert!(!is_self_dogfood_workspace(root));
        assert_eq!(
            combined_staleness(root, &side, false, false),
            Staleness::Stale,
            "fixture must be a confirmed-Stale build, or silence proves nothing"
        );

        let phase = PhaseId::new(64);
        let state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());

        let mut out = Vec::new();
        let result = enforce_build_staleness_to(&mut out, root, &state, &side, false);
        assert!(
            result.is_ok(),
            "an ordinary project's stale build must never block"
        );
        let printed = String::from_utf8(out).unwrap();
        assert_eq!(
            printed, "",
            "an ordinary project must hear nothing about DevFlow's build provenance"
        );
        assert!(
            devflow_core::events::last_event_for_phase(root, phase).is_none(),
            "a non-blocking path must not fire the self_dogfood_stale_blocked event"
        );
    }

    /// Control for the silence above: the same captured writer on DevFlow's
    /// own checkout with an Indeterminate build still carries the warning,
    /// so an empty capture is not an artefact of the capture itself.
    #[test]
    fn enforce_build_staleness_still_warns_on_devflows_own_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);
        assert!(is_self_dogfood_workspace(root));

        let phase = PhaseId::new(66);
        let state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());

        let mut out = Vec::new();
        let result = enforce_build_staleness_to(
            &mut out,
            root,
            &state,
            "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
            false,
        );
        assert!(result.is_ok(), "an Indeterminate result must never block");
        let printed = String::from_utf8(out).unwrap();
        assert!(
            printed.contains("build provenance staleness check did not confirm a fresh build"),
            "DevFlow's own checkout must still hear about an unconfirmed build: {printed:?}"
        );
    }

    /// Pitfall 4 / D-18: an Indeterminate result (unknown embedded commit)
    /// never hard-blocks, even for a self-dogfood workspace.
    #[test]
    fn enforce_build_staleness_never_blocks_on_indeterminate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);
        assert!(is_self_dogfood_workspace(root));

        let phase = PhaseId::new(65);
        let state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());

        let result = enforce_build_staleness(
            root,
            &state,
            "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
            false,
        );
        assert!(
            result.is_ok(),
            "an Indeterminate result must never hard-block"
        );
    }

    /// 23g (2026-07-26 acceptance-run regression, 23-16): a genuinely
    /// divergent range — neither commit an ancestor of the other, unlike
    /// `docs_only_range_is_fresh`'s strict-ancestor shape — whose only
    /// difference is a `.planning/` doc must classify `Fresh`, not `Stale`.
    /// This is the exact shape that blocked the 23-15 acceptance run: the
    /// running binary's embedded commit (`0c9dcfe`) and the target worktree's
    /// HEAD (`0dad20d`) were mutually non-ancestors, differing only by a
    /// `.planning/` doc, yet the unmodified bare-`Stale` reverse-probe arm
    /// hard-blocked unconditionally with no content check at all.
    /// Written RED first against that unmodified arm to confirm it fails on
    /// the `Fresh` assertion (not a fixture-precondition assertion, not a
    /// compile error), then GREEN once the divergent arm calls
    /// `ancestry_range_affects_build` exactly like the strict-ancestor arm
    /// above it already does.
    #[test]
    fn divergent_lineage_docs_only_range_is_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q", "-b", "trunk"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        // `base`: a build-affecting file both branches inherit unchanged, so
        // it never appears in the eventual diff between them.
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);

        // `embedded-side`'s tip becomes the embedded_commit under test —
        // adds only a doc.
        git(&["checkout", "-q", "-b", "embedded-side"]);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/a.md"), "embedded side doc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "embedded side: docs only"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        // Back to `trunk`, which advances independently — this becomes the
        // repo's current HEAD at assertion time. Neither branch's later
        // commit is an ancestor of the other.
        git(&["checkout", "-q", "trunk"]);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/b.md"), "trunk doc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "trunk: docs only"]);

        // Fixture precondition: confirm genuine divergence — neither commit
        // is an ancestor of the other — before trusting the assertion below,
        // so a broken fixture fails loudly rather than silently validating
        // the wrong shape.
        let forward = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", &embedded_commit, "HEAD"])
            .status()
            .unwrap();
        assert_eq!(
            forward.code(),
            Some(1),
            "fixture precondition: embedded commit must NOT be an ancestor of HEAD"
        );
        let reverse = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", "HEAD", &embedded_commit])
            .status()
            .unwrap();
        assert_eq!(
            reverse.code(),
            Some(1),
            "fixture precondition: HEAD must NOT be an ancestor of the embedded commit \
             either — this must be genuine divergence, not a strict-ancestor shape"
        );

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Fresh,
            "23g / 2026-07-26 acceptance-run regression shape: a docs-only divergent \
             range must not hard-block"
        );
    }

    /// 23g: real-change protection preserved on the divergent path — the
    /// same mutually-non-ancestor construction as
    /// `divergent_lineage_docs_only_range_is_fresh`, but the range also
    /// touches a real `.rs` (build-affecting) file. Must still classify
    /// `Stale` — guards against the fix over-permitting a genuinely stale
    /// divergent build.
    #[test]
    fn divergent_lineage_with_source_change_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q", "-b", "trunk"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// base\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);

        // `embedded-side`'s tip becomes the embedded_commit under test —
        // this time it modifies a real build-affecting file.
        git(&["checkout", "-q", "-b", "embedded-side"]);
        std::fs::write(root.join("src/lib.rs"), "// embedded side change\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "embedded side: source change"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        git(&["checkout", "-q", "trunk"]);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/b.md"), "trunk doc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "trunk: docs only"]);

        let forward = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", &embedded_commit, "HEAD"])
            .status()
            .unwrap();
        assert_eq!(
            forward.code(),
            Some(1),
            "fixture precondition: embedded commit must NOT be an ancestor of HEAD"
        );
        let reverse = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", "HEAD", &embedded_commit])
            .status()
            .unwrap();
        assert_eq!(
            reverse.code(),
            Some(1),
            "fixture precondition: HEAD must NOT be an ancestor of the embedded commit \
             either — this must be genuine divergence, not a strict-ancestor shape"
        );

        assert_eq!(
            embedded_commit_is_stale(root, &embedded_commit, false),
            Staleness::Stale,
            "a divergent range touching a real source file must still hard-block, \
             even after the 23g content-check fix"
        );
    }

    /// 23g end-to-end proof (test-signal-rejection pattern 4): the
    /// `divergent_lineage_docs_only_range_is_fresh` fixture, but driven
    /// through the real `enforce_build_staleness` entry point against a
    /// self-dogfood workspace, not only the pure `embedded_commit_is_stale`
    /// predicate. Proves the fix reaches the actual call path
    /// `devflow start` uses (the 23-15 acceptance run's real failure mode),
    /// not merely a source-level assertion one layer removed from it.
    #[test]
    fn enforce_build_staleness_does_not_block_self_dogfood_on_divergent_docs_only_lineage() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q", "-b", "trunk"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        // `base`: a build-affecting file both branches inherit unchanged,
        // plus a workspace `Cargo.toml` so `is_self_dogfood_workspace` is
        // true for this fixture root.
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "// base\n").unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/devflow-core\", \"crates/devflow-cli\"]\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);

        git(&["checkout", "-q", "-b", "embedded-side"]);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/a.md"), "embedded side doc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "embedded side: docs only"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        git(&["checkout", "-q", "trunk"]);
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/b.md"), "trunk doc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "trunk: docs only"]);

        let forward = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", &embedded_commit, "HEAD"])
            .status()
            .unwrap();
        assert_eq!(
            forward.code(),
            Some(1),
            "fixture precondition: embedded commit must NOT be an ancestor of HEAD"
        );
        let reverse = devflow_core::test_support::git_command(root)
            .args(["merge-base", "--is-ancestor", "HEAD", &embedded_commit])
            .status()
            .unwrap();
        assert_eq!(
            reverse.code(),
            Some(1),
            "fixture precondition: HEAD must NOT be an ancestor of the embedded commit \
             either — this must be genuine divergence, not a strict-ancestor shape"
        );

        assert!(
            is_self_dogfood_workspace(root),
            "fixture precondition: this workspace must be classified self-dogfood"
        );

        let phase = PhaseId::new(66);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;

        let result = enforce_build_staleness(root, &state, &embedded_commit, false);
        assert!(
            result.is_ok(),
            "23g: enforce_build_staleness must not hard-block the self-dogfood \
             divergent-docs-only-lineage shape that blocked the 23-15 acceptance run: \
             {result:?}"
        );
    }

    // -----------------------------------------------------------------
    // 45-02 (AUTO-02 / D-02): the build-input predicate is scoped to Cargo
    // workspace members when evaluating DevFlow's OWN workspace
    // -----------------------------------------------------------------

    /// AUTO-02 / 999.109: a tracked change confined to `.planning/spikes/`
    /// must not hard-block DevFlow's own workspace. `.planning/spikes/foo/`
    /// is throwaway probe code no `cargo build` of this workspace can reach,
    /// so it cannot make the running binary stale relative to its own
    /// source — yet the pre-Phase-45 predicate matched ANY path ending in
    /// `.rs` and ANY `/Cargo.toml` suffix at any depth, so both spike files
    /// read as build-affecting and the D-18 self-dogfood gate hard-blocked
    /// the pipeline on them.
    ///
    /// NEGATIVE CONTROL in the same body: the identical repo with a modified
    /// `crates/devflow-cli/src/main.rs` must still return `Err`. Without it
    /// this test cannot distinguish "correctly ignored the spikes" from "the
    /// gate stopped working entirely" — and a gate that never blocks is a
    /// strictly worse outcome than the false positive being fixed (the Phase
    /// 16 false-evidence class, T-45-09).
    #[test]
    fn spikes_only_dirty_tree_does_not_block_self_dogfood() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);

        // A workspace `is_self_dogfood_workspace` accepts — both exact
        // member paths — so `staleness_outcome` reaches Block, not Warn.
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-cli/src")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join(".planning/spikes/foo/src")).unwrap();
        std::fs::write(
            root.join(".planning/spikes/foo/Cargo.toml"),
            "[package]\nname = \"spike\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join(".planning/spikes/foo/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        let embedded_commit = run_git_stdout(root, &["rev-parse", "HEAD"])
            .expect("rev-parse HEAD")
            .trim()
            .to_string();

        assert!(
            is_self_dogfood_workspace(root),
            "fixture precondition: this workspace must classify self-dogfood, or the \
             outcome below would be a Warn and the test would pass for the wrong reason"
        );

        let phase = PhaseId::new(45);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;

        // Dirty ONLY the spike files. Both shapes the old predicate matched
        // are present: a nested `Cargo.toml` and a nested `.rs`.
        std::fs::write(
            root.join(".planning/spikes/foo/Cargo.toml"),
            "[package]\nname = \"spike\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join(".planning/spikes/foo/src/main.rs"),
            "fn main() { /* probe */ }\n",
        )
        .unwrap();

        let spikes_only = enforce_build_staleness(root, &state, &embedded_commit, false);
        assert!(
            spikes_only.is_ok(),
            "AUTO-02: a tracked change confined to `.planning/spikes/` cannot change the \
             compiled binary, so it must never hard-block DevFlow's own workspace: \
             {spikes_only:?}"
        );

        // NEGATIVE CONTROL: a real workspace-member source change in the
        // same repo must still block. If this half ever passes as `Ok`, the
        // narrowing has deleted the gate rather than scoped it.
        std::fs::write(
            root.join("crates/devflow-cli/src/main.rs"),
            "fn main() { /* changed */ }\n",
        )
        .unwrap();
        let workspace_source = enforce_build_staleness(root, &state, &embedded_commit, false);
        assert!(
            workspace_source.is_err(),
            "T-45-09: a modified `crates/devflow-cli/src/main.rs` must still hard-block — \
             a narrowing that loses this true positive is worse than the false positive it \
             fixes (the Phase 16 false-evidence incident)"
        );
    }

    /// T-45-11: narrowing the predicate for DevFlow's own workspace must not
    /// make the staleness gate quieter for any OTHER project. Standard Cargo
    /// layout puts sources in `src/`, not `crates/`, so an unconditional
    /// `crates/` rule would classify a modified `src/main.rs` as
    /// not-build-affecting and silently delete that project's stale-build
    /// warning — DevFlow is published to crates.io and drives other people's
    /// repositories.
    ///
    /// NEGATIVE CONTROL in the same body: the IDENTICAL input evaluated with
    /// `workspace_scoped = true` returns `Some(false)`. The pair is what
    /// proves the flag is load-bearing rather than ignored — a single
    /// direction would pass equally well against a parameter the body never
    /// reads.
    #[test]
    fn non_dogfood_project_keeps_the_broad_build_input_rule() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@e.st"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&["config", "core.hooksPath", "/dev/null"]);
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"other\"\n").unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "base"]);
        std::fs::write(root.join("src/main.rs"), "fn main() { /* changed */ }\n").unwrap();

        assert!(
            !is_self_dogfood_workspace(root),
            "fixture precondition: this must NOT be DevFlow's own workspace, or the \
             unscoped half below would not be testing the downstream-project case"
        );

        assert_eq!(
            tree_has_modified_build_inputs(root, false),
            Some(true),
            "T-45-11: outside DevFlow's own workspace the pre-Phase-45 rule stands — a \
             modified `src/main.rs` still reads as a build input, or every downstream \
             Rust project silently loses its stale-build warning"
        );

        // NEGATIVE CONTROL: the same tree, the same function, only the flag
        // differs. If both directions agreed, the flag would be inert and
        // the assertion above would be measuring nothing.
        assert_eq!(
            tree_has_modified_build_inputs(root, true),
            Some(false),
            "in workspace scope a root `src/main.rs` is not a `crates/` workspace member — \
             this is the half AUTO-02 adds, and it must differ from the unscoped half"
        );
    }
}
