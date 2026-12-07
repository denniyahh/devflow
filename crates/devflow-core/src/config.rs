//! DevFlow project configuration and fixed git-flow branch model.
//!
//! Phase 16 decision D-03 deliberately reopened the earlier no-config-file
//! decision for a minimal `devflow.toml` containing only Phase 16 knobs.
//! `DEVFLOW_*` environment variables remain the highest-precedence overrides.
//! The git-flow branch model remains hardcoded to the opinionated `main`,
//! `develop`, and `feature/` constants below.

use std::path::Path;

use crate::auto_answer::{
    AutoAnswerConfig, DEFAULT_AUDIT_RATE, DEFAULT_MODEL, DEFAULT_PRE_CHECK_THRESHOLD,
    DEFAULT_THRESHOLD, DEFAULT_TIMEOUT_SECS, EscalateReason, ThresholdSource,
    UNAVAILABLE_CONFIG_ERROR, UNAVAILABLE_EVENT_LOG, UNAVAILABLE_HISTORY,
};
use crate::calibration::{self, ProposedThresholds};
use crate::phase_id::PhaseId;
use crate::standing_answer::{RuleAnswer, StandingAnswer};
use crate::state::AgentKind;

/// Number of capture generations retained when not otherwise configured.
///
/// **The number is arithmetic, not a round guess** (ROADMAP criterion 7).
/// `archive_phase_files` runs once per launch and archives the *previous*
/// stage's files, so a clean five-stage Define→Plan→Code→Validate→Ship run
/// produces **4** archive events, and each Validate→Code loop-back adds **2**
/// more.
///
/// `12` therefore accommodates a clean run plus four loop-backs **exactly** —
/// 4 + (4 × 2) = 12, with **zero** headroom at four, because the next archive
/// event after the twelfth evicts. The bound that carries actual headroom is
/// **three** loop-backs: 4 + (3 × 2) = 10 ≤ 12. Do not restate this as
/// "survives four loop-backs with headroom"; it does not.
///
/// The prior value of `5` lost Define's capture on the **first** loop-back
/// (event 6 of 6), silently — `prune_history` deletes without an error or a
/// log, so the loss surfaces only when someone goes looking for a capture that
/// is already gone.
///
/// This is criterion 7's "changing the constant" branch, chosen over a
/// run-local `DEVFLOW_CAPTURE_RETENTION` export because the criterion requires
/// the mitigation leave an **inspectable artifact**: a committed source
/// constant is greppable and outlives the run, an exported environment
/// variable is neither. The env and `devflow.toml` overrides are unchanged and
/// still take precedence — they are simply no longer the mitigation.
pub const DEFAULT_CAPTURE_RETENTION: usize = 12;

/// Production/release branch name.
pub const MAIN: &str = "main";
/// Development/integration branch name.
pub const DEVELOP: &str = "develop";
/// Prefix for per-phase feature branches.
pub const FEATURE_PREFIX: &str = "feature/";

/// The fixed git-flow branch names used by the current pipeline.
///
/// Kept as a struct (rather than bare constants) so the modules that build
/// branch names — git, ship, agent-result evaluation — can take a single value
/// and stay readable. `default()` is the only constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFlowConfig {
    /// Main/production branch name.
    pub main: String,
    /// Development/integration branch name.
    pub develop: String,
    /// Prefix for feature branches.
    pub feature_prefix: String,
}

impl Default for GitFlowConfig {
    fn default() -> Self {
        GitFlowConfig {
            main: MAIN.to_string(),
            develop: DEVELOP.to_string(),
            feature_prefix: FEATURE_PREFIX.to_string(),
        }
    }
}

/// The minimal project configuration introduced by Phase 16 decision D-03.
///
/// Missing fields inherit their built-in defaults so operators can specify
/// only the knobs they need in `devflow.toml`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct DevflowConfig {
    /// Number of capture generations to retain per pipeline stage.
    pub capture_retention: usize,
    /// Whether declared external verification commands may run.
    pub external_verify_enabled: bool,
    /// The branch this project's DevFlow phase lifecycle integrates on
    /// (45-01 decision D-01, AUTO-01). `None` means the built-in [`DEVELOP`]
    /// constant, which is what every project resolved before this key
    /// existed.
    ///
    /// **This is the project's whole integration trunk, not merely a
    /// worktree start point.** A phase worktree forks FROM this branch and
    /// the git-flow lifecycle merges back INTO it; both resolve from this
    /// one value via [`git_flow_for_project`], so they can never disagree.
    /// The rejected alternative — a separate start-point key with `develop`
    /// still the merge target — produces a feature branch forked from a
    /// personal branch and merged into `develop`, dragging unrelated history
    /// into the integration branch.
    ///
    /// Its reason for existing: `preflight_unattended_launch_check` reads
    /// `.planning/config.json` from the WORKTREE, and a worktree forked from
    /// `develop` does not carry a `.planning/` that lives only on a planning
    /// branch — so the unattended check refused every launch (999.110).
    pub base_branch: Option<String>,
}

/// Where a resolved base branch value came from.
///
/// Not decoration: `commands::start` names the source in its operator note,
/// and the local-branch existence check is scoped to the two non-`Default`
/// arms so the default path's existing fall-open behaviour is untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseBranchSource {
    /// Supplied by the `DEVFLOW_BASE_BRANCH` environment variable.
    Env,
    /// Supplied by the `base_branch` key in `devflow.toml`.
    ConfigFile,
    /// Neither was set; the built-in [`DEVELOP`] constant.
    Default,
}

/// A resolved base branch and the provenance of its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBaseBranch {
    /// The branch name.
    pub value: String,
    /// Where the value came from.
    pub source: BaseBranchSource,
}

impl Default for DevflowConfig {
    fn default() -> Self {
        Self {
            capture_retention: DEFAULT_CAPTURE_RETENTION,
            external_verify_enabled: true,
            base_branch: None,
        }
    }
}

impl DevflowConfig {
    /// Return the configured capture-retention count.
    pub fn capture_retention(&self) -> usize {
        self.capture_retention
    }

    /// Return whether external verification is enabled.
    pub fn external_verify_enabled(&self) -> bool {
        self.external_verify_enabled
    }
}

/// Load the minimal Phase 16 configuration from `<project_root>/devflow.toml`.
///
/// A missing file preserves built-in behavior. Read or parse failures are
/// fail-soft: DevFlow warns and continues with defaults instead of aborting the
/// workflow.
pub fn load_config(project_root: &Path) -> DevflowConfig {
    load_config_to(project_root, &mut std::io::stderr())
}

/// [`load_config`], writing its operator-facing warning lines to `err`. With
/// tracing off by default, those lines are the operator's only sign that the
/// file's settings were ignored.
fn load_config_to(project_root: &Path, err: &mut dyn std::io::Write) -> DevflowConfig {
    let path = project_root.join("devflow.toml");
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return DevflowConfig::default();
        }
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "failed to read devflow config; using defaults");
            let _ = writeln!(
                err,
                "warning: could not read {} ({error}); using the built-in settings instead",
                path.display()
            );
            return DevflowConfig::default();
        }
    };

    match toml::from_str(&contents) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "failed to parse devflow config; using defaults");
            let _ = writeln!(
                err,
                "warning: {} does not parse ({}); using the built-in settings instead",
                path.display(),
                error.message()
            );
            DevflowConfig::default()
        }
    }
}

/// The TOML parse error for `<project_root>/devflow.toml`, if the file both
/// exists and fails to parse.
///
/// [`load_config`] deliberately swallows that error — every other key it
/// carries is fail-soft. [`base_branch`] is not, so it needs the error back
/// to honour its own fail-hard contract. Returns `None` for a missing file
/// (no configuration is a valid state) and for an unreadable one (that is
/// already `load_config`'s warn-and-default path, and is not evidence that a
/// base branch was configured).
fn config_parse_error(project_root: &Path) -> Option<String> {
    let contents = std::fs::read_to_string(project_root.join("devflow.toml")).ok()?;
    toml::from_str::<DevflowConfig>(&contents)
        .err()
        .map(|error| error.to_string())
}

/// Resolve capture retention with `DEVFLOW_CAPTURE_RETENTION` taking
/// precedence over `devflow.toml` and the built-in default.
pub fn capture_retention(project_root: &Path) -> usize {
    capture_retention_with(
        env_value("DEVFLOW_CAPTURE_RETENTION"),
        project_root,
        &mut std::io::stderr(),
    )
}

/// [`capture_retention`] for an already-read `DEVFLOW_CAPTURE_RETENTION`
/// value, writing the invalid-value warning line to `err`.
fn capture_retention_with(
    value: Option<String>,
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> usize {
    if let Some(value) = value {
        match value.parse::<usize>() {
            Ok(retention) => return retention,
            Err(error) => {
                tracing::warn!(
                    value,
                    %error,
                    "invalid DEVFLOW_CAPTURE_RETENTION; using devflow.toml or default"
                );
                let _ = writeln!(
                    err,
                    "warning: DEVFLOW_CAPTURE_RETENTION={value:?} is not a count ({error}); \
                     using devflow.toml or the default"
                );
            }
        }
    }
    load_config_to(project_root, err).capture_retention
}

/// Resolve external verification with `DEVFLOW_EXTERNAL_VERIFY_ENABLED`
/// taking precedence over `devflow.toml` and the built-in default.
pub fn external_verify_enabled(project_root: &Path) -> bool {
    external_verify_enabled_with(env_value("DEVFLOW_EXTERNAL_VERIFY_ENABLED"), project_root)
}

/// [`external_verify_enabled`] for an already-read
/// `DEVFLOW_EXTERNAL_VERIFY_ENABLED` value.
fn external_verify_enabled_with(value: Option<String>, project_root: &Path) -> bool {
    if let Some(value) = value {
        match value.parse() {
            Ok(enabled) => return enabled,
            Err(error) => tracing::warn!(
                value,
                %error,
                "invalid DEVFLOW_EXTERNAL_VERIFY_ENABLED; using devflow.toml or default"
            ),
        }
    }
    load_config(project_root).external_verify_enabled
}

/// The foreground warning for a `DEVFLOW_EXTERNAL_VERIFY_ENABLED` value that
/// [`external_verify_enabled`] would ignore, or `None` when the value is unset
/// or is one it accepts (`true` or `false`).
pub fn external_verify_env_warning(value: Option<&str>) -> Option<String> {
    let value = value?;
    value.parse::<bool>().err().map(|_| {
        format!(
            "warning: DEVFLOW_EXTERNAL_VERIFY_ENABLED={value:?} is not true or false; \
             using devflow.toml or the default"
        )
    })
}

/// [`external_verify_env_warning`] for the value in this process's environment,
/// read the same way [`external_verify_enabled`] reads it.
pub fn external_verify_env_warning_now() -> Option<String> {
    external_verify_env_warning(env_value("DEVFLOW_EXTERNAL_VERIFY_ENABLED").as_deref())
}

/// Reject a base-branch value that must never reach a `git` argv or become
/// this project's integration trunk (45-01, D-01).
///
/// Three refusals, each with its own reason:
///
/// - Equal to [`MAIN`]: making the trunk configurable creates a new way to
///   point an unattended phase run at the production branch, forking from and
///   merging into it while bypassing the release path entirely.
/// - Empty or entirely whitespace: not a branch name, and a blank positional
///   argument to `git worktree add` means something else again.
/// - First byte `-`: a flag-shaped value in an argv position is argument
///   injection (T-45-03).
///
/// Every message names the offending value and its reason, and contains no
/// absolute filesystem path and no host username — the WR-02 / 999.10
/// convention documented at `preflight.rs`'s own message helpers.
pub fn validate_base_branch(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("base branch is empty — set it to a branch name or remove the setting".into());
    }
    if value.starts_with('-') {
        return Err(format!(
            "base branch `{value}` begins with `-`; a flag-shaped value reaches `git` as an \
             option rather than a branch and is refused"
        ));
    }
    if value == MAIN {
        return Err(format!(
            "base branch `{value}` is the production branch; DevFlow refuses to fork phase \
             worktrees from it or merge phase work into it, because that bypasses the release \
             path. Use `{DEVELOP}` or a planning branch instead"
        ));
    }
    Ok(())
}

/// Resolve this project's DevFlow integration trunk (45-01 decision D-01,
/// AUTO-01), with `DEVFLOW_BASE_BRANCH` taking precedence over
/// `devflow.toml`'s `base_branch` key and the built-in [`DEVELOP`] default.
///
/// **This resolver is deliberately FAIL-HARD on an explicitly supplied
/// value, unlike its fail-soft siblings such as [`external_verify_enabled`] —
/// do not "fix" it to match.** A bad bool there falls back to a default. A bad
/// base branch falling back to [`DEVELOP`] would silently redirect the trunk
/// to a value the operator did not ask for, and it would make this phase's
/// own `main`-refusal unobservable for the most direct way to configure it:
/// an operator writing the production branch name into `devflow.toml` would
/// get a `tracing::warn!` nobody reads and a silent substitution, and the
/// refusal naming the offending branch would never be emitted. Review round 2
/// found exactly that hole in an earlier fail-soft shape of this function.
///
/// Only the [`BaseBranchSource::Default`] arm — no environment variable, no
/// key — is infallible, and it always yields [`DEVELOP`].
///
/// The variable name is written as a **string literal** rather than through a
/// const: a const-mediated read is invisible to
/// `doc_check::source_read_env_vars`, which would then pass green while the
/// variable went undocumented (the "by blindness" failure 31-02 recorded).
pub fn base_branch(project_root: &Path) -> Result<ResolvedBaseBranch, String> {
    base_branch_with(env_value("DEVFLOW_BASE_BRANCH"), project_root)
}

/// [`base_branch`] for an already-read `DEVFLOW_BASE_BRANCH` value (empty
/// already filtered out by `env_value`).
fn base_branch_with(
    env: Option<String>,
    project_root: &Path,
) -> Result<ResolvedBaseBranch, String> {
    if let Some(value) = env {
        return validate_base_branch(&value)
            .map_err(|reason| format!("DEVFLOW_BASE_BRANCH: {reason}"))
            .map(|()| ResolvedBaseBranch {
                value,
                source: BaseBranchSource::Env,
            });
    }
    // The fail-hard contract above covers a *parseable* bad value only.
    // `load_config` is fail-soft by design for every other key, so a
    // `devflow.toml` that does not parse — an unterminated string, a stray
    // bracket — hands back `DevflowConfig::default()`, whose `base_branch`
    // is `None`. That is indistinguishable here from "no key configured",
    // so the resolver would return the `Default`/`develop` arm with no
    // error: exactly the silent trunk redirect this function's doc comment
    // says it refuses, reached through the file rather than through the
    // value. A configured base that cannot be read is refused, not guessed.
    config_parse_error(project_root)
        .map_or(Ok(()), |error| Err(format!("devflow.toml: {error}")))?;
    if let Some(value) = load_config(project_root).base_branch {
        return validate_base_branch(&value)
            .map_err(|reason| format!("devflow.toml `base_branch`: {reason}"))
            .map(|()| ResolvedBaseBranch {
                value,
                source: BaseBranchSource::ConfigFile,
            });
    }
    Ok(ResolvedBaseBranch {
        value: DEVELOP.to_string(),
        source: BaseBranchSource::Default,
    })
}

/// The project's [`GitFlowConfig`] — identical to [`GitFlowConfig::default`]
/// except that `develop` is the resolved [`base_branch`]. This is the single
/// place the trunk substitution happens, which is what keeps the branch a
/// phase worktree forks FROM identical to the branch the lifecycle merges
/// INTO.
///
/// Returns a plain `GitFlowConfig` rather than a `Result` because it is
/// called from many non-CLI sites (hooks, the monitor, ship evidence) that
/// have no error channel; on a resolver `Err` it logs and returns the
/// defaults. **That fallback is not a hole only because `commands::start`
/// refuses on the same `Err` before any git mutation**, so no run reaches
/// those sites with an invalid configuration. If that refusal is ever
/// removed, this fallback becomes one.
pub fn git_flow_for_project(project_root: &Path) -> GitFlowConfig {
    git_flow_from(base_branch(project_root), &mut std::io::stderr())
}

/// [`git_flow_for_project`] for an already-resolved base branch, writing the
/// fallback warning line to `err`.
fn git_flow_from(
    resolved: Result<ResolvedBaseBranch, String>,
    err: &mut dyn std::io::Write,
) -> GitFlowConfig {
    match resolved {
        Ok(resolved) => GitFlowConfig {
            develop: resolved.value,
            ..GitFlowConfig::default()
        },
        Err(error) => {
            tracing::warn!(
                %error,
                "invalid base branch configuration; using the built-in git-flow defaults"
            );
            let _ = writeln!(
                err,
                "warning: the base branch configuration is invalid ({error}); using `{DEVELOP}` \
                 as the trunk"
            );
            GitFlowConfig::default()
        }
    }
}

/// The trunk model for a run that already recorded its base at `start`.
///
/// CR-02 (45-REVIEW.md): [`git_flow_for_project`] re-resolves from ambient
/// configuration every time it is called, but `DEVFLOW_BASE_BRANCH` lives in
/// the environment of whichever shell ran `devflow start`. A monitor death
/// followed by the documented `devflow resume` recovery — from a fresh shell
/// without the export — resolved `develop` instead, merged the phase branch
/// there, and confirmed success against the wrong branch.
///
/// The value `start` resolved is persisted on `State::base_branch`, so prefer
/// it. Fall back to the resolver only when there is nothing persisted, which
/// is both "nothing configured" and "state written before the field existed".
///
/// Takes the persisted value rather than reading it from a `&State` so
/// `devflow-core`'s config layer stays independent of the state layer.
pub fn git_flow_for_run(project_root: &Path, persisted_base: Option<&str>) -> GitFlowConfig {
    match persisted_base {
        // `State` is a JSON file on disk, so the persisted value is not
        // automatically the one `start` validated: a hand-edited or
        // truncated `.devflow/state-NN.json` can carry anything. Re-checking
        // it here keeps `start`'s production-branch refusal from being
        // bypassable by editing state, and costs one string comparison on a
        // path that already shells out to `git`.
        Some(base) if validate_base_branch(base).is_ok() => GitFlowConfig {
            develop: base.to_string(),
            ..GitFlowConfig::default()
        },
        Some(base) => {
            tracing::warn!(
                base,
                "persisted base branch is not a usable trunk; re-resolving from configuration"
            );
            git_flow_for_project(project_root)
        }
        None => git_flow_for_project(project_root),
    }
}

/// The one key [`fallback_agent`] reads from `devflow.toml`.
///
/// Crate-private and separate from [`DevflowConfig`] on purpose (R-3 / A-3,
/// Phase 51): `DevflowConfig` is public with public fields and is not
/// `#[non_exhaustive]`, so a new field there would break downstream struct
/// literals. Unknown keys are ignored, so every other key in the file is
/// invisible here.
///
/// The value is read as a string and parsed with `AgentKind`'s `FromStr`, the
/// parser `--fallback-agent` uses, so the key accepts the same spellings as the
/// flag (any case, and `open-code`).
#[derive(serde::Deserialize)]
struct FallbackAgentKey {
    #[serde(default)]
    fallback_agent: Option<String>,
}

/// Resolve the standing fallback agent from `devflow.toml`'s `fallback_agent`
/// key (operator ruling R-3, Phase 51).
///
/// **No environment variable, by operator decision.** Unlike
/// [`external_verify_enabled`], this key has no `DEVFLOW_*` override: the
/// fallback decides which binary a detached supervisor may launch later,
/// unattended, and a tracked project file is the only standing source R-3
/// allows. `commands::start` combines it with `--fallback-agent`: the flag
/// wins when given, this value applies when the flag is absent, and `start`
/// prints a notice naming `devflow.toml` when it does. Only `devflow start`
/// arms it; `devflow resume` keeps the run's persisted fallback.
///
/// A missing file, or a file without the key, is `Ok(None)`. An unreadable
/// file follows [`load_config`]'s warn-and-default path and is treated as no
/// key. **A file that does not parse, or a value that names no agent, is an
/// `Err`** — fail-hard on an explicitly configured value, for the reason
/// [`base_branch`] records: a silently ignored fallback would leave the
/// operator believing a fallback is armed. A file that does not parse gets the
/// generic `devflow.toml: <error>` [`base_branch`] uses, since the file may
/// have no `fallback_agent` key at all; only a parseable file whose
/// `fallback_agent` value names no agent gets the key-specific refusal.
pub fn fallback_agent(project_root: &Path) -> Result<Option<AgentKind>, String> {
    fallback_agent_to(project_root, &mut std::io::stderr())
}

/// [`fallback_agent`], writing the unreadable-file warning line to `err`.
fn fallback_agent_to(
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> Result<Option<AgentKind>, String> {
    let path = project_root.join("devflow.toml");
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "failed to read devflow config; no fallback_agent key read");
            let _ = writeln!(
                err,
                "warning: could not read {} ({error}); no `fallback_agent` was read from it",
                path.display()
            );
            return Ok(None);
        }
    };
    let refusal = |error: &dyn std::fmt::Display| {
        format!(
            "devflow.toml: cannot read `fallback_agent`: {error}\nfix the file, or remove \
             the `fallback_agent` key"
        )
    };
    let table = toml::from_str::<toml::Table>(&contents)
        .map_err(|error| format!("devflow.toml: {error}"))?;
    let key = toml::Value::Table(table)
        .try_into::<FallbackAgentKey>()
        .map_err(|error| refusal(&error))?;
    key.fallback_agent
        .map(|value| value.parse::<AgentKind>().map_err(|error| refusal(&error)))
        .transpose()
}

/// The table a binary before the auto-answer rename read. Only its presence
/// is checked, to report it; none of its keys is read (D-05).
pub const LEGACY_AUTO_ANSWER_TABLE: &str = "triage";

/// Names the renamed table, so a leftover `[triage]` is never silently
/// ignored.
pub const RENAMED_TABLE_NOTE: &str = "[triage] was renamed to [auto_answer]";

/// Resolve `devflow.toml`'s `[auto_answer]` table (D-07, D-09), writing a
/// `warning:` line to stderr for every value it cannot use.
pub fn auto_answer_config(project_root: &Path) -> AutoAnswerConfig {
    auto_answer_config_to(project_root, &mut std::io::stderr())
}

/// [`auto_answer_config`], writing its warning lines to `err`.
pub fn auto_answer_config_to(
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> AutoAnswerConfig {
    auto_answer_config_in(project_root, &read_devflow_toml(project_root), err)
}

/// What one read of `devflow.toml` found.
enum DevflowToml {
    /// The file does not exist.
    Missing,
    /// The file exists but could not be read as UTF-8 text.
    Unreadable(std::io::Error),
    /// The file was read but is not TOML; holds the parser's message.
    Unparsable(String),
    /// The file's top-level table.
    Parsed(toml::Table),
}

/// Read and parse `devflow.toml` once.
fn read_devflow_toml(project_root: &Path) -> DevflowToml {
    match std::fs::read_to_string(project_root.join("devflow.toml")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => DevflowToml::Missing,
        Err(error) => DevflowToml::Unreadable(error),
        Ok(contents) => match toml::from_str::<toml::Table>(&contents) {
            Ok(table) => DevflowToml::Parsed(table),
            Err(error) => DevflowToml::Unparsable(error.message().to_string()),
        },
    }
}

/// The settings that route one first-time question: its standing answers
/// and its `[auto_answer]` config, taken from one parse of `devflow.toml`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct QuestionConfig {
    /// The `[[standing_answer]]` rules, as [`standing_answers`] reads them.
    pub standing_answers: Vec<StandingAnswer>,
    /// The `[auto_answer]` config, as [`auto_answer_config`] resolves it.
    pub auto_answer: AutoAnswerConfig,
}

/// Read a question's standing answers and auto-answer config from one parse
/// of `devflow.toml`, writing warning lines to stderr. Two reads could pair
/// one file's rules with another file's auto-answer when the file changes in
/// between, and let Jev answer a question each file alone gates (DR-2).
pub fn question_config(project_root: &Path) -> QuestionConfig {
    question_config_to(project_root, &mut std::io::stderr())
}

/// [`question_config`], writing its warning lines to `err`. Both halves come
/// from the same parse, so they always describe the same file (DR-2).
pub fn question_config_to(project_root: &Path, err: &mut dyn std::io::Write) -> QuestionConfig {
    let file = read_devflow_toml(project_root);
    // The auto-answer half names an unusable file; the rules half stays quiet
    // about it so one read warns once.
    QuestionConfig {
        standing_answers: standing_answer_rules_in(&file, err),
        auto_answer: auto_answer_config_in(project_root, &file, err),
    }
}

/// [`auto_answer_config_to`] over an already read `devflow.toml`.
fn auto_answer_config_in(
    project_root: &Path,
    file: &DevflowToml,
    err: &mut dyn std::io::Write,
) -> AutoAnswerConfig {
    let table = match file {
        DevflowToml::Missing => return AutoAnswerConfig::default(),
        DevflowToml::Unreadable(error) => {
            config_warning(
                err,
                &format!("could not be read ({error}); auto-answer is off"),
            );
            return AutoAnswerConfig::default();
        }
        DevflowToml::Unparsable(error) => {
            config_warning(
                err,
                &format!("does not parse ({error}); auto-answer is off"),
            );
            return AutoAnswerConfig::default();
        }
        DevflowToml::Parsed(table) => table,
    };
    if table.contains_key(LEGACY_AUTO_ANSWER_TABLE) {
        let consequence = if table.contains_key("auto_answer") {
            ""
        } else {
            " and auto-answer is off"
        };
        config_warning(
            err,
            &format!("{RENAMED_TABLE_NOTE}; the [triage] table is ignored{consequence}"),
        );
    }
    match table.get("auto_answer") {
        None => AutoAnswerConfig::default(),
        Some(toml::Value::Table(table)) => {
            let mut config = auto_answer_from_table(table, err);
            // A config error leaves both sources `Unavailable`: return before
            // a key the table holds is marked `Explicit` (R2-C5).
            if config.config_error {
                return config;
            }
            if table.contains_key("threshold") {
                config.threshold_source = ThresholdSource::Explicit;
            }
            if table.contains_key("pre_check_threshold") {
                config.pre_check_source = ThresholdSource::Explicit;
            }
            apply_calibration(project_root, &mut config, err);
            apply_unmeasured_model(&mut config);
            config
        }
        Some(other) => {
            config_warning(
                err,
                &format!("auto_answer = {other} is not a table; auto-answer is off"),
            );
            AutoAnswerConfig::default()
        }
    }
}

/// The `[auto_answer]` keys [`auto_answer_config`] reads.
const AUTO_ANSWER_KEYS: [&str; 7] = [
    "enabled",
    "threshold",
    "pre_check_threshold",
    "model",
    "timeout_secs",
    "exclude_label_phases",
    "audit_rate",
];

/// Resolve each `[auto_answer]` key on its own, so one bad key cannot hide the
/// others. A value that could make triage decide wrongly escalates every
/// question instead.
fn auto_answer_from_table(table: &toml::Table, err: &mut dyn std::io::Write) -> AutoAnswerConfig {
    let mut config = AutoAnswerConfig::default();
    for key in table
        .keys()
        .filter(|key| !AUTO_ANSWER_KEYS.contains(&key.as_str()))
    {
        auto_answer_warning(err, &format!("{key} is not a known key; it is ignored"));
    }
    config.enabled = match table.get("enabled") {
        None => false,
        Some(toml::Value::Boolean(enabled)) => *enabled,
        Some(other) => {
            auto_answer_warning(
                err,
                &format!("enabled = {other} is not true or false; auto-answer is off"),
            );
            false
        }
    };
    config.threshold = auto_answer_probability(table, "threshold", DEFAULT_THRESHOLD, err);
    config.pre_check_threshold = auto_answer_probability(
        table,
        "pre_check_threshold",
        DEFAULT_PRE_CHECK_THRESHOLD,
        err,
    );
    config.audit_rate = audit_rate(table, err);
    let mut escalate_all = false;
    match table.get("model") {
        None => {}
        Some(toml::Value::String(model)) if !model.trim().is_empty() => {
            config.model = model.clone();
        }
        Some(other) => {
            auto_answer_warning(
                err,
                &format!("model = {other} is not a model id; {ESCALATE_ALL}"),
            );
            escalate_all = true;
        }
    }
    match table.get("timeout_secs") {
        None => {}
        Some(toml::Value::Integer(secs)) if *secs > 0 => {
            config.timeout = std::time::Duration::from_secs(secs.unsigned_abs());
        }
        Some(other) => auto_answer_warning(
            err,
            &format!(
                "timeout_secs = {other} is not a positive whole number of seconds; \
                 using {DEFAULT_TIMEOUT_SECS}"
            ),
        ),
    }
    match table.get("exclude_label_phases").map(phase_ids) {
        None => {}
        Some(Ok(phases)) => config.exclude_label_phases = phases,
        Some(Err(entry)) => {
            auto_answer_warning(
                err,
                &format!("exclude_label_phases entry {entry} is not a phase id; {ESCALATE_ALL}"),
            );
            escalate_all = true;
        }
    }
    if escalate_all {
        config.threshold = None;
        config.pre_check_threshold = None;
    }
    let invalid_threshold = (table.contains_key("threshold") && config.threshold.is_none())
        || (table.contains_key("pre_check_threshold") && config.pre_check_threshold.is_none());
    // Only the errors whose warning ends `ESCALATE_ALL` stop calibration: an
    // invalid `timeout_secs` keeps its default and an invalid `audit_rate`
    // audits every question, so Jev keeps scoring (R1-C7).
    if escalate_all || invalid_threshold {
        config.config_error = true;
        let unavailable = ThresholdSource::Unavailable {
            reason: UNAVAILABLE_CONFIG_ERROR,
        };
        config.threshold_source = unavailable.clone();
        config.pre_check_source = unavailable;
    }
    config
}

/// Put the latest approved calibration for the configured model in force on
/// each key `devflow.toml` does not set (D-17). Only an approved proposal
/// applies; the floors bind only the values it sets, since a key explicit in
/// `devflow.toml` keeps its own value (R3-C1). An approved escalate-all
/// clears each free key and keeps Jev scoring every question so the window
/// can refill (OQ1 outcome c). An unreadable history clears each free key
/// with no scoring: which calibration was approved is unknown (R2-C5). So
/// does an unreadable event log: the model's calibration epoch, and with it
/// whether an approval may apply, is unknown (R2-C1). Only an approval of
/// the current epoch applies (R1-C2).
fn apply_calibration(
    project_root: &Path,
    config: &mut AutoAnswerConfig,
    err: &mut dyn std::io::Write,
) {
    let free_threshold = config.threshold_source != ThresholdSource::Explicit;
    let free_pre_check = config.pre_check_source != ThresholdSource::Explicit;
    // A disabled table or two explicit keys cannot be changed by a
    // calibration, so no file is read (agy S1).
    if !config.enabled || !(free_threshold || free_pre_check) {
        return;
    }
    let history = match calibration::read_history(project_root) {
        Ok(history) => history,
        Err(error) => {
            calibration_warning(
                err,
                &format!("could not read .devflow/calibration.jsonl ({error}); {ESCALATE_ALL}"),
            );
            clear_free_keys(config, UNAVAILABLE_HISTORY);
            return;
        }
    };
    if let Some(damage) = history.damage() {
        calibration_warning(
            err,
            &format!("could not read .devflow/calibration.jsonl ({damage}); {ESCALATE_ALL}"),
        );
        clear_free_keys(config, UNAVAILABLE_HISTORY);
        return;
    }
    let epoch = match calibration::current_epoch(project_root, &config.model) {
        Ok(epoch) => epoch,
        Err(error) => {
            calibration_warning(
                err,
                &format!(
                    "could not read .devflow/events.jsonl to find the model's calibration \
                     epoch ({error}); {ESCALATE_ALL}"
                ),
            );
            clear_free_keys(config, UNAVAILABLE_EVENT_LOG);
            return;
        }
    };
    let Some(proposal) = calibration::approved(&history, &config.model, epoch.as_deref()) else {
        return;
    };
    // An approval applies only beside the devflow.toml keys it was measured
    // with, so an edited key never pairs with an unchecked value (R2-C3).
    let explicit_now = |free: bool, value: Option<f64>| if free { None } else { value };
    if (
        proposal.explicit_threshold,
        proposal.explicit_pre_check_threshold,
    ) != (
        explicit_now(free_threshold, config.threshold),
        explicit_now(free_pre_check, config.pre_check_threshold),
    ) {
        calibration_warning(
            err,
            &format!(
                "calibration proposal {} was measured with other devflow.toml thresholds \
                 than those set now; it is not applied",
                proposal.proposal_id
            ),
        );
        return;
    }
    let source = ThresholdSource::Calibrated {
        proposal_id: proposal.proposal_id.clone(),
    };
    match proposal.proposed() {
        ProposedThresholds::Thresholds { pre_check, option } => {
            if calibration::outside_floors(proposal, &calibration::InForce::of(config)).is_some() {
                calibration_warning(
                    err,
                    &format!(
                        "calibration proposal {} is outside its floor or [0, 1]; it is ignored",
                        proposal.proposal_id
                    ),
                );
                return;
            }
            if free_threshold {
                config.threshold = Some(option);
                config.threshold_source = source.clone();
            }
            if free_pre_check {
                config.pre_check_threshold = Some(pre_check);
                config.pre_check_source = source;
            }
        }
        ProposedThresholds::EscalateAll => {
            if free_threshold {
                config.threshold = None;
                config.threshold_source = source.clone();
            }
            if free_pre_check {
                config.pre_check_threshold = None;
                config.pre_check_source = source;
            }
            if free_threshold || free_pre_check {
                config.shadow_scoring = Some(EscalateReason::CalibratedEscalateAll);
            }
        }
    }
}

/// Clear each key `devflow.toml` does not set, with no scoring, naming
/// `reason` as its source.
fn clear_free_keys(config: &mut AutoAnswerConfig, reason: &'static str) {
    let unavailable = ThresholdSource::Unavailable { reason };
    if config.threshold_source != ThresholdSource::Explicit {
        config.threshold = None;
        config.threshold_source = unavailable.clone();
    }
    if config.pre_check_source != ThresholdSource::Explicit {
        config.pre_check_threshold = None;
        config.pre_check_source = unavailable;
    }
}

/// Clear each key still at its code default when the configured model is
/// not [`DEFAULT_MODEL`], the model the defaults were measured for, and keep
/// Jev scoring every question so the window can fill (R1-C2). Only a
/// `Default` source is rewritten: an explicit key, an approved calibration
/// (an escalate-all included) and an unavailable reason stand (R2-C5).
fn apply_unmeasured_model(config: &mut AutoAnswerConfig) {
    if config.model == DEFAULT_MODEL {
        return;
    }
    let mut unmeasured = false;
    if config.threshold_source == ThresholdSource::Default {
        config.threshold = None;
        config.threshold_source = ThresholdSource::Unmeasured;
        unmeasured = true;
    }
    if config.pre_check_source == ThresholdSource::Default {
        config.pre_check_threshold = None;
        config.pre_check_source = ThresholdSource::Unmeasured;
        unmeasured = true;
    }
    if unmeasured && config.shadow_scoring.is_none() {
        config.shadow_scoring = Some(EscalateReason::UnmeasuredModel);
    }
}

/// Write one `warning: …` line about the calibration history and its
/// tracing event.
fn calibration_warning(err: &mut dyn std::io::Write, message: &str) {
    tracing::warn!(detail = message, "calibration not applied");
    let _ = writeln!(err, "warning: {message}");
}

/// The end of a warning whose value makes triage escalate every question.
const ESCALATE_ALL: &str = "escalating every question";

/// An `[auto_answer]` probability key: a finite number in [0, 1] (TOML integers 0
/// and 1 included), `default` when absent, and `None` with a warning
/// otherwise.
fn auto_answer_probability(
    table: &toml::Table,
    key: &str,
    default: Option<f64>,
    err: &mut dyn std::io::Write,
) -> Option<f64> {
    let Some(value) = table.get(key) else {
        return default;
    };
    let probability = probability_value(value);
    if probability.is_none() {
        auto_answer_warning(
            err,
            &format!("{key} = {value} is not a probability in [0, 1]; {ESCALATE_ALL}"),
        );
    }
    probability
}

/// `[auto_answer] audit_rate`: a probability as [`auto_answer_probability`]
/// reads one, [`DEFAULT_AUDIT_RATE`] when absent, and 1.0 with a warning
/// otherwise, so an invalid value never silently stops the audits (D-18).
fn audit_rate(table: &toml::Table, err: &mut dyn std::io::Write) -> f64 {
    let Some(value) = table.get("audit_rate") else {
        return DEFAULT_AUDIT_RATE;
    };
    probability_value(value).unwrap_or_else(|| {
        auto_answer_warning(
            err,
            &format!(
                "audit_rate = {value} is not a probability in [0, 1]; auditing every question"
            ),
        );
        1.0
    })
}

/// A TOML value as a finite probability in [0, 1] (integers 0 and 1
/// included), or `None`.
fn probability_value(value: &toml::Value) -> Option<f64> {
    let probability = match value {
        toml::Value::Float(number) => *number,
        toml::Value::Integer(0) => 0.0,
        toml::Value::Integer(1) => 1.0,
        _ => return None,
    };
    (probability.is_finite() && (0.0..=1.0).contains(&probability)).then_some(probability)
}

/// The phase ids of an `exclude_label_phases` array, or the first entry that
/// is not one.
fn phase_ids(value: &toml::Value) -> Result<Vec<PhaseId>, String> {
    let entries = value.as_array().ok_or_else(|| value.to_string())?;
    entries
        .iter()
        .map(|entry| match entry {
            toml::Value::Integer(number) => u32::try_from(*number)
                .map(PhaseId::new)
                .map_err(|_| entry.to_string()),
            toml::Value::String(text) => text.parse::<PhaseId>().map_err(|_| entry.to_string()),
            _ => Err(entry.to_string()),
        })
        .collect()
}

/// Write one `warning: devflow.toml [auto_answer] …` line and its tracing event.
fn auto_answer_warning(err: &mut dyn std::io::Write, message: &str) {
    config_warning(err, &format!("[auto_answer] {message}"));
}

/// Read `devflow.toml`'s `[[standing_answer]]` rules in file order (#379),
/// writing a `warning:` line to stderr for every entry it skips.
pub fn standing_answers(project_root: &Path) -> Vec<StandingAnswer> {
    standing_answers_to(project_root, &mut std::io::stderr())
}

/// [`standing_answers`], writing its warning lines to `err`. A missing
/// devflow.toml gives no rules silently; one that cannot be read or does not
/// parse gives no rules and a warning. Each entry is checked on its own, so one bad entry cannot hide
/// another; an invalid entry, and every entry sharing a duplicated name, is
/// skipped with a warning and never answers (D-10).
pub fn standing_answers_to(
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> Vec<StandingAnswer> {
    standing_answers_in(&read_devflow_toml(project_root), err)
}

/// [`standing_answers_to`] without its warning about a devflow.toml that
/// cannot be read or does not parse, for a caller that already warns about the
/// file (`status`). Every rule-level warning still reaches `err`.
pub fn standing_answer_rules_to(
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> Vec<StandingAnswer> {
    standing_answer_rules_in(&read_devflow_toml(project_root), err)
}

/// [`standing_answers_to`] over an already read `devflow.toml`.
fn standing_answers_in(file: &DevflowToml, err: &mut dyn std::io::Write) -> Vec<StandingAnswer> {
    let problem = match file {
        DevflowToml::Unreadable(error) => Some(format!("could not be read ({error})")),
        DevflowToml::Unparsable(error) => Some(format!("does not parse ({error})")),
        DevflowToml::Missing | DevflowToml::Parsed(_) => None,
    };
    if let Some(problem) = problem {
        config_warning(err, &format!("{problem}; no standing answers apply"));
    }
    standing_answer_rules_in(file, err)
}

/// [`standing_answer_rules_to`] over an already read `devflow.toml`.
fn standing_answer_rules_in(
    file: &DevflowToml,
    err: &mut dyn std::io::Write,
) -> Vec<StandingAnswer> {
    let DevflowToml::Parsed(table) = file else {
        return Vec::new();
    };
    let entries = match table.get("standing_answer") {
        None => return Vec::new(),
        Some(toml::Value::Array(entries)) => entries,
        Some(other) => {
            config_warning(
                err,
                &format!(
                    "standing_answer = {other} is not an array of tables; no standing \
                     answers apply"
                ),
            );
            return Vec::new();
        }
    };
    let names: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry.get("name").and_then(toml::Value::as_str))
        .collect();
    let rules: Vec<StandingAnswer> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| match standing_answer_from(entry) {
            Ok(rule) => Some(rule),
            Err(problem) => {
                let name = entry.get("name").and_then(toml::Value::as_str);
                standing_answer_warning(err, index, name, &problem);
                None
            }
        })
        .collect();
    without_duplicate_names(rules, &names, err)
}

/// The keys a `[[standing_answer]]` entry may carry.
const STANDING_ANSWER_KEYS: [&str; 4] = ["name", "question_prefix", "recommended", "option"];

/// One `[[standing_answer]]` entry as a rule, or what is wrong with it.
fn standing_answer_from(entry: &toml::Value) -> Result<StandingAnswer, String> {
    let entry = entry.as_table().ok_or("it is not a table")?;
    if let Some(key) = entry
        .keys()
        .find(|key| !STANDING_ANSWER_KEYS.contains(&key.as_str()))
    {
        return Err(format!("{key} is not a known key"));
    }
    let text = |key: &str| match entry.get(key) {
        None => Ok(None),
        Some(toml::Value::String(value)) if !value.is_empty() => Ok(Some(value.clone())),
        Some(other) => Err(format!("{key} = {other} is not a non-empty string")),
    };
    let name = text("name")?.ok_or("name is missing")?;
    if !crate::standing_answer::is_rule_name(&name) {
        return Err(format!(
            "name {name:?} is not 1-{} of a-z, 0-9, - and _ starting with a letter or digit",
            crate::standing_answer::RULE_NAME_MAX
        ));
    }
    let question_prefix = text("question_prefix")?.ok_or("question_prefix is missing")?;
    let answer = match (text("recommended")?, text("option")?) {
        (Some(id), None) => RuleAnswer::Recommended(id),
        (None, Some(id)) => RuleAnswer::Option(id),
        (Some(_), Some(_)) => return Err("it sets both recommended and option".into()),
        (None, None) => return Err("it sets neither recommended nor option".into()),
    };
    Ok(StandingAnswer {
        name,
        question_prefix,
        answer,
    })
}

/// `rules` less every rule whose name occurs more than once in `names`, the
/// `name` of every entry, valid or not, warning once per duplicated name.
/// Counting over every entry means an invalid twin cannot leave its valid
/// twin answering (D-10).
fn without_duplicate_names(
    rules: Vec<StandingAnswer>,
    names: &[&str],
    err: &mut dyn std::io::Write,
) -> Vec<StandingAnswer> {
    let count = |name: &str| names.iter().filter(|other| **other == name).count();
    let mut warned: Vec<&str> = Vec::new();
    for rule in &rules {
        if count(&rule.name) > 1 && !warned.contains(&rule.name.as_str()) {
            warned.push(&rule.name);
            config_warning(
                err,
                &format!(
                    "[[standing_answer]] ({}): the name is used by more than one entry; \
                     every entry with it is skipped",
                    rule.name
                ),
            );
        }
    }
    let duplicated: Vec<String> = warned.into_iter().map(str::to_string).collect();
    rules
        .into_iter()
        .filter(|rule| !duplicated.contains(&rule.name))
        .collect()
}

/// Write one `warning: devflow.toml [[standing_answer]] #<n> (<name>): …; it
/// is skipped` line for the entry at `index`.
fn standing_answer_warning(
    err: &mut dyn std::io::Write,
    index: usize,
    name: Option<&str>,
    message: &str,
) {
    config_warning(
        err,
        &format!(
            "[[standing_answer]] #{} ({}): {message}; it is skipped",
            index + 1,
            name.unwrap_or("unnamed")
        ),
    );
}

/// Write one `warning: devflow.toml …` line about auto-answer and its
/// tracing event.
fn config_warning(err: &mut dyn std::io::Write, message: &str) {
    tracing::warn!(
        detail = message,
        "devflow.toml auto-answer setting not used"
    );
    let _ = writeln!(err, "warning: devflow.toml {message}");
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `test_name` in a child test process whose `DEVFLOW_BASE_BRANCH`
    /// is `value`, for tests of a public function that reads the variable
    /// more than one call deep. An empty `value` is what `env_value` treats
    /// as unset, so it also shields the child from an exported ambient value.
    fn run_with_base_branch_env(test_name: &str, value: &str) {
        let empty_path = tempfile::tempdir().unwrap();
        let output = crate::test_support::run_test_in_child(
            test_name,
            empty_path.path(),
            &[("DEVFLOW_BASE_BRANCH", std::ffi::OsStr::new(value))],
        );
        crate::test_support::assert_child_ran_exactly_one_passing_test(&output, test_name);
    }

    /// What a `_to`/`_with` seam wrote to its warning sink.
    fn written(sink: Vec<u8>) -> String {
        String::from_utf8(sink).expect("warning lines are UTF-8")
    }

    /// A project whose `devflow.toml` exists but cannot be read: it is a
    /// directory, so the read fails with something other than NotFound.
    fn project_with_unreadable_config() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("devflow.toml")).unwrap();
        dir
    }

    #[test]
    fn an_unreadable_devflow_toml_is_reported_without_tracing() {
        let dir = project_with_unreadable_config();
        let mut sink = Vec::new();
        assert_eq!(
            load_config_to(dir.path(), &mut sink),
            DevflowConfig::default()
        );
        let text = written(sink);
        assert!(
            text.starts_with("warning: could not read ") && text.contains("devflow.toml"),
            "the operator must be told the file was ignored: {text:?}"
        );
    }

    #[test]
    fn an_unparsable_devflow_toml_is_reported_without_tracing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "capture_retention = [\n").unwrap();
        let mut sink = Vec::new();
        assert_eq!(
            load_config_to(dir.path(), &mut sink),
            DevflowConfig::default()
        );
        let text = written(sink);
        assert!(
            text.starts_with("warning: ") && text.contains("does not parse"),
            "the operator must be told the file was ignored: {text:?}"
        );
    }

    #[test]
    fn an_invalid_env_value_is_reported_without_tracing() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = Vec::new();
        assert_eq!(
            capture_retention_with(Some("many".to_string()), dir.path(), &mut sink),
            DEFAULT_CAPTURE_RETENTION
        );
        let text = written(sink);
        assert!(
            text.starts_with("warning: DEVFLOW_CAPTURE_RETENTION=\"many\""),
            "the operator must be told the value was ignored: {text:?}"
        );
    }

    #[test]
    fn a_valid_config_writes_no_warning() {
        // Control for the three tests above: a readable, parsable file and a
        // valid value write nothing to the sink.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "capture_retention = 3\n").unwrap();
        let mut sink = Vec::new();
        assert_eq!(
            capture_retention_with(Some("4".to_string()), dir.path(), &mut sink),
            4
        );
        assert_eq!(load_config_to(dir.path(), &mut sink).capture_retention(), 3);
        assert_eq!(fallback_agent_to(dir.path(), &mut sink), Ok(None));
        let _ = git_flow_from(
            Ok(ResolvedBaseBranch {
                value: DEVELOP.to_string(),
                source: BaseBranchSource::Default,
            }),
            &mut sink,
        );
        assert_eq!(written(sink), "");
    }

    #[test]
    fn an_invalid_external_verify_value_is_warned() {
        let warning = external_verify_env_warning(Some("yes"));
        assert!(
            warning.as_deref().is_some_and(|text| text.starts_with(
                "warning: DEVFLOW_EXTERNAL_VERIFY_ENABLED=\"yes\" is not true or false"
            )),
            "an ignored value must be named in a warning: {warning:?}"
        );
    }

    #[test]
    fn a_valid_external_verify_value_is_not_warned() {
        // Control for the test above: the two values `external_verify_enabled`
        // accepts, and no value at all, say nothing.
        for value in [Some("true"), Some("false"), None] {
            assert_eq!(external_verify_env_warning(value), None, "{value:?}");
        }
    }

    #[test]
    fn an_invalid_base_branch_fallback_is_reported_without_tracing() {
        let mut sink = Vec::new();
        let config = git_flow_from(
            Err("devflow.toml `base_branch`: `main` is not a trunk".to_string()),
            &mut sink,
        );
        assert_eq!(config, GitFlowConfig::default());
        let text = written(sink);
        assert!(
            text.starts_with("warning: the base branch configuration is invalid")
                && text.contains("`develop`"),
            "the operator must be told the trunk fell back: {text:?}"
        );
    }

    #[test]
    fn an_unreadable_devflow_toml_fallback_agent_is_reported_without_tracing() {
        let dir = project_with_unreadable_config();
        let mut sink = Vec::new();
        assert_eq!(fallback_agent_to(dir.path(), &mut sink), Ok(None));
        let text = written(sink);
        assert!(
            text.starts_with("warning: could not read ") && text.contains("fallback_agent"),
            "the operator must be told no fallback was read: {text:?}"
        );
    }

    #[test]
    fn default_uses_hardcoded_constants() {
        let config = GitFlowConfig::default();
        assert_eq!(config.main, "main");
        assert_eq!(config.develop, "develop");
        assert_eq!(config.feature_prefix, "feature/");
    }

    #[test]
    fn missing_file_uses_devflow_defaults() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(load_config(dir.path()), DevflowConfig::default());
    }

    #[test]
    fn file_overrides_capture_retention_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "capture_retention = 9\n").unwrap();

        assert_eq!(load_config(dir.path()).capture_retention(), 9);
    }

    #[test]
    fn env_overrides_file_capture_retention() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "capture_retention = 9\n").unwrap();

        assert_eq!(
            capture_retention_with(Some("12".to_owned()), dir.path(), &mut Vec::new()),
            12
        );
    }

    #[test]
    fn env_overrides_file_external_verification() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "external_verify_enabled = false\n",
        )
        .unwrap();

        assert!(external_verify_enabled_with(
            Some("true".to_owned()),
            dir.path()
        ));
    }

    #[test]
    fn malformed_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "capture_retention =\n").unwrap();

        assert_eq!(load_config(dir.path()), DevflowConfig::default());
    }

    /// v4.0 removed the Ship gate's pre-authorization (D-01). A `devflow.toml`
    /// written for 3.x may still carry `yes_ship`; it must load without error
    /// and the key must change nothing. `capture_retention` sits beside it so
    /// the file is known to have parsed: a parse failure would also return the
    /// defaults, and that would make this test pass for the wrong reason.
    #[test]
    fn a_leftover_yes_ship_key_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            // Split so the removed-surface scan does not read this control as a leftover.
            concat!("yes", "_ship = true\ncapture_retention = 9\n"),
        )
        .unwrap();

        assert_eq!(
            config_parse_error(dir.path()),
            None,
            concat!("a leftover yes", "_ship key must not fail the load")
        );
        assert_eq!(
            load_config(dir.path()),
            DevflowConfig {
                capture_retention: 9,
                ..DevflowConfig::default()
            },
            concat!(
                "the file parsed (capture_retention is 9) and yes",
                "_ship had no effect"
            )
        );
    }

    /// v4.0 removed the Ship stage and its review angles (D-01). A
    /// `devflow.toml` written for 3.x may still carry `review_angles`; it must
    /// load without error, and the key changes nothing.
    #[test]
    fn a_leftover_review_angles_key_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "review_angles = [\"security\"]\ncapture_retention = 9\n",
        )
        .unwrap();

        assert_eq!(
            config_parse_error(dir.path()),
            None,
            "a leftover review_angles key must not fail the load"
        );
        assert_eq!(
            load_config(dir.path()),
            DevflowConfig {
                capture_retention: 9,
                ..DevflowConfig::default()
            },
            "the file parsed (capture_retention is 9) and review_angles had no effect"
        );
    }

    // -----------------------------------------------------------------
    // 45-01 / D-01 / AUTO-01: configurable base branch resolution.
    // -----------------------------------------------------------------

    /// THE NEGATIVE CONTROL FOR THE WHOLE PHASE: with no `devflow.toml` and
    /// no `DEVFLOW_BASE_BRANCH`, every existing project must resolve exactly
    /// what it resolved before this key existed. If this test breaks, the
    /// change silently moved every project's trunk.
    #[test]
    fn base_branch_defaults_to_develop_with_no_config() {
        let dir = tempfile::tempdir().unwrap();

        let resolved =
            base_branch_with(None, dir.path()).expect("default resolution is infallible");
        assert_eq!(resolved.value, DEVELOP);
        assert_eq!(resolved.source, BaseBranchSource::Default);
    }

    #[test]
    fn base_branch_reads_devflow_toml() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\"\n",
        )
        .unwrap();

        let resolved = base_branch_with(None, dir.path()).expect("a valid file value resolves");
        assert_eq!(resolved.value, "workspace/example");
        assert_eq!(resolved.source, BaseBranchSource::ConfigFile);
    }

    #[test]
    fn base_branch_env_beats_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\"\n",
        )
        .unwrap();

        let resolved = base_branch_with(Some("other/branch".to_owned()), dir.path())
            .expect("a valid env value resolves");
        assert_eq!(resolved.value, "other/branch");
        assert_eq!(resolved.source, BaseBranchSource::Env);
    }

    /// `env_value`'s documented empty-string filter: an exported-but-empty
    /// variable is not a configuration, so the file value still wins.
    #[test]
    fn base_branch_empty_env_falls_through_to_file() {
        const NAME: &str = "config::tests::base_branch_empty_env_falls_through_to_file";
        if !crate::test_support::in_child_test(NAME) {
            return run_with_base_branch_env(NAME, "");
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\"\n",
        )
        .unwrap();

        let resolved = base_branch(dir.path()).expect("a valid file value resolves");
        assert_eq!(resolved.value, "workspace/example");
        assert_eq!(resolved.source, BaseBranchSource::ConfigFile);
    }

    /// THE POINT OF THE FALLIBLE RESOLVER (review round 2). A resolver that
    /// warned and fell through to `DEVELOP` would make this plan's
    /// `main`-refusal truth unobservable for the most direct way to
    /// configure it: the operator would get a `tracing::warn!` nobody reads
    /// and a silent trunk substitution. Assert on the resolver's OWN return
    /// value, not on a later refusal in `commands::start`.
    #[test]
    fn base_branch_errors_on_an_explicitly_configured_production_branch() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            format!("base_branch = \"{MAIN}\"\n"),
        )
        .unwrap();

        let err = base_branch_with(None, dir.path()).expect_err("the production branch is refused");
        assert!(
            err.contains(MAIN),
            "error must name the offending value: {err}"
        );
        assert!(
            err.contains("devflow.toml"),
            "error must identify the config file as the source: {err}"
        );

        // The same value through the environment instead. The source
        // attribution is asserted independently: an error naming the file
        // while the value came from the environment sends the operator to
        // the wrong place.
        let err = base_branch_with(Some(MAIN.to_owned()), dir.path())
            .expect_err("the production branch is refused");
        assert!(
            err.contains(MAIN),
            "error must name the offending value: {err}"
        );
        assert!(
            err.contains("DEVFLOW_BASE_BRANCH"),
            "error must identify the environment variable as the source: {err}"
        );

        // NEGATIVE CONTROL: with neither source set the resolver is `Ok`,
        // proving the refusal is about the VALUE and not about the presence
        // of a config file or an environment variable.
        std::fs::remove_file(dir.path().join("devflow.toml")).unwrap();
        let resolved =
            base_branch_with(None, dir.path()).expect("neither source set means no refusal");
        assert_eq!(resolved.value, DEVELOP);
        assert_eq!(resolved.source, BaseBranchSource::Default);
    }

    #[test]
    fn base_branch_errors_on_an_explicitly_configured_blank_or_flag_shaped_value() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "base_branch = \"   \"\n").unwrap();
        assert!(
            base_branch_with(None, dir.path()).is_err(),
            "a whitespace-only file value must not fall back"
        );

        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"--upload-pack=touch /tmp/x\"\n",
        )
        .unwrap();
        assert!(
            base_branch_with(None, dir.path()).is_err(),
            "a flag-shaped file value must not fall back"
        );

        let clean = tempfile::tempdir().unwrap();
        assert!(
            base_branch_with(Some("--upload-pack=touch /tmp/x".to_owned()), clean.path()).is_err(),
            "a flag-shaped env value must not fall back"
        );
    }

    /// NEGATIVE CONTROL is the whole test: `main` and `feature_prefix` must
    /// NOT move. Only the trunk is substituted.
    #[test]
    fn git_flow_for_project_replaces_develop_only() {
        const NAME: &str = "config::tests::git_flow_for_project_replaces_develop_only";
        if !crate::test_support::in_child_test(NAME) {
            return run_with_base_branch_env(NAME, "");
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\"\n",
        )
        .unwrap();

        let config = git_flow_for_project(dir.path());
        assert_eq!(config.develop, "workspace/example");
        assert_eq!(config.main, MAIN);
        assert_eq!(config.feature_prefix, FEATURE_PREFIX);
    }

    /// CR-02 (45-REVIEW.md): a run's persisted base outranks whatever the
    /// CURRENT process would resolve, because the process that merges the
    /// phase branch is not the process that read `DEVFLOW_BASE_BRANCH`.
    #[test]
    fn git_flow_for_run_prefers_the_persisted_base_over_ambient_config() {
        const NAME: &str =
            "config::tests::git_flow_for_run_prefers_the_persisted_base_over_ambient_config";
        if !crate::test_support::in_child_test(NAME) {
            return run_with_base_branch_env(NAME, "");
        }
        let dir = tempfile::tempdir().unwrap();
        // Ambient configuration deliberately disagrees with the persisted
        // value, so the two sources are distinguishable.
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/from-file\"\n",
        )
        .unwrap();

        let persisted = git_flow_for_run(dir.path(), Some("workspace/persisted"));
        assert_eq!(persisted.develop, "workspace/persisted");
        assert_eq!(persisted.main, MAIN);
        assert_eq!(persisted.feature_prefix, FEATURE_PREFIX);

        // NEGATIVE CONTROL: the SAME call on the SAME root with nothing
        // persisted must fall through to the resolver and pick up the file
        // value. Without this half the test also passes against a function
        // that ignores the project root entirely, and against one that
        // simply echoes whatever it is handed.
        let ambient = git_flow_for_run(dir.path(), None);
        assert_eq!(ambient.develop, "workspace/from-file");
    }

    /// agy (external review, 2026-09-02): `base_branch`'s doc comment
    /// promises it is FAIL-HARD on an explicitly supplied value, and that
    /// promise held only for a value TOML could parse. A `devflow.toml` with
    /// a syntax error fell into `load_config`'s warn-and-default path, whose
    /// `base_branch: None` is indistinguishable here from "no key set" — so
    /// the resolver returned the `Default`/`develop` arm and the operator's
    /// configured trunk was silently substituted, which is exactly the hole
    /// review round 2 closed for the value and left open for the file.
    #[test]
    fn base_branch_refuses_an_unparseable_config_rather_than_defaulting() {
        let dir = tempfile::tempdir().unwrap();
        // An unterminated string: the key is present and clearly intended,
        // but the file does not parse.
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\n",
        )
        .unwrap();

        let err = base_branch_with(None, dir.path())
            .expect_err("an unparseable config must not fall back");
        assert!(
            err.contains("devflow.toml"),
            "message must name the file the operator has to fix: {err}"
        );

        // NEGATIVE CONTROL 1: the same key in a file that DOES parse must
        // still resolve. Without this the test also passes against a
        // `base_branch` that refuses every configured value outright.
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/example\"\n",
        )
        .unwrap();
        let resolved =
            base_branch_with(None, dir.path()).expect("a parseable config still resolves");
        assert_eq!(resolved.value, "workspace/example");
        assert_eq!(resolved.source, BaseBranchSource::ConfigFile);

        // NEGATIVE CONTROL 2: no file at all is still the infallible
        // `Default` arm, not an error. Without this the test also passes
        // against a `base_branch` that treats any unreadable file as fatal.
        std::fs::remove_file(dir.path().join("devflow.toml")).unwrap();
        let defaulted =
            base_branch_with(None, dir.path()).expect("a missing config is not an error");
        assert_eq!(defaulted.value, DEVELOP);
        assert_eq!(defaulted.source, BaseBranchSource::Default);
    }

    /// codex (external review, 2026-09-02, CR-45-02): `State` is a JSON file
    /// on disk, so a persisted base is not automatically one `start`
    /// validated. Trusting it verbatim made `start`'s production-branch
    /// refusal bypassable by editing `.devflow/state-NN.json`, which then
    /// merged the phase branch into `main`.
    #[test]
    fn git_flow_for_run_refuses_a_persisted_base_that_start_would_have_rejected() {
        const NAME: &str = "config::tests::git_flow_for_run_refuses_a_persisted_base_that_start_would_have_rejected";
        if !crate::test_support::in_child_test(NAME) {
            return run_with_base_branch_env(NAME, "");
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("devflow.toml"),
            "base_branch = \"workspace/from-file\"\n",
        )
        .unwrap();

        // The production branch is what `validate_base_branch` exists to
        // refuse, and the merge target is the consequence that matters.
        let hijacked = git_flow_for_run(dir.path(), Some(MAIN));
        assert_ne!(
            hijacked.develop, MAIN,
            "a persisted `main` must never become the merge target"
        );
        assert_eq!(
            hijacked.develop, "workspace/from-file",
            "a refused persisted base falls back to the resolver, not to a hardcoded trunk"
        );

        // A flag-shaped value is argument injection (T-45-03) and is
        // refused on the same path.
        assert_eq!(
            git_flow_for_run(dir.path(), Some("--upload-pack=touch /tmp/pwn")).develop,
            "workspace/from-file"
        );

        // NEGATIVE CONTROL: a LEGITIMATE persisted base must still win over
        // ambient configuration. Without this half the test also passes
        // against a `git_flow_for_run` that ignores the persisted value
        // entirely — which would re-open CR-02, the defect the parameter
        // was added to fix.
        assert_eq!(
            git_flow_for_run(dir.path(), Some("workspace/persisted")).develop,
            "workspace/persisted"
        );
    }

    #[test]
    fn validate_base_branch_refuses_main() {
        let err = validate_base_branch(MAIN).expect_err("the production branch is refused");
        assert!(err.contains(MAIN), "message must name the branch: {err}");
        // WR-02 / 999.10: no absolute host path, no derived username.
        assert!(!err.contains("/home"), "message leaked a host path: {err}");
        assert!(!err.contains("/Users"), "message leaked a host path: {err}");
        if let Ok(user) = std::env::var("USER")
            && !user.is_empty()
        {
            assert!(
                !err.contains(&user),
                "message leaked the host username: {err}"
            );
        }
    }

    #[test]
    fn validate_base_branch_refuses_flag_shaped_and_blank() {
        assert!(validate_base_branch("--upload-pack=x").is_err());
        assert!(validate_base_branch("-x").is_err());
        assert!(validate_base_branch("").is_err());
        assert!(validate_base_branch("   ").is_err());
        // NEGATIVE CONTROL: without this the validator could reject
        // everything and every `Err` assertion above would still pass.
        assert!(validate_base_branch("workspace/example").is_ok());
        assert!(validate_base_branch(DEVELOP).is_ok());
    }

    /// R-3 (Phase 51): the standing `fallback_agent` key. No file and no key
    /// arm nothing; an agent name resolves; a value that names no agent, or a
    /// file that does not parse, is an error naming the key and the file
    /// rather than a silently unarmed fallback.
    #[test]
    fn fallback_agent_key_resolves_from_devflow_toml() {
        let resolve = |contents: Option<&str>| {
            let dir = tempfile::tempdir().unwrap();
            if let Some(contents) = contents {
                std::fs::write(dir.path().join("devflow.toml"), contents).unwrap();
            }
            fallback_agent(dir.path())
        };

        assert_eq!(resolve(None), Ok(None), "no devflow.toml arms nothing");
        assert_eq!(
            resolve(Some("capture_retention = 9\n")),
            Ok(None),
            "a file without the key arms nothing"
        );
        assert_eq!(
            resolve(Some("fallback_agent = \"codex\"\n")),
            Ok(Some(AgentKind::Codex)),
            "an agent name resolves to that agent"
        );
        // The spellings `--fallback-agent` accepts, through the same parser.
        assert_eq!(
            resolve(Some("fallback_agent = \"Codex\"\n")),
            Ok(Some(AgentKind::Codex)),
            "the key is case-insensitive, like the flag"
        );
        assert_eq!(
            resolve(Some("fallback_agent = \"open-code\"\n")),
            Ok(Some(AgentKind::OpenCode)),
            "the key accepts `open-code`, like the flag"
        );

        let unknown = resolve(Some("fallback_agent = \"nosuch\"\n"))
            .expect_err("a value naming no agent is refused");
        assert!(
            unknown.contains("fallback_agent") && unknown.contains("devflow.toml"),
            "the refusal names the key and the file: {unknown}"
        );

        let unparseable = resolve(Some("fallback_agent = \n"));
        assert!(
            unparseable.is_err(),
            "a file that does not parse is refused, not read as no key: {unparseable:?}"
        );

        // A syntax error elsewhere in a file with no `fallback_agent` key is a
        // file problem, not a key problem: the refusal must not send the
        // operator to remove a key they never set.
        let broken = resolve(Some("capture_retention = [9\n"))
            .expect_err("a file that does not parse is refused");
        assert!(
            broken.starts_with("devflow.toml: "),
            "the refusal names the file: {broken}"
        );
        assert!(
            !broken.contains("fallback_agent"),
            "a parse error does not blame the fallback_agent key: {broken}"
        );

        // A parseable file whose value is not an agent name keeps the
        // key-specific refusal.
        let not_a_string = resolve(Some("fallback_agent = 3\n"))
            .expect_err("a value that is not a string is refused");
        assert!(
            not_a_string.contains("cannot read `fallback_agent`"),
            "the refusal names the key: {not_a_string}"
        );
    }

    /// The triage config for a project whose `devflow.toml` holds `contents`,
    /// and the warning lines it wrote.
    fn triage_for(contents: Option<&str>) -> (AutoAnswerConfig, String) {
        let dir = tempfile::tempdir().unwrap();
        if let Some(contents) = contents {
            std::fs::write(dir.path().join("devflow.toml"), contents).unwrap();
        }
        let mut sink = Vec::new();
        let config = auto_answer_config_to(dir.path(), &mut sink);
        (config, String::from_utf8(sink).unwrap())
    }

    #[test]
    fn auto_answer_is_off_by_default() {
        for contents in [
            None,
            Some("capture_retention = 3\n"),
            Some("[auto_answer]\n"),
        ] {
            let (config, warnings) = triage_for(contents);
            assert!(!config.enabled, "{contents:?} must leave auto-answer off");
            assert_eq!(warnings, "", "{contents:?} must not warn");
        }
    }

    #[test]
    fn a_leftover_triage_table_warns_and_stays_off() {
        let (config, warnings) = triage_for(Some("[triage]\nenabled = true\n"));
        assert!(!config.enabled, "a [triage] table turned auto-answer on");
        assert_eq!(
            warnings,
            "warning: devflow.toml [triage] was renamed to [auto_answer]; the [triage] table \
             is ignored and auto-answer is off\n"
        );
    }

    #[test]
    fn an_auto_answer_table_beside_a_leftover_triage_table_is_used() {
        let (config, warnings) = triage_for(Some(
            "[triage]\nthreshold = 0.1\n[auto_answer]\nenabled = true\nthreshold = 0.8\n",
        ));
        assert!(config.enabled);
        assert_eq!(config.threshold, Some(0.8));
        assert_eq!(
            warnings,
            "warning: devflow.toml [triage] was renamed to [auto_answer]; the [triage] table \
             is ignored\n"
        );
    }

    #[test]
    fn an_invalid_threshold_escalates_everything() {
        for key in ["threshold", "pre_check_threshold"] {
            for value in ["\"high\"", "-0.1", "1.5", "nan", "2"] {
                let (config, warnings) = triage_for(Some(&format!(
                    "[auto_answer]\nenabled = true\n{key} = {value}\n"
                )));
                let resolved = if key == "threshold" {
                    config.threshold
                } else {
                    config.pre_check_threshold
                };
                assert_eq!(resolved, None, "{key} = {value} must escalate everything");
                assert!(
                    warnings.contains(&format!("warning: devflow.toml [auto_answer] {key}"))
                        && warnings.contains("escalating every question"),
                    "{key} = {value} must warn: {warnings:?}"
                );
            }
        }
    }

    #[test]
    fn a_valid_threshold_is_used() {
        for (value, expected) in [("0.9", 0.9), ("1", 1.0), ("0", 0.0)] {
            let (config, warnings) = triage_for(Some(&format!(
                "[auto_answer]\nenabled = true\nthreshold = {value}\npre_check_threshold = {value}\n"
            )));
            assert_eq!(config.threshold, Some(expected), "threshold = {value}");
            assert_eq!(
                config.pre_check_threshold,
                Some(expected),
                "pre_check = {value}"
            );
            assert_eq!(warnings, "", "threshold = {value} must not warn");
        }
    }

    #[test]
    fn a_configured_threshold_overrides_the_default() {
        let (absent, _) = triage_for(Some("[auto_answer]\nenabled = true\n"));
        assert_eq!(absent.threshold, crate::auto_answer::DEFAULT_THRESHOLD);
        assert_eq!(
            absent.pre_check_threshold,
            crate::auto_answer::DEFAULT_PRE_CHECK_THRESHOLD
        );
        for value in [0.25, 0.75] {
            let (config, warnings) = triage_for(Some(&format!(
                "[auto_answer]\nenabled = true\nthreshold = {value}\npre_check_threshold = {value}\n"
            )));
            assert_eq!(config.threshold, Some(value));
            assert_eq!(config.pre_check_threshold, Some(value));
            assert_eq!(warnings, "");
        }
    }

    #[test]
    fn a_non_bool_enabled_turns_auto_answer_off() {
        let (config, warnings) = triage_for(Some("[auto_answer]\nenabled = \"yes\"\n"));
        assert!(!config.enabled);
        assert!(
            warnings.contains("warning: devflow.toml [auto_answer] enabled"),
            "a non-bool enabled must warn: {warnings:?}"
        );
        let (control, control_warnings) = triage_for(Some("[auto_answer]\nenabled = true\n"));
        assert!(control.enabled, "a bool enabled turns triage on");
        assert_eq!(control_warnings, "");
    }

    #[test]
    fn audit_rate_defaults_to_a_tenth() {
        for (table, expected) in [
            ("", 0.1),
            ("audit_rate = 0\n", 0.0),
            ("audit_rate = 1\n", 1.0),
            ("audit_rate = 0.25\n", 0.25),
        ] {
            let (config, warnings) =
                triage_for(Some(&format!("[auto_answer]\nenabled = true\n{table}")));
            assert_eq!(config.audit_rate, expected, "{table:?}");
            assert_eq!(warnings, "", "{table:?} must not warn");
        }
    }

    #[test]
    fn an_invalid_audit_rate_audits_every_question() {
        for value in ["1.5", "-0.1", "\"x\"", "nan"] {
            let (config, warnings) = triage_for(Some(&format!(
                "[auto_answer]\nenabled = true\naudit_rate = {value}\n"
            )));
            assert_eq!(config.audit_rate, 1.0, "{value} must audit every question");
            assert_eq!(warnings.lines().count(), 1, "{value}: {warnings:?}");
            assert!(
                warnings.starts_with("warning: devflow.toml [auto_answer] audit_rate = "),
                "{value}: {warnings:?}"
            );
            assert!(
                warnings.ends_with(" is not a probability in [0, 1]; auditing every question\n"),
                "{value}: {warnings:?}"
            );
        }
    }

    /// The rules `contents` (no devflow.toml for `None`) holds, and the warnings.
    fn rules_for(contents: Option<&str>) -> (Vec<StandingAnswer>, String) {
        let dir = tempfile::tempdir().unwrap();
        if let Some(contents) = contents {
            std::fs::write(dir.path().join("devflow.toml"), contents).unwrap();
        }
        let mut sink = Vec::new();
        let rules = standing_answers_to(dir.path(), &mut sink);
        (rules, written(sink))
    }

    /// The names of `rules`, in order.
    fn rule_names(rules: &[StandingAnswer]) -> Vec<&str> {
        rules.iter().map(|rule| rule.name.as_str()).collect()
    }

    const VALID_RULE: &str = "[[standing_answer]]\nname = \"research-first\"\n\
         question_prefix = \"Research before planning\"\nrecommended = \"research\"\n";

    /// The `[[standing_answer]]` table this repository's devflow.toml carries,
    /// line for line. No test reads that file: develop never carries it.
    const RESEARCH_FIRST_RULE: &str = r#"[[standing_answer]]
name = "research-first"
question_prefix = "Research before planning"
recommended = "research"
"#;

    #[test]
    fn the_research_first_rule_loads_with_no_warning() {
        let (rules, warnings) = rules_for(Some(RESEARCH_FIRST_RULE));
        assert_eq!(warnings, "");
        assert_eq!(rule_names(&rules), ["research-first"]);
        assert_eq!(rules[0].question_prefix, "Research before planning");
        assert_eq!(
            rules[0].answer,
            RuleAnswer::Recommended("research".to_string())
        );

        let misspelled = RESEARCH_FIRST_RULE.replace("recommended =", "recomended =");
        let (rules, warnings) = rules_for(Some(&misspelled));
        assert!(rules.is_empty(), "{warnings}");
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
    }

    #[test]
    fn a_name_an_invalid_entry_also_uses_skips_the_valid_entry() {
        let invalid_twin = "[[standing_answer]]\nname = \"research-first\"\n\
             question_prefix = \"Research before planning\"\nrecommended = \"research\"\n\
             option = \"skip\"\n";
        let (rules, warnings) = rules_for(Some(&format!("{VALID_RULE}\n{invalid_twin}")));
        assert_eq!(rule_names(&rules), Vec::<&str>::new(), "{warnings}");
        assert!(
            warnings.contains("it sets both recommended and option"),
            "{warnings}"
        );
        assert!(
            warnings.contains("the name is used by more than one entry"),
            "{warnings}"
        );

        let renamed = invalid_twin.replace("research-first", "other-rule");
        let (rules, warnings) = rules_for(Some(&format!("{VALID_RULE}\n{renamed}")));
        assert_eq!(rule_names(&rules), ["research-first"], "{warnings}");
    }

    #[test]
    fn an_unreadable_devflow_toml_says_no_standing_answers_apply() {
        let assert_unreadable_warning = |dir: &Path| {
            let mut sink = Vec::new();
            let rules = standing_answers_to(dir, &mut sink);
            let warnings = written(sink);
            assert!(rules.is_empty(), "{rules:?}");
            assert!(
                warnings.contains("warning: devflow.toml could not be read ("),
                "{warnings:?}"
            );
            assert!(
                warnings.contains("; no standing answers apply"),
                "{warnings:?}"
            );
        };
        let non_utf8 = tempfile::tempdir().unwrap();
        std::fs::write(non_utf8.path().join("devflow.toml"), [0xff, 0xfe, 0x00]).unwrap();
        assert_unreadable_warning(non_utf8.path());
        assert_unreadable_warning(project_with_unreadable_config().path());

        // Control: no devflow.toml, no warning.
        let (rules, warnings) = rules_for(None);
        assert!(rules.is_empty(), "{rules:?}");
        assert_eq!(warnings, "");
    }

    #[test]
    fn standing_answers_are_read_in_file_order() {
        let (rules, warnings) = rules_for(Some(&format!(
            "{VALID_RULE}\n[[standing_answer]]\nname = \"always-skip\"\n\
             question_prefix = \"Skip?\"\noption = \"skip\"\n"
        )));
        assert_eq!(warnings, "");
        assert_eq!(rule_names(&rules), ["research-first", "always-skip"]);
        assert_eq!(rules[0].question_prefix, "Research before planning");
        assert_eq!(
            rules[0].answer,
            RuleAnswer::Recommended("research".to_string())
        );
        assert_eq!(rules[1].answer, RuleAnswer::Option("skip".to_string()));
    }

    #[test]
    fn no_standing_answers_is_no_rules_and_no_warning() {
        for contents in [None, Some("[auto_answer]\nenabled = true\n")] {
            let (rules, warnings) = rules_for(contents);
            assert!(rules.is_empty(), "{contents:?}: {rules:?}");
            assert_eq!(warnings, "", "{contents:?}");
        }
    }

    #[test]
    fn an_invalid_standing_answer_warns_and_is_skipped() {
        let invalid = [
            ("question_prefix = \"Q\"\noption = \"a\"\n", "name"),
            (
                "name = \"Bad Name\"\nquestion_prefix = \"Q\"\noption = \"a\"\n",
                "name",
            ),
            (
                "name = \"empty\"\nquestion_prefix = \"\"\noption = \"a\"\n",
                "question_prefix",
            ),
            (
                "name = \"both\"\nquestion_prefix = \"Q\"\nrecommended = \"a\"\noption = \"a\"\n",
                "recommended",
            ),
            (
                "name = \"neither\"\nquestion_prefix = \"Q\"\n",
                "recommended",
            ),
            (
                "name = \"unknown-key\"\nquestion_prefix = \"Q\"\noption = \"a\"\n\
                 options = [\"research\"]\n",
                "options",
            ),
            (
                "name = \"number\"\nquestion_prefix = \"Q\"\nrecommended = 3\n",
                "recommended",
            ),
        ];
        let mut contents = VALID_RULE.to_string();
        for (entry, _) in invalid {
            contents.push_str(&format!("\n[[standing_answer]]\n{entry}"));
        }

        let (rules, warnings) = rules_for(Some(&contents));

        assert_eq!(rule_names(&rules), ["research-first"], "{warnings}");
        let lines: Vec<&str> = warnings.lines().collect();
        assert_eq!(lines.len(), invalid.len(), "{warnings}");
        for (index, (line, (_, problem))) in lines.iter().zip(invalid).enumerate() {
            let position = format!("#{} ", index + 2);
            assert!(
                line.starts_with(&format!(
                    "warning: devflow.toml [[standing_answer]] {position}"
                )),
                "{line}"
            );
            assert!(line.contains(problem), "{line} names {problem}");
            assert!(line.ends_with("; it is skipped"), "{line}");
        }
    }

    #[test]
    fn a_duplicate_rule_name_skips_every_rule_with_it() {
        let rule = |name: &str| {
            format!(
                "[[standing_answer]]\nname = \"{name}\"\nquestion_prefix = \"Q\"\n\
                 option = \"a\"\n"
            )
        };
        let (rules, warnings) = rules_for(Some(&format!(
            "{}\n{}\n{}",
            rule("x"),
            rule("y"),
            rule("x")
        )));
        assert_eq!(rule_names(&rules), ["y"], "{warnings}");
        let lines: Vec<&str> = warnings.lines().collect();
        assert_eq!(lines.len(), 1, "{warnings}");
        assert!(
            lines[0].starts_with("warning: devflow.toml [[standing_answer]]"),
            "{warnings}"
        );
        assert!(lines[0].contains("(x)"), "{warnings}");
    }

    #[test]
    fn an_unparsable_devflow_toml_warns_on_the_standing_answers_path() {
        let (rules, warnings) = rules_for(Some("[auto_answer\nenabled = true\n"));
        assert!(rules.is_empty(), "{rules:?}");
        let lines: Vec<&str> = warnings.lines().collect();
        assert_eq!(lines.len(), 1, "one warning, not silence: {warnings:?}");
        assert!(
            lines[0].starts_with("warning: devflow.toml does not parse ("),
            "{warnings:?}"
        );
        assert!(
            lines[0].ends_with("); no standing answers apply"),
            "{warnings:?}"
        );
    }

    /// The `warning:` lines one [`question_config_to`] read of `dir` writes.
    fn question_config_warnings(dir: &Path) -> Vec<String> {
        let mut sink = Vec::new();
        let config = question_config_to(dir, &mut sink);
        assert!(config.standing_answers.is_empty(), "{config:?}");
        written(sink).lines().map(str::to_owned).collect()
    }

    #[test]
    fn one_config_read_warns_once_for_an_unreadable_devflow_toml() {
        let lines = question_config_warnings(project_with_unreadable_config().path());
        assert_eq!(
            lines.len(),
            1,
            "one read of an unreadable devflow.toml warns once: {lines:?}"
        );
        assert!(lines[0].contains("could not be read ("), "{lines:?}");
    }

    #[test]
    fn one_config_read_warns_once_for_an_unparsable_devflow_toml() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), "[auto_answer\n").unwrap();
        let lines = question_config_warnings(dir.path());
        assert_eq!(
            lines.len(),
            1,
            "one read of an unparsable devflow.toml warns once: {lines:?}"
        );
        assert!(lines[0].contains("does not parse ("), "{lines:?}");
    }

    #[test]
    fn a_standing_answer_value_that_is_not_an_array_of_tables_warns() {
        let (rules, warnings) = rules_for(Some("standing_answer = \"x\"\n"));
        assert!(rules.is_empty(), "{rules:?}");
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(
            warnings.trim_end().ends_with("; no standing answers apply"),
            "{warnings}"
        );
    }

    // --- The approved calibration in force (#386, D-16, D-17) ---

    use crate::auto_answer::{EscalateReason, ThresholdSource, UNAVAILABLE_CONFIG_ERROR};
    use serde_json::{Value, json};

    const PROPOSAL_ID: &str = "a1b2c3d4e5f60718";

    /// `[auto_answer] enabled = true` followed by `keys`.
    fn enabled_with(keys: &str) -> String {
        format!("[auto_answer]\nenabled = true\n{keys}")
    }

    /// A `thresholds` proposal line for `model`, recorded with no
    /// `devflow.toml` keys; edit its `explicit_*` fields to pin one.
    fn thresholds_line(model: &str, pre_check: f64, option: f64) -> Value {
        json!({
            "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
            "model": model, "labels_total": 20, "window_labels": 20,
            "last_label": "20:q20", "outcome": "thresholds",
            "pre_check_threshold": pre_check, "threshold": option,
            "rule_pre_check": {"choice": "chosen", "threshold": pre_check,
                               "answered": 20, "agreeing": 20},
            "rule_option": {"choice": "chosen", "threshold": option,
                            "answered": 20, "agreeing": 20},
            "proposed_pre_check": {"threshold": pre_check, "answered": 20, "agreeing": 20},
            "proposed_option": {"threshold": option, "answered": 20, "agreeing": 20},
            "bounded_by": [], "in_force_threshold": 0.92,
            "in_force_pre_check_threshold": 0.37,
            "explicit_threshold": null, "explicit_pre_check_threshold": null,
        })
    }

    /// An `escalate_all` proposal line for the default model.
    fn escalate_all_line() -> Value {
        json!({
            "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
            "model": crate::auto_answer::DEFAULT_MODEL, "labels_total": 20,
            "window_labels": 20, "last_label": "20:q20", "outcome": "escalate_all",
            "pre_check_threshold": null, "threshold": null,
            "rule_pre_check": {"choice": "none_qualifies"},
            "rule_option": {"choice": "not_computed"},
            "proposed_pre_check": null, "proposed_option": null,
            "bounded_by": [], "in_force_threshold": 0.92,
            "in_force_pre_check_threshold": 0.37,
            "explicit_threshold": null, "explicit_pre_check_threshold": null,
        })
    }

    /// The operator's approval of [`PROPOSAL_ID`].
    fn approval_line() -> Value {
        json!({"v": 1, "record": "approval", "proposal_id": PROPOSAL_ID,
               "ts": 2, "approved_by": "op"})
    }

    /// A proposal line for the default model at `pre_check` / `option`.
    fn default_model_line(pre_check: f64, option: f64) -> Value {
        thresholds_line(crate::auto_answer::DEFAULT_MODEL, pre_check, option)
    }

    /// The config for a project whose `devflow.toml` is `toml` and whose
    /// `.devflow/calibration.jsonl` holds `history`, and the warnings.
    fn resolved_with(toml: &str, history: &[Value]) -> (AutoAnswerConfig, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), toml).unwrap();
        if !history.is_empty() {
            std::fs::create_dir_all(dir.path().join(".devflow")).unwrap();
            let text: String = history.iter().map(|line| format!("{line}\n")).collect();
            std::fs::write(crate::calibration::calibration_path(dir.path()), text).unwrap();
        }
        let mut sink = Vec::new();
        let config = auto_answer_config_to(dir.path(), &mut sink);
        (config, String::from_utf8(sink).unwrap())
    }

    fn calibrated() -> ThresholdSource {
        ThresholdSource::Calibrated {
            proposal_id: PROPOSAL_ID.to_string(),
        }
    }

    fn unavailable_config_error() -> ThresholdSource {
        ThresholdSource::Unavailable {
            reason: UNAVAILABLE_CONFIG_ERROR,
        }
    }

    #[test]
    fn an_approved_calibration_replaces_the_default() {
        let (config, warnings) = resolved_with(
            &enabled_with(""),
            &[default_model_line(0.35, 0.90), approval_line()],
        );
        assert_eq!(config.threshold, Some(0.90));
        assert_eq!(config.pre_check_threshold, Some(0.35));
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_source, calibrated());
        assert_eq!(warnings, "");
    }

    #[test]
    fn an_explicit_threshold_wins_over_an_approved_calibration() {
        for pin in [0.95, 0.90] {
            let mut line = default_model_line(0.35, pin);
            line["explicit_threshold"] = json!(pin);
            let (config, warnings) = resolved_with(
                &enabled_with(&format!("threshold = {pin:?}\n")),
                &[line, approval_line()],
            );
            assert_eq!(config.threshold, Some(pin), "pin {pin}");
            assert_eq!(
                config.threshold_source,
                ThresholdSource::Explicit,
                "pin {pin}"
            );
            assert_eq!(config.pre_check_threshold, Some(0.35), "pin {pin}");
            assert_eq!(config.pre_check_source, calibrated(), "pin {pin}");
            assert_eq!(warnings, "", "pin {pin}");
        }
    }

    #[test]
    fn a_pending_proposal_changes_nothing() {
        let (config, _) = resolved_with(&enabled_with(""), &[default_model_line(0.35, 0.90)]);
        assert_eq!(config.threshold, Some(0.92));
        assert_eq!(config.pre_check_threshold, Some(0.37));
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_source, ThresholdSource::Default);
    }

    #[test]
    fn a_calibration_for_another_model_does_not_apply() {
        let (config, _) = resolved_with(
            &enabled_with(""),
            &[thresholds_line("jev-0.0.1", 0.35, 0.90), approval_line()],
        );
        assert_eq!(config.threshold, Some(0.92));
        assert_eq!(config.pre_check_threshold, Some(0.37));
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_source, ThresholdSource::Default);
    }

    #[test]
    fn an_approved_escalate_all_keeps_scoring() {
        let (config, _) = resolved_with(&enabled_with(""), &[escalate_all_line(), approval_line()]);
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_source, calibrated());
        assert_eq!(
            config.shadow_scoring,
            Some(EscalateReason::CalibratedEscalateAll)
        );
        assert!(!config.config_error);
    }

    #[test]
    fn an_approved_escalate_all_with_both_thresholds_explicit_changes_nothing() {
        let mut line = escalate_all_line();
        line["explicit_threshold"] = json!(0.95);
        line["explicit_pre_check_threshold"] = json!(0.4);
        let (config, _) = resolved_with(
            &enabled_with("threshold = 0.95\npre_check_threshold = 0.4\n"),
            &[line, approval_line()],
        );
        assert_eq!(config.threshold, Some(0.95));
        assert_eq!(config.pre_check_threshold, Some(0.4));
        assert_eq!(config.threshold_source, ThresholdSource::Explicit);
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
        assert_eq!(config.shadow_scoring, None);
    }

    #[test]
    fn a_config_error_does_not_score() {
        let (config, _) = resolved_with(
            &enabled_with("model = 3\n"),
            &[default_model_line(0.35, 0.90), approval_line()],
        );
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.shadow_scoring, None);
        assert!(config.config_error);
        assert_eq!(config.threshold_source, unavailable_config_error());
        assert_eq!(config.pre_check_source, unavailable_config_error());
    }

    #[test]
    fn a_config_error_is_flagged() {
        for key in [
            "model = \"\"",
            "exclude_label_phases = \"53.1\"",
            "threshold = 1.5",
            "pre_check_threshold = \"x\"",
        ] {
            let (config, warnings) = resolved_with(&enabled_with(&format!("{key}\n")), &[]);
            assert!(config.config_error, "{key} is not flagged");
            assert_eq!(config.threshold_source, unavailable_config_error(), "{key}");
            assert_eq!(config.pre_check_source, unavailable_config_error(), "{key}");
            assert!(
                warnings.trim_end().ends_with("escalating every question"),
                "{key}: {warnings}"
            );
        }
        for key in ["", "timeout_secs = 0", "audit_rate = 1.5"] {
            let (config, _) = resolved_with(&enabled_with(&format!("{key}\n")), &[]);
            assert!(!config.config_error, "{key:?} is flagged");
        }
    }

    #[test]
    fn an_approved_proposal_below_a_floor_is_ignored() {
        let (config, warnings) = resolved_with(
            &enabled_with(""),
            &[default_model_line(0.35, 0.50), approval_line()],
        );
        assert_eq!(config.threshold, Some(0.92));
        assert_eq!(config.pre_check_threshold, Some(0.37));
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_source, ThresholdSource::Default);
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(warnings.contains(PROPOSAL_ID), "{warnings}");
        assert!(warnings.contains("outside its floor"), "{warnings}");
    }

    #[test]
    fn an_explicit_key_below_its_floor_leaves_the_calibrated_key_in_force() {
        let pinned_at = |option: f64| {
            let mut line = default_model_line(0.2, option);
            line["explicit_pre_check_threshold"] = json!(0.2);
            resolved_with(
                &enabled_with("pre_check_threshold = 0.2\n"),
                &[line, approval_line()],
            )
        };

        let (config, warnings) = pinned_at(0.97);
        assert_eq!(config.threshold, Some(0.97));
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_threshold, Some(0.2));
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
        assert_eq!(warnings, "");

        let (below, warnings) = pinned_at(0.50);
        assert_eq!(below.threshold, Some(0.92));
        assert_eq!(below.threshold_source, ThresholdSource::Default);
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(warnings.contains(PROPOSAL_ID), "{warnings}");
        assert!(warnings.contains("outside its floor"), "{warnings}");
    }

    #[test]
    fn a_config_error_leaves_present_keys_unavailable() {
        let (both, _) = resolved_with(
            &enabled_with("model = 3\nthreshold = 0.95\npre_check_threshold = 0.4\n"),
            &[],
        );
        assert_eq!(both.threshold, None);
        assert_eq!(both.pre_check_threshold, None);
        assert_eq!(both.threshold_source, unavailable_config_error());
        assert_eq!(both.pre_check_source, unavailable_config_error());

        let (one, _) = resolved_with(
            &enabled_with("threshold = 1.5\npre_check_threshold = 0.4\n"),
            &[],
        );
        assert!(one.config_error);
        assert_eq!(one.threshold, None);
        assert_eq!(one.threshold_source, unavailable_config_error());
        assert_eq!(one.pre_check_source, unavailable_config_error());

        let (valid, _) = resolved_with(
            &enabled_with("threshold = 0.95\npre_check_threshold = 0.4\n"),
            &[],
        );
        assert_eq!(valid.threshold_source, ThresholdSource::Explicit);
        assert_eq!(valid.pre_check_source, ThresholdSource::Explicit);
    }

    #[test]
    fn an_approval_measured_with_other_explicit_thresholds_is_not_applied() {
        let toml = enabled_with("pre_check_threshold = 0.4\n");
        let (config, warnings) =
            resolved_with(&toml, &[default_model_line(0.95, 0.90), approval_line()]);
        assert_eq!(config.threshold, Some(0.92));
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_threshold, Some(0.4));
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(warnings.contains(PROPOSAL_ID), "{warnings}");
        assert!(
            warnings.contains("measured with other devflow.toml thresholds"),
            "{warnings}"
        );

        let mut pinned = default_model_line(0.4, 0.90);
        pinned["explicit_pre_check_threshold"] = json!(0.4);
        let (config, warnings) = resolved_with(&toml, &[pinned, approval_line()]);
        assert_eq!(config.threshold, Some(0.90));
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_threshold, Some(0.4));
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
        assert_eq!(warnings, "");
    }

    /// The config for a project whose `devflow.toml` is `toml` and whose
    /// `.devflow/calibration.jsonl` is a directory, and the warnings.
    fn resolved_with_a_history_directory(toml: &str) -> (AutoAnswerConfig, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), toml).unwrap();
        std::fs::create_dir_all(crate::calibration::calibration_path(dir.path())).unwrap();
        let mut sink = Vec::new();
        let config = auto_answer_config_to(dir.path(), &mut sink);
        (config, String::from_utf8(sink).unwrap())
    }

    #[test]
    fn an_unreadable_calibration_history_escalates_without_scoring() {
        let (config, warnings) = resolved_with_a_history_directory(&enabled_with(""));
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(
            warnings.contains("could not read .devflow/calibration.jsonl"),
            "{warnings}"
        );
        let unavailable = ThresholdSource::Unavailable {
            reason: crate::auto_answer::UNAVAILABLE_HISTORY,
        };
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.threshold_source, unavailable);
        assert_eq!(config.pre_check_source, unavailable);
        assert_eq!(config.shadow_scoring, None);
    }

    #[test]
    fn an_unreadable_history_line_clears_the_free_keys() {
        let mut torn = approval_line().to_string();
        torn.pop();
        let (config, warnings) = resolved_with(
            &enabled_with(""),
            &[default_model_line(0.40, 0.95), Value::String(torn)],
        );
        let unavailable = ThresholdSource::Unavailable {
            reason: crate::auto_answer::UNAVAILABLE_HISTORY,
        };
        assert_eq!(config.threshold, None, "{warnings}");
        assert_eq!(config.pre_check_threshold, None, "{warnings}");
        assert_eq!(config.threshold_source, unavailable);
        assert_eq!(config.pre_check_source, unavailable);
        assert!(
            warnings.contains("1 unreadable line(s) in .devflow/calibration.jsonl"),
            "{warnings}"
        );
        assert!(
            warnings.trim_end().ends_with("escalating every question"),
            "{warnings}"
        );

        let (whole, whole_warnings) = resolved_with(
            &enabled_with(""),
            &[default_model_line(0.40, 0.95), approval_line()],
        );
        assert_eq!(whole.threshold, Some(0.95), "{whole_warnings}");
        assert_eq!(whole.pre_check_threshold, Some(0.40), "{whole_warnings}");
        assert_eq!(whole.threshold_source, calibrated());
        assert_eq!(whole.pre_check_source, calibrated());
    }

    #[test]
    fn a_disabled_table_reads_no_calibration_file() {
        let (config, warnings) =
            resolved_with_a_history_directory("[auto_answer]\nenabled = false\n");
        assert_eq!(warnings, "");
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_source, ThresholdSource::Default);

        let (_, warnings) = resolved_with_a_history_directory(&enabled_with(""));
        assert!(
            warnings.contains("could not read .devflow/calibration.jsonl"),
            "{warnings}"
        );
    }

    #[test]
    fn both_explicit_thresholds_read_no_calibration_file() {
        let (config, warnings) = resolved_with_a_history_directory(&enabled_with(
            "threshold = 0.95\npre_check_threshold = 0.4\n",
        ));
        assert_eq!(warnings, "");
        assert_eq!(config.threshold, Some(0.95));
        assert_eq!(config.pre_check_threshold, Some(0.4));
        assert_eq!(config.threshold_source, ThresholdSource::Explicit);
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
    }

    // --- A model the defaults were not measured for (#386, R1-C2) ---

    const UNMEASURED_MODEL: &str = "jev-1.15.0";

    /// `[auto_answer] enabled = true` on the unmeasured model, then `keys`.
    fn unmeasured_with(keys: &str) -> String {
        enabled_with(&format!("model = \"{UNMEASURED_MODEL}\"\n{keys}"))
    }

    #[test]
    fn an_unmeasured_model_has_no_default_thresholds() {
        let (config, warnings) = resolved_with(&unmeasured_with(""), &[]);
        assert_eq!(warnings, "");
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.threshold_source, ThresholdSource::Unmeasured);
        assert_eq!(config.pre_check_source, ThresholdSource::Unmeasured);
        assert_eq!(config.shadow_scoring, Some(EscalateReason::UnmeasuredModel));
        assert!(!config.config_error);
    }

    #[test]
    fn explicit_thresholds_win_for_an_unmeasured_model() {
        let (config, _) = resolved_with(
            &unmeasured_with("threshold = 0.95\npre_check_threshold = 0.4\n"),
            &[],
        );
        assert_eq!(config.threshold, Some(0.95));
        assert_eq!(config.pre_check_threshold, Some(0.4));
        assert_eq!(config.threshold_source, ThresholdSource::Explicit);
        assert_eq!(config.pre_check_source, ThresholdSource::Explicit);
        assert_eq!(config.shadow_scoring, None);
    }

    #[test]
    fn one_explicit_threshold_leaves_an_unmeasured_model_scoring() {
        let (config, _) = resolved_with(&unmeasured_with("threshold = 0.95\n"), &[]);
        assert_eq!(config.threshold, Some(0.95));
        assert_eq!(config.threshold_source, ThresholdSource::Explicit);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.pre_check_source, ThresholdSource::Unmeasured);
        assert_eq!(config.shadow_scoring, Some(EscalateReason::UnmeasuredModel));
    }

    #[test]
    fn a_config_error_with_an_unmeasured_model_does_not_score() {
        let (config, _) = resolved_with(&unmeasured_with("exclude_label_phases = \"53.1\"\n"), &[]);
        assert!(config.config_error);
        assert_eq!(config.shadow_scoring, None);
        assert_eq!(config.threshold_source, unavailable_config_error());
        assert_eq!(config.pre_check_source, unavailable_config_error());
    }

    #[test]
    fn an_unmeasured_model_keeps_an_unreadable_history_as_the_reason() {
        let (config, _) = resolved_with_a_history_directory(&unmeasured_with(""));
        let unavailable = ThresholdSource::Unavailable {
            reason: crate::auto_answer::UNAVAILABLE_HISTORY,
        };
        assert_eq!(config.threshold_source, unavailable);
        assert_eq!(config.pre_check_source, unavailable);
        assert_eq!(config.shadow_scoring, None);

        // An approved escalate-all for the unmeasured model keeps its source.
        let mut escalate_all = escalate_all_line();
        escalate_all["model"] = json!(UNMEASURED_MODEL);
        let (config, _) = resolved_with(&unmeasured_with(""), &[escalate_all, approval_line()]);
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_source, calibrated());
        assert_eq!(
            config.shadow_scoring,
            Some(EscalateReason::CalibratedEscalateAll)
        );
    }

    // --- Calibration epochs (#386, R1-C2) ---

    /// A `question_asked` event scored by `model`.
    fn scored_question(qid: &str, ts: u64, model: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_asked",
            "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
            "kind": "decision", "question": "Pick a budget",
            "options": [{"id": "a", "label": "a"}, {"id": "b", "label": "b"}],
            "auto_answer": {"outcome": "escalated", "reason": "top_probability_below_threshold",
                            "pre_check": 0.99, "top_option": "a", "top_probability": 0.99,
                            "model": model},
        })
    }

    /// [`resolved_with`] whose event log holds `events`, or is a directory
    /// when `events` is `None`.
    fn resolved_with_events(
        toml: &str,
        history: &[Value],
        events: Option<&[Value]>,
    ) -> (AutoAnswerConfig, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("devflow.toml"), toml).unwrap();
        std::fs::create_dir_all(dir.path().join(".devflow")).unwrap();
        let text: String = history.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(crate::calibration::calibration_path(dir.path()), text).unwrap();
        let log = crate::events::events_path(dir.path());
        match events {
            Some(events) => {
                let text: String = events.iter().map(|event| format!("{event}\n")).collect();
                std::fs::write(log, text).unwrap();
            }
            None => std::fs::create_dir_all(log).unwrap(),
        }
        let mut sink = Vec::new();
        let config = auto_answer_config_to(dir.path(), &mut sink);
        (config, String::from_utf8(sink).unwrap())
    }

    #[test]
    fn an_unreadable_event_log_names_no_threshold_source() {
        let approved = [default_model_line(0.35, 0.90), approval_line()];
        let (config, warnings) = resolved_with_events(&enabled_with(""), &approved, None);
        assert_eq!(warnings.lines().count(), 1, "{warnings}");
        assert!(
            warnings.contains("could not read .devflow/events.jsonl"),
            "{warnings}"
        );
        let unavailable = ThresholdSource::Unavailable {
            reason: "the event log is unreadable",
        };
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.threshold_source, unavailable);
        assert_eq!(config.pre_check_source, unavailable);
        assert_eq!(config.shadow_scoring, None);

        let (config, _) =
            resolved_with_events(&enabled_with("threshold = 0.95\n"), &approved, None);
        assert_eq!(config.threshold, Some(0.95));
        assert_eq!(config.threshold_source, ThresholdSource::Explicit);
        assert_eq!(config.pre_check_source, unavailable);

        // A readable log with no other model's question applies the approval.
        let (config, _) = resolved_with_events(
            &enabled_with(""),
            &approved,
            Some(&[scored_question("q1", 1, crate::auto_answer::DEFAULT_MODEL)]),
        );
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_source, calibrated());
    }

    #[test]
    fn switching_models_back_revives_no_approval() {
        let approved = [default_model_line(0.35, 0.90), approval_line()];
        let default_model = scored_question("q1", 1, crate::auto_answer::DEFAULT_MODEL);
        let other_model = scored_question("q2", 11, UNMEASURED_MODEL);

        let (config, _) = resolved_with_events(
            &enabled_with(""),
            &approved,
            Some(&[default_model.clone(), other_model]),
        );
        assert_eq!(config.threshold_source, ThresholdSource::Default);
        assert_eq!(config.pre_check_source, ThresholdSource::Default);
        assert_eq!(config.threshold, crate::auto_answer::DEFAULT_THRESHOLD);

        // Without the other model's question the approval is in force.
        let (config, _) =
            resolved_with_events(&enabled_with(""), &approved, Some(&[default_model]));
        assert_eq!(config.threshold_source, calibrated());
        assert_eq!(config.pre_check_source, calibrated());
    }
}
