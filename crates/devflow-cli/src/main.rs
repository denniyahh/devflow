use clap::{Parser, Subcommand};
use devflow_core::mode::Mode;
use devflow_core::stage::Stage;
use devflow_core::state::AgentKind;
use std::path::PathBuf;

#[cfg(test)]
mod test_support;

mod staleness;

mod gate_notify;

mod wait;

mod preflight;

mod pipeline_launch;
use pipeline_launch::resume_with_fallback;

mod pipeline_outcomes;

mod pipeline_gate;

mod ask_server;

mod auto_answer_client;

mod auto_answer_score;

mod phase_worktree;

mod service;

mod log_collapse;

mod commands;
use commands::{
    GateAnswerKind, cleanup, discard, doctor, gate_list, gate_respond, gate_show, gate_sweep,
    history_cmd, logs, pause, start, status, stop,
};
use devflow_core::phase_id::PhaseId;

mod config_parse;

mod wait_for;

mod verb_line;

mod code_gaps;

mod gate_signoff;

#[derive(Debug, Parser)]
#[command(
    name = "devflow",
    version = build_version(),
    about = "An opinionated, GSD-native take on AI-driven development automation"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Begin the workflow for a phase: Plan → Code → Validate.
    ///
    /// It launches the run, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the launch) and exits 0, 1 or 75 like `devflow wait`,
    /// printing that one line.
    Start {
        /// Phase number to work on.
        #[arg(long)]
        phase: PhaseId,
        /// Agent to launch.
        #[arg(long, default_value = "claude")]
        agent: AgentKind,
        /// Pipeline mode: `auto` runs unattended and finishes on a passing
        /// Validate; `supervise` gates at Validate.
        #[arg(long)]
        mode: Mode,
        /// Run the agent directly in the primary checkout instead of an
        /// isolated worktree (not recommended for unattended runs).
        #[arg(long)]
        no_worktree: bool,
        /// Check, read-only, what a real start would refuse, then print the
        /// pipeline that would run; launches and writes nothing and names the
        /// start checks it skips.
        #[arg(long)]
        dry_run: bool,
        /// Run the pipeline through `<stage>` and halt cleanly before
        /// advancing further (e.g. `--until plan` runs Plan then stops
        /// before Code).
        #[arg(long)]
        until: Option<Stage>,
        /// Run the Plan stage as a reviews pass: `/gsd-plan-phase N --reviews`,
        /// incorporating the phase's REVIEWS.md; refused without that file.
        #[arg(long)]
        reviews: bool,
        /// A second agent that takes over the Code stage once if the agent is
        /// rate-limited there (D-01, `51-CONTEXT.md`). Failover happens only at
        /// Code; at any other stage a rate limit waits at the stage's gate.
        ///
        /// Persisted in the run state (`state-NN.json`) before the first
        /// runner launches, and checked here as far as launch can tell: it
        /// must differ from `--agent`, its binary must be installed, it must
        /// have a `devflow_ask` registration (claude, codex or pi) and its
        /// driver must be healthy. The full preflight runs again at the handoff
        /// itself.
        ///
        /// Overrides a `fallback_agent` key in `devflow.toml` when both are
        /// given. No environment variable selects it.
        #[arg(long)]
        fallback_agent: Option<AgentKind>,
        /// Turn auto-answer off for this run: every question goes to the
        /// operator. Refused when devflow.toml does not enable auto-answer.
        #[arg(long)]
        no_auto_answer: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Internal: the foreground runner a phase's user unit runs (D-02).
    ///
    /// Takes the phase's runner lock (`.devflow/.runner-NN`) before anything else and
    /// holds it for its whole life, reports ready to systemd once it holds it, then runs
    /// the phase's stages in this process. Hidden: a user unit runs it, never an operator.
    #[command(name = "__runner", hide = true)]
    Runner {
        /// Project root whose phase this runner drives.
        #[arg(long)]
        project: PathBuf,
        /// Phase to run.
        #[arg(long)]
        phase: PhaseId,
    },
    /// Internal: the stdio MCP server an agent DevFlow launched spawns (D-03).
    ///
    /// Speaks newline-delimited JSON-RPC on stdin and stdout and offers one tool,
    /// `devflow_ask`, whose call opens a question gate and returns the operator's
    /// `gate answer`. Hidden: an agent's MCP registration runs it, never an operator.
    #[command(name = "__ask", hide = true)]
    Ask {
        /// Project root of the launching run.
        #[arg(long)]
        project: PathBuf,
        /// Phase of the launching run.
        #[arg(long)]
        phase: PhaseId,
        /// Stage whose gate a question opens.
        #[arg(long)]
        stage: Stage,
        /// How long a question waits for its answer, in seconds.
        #[arg(long)]
        timeout_secs: u64,
        /// The launching run's `started_at`.
        #[arg(long)]
        run_started_at: String,
        /// The longest one call is held, in seconds, before it replies
        /// `pending`; absent holds a call until its question ends.
        #[arg(long)]
        hold_cap_secs: Option<u64>,
    },
    /// Internal: measure Jev on the operator's past answers (D-01, D-04).
    ///
    /// Mines every named project, scores each question leave-one-out with the request
    /// a run sends, and writes the corpus, the scores and a counts-only report under
    /// the user data dir. Hidden: a one-off measurement, not an operator workflow.
    #[command(name = "__auto-answer-score", hide = true)]
    Score {
        /// A project to mine, as `<name>=<path>`; repeatable.
        #[arg(long = "project", value_name = "NAME=PATH", required = true)]
        projects: Vec<auto_answer_score::ProjectArg>,
        /// A project's phase whose labels are left out, as `<name>:<phase>`; repeatable.
        #[arg(long = "exclude", value_name = "NAME:PHASE")]
        excludes: Vec<auto_answer_score::ExcludeArg>,
        /// The Jev model to score with.
        #[arg(long, default_value = devflow_core::auto_answer::DEFAULT_MODEL)]
        model: String,
    },
    /// Resume a phase from its saved stage after a rate limit or infrastructure pause.
    ///
    /// Unlike `start`, this loads the persisted per-phase state and
    /// relaunches its saved stage — it does NOT create a new branch/worktree
    /// or reset the workflow to Plan (review consensus #5); agent and mode
    /// come from the saved state.
    ///
    /// It relaunches the run, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the launch) and exits 0, 1 or 75 like `devflow wait`,
    /// printing that one line.
    Resume {
        /// Phase to resume.
        #[arg(long)]
        phase: PhaseId,
        /// Hand the saved run to a different agent driver; omit to keep its saved agent.
        #[arg(long)]
        agent: Option<AgentKind>,
        /// Re-arm the run's one-hop fallback for the Code stage (D-01,
        /// `51-CONTEXT.md`): sets it to this agent and clears a spent mark, so a
        /// run whose fallback was used can fail over once more. Accepted on a run
        /// that is not live (stopped, or whose runner has ended);
        /// refused over a live run like any resume.
        ///
        /// Checked as on `devflow start`: it must differ from the agent the run
        /// resumes under, its binary must be installed and its driver healthy, and
        /// in `--mode auto` it must be `claude` or `antigravity`. Omit it to keep
        /// the saved fallback as it is, spent or not. `resume` does not re-read the
        /// `devflow.toml` key; only `start` does.
        #[arg(long)]
        fallback_agent: Option<AgentKind>,
        /// Rerun Plan as a reviews pass, `/gsd-plan-phase N --reviews`, on a run its
        /// `--until plan` cap halted after Plan; the cap still holds, so the run halts
        /// again after Plan. Refused in any other state and without the phase's
        /// NN-REVIEWS.md.
        #[arg(long)]
        reviews: bool,
        /// Turn auto-answer off for this run: every question goes to the
        /// operator. Refused when devflow.toml does not enable auto-answer, and
        /// when the run already has auto-answer off; omit it to keep the run's
        /// setting.
        #[arg(long)]
        no_auto_answer: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Inspect and answer human gates (the pause points where the workflow
    /// waits for approval).
    Gate {
        #[command(subcommand)]
        action: GateCmd,
    },
    /// Print or follow an agent's captured output for a phase.
    Logs {
        /// Phase to show (defaults to the single active phase, else the
        /// most recently written capture file).
        #[arg(long)]
        phase: Option<PhaseId>,
        /// Keep watching for new output until the agent exits.
        #[arg(long, short = 'f')]
        follow: bool,
        /// Show the agent's stderr capture instead of stdout.
        #[arg(long)]
        stderr: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Wait up to 8 s (`--for` sets 1-600 s) for the run's next stop point; exit 0 at a
    /// stop, 1 at a failure, 75 while still running.
    Wait {
        /// Phase to wait on.
        #[arg(long)]
        phase: PhaseId,
        /// Seconds to wait, 1-600 (default 8).
        #[arg(long = "for", value_name = "SECONDS", value_parser = wait_for::parse_wait_for)]
        for_: Option<std::time::Duration>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Show a phase's chronological events and retained attempt evidence.
    History {
        /// Phase to show (defaults to the single active phase).
        phase: Option<PhaseId>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// List a phase's questions from the event log: those auto-answer decided,
    /// and those escalated to the operator with the reason, answered or not.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Ledger {
        #[command(subcommand)]
        action: Option<LedgerCmd>,
        /// Phase to list.
        #[arg(required = true)]
        phase: Option<PhaseId>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Output as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Approve a threshold proposal that auto-answer calibration wrote; nothing
    /// takes effect until the operator approves it.
    Calibration {
        #[command(subcommand)]
        action: CalibrationCmd,
    },
    /// Remove what is safe to remove: a finished run, a dead start's reservation, or
    /// a worktree with no run state, once its branch is merged into the base, its
    /// worktree is clean and no run is live. Says why it keeps the rest, and names
    /// `devflow discard` (or `devflow resume` for an incomplete run).
    Cleanup {
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Remove a phase's worktree, its uncommitted changes, its run state, its
    /// feature branch, and the gate files and hold temps a killed run left,
    /// after listing them. Refuses a live run or a gate something still waits
    /// on; refuses an unmerged branch unless `--delete-unmerged-branch` names it.
    Discard {
        /// Phase to discard.
        #[arg(long)]
        phase: PhaseId,
        /// Also delete the phase's feature branch when it has commits not
        /// merged into the base. The value must be that branch's name.
        #[arg(long, value_name = "BRANCH")]
        delete_unmerged_branch: Option<String>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Show current workflow state.
    Status {
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Audit the environment and report what's installed, missing, or broken.
    Doctor {
        /// Output as JSON.
        #[arg(long)]
        json: bool,
        /// Project root (optional — doctor works without a project too).
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Stop the phase's run once its running stage finishes; `devflow resume` continues at the next stage.
    ///
    /// Records a pause request on a live run and returns at once; the runner halts at the
    /// next stage boundary instead of mid-stage. It signals nothing, answers no gate, and is
    /// refused on a run that is not live or waits at a gate.
    Pause {
        /// Phase to pause.
        #[arg(long)]
        phase: PhaseId,
        /// Project root. Overrides the positional argument when supplied.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Stop the phase's DevFlow user service and report how the run ended.
    ///
    /// Stops the phase's systemd user unit (`systemctl --user stop`), which ends its
    /// runner and the agent, then reports from the run state: stopped, finished, stopped
    /// during launch, or crashed. With no live run it does nothing; while another DevFlow
    /// verb holds the phase it stops nothing and says so.
    Stop {
        /// Phase to stop.
        #[arg(long)]
        phase: PhaseId,
        /// Project root. Overrides the positional argument when supplied.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum LedgerCmd {
    /// Replace the answer of one answered question in the phase's ledger. The
    /// operator's verb: refused for an unknown, open or closed question, a
    /// discarded run, and an agent-marked caller; nothing is written then.
    #[command(group(
        clap::ArgGroup::new("choice")
            .required(true)
            .multiple(false)
            .args(["option", "text"])
    ))]
    Override {
        /// Phase whose ledger holds the question.
        phase: PhaseId,
        /// The question id `devflow ledger` showed.
        #[arg(long = "question-id")]
        question_id: String,
        /// The id of the new option, one the question offered.
        #[arg(long)]
        option: Option<String>,
        /// A new free-text answer; an empty text is refused.
        #[arg(long)]
        text: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum CalibrationCmd {
    /// Put a pending calibration proposal in force. The operator's verb:
    /// refused for an agent-marked caller, a stale or unknown proposal, or one
    /// for another model; nothing is written then.
    Approve {
        /// The proposal id `devflow status` showed.
        proposal_id: String,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum GateCmd {
    /// List gates awaiting a response.
    List {
        /// List open gates across every root this machine has registered
        /// (`devflow start` registers a launched phase), instead of only
        /// the current project.
        #[arg(long = "all-roots")]
        all_roots: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Approve an open gate — the workflow advances.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Approve {
        /// Phase whose gate to approve.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Optional free-text note recorded with the approval.
        #[arg(long)]
        note: Option<String>,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Reject an open gate — the stage is fixed and relaunched. A rejection
    /// never ends the run, whatever its note says: use `gate abort` for that.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Reject {
        /// Phase whose gate to reject.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Required note explaining what to fix.
        #[arg(long)]
        note: String,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Sign off an open Validate gate where GSD reads `human_needed` — the run takes
    /// `/gsd-verify-work` with the note as the sign-off results, then Validate. Refused,
    /// with nothing written, in any other state: another GSD status, a failed GSD read,
    /// another stage, a blank note, a stale gate id, a gate that is not a verification
    /// gate, or no registered waiter.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Signoff {
        /// Phase whose gate to sign off.
        phase: PhaseId,
        /// Stage of the gate: only `validate` is accepted.
        #[arg(long = "stage")]
        stage: Stage,
        /// The gate id `gate list` showed; a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: String,
        /// The sign-off results `/gsd-verify-work` records.
        #[arg(long)]
        note: String,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Abort the run at an open gate — the only answer that ends the run.
    Abort {
        /// Phase whose gate to answer with an abort.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Optional free-text note recorded as the abort's reason.
        #[arg(long)]
        note: Option<String>,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Answer a question gate with one of the options it offers, or with free
    /// text. Approve and reject are refused on a question gate; abort still
    /// ends the run.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    #[command(group(
        clap::ArgGroup::new("choice")
            .required(true)
            .multiple(false)
            .args(["option", "text"])
    ))]
    Answer {
        /// Phase whose question gate to answer.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// The gate id `gate list` showed: one answer decides only the gate
        /// it names.
        #[arg(long = "gate-id")]
        gate_id: String,
        /// The id of the chosen option, matched exactly.
        #[arg(long)]
        option: Option<String>,
        /// A free-text answer; an empty text is an answer.
        #[arg(long)]
        text: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Print an open gate's full, untruncated context (21a) — `gate list`
    /// truncates context to 300 chars, as the gate banner does; this reads it in
    /// full, control-char sanitized.
    Show {
        /// Phase whose gate to show.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Answer or report aged, unattended gates across every registered root
    /// (23b) — bounds an abandoned run's lifetime without `kill(1)` and
    /// without a live runner. On-demand only: nothing schedules this for you.
    Sweep {
        /// Age threshold in seconds — a gate older than this is reaped.
        /// Defaults to `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS` (three days,
        /// held equal to `DEVFLOW_GATE_TIMEOUT_SECS` so a sweep cannot reap a
        /// gate a live monitor is still polling).
        #[arg(long = "max-age-secs")]
        max_age_secs: Option<u64>,
        /// Report what would be reaped without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Restrict the sweep to one project root instead of every root
        /// this machine has registered (`registry::load_roots`).
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    #[error(transparent)]
    Workflow(#[from] devflow_core::workflow::WorkflowError),
    #[error(transparent)]
    Git(#[from] devflow_core::git::GitError),
    #[error(transparent)]
    Worktree(#[from] devflow_core::worktree::WorktreeError),
    #[error(transparent)]
    Gate(#[from] devflow_core::gates::GateError),
    #[error("{0}")]
    Message(String),
    /// An abort whose `abort_started` record could not be appended to the event log;
    /// nothing was consumed, closed or cleared (#376, 54.3 R2-M4, R3-C4).
    #[error("{0}")]
    AbortNotRecorded(String),
}

/// `--version`'s text after the binary name: the package version, then the
/// commit `build.rs` embedded and whether the tree was dirty. A build without
/// git embeds an empty commit, which reads `unknown`; any dirty flag other
/// than `true` reads `clean`, matching how the staleness check reads it.
fn version_label(version: &str, commit: &str, dirty: &str) -> String {
    let commit = if commit.is_empty() { "unknown" } else { commit };
    let tree = if dirty == "true" { "dirty" } else { "clean" };
    format!("{version} ({commit}, {tree})")
}

/// [`version_label`] for this binary's own build, built once: clap needs a
/// `'static` string.
fn build_version() -> &'static str {
    static LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LABEL.get_or_init(|| {
        version_label(
            env!("CARGO_PKG_VERSION"),
            env!("DEVFLOW_BUILD_COMMIT"),
            env!("DEVFLOW_BUILD_DIRTY"),
        )
    })
}

/// Tracing is off unless `RUST_LOG` names a filter: an unset or empty value
/// prints no tracing lines, so a command's output is its own sentences. A
/// value that does not parse keeps the `info` fallback, and `doctor` reports
/// it as invalid. Both log-format branches build the same filter.
fn main() {
    gate_notify::arm();
    match std::env::var("DEVFLOW_LOG_FORMAT").as_deref() {
        Ok("json") => {
            let filter = match std::env::var("RUST_LOG") {
                Ok(value) if !value.is_empty() => {
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
                }
                _ => tracing_subscriber::EnvFilter::new("off"),
            };
            tracing_subscriber::fmt()
                .json()
                .with_writer(std::io::stderr)
                .with_env_filter(filter)
                .init();
        }
        _ => {
            let filter = match std::env::var("RUST_LOG") {
                Ok(value) if !value.is_empty() => {
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
                }
                _ => tracing_subscriber::EnvFilter::new("off"),
            };
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_env_filter(filter)
                .init();
        }
    }
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

/// Follow `phase` from `from` with one `wait` and exit with its code, its line the last
/// one on stdout (#376, D-09, D-03, D-04); `None` (a dry run, an abort) returns at once.
/// The deadline is taken here, when the follow starts: `bound` covers the follow, not the
/// launch or answer before it (CONTEXT D-09 as amended). Only `wait` passes its `--for`;
/// start, resume and the gate verbs pass [`wait::WAIT_BOUND`] (D-00b).
fn follow_and_exit(
    root: &std::path::Path,
    phase: PhaseId,
    from: Option<wait::WaitFrom>,
    bound: std::time::Duration,
) -> Result<(), CliError> {
    let Some(from) = from else {
        return Ok(());
    };
    let outcome = wait::wait(root, phase, &from, std::time::Instant::now() + bound);
    println!("{}", outcome.line);
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    match outcome.code {
        0 => Ok(()),
        code => std::process::exit(code),
    }
}

fn run() -> Result<(), CliError> {
    let cli = Cli::parse();
    match cli.command {
        Command::Start {
            phase,
            agent,
            mode,
            no_worktree,
            dry_run,
            until,
            reviews,
            fallback_agent,
            no_auto_answer,
            project,
        } => {
            // Worktree is the default; `--no-worktree` is the only switch.
            let worktree = !no_worktree;
            let root = project_root(project)?;
            let follow = start(
                &root,
                phase,
                agent,
                mode,
                worktree,
                dry_run,
                until,
                reviews,
                commands::FallbackSource::FlagOrConfig(fallback_agent),
                no_auto_answer,
            )?;
            follow_and_exit(&root, phase, follow, wait::WAIT_BOUND)
        }
        Command::Runner { project, phase } => {
            match pipeline_launch::run_runner(&project_root(project)?, phase)? {
                0 => Ok(()),
                code => {
                    use std::io::Write as _;
                    let _ = std::io::stdout().flush();
                    std::process::exit(code)
                }
            }
        }
        Command::Ask {
            project,
            phase,
            stage,
            timeout_secs,
            run_started_at,
            hold_cap_secs,
        } => {
            let code = ask_server::serve(ask_server::AskArgs {
                project,
                phase,
                stage,
                timeout_secs,
                run_started_at,
                hold_cap_secs,
            });
            use std::io::Write as _;
            let _ = std::io::stdout().flush();
            std::process::exit(code)
        }
        Command::Score {
            projects,
            excludes,
            model,
        } => auto_answer_score::run_score(&auto_answer_score::ScoreArgs {
            projects,
            excludes,
            model,
        }),
        Command::Resume {
            phase,
            agent,
            fallback_agent,
            reviews,
            no_auto_answer,
            project,
        } => {
            let root = project_root(project)?;
            let follow =
                resume_with_fallback(&root, phase, agent, fallback_agent, reviews, no_auto_answer)?;
            follow_and_exit(&root, phase, follow, wait::WAIT_BOUND)
        }
        Command::Gate { action } => match action {
            GateCmd::List { all_roots, project } => gate_list(&project_root(project)?, all_roots),
            GateCmd::Approve {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => {
                let root = project_root(project)?;
                let answered =
                    gate_respond(&root, phase, stage, GateAnswerKind::Approve, note, gate_id)?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Reject {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => {
                let root = project_root(project)?;
                let answered = gate_respond(
                    &root,
                    phase,
                    stage,
                    GateAnswerKind::Reject,
                    Some(note),
                    gate_id,
                )?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Signoff {
                phase,
                stage,
                gate_id,
                note,
                project,
            } => {
                let root = project_root(project)?;
                let answered = gate_signoff::gate_signoff(&root, phase, stage, &gate_id, &note)?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Abort {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => gate_respond(
                &project_root(project)?,
                phase,
                stage,
                GateAnswerKind::Abort,
                note,
                gate_id,
            )
            .map(|_| ()),
            GateCmd::Answer {
                phase,
                stage,
                gate_id,
                option,
                text,
                project,
            } => {
                let root = project_root(project)?;
                let answered = commands::gate_answer(
                    &root,
                    phase,
                    stage,
                    &gate_id,
                    &answer_choice(option, text)?,
                )?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Show {
                phase,
                stage,
                project,
            } => gate_show(&project_root(project)?, phase, stage),
            GateCmd::Sweep {
                max_age_secs,
                dry_run,
                root,
            } => gate_sweep(max_age_secs, dry_run, root),
        },
        Command::Logs {
            phase,
            follow,
            stderr,
            project,
        } => logs(&project_root(project)?, phase, follow, stderr),
        Command::Wait {
            phase,
            for_,
            project,
        } => follow_and_exit(
            &project_root(project)?,
            phase,
            Some(wait::WaitFrom::Now),
            for_.unwrap_or(wait::WAIT_BOUND),
        ),
        Command::History { phase, project } => history_cmd(&project_root(project)?, phase),
        Command::Ledger {
            action:
                Some(LedgerCmd::Override {
                    phase,
                    question_id,
                    option,
                    text,
                    project,
                }),
            ..
        } => commands::ledger_override_report(
            &project_root(project)?,
            phase,
            &question_id,
            &answer_choice(option, text)?,
        )
        .map(|report| println!("{report}")),
        Command::Ledger {
            action: None,
            phase,
            project,
            json,
        } => {
            let phase = phase.ok_or_else(|| {
                CliError::Message("`devflow ledger` needs a phase: devflow ledger <PHASE>".into())
            })?;
            commands::ledger_report(&project_root(project)?, phase, json)
                .map(|report| println!("{report}"))
        }
        Command::Calibration {
            action:
                CalibrationCmd::Approve {
                    proposal_id,
                    project,
                },
        } => commands::calibration_approve_report(&project_root(project)?, &proposal_id)
            .map(|report| println!("{report}")),
        Command::Cleanup { project } => cleanup(&project_root(project)?),
        Command::Discard {
            phase,
            delete_unmerged_branch,
            project,
        } => discard(
            &project_root(project)?,
            phase,
            delete_unmerged_branch.as_deref(),
        ),
        Command::Status { project } => status(&project_root(project)?),
        Command::Doctor { json, project } => doctor(&project_root(project)?, json),
        Command::Pause {
            phase,
            root,
            project,
        } => pause(&project_root(root.unwrap_or(project))?, phase),
        Command::Stop {
            phase,
            root,
            project,
        } => stop(&project_root(root.unwrap_or(project))?, phase),
    }
}

fn project_root(project: PathBuf) -> Result<PathBuf, CliError> {
    if !project.exists() {
        return Err(CliError::Message(format!(
            "project path does not exist: {}",
            project.display()
        )));
    }

    let start = project
        .canonicalize()
        .map_err(|err| CliError::Message(format!("failed to resolve project path: {err}")))?;
    let mut probe = start.as_path();
    loop {
        if probe.join(".devflow").is_dir() {
            return Ok(probe.to_path_buf());
        }
        let git_entry = probe.join(".git");
        if git_entry.is_dir() {
            return Ok(probe.to_path_buf());
        }
        if git_entry.is_file() {
            if let Some(main_root) = linked_worktree_main_root(probe)
                && main_root.join(".devflow").is_dir()
            {
                return Ok(main_root);
            }
            return Ok(probe.to_path_buf());
        }
        match probe.parent() {
            Some(parent) => probe = parent,
            None => return Ok(start),
        }
    }
}

/// If `worktree` is a git linked worktree (its `.git` file points to a gitdir
/// containing a `commondir` file referencing `<main>/.git`), return the
/// canonical `<main>` path. Returns `None` for submodules or malformed `.git`
/// files.
fn linked_worktree_main_root(worktree: &std::path::Path) -> Option<PathBuf> {
    let dot_git = std::fs::read_to_string(worktree.join(".git")).ok()?;
    let raw_gitdir = dot_git
        .lines()
        .next()?
        .trim()
        .strip_prefix("gitdir:")?
        .trim();
    if raw_gitdir.is_empty() {
        return None;
    }
    let gitdir_path = std::path::Path::new(raw_gitdir);
    let gitdir = if gitdir_path.is_absolute() {
        gitdir_path.to_path_buf()
    } else {
        worktree.join(gitdir_path)
    };
    let raw_commondir = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let raw_commondir = raw_commondir.lines().next()?.trim();
    if raw_commondir.is_empty() {
        return None;
    }
    let commondir_path = std::path::Path::new(raw_commondir);
    let commondir = if commondir_path.is_absolute() {
        commondir_path.to_path_buf()
    } else {
        gitdir.join(commondir_path)
    };
    let common_git_dir = commondir.canonicalize().ok()?;
    if common_git_dir.file_name() != Some(std::ffi::OsStr::new(".git")) {
        return None;
    }
    common_git_dir.parent().map(std::path::Path::to_path_buf)
}

/// The choice `gate answer`'s `--option` / `--text` group names. The group
/// requires exactly one, so the last arm only guards a parser change.
fn answer_choice(
    option: Option<String>,
    text: Option<String>,
) -> Result<devflow_core::question::QuestionChoice, CliError> {
    use devflow_core::question::QuestionChoice;
    match (option, text) {
        (Some(option_id), None) => Ok(QuestionChoice::Option { option_id }),
        (None, Some(text)) => Ok(QuestionChoice::Text { text }),
        _ => Err(CliError::Message(
            "`gate answer` takes exactly one of `--option <id>` or `--text <answer>`".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_label_renders_an_empty_commit_as_unknown() {
        assert_eq!(
            version_label("4.0.0", "", "false"),
            "4.0.0 (unknown, clean)"
        );
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let dirty = version_label("4.0.0", commit, "true");
        assert_eq!(dirty, format!("4.0.0 ({commit}, dirty)"));
        assert!(dirty.ends_with(", dirty)"));
    }

    /// D-10: `gate answer` takes exactly one of `--option` and `--text`; an
    /// empty text is an answer.
    #[test]
    fn gate_answer_requires_exactly_one_of_option_and_text() {
        let parse = |extra: &[&'static str]| {
            let mut args = vec!["devflow", "gate", "answer", "1", "--gate-id", "g"];
            args.extend_from_slice(extra);
            Cli::try_parse_from(args).map(|_| ())
        };
        assert_eq!(
            parse(&[]).expect_err("neither is refused").kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        assert_eq!(
            parse(&["--option", "a", "--text", "b"])
                .expect_err("both are refused")
                .kind(),
            clap::error::ErrorKind::ArgumentConflict
        );
        assert!(parse(&["--option", "a"]).is_ok(), "an option alone parses");
        assert!(parse(&["--text", ""]).is_ok(), "an empty text alone parses");
    }

    /// Pitfall 8: the list and the override both parse under `ledger`; the
    /// override takes exactly one of `--option` and `--text`, and a bare
    /// `devflow ledger` names the missing phase.
    #[test]
    fn ledger_and_ledger_override_both_parse() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        match parse(&["devflow", "ledger", "54"]) {
            Ok(Command::Ledger {
                action: None,
                phase: Some(phase),
                ..
            }) => assert_eq!(phase, PhaseId::new(54)),
            other => panic!("`devflow ledger 54` parsed as {other:?}"),
        }
        let override_args = [
            "devflow",
            "ledger",
            "override",
            "54",
            "--question-id",
            "q1",
            "--option",
            "b",
        ];
        match parse(&override_args) {
            Ok(Command::Ledger {
                action:
                    Some(LedgerCmd::Override {
                        phase,
                        question_id,
                        option,
                        text: None,
                        ..
                    }),
                ..
            }) => {
                assert_eq!(phase, PhaseId::new(54));
                assert_eq!(question_id, "q1");
                assert_eq!(option.as_deref(), Some("b"));
            }
            other => panic!("`devflow ledger override` parsed as {other:?}"),
        }
        let base = ["devflow", "ledger", "override", "54", "--question-id", "q1"];
        assert_eq!(
            parse(&base).expect_err("no choice is refused").kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        let both = [&base[..], &["--option", "b", "--text", "x"]].concat();
        assert_eq!(
            parse(&both).expect_err("both choices are refused").kind(),
            clap::error::ErrorKind::ArgumentConflict
        );
        let bare = parse(&["devflow", "ledger"]).expect_err("a bare `devflow ledger` parsed");
        assert_eq!(bare.kind(), clap::error::ErrorKind::MissingRequiredArgument);
        assert!(bare.to_string().contains("<PHASE>"), "{bare}");
    }

    #[test]
    fn project_root_walks_up_to_nearest_devflow_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let nested = root.join(".worktrees/phase-16/deep");
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::create_dir_all(&nested).unwrap();

        assert_eq!(project_root(nested).unwrap(), root.canonicalize().unwrap());

        let idle = dir.path().join("idle/nested");
        std::fs::create_dir_all(&idle).unwrap();
        assert_eq!(
            project_root(idle.clone()).unwrap(),
            idle.canonicalize().unwrap()
        );

        let missing = dir.path().join("missing");
        let error = project_root(missing).unwrap_err().to_string();
        assert!(error.contains("project path does not exist"));
    }

    #[test]
    fn project_root_stops_at_nested_git_repo_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        std::fs::create_dir_all(outer.join(".devflow")).unwrap();
        std::fs::create_dir_all(outer.join(".git")).unwrap();

        let inner = outer.join("scratch/fresh");
        let inner_sub = inner.join("src");
        std::fs::create_dir_all(inner.join(".git")).unwrap();
        std::fs::create_dir_all(&inner_sub).unwrap();

        let inner_canon = inner.canonicalize().unwrap();
        assert_eq!(project_root(inner.clone()).unwrap(), inner_canon);
        assert_eq!(project_root(inner_sub).unwrap(), inner_canon);

        // Control: a plain subdirectory with no `.git` still walks up to `outer`.
        let plain = outer.join("scratch/plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(project_root(plain).unwrap(), outer.canonicalize().unwrap());
    }

    #[test]
    fn project_root_follows_own_linked_worktree_and_stops_at_foreign_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        std::fs::create_dir_all(outer.join(".devflow")).unwrap();
        std::fs::create_dir_all(outer.join(".git/worktrees/phase-1")).unwrap();
        std::fs::write(outer.join(".git/worktrees/phase-1/commondir"), "../..\n").unwrap();

        let own_wt = outer.join(".worktrees/phase-1");
        let own_wt_deep = own_wt.join("deep");
        std::fs::create_dir_all(&own_wt_deep).unwrap();
        std::fs::write(
            own_wt.join(".git"),
            format!(
                "gitdir: {}\n",
                outer.join(".git/worktrees/phase-1").display()
            ),
        )
        .unwrap();

        assert_eq!(
            project_root(own_wt_deep).unwrap(),
            outer.canonicalize().unwrap()
        );

        // Negative control: a linked worktree of another repo (no `.devflow/`)
        // nested inside `outer` must not resolve to `outer`.
        let foreign = dir.path().join("foreign");
        std::fs::create_dir_all(foreign.join(".git/worktrees/wt")).unwrap();
        std::fs::write(foreign.join(".git/worktrees/wt/commondir"), "../..\n").unwrap();

        let foreign_wt = outer.join("scratch/foreign-wt");
        std::fs::create_dir_all(&foreign_wt).unwrap();
        std::fs::write(
            foreign_wt.join(".git"),
            format!("gitdir: {}\n", foreign.join(".git/worktrees/wt").display()),
        )
        .unwrap();

        assert_eq!(
            project_root(foreign_wt.clone()).unwrap(),
            foreign_wt.canonicalize().unwrap()
        );

        // Negative control: a submodule (`.git` file without `commondir`) nested
        // inside `outer` must not resolve to `outer`.
        let submodule = outer.join("vendor/sub");
        std::fs::create_dir_all(&submodule).unwrap();
        std::fs::create_dir_all(outer.join(".git/modules/sub")).unwrap();
        std::fs::write(
            submodule.join(".git"),
            format!("gitdir: {}\n", outer.join(".git/modules/sub").display()),
        )
        .unwrap();

        assert_eq!(
            project_root(submodule.clone()).unwrap(),
            submodule.canonicalize().unwrap()
        );
    }

    /// The `fallback_agent` a `devflow start` command line parses to.
    fn start_fallback(args: &[&str]) -> Result<Option<AgentKind>, clap::Error> {
        let cli = Cli::try_parse_from(args)?;
        let Command::Start { fallback_agent, .. } = cli.command else {
            panic!(
                "`devflow start` parsed to another command: {:?}",
                cli.command
            );
        };
        Ok(fallback_agent)
    }

    #[test]
    fn resume_accepts_a_fallback_agent_flag() {
        let parse = |extra: &[&'static str]| {
            let mut args = vec!["devflow", "resume", "--phase", "51"];
            args.extend_from_slice(extra);
            let cli = Cli::try_parse_from(args)?;
            let Command::Resume { fallback_agent, .. } = cli.command else {
                panic!(
                    "`devflow resume` parsed to another command: {:?}",
                    cli.command
                );
            };
            Ok::<_, clap::Error>(fallback_agent)
        };
        assert_eq!(
            parse(&["--fallback-agent", "antigravity"]).expect("a known agent parses"),
            Some(AgentKind::Antigravity)
        );
        assert!(
            parse(&["--fallback-agent", ""]).is_err(),
            "an empty fallback is a parse error"
        );
        assert_eq!(
            parse(&[]).expect("the flag is optional"),
            None,
            "omitting the flag re-arms nothing"
        );
    }

    #[test]
    fn start_accepts_a_fallback_agent_flag() {
        let base = [
            "devflow",
            "start",
            "--phase",
            "51",
            "--agent",
            "claude",
            "--mode",
            "supervise",
        ];
        let with = |extra: &[&'static str]| {
            let mut args = base.to_vec();
            args.extend_from_slice(extra);
            start_fallback(&args)
        };
        assert_eq!(
            with(&["--fallback-agent", "codex"]).expect("a known agent parses"),
            Some(AgentKind::Codex)
        );
        assert!(
            with(&["--fallback-agent", ""]).is_err(),
            "an empty fallback is a parse error"
        );
        assert!(
            with(&["--fallback-agent", "nosuch"]).is_err(),
            "an unknown fallback is a parse error"
        );
        assert_eq!(
            with(&[]).expect("the flag is optional"),
            None,
            "omitting the flag leaves no fallback"
        );
    }
}
