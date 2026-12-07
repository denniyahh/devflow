//! Continual Jev calibration (#386): the window of the operator's recent
//! labels on questions Jev scored with the configured model (D-13, D-14,
//! D-15), and the threshold proposals the Phase 54 rule makes from it,
//! appended to `.devflow/calibration.jsonl` (D-16).
//!
//! A proposal is never a change: nothing here puts a proposed threshold in
//! force. The operator's three outcomes (OQ1, 2026-12-03) fix what the
//! rule's result means: under [`TRIGGER_LABELS`] labels no proposal, a
//! qualifying pair is proposed, and with none qualifying escalate-all is
//! proposed.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auto_answer::{self, AutoAnswerConfig, JevScores, ThresholdSource};
use crate::corpus::{self, EventLabel, ScoredEntry, ThresholdChoice};
use crate::phase_id::PhaseId;
use crate::{events, liveness, workflow};

/// The labels a proposal is computed on: the newest 200 (D-15). The rule
/// needs [`crate::corpus::MIN_ANSWERED`] answered questions per threshold,
/// and 200 keeps a window recent while leaving room for both thresholds.
pub const WINDOW_LABELS: usize = 200;

/// The new labels for the model that make a proposal due (D-15). Equal to
/// [`crate::corpus::MIN_ANSWERED`], the fewest the rule can decide on;
/// RESEARCH counted 8 labels on this project on 2026-12-03, too few to move
/// #386's numbers.
pub const TRIGGER_LABELS: usize = 20;

/// The proposal history's file name under `.devflow/`.
pub const CALIBRATION_FILE: &str = "calibration.jsonl";

/// The calibration lock's file name under `.devflow/`.
const CALIBRATION_LOCK_FILE: &str = ".calibration.lock";

/// The proposal history: `.devflow/calibration.jsonl`.
pub fn calibration_path(project_root: &Path) -> PathBuf {
    workflow::devflow_dir(project_root).join(CALIBRATION_FILE)
}

/// The calibration lock's file: `.devflow/.calibration.lock`. A sidecar that
/// is never replaced or removed, because a `flock` belongs to an inode, as
/// the state write lock in `workflow.rs` explains.
pub fn calibration_lock_path(project_root: &Path) -> PathBuf {
    workflow::devflow_dir(project_root).join(CALIBRATION_LOCK_FILE)
}

/// Take the calibration lock, an exclusive `flock` on
/// `.devflow/.calibration.lock`, run `f` while it is held, and release it.
/// Every read-check-append of `.devflow/calibration.jsonl` runs inside it
/// (proposals here, approvals in Plan 10), so two writers cannot both pass a
/// check the other's line would fail. A `flock` belongs to an open file
/// description, so two threads that each open the file exclude each other.
pub fn with_calibration_lock<T>(project_root: &Path, f: impl FnOnce() -> T) -> std::io::Result<T> {
    workflow::ensure_devflow_dir(&workflow::devflow_dir(project_root))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(calibration_lock_path(project_root))?;
    // `flock` returns EINTR when a signal handler without SA_RESTART runs.
    loop {
        match file.lock() {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let result = f();
    // Closing the file is the release.
    drop(file);
    Ok(result)
}

/// How long a proposal write waits for a busy calibration lock before it
/// gives up; the next label retries it (WR-02). It stays above the 2 s the
/// overlapping-writer tests hold the lock, so their second writer still gets
/// it, and bounds how long another process holding the lock can stall the
/// ask server.
const CALIBRATION_LOCK_WAIT: Duration = Duration::from_secs(5);
/// How often a waiting proposal write tries the calibration lock again.
const CALIBRATION_LOCK_POLL: Duration = Duration::from_millis(50);

/// The lock paths of [`try_with_calibration_lock`] calls that found the lock
/// busy and are about to wait for it. Tests read it to act while a writer is
/// known to be waiting, so a change lands during the wait, not after a sleep.
#[cfg(test)]
static CALIBRATION_LOCK_WAITERS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// [`with_calibration_lock`] that waits at most `wait` for the lock, trying
/// it every [`CALIBRATION_LOCK_POLL`]. `Ok(None)` when it stayed busy, so `f`
/// did not run. Proposal writes use it; `devflow calibration approve`, the
/// operator's verb, keeps the blocking wait.
fn try_with_calibration_lock<T>(
    project_root: &Path,
    wait: Duration,
    f: impl FnOnce() -> T,
) -> std::io::Result<Option<T>> {
    workflow::ensure_devflow_dir(&workflow::devflow_dir(project_root))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(calibration_lock_path(project_root))?;
    let started = Instant::now();
    #[cfg(test)]
    let mut recorded_wait = false;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if started.elapsed() < wait => {
                #[cfg(test)]
                if !recorded_wait {
                    recorded_wait = true;
                    CALIBRATION_LOCK_WAITERS
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(calibration_lock_path(project_root));
                }
                std::thread::sleep(CALIBRATION_LOCK_POLL);
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error))
                if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    let result = f();
    // Closing the file is the release.
    drop(file);
    Ok(Some(result))
}

/// The operator's labels the rule runs on (D-13, D-14, D-15).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Window {
    /// The model whose scores the labels carry: the configured one.
    pub model: String,
    /// Every label for the model, before the window keeps the newest.
    pub labels_total: usize,
    /// The newest [`WINDOW_LABELS`] labels, oldest first.
    pub labels: Vec<ScoredEntry>,
    /// `"{ts}:{question_id}"` of the newest label, if any: what a proposal
    /// records so a second writer of the same window is refused.
    pub last_label: Option<String>,
    /// The calibration epoch the labels belong to: [`current_epoch`] of the
    /// model when the window was read.
    pub epoch: Option<String>,
}

/// Jev's scores in a `question_asked` event's auto-answer object, when they
/// are complete and came from `model`.
fn jev_scores(question: &Value, model: &str) -> Option<JevScores> {
    let object = events::auto_answer_object(question)?;
    let scored_by = object.get("model")?.as_str()?;
    if scored_by != model {
        return None;
    }
    Some(JevScores {
        accept: object.get("pre_check")?.as_f64()?,
        top_option: object.get("top_option")?.as_str()?.to_string(),
        top_probability: object.get("top_probability")?.as_f64()?,
        model: scored_by.to_string(),
    })
}

/// The model whose complete scores a `question_asked` event carries, when
/// it carries them: the same test [`jev_scores`] applies.
fn scoring_model(question: &Value) -> Option<&str> {
    let object = events::auto_answer_object(question)?;
    let model = object.get("model")?.as_str()?;
    jev_scores(question, model).map(|_| model)
}

/// The start of `model`'s calibration epoch in the sorted `log`: the
/// position and `"{ts}:{question_id}"` of the last `question_asked` another
/// model scored; `None` when no other model ever scored a question.
fn epoch_boundary(log: &[Value], model: &str) -> Option<(usize, String)> {
    log.iter().enumerate().rev().find_map(|(position, event)| {
        if event.get("event").and_then(Value::as_str) != Some(events::QUESTION_ASKED) {
            return None;
        }
        if scoring_model(event)? == model {
            return None;
        }
        let qid = event.get("question_id")?.as_str()?;
        let ts = event.get("ts").and_then(Value::as_u64).unwrap_or(0);
        Some((position, format!("{ts}:{qid}")))
    })
}

/// The sorted event log for calibration, read strictly: any non-blank line
/// that is not a JSON object is an `InvalidData` error naming how many,
/// never read as if the line were absent (D-13, D-15, DR-5). A torn line
/// may be the model change that starts an epoch (A→B→A would revive an
/// earlier approval) or a label, so the calibration is unknown. A final
/// line another process has not finished appending counts as unreadable
/// at that moment, so a question asked then goes to the operator: the
/// fail-safe direction, and the next read sees the whole line. A final
/// line with no newline is not skipped, since a crash-torn last line has
/// none either.
fn read_log(project_root: &Path) -> std::io::Result<Vec<Value>> {
    let (log, unreadable) = corpus::read_events_strict(project_root)?;
    if !unreadable.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "{} unreadable line(s) in .devflow/events.jsonl ({})",
                unreadable.len(),
                named_lines(&unreadable)
            ),
        ));
    }
    Ok(log)
}

/// How many unreadable line numbers an error names before it elides the rest.
const NAMED_LINES_MAX: usize = 5;

/// `line N` or `lines N, M, …` for the operator to repair: the first
/// [`NAMED_LINES_MAX`] numbers, then `…` when there are more.
fn named_lines(numbers: &[usize]) -> String {
    let shown: Vec<String> = numbers
        .iter()
        .take(NAMED_LINES_MAX)
        .map(ToString::to_string)
        .collect();
    let more = if numbers.len() > NAMED_LINES_MAX {
        ", …"
    } else {
        ""
    };
    let noun = if numbers.len() == 1 { "line" } else { "lines" };
    format!("{noun} {}{more}", shown.join(", "))
}

/// `model`'s calibration epoch (R1-C2): the `"{ts}:{question_id}"` of the
/// last question in `.devflow/events.jsonl` that Jev scored under another
/// model, after which the epoch begins; `None` when no other model ever
/// scored a question. A model change is observed from the first question
/// the new model scores: devflow.toml keeps no history of earlier values,
/// so switching to B and back before B scores anything changes no epoch.
/// The log is read strictly ([`read_log`]): a missing log has no boundary,
/// any other read error is returned, never read as an empty log (R2-C1),
/// and an unreadable line is an error, since it may be the model change
/// that starts the epoch (DR-5).
pub fn current_epoch(project_root: &Path, model: &str) -> std::io::Result<Option<String>> {
    let log = read_log(project_root)?;
    Ok(epoch_boundary(&log, model).map(|(_, key)| key))
}

/// A question's events as the window pairs them: its last `question_asked`
/// scored by the model, its first answer or close, its last operator
/// override, with each event's position in the sorted log.
#[derive(Default)]
struct QuestionEvents<'a> {
    asked: Option<(&'a Value, JevScores)>,
    resolution: Option<(usize, &'a Value)>,
    operator_override: Option<(usize, &'a Value)>,
}

/// The project's window for `config.model`: for each question id, the last
/// `question_asked` the model scored, labelled by the operator's first
/// answer or last override (Phase 54 D-18, as the corpus miner pairs them).
/// Rule, auto, agent and unknown answers, closed questions, unscored
/// questions, other models' scores and `exclude_label_phases` give no label.
/// Labels are ordered by the labelling event's place in the log (the
/// override's for an overridden question), ties in log order. Only questions
/// asked in the model's current epoch ([`current_epoch`]) count, so neither
/// the labels nor `labels_total` carry an earlier epoch's (R1-C2). An
/// unreadable line is an error ([`read_log`]): it may be a label or the
/// model change that starts the epoch, so the window is unknown (DR-5).
pub fn window(project_root: &Path, config: &AutoAnswerConfig) -> std::io::Result<Window> {
    let log = read_log(project_root)?;
    let boundary = epoch_boundary(&log, &config.model);
    let mut questions: HashMap<&str, QuestionEvents> = HashMap::new();
    for (position, event) in log.iter().enumerate() {
        let Some(qid) = event.get("question_id").and_then(Value::as_str) else {
            continue;
        };
        match event.get("event").and_then(Value::as_str) {
            Some(events::QUESTION_ASKED)
                if boundary
                    .as_ref()
                    .is_some_and(|(start, _)| position <= *start) => {}
            Some(events::QUESTION_ASKED) => {
                if let Some(scores) = jev_scores(event, &config.model) {
                    questions.entry(qid).or_default().asked = Some((event, scores));
                }
            }
            Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED) => {
                let resolution = &mut questions.entry(qid).or_default().resolution;
                resolution.get_or_insert((position, event));
            }
            Some(events::QUESTION_OVERRIDDEN)
                if corpus::is_operator(event.get("overridden_by")) =>
            {
                questions.entry(qid).or_default().operator_override = Some((position, event));
            }
            _ => {}
        }
    }
    let mut labelled: Vec<(usize, String, ScoredEntry)> = questions
        .into_iter()
        .filter_map(|(qid, events)| label(qid, &events, config))
        .collect();
    labelled.sort_by_key(|(position, _, _)| *position);
    let labels_total = labelled.len();
    let last_label = labelled.last().map(|(_, last, _)| last.clone());
    let labels = labelled
        .into_iter()
        .skip(labels_total.saturating_sub(WINDOW_LABELS))
        .map(|(_, _, entry)| entry)
        .collect();
    Ok(Window {
        model: config.model.clone(),
        labels_total,
        labels,
        last_label,
        epoch: boundary.map(|(_, key)| key),
    })
}

/// One question's label: the labelling event's log position, its
/// `"{ts}:{question_id}"`, and the scored entry; `None` when it is no label.
fn label(
    qid: &str,
    events: &QuestionEvents,
    config: &AutoAnswerConfig,
) -> Option<(usize, String, ScoredEntry)> {
    let (question, scores) = events.asked.as_ref()?;
    let phase = PhaseId::from_json(question.get("phase"));
    if phase.is_some_and(|phase| config.exclude_label_phases.contains(&phase)) {
        return None;
    }
    let answer = events.resolution.filter(|(_, resolution)| {
        resolution.get("event").and_then(Value::as_str) == Some(events::QUESTION_ANSWERED)
    });
    let overridden = events.operator_override;
    let EventLabel::Operator(answer_value) =
        corpus::event_label(answer.map(|(_, a)| a), overridden.map(|(_, o)| o))
    else {
        return None;
    };
    let (position, labelling) = overridden.or(answer)?;
    let entry = corpus::precedent_answer(answer_value)
        .and_then(|answer| corpus::event_entry(question, qid, "", answer))?;
    let ts = labelling.get("ts").and_then(Value::as_u64).unwrap_or(0);
    let scored = ScoredEntry::scored(&entry, Vec::new(), scores, None);
    Some((position, format!("{ts}:{qid}"), scored))
}

/// The thresholds in force when a proposal is made: what Plan 12's
/// guardrails count from, with the `devflow.toml` keys that pin them.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct InForce {
    /// The option threshold.
    pub threshold: Option<f64>,
    /// The pre-check threshold.
    pub pre_check_threshold: Option<f64>,
    /// The `devflow.toml` option threshold in force, if the key is set.
    pub explicit_threshold: Option<f64>,
    /// The `devflow.toml` pre-check threshold in force, if the key is set.
    pub explicit_pre_check_threshold: Option<f64>,
}

impl InForce {
    /// The configuration's two thresholds, and as explicit each one whose
    /// source is [`ThresholdSource::Explicit`], so a proposal is measured
    /// with the `devflow.toml` keys pinned (R2-C3).
    pub fn of(config: &AutoAnswerConfig) -> InForce {
        let explicit = |source: &ThresholdSource, value: Option<f64>| {
            (*source == ThresholdSource::Explicit)
                .then_some(value)
                .flatten()
        };
        InForce {
            threshold: config.threshold,
            pre_check_threshold: config.pre_check_threshold,
            explicit_threshold: explicit(&config.threshold_source, config.threshold),
            explicit_pre_check_threshold: explicit(
                &config.pre_check_source,
                config.pre_check_threshold,
            ),
        }
    }
}

/// What a proposal proposes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ProposedThresholds {
    /// Both thresholds (OQ1 outcome b).
    Thresholds {
        /// The pre-check threshold.
        pre_check: f64,
        /// The option threshold.
        option: f64,
    },
    /// Escalate every question (OQ1 outcome c).
    EscalateAll,
}

/// A proposal's outcome, as recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProposalOutcome {
    /// Both thresholds qualify; they are proposed.
    Thresholds,
    /// The window has enough labels and no pair qualifies.
    EscalateAll,
}

/// What the rule chose for one threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RuleChoiceKind {
    /// A threshold qualified.
    Chosen,
    /// No observed score qualified.
    NoneQualifies,
    /// Not computed, because the pre-check found no threshold.
    NotComputed,
}

/// The rule's own choice for one threshold, with its integer counts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RuleChoice {
    /// What the rule found.
    pub choice: RuleChoiceKind,
    /// The chosen threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// Labels whose score reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<usize>,
    /// Of those, the labels that agree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreeing: Option<usize>,
}

impl From<ThresholdChoice> for RuleChoice {
    fn from(choice: ThresholdChoice) -> Self {
        let (kind, counts) = match choice {
            ThresholdChoice::Chosen {
                threshold,
                answered,
                agreeing,
            } => (
                RuleChoiceKind::Chosen,
                Some((threshold, answered, agreeing)),
            ),
            ThresholdChoice::NoneQualifies => (RuleChoiceKind::NoneQualifies, None),
            ThresholdChoice::NotComputed => (RuleChoiceKind::NotComputed, None),
        };
        RuleChoice {
            choice: kind,
            threshold: counts.map(|(threshold, _, _)| threshold),
            answered: counts.map(|(_, answered, _)| answered),
            agreeing: counts.map(|(_, _, agreeing)| agreeing),
        }
    }
}

/// The counts at a proposed threshold (R1-C3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThresholdCounts {
    /// The proposed threshold.
    pub threshold: f64,
    /// Labels whose score reaches it.
    pub answered: usize,
    /// Of those, the labels that agree.
    pub agreeing: usize,
}

impl ThresholdCounts {
    fn of(choice: ThresholdChoice) -> Option<Self> {
        match choice {
            ThresholdChoice::Chosen {
                threshold,
                answered,
                agreeing,
            } => Some(ThresholdCounts {
                threshold,
                answered,
                agreeing,
            }),
            ThresholdChoice::NoneQualifies | ThresholdChoice::NotComputed => None,
        }
    }
}

/// A threshold proposal: one `record: "proposal"` line of
/// `.devflow/calibration.jsonl`. It holds ids, the model, counts and
/// thresholds, never the text of a question (D-16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Proposal {
    /// 16 lowercase hex digits.
    pub proposal_id: String,
    /// Unix seconds when it was made.
    pub ts: u64,
    /// The model whose scores the window carried.
    pub model: String,
    /// Every label for the model when it was made.
    pub labels_total: usize,
    /// The labels the rule ran on.
    pub window_labels: usize,
    /// `"{ts}:{question_id}"` of the window's newest label.
    pub last_label: String,
    /// What it proposes.
    pub outcome: ProposalOutcome,
    /// The proposed pre-check threshold; null for escalate-all.
    pub pre_check_threshold: Option<f64>,
    /// The proposed option threshold; null for escalate-all.
    pub threshold: Option<f64>,
    /// The rule's own pre-check choice.
    pub rule_pre_check: RuleChoice,
    /// The rule's own option choice.
    pub rule_option: RuleChoice,
    /// The counts at the proposed pre-check threshold; null for escalate-all.
    pub proposed_pre_check: Option<ThresholdCounts>,
    /// The counts at the proposed option threshold; null for escalate-all.
    pub proposed_option: Option<ThresholdCounts>,
    /// The guardrails the rule's own values sit below (`pre_check_cap`,
    /// `pre_check_floor`, `option_cap`, `option_floor`, in that order).
    pub bounded_by: Vec<String>,
    /// The option threshold in force when it was made.
    pub in_force_threshold: Option<f64>,
    /// The pre-check threshold in force when it was made.
    pub in_force_pre_check_threshold: Option<f64>,
    /// The `devflow.toml` option threshold it was measured with; null when
    /// the key was not set.
    #[serde(default)]
    pub explicit_threshold: Option<f64>,
    /// The `devflow.toml` pre-check threshold it was measured with; null
    /// when the key was not set.
    #[serde(default)]
    pub explicit_pre_check_threshold: Option<f64>,
    /// The calibration epoch of the window it was made from (see
    /// [`current_epoch`]); null for the model's first epoch.
    #[serde(default)]
    pub epoch: Option<String>,
}

impl Proposal {
    /// What it proposes. A `thresholds` outcome missing a value (never
    /// written, and refused on read) reads as escalate-all, the safe side.
    pub fn proposed(&self) -> ProposedThresholds {
        match (self.outcome, self.pre_check_threshold, self.threshold) {
            (ProposalOutcome::Thresholds, Some(pre_check), Some(option)) => {
                ProposedThresholds::Thresholds { pre_check, option }
            }
            _ => ProposedThresholds::EscalateAll,
        }
    }
}

/// What the rule makes of a window.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "made once per window and consumed at once, never stored in bulk"
)]
pub enum Assessment {
    /// Under [`TRIGGER_LABELS`] labels: no proposal (OQ1 outcome a).
    TooFewLabels {
        /// The window's labels.
        labels: usize,
    },
    /// A proposal (OQ1 outcomes b and c).
    Propose(Proposal),
    /// The rule's option was chosen, but no pair within the move cap and
    /// floors meets the rule: nothing is written. This is the driving
    /// agent's reading of the operator's outcome (b), "propose it, with
    /// move cap and floors" (R2-M1): no pair within the bounds can be
    /// proposed, so none is, and the rule's escalate-all (outcome c) is not
    /// manufactured from a window whose rule pair qualifies below the
    /// bounds. It carries the lowest allowed pair, the counts there and
    /// which key fails the rule (R1-C3).
    Held {
        /// The lowest allowed pre-check threshold.
        pre_check: f64,
        /// The lowest allowed option threshold at it.
        option: f64,
        /// Labels whose accept reaches `pre_check`.
        pre_check_answered: usize,
        /// Of those, the labels answered with an option.
        pre_check_agreeing: usize,
        /// Of those, the labels whose top probability reaches `option`.
        option_answered: usize,
        /// Of those, the labels answered with Jev's pick.
        option_agreeing: usize,
        /// Whether the pre-check counts meet the rule.
        pre_check_meets_rule: bool,
        /// Whether the option counts meet the rule.
        option_meets_rule: bool,
    },
}

/// How far one proposal may loosen a threshold below its reference (D-16).
/// One capped step may try a looser value than the one in force, and
/// tightening is not capped, because it sends more questions to the
/// operator.
pub const MAX_LOOSENING_STEP: f64 = 0.05;

/// The lowest option threshold a proposal may reach (D-16). The default
/// 0.92 is the value the Phase 54 measurement chose by this same rule
/// (54-BAKEOFF.md), so no sequence of approved proposals may drift far
/// below it.
pub const OPTION_THRESHOLD_FLOOR: f64 = 0.90;

/// The lowest pre-check threshold a proposal may reach (D-16), for the
/// reason [`OPTION_THRESHOLD_FLOOR`] gives, from the measured 0.37.
pub const PRE_CHECK_THRESHOLD_FLOOR: f64 = 0.30;

/// One key's guardrails: the move cap below its reference and its floor,
/// or the `devflow.toml` value that pins it.
#[derive(Debug, Clone, Copy)]
struct KeyBound {
    /// `pre_check` or `option`, as `bounded_by` names it.
    name: &'static str,
    /// The explicit value: the key's only candidate, with no cap or floor.
    explicit: Option<f64>,
    cap: Option<f64>,
    floor: f64,
}

impl KeyBound {
    /// Where the key's allowed region starts: the explicit value, else
    /// `max(cap, floor)` (R3-M1).
    fn lo(self) -> f64 {
        self.explicit
            .unwrap_or_else(|| self.cap.map_or(self.floor, |cap| cap.max(self.floor)))
    }

    /// Push the guardrails the rule's own value sits below: the cap, then
    /// the floor under `max(rule, cap)`. A value exactly at a bound is not
    /// bounded.
    fn bounding(self, rule: Option<f64>, bounded_by: &mut Vec<String>) {
        let (Some(rule), None) = (rule, self.explicit) else {
            return;
        };
        if self.cap.is_some_and(|cap| rule < cap) {
            bounded_by.push(format!("{}_cap", self.name));
        }
        if self.cap.map_or(rule, |cap| rule.max(cap)) < self.floor {
            bounded_by.push(format!("{}_floor", self.name));
        }
    }

    /// The key's candidates over `points`: the bound itself, only when the
    /// rule over the same points chooses a value below it, then every
    /// observed score at or above the bound, ascending. No candidate lies
    /// in a score range the points hold no evidence for.
    fn candidates(self, points: &[(f64, bool)]) -> Vec<f64> {
        if let Some(explicit) = self.explicit {
            return vec![explicit];
        }
        let lo = self.lo();
        let mut candidates = Vec::new();
        if corpus::threshold_rule(points)
            .threshold()
            .is_some_and(|rule| rule < lo)
        {
            candidates.push(lo);
        }
        candidates.extend(
            corpus::threshold_candidates(points)
                .into_iter()
                .filter(|score| *score >= lo),
        );
        candidates.dedup();
        candidates
    }
}

/// Round `value` up to 4 decimals, absorbing the binary error of a
/// subtraction: 0.97 - 0.05 is 0.9199999999999999 in f64, and the cap must
/// be 0.92. The `1e-6` slack sits far below the 4-decimal step and far
/// above the error, so an exact 4-decimal value is never pushed up a step.
fn ceil4(value: f64) -> f64 {
    ((value * 10000.0) - 1e-6).ceil() / 10000.0
}

/// A threshold key, as the cap counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CapKey {
    /// The pre-check threshold.
    PreCheck,
    /// The option threshold.
    Option,
}

impl CapKey {
    /// The key's value in force, its explicit value and its code default.
    fn values(self, in_force: &InForce) -> (Option<f64>, Option<f64>, Option<f64>) {
        match self {
            CapKey::PreCheck => (
                in_force.pre_check_threshold,
                in_force.explicit_pre_check_threshold,
                auto_answer::DEFAULT_PRE_CHECK_THRESHOLD,
            ),
            CapKey::Option => (
                in_force.threshold,
                in_force.explicit_threshold,
                auto_answer::DEFAULT_THRESHOLD,
            ),
        }
    }
}

/// The move cap of `key`: one [`MAX_LOOSENING_STEP`] below its reference,
/// rounded up to 4 decimals; values above it are not bounded. `None` for a
/// key explicit in `in_force` (its value is pinned) or with no reference.
/// The reference is the value in force; with none, the code default only
/// when `model` is [`auto_answer::DEFAULT_MODEL`], because the defaults
/// were measured for that one model (54-BAKEOFF.md) and another model's
/// keys stay unset until a calibration is approved (R2-C4). The cap's one
/// home: [`assess`] and [`exceeds_cap`] both count it here (R3-C2).
pub(crate) fn cap_of(key: CapKey, in_force: &InForce, model: &str) -> Option<f64> {
    let (in_force_value, explicit, default) = key.values(in_force);
    if explicit.is_some() {
        return None;
    }
    let reference = in_force_value.or(default.filter(|_| model == auto_answer::DEFAULT_MODEL))?;
    Some(ceil4(reference - MAX_LOOSENING_STEP))
}

/// The guardrails of `key` for a window of `model`.
fn key_bound(key: CapKey, in_force: &InForce, model: &str) -> KeyBound {
    let (name, floor) = match key {
        CapKey::PreCheck => ("pre_check", PRE_CHECK_THRESHOLD_FLOOR),
        CapKey::Option => ("option", OPTION_THRESHOLD_FLOOR),
    };
    KeyBound {
        name,
        explicit: key.values(in_force).1,
        cap: cap_of(key, in_force, model),
        floor,
    }
}

/// A pair and the counts there.
type CountedPair = (f64, f64, corpus::PairCounts);

/// The lowest pair in the allowed region that meets the rule, searched
/// pre-check first, with the option's candidates taken afresh over the
/// entries reaching each pre-check candidate (D-24 order, R3-M1). `Err`
/// carries the lowest allowed pair whose pre-check meets the rule, else the
/// lowest allowed pair, so a held window names only the key that fails
/// (DR-6). Held stays the outcome when no pair qualifies (operator UAT
/// decision, 2026-12-04); only the reported pair depends on this.
fn search(
    labels: &[ScoredEntry],
    pre_check: KeyBound,
    option: KeyBound,
) -> Result<CountedPair, CountedPair> {
    let mut lowest = None;
    for pre in pre_check.candidates(&corpus::pre_check_points(labels)) {
        let options = option.candidates(&corpus::option_points(labels, pre));
        if lowest.is_none() {
            let first = options.first().copied().unwrap_or(option.lo());
            let counts = corpus::counts_at(labels, pre, first);
            if corpus::meets_rule(counts.pre_check_answered, counts.pre_check_agreeing) {
                lowest = Some((pre, first));
            }
        }
        for opt in options {
            let counts = corpus::counts_at(labels, pre, opt);
            if !corpus::meets_rule(counts.pre_check_answered, counts.pre_check_agreeing) {
                break;
            }
            if corpus::meets_rule(counts.option_answered, counts.option_agreeing) {
                return Ok((pre, opt, counts));
            }
        }
    }
    let (pre, opt) = lowest.unwrap_or((pre_check.lo(), option.lo()));
    Err((pre, opt, corpus::counts_at(labels, pre, opt)))
}

/// The counts at a found pair, as a proposal records them.
fn proposed_counts((pre, opt, counts): CountedPair) -> (ThresholdCounts, ThresholdCounts) {
    (
        ThresholdCounts {
            threshold: pre,
            answered: counts.pre_check_answered,
            agreeing: counts.pre_check_agreeing,
        },
        ThresholdCounts {
            threshold: opt,
            answered: counts.option_answered,
            agreeing: counts.option_agreeing,
        },
    )
}

/// The `Held` of the lowest allowed pair.
fn held((pre_check, option, counts): CountedPair) -> Assessment {
    Assessment::Held {
        pre_check,
        option,
        pre_check_answered: counts.pre_check_answered,
        pre_check_agreeing: counts.pre_check_agreeing,
        option_answered: counts.option_answered,
        option_agreeing: counts.option_agreeing,
        pre_check_meets_rule: corpus::meets_rule(
            counts.pre_check_answered,
            counts.pre_check_agreeing,
        ),
        option_meets_rule: corpus::meets_rule(counts.option_answered, counts.option_agreeing),
    }
}

/// Run the Phase 54 rule (`corpus::choose_thresholds`) on the window and
/// bound it (D-13, D-16). A `devflow.toml` key pins its half: its explicit
/// value is its only candidate, with no cap or floor, so the other half is
/// measured on the entries it admits (R2-C3, D-17). First match wins:
/// (1) the rule's pre-check qualifies nowhere → escalate-all; (2) no
/// guardrail binds and no key is pinned → the rule's pair with its counts, or escalate-all when its option qualifies nowhere
/// (the Phase 54 rule unchanged); (3) otherwise the lowest allowed pair
/// that meets the rule, with the counts at that pair; with none,
/// escalate-all when the rule's option qualified nowhere, else [`Held`].
///
/// [`Held`]: Assessment::Held
pub fn assess(window: &Window, in_force: &InForce) -> Assessment {
    if window.labels.len() < TRIGGER_LABELS {
        return Assessment::TooFewLabels {
            labels: window.labels.len(),
        };
    }
    let chosen = corpus::choose_thresholds(&window.labels);
    let pre_bound = key_bound(CapKey::PreCheck, in_force, &window.model);
    let option_bound = key_bound(CapKey::Option, in_force, &window.model);
    let pinned = pre_bound.explicit.is_some() || option_bound.explicit.is_some();
    let mut bounded_by = Vec::new();
    pre_bound.bounding(chosen.pre_check.threshold(), &mut bounded_by);
    option_bound.bounding(chosen.option.threshold(), &mut bounded_by);
    let pair = if chosen.pre_check.threshold().is_none() {
        None
    } else if bounded_by.is_empty() && !pinned {
        ThresholdCounts::of(chosen.pre_check).zip(ThresholdCounts::of(chosen.option))
    } else {
        match search(&window.labels, pre_bound, option_bound) {
            Ok(found) => Some(proposed_counts(found)),
            Err(lowest) if chosen.option.threshold().is_some() => return held(lowest),
            Err(_) => None,
        }
    };
    Assessment::Propose(build_proposal(window, in_force, &chosen, pair, bounded_by))
}

/// The proposal of `pair` (escalate-all when `None`).
fn build_proposal(
    window: &Window,
    in_force: &InForce,
    chosen: &corpus::ChosenThresholds,
    pair: Option<(ThresholdCounts, ThresholdCounts)>,
    bounded_by: Vec<String>,
) -> Proposal {
    let outcome = if pair.is_some() {
        ProposalOutcome::Thresholds
    } else {
        ProposalOutcome::EscalateAll
    };
    Proposal {
        proposal_id: liveness::new_launch_id(),
        ts: events::unix_now(),
        model: window.model.clone(),
        labels_total: window.labels_total,
        window_labels: window.labels.len(),
        last_label: window.last_label.clone().unwrap_or_default(),
        outcome,
        pre_check_threshold: pair.map(|(pre, _)| pre.threshold),
        threshold: pair.map(|(_, opt)| opt.threshold),
        rule_pre_check: chosen.pre_check.into(),
        rule_option: chosen.option.into(),
        proposed_pre_check: pair.map(|(pre, _)| pre),
        proposed_option: pair.map(|(_, opt)| opt),
        bounded_by,
        in_force_threshold: in_force.threshold,
        in_force_pre_check_threshold: in_force.pre_check_threshold,
        explicit_threshold: in_force.explicit_threshold,
        explicit_pre_check_threshold: in_force.explicit_pre_check_threshold,
        epoch: window.epoch.clone(),
    }
}

/// The first key (`pre-check`, then `option`) of a thresholds proposal
/// that sits below the cap counted from `in_force` by [`cap_of`], the rule
/// [`assess`] uses; an escalate-all proposal loosens nothing and never
/// exceeds a cap. A proposal is prepared before the calibration lock is
/// taken and an approval can land in between, so Plans 09 and 10 call this
/// under the lock against the thresholds in force at that moment (R3-C2).
/// It checks the move cap only; the floors stay with config (Plan 09).
pub fn exceeds_cap(proposal: &Proposal, in_force: &InForce) -> Option<&'static str> {
    let ProposedThresholds::Thresholds { pre_check, option } = proposal.proposed() else {
        return None;
    };
    let below =
        |key, value: f64| cap_of(key, in_force, &proposal.model).is_some_and(|cap| value < cap);
    if below(CapKey::PreCheck, pre_check) {
        Some("pre-check")
    } else if below(CapKey::Option, option) {
        Some("option")
    } else {
        None
    }
}

/// The first key (`pre-check`, then `option`) of a thresholds proposal that
/// is not explicit in `in_force` and whose value is not finite or lies
/// outside [floor, 1] ([`PRE_CHECK_THRESHOLD_FLOOR`],
/// [`OPTION_THRESHOLD_FLOOR`]); `None` for an escalate-all proposal. The one
/// home of the floor check: config ignores an approved proposal it names,
/// and `devflow calibration approve` refuses one (DR-9).
pub fn outside_floors(proposal: &Proposal, in_force: &InForce) -> Option<&'static str> {
    let ProposedThresholds::Thresholds { pre_check, option } = proposal.proposed() else {
        return None;
    };
    let outside = |explicit: Option<f64>, value: f64, floor: f64| {
        explicit.is_none() && !(value.is_finite() && (floor..=1.0).contains(&value))
    };
    if outside(
        in_force.explicit_pre_check_threshold,
        pre_check,
        PRE_CHECK_THRESHOLD_FLOOR,
    ) {
        Some("pre-check")
    } else if outside(in_force.explicit_threshold, option, OPTION_THRESHOLD_FLOOR) {
        Some("option")
    } else {
        None
    }
}

/// [`assess`] narrowed to the proposal.
pub fn propose(window: &Window, in_force: &InForce) -> Option<Proposal> {
    match assess(window, in_force) {
        Assessment::Propose(proposal) => Some(proposal),
        Assessment::TooFewLabels { .. } | Assessment::Held { .. } => None,
    }
}

/// An operator's approval of one proposal: one `record: "approval"` line
/// (written by Plan 10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Approval {
    /// The approved proposal's id.
    pub proposal_id: String,
    /// Unix seconds when it was approved.
    pub ts: u64,
    /// Who approved it.
    pub approved_by: String,
}

/// `.devflow/calibration.jsonl` as read.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CalibrationHistory {
    /// Proposals, in file order.
    pub proposals: Vec<Proposal>,
    /// Approvals, in file order.
    pub approvals: Vec<Approval>,
    /// Lines that were not a readable record.
    pub unreadable_lines: usize,
}

impl CalibrationHistory {
    /// `<n> unreadable line(s) in .devflow/calibration.jsonl` when any line
    /// was not a readable record, else `None`. A dropped line may be the
    /// approval in force, so which calibration was approved is unknown and
    /// the history cannot be trusted as read (WR-01, R2-C5).
    pub fn damage(&self) -> Option<String> {
        (self.unreadable_lines > 0).then(|| {
            format!(
                "{} unreadable line(s) in .devflow/calibration.jsonl",
                self.unreadable_lines
            )
        })
    }
}

const SCHEMA_VERSION: u64 = 1;
const PROPOSAL_RECORD: &str = "proposal";
const APPROVAL_RECORD: &str = "approval";

/// Read the proposal history. A missing file is an empty history, and
/// reading never creates it; any other read error is returned. A line that
/// is not a readable v1 record is counted in `unreadable_lines`.
pub fn read_history(project_root: &Path) -> std::io::Result<CalibrationHistory> {
    let text = match std::fs::read_to_string(calibration_path(project_root)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut history = CalibrationHistory::default();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if !read_record(line, &mut history) {
            history.unreadable_lines += 1;
        }
    }
    Ok(history)
}

/// Whether a proposal read from the file agrees with itself: a valid id,
/// both thresholds for a `thresholds` outcome and neither for
/// `escalate_all` (R1 minor), and a `thresholds` pair equal to every
/// non-null pin it records (R2-C3). The pin comparison is exact: [`assess`]
/// copies the explicit value into the pair, so the line carries the same
/// number twice. An unknown outcome never deserializes.
fn consistent(proposal: &Proposal) -> bool {
    let values = [proposal.pre_check_threshold, proposal.threshold];
    let pins = [
        (
            proposal.pre_check_threshold,
            proposal.explicit_pre_check_threshold,
        ),
        (proposal.threshold, proposal.explicit_threshold),
    ];
    is_proposal_id(&proposal.proposal_id)
        && match proposal.outcome {
            ProposalOutcome::Thresholds => {
                values.iter().all(Option::is_some)
                    && pins
                        .iter()
                        .all(|(value, pin)| pin.is_none_or(|pin| *value == Some(pin)))
            }
            ProposalOutcome::EscalateAll => values.iter().all(Option::is_none),
        }
}

/// Add one line's record to `history`; `false` when it is unreadable.
fn read_record(line: &str, history: &mut CalibrationHistory) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    if !value.is_object() || value.get("v").and_then(Value::as_u64) != Some(SCHEMA_VERSION) {
        return false;
    }
    match value.get("record").and_then(Value::as_str) {
        Some(PROPOSAL_RECORD) => match serde_json::from_value::<Proposal>(value) {
            Ok(proposal) if consistent(&proposal) => history.proposals.push(proposal),
            _ => return false,
        },
        Some(APPROVAL_RECORD) => match serde_json::from_value::<Approval>(value) {
            Ok(approval) if is_proposal_id(&approval.proposal_id) => {
                history.approvals.push(approval);
            }
            _ => return false,
        },
        _ => return false,
    }
    true
}

/// Whether a proposal is due: the window has [`TRIGGER_LABELS`] labels and
/// either no proposal exists for its model in its epoch or
/// [`TRIGGER_LABELS`] labels have come since the latest one (D-15). A total
/// that shrank below the last proposal's (a phase newly excluded) is not due
/// and never underflows (R1-M4); a model change starts a new epoch, whose
/// first proposal is due at its own [`TRIGGER_LABELS`]th label.
pub fn due(window: &Window, history: &CalibrationHistory) -> bool {
    due_for(
        &window.model,
        window.epoch.as_deref(),
        window.labels_total,
        history,
    )
}

fn due_for(
    model: &str,
    epoch: Option<&str>,
    labels_total: usize,
    history: &CalibrationHistory,
) -> bool {
    if labels_total < TRIGGER_LABELS {
        return false;
    }
    latest_proposal(history, model, epoch)
        .is_none_or(|last| labels_total.saturating_sub(last.labels_total) >= TRIGGER_LABELS)
}

/// The last proposal in file order for `model` in `epoch`: the one lookup
/// [`due`] and status share, so they never disagree on which proposal the
/// count runs from (R3-M2).
pub fn latest_proposal<'a>(
    history: &'a CalibrationHistory,
    model: &str,
    epoch: Option<&str>,
) -> Option<&'a Proposal> {
    history
        .proposals
        .iter()
        .rev()
        .find(|proposal| proposal.model == model && proposal.epoch.as_deref() == epoch)
}

/// The model's latest proposal in `epoch`, unless an approval names it: a
/// later proposal supersedes an earlier one, so only one is ever pending.
pub fn pending<'a>(
    history: &'a CalibrationHistory,
    model: &str,
    epoch: Option<&str>,
) -> Option<&'a Proposal> {
    latest_proposal(history, model, epoch).filter(|proposal| {
        !history
            .approvals
            .iter()
            .any(|approval| approval.proposal_id == proposal.proposal_id)
    })
}

/// The proposal named by the latest approval whose proposal is for `model`
/// in `epoch`: an approval from an earlier epoch never comes back (R1-C2).
pub fn approved<'a>(
    history: &'a CalibrationHistory,
    model: &str,
    epoch: Option<&str>,
) -> Option<&'a Proposal> {
    history.approvals.iter().rev().find_map(|approval| {
        history.proposals.iter().find(|proposal| {
            proposal.proposal_id == approval.proposal_id
                && proposal.model == model
                && proposal.epoch.as_deref() == epoch
        })
    })
}

/// Whether `id` has a proposal id's format: 16 lowercase hex digits, the
/// launch id format. An id read from the file is printed into copy-paste
/// approval lines, so every reader checks it first.
pub fn is_proposal_id(id: &str) -> bool {
    liveness::is_launch_id(id)
}

/// The window's proposal, if it has enough labels: no write, no lock.
pub fn prepare_proposal(
    project_root: &Path,
    config: &AutoAnswerConfig,
) -> std::io::Result<Option<Proposal>> {
    let window = window(project_root, config)?;
    Ok(propose(&window, &InForce::of(config)))
}

/// An `InvalidData` error naming the damage when `history` has an unreadable
/// line: a dropped line may be a proposal or the approval in force, so no
/// proposal is written over it (#427).
fn refuse_damage(history: &CalibrationHistory) -> std::io::Result<()> {
    match history.damage() {
        Some(damage) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "the calibration history is damaged ({damage}); nothing was written. Repair or \
                 remove the damaged line(s)"
            ),
        )),
        None => Ok(()),
    }
}

/// Append `proposal` with `append` unless, under the calibration lock, the
/// re-read history shows it is no longer [`due`] or already holds a
/// proposal for its model with the same `last_label` (R1-C5): those return
/// `Ok(false)`. A due proposal measured with other `devflow.toml` pins than
/// those read under the lock, one that now sits past the move cap of the
/// thresholds in force (R3-C2), or thresholds that cannot be resolved again
/// append nothing and return an error naming the reason for the caller to
/// print (D-05, #428). `Ok(true)` when it was appended. A lock still busy after [`CALIBRATION_LOCK_WAIT`]
/// appends nothing and returns an error of kind `WouldBlock` for the caller
/// to print; the next label retries it (WR-02, #425).
/// A re-read history with an unreadable line appends nothing and returns an
/// `InvalidData` error (#427).
pub(crate) fn commit_proposal_with(
    project_root: &Path,
    proposal: &Proposal,
    append: impl FnOnce(&Path, &Proposal) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    let committed = try_with_calibration_lock(project_root, CALIBRATION_LOCK_WAIT, || {
        let history = read_history(project_root)?;
        refuse_damage(&history)?;
        let repeated = history.proposals.iter().any(|existing| {
            existing.model == proposal.model && existing.last_label == proposal.last_label
        });
        let epoch = proposal.epoch.as_deref();
        if repeated || !due_for(&proposal.model, epoch, proposal.labels_total, &history) {
            return Ok(false);
        }
        // A proposal is prepared before this lock: a devflow.toml pin can
        // change, or an approval can move the reference its cap counted
        // from, in between. Resolve the thresholds in force again here and
        // refuse, with an error the caller prints, a proposal measured with
        // other pins or that now loosens past the cap; the next label
        // prepares one against the current values (R3-C2, D-05). A config
        // that cannot be resolved again writes nothing and names the read's
        // own warning (DR-3, #428).
        let (_, now) = in_force_now_explained(project_root, &proposal.model).map_err(|reason| {
            std::io::Error::other(format!(
                "the thresholds in force could not be resolved again under the calibration \
                 lock ({reason}); nothing was written"
            ))
        })?;
        if proposal.explicit_threshold != now.explicit_threshold
            || proposal.explicit_pre_check_threshold != now.explicit_pre_check_threshold
        {
            return Err(std::io::Error::other(
                "the devflow.toml thresholds changed after this proposal was measured; nothing \
                 was written. The next label measures a proposal with the current ones",
            ));
        }
        if let Some(key) = exceeds_cap(proposal, &now) {
            return Err(std::io::Error::other(format!(
                "the proposal would loosen the {key} threshold by more than \
                 {MAX_LOOSENING_STEP} from the value in force now; nothing was written. The \
                 next label measures from it"
            )));
        }
        append(project_root, proposal)?;
        Ok(true)
    })?;
    committed.unwrap_or_else(|| {
        Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!(
                "the calibration lock .devflow/.calibration.lock stayed busy for {} s; the \
                 proposal was not written",
                CALIBRATION_LOCK_WAIT.as_secs()
            ),
        ))
    })
}

/// [`commit_proposal_with`] appending the proposal's line.
pub fn commit_proposal(project_root: &Path, proposal: &Proposal) -> std::io::Result<bool> {
    commit_proposal_with(project_root, proposal, append_proposal_line)
}

/// The proposal's line: `{"v":1,"record":"proposal", ...}`.
fn proposal_line(proposal: &Proposal) -> std::io::Result<String> {
    let mut line = serde_json::json!({"v": SCHEMA_VERSION, "record": PROPOSAL_RECORD});
    let Value::Object(fields) = serde_json::to_value(proposal).map_err(std::io::Error::other)?
    else {
        return Err(std::io::Error::other("a proposal serializes to an object"));
    };
    if let Value::Object(base) = &mut line {
        base.extend(fields);
    }
    Ok(line.to_string())
}

/// Append the proposal's line with one `write_all` on an `O_APPEND` handle,
/// as the event log is appended.
fn append_proposal_line(project_root: &Path, proposal: &Proposal) -> std::io::Result<()> {
    let line = proposal_line(proposal)?;
    workflow::ensure_devflow_dir(&workflow::devflow_dir(project_root))?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(calibration_path(project_root))
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
}

/// Append the operator's approval of `proposal_id` as one
/// `{"v":1,"ts":..,"record":"approval","proposal_id":..,"approved_by":..}`
/// line, with one `write_all` on an `O_APPEND` handle, as proposals are
/// appended. The caller checks the approval under [`with_calibration_lock`]
/// first (Plan 10).
pub fn append_approval(
    project_root: &Path,
    proposal_id: &str,
    approved_by: &str,
) -> std::io::Result<()> {
    let line = serde_json::json!({
        "v": SCHEMA_VERSION,
        "ts": events::unix_now(),
        "record": APPROVAL_RECORD,
        "proposal_id": proposal_id,
        "approved_by": approved_by,
    });
    workflow::ensure_devflow_dir(&workflow::devflow_dir(project_root))?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(calibration_path(project_root))
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
}

/// The thresholds in force for `model` resolved again from `project_root`'s
/// files, as the checks under the calibration lock need them (R3-C2). The
/// caller printed the warnings on its first read, so they go to a sink.
/// `Err` names why the result cannot be trusted: a [`skip_reason`] (which
/// covers a `devflow.toml` that cannot be read or parsed), a `devflow.toml`
/// that now configures another model, or a threshold source that is
/// [`ThresholdSource::Unavailable`] (DR-3).
pub fn in_force_now(project_root: &Path, model: &str) -> Result<InForce, &'static str> {
    let now = crate::config::auto_answer_config_to(project_root, &mut std::io::sink());
    if let Some(reason) = skip_reason(&now) {
        return Err(reason);
    }
    if now.model != model {
        return Err("devflow.toml now configures another model");
    }
    for source in [&now.threshold_source, &now.pre_check_source] {
        if let ThresholdSource::Unavailable { reason } = source {
            return Err(reason);
        }
    }
    Ok(InForce::of(&now))
}

/// [`in_force_now`] with the configuration it read, for the checks under the
/// calibration lock that print their refusal. The read's warnings are
/// captured instead of sent to a sink, so a refusal names that read's own
/// diagnostic (D-05, #428): every refusal, a [`skip_reason`] one included,
/// is its reason followed by the warnings (a `devflow.toml` that does not
/// parse is named beside `auto-answer is off`, and a warning that does not
/// explain the skip never hides the reason).
pub fn in_force_now_explained(
    project_root: &Path,
    model: &str,
) -> Result<(AutoAnswerConfig, InForce), String> {
    let mut captured = Vec::new();
    let now = crate::config::auto_answer_config_to(project_root, &mut captured);
    let warnings = String::from_utf8_lossy(&captured)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    let followed = |reason: &str| {
        if warnings.is_empty() {
            reason.to_string()
        } else {
            format!("{reason}; {warnings}")
        }
    };
    if let Some(reason) = skip_reason(&now) {
        return Err(followed(reason));
    }
    if now.model != model {
        return Err(followed("devflow.toml now configures another model"));
    }
    for source in [&now.threshold_source, &now.pre_check_source] {
        if let ThresholdSource::Unavailable { reason } = source {
            return Err(followed(reason));
        }
    }
    let in_force = InForce::of(&now);
    Ok((now, in_force))
}

/// Why calibration does not run under `config`, or `None` when it runs:
/// auto-answer is off, or a `devflow.toml` value forced escalate-all
/// (R1-C7). The one place that decides whether calibration runs.
pub fn skip_reason(config: &AutoAnswerConfig) -> Option<&'static str> {
    if !config.enabled {
        Some("auto-answer is off")
    } else if config.config_error {
        Some("devflow.toml [auto_answer] has an error (see its warning)")
    } else {
        None
    }
}

/// Append the window's proposal when one is [`due`]. Returns the proposal
/// only when this call appended it. Due-ness is checked before any write
/// and the lock is taken only when there is a proposal to write, so a
/// project below [`TRIGGER_LABELS`] labels gets no `.devflow/` entry. An
/// unreadable event log or history, or a history with an unreadable line, is
/// returned as an error. Under a
/// [`skip_reason`] it returns `Ok(None)` before reading any file.
pub fn record_if_due(
    project_root: &Path,
    config: &AutoAnswerConfig,
) -> std::io::Result<Option<Proposal>> {
    if skip_reason(config).is_some() {
        return Ok(None);
    }
    let window = window(project_root, config)?;
    let history = read_history(project_root)?;
    refuse_damage(&history)?;
    if !due(&window, &history) {
        return Ok(None);
    }
    let Some(proposal) = propose(&window, &InForce::of(config)) else {
        return Ok(None);
    };
    Ok(commit_proposal(project_root, &proposal)?.then_some(proposal))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_answer::PrecedentAnswer;
    use serde_json::{Value, json};
    use std::sync::mpsc;
    use std::time::Duration;
    use tempfile::TempDir;

    const MODEL: &str = "jev-1.14.0";

    /// A project whose devflow.toml is the table [`config`] describes, so the
    /// re-read under the calibration lock resolves the same thresholds.
    fn project() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("devflow.toml"), "[auto_answer]\nenabled = true\n").unwrap();
        (dir, root)
    }

    /// Auto-answer on with the default thresholds: calibration runs.
    fn config() -> AutoAnswerConfig {
        AutoAnswerConfig::with_thresholds(
            auto_answer::DEFAULT_THRESHOLD,
            auto_answer::DEFAULT_PRE_CHECK_THRESHOLD,
        )
    }

    /// A `question_asked` event whose auto-answer object carries `scores`.
    fn asked_with(qid: &str, ts: u64, key: &str, scores: Value) -> Value {
        let mut event = json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_asked",
            "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
            "kind": "decision", "question": "Pick a budget",
            "options": [{"id": "a", "label": "Thirty seconds"}, {"id": "b", "label": "Sixty seconds"}],
            "context": null, "recommended": "a", "run_started_at": 1,
        });
        if !scores.is_null() {
            event[key] = scores;
        }
        event
    }

    /// Jev's scores for a question, as the ask server records them.
    fn scores(accept: f64, top: f64, model: &str) -> Value {
        json!({
            "outcome": "escalated", "reason": "below_threshold",
            "pre_check": accept, "top_option": "a", "top_probability": top, "model": model,
        })
    }

    fn scored(qid: &str, ts: u64, accept: f64, top: f64) -> Value {
        asked_with(qid, ts, "auto_answer", scores(accept, top, MODEL))
    }

    fn answered(qid: &str, ts: u64, answer: Value, by: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_answered",
            "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
            "answer": answer, "policy": "operator_via_gate", "answered_by": by,
        })
    }

    fn write_events(root: &Path, events: &[Value]) {
        let dir = root.join(".devflow");
        std::fs::create_dir_all(&dir).unwrap();
        let text: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(dir.join("events.jsonl"), text).unwrap();
    }

    /// `count` questions from `first`, scored 0.99/0.99 and answered `a` by
    /// the operator: labels the rule chooses both thresholds on.
    fn agreeing_labels(first: usize, count: usize) -> Vec<Value> {
        (first..first + count)
            .flat_map(|n| {
                let qid = format!("q{n}");
                let ts = 10 * n as u64 + 1;
                [
                    scored(&qid, ts, 0.99, 0.99),
                    answered(&qid, ts + 1, json!({"option_id": "a"}), "op"),
                ]
            })
            .collect()
    }

    fn history_lines(root: &Path) -> Vec<Value> {
        std::fs::read_to_string(calibration_path(root))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn twenty_labels_write_one_proposal() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));

        let proposal = record_if_due(&root, &config()).unwrap();

        assert!(proposal.is_some(), "20 labels must write a proposal");
        let lines = history_lines(&root);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let line = &lines[0];
        assert_eq!(line["record"], "proposal");
        assert_eq!(line["labels_total"], 20);
        assert_eq!(line["window_labels"], 20);
        assert_eq!(line["model"], MODEL);
        assert_eq!(line["outcome"], "thresholds");
        let id = line["proposal_id"].as_str().unwrap();
        assert_eq!(id.len(), 16, "{id}");
        assert!(
            id.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{id}"
        );
    }

    #[test]
    fn a_config_error_skips_calibration() {
        let broken = AutoAnswerConfig {
            config_error: true,
            ..config()
        };
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));

        assert_eq!(record_if_due(&root, &broken).unwrap(), None);
        assert!(!calibration_path(&root).exists(), "a broken config wrote");
        assert_eq!(
            skip_reason(&broken),
            Some("devflow.toml [auto_answer] has an error (see its warning)")
        );

        let (_control_dir, control) = project();
        write_events(&control, &agreeing_labels(0, 20));
        assert!(record_if_due(&control, &config()).unwrap().is_some());
        assert_eq!(history_lines(&control).len(), 1);
    }

    #[test]
    fn nineteen_labels_write_nothing() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 19));

        assert_eq!(record_if_due(&root, &config()).unwrap(), None);
        assert!(!calibration_path(&root).exists());
        assert!(!calibration_lock_path(&root).exists());
    }

    #[test]
    fn two_writers_of_the_same_window_write_one_proposal() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));
        let first = prepare_proposal(&root, &config()).unwrap();
        let second = prepare_proposal(&root, &config()).unwrap();
        let (Some(first), Some(second)) = (first, second) else {
            panic!("20 labels must prepare two proposals");
        };
        assert_eq!(first.last_label, second.last_label);

        let (sender, receiver) = mpsc::channel();
        let mut arrived_during_wait = None;
        let mut writer_b = None;
        let committed_a = commit_proposal_with(&root, &first, |path, proposal| {
            let (root_b, proposal_b) = (path.to_path_buf(), second.clone());
            writer_b = Some(std::thread::spawn(move || {
                sender.send(commit_proposal(&root_b, &proposal_b)).unwrap();
            }));
            arrived_during_wait = Some(receiver.recv_timeout(Duration::from_secs(2)));
            append_proposal_line(path, proposal)
        })
        .unwrap();
        writer_b.expect("writer A's append ran").join().unwrap();
        let (b_finished_during_wait, committed_b) =
            match arrived_during_wait.expect("writer A's append ran") {
                Ok(result) => (true, result.unwrap()),
                Err(_) => (false, receiver.recv().unwrap().unwrap()),
            };

        let lines = history_lines(&root);
        assert_eq!(lines.len(), 1, "two writers appended: {lines:?}");
        assert_eq!(lines[0]["proposal_id"], first.proposal_id.as_str());
        assert!(committed_a, "writer A must append");
        assert!(!committed_b, "writer B must be refused");
        assert!(
            !b_finished_during_wait,
            "writer B finished while writer A held the lock"
        );

        write_events(&root, &agreeing_labels(0, 40));
        let third = prepare_proposal(&root, &config()).unwrap().unwrap();
        assert!(commit_proposal(&root, &third).unwrap());
        assert_eq!(history_lines(&root).len(), 2);
    }

    /// Take `root`'s calibration lock; dropping the file releases it.
    fn hold_calibration_lock(root: &Path) -> std::fs::File {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(calibration_lock_path(root))
            .unwrap();
        lock.lock().unwrap();
        lock
    }

    /// Wait until a writer has found `root`'s calibration lock busy and is
    /// waiting for it.
    fn wait_until_a_writer_waits_on(root: &Path) {
        let lock_path = calibration_lock_path(root);
        let started = Instant::now();
        while started.elapsed() < CALIBRATION_LOCK_WAIT {
            let waiting = CALIBRATION_LOCK_WAITERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&lock_path);
            if waiting {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the writer never reached the busy calibration lock");
    }

    #[test]
    fn a_busy_calibration_lock_is_given_up_within_its_wait() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));
        let lock = hold_calibration_lock(&root);

        let (sender, receiver) = mpsc::channel();
        let root_writer = root.clone();
        let writer = std::thread::spawn(move || {
            sender.send(record_if_due(&root_writer, &config())).unwrap();
        });
        let receive_wait = CALIBRATION_LOCK_WAIT + Duration::from_secs(5);
        let result = receiver.recv_timeout(receive_wait).unwrap_or_else(|_| {
            panic!(
                "record_if_due still waited for the calibration lock after {} s: the wait is unbounded",
                receive_wait.as_secs()
            )
        });
        writer.join().unwrap();
        let error = result.expect_err("a busy calibration lock must be an error");
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        let text = error.to_string();
        assert!(text.contains(".devflow/.calibration.lock"), "{text}");
        assert!(text.contains("was not written"), "{text}");
        assert!(!calibration_path(&root).exists());

        drop(lock);
        assert!(record_if_due(&root, &config()).unwrap().is_some());
        assert_eq!(history_lines(&root).len(), 1);
    }

    /// A project with a due window, both thresholds pinned in devflow.toml
    /// (so resolving them under the lock never reads the history), and a
    /// calibration history holding one torn line.
    fn pinned_project_with_damaged_history() -> (TempDir, PathBuf, AutoAnswerConfig) {
        let (dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));
        std::fs::write(
            root.join("devflow.toml"),
            "[auto_answer]\nenabled = true\nthreshold = 0.92\npre_check_threshold = 0.80\n",
        )
        .unwrap();
        std::fs::write(calibration_path(&root), "{\"record\": \"propos\n").unwrap();
        let config = crate::config::auto_answer_config_to(&root, &mut std::io::sink());
        (dir, root, config)
    }

    fn assert_damage_refusal(error: &std::io::Error) {
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        let text = error.to_string();
        assert!(
            text.contains("the calibration history is damaged"),
            "{text}"
        );
        assert!(text.contains("1 unreadable line(s)"), "{text}");
    }

    #[test]
    fn a_damaged_history_refuses_a_due_proposal() {
        let (_dir, root, config) = pinned_project_with_damaged_history();
        let before = std::fs::read(calibration_path(&root)).unwrap();

        let error = record_if_due(&root, &config)
            .expect_err("a proposal was recorded over a damaged history");

        assert_damage_refusal(&error);
        assert_eq!(std::fs::read(calibration_path(&root)).unwrap(), before);
    }

    #[test]
    fn a_damaged_history_refuses_a_committed_proposal() {
        let (_dir, root, config) = pinned_project_with_damaged_history();
        let proposal = propose(&window(&root, &config).unwrap(), &InForce::of(&config))
            .expect("20 agreeing labels must prepare a proposal");
        let before = std::fs::read(calibration_path(&root)).unwrap();

        let error = commit_proposal(&root, &proposal)
            .expect_err("a proposal was committed over a damaged history");

        assert_damage_refusal(&error);
        assert_eq!(std::fs::read(calibration_path(&root)).unwrap(), before);
    }

    fn overridden(qid: &str, ts: u64, answer: Value, by: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_overridden",
            "question_id": qid, "override_id": format!("o-{qid}-{ts}"),
            "answer": answer, "was": {"option_id": "a"}, "overridden_by": by,
            "run_started_at": 1,
        })
    }

    fn closed(qid: &str, ts: u64) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_closed",
            "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
            "reason": "run_stopped", "closed_by": null,
        })
    }

    fn option_a() -> Value {
        json!({"option_id": "a"})
    }

    fn label_ids(window: &Window) -> Vec<&str> {
        window
            .labels
            .iter()
            .map(|label| label.entry_id.as_str())
            .collect()
    }

    fn window_of(events: &[Value], config: &AutoAnswerConfig) -> Window {
        let (_dir, root) = project();
        write_events(&root, events);
        window(&root, config).unwrap()
    }

    #[test]
    fn only_operator_labels_are_window_labels() {
        let mut events = Vec::new();
        for (n, by) in ["op", "agent:pi", "auto:jev", "rule:research-first"]
            .iter()
            .enumerate()
        {
            let qid = format!("q{n}");
            let ts = 10 * n as u64 + 1;
            events.push(scored(&qid, ts, 0.99, 0.99));
            events.push(answered(&qid, ts + 1, option_a(), by));
        }

        let window = window_of(&events, &config());

        assert_eq!(label_ids(&window), ["events:q0"]);
        assert_eq!(window.labels_total, 1);
    }

    #[test]
    fn an_operator_override_of_an_auto_answer_is_a_label() {
        let auto_answered = [
            scored("q1", 1, 0.99, 0.99),
            answered("q1", 2, option_a(), "auto:jev"),
        ];
        let mut by_operator = auto_answered.to_vec();
        by_operator.push(overridden("q1", 3, json!({"option_id": "b"}), "op"));
        let mut by_agent = auto_answered.to_vec();
        by_agent.push(overridden("q1", 3, json!({"option_id": "b"}), "agent:pi"));

        let window = window_of(&by_operator, &config());
        assert_eq!(label_ids(&window), ["events:q1"]);
        assert_eq!(
            window.labels[0].operator_answer,
            PrecedentAnswer::Option {
                option_id: "b".to_string()
            }
        );
        assert_eq!(window_of(&by_agent, &config()).labels_total, 0);
    }

    #[test]
    fn only_the_configured_models_scores_count() {
        let mut events = Vec::new();
        for n in 0..5u64 {
            let qid = format!("q{n}");
            let model = if n < 3 { "jev-1.13.0" } else { MODEL };
            events.push(asked_with(
                &qid,
                10 * n + 1,
                "auto_answer",
                scores(0.99, 0.99, model),
            ));
            events.push(answered(&qid, 10 * n + 2, option_a(), "op"));
        }

        let window = window_of(&events, &config());

        assert_eq!(window.model, MODEL);
        assert_eq!(window.labels_total, 2);
        assert_eq!(label_ids(&window), ["events:q3", "events:q4"]);
    }

    #[test]
    fn unscored_and_closed_questions_are_not_labels() {
        let events = [
            asked_with("q1", 1, "auto_answer", Value::Null),
            answered("q1", 2, option_a(), "op"),
            asked_with(
                "q2",
                3,
                "auto_answer",
                json!({"outcome": "escalated", "reason": "blocking_human"}),
            ),
            answered("q2", 4, option_a(), "op"),
            asked_with("q3", 5, "auto_answer", json!({"outcome": "fallback"})),
            answered("q3", 6, option_a(), "op"),
            scored("q4", 7, 0.99, 0.99),
            closed("q4", 8),
            answered("q4", 9, option_a(), "op"),
        ];

        let window = window_of(&events, &config());

        assert_eq!(window.labels_total, 0, "{:?}", label_ids(&window));
    }

    #[test]
    fn excluded_phases_give_no_window_labels() {
        let mut other_phase = scored("q2", 3, 0.99, 0.99);
        other_phase["phase"] = json!(53);
        let events = [
            scored("q1", 1, 0.99, 0.99),
            answered("q1", 2, option_a(), "op"),
            other_phase,
            answered("q2", 4, option_a(), "op"),
        ];
        let mut config = config();
        config.exclude_label_phases = vec![PhaseId::new(54)];

        let window = window_of(&events, &config);

        assert_eq!(label_ids(&window), ["events:q2"]);
    }

    #[test]
    fn the_window_keeps_the_last_200_labels() {
        let window = window_of(&agreeing_labels(0, 201), &config());

        assert_eq!(window.labels_total, 201);
        assert_eq!(window.labels.len(), WINDOW_LABELS);
        let ids = label_ids(&window);
        assert_eq!(ids.first(), Some(&"events:q1"));
        assert_eq!(ids.last(), Some(&"events:q200"));
        assert!(!ids.contains(&"events:q0"));
    }

    #[test]
    fn equal_label_times_keep_log_order() {
        let events = [
            scored("q2", 1, 0.99, 0.99),
            scored("q1", 1, 0.99, 0.99),
            answered("q2", 5, option_a(), "op"),
            answered("q1", 5, option_a(), "op"),
        ];

        let window = window_of(&events, &config());

        assert_eq!(label_ids(&window), ["events:q2", "events:q1"]);
        assert_eq!(window.last_label.as_deref(), Some("5:q1"));
    }

    #[test]
    fn an_overridden_question_is_ordered_by_its_override() {
        let events = [
            scored("q1", 0, 0.99, 0.99),
            answered("q1", 1, option_a(), "auto:jev"),
            scored("q2", 9, 0.99, 0.99),
            answered("q2", 10, option_a(), "op"),
            overridden("q1", 50, json!({"option_id": "b"}), "op"),
        ];

        let window = window_of(&events, &config());

        assert_eq!(label_ids(&window), ["events:q2", "events:q1"]);
        assert_eq!(window.last_label.as_deref(), Some("50:q1"));
    }

    #[test]
    fn scores_recorded_under_the_old_key_are_labels() {
        let events = [
            asked_with("q1", 1, "triage", scores(0.99, 0.99, MODEL)),
            answered("q1", 2, option_a(), "op"),
        ];

        let window = window_of(&events, &config());

        assert_eq!(label_ids(&window), ["events:q1"]);
    }

    #[test]
    fn no_log_is_an_empty_window() {
        let (_dir, root) = project();

        let window = window(&root, &config()).unwrap();

        assert_eq!(window.labels_total, 0);
        assert_eq!(record_if_due(&root, &config()).unwrap(), None);
        assert!(!root.join(".devflow").exists());
    }

    #[test]
    fn an_unreadable_event_log_is_an_error_not_an_empty_window() {
        let (_dir, root) = project();
        std::fs::create_dir_all(root.join(".devflow").join("events.jsonl")).unwrap();

        let window = window(&root, &config());

        assert!(window.is_err(), "an unreadable log read as {window:?}");
        assert!(record_if_due(&root, &config()).is_err());
        assert!(!calibration_path(&root).exists());
        assert!(!calibration_lock_path(&root).exists());
        assert!(corpus::read_events_strict(&root).is_err());
        let (_empty_dir, empty_root) = project();
        let (events, unreadable) = corpus::read_events_strict(&empty_root).unwrap();
        assert!(events.is_empty());
        assert!(unreadable.is_empty());
    }

    const FIRST_ID: &str = "00000000000000a1";
    const SECOND_ID: &str = "00000000000000a2";

    fn own_words() -> Value {
        json!({"text": "neither, wait for the next run"})
    }

    fn proposal_at(model: &str, labels_total: usize, proposal_id: &str) -> Proposal {
        Proposal {
            proposal_id: proposal_id.to_string(),
            ts: 1,
            model: model.to_string(),
            labels_total,
            window_labels: labels_total.min(WINDOW_LABELS),
            last_label: format!("{labels_total}:q{labels_total}"),
            outcome: ProposalOutcome::EscalateAll,
            pre_check_threshold: None,
            threshold: None,
            rule_pre_check: ThresholdChoice::NoneQualifies.into(),
            rule_option: ThresholdChoice::NotComputed.into(),
            proposed_pre_check: None,
            proposed_option: None,
            bounded_by: Vec::new(),
            in_force_threshold: Some(0.92),
            in_force_pre_check_threshold: Some(0.37),
            explicit_threshold: None,
            explicit_pre_check_threshold: None,
            epoch: None,
        }
    }

    fn history_of(proposals: Vec<Proposal>, approvals: Vec<Approval>) -> CalibrationHistory {
        CalibrationHistory {
            proposals,
            approvals,
            unreadable_lines: 0,
        }
    }

    fn approval_of(proposal_id: &str) -> Approval {
        Approval {
            proposal_id: proposal_id.to_string(),
            ts: 2,
            approved_by: "op".to_string(),
        }
    }

    fn window_at(model: &str, labels_total: usize) -> Window {
        Window {
            model: model.to_string(),
            labels_total,
            labels: Vec::new(),
            last_label: None,
            epoch: None,
        }
    }

    #[test]
    fn a_qualifying_window_proposes_its_thresholds() {
        let mut events = Vec::new();
        for n in 0..40u64 {
            let qid = format!("q{n}");
            let (accept, top, answer) = if n < 20 {
                (0.99, 0.95, option_a())
            } else {
                (0.5, 0.5, own_words())
            };
            events.push(scored(&qid, 10 * n + 1, accept, top));
            events.push(answered(&qid, 10 * n + 2, answer, "op"));
        }
        let window = window_of(&events, &config());

        let proposal = propose(&window, &InForce::of(&config())).unwrap();

        assert_eq!(
            proposal.proposed(),
            ProposedThresholds::Thresholds {
                pre_check: 0.99,
                option: 0.95
            }
        );
        assert!(proposal.bounded_by.is_empty());
        let counts = ThresholdChoice::Chosen {
            threshold: 0.95,
            answered: 20,
            agreeing: 20,
        };
        assert_eq!(proposal.rule_option, counts.into());
        assert_eq!(proposal.proposed_option, ThresholdCounts::of(counts));
        let line: Value = serde_json::from_str(&proposal_line(&proposal).unwrap()).unwrap();
        assert_eq!(line["rule_pre_check"]["answered"], 20);
        assert_eq!(line["proposed_option"]["agreeing"], 20);
    }

    #[test]
    fn a_window_where_none_qualifies_proposes_escalate_all() {
        let mut events = Vec::new();
        for n in 0..20u64 {
            let qid = format!("q{n}");
            let answer = if n % 2 == 0 { option_a() } else { own_words() };
            events.push(scored(&qid, 10 * n + 1, 0.99, 0.99));
            events.push(answered(&qid, 10 * n + 2, answer, "op"));
        }
        let window = window_of(&events, &config());

        let proposal = propose(&window, &InForce::of(&config())).unwrap();

        assert_eq!(proposal.proposed(), ProposedThresholds::EscalateAll);
        let line: Value = serde_json::from_str(&proposal_line(&proposal).unwrap()).unwrap();
        assert_eq!(line["outcome"], "escalate_all");
        assert!(line["threshold"].is_null(), "{line}");
        assert!(line["pre_check_threshold"].is_null(), "{line}");
        assert_eq!(line["rule_pre_check"]["choice"], "none_qualifies");
        assert_eq!(line["rule_option"]["choice"], "not_computed");
        assert!(line["proposed_option"].is_null(), "{line}");
    }

    #[test]
    fn a_proposal_is_due_every_twenty_labels_for_its_model() {
        let none = history_of(Vec::new(), Vec::new());
        assert!(due(&window_at(MODEL, 20), &none));
        assert!(!due(&window_at(MODEL, 19), &none));

        let at_twenty = history_of(vec![proposal_at(MODEL, 20, FIRST_ID)], Vec::new());
        assert!(!due(&window_at(MODEL, 39), &at_twenty));
        assert!(due(&window_at(MODEL, 40), &at_twenty));

        let other_model = history_of(vec![proposal_at("jev-1.13.0", 40, FIRST_ID)], Vec::new());
        assert!(due(&window_at(MODEL, 20), &other_model));
    }

    #[test]
    fn a_shrunken_label_total_is_not_due() {
        let at_forty = history_of(vec![proposal_at(MODEL, 40, FIRST_ID)], Vec::new());

        assert!(!due(&window_at(MODEL, 30), &at_forty));
        assert!(!due(&window_at(MODEL, 59), &at_forty));
        assert!(due(&window_at(MODEL, 60), &at_forty));
    }

    #[test]
    fn the_latest_unapproved_proposal_is_pending() {
        let proposals = vec![
            proposal_at(MODEL, 20, FIRST_ID),
            proposal_at(MODEL, 40, SECOND_ID),
        ];
        let unapproved = history_of(proposals.clone(), Vec::new());
        assert_eq!(
            pending(&unapproved, MODEL, None).map(|p| p.proposal_id.as_str()),
            Some(SECOND_ID)
        );
        assert_eq!(approved(&unapproved, MODEL, None), None);

        let later_approved = history_of(proposals.clone(), vec![approval_of(SECOND_ID)]);
        assert_eq!(
            approved(&later_approved, MODEL, None).map(|p| p.proposal_id.as_str()),
            Some(SECOND_ID)
        );
        assert_eq!(pending(&later_approved, MODEL, None), None);

        let earlier_approved = history_of(proposals, vec![approval_of(FIRST_ID)]);
        assert_eq!(
            approved(&earlier_approved, MODEL, None).map(|p| p.proposal_id.as_str()),
            Some(FIRST_ID)
        );
        assert_eq!(
            pending(&earlier_approved, MODEL, None).map(|p| p.proposal_id.as_str()),
            Some(SECOND_ID)
        );
    }

    #[test]
    fn bad_history_lines_are_skipped_and_counted() {
        let (_dir, root) = project();
        let valid: Value =
            serde_json::from_str(&proposal_line(&proposal_at(MODEL, 20, FIRST_ID)).unwrap())
                .unwrap();
        let altered = |change: &dyn Fn(&mut Value)| {
            let mut line = valid.clone();
            change(&mut line);
            line.to_string()
        };
        let lines = [
            valid.to_string(),
            r#"{"v":1,"record":"propo"#.to_string(),
            "[1,2]".to_string(),
            altered(&|line| line["v"] = json!(2)),
            altered(&|line| {
                line.as_object_mut().unwrap().remove("proposal_id");
            }),
            altered(&|line| {
                line["outcome"] = json!("thresholds");
                line["pre_check_threshold"] = json!(0.99);
            }),
            altered(&|line| line["threshold"] = json!(0.9)),
            altered(&|line| line["outcome"] = json!("loosen")),
        ];
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::write(calibration_path(&root), lines.join("\n") + "\n").unwrap();

        let history = read_history(&root).unwrap();

        assert_eq!(history.proposals.len(), 1, "{:?}", history.proposals);
        assert_eq!(history.unreadable_lines, 7);
    }

    #[test]
    fn a_proposal_line_holds_no_question_text() {
        let window = window_of(&agreeing_labels(0, 20), &config());
        let proposal = propose(&window, &InForce::of(&config())).unwrap();

        let line = proposal_line(&proposal).unwrap();

        assert!(!line.contains("Pick a budget"), "{line}");
        assert!(is_proposal_id(&proposal.proposal_id));
        for bad in [
            "ABCDEF0123456789",
            "0123456789abcde",
            "0123456789abcdef0",
            "../../etc/passwd",
        ] {
            assert!(!is_proposal_id(bad), "{bad}");
        }
    }

    fn option_b() -> Value {
        json!({"option_id": "b"})
    }

    /// Labels for `groups` of `(count, accept, top, answer)`: `decision`
    /// questions whose top option is `a`, scored by `model` and answered by
    /// the operator, numbered in order.
    fn labels_of(groups: &[(usize, f64, f64, Value)], model: &str) -> Vec<Value> {
        let mut events = Vec::new();
        let mut n = 0u64;
        for (count, accept, top, answer) in groups {
            for _ in 0..*count {
                let qid = format!("q{n}");
                let ts = 10 * n + 1;
                events.push(asked_with(
                    &qid,
                    ts,
                    "auto_answer",
                    scores(*accept, *top, model),
                ));
                events.push(answered(&qid, ts + 1, answer.clone(), "op"));
                n += 1;
            }
        }
        events
    }

    fn window_with(groups: &[(usize, f64, f64, Value)], config: &AutoAnswerConfig) -> Window {
        window_of(&labels_of(groups, &config.model), config)
    }

    fn proposal_of(assessment: Assessment) -> Proposal {
        match assessment {
            Assessment::Propose(proposal) => proposal,
            other => panic!("expected a proposal, got {other:?}"),
        }
    }

    fn counts(threshold: f64, answered: usize, agreeing: usize) -> Option<ThresholdCounts> {
        Some(ThresholdCounts {
            threshold,
            answered,
            agreeing,
        })
    }

    fn chosen(threshold: f64, answered: usize, agreeing: usize) -> RuleChoice {
        ThresholdChoice::Chosen {
            threshold,
            answered,
            agreeing,
        }
        .into()
    }

    /// Codex's 21/2/17 window (R2-M1): 40 labels at accept 0.99; the rule
    /// chooses option 0.50 (38 of 40), the option's bound is the 0.90 floor
    /// (cap 0.87 from 0.92), and 0.90 and 0.91 count 21 of 23 (short of
    /// 95%), so the lowest allowed option that meets the rule is 0.95.
    fn window_21_2_17() -> Vec<Value> {
        labels_of(
            &[
                (21, 0.99, 0.95, option_a()),
                (2, 0.99, 0.91, option_b()),
                (17, 0.99, 0.5, option_a()),
            ],
            MODEL,
        )
    }

    /// Codex's 20-of-21 window (R1-C3): the rule gives pre-check 0.20 and
    /// option 0.50 (20 of 21); the bounds are pre-check 0.32 and option
    /// 0.90, and no allowed pair has 20 option answers.
    fn window_20_of_21() -> Vec<Value> {
        labels_of(
            &[
                (19, 0.99, 0.95, option_a()),
                (1, 0.99, 0.5, option_a()),
                (1, 0.2, 0.5, option_b()),
            ],
            MODEL,
        )
    }

    fn held_20_of_21() -> Assessment {
        Assessment::Held {
            pre_check: 0.32,
            option: 0.9,
            pre_check_answered: 20,
            pre_check_agreeing: 20,
            option_answered: 19,
            option_agreeing: 19,
            pre_check_meets_rule: true,
            option_meets_rule: false,
        }
    }

    #[test]
    fn record_if_due_writes_the_lowest_allowed_pair_that_meets_the_rule() {
        let (_dir, root) = project();
        write_events(&root, &window_21_2_17());

        let proposal = record_if_due(&root, &config()).unwrap();

        assert!(
            proposal.is_some(),
            "the 21/2/17 window must write a proposal"
        );
        let lines = history_lines(&root);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let line = &lines[0];
        assert_eq!(line["threshold"], json!(0.95), "{line}");
        assert_eq!(line["pre_check_threshold"], json!(0.99), "{line}");
        assert_eq!(line["bounded_by"], json!(["option_cap", "option_floor"]));
        assert_eq!(
            line["proposed_option"],
            json!({"threshold": 0.95, "answered": 21, "agreeing": 21})
        );
        assert_eq!(
            line["proposed_pre_check"],
            json!({"threshold": 0.99, "answered": 40, "agreeing": 40})
        );
        assert_eq!(
            line["rule_option"],
            json!({"choice": "chosen", "threshold": 0.5, "answered": 40, "agreeing": 38})
        );

        let (_held_dir, held_root) = project();
        write_events(&held_root, &window_20_of_21());

        assert_eq!(record_if_due(&held_root, &config()).unwrap(), None);
        assert!(!calibration_path(&held_root).exists());
        let window = window(&held_root, &config()).unwrap();
        assert_eq!(assess(&window, &InForce::of(&config())), held_20_of_21());
    }

    /// The rule gives pre-check 0.20 (60 of 60) and, at 0.20, option 0.99
    /// (at 0.91: 60 answered, 40 agreeing). The pre-check cap 0.32 leaves
    /// the 20 labels at accept 0.99, whose own option rule chooses 0.91; an
    /// option bound inherited from the rule's 0.99 would hold the window.
    #[test]
    fn the_option_is_measured_afresh_at_each_pre_check_candidate() {
        let window = window_with(
            &[
                (20, 0.2, 0.91, option_b()),
                (20, 0.99, 0.91, option_a()),
                (20, 0.2, 0.99, option_a()),
            ],
            &config(),
        );

        let proposal = proposal_of(assess(&window, &InForce::of(&config())));

        assert_eq!(proposal.threshold, Some(0.91), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.32), "{proposal:?}");
        assert_eq!(proposal.bounded_by, vec!["pre_check_cap"]);
        assert_eq!(proposal.proposed_pre_check, counts(0.32, 20, 20));
        assert_eq!(proposal.proposed_option, counts(0.91, 20, 20));
        assert_eq!(proposal.rule_option, chosen(0.99, 20, 20));
    }

    /// The rule gives pre-check 0.20 and no option there (0.95: 40 answered,
    /// 20 agreeing); at the capped pre-check 0.32 the 20 labels at accept
    /// 0.99 meet the rule at option 0.95.
    #[test]
    fn a_bounded_pre_check_can_rescue_an_option_that_qualifies_nowhere_at_the_rules() {
        let window = window_with(
            &[(20, 0.2, 0.95, option_b()), (20, 0.99, 0.95, option_a())],
            &config(),
        );
        let in_force = InForce::of(&config());

        let proposal = proposal_of(assess(&window, &in_force));

        assert_eq!(proposal.rule_option.choice, RuleChoiceKind::NoneQualifies);
        assert_eq!(proposal.pre_check_threshold, Some(0.32), "{proposal:?}");
        assert_eq!(proposal.threshold, Some(0.95), "{proposal:?}");
        assert_eq!(proposal.proposed_pre_check, counts(0.32, 20, 20));
        assert_eq!(proposal.proposed_option, counts(0.95, 20, 20));
        assert_eq!(proposal.bounded_by, vec!["pre_check_cap"]);

        // No allowed pair: the rule's own escalate-all stands, not Held.
        let no_pair = window_with(
            &[
                (20, 0.2, 0.95, option_b()),
                (10, 0.99, 0.95, option_a()),
                (10, 0.99, 0.95, option_b()),
            ],
            &config(),
        );
        let escalated = proposal_of(assess(&no_pair, &in_force));
        assert_eq!(escalated.proposed(), ProposedThresholds::EscalateAll);

        // No bound and no pin: the rule's escalate-all stands although
        // (0.99, 0.95) would meet the rule (D-13).
        let unbounded = window_with(
            &[(20, 0.5, 0.95, option_b()), (20, 0.99, 0.95, option_a())],
            &config(),
        );
        let unchanged = proposal_of(assess(&unbounded, &in_force));
        assert_eq!(unchanged.rule_pre_check, chosen(0.5, 40, 40));
        assert!(unchanged.bounded_by.is_empty(), "{unchanged:?}");
        assert_eq!(unchanged.proposed(), ProposedThresholds::EscalateAll);
    }

    fn in_force(threshold: Option<f64>, pre_check: Option<f64>) -> InForce {
        InForce::of(&AutoAnswerConfig::with_thresholds(threshold, pre_check))
    }

    /// 25 labels reach pre-check 0.32 and 20 of them reach option 0.90; the
    /// 5 at accept 0.20 and the 10 at top 0.80 put the rule at (option 0.80,
    /// pre-check 0.20), below both bounds, so each bound is its key's first
    /// candidate and meets the rule.
    fn window_below_both_caps() -> Window {
        window_with(
            &[
                (20, 0.99, 0.95, option_a()),
                (5, 0.99, 0.8, option_a()),
                (5, 0.2, 0.8, option_a()),
            ],
            &config(),
        )
    }

    #[test]
    fn a_capped_pair_that_fails_the_rule_is_held() {
        let (_dir, root) = project();
        write_events(&root, &window_20_of_21());

        assert_eq!(prepare_proposal(&root, &config()).unwrap(), None);
        let window = window(&root, &config()).unwrap();
        assert_eq!(assess(&window, &InForce::of(&config())), held_20_of_21());
        assert!(!calibration_path(&root).exists());
    }

    /// All 40 labels at accept 0.99: the rule chooses option 0.80 (38 of
    /// 40); the cap from 0.96 is 0.91, where the 30 labels at top 0.95
    /// count 29 agreeing.
    #[test]
    fn a_capped_pair_is_proposed_with_its_own_counts() {
        let window = window_with(
            &[
                (29, 0.99, 0.95, option_a()),
                (1, 0.99, 0.95, option_b()),
                (9, 0.99, 0.8, option_a()),
                (1, 0.99, 0.8, option_b()),
            ],
            &config(),
        );

        let proposal = proposal_of(assess(&window, &in_force(Some(0.96), Some(0.37))));

        assert_eq!(proposal.threshold, Some(0.91), "{proposal:?}");
        assert_eq!(proposal.proposed_option, counts(0.91, 30, 29));
        assert_eq!(proposal.rule_option, chosen(0.8, 40, 38));
        assert_eq!(proposal.bounded_by, vec!["option_cap"]);
    }

    /// In force (0.96, 0.37): the caps are 0.91 and 0.32, both above their
    /// floors; [`window_below_both_caps`] meets the rule there. With no cap
    /// the floors 0.90 and 0.30 would be the bounds.
    #[test]
    fn loosening_is_capped_at_one_step() {
        let window = window_below_both_caps();

        let proposal = proposal_of(assess(&window, &in_force(Some(0.96), Some(0.37))));

        assert_eq!(proposal.rule_option, chosen(0.8, 30, 30));
        assert_eq!(proposal.rule_pre_check, chosen(0.2, 30, 30));
        assert_eq!(proposal.threshold, Some(0.91), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.32), "{proposal:?}");
        assert_eq!(proposal.bounded_by, vec!["pre_check_cap", "option_cap"]);
    }

    /// In force (0.97, 0.40): in f64 the caps subtract to
    /// 0.9199999999999999 and 0.35000000000000003. The rule is (option 0.50,
    /// pre-check 0.10); the 21 labels at accept 0.99 include one at top
    /// exactly `0.97 - 0.05`, which a raw-subtraction bound would count.
    #[test]
    fn the_cap_bound_has_no_binary_error() {
        let edge = 0.97 - 0.05;
        let mut window = window_with(
            &[
                (20, 0.99, 0.95, option_a()),
                (1, 0.99, 0.9199, option_a()),
                (5, 0.1, 0.5, option_a()),
            ],
            &config(),
        );
        // Set in memory: a JSON round trip need not keep the last bit.
        window.labels[20].top_probability = Some(edge);

        let proposal = proposal_of(assess(&window, &in_force(Some(0.97), Some(0.40))));

        assert_eq!(proposal.threshold, Some(0.92), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.35), "{proposal:?}");
        assert_eq!(proposal.bounded_by, vec!["pre_check_cap", "option_cap"]);
        assert_eq!(proposal.proposed_option, counts(0.92, 20, 20));
    }

    #[test]
    fn tightening_is_not_capped() {
        let window = window_with(
            &[(20, 0.99, 0.97, option_a()), (5, 0.99, 0.5, option_b())],
            &config(),
        );

        let proposal = proposal_of(assess(&window, &InForce::of(&config())));

        assert_eq!(proposal.threshold, Some(0.97), "{proposal:?}");
        assert!(proposal.bounded_by.is_empty(), "{proposal:?}");
    }

    /// In force (0.91, 0.33): the caps 0.86 and 0.28 sit below the floors
    /// 0.90 and 0.30. The rule is (option 0.50, pre-check 0.10).
    #[test]
    fn floors_bound_the_proposal() {
        let window = window_with(
            &[
                (20, 0.99, 0.95, option_a()),
                (5, 0.99, 0.5, option_a()),
                (5, 0.1, 0.5, option_a()),
            ],
            &config(),
        );
        let near_floors = in_force(Some(0.91), Some(0.33));

        let proposal = proposal_of(assess(&window, &near_floors));

        assert_eq!(proposal.threshold, Some(0.9), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.3), "{proposal:?}");
        assert!(proposal.bounded_by.contains(&"option_floor".to_string()));
        assert!(proposal.bounded_by.contains(&"pre_check_floor".to_string()));

        // A rule value exactly at a floor is not bounded.
        let at_floors = window_with(&[(20, 0.3, 0.9, option_a())], &config());
        let proposal = proposal_of(assess(&at_floors, &near_floors));
        assert_eq!(
            proposal.proposed(),
            ProposedThresholds::Thresholds {
                pre_check: 0.3,
                option: 0.9
            }
        );
        assert!(proposal.bounded_by.is_empty(), "{proposal:?}");
    }

    /// Nothing in force for `DEFAULT_MODEL`: the caps count from 0.37 and
    /// 0.92, giving pre-check 0.32 and option 0.87, the latter raised to
    /// the 0.90 floor (cap first, then floor).
    #[test]
    fn with_no_threshold_in_force_the_cap_counts_from_the_default() {
        let window = window_below_both_caps();
        assert_eq!(window.model, auto_answer::DEFAULT_MODEL);

        let proposal = proposal_of(assess(&window, &in_force(None, None)));

        assert_eq!(proposal.threshold, Some(0.9), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.32), "{proposal:?}");
        assert_eq!(
            proposal.bounded_by,
            vec!["pre_check_cap", "option_cap", "option_floor"]
        );
    }

    const UNMEASURED_MODEL: &str = "jev-1.15.0";

    /// In force with `devflow.toml` keys set: an explicit key is the value
    /// in force; an unset one is at its default.
    fn pinned(explicit_threshold: Option<f64>, explicit_pre_check: Option<f64>) -> InForce {
        InForce {
            threshold: explicit_threshold.or(auto_answer::DEFAULT_THRESHOLD),
            pre_check_threshold: explicit_pre_check.or(auto_answer::DEFAULT_PRE_CHECK_THRESHOLD),
            explicit_threshold,
            explicit_pre_check_threshold: explicit_pre_check,
        }
    }

    fn thresholds_at(model: &str, pre_check: f64, option: f64) -> Proposal {
        Proposal {
            outcome: ProposalOutcome::Thresholds,
            pre_check_threshold: Some(pre_check),
            threshold: Some(option),
            ..proposal_at(model, 20, FIRST_ID)
        }
    }

    fn thresholds(pre_check: f64, option: f64) -> ProposedThresholds {
        ProposedThresholds::Thresholds { pre_check, option }
    }

    /// 20 labels at accept 0.30 / top 0.90, all agreeing: the rule's pair
    /// sits exactly at the floors.
    #[test]
    fn an_unmeasured_model_is_bounded_only_by_the_floors() {
        let unmeasured = AutoAnswerConfig {
            model: UNMEASURED_MODEL.to_string(),
            ..AutoAnswerConfig::with_thresholds(None, None)
        };
        let groups = [(20, 0.3, 0.9, option_a())];
        let window = window_with(&groups, &unmeasured);

        let proposal = proposal_of(assess(&window, &InForce::of(&unmeasured)));

        assert_eq!(proposal.proposed(), thresholds(0.3, 0.9), "{proposal:?}");
        assert!(proposal.bounded_by.is_empty(), "{proposal:?}");

        // The default model's cap from 0.37 leaves no label at 0.32.
        let measured = window_with(&groups, &config());
        match assess(&measured, &in_force(None, None)) {
            Assessment::Held {
                pre_check,
                option,
                pre_check_answered,
                ..
            } => assert_eq!((pre_check, option, pre_check_answered), (0.32, 0.9, 0)),
            other => panic!("expected Held, got {other:?}"),
        }
    }

    /// 20 labels at accept 0.95 / top 0.90 agree and 3 at accept 0.40 / top
    /// 0.92 answered in own words: the rule gives (0.95, 0.90); at the
    /// explicit pre-check 0.40, 23 answer and 20 agree on each key.
    #[test]
    fn an_explicit_pre_check_below_the_rules_holds_the_proposal() {
        let window = window_with(
            &[(20, 0.95, 0.9, option_a()), (3, 0.4, 0.92, own_words())],
            &config(),
        );

        let proposal = proposal_of(assess(&window, &InForce::of(&config())));
        assert_eq!(proposal.proposed(), thresholds(0.95, 0.9), "{proposal:?}");
        assert!(proposal.bounded_by.is_empty(), "{proposal:?}");

        assert_eq!(
            assess(&window, &pinned(None, Some(0.40))),
            Assessment::Held {
                pre_check: 0.4,
                option: 0.9,
                pre_check_answered: 23,
                pre_check_agreeing: 20,
                option_answered: 23,
                option_agreeing: 20,
                pre_check_meets_rule: false,
                option_meets_rule: false,
            }
        );
    }

    /// The rule's pair is (0.95, 0.85): at pre-check 0.40, 20 of 23 answer
    /// with an option (below 95%); at 0.95, 20 of 20, and at accept 0.95
    /// 19 of 20 pick `a`. The option 0.85 is below its cap 0.87 and floor
    /// 0.90, so the search runs over pre-check candidates [0.40, 0.95]. At
    /// 0.40 the pre-check fails the rule; at 0.95 it meets it and the
    /// option candidate 0.90 has no answers, so only the option fails.
    #[test]
    fn a_held_window_is_counted_at_the_lowest_pre_check_that_meets_the_rule() {
        let window = window_with(
            &[
                (19, 0.95, 0.85, option_a()),
                (1, 0.95, 0.85, option_b()),
                (3, 0.40, 0.92, own_words()),
            ],
            &config(),
        );

        assert_eq!(
            assess(&window, &InForce::of(&config())),
            Assessment::Held {
                pre_check: 0.95,
                option: 0.9,
                pre_check_answered: 20,
                pre_check_agreeing: 20,
                option_answered: 0,
                option_agreeing: 0,
                pre_check_meets_rule: true,
                option_meets_rule: false,
            }
        );
    }

    /// Write `toml` as the project's `devflow.toml`.
    fn write_toml(root: &Path, toml: &str) {
        std::fs::write(root.join("devflow.toml"), toml).unwrap();
    }

    #[test]
    fn a_proposal_is_measured_with_the_explicit_thresholds_of_devflow_toml() {
        let events = labels_of(
            &[(20, 0.95, 0.9, option_a()), (3, 0.4, 0.92, own_words())],
            MODEL,
        );
        let (_dir, root) = project();
        write_events(&root, &events);
        write_toml(
            &root,
            "[auto_answer]\nenabled = true\npre_check_threshold = 0.4\n",
        );
        let pinned = crate::config::auto_answer_config_to(&root, &mut std::io::sink());
        assert_eq!(InForce::of(&pinned).explicit_pre_check_threshold, Some(0.4));
        assert_eq!(prepare_proposal(&root, &pinned).unwrap(), None);

        let (_control_dir, control) = project();
        write_events(&control, &events);
        write_toml(&control, "[auto_answer]\nenabled = true\n");
        let free = crate::config::auto_answer_config_to(&control, &mut std::io::sink());
        let proposal = prepare_proposal(&control, &free).unwrap().unwrap();
        assert_eq!(proposal.threshold, Some(0.9));
        assert_eq!(proposal.pre_check_threshold, Some(0.95));
    }

    /// A project with 40 labels at accept 0.40 / top 0.99 and a pending
    /// proposal P1 at pre-check 0.50, option 0.99, under a `devflow.toml`
    /// that sets no threshold.
    fn a_project_with_pending_p1() -> (TempDir, PathBuf) {
        let (dir, root) = project();
        write_toml(&root, "[auto_answer]\nenabled = true\n");
        write_events(&root, &labels_of(&[(40, 0.40, 0.99, option_a())], MODEL));
        let p1 = thresholds_at(MODEL, 0.50, 0.99);
        std::fs::write(
            calibration_path(&root),
            format!("{}\n", proposal_line(&p1).unwrap()),
        )
        .unwrap();
        (dir, root)
    }

    /// Append the operator's approval of `proposal_id` in the Plan 08 format.
    fn approve(root: &Path, proposal_id: &str) {
        let line = json!({"v": 1, "record": "approval", "proposal_id": proposal_id,
                          "ts": 2, "approved_by": "op"});
        let mut text = std::fs::read_to_string(calibration_path(root)).unwrap();
        text.push_str(&format!("{line}\n"));
        std::fs::write(calibration_path(root), text).unwrap();
    }

    fn holds_proposal(root: &Path, proposal_id: &str) -> bool {
        history_lines(root)
            .iter()
            .any(|line| line["proposal_id"] == proposal_id)
    }

    #[test]
    fn a_proposal_prepared_before_an_approval_past_its_cap_is_not_written() {
        let resolve =
            |root: &Path| crate::config::auto_answer_config_to(root, &mut std::io::sink());
        let (_dir, root) = a_project_with_pending_p1();
        let p2 = prepare_proposal(&root, &resolve(&root)).unwrap().unwrap();
        assert_eq!(p2.proposed(), thresholds(0.40, 0.99), "{p2:?}");

        approve(&root, FIRST_ID);
        let refusal = commit_proposal(&root, &p2)
            .expect_err("P2 was written past the cap")
            .to_string();
        assert!(refusal.contains("by more than 0.05"), "{refusal}");
        assert!(refusal.contains("nothing was written"), "{refusal}");
        assert!(!holds_proposal(&root, &p2.proposal_id));

        let (_control_dir, control) = a_project_with_pending_p1();
        let p2 = prepare_proposal(&control, &resolve(&control))
            .unwrap()
            .unwrap();
        assert!(commit_proposal(&control, &p2).unwrap(), "P2 was refused");
        assert!(holds_proposal(&control, &p2.proposal_id));
    }

    /// Run `record_if_due` with the configuration resolved before any
    /// approval while the test holds the lock; once the writer is known to
    /// be waiting, `during_wait` runs, then the lock is released.
    fn record_if_due_while_the_lock_is_held(
        root: &Path,
        during_wait: impl FnOnce(&Path),
    ) -> std::io::Result<Option<Proposal>> {
        let stale = crate::config::auto_answer_config_to(root, &mut std::io::sink());
        let lock = hold_calibration_lock(root);
        let root_writer = root.to_path_buf();
        let writer = std::thread::spawn(move || record_if_due(&root_writer, &stale));
        wait_until_a_writer_waits_on(root);
        during_wait(root);
        drop(lock);
        writer.join().unwrap()
    }

    /// An approval appended while `record_if_due` waits on the lock moves the
    /// reference its cap counts from; the proposal measured before it now
    /// loosens past the cap and is refused, so a threshold read taken before
    /// the lock would miss it (D-05).
    #[test]
    fn record_if_due_with_a_pre_approval_config_refuses_past_the_cap() {
        let (_dir, root) = a_project_with_pending_p1();
        let refusal = record_if_due_while_the_lock_is_held(&root, |root| approve(root, FIRST_ID))
            .expect_err("a proposal past the cap was written")
            .to_string();
        assert!(refusal.contains("by more than 0.05"), "{refusal}");
        assert!(refusal.contains("nothing was written"), "{refusal}");
        assert_eq!(history_lines(&root).len(), 2, "{:?}", history_lines(&root));
    }

    /// With nothing changed during the wait, the same sequence appends the
    /// proposal.
    #[test]
    fn record_if_due_with_a_pre_approval_config_appends_when_nothing_changes() {
        let (_dir, root) = a_project_with_pending_p1();
        let appended = record_if_due_while_the_lock_is_held(&root, |_| {}).unwrap();
        assert!(appended.is_some(), "the proposal was not appended");
        assert_eq!(history_lines(&root).len(), 2, "{:?}", history_lines(&root));
    }

    /// A `devflow.toml` pin added after a proposal was measured refuses the
    /// write under the lock, and the refusal says so (#428). The pin changes
    /// after the writer is known to be waiting on the lock, so a threshold
    /// read taken before the lock would miss it (D-05).
    #[test]
    fn a_pin_changed_while_the_writer_waits_on_the_lock_refuses_the_proposal() {
        let (_dir, root, proposal) = a_project_with_a_prepared_proposal();
        let lock = hold_calibration_lock(&root);
        let root_writer = root.clone();
        let writer = std::thread::spawn(move || commit_proposal(&root_writer, &proposal));
        wait_until_a_writer_waits_on(&root);
        write_toml(&root, "[auto_answer]\nenabled = true\nthreshold = 0.95\n");
        drop(lock);
        let refusal = writer
            .join()
            .unwrap()
            .expect_err("a proposal measured without the pin was written")
            .to_string();
        assert!(
            refusal.contains("the devflow.toml thresholds changed"),
            "{refusal}"
        );
        assert!(refusal.contains("nothing was written"), "{refusal}");
        assert!(!calibration_path(&root).exists(), "a history was written");
    }

    /// With the pins as they were when the proposal was measured, the write
    /// goes ahead.
    #[test]
    fn a_proposal_whose_pins_are_unchanged_is_appended() {
        let (_dir, root, proposal) = a_project_with_a_prepared_proposal();
        assert!(commit_proposal(&root, &proposal).unwrap(), "refused");
        let lines = history_lines(&root);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["proposal_id"], proposal.proposal_id.as_str());
    }

    /// A refusal caused by the read under the lock names that read's own
    /// warning, not the bare skip reason of the default config it fell back
    /// to (#428).
    #[test]
    fn a_refusal_names_the_locked_reads_parse_error() {
        let (_dir, root, proposal) = a_project_with_a_prepared_proposal();
        write_toml(&root, "[auto_answer\n");
        let refusal = commit_proposal(&root, &proposal)
            .expect_err("a proposal was written over an unparsable devflow.toml")
            .to_string();
        assert!(
            refusal.contains("lock (auto-answer is off; "),
            "the skip reason leads: {refusal}"
        );
        assert!(refusal.contains("devflow.toml does not parse"), "{refusal}");
        assert!(!calibration_path(&root).exists(), "a history was written");
    }

    /// A warning that does not explain the skip is appended to the skip
    /// reason, never put in its place.
    #[test]
    fn a_skip_refusal_keeps_its_reason_beside_an_unrelated_warning() {
        let (_dir, root) = project();
        write_toml(
            &root,
            "[triage]\nenabled = true\n[auto_answer]\nenabled = false\n",
        );
        let refusal = in_force_now_explained(&root, MODEL)
            .expect_err("auto-answer is off, so nothing is in force");
        assert!(
            refusal.starts_with("auto-answer is off; "),
            "the skip reason was dropped: {refusal}"
        );
        assert!(
            refusal.contains("the [triage] table is ignored"),
            "the warning was dropped: {refusal}"
        );
    }

    /// A project with 20 agreeing labels under an enabled `[auto_answer]`
    /// table, and the proposal prepared there before the lock.
    fn a_project_with_a_prepared_proposal() -> (TempDir, PathBuf, Proposal) {
        let (dir, root) = project();
        write_toml(&root, "[auto_answer]\nenabled = true\n");
        write_events(&root, &agreeing_labels(0, 20));
        let config = crate::config::auto_answer_config_to(&root, &mut std::io::sink());
        let proposal = prepare_proposal(&root, &config)
            .unwrap()
            .expect("a proposal is due");
        (dir, root, proposal)
    }

    /// The thresholds in force are resolved again under the lock; a
    /// devflow.toml that no longer parses refuses the write (DR-3).
    #[test]
    fn a_proposal_is_not_written_when_devflow_toml_breaks_before_the_lock() {
        let (_dir, root, proposal) = a_project_with_a_prepared_proposal();
        write_toml(&root, "[auto_answer\n");
        let error = commit_proposal(&root, &proposal)
            .expect_err("a proposal was written over an unparsable devflow.toml")
            .to_string();
        assert!(
            error.contains("could not be resolved again under the calibration lock"),
            "{error}"
        );
        assert!(!calibration_path(&root).exists(), "a history was written");

        let (_control_dir, control, proposal) = a_project_with_a_prepared_proposal();
        assert!(
            commit_proposal(&control, &proposal).unwrap(),
            "control: refused"
        );
    }

    /// A devflow.toml switched to another model before the lock refuses the
    /// write: the proposal was measured for the model configured before
    /// (DR-3).
    #[test]
    fn a_proposal_is_not_written_after_the_model_changes_before_the_lock() {
        let (_dir, root, proposal) = a_project_with_a_prepared_proposal();
        write_toml(
            &root,
            "[auto_answer]\nenabled = true\nmodel = \"jev-1.15.0\"\n",
        );
        let error = commit_proposal(&root, &proposal)
            .expect_err("a proposal was written for another model")
            .to_string();
        assert!(error.contains("another model"), "{error}");
        assert!(!calibration_path(&root).exists(), "a history was written");
    }

    /// The rule gives (0.40, 0.95) at 38 of 40; at the explicit pre-check
    /// 0.60 only the 20 labels at accept 0.99 remain, 18 of them agreeing.
    #[test]
    fn an_explicit_key_pins_the_pair_the_other_is_measured_at() {
        let window = window_with(
            &[
                (18, 0.99, 0.95, option_a()),
                (2, 0.99, 0.95, option_b()),
                (20, 0.4, 0.95, option_a()),
            ],
            &config(),
        );

        let proposal = proposal_of(assess(&window, &InForce::of(&config())));
        assert_eq!(proposal.proposed(), thresholds(0.4, 0.95), "{proposal:?}");

        assert_eq!(
            assess(&window, &pinned(None, Some(0.60))),
            Assessment::Held {
                pre_check: 0.6,
                option: 0.95,
                pre_check_answered: 20,
                pre_check_agreeing: 20,
                option_answered: 20,
                option_agreeing: 18,
                pre_check_meets_rule: true,
                option_meets_rule: false,
            }
        );
    }

    #[test]
    fn a_proposal_records_the_explicit_thresholds_it_was_measured_with() {
        let window = window_of(&window_21_2_17(), &config());

        let proposal = proposal_of(assess(&window, &pinned(None, Some(0.99))));

        assert_eq!(proposal.proposed(), thresholds(0.99, 0.95), "{proposal:?}");
        assert_eq!(proposal.proposed_option, counts(0.95, 21, 21));
        assert_eq!(proposal.bounded_by, vec!["option_cap", "option_floor"]);
        let line: Value = serde_json::from_str(&proposal_line(&proposal).unwrap()).unwrap();
        assert_eq!(line["explicit_pre_check_threshold"], json!(0.99), "{line}");
        assert_eq!(line.get("explicit_threshold"), Some(&Value::Null), "{line}");
    }

    #[test]
    fn exceeds_cap_counts_from_the_reference_it_is_given() {
        let loose = thresholds_at(MODEL, 0.40, 0.99);
        let high = in_force(Some(0.99), Some(0.50));

        assert_eq!(exceeds_cap(&loose, &in_force(Some(0.92), Some(0.37))), None);
        assert_eq!(exceeds_cap(&loose, &high), Some("pre-check"));
        let high_pinned = InForce {
            explicit_pre_check_threshold: Some(0.5),
            ..high
        };
        assert_eq!(exceeds_cap(&loose, &high_pinned), None);
        let option_low = thresholds_at(MODEL, 0.40, 0.93);
        assert_eq!(
            exceeds_cap(&option_low, &in_force(Some(0.99), Some(0.37))),
            Some("option")
        );
        assert_eq!(exceeds_cap(&proposal_at(MODEL, 20, FIRST_ID), &high), None);
        let at_floors = thresholds_at(UNMEASURED_MODEL, 0.30, 0.90);
        assert_eq!(exceeds_cap(&at_floors, &in_force(None, None)), None);
        let default_at_floors = thresholds_at(MODEL, 0.30, 0.90);
        assert_eq!(
            exceeds_cap(&default_at_floors, &in_force(None, None)),
            Some("pre-check")
        );
    }

    #[test]
    fn a_proposal_whose_pair_contradicts_its_pins_is_unreadable() {
        let (_dir, root) = project();
        let pinned_pre = |id: &str, pre_check: f64| Proposal {
            proposal_id: id.to_string(),
            explicit_pre_check_threshold: Some(0.4),
            ..thresholds_at(MODEL, pre_check, 0.9)
        };
        let consistent_pin = pinned_pre(FIRST_ID, 0.4);
        let contradicted_pre = pinned_pre("00000000000000b1", 0.95);
        let contradicted_option = Proposal {
            proposal_id: "00000000000000b2".to_string(),
            explicit_threshold: Some(0.95),
            ..thresholds_at(MODEL, 0.4, 0.9)
        };
        let escalate = Proposal {
            explicit_threshold: Some(0.95),
            ..proposal_at(MODEL, 20, SECOND_ID)
        };
        let lines: Vec<String> = [
            consistent_pin,
            contradicted_pre,
            contradicted_option,
            escalate,
        ]
        .iter()
        .map(|proposal| proposal_line(proposal).unwrap())
        .collect();
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::write(calibration_path(&root), lines.join("\n") + "\n").unwrap();

        let history = read_history(&root).unwrap();

        let ids: Vec<&str> = history
            .proposals
            .iter()
            .map(|proposal| proposal.proposal_id.as_str())
            .collect();
        assert_eq!(ids, vec![FIRST_ID, SECOND_ID]);
        assert_eq!(history.unreadable_lines, 2);
    }

    /// `[auto_answer]` on with `keys`, written to `root`'s devflow.toml.
    fn write_config(root: &Path, keys: &str) {
        std::fs::write(
            root.join("devflow.toml"),
            format!("[auto_answer]\nenabled = true\n{keys}"),
        )
        .unwrap();
    }

    /// 20 labels at accept 0.30 / top 0.90 scored by an unmeasured model:
    /// config leaves both keys unmeasured and the first proposal is bounded
    /// only by the floors (R2-C4).
    #[test]
    fn an_unmeasured_models_first_proposal_is_bounded_only_by_the_floors() {
        let groups = [(20, 0.30, 0.90, option_a())];
        let (_dir, root) = project();
        write_events(&root, &labels_of(&groups, UNMEASURED_MODEL));
        write_config(&root, &format!("model = \"{UNMEASURED_MODEL}\"\n"));
        let config = crate::config::auto_answer_config(&root);
        assert_eq!(config.threshold, None);
        assert_eq!(config.pre_check_threshold, None);
        assert_eq!(config.threshold_source, ThresholdSource::Unmeasured);
        assert_eq!(config.pre_check_source, ThresholdSource::Unmeasured);

        let proposal = prepare_proposal(&root, &config).unwrap();
        let proposal = proposal.expect("the floors leave a proposal");
        assert_eq!(proposal.threshold, Some(0.9), "{proposal:?}");
        assert_eq!(proposal.pre_check_threshold, Some(0.3), "{proposal:?}");
        assert!(proposal.bounded_by.is_empty(), "{proposal:?}");

        // The default model is capped from its default 0.37 and held.
        let (_measured_dir, measured) = project();
        write_events(&measured, &labels_of(&groups, auto_answer::DEFAULT_MODEL));
        write_config(&measured, "");
        let config = crate::config::auto_answer_config(&measured);
        assert_eq!(prepare_proposal(&measured, &config).unwrap(), None);
    }

    // --- Calibration epochs (#386, R1-C2) ---

    /// `count` questions from `first`, scored by `model` at 0.99/0.99 for
    /// `a` and answered `a` by the operator.
    fn agreeing_labels_by(model: &str, first: usize, count: usize) -> Vec<Value> {
        (first..first + count)
            .flat_map(|n| {
                let qid = format!("q{n}");
                let ts = 10 * n as u64 + 1;
                [
                    asked_with(&qid, ts, "auto_answer", scores(0.99, 0.99, model)),
                    answered(&qid, ts + 1, option_a(), "op"),
                ]
            })
            .collect()
    }

    /// Auto-answer on with the default thresholds for `model`.
    fn config_for(model: &str) -> AutoAnswerConfig {
        AutoAnswerConfig {
            model: model.to_string(),
            ..config()
        }
    }

    #[test]
    fn one_model_has_one_epoch() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 5));

        assert_eq!(current_epoch(&root, MODEL).unwrap(), None);
    }

    /// 25 labels scored by A, then 3 scored by B.
    #[test]
    fn a_model_change_starts_a_new_epoch() {
        let (_dir, root) = project();
        let mut events = agreeing_labels_by(MODEL, 0, 25);
        events.extend(agreeing_labels_by(UNMEASURED_MODEL, 25, 3));
        write_events(&root, &events);

        assert_eq!(
            current_epoch(&root, UNMEASURED_MODEL).unwrap().as_deref(),
            Some("241:q24")
        );
        let window_b = window(&root, &config_for(UNMEASURED_MODEL)).unwrap();
        assert_eq!(window_b.labels.len(), 3);
        assert_eq!(window_b.labels_total, 3);
        assert_eq!(window_b.epoch.as_deref(), Some("241:q24"));
        assert!(!due(&window_b, &CalibrationHistory::default()));

        // For A, the boundary is B's last question and its window is empty.
        assert_eq!(
            current_epoch(&root, MODEL).unwrap().as_deref(),
            Some("271:q27")
        );
        let window_a = window(&root, &config()).unwrap();
        assert_eq!(window_a.labels_total, 0, "{:?}", label_ids(&window_a));
    }

    #[test]
    fn a_question_asked_before_the_change_is_not_a_label_after_it() {
        let first = [
            asked_with("q1", 1, "auto_answer", scores(0.99, 0.99, MODEL)),
            answered("q1", 2, option_a(), "agent:pi"),
        ];
        let other_model = asked_with(
            "q2",
            11,
            "auto_answer",
            scores(0.99, 0.99, UNMEASURED_MODEL),
        );
        let override_q1 = overridden("q1", 21, option_b(), "op");

        let mut events = first.to_vec();
        events.extend([other_model, override_q1.clone()]);
        let window = window_of(&events, &config());
        assert!(
            !label_ids(&window).contains(&"events:q1"),
            "{:?}",
            label_ids(&window)
        );

        // Without the other model's question, the override is A's label.
        let mut events = first.to_vec();
        events.push(override_q1);
        let window = window_of(&events, &config());
        assert_eq!(label_ids(&window), vec!["events:q1"]);
    }

    /// Write `proposals` to `root`'s calibration history.
    fn write_proposals(root: &Path, proposals: &[Proposal]) {
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        let text: String = proposals
            .iter()
            .map(|proposal| format!("{}\n", proposal_line(proposal).unwrap()))
            .collect();
        std::fs::write(calibration_path(root), text).unwrap();
    }

    #[test]
    fn the_first_proposal_of_an_epoch_is_due_at_its_twentieth_label() {
        let (_dir, root) = project();
        write_proposals(&root, &[proposal_at(MODEL, 200, FIRST_ID)]);
        let other_model = asked_with("q0", 1, "auto_answer", scores(0.99, 0.99, UNMEASURED_MODEL));
        let mut events = vec![other_model];
        events.extend(agreeing_labels_by(MODEL, 1, 19));
        write_events(&root, &events);

        assert_eq!(record_if_due(&root, &config()).unwrap(), None);
        assert_eq!(history_lines(&root).len(), 1);

        events.extend(agreeing_labels_by(MODEL, 20, 1));
        write_events(&root, &events);
        let proposal = record_if_due(&root, &config()).unwrap();
        let proposal = proposal.expect("the 20th label of the epoch writes a proposal");
        assert_eq!(proposal.epoch.as_deref(), Some("1:q0"));
        assert_eq!(proposal.labels_total, 20);
        let lines = history_lines(&root);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1]["epoch"], "1:q0", "{}", lines[1]);
    }

    #[test]
    fn a_proposal_from_an_earlier_epoch_is_not_pending() {
        let (_dir, root) = project();
        let mut events = agreeing_labels_by(MODEL, 0, 1);
        events.extend(agreeing_labels_by(UNMEASURED_MODEL, 1, 1));
        events.extend(agreeing_labels_by(MODEL, 2, 1));
        write_events(&root, &events);
        let current = current_epoch(&root, MODEL).unwrap();
        let earlier = proposal_at(MODEL, 20, FIRST_ID);

        let unapproved = history_of(vec![earlier.clone()], Vec::new());
        assert_eq!(pending(&unapproved, MODEL, current.as_deref()), None);
        let approved_earlier = history_of(vec![earlier], vec![approval_of(FIRST_ID)]);
        assert_eq!(approved(&approved_earlier, MODEL, current.as_deref()), None);

        // In its own epoch the same proposal is pending, then approved.
        assert!(pending(&unapproved, MODEL, None).is_some());
        assert!(approved(&approved_earlier, MODEL, None).is_some());
    }

    #[test]
    fn an_unreadable_event_log_has_no_epoch() {
        let (_dir, root) = project();
        std::fs::create_dir_all(root.join(".devflow").join("events.jsonl")).unwrap();
        assert!(current_epoch(&root, auto_answer::DEFAULT_MODEL).is_err());

        let (_empty_dir, empty) = project();
        assert_eq!(
            current_epoch(&empty, auto_answer::DEFAULT_MODEL).unwrap(),
            None
        );
    }

    /// Append `text` to the project's event log as it stands.
    fn append_raw(root: &Path, text: &str) {
        let path = root.join(".devflow").join("events.jsonl");
        let mut log = std::fs::read_to_string(&path).unwrap();
        log.push_str(text);
        std::fs::write(path, log).unwrap();
    }

    #[test]
    fn an_unreadable_event_line_is_an_error_for_the_epoch() {
        let (_dir, root) = project();
        write_events(&root, &agreeing_labels(0, 20));
        append_raw(&root, r#"{"v":1,"ts":5,"phase":54,"event":"question_ask"#);

        let expected = "1 unreadable line(s) in .devflow/events.jsonl (line 41)";
        let epoch = current_epoch(&root, MODEL);
        assert_eq!(
            epoch.as_ref().map_err(ToString::to_string).err().as_deref(),
            Some(expected),
            "{epoch:?}"
        );
        let torn = window(&root, &config());
        assert_eq!(
            torn.as_ref().map_err(ToString::to_string).err().as_deref(),
            Some(expected),
            "{torn:?}"
        );

        let (_intact_dir, intact) = project();
        write_events(&intact, &agreeing_labels(0, 20));
        assert!(current_epoch(&intact, MODEL).is_ok());
        assert!(window(&intact, &config()).is_ok());
    }

    #[test]
    fn an_unreadable_event_line_is_named_by_its_line_number() {
        let torn = r#"{"v":1,"ts":5,"phase":54,"event":"question_ask"#;
        // Ten questions are twenty event lines: a scored ask and its answer.
        let events = agreeing_labels(0, 10);
        let lines = |events: &[Value]| -> String {
            events.iter().map(|event| format!("{event}\n")).collect()
        };

        let (_dir, root) = project();
        write_events(&root, &events);
        let after = agreeing_labels(10, 1)[0].to_string();
        append_raw(&root, &format!("{torn}\n{after}\n"));
        let one = current_epoch(&root, MODEL);
        assert_eq!(
            one.as_ref().map_err(ToString::to_string).err().as_deref(),
            Some("1 unreadable line(s) in .devflow/events.jsonl (line 21)"),
            "{one:?}"
        );

        let (_two_dir, two) = project();
        write_events(&two, &events[..2]);
        append_raw(&two, &format!("{torn}\n{}", lines(&events[2..19])));
        append_raw(&two, &format!("{torn}\n{}", lines(&events[19..])));
        let both = current_epoch(&two, MODEL);
        assert_eq!(
            both.as_ref().map_err(ToString::to_string).err().as_deref(),
            Some("2 unreadable line(s) in .devflow/events.jsonl (lines 3, 21)"),
            "{both:?}"
        );
    }

    #[test]
    fn unreadable_line_numbers_past_five_are_elided() {
        assert_eq!(named_lines(&[1, 2, 3, 4, 5]), "lines 1, 2, 3, 4, 5");
        assert_eq!(named_lines(&[1, 2, 3, 4, 5, 6]), "lines 1, 2, 3, 4, 5, …");
    }

    /// A project whose approved proposal P (no epoch) sets pre-check 0.40
    /// and option 0.95 for [`MODEL`], with 20 labels by [`MODEL`], one
    /// question scored by `jev-1.15.0`, then 20 more labels by [`MODEL`].
    /// `torn` cuts that question's line before its closing brace.
    fn a_project_with_a_model_change(torn: bool) -> (TempDir, PathBuf) {
        let (dir, root) = project();
        write_toml(&root, "[auto_answer]\nenabled = true\n");
        write_events(&root, &agreeing_labels(0, 20));
        let p = thresholds_at(MODEL, 0.40, 0.95);
        std::fs::write(
            calibration_path(&root),
            format!("{}\n", proposal_line(&p).unwrap()),
        )
        .unwrap();
        approve(&root, &p.proposal_id);
        let change = asked_with("qB", 300, "auto_answer", scores(0.99, 0.99, "jev-1.15.0"));
        let line = change.to_string();
        let line = if torn { &line[..line.len() - 1] } else { &line };
        append_raw(&root, &format!("{line}\n"));
        let after: String = agreeing_labels(40, 20)
            .iter()
            .map(|event| format!("{event}\n"))
            .collect();
        append_raw(&root, &after);
        (dir, root)
    }

    #[test]
    fn a_torn_line_cannot_revive_an_earlier_approval() {
        let (_dir, root) = a_project_with_a_model_change(true);
        let mut sink = Vec::new();
        let config = crate::config::auto_answer_config_to(&root, &mut sink);
        let unavailable = ThresholdSource::Unavailable {
            reason: auto_answer::UNAVAILABLE_EVENT_LOG,
        };
        assert_eq!(config.threshold, None, "{config:?}");
        assert_eq!(config.pre_check_threshold, None, "{config:?}");
        assert_eq!(config.threshold_source, unavailable);
        assert_eq!(config.pre_check_source, unavailable);
        let warning = String::from_utf8(sink).unwrap();
        assert!(warning.contains("1 unreadable line(s)"), "{warning}");

        let (_intact_dir, intact) = a_project_with_a_model_change(false);
        let config = crate::config::auto_answer_config_to(&intact, &mut std::io::sink());
        assert_eq!(config.threshold, Some(0.92), "{config:?}");
        assert_eq!(config.threshold_source, ThresholdSource::Default);
    }
}
