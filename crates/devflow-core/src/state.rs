//! DevFlow state machine.
//!
//! Drives the development workflow through a single linear chain of three stages:
//! Plan → Code → Validate. See [`crate::stage::Stage`].

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::mode::Mode;
use crate::phase_id::PhaseId;
use crate::stage::Stage;

/// Full workflow state persisted to `.devflow/state.json`.
///
/// # Construction
///
/// Marked `#[non_exhaustive]`: downstream crates must build this through
/// [`State::new`] and then assign the fields they care about, rather than by
/// struct literal. Deserialization is unaffected — the `Deserialize` derive
/// and every `#[serde(default)]` field keep working exactly as before, so
/// state files written by older binaries still load.
///
/// This exists because `State` accumulates a field roughly every phase that
/// adds a run-scoped concept (`worktree_path`, `stop_until`, in
/// phase 28 `session_id`).
/// Without `non_exhaustive`, each of those additions is a semver-breaking
/// change for any consumer that used a struct literal, which would force a
/// major bump for what is really an internal bookkeeping change. Paying that
/// cost once here makes every future field additive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[non_exhaustive]
pub struct State {
    /// Current workflow stage.
    pub stage: Stage,
    /// Phase number being worked on.
    pub phase: PhaseId,
    /// Which coding agent was launched.
    pub agent: AgentKind,
    /// How the pipeline is driven (auto vs. supervise).
    pub mode: Mode,
    /// Whether a gate has been written and is awaiting a human response.
    #[serde(default)]
    pub gate_pending: bool,
    /// Consecutive Validate failures — drives the Auto-mode forced gate after
    /// [`crate::mode::MAX_CONSECUTIVE_FAILURES`] failures. Persisted across
    /// `devflow advance` invocations so the counter survives monitor restarts.
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Consecutive infrastructure-class faults (`ResourceKilled`,
    /// `AgentUnavailable`) — distinct from [`Self::consecutive_failures`]
    /// (D-08, 17-01). Gates at [`crate::mode::MAX_INFRA_FAILURES`]. Any
    /// increment (wired in Plan 04) must use `saturating_add` so a
    /// long-running stuck loop cannot overflow `u32`. A serde-absent value
    /// (older persisted state) defaults to 0. Reset to 0 on every successful
    /// stage transition, alongside `consecutive_failures` (CR-01, 17-06 gap
    /// closure), so the ceiling bounds a stuck loop, not a phase's lifetime.
    #[serde(default)]
    pub infra_failures: u32,
    /// How many times a preflight gate has been resolved and retried for
    /// this phase (18f). Bounded by [`crate::mode::MAX_PREFLIGHT_RETRIES`].
    /// Persisted rather than recursion-scoped because the documented wedge
    /// spanned separate `devflow` invocations after a monitor death — an
    /// in-process recursion-depth counter would reset to zero on every new
    /// process and fail to bound the exact incident it exists to prevent.
    /// Reset to 0 whenever preflight passes and whenever a human explicitly
    /// approves (`GateAction::Advance`), both inside `run_preflight`. Unlike
    /// [`Self::consecutive_failures`] and [`Self::infra_failures`], this
    /// counter is NOT touched by `transition()`.
    #[serde(default)]
    pub preflight_retries: u32,
    /// The count of commits that change a path outside `.planning/` (D-34,
    /// 52-27; `agent_result::phase_source_commit_count`) observed on the phase's
    /// feature branch at the most recent Validate failure (999.66, D-03) — the
    /// forward-progress
    /// baseline [`crate::mode::consecutive_failures_made_progress`] compares
    /// against to decide whether a new failure begins a fresh streak or
    /// continues the existing one.
    ///
    /// `None` means no prior failure has been recorded — either the first
    /// failure of a phase, or the first failure observed after resuming
    /// state written by a binary predating this field — and is deliberately
    /// distinct from `Some(0)`, which means a failure WAS recorded and the
    /// branch genuinely carried zero commits at that moment; a later failure
    /// that again counts zero commits must accumulate against that `Some(0)`
    /// baseline rather than being treated as a fresh streak.
    ///
    /// A serde-absent value (state written by a binary predating this field)
    /// deserializes to `None`, which is exactly the "no prior record"
    /// meaning above — the same backward-compat pattern as every other
    /// `#[serde(default)]` field added since 17-01.
    ///
    /// Unlike [`Self::consecutive_failures`] and [`Self::infra_failures`],
    /// this field is NOT touched by `transition()` — it is a baseline
    /// observation rather than a counter, matching how
    /// [`Self::preflight_retries`] is handled. It is replaced wholesale at each failure rather than
    /// incremented, so it needs no `saturating_add` treatment, unlike every
    /// other numeric field on this struct.
    #[serde(default)]
    pub last_validate_failure_commit_count: Option<u32>,
    /// Every Validate failure recorded for this PHASE, accumulated without
    /// regard to forward progress (999.78/WR-01, D-07) — the backstop bound
    /// [`crate::mode::MAX_PHASE_VALIDATE_FAILURES`] compares against, and the
    /// leading number in the Supervise gate message (WR-04).
    ///
    /// A serde-absent value (state written by a binary predating this field)
    /// deserializes to 0, which is exactly its "no failures recorded for this
    /// phase" meaning — the same backward-compat pattern as every other
    /// `#[serde(default)]` field added since 17-01. Unlike
    /// [`Self::last_validate_failure_commit_count`], zero is not ambiguous
    /// here: an upgraded binary and a genuine first failure both start the
    /// budget at its full width, and that widening is what IN-02's distinct
    /// loop-back reason exists to announce.
    ///
    /// Why it exists next to [`Self::consecutive_failures`] rather than
    /// replacing it: `consecutive_failures` is reset whenever
    /// [`crate::mode::consecutive_failures_made_progress`] reports that new
    /// commits landed. Since 52-27 (D-34) only commits that change a path
    /// outside `.planning/` count, so GSD's own `.planning/` artifacts no
    /// longer reset it, but a loop that commits a trivial source change every
    /// cycle still resets the streak every cycle and never reaches
    /// [`crate::mode::MAX_CONSECUTIVE_FAILURES`]. This total cannot be reset
    /// by a commit count.
    ///
    /// **Lifetime — deliberately unlike every other counter on this struct.**
    /// It is NOT touched by the stage transition (`transition_resets_*` has no
    /// say over it), matching how [`Self::preflight_retries`] is handled,
    /// because it is a per-phase
    /// total rather than a per-streak counter. It is also carried into a new
    /// start: `commands::start()` reads any persisted state for the
    /// same phase and copies this one field into the fresh `State`, because a
    /// bound a new `devflow start` resets does not bound the unattended
    /// case D-07 exists for. Exactly three events reset it to zero (the
    /// third is a `start` over a state recorded `finished`: that run passed
    /// Validate, so the next one begins at zero, operator decision
    /// 2026-11-11; a stopped run that did not finish still carries it):
    ///
    /// 1. **State removal** — `workflow::clear_state` deletes
    ///    `.devflow/state-{NN}.json` (an abort does), so the next start for
    ///    that phase finds nothing to carry. A finished run keeps its state.
    /// 2. **Operator approval at the ceiling gate** — the Validate gate
    ///    handling zeroes it when a human advances or loops back AND
    ///    [`crate::mode::phase_failure_ceiling_reached`] is true. Keyed on that
    ///    predicate and never on "a gate fired": Supervise gates on every
    ///    Validate, so a gate-keyed reset would clear the total at every
    ///    failure and it would never accumulate in the one mode where an
    ///    operator watches every occurrence.
    ///
    /// Any increment must use `saturating_add`, like [`Self::infra_failures`],
    /// so an exhausted budget can never wrap
    /// back to zero and silently restore itself.
    #[serde(default)]
    pub phase_validate_failures: u32,
    /// Whether `devflow start` finished preparing this run: set once, after the
    /// run's worktree (or `--no-worktree` root) is final, and never reset.
    ///
    /// Its one reader is `run_never_prepared` in the CLI, which tells a
    /// prepared run from a state only a `start`'s reservation wrote (that
    /// `start` died before forking a worktree or passing its guards): `devflow
    /// resume` and a hand-run `devflow advance` refuse to launch the latter, and
    /// `status`'s recovery hints name `start` for it. `false` is the serde
    /// default, so a reservation's state reads as unprepared.
    ///
    /// The name is historical: until 52-24 this flag also marked that the
    /// run-start verification baseline of the report-authorship heuristic had
    /// been captured. That heuristic and its three sibling fields are gone;
    /// Validate routes on GSD's own status.
    #[serde(default)]
    pub verification_baseline_captured: bool,
    /// When the phase started (Unix seconds).
    pub started_at: String,
    /// Path to the project root.
    pub project_root: PathBuf,
    /// Working directory for the agent when running in a git worktree.
    ///
    /// `None` means the agent runs in `project_root`. State and capture files
    /// always live under the main `project_root`; only the agent's cwd changes.
    #[serde(default)]
    pub worktree_path: Option<PathBuf>,
    /// The Claude session id captured from the most recent captured stdout
    /// envelope for this phase's current stage (D-04, 28-02), read via
    /// [`crate::agent_result::session_id_from_capture`]. `None` means EITHER
    /// "no session has been captured for this state yet" OR "the state was
    /// written by a binary predating this field" — both cases behave
    /// identically (no relaunch target to address). Recorded so a checkpoint
    /// auto-decide relaunch (plan 28-03) can `--resume` the exact session
    /// that hit the checkpoint rather than spawning a fresh one, which would
    /// lose the original session's conversation context and permission mode.
    #[serde(default)]
    pub session_id: Option<String>,
    /// The stage `devflow start --until <stage>` requests as the last stage
    /// to run before halting (20c). `None` means no stop point was
    /// requested (the pipeline runs to Ship), OR the state was written by a
    /// binary predating this field — both cases behave identically (no
    /// interception in `transition()`).
    #[serde(default)]
    pub stop_until: Option<Stage>,
    /// The stage the transition an `--until` halt intercepted was moving to
    /// (#281, D-09), written by that halt. The resume that advances past the
    /// halt launches it and clears it as it enters the stage, so no later
    /// resume reuses it. `None` means no halt recorded a target, OR the state
    /// was written by a binary predating this field: a resume then advances to
    /// [`Stage::next`] of the halted stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_halt_target: Option<Stage>,
    /// Set by `transition()` when `stop_until` names the stage just
    /// completed — a terminal-but-not-failed halt short of Ship (20c).
    /// `false` for a normal in-flight or completed-to-Ship phase, and for
    /// any state written by a binary predating this field.
    #[serde(default)]
    pub stopped: bool,
    /// Human-readable reason recorded alongside `stopped` (20c). `None`
    /// when `stopped` is `false`, or when the state predates this field.
    #[serde(default)]
    pub stop_reason: Option<String>,
    /// Whether the run ended because its Validate passed (Phase 52 D-35):
    /// Validate is the last stage, and a finished run keeps its state,
    /// recorded with `stopped` set, so `status` and `cleanup` can say what
    /// happened. Set once, in the write that ends the run; `devflow resume`
    /// refuses a finished run, and a new `devflow start` replaces it.
    ///
    /// `false` means EITHER "the run has not finished" (in flight, halted by
    /// `--until`, or stopped) OR "the state was written by a binary predating
    /// this field" — both behave identically.
    #[serde(default)]
    pub finished: bool,
    /// The integration trunk this run resolved at `start` (45-01/D-01),
    /// persisted rather than re-resolved: the value comes
    /// from `DEVFLOW_BASE_BRANCH` or `devflow.toml`, but every later entry
    /// point (`advance`, `resume`, and the checkout hooks that merge the
    /// phase branch) runs in a SEPARATE process whose environment need not
    /// carry the export. Re-resolving from ambient configuration there let a
    /// `devflow resume` from a fresh shell merge phase work into `develop`
    /// while reporting success (CR-02, 45-REVIEW.md).
    ///
    /// `None` means EITHER "written by a binary predating this field" OR
    /// "nothing was configured" — both fall back to the resolver, which is
    /// the pre-existing behaviour.
    #[serde(default)]
    pub base_branch: Option<String>,
    /// What this run's delivery canary established (D-13/D-15, 31-03),
    /// recorded by the first stage launch that routes through the Claude
    /// `stream-json` transport. `None` means EITHER "no canary has run for
    /// this run yet" OR "the state was written by a binary predating this
    /// field" — both cases behave identically: the canary runs.
    ///
    /// Persisted rather than held in memory for the same reason
    /// [`Self::base_branch`] is: each stage launch happens in a SEPARATE
    /// `devflow` process (the monitor's own `advance` tail), so an
    /// in-process flag would reset to "not yet run" at every stage
    /// transition and re-spend a real throwaway agent invocation each time —
    /// which is exactly the symptom 31-RESEARCH Pitfall 5 names for a canary
    /// that landed in the per-stage `preflight` hook.
    ///
    /// A recorded `Absent`/`Unverified` keeps refusing on every later launch
    /// in the run; it is not consumed by the first refusal.
    #[serde(default)]
    pub canary: Option<crate::canary::CanaryOutcome>,
    /// A gate notify hook command a state file may carry. Kept so state files
    /// from earlier binaries load; DevFlow never runs it (#321, D-12): a
    /// file in the repository must not supply a shell command. The hook
    /// command comes only from `DEVFLOW_GATE_NOTIFY_CMD` in the runner's own
    /// environment. DevFlow never sets the field: `start`, `resume` and
    /// `advance` write nothing into it. A value already in a loaded state file
    /// is carried when DevFlow rewrites that state, and it is never run.
    /// Pinned by
    /// `a_command_in_the_state_file_is_never_run_when_the_variable_is_unset`
    /// and `a_notify_command_in_the_state_file_is_never_run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_notify_cmd: Option<String>,
    /// The agent a rate-limited Code stage hands off to (SUPV-02, D-01).
    ///
    /// `None` means EITHER "no fallback was configured" OR "the state was
    /// written by a binary predating this field" — both behave identically: a
    /// rate limit takes the cron-resume arm, which is the pre-existing
    /// behaviour.
    ///
    /// Persisted rather than passed through the call stack for the reason
    /// [`Self::base_branch`] gives: each stage launch happens in a SEPARATE
    /// `devflow` process (the detached monitor's own `advance` tail), and the
    /// rate limit is observed by that process, long after the command that
    /// configured the fallback has exited.
    ///
    /// Where it comes from: `devflow start --fallback-agent` and
    /// `devflow resume --fallback-agent` (plan 51-04), or `devflow.toml`'s
    /// `fallback_agent` key, which only `devflow start` reads (plan 51-14) and
    /// which the flag overrides when both are given. It is never read from an
    /// environment variable.
    ///
    /// It applies only to a rate limit at [`Stage::Code`] (operator ruling
    /// R-2): a rate limit at any other stage waits at the stage's gate and
    /// leaves the fallback unused. One handoff sets [`Self::fallback_consumed`],
    /// after which a later rate limit waits at the gate too (D-05).
    #[serde(default)]
    pub fallback_agent: Option<AgentKind>,
    /// Whether this run has already handed off to [`Self::fallback_agent`]
    /// (D-05). Set in the same state write that makes the fallback the run's
    /// agent, so a second rate limit can never hand off again; it waits at the
    /// stage's gate instead. A refused handoff does not set it.
    ///
    /// `false` means EITHER "the fallback has not been used" OR "the state was
    /// written by a binary predating this field" — both behave identically.
    #[serde(default)]
    pub fallback_consumed: bool,
    /// Whether this run's one automatic relaunch at a rate-limit gate has
    /// happened (D-16, D-27.3, D-38). Only the reset timer sets it, for the
    /// gate whose single claim takes the timer's answer; an operator's approve
    /// or reject at a rate-limit gate never sets it, so a later denial with a
    /// known reset still gets its automatic relaunch. Whether a gate's timer is
    /// armed is decided from this flag when the supervisor waits, and is never
    /// stored in the gate file (52-32).
    ///
    /// `false` means EITHER "the automatic relaunch has not happened" OR "the
    /// state was written by a binary predating this field" — both behave
    /// identically.
    #[serde(default)]
    pub rate_limit_auto_relaunch_used: bool,
    /// Whether auto-answer (Jev) is turned off for this run (Phase 54,
    /// `--no-auto-answer`), saved under the key `auto_answer_off`.
    ///
    /// `false` means EITHER "auto-answer was not turned off for this run" OR
    /// "the state has no `auto_answer_off` key" (a binary predating the field,
    /// or one that wrote the pre-rename key `triage_off`, which is ignored, not
    /// migrated) — all behave identically.
    #[serde(default)]
    pub auto_answer_off: bool,
    /// The fix type of the Code pass in flight (Phase 51 D-09).
    ///
    /// Set by a loop-back to Code in the same write that enters Code, and
    /// cleared by every transition, so it lives exactly as long as its Code
    /// pass. A same-stage relaunch with no prompt override (a rate-limit
    /// failover, a `devflow resume`, an `Ambiguous` re-drive) replays it,
    /// rendered by the CURRENT agent's driver.
    ///
    /// It holds the type, never a rendered prompt, because renderers differ
    /// per driver: a Claude slash command must never reach Codex or Pi.
    ///
    /// `None` means EITHER "a plain Code pass, or not at Code" OR "the state was
    /// written by a binary predating this field" — both relaunch the stage's
    /// default prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_fix: Option<crate::prompt::FixType>,
    /// The operator's note for the fix pass in flight (GATE-01, D-14): the note
    /// on the rejected verification gate whose loop-back set [`State::code_fix`],
    /// written in the same commit. It lives exactly as long as `code_fix`, so a
    /// failover or resume replay of the fix pass hands the note to the agent
    /// again, and the transition that clears `code_fix` clears it too. Rendered
    /// only through the prompt's note block, verbatim but for removed control
    /// characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_fix_note: Option<String>,
    /// What GSD said when Validate chose the re-verify pass (D-32 part 1):
    /// GSD's status, route and next action, written in the commit that sets
    /// [`State::code_fix`] to [`crate::prompt::FixType::StaleReverify`] and
    /// cleared with `code_fix`, so a resumed or failed-over re-verify pass
    /// quotes the same words. `None` for every other fix pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_fix_report: Option<crate::prompt::ReverifyReport>,
    /// The operator's note for a relaunch of the stage a rejected gate stopped
    /// at (GATE-01, D-39): the note on a rejected stage-failure gate at Plan,
    /// Code or Validate, committed before the stage relaunches. Every prompt
    /// built for that stage carries it (a retry, a stop and resume, a failover
    /// replay), and it is cleared once the run leaves the stage: by
    /// `transition`, by the loop-back from Validate to Code and when the run
    /// finishes. Kept apart from [`State::code_fix_note`], whose lifetime is the
    /// fix pass rather than the stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relaunch_note: Option<String>,
    /// The operator's abort of the run from a question gate (D-10): the abort's
    /// note, committed by the `devflow __ask` server before it closes the gate
    /// or replies, or by the runner when it finds an abort bound to a question
    /// gate its agent left behind. The server is not the runner and cannot end
    /// the run itself, so the runner reads this after the agent exits and
    /// aborts the run as any gate abort does. The abort removes the state file,
    /// which consumes it, so no later `start` or `resume` aborts again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abort_requested: Option<String>,
    /// Whether `devflow pause` asked the runner to stop at the next stage
    /// boundary (#342, 54.1 D-01/D-02). Committed by the `devflow pause` verb,
    /// another process, under the state write lock; read by the runner inside
    /// the commit that crosses a boundary (`transition`, the auto loop-back to
    /// Code), which halts and clears it. Cleared too when a gate other than a
    /// question gate opens, when the run finishes, and by every resume.
    ///
    /// `false` also means "the state was written by a binary predating this
    /// field".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pause_requested: bool,
    /// The commit a Validate agent PASS was recorded on (52-22, D-45 rule 1's
    /// input): the evidence root's HEAD, read when the Validate outcome was
    /// classified. Written only by the CLI's `handle_validate_outcome`, on every
    /// classified Validate verdict: the HEAD on an agent PASS, `None` on a FAIL, an
    /// ambiguous verdict or a HEAD that could not be read. Nothing else clears it,
    /// so a stop, a transition, a resume or a supervisor takeover keeps it.
    ///
    /// `None` also means "no Validate has been classified in this run" or "the
    /// state was written by a binary predating this field".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validate_pass_head: Option<String>,
    /// Whether the run is in a gap-closure pass (GATE-03, D-09): a Validate
    /// read GSD's `gaps_found` and the run went back to Plan, which runs
    /// `/gsd-plan-phase N --gaps`, then Code, which runs
    /// `/gsd-execute-phase N --gaps-only`, then Validate again.
    ///
    /// Set by the move from Validate to Plan that starts the pass. Cleared
    /// only when the following Validate reads GSD's `passed`, when the run
    /// finishes or is aborted, or when another fix route replaces it in the
    /// same commit (a loop-back to Code with another fix). A `devflow stop`,
    /// an `--until` halt, a crash, a resume and a supervisor takeover all keep
    /// it, so a stopped gaps pass relaunches as a gaps pass (review C6), never
    /// as an ordinary Plan or a full execute. While it is set the
    /// consecutive-failure streak is not reset by the pass's transitions
    /// (D-25).
    ///
    /// `false` also means "the state was written by a binary predating this
    /// field".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gap_closure_pass: bool,
    /// Whether the run's Plan stage is a reviews pass (D-04, #250): Plan runs
    /// `/gsd-plan-phase N --reviews`, replanning the phase from its
    /// REVIEWS.md.
    ///
    /// Set by `devflow start --reviews`, or by `devflow resume --reviews` on a run
    /// its `--until plan` cap halted after Plan. Read by the Plan prompt on every
    /// launch, a resume included, so a stopped reviews pass relaunches as one
    /// with no resume flag. Cleared when the run enters another stage and by
    /// the `--until` halt after Plan, so a later gap-closure Plan renders its
    /// gaps pass and a halted run carries no spent flag.
    ///
    /// `false` also means "the state was written by a binary predating this
    /// field".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reviews_pass: bool,
    /// Set by the loop-back of a reject's quick pass at a `human_needed`
    /// Validate gate, or of a `gate signoff`'s `/gsd-verify-work` pass (#409,
    /// #484), the gates that offer the post-run sign-off route (#389; operator
    /// decision Q2 = d, 2026-12-02): the next Validate outcome that reads GSD's
    /// `stale` goes straight to the re-verify pass,
    /// with no gate and no counted failure.
    ///
    /// Lifecycle: kept across the loop-back into Code, the quick pass's
    /// retries, the move to Validate and a halt and resume into Validate;
    /// cleared by any entry into Plan and any entry into Code from a stage
    /// other than Validate; consumed by the next Validate outcome, whatever
    /// step it takes. The re-verify route consumes it in the loop-back commit
    /// that persists its move to Code, so a runner killed before that commit
    /// resumes at Validate with the mark still set.
    ///
    /// `false` also means "the state was written by a binary predating this
    /// field".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub validate_reject_quick_pass: bool,
    /// The identity of the launch that runs this state now: fresh per `devflow start`
    /// and per `devflow resume`, and written into every terminal record, so a follow
    /// can tell its own launch's stop from any other (#376, 54.3 R2-C1).
    ///
    /// `None` also means "the state was written by a binary predating this field".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    /// The error of the last launch that failed to start, written in the commit that
    /// re-marks the run stopped, so `devflow wait` reads a failed launch even when the
    /// restored stop reason is the Plan cap (#376, 54.3 R3-M1). Cleared by the next
    /// resume's commit.
    ///
    /// `None` also means "the state was written by a binary predating this field".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_failure: Option<String>,
}

/// Supported coding agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    /// Anthropic Claude Code CLI.
    Claude,
    /// OpenAI Codex CLI.
    Codex,
    /// OpenCode CLI.
    OpenCode,
    /// Pi coding-agent harness.
    Pi,
    /// Antigravity CLI (`agy`), stream-json transport (phase 41).
    Antigravity,
    /// Hermes Agent CLI (`hermes`), headless oneshot (phase 42).
    Hermes,
}

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::OpenCode => "opencode",
            AgentKind::Pi => "pi",
            AgentKind::Antigravity => "antigravity",
            AgentKind::Hermes => "hermes",
        };
        f.write_str(name)
    }
}

impl FromStr for AgentKind {
    type Err = AgentParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "claude" => Ok(AgentKind::Claude),
            "codex" => Ok(AgentKind::Codex),
            "opencode" | "open-code" => Ok(AgentKind::OpenCode),
            "pi" => Ok(AgentKind::Pi),
            "antigravity" => Ok(AgentKind::Antigravity),
            "hermes" => Ok(AgentKind::Hermes),
            other => Err(AgentParseError(other.to_string())),
        }
    }
}

/// Error returned when parsing an unsupported agent name.
#[derive(Debug, Clone, thiserror::Error)]
#[error("unsupported agent `{0}`; expected claude, codex, opencode, pi, antigravity, or hermes")]
pub struct AgentParseError(String);

impl State {
    /// Create a new state for starting a phase at the [`Stage::Plan`] stage, the first stage
    /// a run launches.
    pub fn new(phase: PhaseId, agent: AgentKind, mode: Mode, project_root: PathBuf) -> Self {
        State {
            stage: Stage::Plan,
            phase,
            agent,
            mode,
            gate_pending: false,
            consecutive_failures: 0,
            infra_failures: 0,
            preflight_retries: 0,
            last_validate_failure_commit_count: None,
            phase_validate_failures: 0,
            verification_baseline_captured: false,
            started_at: timestamp_now(),
            project_root,
            worktree_path: None,
            session_id: None,
            stop_until: None,
            until_halt_target: None,
            stopped: false,
            stop_reason: None,
            finished: false,
            base_branch: None,
            canary: None,
            gate_notify_cmd: None,
            fallback_agent: None,
            fallback_consumed: false,
            rate_limit_auto_relaunch_used: false,
            auto_answer_off: false,
            code_fix: None,
            code_fix_note: None,
            code_fix_report: None,
            relaunch_note: None,
            abort_requested: None,
            pause_requested: false,
            validate_pass_head: None,
            gap_closure_pass: false,
            reviews_pass: false,
            validate_reject_quick_pass: false,
            launch_id: None,
            launch_failure: None,
        }
    }
}

fn timestamp_now() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => format!("{}", duration.as_secs()),
        Err(_) => String::from("0"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn agent_name_and_display() {
        use crate::agents::driver_for;
        assert_eq!(driver_for(AgentKind::Claude).name(), "Claude Code");
        assert_eq!(driver_for(AgentKind::Codex).name(), "OpenAI Codex");
        assert_eq!(driver_for(AgentKind::OpenCode).name(), "OpenCode");

        assert_eq!(AgentKind::Claude.to_string(), "claude");
        assert_eq!(AgentKind::Codex.to_string(), "codex");
        assert_eq!(AgentKind::OpenCode.to_string(), "opencode");
    }

    #[test]
    fn agent_from_str_accepts_canonical_and_aliases() {
        assert_eq!("claude".parse::<AgentKind>().unwrap(), AgentKind::Claude);
        assert_eq!("CLAUDE".parse::<AgentKind>().unwrap(), AgentKind::Claude);
        assert_eq!("codex".parse::<AgentKind>().unwrap(), AgentKind::Codex);
        assert_eq!(
            "opencode".parse::<AgentKind>().unwrap(),
            AgentKind::OpenCode
        );
        assert_eq!(
            "open-code".parse::<AgentKind>().unwrap(),
            AgentKind::OpenCode
        );
    }

    #[test]
    fn agent_from_str_rejects_unknown() {
        let err = "aider".parse::<AgentKind>().unwrap_err();
        assert!(err.to_string().contains("aider"));
    }

    /// CUT-01: a fresh run starts at Plan, not Define.
    #[test]
    fn new_state_starts_at_plan() {
        let state = State::new(
            PhaseId::new(2),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        assert_eq!(state.stage, Stage::Plan);
        assert_eq!(state.phase, PhaseId::new(2));
        assert_eq!(state.agent, AgentKind::Claude);
        assert_eq!(state.mode, Mode::Auto);
        assert!(!state.gate_pending);
        assert_eq!(state.consecutive_failures, 0);
        assert_eq!(state.infra_failures, 0);
        assert_eq!(state.preflight_retries, 0);
        assert_eq!(state.phase_validate_failures, 0);
        assert!(!state.started_at.is_empty());
        assert_eq!(state.stop_until, None);
        assert!(!state.stopped);
        assert_eq!(state.stop_reason, None);
    }

    #[test]
    fn state_serde_round_trips() {
        let state = State::new(
            PhaseId::new(9),
            AgentKind::Codex,
            Mode::Supervise,
            PathBuf::from("/repo"),
        );
        let json = serde_json::to_string(&state).unwrap();
        let back: State = serde_json::from_str(&json).unwrap();
        assert_eq!(back.phase, PhaseId::new(9));
        assert_eq!(back.agent, AgentKind::Codex);
        assert_eq!(back.stage, Stage::Plan);
        assert_eq!(back.mode, Mode::Supervise);
    }

    /// #389: the mark is additive. A state file written before it loads with it
    /// false, a false mark is not written, and a true one round-trips.
    #[test]
    fn a_state_file_without_the_validate_reject_mark_loads_with_it_false() {
        let state = State::new(
            PhaseId::new(9),
            AgentKind::Claude,
            Mode::Supervise,
            PathBuf::from("/repo"),
        );
        let mut old: serde_json::Value = serde_json::to_value(&state).unwrap();
        let fields = old.as_object_mut().unwrap();
        assert!(
            !fields.contains_key("validate_reject_quick_pass"),
            "a false mark is written: {fields:?}"
        );
        fields.remove("validate_reject_quick_pass");
        let loaded: State = serde_json::from_value(old).unwrap();
        assert!(!loaded.validate_reject_quick_pass);

        let mut marked = state;
        marked.validate_reject_quick_pass = true;
        let json = serde_json::to_value(&marked).unwrap();
        assert_eq!(json["validate_reject_quick_pass"], true);
        let back: State = serde_json::from_value(json).unwrap();
        assert!(back.validate_reject_quick_pass);
    }

    #[test]
    fn consecutive_failures_persists_across_advance_calls() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.consecutive_failures = 3;
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("consecutive_failures"),
            "consecutive_failures must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.consecutive_failures, 3,
            "consecutive_failures must round-trip through serde"
        );
    }

    /// D-08 (17-01): a distinct infra-failure counter round-trips through
    /// serde and its own key appears in the persisted JSON.
    #[test]
    fn infra_failures_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.infra_failures = 4;
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("infra_failures"),
            "infra_failures must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.infra_failures, 4,
            "infra_failures must round-trip through serde"
        );
    }

    /// SUPV-02 (D-01): the configured fallback and its consumed flag are
    /// persisted under their own keys and survive a round trip, and a state
    /// file written before either field existed still loads, as "no fallback,
    /// unused".
    #[test]
    fn fallback_fields_round_trip_and_tolerate_states_predating_them() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.fallback_agent = Some(AgentKind::Codex);
        state.fallback_consumed = true;
        let json = serde_json::to_string(&state).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value.get("fallback_agent"),
            Some(&serde_json::json!("codex")),
            "fallback_agent must be persisted under its own key: {json}"
        );
        assert_eq!(
            value.get("fallback_consumed"),
            Some(&serde_json::json!(true)),
            "fallback_consumed must be persisted under its own key: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.fallback_agent, Some(AgentKind::Codex));
        assert!(loaded.fallback_consumed);

        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).unwrap();
        assert_eq!(loaded.fallback_agent, None);
        assert!(!loaded.fallback_consumed);
    }

    /// D-38: the run's automatic-relaunch flag is persisted under its own key,
    /// and a state written before the field existed loads with `false`.
    #[test]
    fn rate_limit_auto_relaunch_used_defaults_to_false() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        assert!(!state.rate_limit_auto_relaunch_used);
        state.rate_limit_auto_relaunch_used = true;
        let json = serde_json::to_string(&state).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value.get("rate_limit_auto_relaunch_used"),
            Some(&serde_json::json!(true)),
            "{json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert!(loaded.rate_limit_auto_relaunch_used);

        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).expect("an old state loads");
        assert!(!loaded.rate_limit_auto_relaunch_used);
    }

    /// D-09 (Phase 51): the fix type of the Code pass in flight is persisted under
    /// its own key with a snake_case value and survives a round trip; a state
    /// written before the field existed loads as "no fix pass"; and a state with
    /// no fix pass writes no key at all.
    #[test]
    fn code_fix_round_trips_and_defaults_to_none() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.code_fix = Some(crate::prompt::FixType::GapsOnly);
        let json = serde_json::to_string(&state).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value.get("code_fix"),
            Some(&serde_json::json!("gaps_only")),
            "code_fix must be persisted under its own key: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.code_fix, Some(crate::prompt::FixType::GapsOnly));

        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).unwrap();
        assert_eq!(loaded.code_fix, None, "a pre-51 state has no fix pass");

        state.code_fix = None;
        let unset = serde_json::to_string(&state).unwrap();
        assert!(
            !unset.contains("code_fix"),
            "a state with no fix pass writes no code_fix key: {unset}"
        );
    }

    /// A question's abort request is persisted under its own key and reads as
    /// `None` from a state written before the field existed.
    #[test]
    fn abort_requested_round_trips_and_defaults_to_none() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.abort_requested = Some("note".to_string());
        let json = serde_json::to_string(&state).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value.get("abort_requested"),
            Some(&serde_json::json!("note")),
            "abort_requested must be persisted under its own key: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.abort_requested.as_deref(), Some("note"));

        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).unwrap();
        assert_eq!(loaded.abort_requested, None, "an older state asks no abort");

        state.abort_requested = None;
        let unset = serde_json::to_string(&state).unwrap();
        assert!(
            !unset.contains("abort_requested"),
            "a state with no abort request writes no abort_requested key: {unset}"
        );
    }

    /// A pause request is persisted under its own key, reads as `false` from a
    /// state written before the field existed, and is omitted when `false`.
    #[test]
    fn pause_requested_round_trips_and_defaults_to_false() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.pause_requested = true;
        let json = serde_json::to_string(&state).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value.get("pause_requested"),
            Some(&serde_json::json!(true)),
            "pause_requested must be persisted under its own key: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert!(loaded.pause_requested, "a set pause request round-trips");

        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).unwrap();
        assert!(!loaded.pause_requested, "an older state asks no pause");

        state.pause_requested = false;
        let unset = serde_json::to_string(&state).unwrap();
        assert!(
            !unset.contains("pause_requested"),
            "a state with no pause request writes no pause_requested key: {unset}"
        );
    }

    /// A serde-absent `infra_failures` (older persisted state.json without
    /// the field) must default to 0, not fail to deserialize.
    #[test]
    fn infra_failures_absent_from_json_defaults_to_zero() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert_eq!(loaded.infra_failures, 0);
    }

    /// `last_validate_failure_commit_count` round-trips through serde as an
    /// exact `Option<u32>` (999.66, D-03) — its own key appears in the
    /// persisted JSON before the value round-trip is asserted, so a field
    /// accidentally attributed `skip_serializing_if` (which would still pass
    /// a naive in-memory round-trip while never persisting anything) is
    /// caught.
    #[test]
    fn last_validate_failure_commit_count_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.last_validate_failure_commit_count = Some(3);
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("last_validate_failure_commit_count"),
            "last_validate_failure_commit_count must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.last_validate_failure_commit_count,
            Some(3),
            "last_validate_failure_commit_count must round-trip through serde"
        );
    }

    /// A serde-absent `last_validate_failure_commit_count` (state written by
    /// a binary predating this field) must deserialize to `None` — the
    /// "no prior failure recorded" meaning — not to `Some(0)`, which would
    /// misrepresent a never-observed baseline as an observed zero.
    #[test]
    fn last_validate_failure_commit_count_absent_from_json_defaults_to_none() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert_eq!(loaded.last_validate_failure_commit_count, None);
    }

    /// 999.78/D-07: `phase_validate_failures` round-trips through serde. The
    /// key-presence assertion comes BEFORE the value round-trip deliberately —
    /// a field that never actually persists still passes a naive in-memory
    /// round trip, and a bound that lives only in memory does not bound a
    /// phase whose whole failure mode spans separate `devflow` processes.
    #[test]
    fn phase_validate_failures_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.phase_validate_failures = 7;
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("phase_validate_failures"),
            "phase_validate_failures must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.phase_validate_failures, 7,
            "phase_validate_failures must round-trip through serde"
        );
    }

    /// A serde-absent `phase_validate_failures` (state written by a binary
    /// predating this field) deserializes to 0 — "no failures recorded for
    /// this phase" — rather than failing the load outright, which would make
    /// an upgrade mid-phase unrecoverable.
    #[test]
    fn phase_validate_failures_absent_from_json_defaults_to_zero() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert_eq!(loaded.phase_validate_failures, 0);
    }

    /// A serde-absent `verification_baseline_captured` (a state only a
    /// `start`'s reservation wrote, or one predating the field) deserializes to
    /// `false`, which `run_never_prepared` reads as a run `start` never
    /// prepared.
    #[test]
    fn verification_baseline_captured_absent_from_json_defaults_to_false() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert!(
            !loaded.verification_baseline_captured,
            "a state that never recorded the flag must not claim a prepared run"
        );
    }

    /// The other half of the pair above: a state file written by THIS binary
    /// carries the flag, so the two cases really are distinguishable after a
    /// round trip. Without this, `verification_baseline_captured` could be
    /// hardcoded `false` and the absent-JSON assertion above would still pass.
    #[test]
    fn verification_baseline_captured_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.verification_baseline_captured = true;
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("verification_baseline_captured"),
            "verification_baseline_captured must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert!(
            loaded.verification_baseline_captured,
            "a prepared run must survive the save/load the real pipeline performs"
        );
    }

    /// D-18f: `preflight_retries` round-trips through serde (its own key
    /// appears in the persisted JSON) — the wedge this counter bounds spans
    /// separate `devflow` invocations, so it must survive a save/load
    /// cycle, not just live in memory — and a serde-absent value (state
    /// written by a pre-18f binary) deserializes to 0, not a hard error.
    #[test]
    fn preflight_retries_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.preflight_retries = 2;
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("preflight_retries"),
            "preflight_retries must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.preflight_retries, 2,
            "preflight_retries must round-trip through serde"
        );

        let absent_json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded_absent: State = serde_json::from_str(absent_json).unwrap();
        assert_eq!(loaded_absent.preflight_retries, 0);
    }

    /// The persisted JSON carries no `supervisor` record (52.2-25) and no key for the
    /// monitor pid field 50-16 removed (R-9): the runner lock, not the state file, answers
    /// liveness. The removed keys are built from pieces so this file holds no quoted
    /// copy of them (T-50-43). Control: a key the state does carry is found.
    #[test]
    fn persisted_state_carries_no_supervisor_or_monitor_pid_key() {
        let state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("\"project_root\""),
            "control: a carried key must appear in persisted JSON: {json}"
        );
        for removed in [concat!("super", "visor"), concat!("monitor", "_pid")] {
            let removed_key = ["\"", removed, "\""].concat();
            assert!(
                !json.contains(&removed_key),
                "the removed {removed} key must not appear in persisted JSON: {json}"
            );
        }
    }

    /// D-01: a state file an older build wrote, with its `supervisor` and
    /// `pending_supervisor` records, still loads: `State` denies no unknown field, so
    /// the removed keys are ignored, and a round trip writes neither back. Control:
    /// the same file without the required `phase` fails to load, so the load is real.
    #[test]
    fn a_state_file_with_the_removed_supervisor_fields_still_loads() {
        let with_records = |phase: &str| {
            format!(
                r#"{{
            "stage": "code",
            {phase}
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo",
            "supervisor": {{
                "socket_path": "/c/sock/0123456789abcdef-50-00000000000000ab.sock",
                "launch_id": "00000000000000ab",
                "agent_pgid": 4242,
                "agent_start_time": 123456,
                "boot_id": "boot-id"
            }},
            "pending_supervisor": {{
                "launch_id": "00000000000000ac",
                "socket_path": "/c/sock/0123456789abcdef-50-00000000000000ac.sock",
                "liveness_path": "/repo/.devflow/supervisor-00000000000000ac.live"
            }}
        }}"#
            )
        };
        let loaded: State = serde_json::from_str(&with_records(r#""phase": 50,"#))
            .expect("an older state file with the removed records loads");
        assert_eq!(loaded.phase, PhaseId::new(50));
        assert_eq!(loaded.stage, Stage::Code);
        let written = serde_json::to_value(&loaded).unwrap();
        let keys = written.as_object().expect("a state is an object");
        assert!(
            keys.contains_key("phase"),
            "the round trip wrote: {written}"
        );
        for removed in ["supervisor", "pending_supervisor"] {
            assert!(
                !keys.contains_key(removed),
                "the round trip wrote the removed `{removed}` key back: {written}"
            );
        }
        let reloaded: State = serde_json::from_value(written).expect("the round trip loads");
        assert_eq!(reloaded.phase, loaded.phase);

        let missing_phase = serde_json::from_str::<State>(&with_records(""));
        assert!(
            missing_phase.is_err(),
            "control: a file without the required `phase` must fail to load"
        );
    }

    /// 54.3 R2-C1: a state file written before `launch_id` existed loads with `None`; a
    /// `None` is not written back, and a `Some` round-trips.
    #[test]
    fn a_state_file_without_a_launch_id_loads_with_none() {
        let old = r#"{ "stage": "code", "phase": 50, "agent": "claude", "mode": "auto",
            "started_at": "0", "project_root": "/repo" }"#;
        let loaded: State = serde_json::from_str(old).expect("an old state file loads");
        assert_eq!(loaded.launch_id, None);
        let written = serde_json::to_value(&loaded).unwrap();
        assert!(
            !written.as_object().unwrap().contains_key("launch_id"),
            "a None launch id is not written: {written}"
        );
        let mut launched = loaded;
        launched.launch_id = Some("00000000000000ab".to_string());
        let reloaded: State =
            serde_json::from_value(serde_json::to_value(&launched).unwrap()).unwrap();
        assert_eq!(reloaded.launch_id.as_deref(), Some("00000000000000ab"));
    }

    /// 54.3 R3-M1: a state file written before `launch_failure` existed loads with
    /// `None`; a `None` is not written back, and a `Some` round-trips.
    #[test]
    fn a_state_file_without_a_launch_failure_loads_with_none() {
        let old = r#"{ "stage": "plan", "phase": 50, "agent": "claude", "mode": "auto",
            "started_at": "0", "project_root": "/repo" }"#;
        let loaded: State = serde_json::from_str(old).expect("an old state file loads");
        assert_eq!(loaded.launch_failure, None);
        let written = serde_json::to_value(&loaded).unwrap();
        assert!(
            !written.as_object().unwrap().contains_key("launch_failure"),
            "a None launch failure is not written: {written}"
        );
        let mut failed = loaded;
        failed.launch_failure = Some("systemd-run could not start the unit".to_string());
        let reloaded: State =
            serde_json::from_value(serde_json::to_value(&failed).unwrap()).unwrap();
        assert_eq!(
            reloaded.launch_failure.as_deref(),
            Some("systemd-run could not start the unit")
        );
    }

    /// `session_id` round-trips through serde as an exact `Option<String>`
    /// (D-04, 28-02).
    #[test]
    fn session_id_round_trips_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.session_id = Some("cf29bfec-69e8-45df-a4f3-3da08ab6f66e".to_string());
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("session_id"),
            "session_id must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.session_id.as_deref(),
            Some("cf29bfec-69e8-45df-a4f3-3da08ab6f66e"),
            "session_id must round-trip through serde"
        );
    }

    /// A serde-absent `session_id` (state written by a pre-28-02 binary) must
    /// deserialize to `None`, not fail to deserialize.
    #[test]
    fn session_id_absent_from_json_defaults_to_none() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert_eq!(loaded.session_id, None);
    }

    /// CR-02 (45-REVIEW.md): the base resolved at `start` only survives to
    /// the later, separate process that merges the phase branch if it is
    /// actually written to `state.json`.
    #[test]
    fn base_branch_round_trips_and_tolerates_states_predating_the_field() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.base_branch = Some("workspace/example".to_string());
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("base_branch"),
            "base_branch must appear in persisted JSON"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.base_branch.as_deref(),
            Some("workspace/example"),
            "base_branch must round-trip through serde"
        );

        // NEGATIVE CONTROL: a state written before this field existed must
        // still deserialize, landing on `None` so the caller falls back to
        // the resolver. Without this, `#[serde(default)]` could be dropped
        // and every pre-existing state.json on disk would fail to load.
        let without = json
            .replace(",\"base_branch\":\"workspace/example\"", "")
            .replace("\"base_branch\":\"workspace/example\",", "");
        assert!(
            !without.contains("base_branch"),
            "the field must actually be removed for this control to mean anything"
        );
        let legacy: State = serde_json::from_str(&without)
            .expect("a state predating base_branch must still deserialize");
        assert_eq!(legacy.base_branch, None);
    }

    /// #281 (D-09): the target an `--until` halt records survives to the separate
    /// `resume` process, and a state saved before the field existed loads as `None`,
    /// so its resume falls back to `Stage::next`.
    #[test]
    fn until_halt_target_round_trips_and_tolerates_states_predating_the_field() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.until_halt_target = Some(Stage::Validate);
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("until_halt_target"),
            "until_halt_target must appear in persisted JSON: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.until_halt_target,
            Some(Stage::Validate),
            "until_halt_target must round-trip through serde"
        );

        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value
            .as_object_mut()
            .expect("a state serializes to an object")
            .remove("until_halt_target")
            .expect("the key was present to remove");
        let without = value.to_string();
        assert!(
            !without.contains("until_halt_target"),
            "the field must actually be removed for this control to mean anything"
        );
        let legacy: State = serde_json::from_str(&without)
            .expect("a state predating until_halt_target must still deserialize");
        assert_eq!(legacy.until_halt_target, None);
    }

    /// WR-02 (49-REVIEW.md): `gate_notify_cmd` round-trips, a state written
    /// before the field existed loads as `None`, and an unset value is not
    /// written at all.
    #[test]
    fn gate_notify_cmd_round_trips_and_tolerates_states_predating_the_field() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        assert_eq!(
            state.gate_notify_cmd, None,
            "State::new must not capture a command"
        );
        let unset = serde_json::to_string(&state).unwrap();
        assert!(!unset.contains("gate_notify_cmd"));
        let legacy: State =
            serde_json::from_str(&unset).expect("a state without gate_notify_cmd must deserialize");
        assert_eq!(legacy.gate_notify_cmd, None);

        state.gate_notify_cmd = Some("notify-send gate".to_string());
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"gate_notify_cmd\":\"notify-send gate\""));
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.gate_notify_cmd.as_deref(), Some("notify-send gate"));
    }

    /// A state file written by a 3.x binary may still carry `yes_ship`, which
    /// v4.0 removed with the Ship gate (D-01). It must still load, and the
    /// key must not come back on the next save.
    #[test]
    fn a_state_file_with_a_leftover_yes_ship_key_still_loads() {
        // Split so the removed-surface scan does not read this control as a leftover.
        let json = concat!(
            r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo",
            "yes"#,
            r#"_ship": true
        }"#
        );
        let loaded: State =
            serde_json::from_str(json).expect(concat!("a leftover yes", "_ship key must load"));
        assert_eq!(loaded.stage, Stage::Code);
        let saved = serde_json::to_string(&loaded).unwrap();
        assert!(
            !saved.contains(concat!("yes", "_ship")),
            "the key is dropped on save: {saved}"
        );
    }

    /// A state file written before 52-24 carries the verification-window keys
    /// of the report-authorship heuristic v4.0 removed. It must still load, the
    /// three removed keys must not come back on the next save, and the kept
    /// `verification_baseline_captured` (which `devflow resume` reads to tell a
    /// prepared run from a reservation) keeps its value.
    #[test]
    fn a_state_with_the_removed_verification_fields_still_loads() {
        let removed = [
            "last_verification_fingerprint",
            "last_verification_mtime_nanos",
            "verification_run_nonce",
        ];
        let json = r#"{
            "stage": "validate",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo",
            "last_verification_fingerprint": 81985529216486895,
            "verification_baseline_captured": true,
            "last_verification_mtime_nanos": 1794380000000000000,
            "verification_run_nonce": 3
        }"#;
        let loaded: State =
            serde_json::from_str(json).expect("a state with the removed keys must load");
        assert_eq!(loaded.stage, Stage::Validate);
        assert!(loaded.verification_baseline_captured);
        let saved = serde_json::to_string(&loaded).unwrap();
        for key in removed {
            assert!(
                !saved.contains(key),
                "the removed key {key} is dropped on save: {saved}"
            );
        }
        assert!(saved.contains("verification_baseline_captured"), "{saved}");
    }

    /// 20c: `stop_until`/`stopped`/`stop_reason` all round-trip through
    /// serde — each field's own key appears in the persisted JSON, and a
    /// fresh deserialize recovers the exact values set.
    #[test]
    fn stop_fields_round_trip_through_serde() {
        let mut state = State::new(
            PhaseId::new(1),
            AgentKind::Claude,
            Mode::Auto,
            PathBuf::from("/repo"),
        );
        state.stop_until = Some(Stage::Plan);
        state.stopped = true;
        state.stop_reason = Some("stopped after plan completed (--until plan)".to_string());
        let json = serde_json::to_string(&state).unwrap();
        assert!(
            json.contains("stop_until") && json.contains("stopped") && json.contains("stop_reason"),
            "all three stop fields must appear in persisted JSON: {json}"
        );
        let loaded: State = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.stop_until,
            Some(Stage::Plan),
            "stop_until must round-trip through serde"
        );
        assert!(loaded.stopped, "stopped must round-trip through serde");
        assert_eq!(
            loaded.stop_reason.as_deref(),
            Some("stopped after plan completed (--until plan)"),
            "stop_reason must round-trip through serde"
        );
    }

    /// A serde-absent `stop_until`/`stopped`/`stop_reason` (state written by
    /// a pre-20c binary) must default to `None`/`false`/`None`, not fail to
    /// deserialize — the same backward-compat pattern as every other
    /// `#[serde(default)]` field added since 17-01.
    #[test]
    fn stop_fields_absent_from_json_default() {
        let json = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(json).unwrap();
        assert_eq!(loaded.stop_until, None);
        assert!(!loaded.stopped);
        assert_eq!(loaded.stop_reason, None);
    }

    // ------------------------------------------------------------------
    // Phase 41 Task 6: AgentKind::Antigravity (unique test prefix so the
    // verify filter matches ONLY the new work — F6).
    // ------------------------------------------------------------------

    #[test]
    fn agent_kind_antigravity_from_str_is_case_insensitive() {
        assert_eq!(
            "antigravity".parse::<AgentKind>().unwrap(),
            AgentKind::Antigravity
        );
        assert_eq!(
            "ANTIGRAVITY".parse::<AgentKind>().unwrap(),
            AgentKind::Antigravity
        );
        assert_eq!(
            "Antigravity".parse::<AgentKind>().unwrap(),
            AgentKind::Antigravity
        );
    }

    #[test]
    fn agent_kind_antigravity_display_is_lowercase() {
        assert_eq!(AgentKind::Antigravity.to_string(), "antigravity");
    }

    #[test]
    fn agent_kind_antigravity_serde_round_trips_lowercase() {
        let wire = serde_json::to_string(&AgentKind::Antigravity).unwrap();
        assert_eq!(wire, "\"antigravity\"");
        let back: AgentKind = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, AgentKind::Antigravity);
    }

    #[test]
    fn agent_kind_antigravity_error_message_lists_it() {
        let err = "aider".parse::<AgentKind>().unwrap_err();
        assert!(
            err.to_string().contains("antigravity"),
            "the parse error must advertise the new agent: {err}"
        );
    }

    #[test]
    fn agent_kind_antigravity_driver_for_resolves() {
        assert_eq!(
            crate::agents::driver_for(AgentKind::Antigravity).name(),
            "Antigravity"
        );
    }

    // ------------------------------------------------------------------
    // Phase 42 Task 2: AgentKind::Hermes (HRMS-01, D-05, D-06).
    // ------------------------------------------------------------------

    #[test]
    fn agent_kind_hermes_from_str_is_case_insensitive() {
        assert_eq!("hermes".parse::<AgentKind>().unwrap(), AgentKind::Hermes);
        assert_eq!("HERMES".parse::<AgentKind>().unwrap(), AgentKind::Hermes);
        assert_eq!("Hermes".parse::<AgentKind>().unwrap(), AgentKind::Hermes);
    }

    #[test]
    fn agent_kind_hermes_display_is_lowercase() {
        assert_eq!(AgentKind::Hermes.to_string(), "hermes");
    }

    #[test]
    fn agent_kind_hermes_serde_round_trips_lowercase() {
        let wire = serde_json::to_string(&AgentKind::Hermes).unwrap();
        assert_eq!(wire, "\"hermes\"");
        let back: AgentKind = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, AgentKind::Hermes);
    }

    #[test]
    fn agent_kind_hermes_error_message_lists_it() {
        let err = "aider".parse::<AgentKind>().unwrap_err();
        assert!(
            err.to_string().contains("hermes"),
            "the parse error must advertise the new agent: {err}"
        );
    }

    #[test]
    fn agent_kind_hermes_driver_for_resolves() {
        assert_eq!(
            crate::agents::driver_for(AgentKind::Hermes).name(),
            "Hermes"
        );
    }

    /// A state without the `auto_answer_off` key loads with auto-answer on, and
    /// so does one carrying the pre-rename key `triage_off`, which is ignored,
    /// not migrated. A set flag is saved under `auto_answer_off` only.
    #[test]
    fn a_state_without_auto_answer_off_loads_as_on() {
        let predating = r#"{
            "stage": "code",
            "phase": 1,
            "agent": "claude",
            "mode": "auto",
            "started_at": "0",
            "project_root": "/repo"
        }"#;
        let loaded: State = serde_json::from_str(predating).unwrap();
        assert!(!loaded.auto_answer_off, "no key loads as on");
        let old_key = predating.replace(
            "\"project_root\": \"/repo\"",
            "\"project_root\": \"/repo\", \"triage_off\": true",
        );
        assert!(old_key.contains("\"triage_off\": true"), "{old_key}");
        let from_old_key: State = serde_json::from_str(&old_key).unwrap();
        assert!(
            !from_old_key.auto_answer_off,
            "the pre-rename key is ignored: {old_key}"
        );
        let mut off = loaded;
        off.auto_answer_off = true;
        let json = serde_json::to_string(&off).unwrap();
        assert!(json.contains("\"auto_answer_off\":true"), "{json}");
        assert!(!json.contains("triage_off"), "{json}");
        let reloaded: State = serde_json::from_str(&json).unwrap();
        assert!(
            reloaded.auto_answer_off,
            "a set flag survives a save: {json}"
        );
    }
}
