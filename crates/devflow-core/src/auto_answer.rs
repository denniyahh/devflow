//! Auto-answer (Jev, TRIAGE-01): whether a question an agent asks can be
//! answered from how the operator answered earlier ones.
//!
//! One Jev request per question carries two questions (D-24): `accept`, a
//! noul on whether the operator would take an offered option as offered, and
//! `pick`, a choice over the offered option ids. A question is decided only
//! when `accept` reaches the pre-check threshold AND the probability of the
//! named choice reaches the option threshold; both comparisons are `>=`.
//! Everything else escalates to the operator.
//!
//! This module is pure: it builds the request, parses the response and
//! applies the rule. The HTTP call and the event writes live with the caller.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::phase_id::PhaseId;
use crate::question::{QuestionKind, QuestionOption, QuestionSpec};

/// The `answered_by` value of a question auto-answer decided (D-12).
pub const AUTO_ANSWERER: &str = "auto:jev";

/// The Jev model asked when `[auto_answer] model` is absent. A versioned id, not
/// the moving `jev-latest` alias, so a threshold measured against one model
/// is applied to that model. It is the model [`DEFAULT_THRESHOLD`] and
/// [`DEFAULT_PRE_CHECK_THRESHOLD`] were measured for, and the only one they
/// are in force for.
pub const DEFAULT_MODEL: &str = "jev-1.14.0";

/// The request timeout when `[auto_answer] timeout_secs` is absent (the SDK's
/// per-operation default).
pub const DEFAULT_TIMEOUT_SECS: u64 = 10;

/// The option threshold when `[auto_answer] threshold` is absent and `model`
/// is [`DEFAULT_MODEL`]: the value the Phase 54 measurement chose for that
/// model (54-BAKEOFF.md, D-07). Another model gets no default (R1-C2).
pub const DEFAULT_THRESHOLD: Option<f64> = Some(0.92);

/// The pre-check threshold when `[auto_answer] pre_check_threshold` is absent
/// and `model` is [`DEFAULT_MODEL`]: the value the Phase 54 measurement chose
/// for that model (54-BAKEOFF.md, D-07). Another model gets no default (R1-C2).
pub const DEFAULT_PRE_CHECK_THRESHOLD: Option<f64> = Some(0.37);

/// The share of would-decide questions sent to the operator anyway when
/// `[auto_answer] audit_rate` is absent: 10% (D-18).
pub const DEFAULT_AUDIT_RATE: f64 = 0.1;

/// 2^-53: scales the top 53 bits of a hash into [0, 1).
const DRAW_SCALE: f64 = 1.0 / (1u64 << 53) as f64;

/// How far a 64-bit hash is shifted to keep its top 53 bits.
const DRAW_SHIFT: u32 = 64 - 53;

/// The instructions of the `accept` question.
const ACCEPT_INSTRUCTIONS: &str = "Would the operator accept one of the offered `options` as \
     offered, rather than answering `question` in their own words? Use `precedents` as evidence \
     of how this operator answers.";

/// The instructions of the `pick` question.
const PICK_INSTRUCTIONS: &str = "Which offered option would this operator choose for \
     `question`, given `context` and how they answered `precedents`?";

/// How far the offered options' probabilities may sum from 1 and still be a
/// complete distribution: per-value rounding over up to
/// [`crate::question::MAX_OPTIONS`] values.
pub const PROBABILITY_SUM_TOLERANCE: f64 = 0.01;

/// The longest question-side option id or path key a fallback detail
/// repeats. A detail repeats no value the response supplied.
const DETAIL_VALUE_MAX_CHARS: usize = 64;

/// How auto-answer is configured for a project (`devflow.toml` `[auto_answer]`).
///
/// A threshold of `None` means escalate every question.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AutoAnswerConfig {
    /// Whether auto-answer runs at all.
    pub enabled: bool,
    /// The least `probabilities[choice]` that decides.
    pub threshold: Option<f64>,
    /// The least `accept` score that lets the choice be considered.
    pub pre_check_threshold: Option<f64>,
    /// The Jev model id sent and expected back.
    pub model: String,
    /// How long one Jev request may take.
    pub timeout: Duration,
    /// Phases whose recorded answers are not used as precedents (D-23).
    pub exclude_label_phases: Vec<PhaseId>,
    /// The share of questions auto-answer would decide that go to the
    /// operator anyway, so its accuracy keeps being measured (D-18).
    pub audit_rate: f64,
    /// Where [`AutoAnswerConfig::threshold`] came from (D-17).
    pub threshold_source: ThresholdSource,
    /// Where [`AutoAnswerConfig::pre_check_threshold`] came from (D-17).
    pub pre_check_source: ThresholdSource,
    /// When set, score and record every question and decide none, escalating
    /// with this reason, so the calibration window can refill (OQ1 outcome c).
    pub shadow_scoring: Option<EscalateReason>,
    /// A `devflow.toml` value was invalid and forced escalate-all; calibration
    /// does not run while it is set (R1-C7).
    pub config_error: bool,
}

/// Why a threshold key has no value: a `devflow.toml` value forced
/// escalate-all. Status prints it.
pub const UNAVAILABLE_CONFIG_ERROR: &str = "devflow.toml [auto_answer] has an error";

/// Why a threshold key has no value: the calibration history could not be
/// read, so which calibration was approved is unknown. Status prints it.
pub const UNAVAILABLE_HISTORY: &str = "the calibration history is unreadable";

/// Why a threshold key has no value: the event log could not be read, so
/// the model's calibration epoch, and with it which approval may apply, is
/// unknown. Status prints it.
pub const UNAVAILABLE_EVENT_LOG: &str = "the event log is unreadable";

/// Where a threshold in force came from (D-17): an explicit `devflow.toml`
/// key wins, else the latest approved calibration for the model, else the
/// code default when the model is [`DEFAULT_MODEL`], else no value.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThresholdSource {
    /// The code default.
    Default,
    /// The key in `devflow.toml` `[auto_answer]`.
    Explicit,
    /// The approved calibration proposal `proposal_id`.
    Calibrated {
        /// The approved proposal's id.
        proposal_id: String,
    },
    /// No value is in force, for `reason`.
    Unavailable {
        /// Why the key has no value.
        reason: &'static str,
    },
    /// No value is in force: the configured model is not the one the code
    /// defaults were measured for, and no explicit key or approved
    /// calibration sets one (R1-C2).
    Unmeasured,
}

impl ThresholdSource {
    /// The source as status prints it.
    pub fn label(&self) -> String {
        match self {
            ThresholdSource::Default => "default".to_string(),
            ThresholdSource::Explicit => "devflow.toml".to_string(),
            ThresholdSource::Calibrated { proposal_id } => format!("calibration {proposal_id}"),
            ThresholdSource::Unavailable { reason } => format!("not in force ({reason})"),
            ThresholdSource::Unmeasured => "not measured for this model".to_string(),
        }
    }
}

impl Default for AutoAnswerConfig {
    /// Auto-answer off, every value at its default (D-09).
    fn default() -> Self {
        AutoAnswerConfig {
            enabled: false,
            ..AutoAnswerConfig::with_thresholds(DEFAULT_THRESHOLD, DEFAULT_PRE_CHECK_THRESHOLD)
        }
    }
}

impl AutoAnswerConfig {
    /// An enabled configuration with the given thresholds and every other
    /// value at its default.
    pub fn with_thresholds(threshold: Option<f64>, pre_check_threshold: Option<f64>) -> Self {
        AutoAnswerConfig {
            enabled: true,
            threshold,
            pre_check_threshold,
            model: DEFAULT_MODEL.to_string(),
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            exclude_label_phases: Vec::new(),
            audit_rate: DEFAULT_AUDIT_RATE,
            threshold_source: ThresholdSource::Default,
            pre_check_source: ThresholdSource::Default,
            shadow_scoring: None,
            config_error: false,
        }
    }
}

/// An earlier question and how the operator answered it, sent to Jev as
/// evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct Precedent {
    /// The earlier question.
    pub question: String,
    /// The options it offered.
    pub options: Vec<QuestionOption>,
    /// How the operator answered it.
    pub answer: PrecedentAnswer,
}

/// How the operator answered a precedent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PrecedentAnswer {
    /// The operator chose an offered option.
    Option { option_id: String },
    /// The operator answered in their own words.
    OwnWords { text: String },
}

/// The scores one Jev response gave a question.
#[derive(Debug, Clone, PartialEq)]
pub struct JevScores {
    /// The `accept` noul: the probability the operator takes an offered option.
    pub accept: f64,
    /// The option Jev named in `pick.choice`.
    pub top_option: String,
    /// `pick.probabilities[choice]`.
    pub top_probability: f64,
    /// The model that answered.
    pub model: String,
}

/// Why a question went to the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EscalateReason {
    /// A `blocking-human` question is never scored (D-08).
    BlockingHuman,
    /// A threshold is unset, so every question escalates (D-07).
    NoThreshold,
    /// `accept` is below the pre-check threshold.
    PreCheckBelowThreshold,
    /// `probabilities[choice]` is below the option threshold.
    TopProbabilityBelowThreshold,
    /// The question has one option: the sum check forces its probability to
    /// at least 0.99, so only `accept` would decide it.
    SingleOption,
    /// An approved calibration proposed escalate-all: every question is
    /// scored and recorded, and none is decided (OQ1 outcome c).
    CalibratedEscalateAll,
    /// The configured model is not the one the code defaults were measured
    /// for and has no explicit or approved thresholds: every question is
    /// scored and escalated so the calibration window can fill (R1-C2).
    UnmeasuredModel,
    /// The question's text or an option label is empty once the
    /// recommendation is removed, or an option id carries a recommendation,
    /// so the question cannot be sent to Jev (D-02).
    NotSendable,
}

impl EscalateReason {
    /// The stable name recorded in events.
    pub fn as_str(self) -> &'static str {
        match self {
            EscalateReason::BlockingHuman => "blocking_human",
            EscalateReason::NoThreshold => "no_threshold",
            EscalateReason::PreCheckBelowThreshold => "pre_check_below_threshold",
            EscalateReason::TopProbabilityBelowThreshold => "top_probability_below_threshold",
            EscalateReason::SingleOption => "single_option",
            EscalateReason::CalibratedEscalateAll => "calibrated_escalate_all",
            EscalateReason::UnmeasuredModel => "unmeasured_model",
            EscalateReason::NotSendable => "not_sendable",
        }
    }
}

/// Why auto-answer could not score a question; the question goes to the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FallbackReason {
    /// No API key is configured.
    NoApiKey,
    /// The configured endpoint is not an allowed host.
    EndpointRefused,
    /// The endpoint could not be reached.
    Unreachable,
    /// The request took longer than the configured timeout.
    Timeout,
    /// The endpoint answered with a non-success status.
    HttpStatus,
    /// The response is not a complete, well-formed answer.
    Unparsable,
    /// The response names a model other than the configured one.
    ModelMismatch,
    /// The ask's time budget was spent before auto-answer could answer.
    AskBudgetSpent,
    /// The decision could not be recorded in the event log.
    LedgerUnwritable,
}

impl FallbackReason {
    /// The stable name recorded in events.
    pub fn as_str(self) -> &'static str {
        match self {
            FallbackReason::NoApiKey => "no_api_key",
            FallbackReason::EndpointRefused => "endpoint_refused",
            FallbackReason::Unreachable => "unreachable",
            FallbackReason::Timeout => "timeout",
            FallbackReason::HttpStatus => "http_status",
            FallbackReason::Unparsable => "unparsable",
            FallbackReason::ModelMismatch => "model_mismatch",
            FallbackReason::AskBudgetSpent => "ask_budget_spent",
            FallbackReason::LedgerUnwritable => "ledger_unwritable",
        }
    }
}

/// What auto-answer did with a question.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AutoAnswerOutcome {
    /// Auto-answer answered the question with `option_id`.
    Decided {
        option_id: String,
        scores: JevScores,
    },
    /// The question goes to the operator; `scores` is `None` when it was
    /// never scored.
    Escalated {
        reason: EscalateReason,
        scores: Option<JevScores>,
    },
    /// Auto-answer could not score the question; it goes to the operator.
    Fallback {
        reason: FallbackReason,
        detail: String,
    },
    /// Jev would have decided, but `draw` fell below the audit rate, so the
    /// question goes to the operator anyway (outcome `audit`, D-18).
    Audited { scores: JevScores, draw: f64 },
}

impl AutoAnswerOutcome {
    /// The `auto_answer` object recorded on `question_asked`.
    pub fn event_fields(&self, config: &AutoAnswerConfig) -> Value {
        let (outcome, reason, scores) = match self {
            AutoAnswerOutcome::Decided { scores, .. } => ("decided", None, Some(scores)),
            AutoAnswerOutcome::Escalated { reason, scores } => {
                ("escalated", Some(reason.as_str()), scores.as_ref())
            }
            AutoAnswerOutcome::Fallback { reason, .. } => ("fallback", Some(reason.as_str()), None),
            AutoAnswerOutcome::Audited { scores, .. } => ("audit", None, Some(scores)),
        };
        let mut fields = Map::new();
        fields.insert("outcome".into(), json!(outcome));
        if let Some(reason) = reason {
            fields.insert("reason".into(), json!(reason));
        }
        if let Some(scores) = scores {
            fields.insert("pre_check".into(), json!(scores.accept));
            fields.insert("top_option".into(), json!(scores.top_option));
            fields.insert("top_probability".into(), json!(scores.top_probability));
        }
        fields.insert("threshold".into(), json!(config.threshold));
        fields.insert(
            "pre_check_threshold".into(),
            json!(config.pre_check_threshold),
        );
        let model = scores.map_or(config.model.as_str(), |scores| scores.model.as_str());
        fields.insert("model".into(), json!(model));
        if let AutoAnswerOutcome::Audited { draw, .. } = self {
            fields.insert("audit_draw".into(), json!(draw));
            fields.insert("audit_rate".into(), json!(config.audit_rate));
        }
        Value::Object(fields)
    }

    /// [`Self::event_fields`] plus the `audit_draw` and `audit_rate` this
    /// question was drawn under, for a would-decide question that was not
    /// audited (D-18).
    pub fn event_fields_with_draw(&self, config: &AutoAnswerConfig, draw: f64) -> Value {
        let mut fields = self.event_fields(config);
        if let Value::Object(map) = &mut fields {
            map.insert("audit_draw".into(), json!(draw));
            map.insert("audit_rate".into(), json!(config.audit_rate));
        }
        fields
    }
}

/// An audit draw from 64 random bits: their top 53 bits scaled by 2^-53, an
/// exact binary fraction in [0, 1) whose largest value is 1 - 2^-53.
pub fn audit_draw_from(bits: u64) -> f64 {
    (bits >> DRAW_SHIFT) as f64 * DRAW_SCALE
}

/// A `Decided` outcome whose `draw` is below `rate` becomes `Audited`; every
/// other outcome is returned unchanged (D-18). A draw equal to the rate is
/// not audited.
pub fn apply_audit(outcome: AutoAnswerOutcome, draw: f64, rate: f64) -> AutoAnswerOutcome {
    match outcome {
        AutoAnswerOutcome::Decided { scores, .. } if draw < rate => {
            AutoAnswerOutcome::Audited { scores, draw }
        }
        other => other,
    }
}

/// The Jev request that scores `spec` against `precedents` (D-24). The
/// recommended option is never sent (D-10).
pub fn jev_request(spec: &QuestionSpec, precedents: &[Precedent], model: &str) -> Value {
    let mut state = Map::new();
    state.insert(
        "question".into(),
        json!(strip_recommendation(&spec.question)),
    );
    if let Some(context) = spec.context.as_deref().map(strip_recommendation)
        && has_content(&context)
    {
        state.insert("context".into(), json!(context));
    }
    state.insert("options".into(), options_state(&spec.options));
    let precedents: Vec<Value> = precedents.iter().map(precedent_state).collect();
    state.insert("precedents".into(), Value::Array(precedents));
    let criteria: Map<String, Value> = spec
        .options
        .iter()
        .map(|option| (option.id.clone(), json!(criterion(option))))
        .collect();
    json!({
        "model": model,
        "state": Value::Object(state),
        "questions": {
            "accept": {"type": "noul", "instructions": ACCEPT_INSTRUCTIONS},
            "pick": {"type": "choice", "instructions": PICK_INSTRUCTIONS, "criteria": criteria},
        },
    })
}

/// The options as Jev's `state` carries them, each label and description
/// without its recommendation; a description left without content is omitted.
fn options_state(options: &[QuestionOption]) -> Value {
    let options = options
        .iter()
        .map(|option| {
            let mut entry = Map::new();
            entry.insert("id".into(), json!(option.id));
            entry.insert("label".into(), json!(strip_recommendation(&option.label)));
            if let Some(description) = stripped_description(option) {
                entry.insert("description".into(), json!(description));
            }
            Value::Object(entry)
        })
        .collect();
    Value::Array(options)
}

/// One precedent as Jev's `state` carries it, its question stripped like the
/// live one (#356).
pub(crate) fn precedent_state(precedent: &Precedent) -> Value {
    let answer = match &precedent.answer {
        PrecedentAnswer::Option { option_id } => json!({"option": option_id}),
        PrecedentAnswer::OwnWords { text } => json!({"own_words": text}),
    };
    json!({
        "question": strip_recommendation(&precedent.question),
        "options": options_state(&precedent.options),
        "operator_answer": answer,
    })
}

/// Markup that may sit directly before a recommendation marker: list,
/// quote, heading and emphasis characters (a numbered item is handled in
/// [`markup_start`]).
const MARKUP_CHARS: [char; 6] = ['-', '*', '+', '#', '>', '_'];

/// Free text without its recommendation (D-01): every line is cut where its
/// earliest marker starts ([`recommendation_start`]) and right-trimmed, and a
/// cut line left with no letter or digit is dropped. Lines keep their order.
/// There is no sentence parsing: a marker takes the rest of its line. Text
/// with no marker is returned unchanged; whitespace-only text is returned
/// empty.
fn strip_recommendation(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    if !text
        .lines()
        .any(|line| recommendation_start(line).is_some())
    {
        return text.to_string();
    }
    text.lines()
        .filter_map(|line| match recommendation_start(line) {
            Some(start) => {
                let kept = line[..start].trim_end();
                has_content(kept).then_some(kept)
            }
            None => Some(line),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `text` holds a letter or a digit.
fn has_content(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// The byte index where the earliest recommendation marker on `line` begins,
/// including the markup and spaces directly before it (D-01). Markers,
/// matched ignoring ASCII case: the whole word `recommend`, `recommended` or
/// `recommendation` followed, after optional emphasis and spaces and at most
/// one noun word, by `:` ([`labelled_marker`]); a `(` or `[` group whose
/// first word, after optional spaces and emphasis (`*`, `_`), is
/// `recommended` or `recommendation` ([`group_opens_with_marker`]); a dash
/// run introducing either word ([`marker_dash`]); the whole word `recommend`
/// after `I` or `We`, with a contraction and up to three modal or adverb
/// modifiers allowed between them ([`pronoun_marker`]); `recommendation`
/// after `My` or `Our` ([`possessive_marker`]); and a heading that is only
/// `recommended` or `recommendation` ([`heading_marker`]). The last three
/// forms are D-01 rule 1 as the operator decided it on 2026-12-07.
fn recommendation_start(line: &str) -> Option<usize> {
    let lower = line.to_ascii_lowercase();
    let words = lower
        .match_indices("recommend")
        .map(|(index, _)| index)
        .filter(|&index| word_starts_at(&lower, index))
        .filter_map(|index| {
            pronoun_marker(&lower, index)
                .or(possessive_marker(&lower, index))
                .or(labelled_marker(&lower, index))
        });
    let groups = lower
        .char_indices()
        .filter(|&(index, ch)| {
            matches!(ch, '(' | '[') && group_opens_with_marker(&lower[index + 1..])
        })
        .map(|(index, _)| index);
    let earliest = words
        .chain(groups)
        .chain(marker_dash(&lower))
        .chain(heading_marker(&lower))
        .min()?;
    Some(markup_start(line, earliest))
}

/// Where a heading that is only a marker word starts in `text`: a run of `#`
/// that opens the text or follows whitespace, then, after optional spaces and
/// emphasis, `recommended` or `recommendation`, and nothing else to the end
/// but emphasis, `:` and whitespace (D-01 rule 1, operator decision
/// 2026-12-07). A heading with more words (`## Recommended approach`) and a
/// `#` attached to a word (`C#`) are not this marker.
fn heading_marker(text: &str) -> Option<usize> {
    text.char_indices().find_map(|(index, ch)| {
        let previous = text[..index].chars().next_back();
        if ch != '#' || !previous.is_none_or(char::is_whitespace) {
            return None;
        }
        let after = text[index..].trim_start_matches('#');
        if !group_opens_with_marker(after) {
            return None;
        }
        let word = after.trim_start().trim_start_matches(['*', '_']);
        let rest = word.trim_start_matches(char::is_alphanumeric);
        rest.chars()
            .all(|next| matches!(next, '*' | '_' | ':') || next.is_whitespace())
            .then_some(index)
    })
}

/// Whether the first word of `text`, after optional spaces and Markdown
/// emphasis (`*`, `_`), is `recommended` or `recommendation`, in any case.
/// Jev-only: the public [`strip_recommended_marker`] keeps
/// [`starts_with_recommended`] (D-01a).
fn group_opens_with_marker(text: &str) -> bool {
    text.trim_start()
        .trim_start_matches(['*', '_'])
        .split(|ch: char| !ch.is_alphanumeric())
        .next()
        .is_some_and(|word| {
            word.eq_ignore_ascii_case("recommended") || word.eq_ignore_ascii_case("recommendation")
        })
}

/// Whether `ch` is a hyphen, an em dash or an en dash.
fn is_dash(ch: char) -> bool {
    matches!(ch, '—' | '–' | '-')
}

/// Where a dash run introducing `recommended` or `recommendation` starts in
/// `text`, after optional spaces and emphasis. The run introduces when it
/// opens the text or follows whitespace; an em or en dash also when it
/// follows another character directly. A hyphen attached to a word
/// (`well-recommended`) does not. Jev-only: the public path keeps
/// [`trailing_recommended_dash`] (D-01a).
fn marker_dash(text: &str) -> Option<usize> {
    text.char_indices().find_map(|(index, ch)| {
        let previous = text[..index].chars().next_back();
        if !is_dash(ch) || previous.is_some_and(is_dash) {
            return None;
        }
        let introduces = previous.is_none_or(|prev| prev.is_whitespace() || ch != '-');
        let run = &text[index..];
        let run_end = run.find(|next: char| !is_dash(next)).unwrap_or(run.len());
        (introduces && group_opens_with_marker(&run[run_end..])).then_some(index)
    })
}

/// Whether a word starts at byte `index` of `text`: the character before it,
/// if any, is not a letter or digit.
fn word_starts_at(text: &str, index: usize) -> bool {
    !text[..index]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

/// `index` when the word there is `recommend`, `recommended` or
/// `recommendation` and a colon follows it, after optional emphasis and
/// spaces, either directly or after exactly one word of letters or digits
/// (`Recommended approach:`, D-01 rule 1, operator decision 2026-12-07). One
/// word only, so prose such as `not recommended for CI: ...` keeps its text.
fn labelled_marker(lower: &str, index: usize) -> Option<usize> {
    let rest = &lower[index..];
    let word_end = rest
        .find(|ch: char| !ch.is_alphanumeric())
        .unwrap_or(rest.len());
    let is_marker_word = matches!(
        &rest[..word_end],
        "recommend" | "recommended" | "recommendation"
    );
    let after = skip_emphasis_and_spaces(&rest[word_end..]);
    let after_noun = skip_emphasis_and_spaces(after.trim_start_matches(char::is_alphanumeric));
    let labelled = after.starts_with(':') || after_noun.starts_with(':');
    (is_marker_word && labelled).then_some(index)
}

/// `text` without the emphasis (`*`, `_`) and whitespace that open it.
fn skip_emphasis_and_spaces(text: &str) -> &str {
    text.trim_start_matches(|ch: char| ch == '*' || ch == '_' || ch.is_whitespace())
}

/// Modal verbs that may sit between the pronoun and `recommend` (`We would
/// recommend`). Modals are a closed class, so the list is complete.
const MODALS: [&str; 9] = [
    "can", "could", "may", "might", "must", "shall", "should", "will", "would",
];

/// Adverbs other than `-ly` words that may sit between the pronoun and
/// `recommend` (`I also recommend`).
const PLAIN_ADVERBS: [&str; 3] = ["also", "still", "not"];

/// Contraction suffixes a pronoun may carry (`I'd`, `we'll`), with an ASCII
/// or typographic (U+2019) apostrophe.
const PRONOUN_SUFFIXES: [&str; 5] = ["", "'d", "'ll", "\u{2019}d", "\u{2019}ll"];

/// Most modifier words allowed between the pronoun and `recommend`.
const MAX_MODIFIERS: usize = 3;

/// Where `I recommend` or `We recommend` starts, when the whole word
/// `recommend` at `index` follows the pronoun (D-01 rule 1, operator decision
/// 2026-12-07). The pronoun may carry a contraction ([`PRONOUN_SUFFIXES`]),
/// and up to [`MAX_MODIFIERS`] modifier words may stand between it and
/// `recommend`: a modal ([`MODALS`]) or an adverb, meaning an all-letter word
/// ending in `ly` or one of [`PLAIN_ADVERBS`] ([`is_modifier`]). Each word is
/// separated from the next by at least one whitespace character, and emphasis
/// (`*`, `_`) may wrap any of them (`I **recommend**`, `**I** recommend`).
fn pronoun_marker(lower: &str, index: usize) -> Option<usize> {
    let word_end = index + "recommend".len();
    if lower[word_end..].starts_with(char::is_alphanumeric) {
        return None;
    }
    let mut boundary = index;
    for _ in 0..=MAX_MODIFIERS {
        let end = previous_word_end(lower, boundary)?;
        let pronoun = ["i", "we"].iter().find_map(|pronoun| {
            PRONOUN_SUFFIXES
                .iter()
                .find_map(|suffix| word_ending(lower, end, &format!("{pronoun}{suffix}")))
        });
        if pronoun.is_some() {
            return pronoun;
        }
        let token = lower[..end].rsplit(char::is_whitespace).next()?;
        if !is_modifier(token.trim_start_matches(['*', '_'])) {
            return None;
        }
        boundary = end - token.len();
    }
    None
}

/// Where `My recommendation` or `Our recommendation` starts, when the whole
/// word at `index` is `recommendation` and the possessive is the word before
/// it, emphasis allowed around either word. The possessive is the marker
/// whatever verb follows (`My recommendation is`, `My recommendation would
/// be`): the verb adds nothing to the bias (D-01 rule 1, operator decision
/// 2026-12-07).
fn possessive_marker(lower: &str, index: usize) -> Option<usize> {
    let rest = &lower[index..];
    let word_end = rest
        .find(|ch: char| !ch.is_alphanumeric())
        .unwrap_or(rest.len());
    if &rest[..word_end] != "recommendation" {
        return None;
    }
    let end = previous_word_end(lower, index)?;
    ["my", "our"]
        .iter()
        .find_map(|possessive| word_ending(lower, end, possessive))
}

/// The end of the word before byte `boundary` of `lower`, with the emphasis
/// around it trimmed, when at least one whitespace character separates the
/// two; `None` when nothing does.
fn previous_word_end(lower: &str, boundary: usize) -> Option<usize> {
    let before = lower[..boundary].trim_end_matches(['*', '_']);
    let spaced = before.trim_end();
    (spaced.len() < before.len()).then(|| spaced.trim_end_matches(['*', '_']).len())
}

/// Where `word` starts, when `lower[..end]` ends with it and a word starts
/// there ([`word_starts_at`]).
fn word_ending(lower: &str, end: usize, word: &str) -> Option<usize> {
    let start = end.checked_sub(word.len())?;
    (lower[..end].ends_with(word) && word_starts_at(lower, start)).then_some(start)
}

/// Whether `word` is a modal ([`MODALS`]) or an adverb: an all-letter word
/// ending in `ly`, or one of [`PLAIN_ADVERBS`].
fn is_modifier(word: &str) -> bool {
    let ly_adverb =
        word.len() > "ly".len() && word.ends_with("ly") && word.chars().all(char::is_alphabetic);
    ly_adverb || MODALS.contains(&word) || PLAIN_ADVERBS.contains(&word)
}

/// `marker` moved back over the markup and spaces directly before it: list,
/// quote, heading and emphasis characters, and a numbered item (`1.`, `1)`).
fn markup_start(line: &str, marker: usize) -> usize {
    let mut start = marker;
    loop {
        let before = line[..start].trim_end();
        let without_markup = before.trim_end_matches(MARKUP_CHARS);
        let without_number = before
            .strip_suffix(['.', ')'])
            .map(|rest| rest.trim_end_matches(|ch: char| ch.is_ascii_digit()))
            .filter(|rest| {
                let has_digits = rest.len() + 1 < before.len();
                has_digits && (rest.is_empty() || rest.ends_with(char::is_whitespace))
            });
        let next = if without_markup.len() < before.len() {
            without_markup.len()
        } else if let Some(rest) = without_number {
            rest.len()
        } else {
            return start;
        };
        start = next;
    }
}

/// `text` without a recommendation marker, and whether one was removed (D-10).
///
/// Removed, case-insensitively: every parenthesized or bracketed group whose
/// first word is `recommended`, whatever follows inside it, and a trailing
/// `— recommended…` or `- recommended…`. The word inside ordinary prose, and
/// a group whose first word is another word, are kept.
pub fn strip_recommended_marker(text: &str) -> (String, bool) {
    let mut kept = String::with_capacity(text.len());
    let mut removed = false;
    let mut rest = text;
    while let Some(open) = rest.find(['(', '[']) {
        let closer = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let inside = &rest[open + 1..];
        match inside.find(closer) {
            Some(close) if starts_with_recommended(&inside[..close]) => {
                kept.push_str(&rest[..open]);
                rest = &inside[close + 1..];
                removed = true;
            }
            _ => {
                kept.push_str(&rest[..=open]);
                rest = inside;
            }
        }
    }
    kept.push_str(rest);
    if let Some(dash) = trailing_recommended_dash(&kept) {
        kept.truncate(dash);
        removed = true;
    }
    if !removed {
        return (text.to_string(), false);
    }
    (kept.split_whitespace().collect::<Vec<_>>().join(" "), true)
}

/// Whether the first word of `text` is `recommended`, in any case.
fn starts_with_recommended(text: &str) -> bool {
    text.trim_start()
        .split(|ch: char| !ch.is_alphanumeric())
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("recommended"))
}

/// Where a trailing `— recommended…` (em dash, en dash or hyphen, after
/// whitespace) starts in `text`.
fn trailing_recommended_dash(text: &str) -> Option<usize> {
    text.char_indices().find_map(|(index, ch)| {
        let dash = matches!(ch, '—' | '–' | '-');
        let after_space = text[..index].ends_with(char::is_whitespace);
        (dash && after_space && starts_with_recommended(&text[index + ch.len_utf8()..]))
            .then_some(index)
    })
}

/// An option's `pick` criterion, both parts without their recommendation:
/// `label — description`, or the label alone when the description is absent
/// or left without content.
fn criterion(option: &QuestionOption) -> String {
    let label = strip_recommendation(&option.label);
    match stripped_description(option) {
        Some(description) => format!("{label} — {description}"),
        None => label,
    }
}

/// An option's description without its recommendation, or `None` when it is
/// absent or left without a letter or digit.
fn stripped_description(option: &QuestionOption) -> Option<String> {
    let description = strip_recommendation(option.description.as_deref()?);
    has_content(&description).then_some(description)
}

/// The scores a Jev response gives `spec`. A missing or malformed field is a
/// fallback, never a default score. A failure's detail names the field and
/// the problem, never a value the response supplied.
pub fn parse_jev_response(
    body: &Value,
    spec: &QuestionSpec,
    expected_model: &str,
) -> Result<JevScores, (FallbackReason, String)> {
    let model = text_at(body, &["model"])?;
    if model != expected_model {
        return Err((
            FallbackReason::ModelMismatch,
            format!("the response's `model` is not the configured {expected_model}"),
        ));
    }
    expect_type(body, "accept", "noul")?;
    expect_type(body, "pick", "choice")?;
    let accept = probability_at(body, &["answers", "accept", "noul"])?;
    let choice = text_at(body, &["answers", "pick", "choice"])?;
    if !spec.options.iter().any(|option| option.id == choice) {
        return Err(unparsable(
            &["answers", "pick", "choice"],
            "is not an offered option",
        ));
    }
    let distribution = complete_distribution(body, spec)?;
    let top_probability = distribution
        .iter()
        .find_map(|(id, probability)| (*id == choice).then_some(*probability))
        .ok_or_else(|| unparsable(&["answers", "pick", "probabilities"], "lacks the choice"))?;
    Ok(JevScores {
        accept,
        top_option: choice.to_string(),
        top_probability,
        model: model.to_string(),
    })
}

/// Check that `answers.<question>.type` is `expected`.
fn expect_type(
    body: &Value,
    question: &str,
    expected: &str,
) -> Result<(), (FallbackReason, String)> {
    let path = ["answers", question, "type"];
    let found = text_at(body, &path)?;
    if found == expected {
        return Ok(());
    }
    Err(unparsable(&path, &format!("is not `{expected}`")))
}

/// `answers.pick.probabilities` as (option id, probability) pairs, checked to
/// hold exactly the offered ids, each in [0, 1], summing to 1 within
/// [`PROBABILITY_SUM_TOLERANCE`].
fn complete_distribution<'a>(
    body: &Value,
    spec: &'a QuestionSpec,
) -> Result<Vec<(&'a str, f64)>, (FallbackReason, String)> {
    let path = ["answers", "pick", "probabilities"];
    let probabilities = value_at(body, &path)?
        .as_object()
        .ok_or_else(|| unparsable(&path, "is not an object"))?;
    if probabilities
        .keys()
        .any(|key| !spec.options.iter().any(|option| &option.id == key))
    {
        return Err(unparsable(&path, "has an option that was not offered"));
    }
    let mut distribution = Vec::with_capacity(spec.options.len());
    for option in &spec.options {
        if !probabilities.contains_key(&option.id) {
            let problem = format!("has no `{}`", bounded(&option.id));
            return Err(unparsable(&path, &problem));
        }
        let probability = probability_at(body, &["answers", "pick", "probabilities", &option.id])?;
        distribution.push((option.id.as_str(), probability));
    }
    let sum: f64 = distribution
        .iter()
        .map(|(_, probability)| probability)
        .sum();
    if (sum - 1.0).abs() > PROBABILITY_SUM_TOLERANCE {
        return Err(unparsable(&path, "does not sum to 1"));
    }
    Ok(distribution)
}

/// The number at `path`, checked to be a probability in [0, 1].
fn probability_at(body: &Value, path: &[&str]) -> Result<f64, (FallbackReason, String)> {
    let number = number_at(body, path)?;
    if number.is_finite() && (0.0..=1.0).contains(&number) {
        return Ok(number);
    }
    Err(unparsable(path, "is not in [0, 1]"))
}

/// The value at `path`, or an `Unparsable` naming the missing field.
fn value_at<'a>(body: &'a Value, path: &[&str]) -> Result<&'a Value, (FallbackReason, String)> {
    path.iter().try_fold(body, |value, key| {
        value.get(key).ok_or_else(|| unparsable(path, "is missing"))
    })
}

/// The string at `path`.
fn text_at<'a>(body: &'a Value, path: &[&str]) -> Result<&'a str, (FallbackReason, String)> {
    value_at(body, path)?
        .as_str()
        .ok_or_else(|| unparsable(path, "is not a string"))
}

/// The number at `path`.
fn number_at(body: &Value, path: &[&str]) -> Result<f64, (FallbackReason, String)> {
    value_at(body, path)?
        .as_f64()
        .ok_or_else(|| unparsable(path, "is not a number"))
}

/// An `Unparsable` fallback naming the field at `path`.
fn unparsable(path: &[&str], problem: &str) -> (FallbackReason, String) {
    let path: Vec<String> = path.iter().map(|key| bounded(key)).collect();
    (
        FallbackReason::Unparsable,
        format!("`{}` {problem}", path.join(".")),
    )
}

/// A question-side option id or path key cut to [`DETAIL_VALUE_MAX_CHARS`].
fn bounded(value: &str) -> String {
    value.chars().take(DETAIL_VALUE_MAX_CHARS).collect()
}

/// Decide `scores` by D-24: decided only when `accept >= pre_check_threshold`
/// and `top_probability >= threshold`. Under shadow scoring nothing is
/// decided: the question escalates with the shadow reason, scores kept.
pub fn decide(scores: &JevScores, config: &AutoAnswerConfig) -> AutoAnswerOutcome {
    let escalate = |reason| AutoAnswerOutcome::Escalated {
        reason,
        scores: Some(scores.clone()),
    };
    if let Some(reason) = config.shadow_scoring {
        return escalate(reason);
    }
    let (Some(threshold), Some(pre_check_threshold)) =
        (config.threshold, config.pre_check_threshold)
    else {
        return escalate(EscalateReason::NoThreshold);
    };
    if !reaches(scores.accept, pre_check_threshold) {
        return escalate(EscalateReason::PreCheckBelowThreshold);
    }
    if !reaches(scores.top_probability, threshold) {
        return escalate(EscalateReason::TopProbabilityBelowThreshold);
    }
    AutoAnswerOutcome::Decided {
        option_id: scores.top_option.clone(),
        scores: scores.clone(),
    }
}

/// The outcome of a question that is not sent to Jev at all: a
/// `blocking-human` question (D-08), then a question that is not
/// [`sendable`] (D-02), then any question while a threshold is
/// unset (D-07) unless shadow scoring keeps it scored, then a question with a single option, which Jev could only
/// pick. `None` means the question is to be scored.
pub fn pre_decide(spec: &QuestionSpec, config: &AutoAnswerConfig) -> Option<AutoAnswerOutcome> {
    let skip = |reason| {
        Some(AutoAnswerOutcome::Escalated {
            reason,
            scores: None,
        })
    };
    if spec.kind == QuestionKind::BlockingHuman {
        return skip(EscalateReason::BlockingHuman);
    }
    if !sendable(spec) {
        return skip(EscalateReason::NotSendable);
    }
    let unset = config.threshold.is_none() || config.pre_check_threshold.is_none();
    if unset && config.shadow_scoring.is_none() {
        return skip(EscalateReason::NoThreshold);
    }
    if spec.options.len() == 1 {
        return skip(EscalateReason::SingleOption);
    }
    None
}

/// Whether `spec` can be sent to Jev (D-02): its question and every option
/// label keep a letter or digit once the recommendation is removed, and no
/// option id carries a recommendation (`recommend`, ignoring ASCII case).
pub fn sendable(spec: &QuestionSpec) -> bool {
    text_sendable(&spec.question) && options_sendable(&spec.options)
}

/// Whether `precedent` can be sent to Jev (D-02): the [`sendable`] test on
/// its question and options, and its recorded answer id carries no
/// recommendation.
pub(crate) fn precedent_sendable(precedent: &Precedent) -> bool {
    let answer_sendable = match &precedent.answer {
        PrecedentAnswer::Option { option_id } => !id_carries_recommendation(option_id),
        PrecedentAnswer::OwnWords { .. } => true,
    };
    answer_sendable && text_sendable(&precedent.question) && options_sendable(&precedent.options)
}

/// Whether every option label keeps content once the recommendation is
/// removed and no option id carries a recommendation (D-02).
fn options_sendable(options: &[QuestionOption]) -> bool {
    options
        .iter()
        .all(|option| text_sendable(&option.label) && !id_carries_recommendation(&option.id))
}

/// Whether `text` keeps a letter or digit once its recommendation is removed,
/// judged on the same stripped text the Jev request carries.
fn text_sendable(text: &str) -> bool {
    has_content(&strip_recommendation(text))
}

/// Whether an option id names a recommendation: it contains `recommend`,
/// ignoring ASCII case.
fn id_carries_recommendation(id: &str) -> bool {
    id.to_ascii_lowercase().contains("recommend")
}

/// Whether `score` reaches `threshold` (D-24's `>=`). A NaN never reaches.
pub(crate) fn reaches(score: f64, threshold: f64) -> bool {
    score >= threshold
}

/// Recommendation inputs and what each keeps once stripped: the input cut at
/// its marker and right-trimmed. Sources: the issue inputs of #355 and #358,
/// and the forms D-03 adds (emphasis before the colon, a full stop after the
/// marker, markup before it), a marker group that opens the text,
/// emphasis inside a group or after a dash, and the forms of #472 item 12
/// (emphasis around `I recommend`, a line-start dash, an attached dash, a
/// dash run, and a `recommendation` group), and the forms of D-01 rule 1 as
/// the operator decided them on 2026-12-07 (a pronoun verb phrase with a
/// contraction, modal or adverb, a labelled noun, a possessive
/// recommendation, and a heading that is only the marker word).
#[cfg(test)]
pub(crate) const RECOMMENDATION_CASES: &[(&str, &str)] = &[
    ("Which layout? Recommended: b", "Which layout?"),
    ("- Recommended: b", ""),
    ("**Recommended:** b", ""),
    ("> Recommended: b", ""),
    ("* I recommend b", ""),
    ("We recommend b.", ""),
    ("Recommendation: b", ""),
    ("I recommend reading the RFC before choosing.", ""),
    ("I recommend b; which do you pick?", ""),
    ("**Recommended**: b", ""),
    ("Recommended: 2. Use SQLite.", ""),
    ("I recommend option a (e.g. flat). Which layout?", ""),
    ("> We recommend b", ""),
    ("1) recommendation: b", ""),
    ("(Recommended) Use SQLite", ""),
    ("(Recommended: b) Which layout?", ""),
    ("Use SQLite (**Recommended**)", "Use SQLite"),
    ("Use SQLite — _Recommended_", "Use SQLite"),
    ("I **recommend** b", ""),
    ("**I** recommend b", ""),
    ("- Recommended", ""),
    ("- **Recommended**", ""),
    ("Use SQLite—Recommended", "Use SQLite"),
    ("Use SQLite -- recommended", "Use SQLite"),
    ("[Recommendation] Use SQLite", ""),
    ("(Recommendation) Use SQLite", ""),
    ("I strongly recommend b", ""),
    ("I'd recommend b", ""),
    ("We'll recommend b", ""),
    ("We would recommend option b", ""),
    ("I’d recommend b", ""),
    ("We would strongly recommend b", ""),
    ("Which layout? I'd recommend b", "Which layout?"),
    ("Recommended approach: b", ""),
    ("Which layout? **Recommended option:** b", "Which layout?"),
    ("My recommendation is b", ""),
    ("Our recommendation is b", ""),
    ("Recommend: b", ""),
    ("## Recommended", ""),
    ("### **Recommendation**", ""),
];

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "jev-1.14.0";

    /// A label with `suffix` after it, as a stripped label must read.
    fn sqlite_label(suffix: &str) -> String {
        format!("Use SQLite {suffix}").trim_end().to_string()
    }

    /// Fails when the serialised `request` holds the word `recommend`.
    fn assert_no_recommendation(request: &Value, input: &str, surface: &str) {
        let body = serde_json::to_string(request)
            .expect("the request serializes")
            .to_ascii_lowercase();
        assert!(
            !body.contains("recommend"),
            "input {input:?} as the {surface} reached Jev: {body}"
        );
    }

    fn precedent_asking(question: &str, label: &str) -> Precedent {
        Precedent {
            question: question.to_string(),
            options: vec![option("a", label, None)],
            answer: PrecedentAnswer::Option {
                option_id: "a".to_string(),
            },
        }
    }

    fn option(id: &str, label: &str, description: Option<&str>) -> QuestionOption {
        QuestionOption {
            id: id.to_string(),
            label: label.to_string(),
            description: description.map(str::to_string),
        }
    }

    fn spec(options: Vec<QuestionOption>, recommended: Option<&str>) -> QuestionSpec {
        QuestionSpec {
            question_id: "q-1".to_string(),
            question: "Which layout?".to_string(),
            options,
            context: Some("planning".to_string()),
            kind: QuestionKind::Decision,
            recommended: recommended.map(str::to_string),
        }
    }

    fn two_options() -> QuestionSpec {
        spec(
            vec![
                option("a", "Flat", Some("one module")),
                option("b", "Nested", Some("one module per stage")),
            ],
            Some("b"),
        )
    }

    fn response(model: &str, accept: f64, choice: &str, probabilities: Value) -> Value {
        json!({
            "model": model,
            "answers": {
                "accept": {"type": "noul", "noul": accept},
                "pick": {
                    "type": "choice",
                    "choice": choice,
                    "confidence": 0.5,
                    "probabilities": probabilities,
                },
            },
            "usage": {"input_tokens": 10, "output_tokens": 0},
        })
    }

    #[test]
    fn a_scored_question_above_both_thresholds_is_decided() {
        let spec = two_options();
        let request = jev_request(&spec, &[], MODEL);
        assert_eq!(request["model"], MODEL);
        assert_eq!(request["questions"]["accept"]["type"], "noul");
        assert_eq!(request["questions"]["pick"]["type"], "choice");
        let criteria = request["questions"]["pick"]["criteria"]
            .as_object()
            .expect("criteria is an object");
        let keys: Vec<&str> = criteria.keys().map(String::as_str).collect();
        assert_eq!(keys, ["a", "b"]);

        let body = response(MODEL, 0.93, "a", json!({"a": 0.9, "b": 0.1}));
        let scores = parse_jev_response(&body, &spec, MODEL).expect("the fixture parses");
        assert!(matches!(
            &scores,
            JevScores { accept, top_option, top_probability, .. }
                if *accept == 0.93 && top_option == "a" && *top_probability == 0.9
        ));
        let config = AutoAnswerConfig::with_thresholds(Some(0.5), Some(0.5));
        match decide(&scores, &config) {
            AutoAnswerOutcome::Decided { option_id, .. } => assert_eq!(option_id, "a"),
            other => panic!("expected a decision, got {other:?}"),
        }
    }

    /// A decided outcome for option `a`.
    fn decided() -> AutoAnswerOutcome {
        AutoAnswerOutcome::Decided {
            option_id: "a".to_string(),
            scores: scores(0.99, 0.99),
        }
    }

    fn is_audited(outcome: &AutoAnswerOutcome) -> bool {
        matches!(outcome, AutoAnswerOutcome::Audited { .. })
    }

    #[test]
    fn a_draw_equal_to_the_rate_is_not_audited() {
        assert_eq!(apply_audit(decided(), 0.1, 0.1), decided());
        assert!(is_audited(&apply_audit(decided(), 0.0999, 0.1)));
    }

    #[test]
    fn the_largest_draw_is_below_one() {
        let largest = audit_draw_from(u64::MAX);
        assert_eq!(largest, 1.0 - 2f64.powi(-53));
        assert!(is_audited(&apply_audit(decided(), largest, 1.0)));
        assert_eq!(audit_draw_from(0), 0.0);
        assert_eq!(apply_audit(decided(), 0.0, 0.0), decided());
    }

    #[test]
    fn only_a_decided_outcome_is_audited() {
        let escalated = AutoAnswerOutcome::Escalated {
            reason: EscalateReason::TopProbabilityBelowThreshold,
            scores: Some(scores(0.99, 0.5)),
        };
        let fallback = AutoAnswerOutcome::Fallback {
            reason: FallbackReason::ModelMismatch,
            detail: "another model".to_string(),
        };
        for outcome in [escalated, fallback] {
            assert_eq!(apply_audit(outcome.clone(), 0.0, 1.0), outcome);
        }
    }

    fn scores(accept: f64, top_probability: f64) -> JevScores {
        JevScores {
            accept,
            top_option: "a".to_string(),
            top_probability,
            model: MODEL.to_string(),
        }
    }

    fn escalation(outcome: AutoAnswerOutcome) -> EscalateReason {
        match outcome {
            AutoAnswerOutcome::Escalated { reason, .. } => reason,
            other => panic!("expected an escalation, got {other:?}"),
        }
    }

    #[test]
    fn a_score_equal_to_the_threshold_decides() {
        let config = AutoAnswerConfig::with_thresholds(Some(0.8), Some(0.9));
        let outcome = decide(&scores(0.9, 0.8), &config);
        assert!(
            matches!(outcome, AutoAnswerOutcome::Decided { ref option_id, .. } if option_id == "a"),
            "a score equal to its threshold decides (D-24): {outcome:?}"
        );
    }

    #[test]
    fn a_score_one_step_below_the_threshold_escalates() {
        let config = AutoAnswerConfig::with_thresholds(Some(0.8), Some(0.9));
        let below_pre_check = f64::from_bits(0.9f64.to_bits() - 1);
        assert_eq!(
            escalation(decide(&scores(below_pre_check, 0.8), &config)),
            EscalateReason::PreCheckBelowThreshold
        );
        let below_threshold = f64::from_bits(0.8f64.to_bits() - 1);
        assert_eq!(
            escalation(decide(&scores(0.9, below_threshold), &config)),
            EscalateReason::TopProbabilityBelowThreshold
        );
    }

    #[test]
    fn a_threshold_above_any_probability_never_decides() {
        let above_one = f64::from_bits(1.0f64.to_bits() + 1);
        let config = AutoAnswerConfig::with_thresholds(Some(above_one), Some(above_one));
        assert_eq!(
            escalation(decide(&scores(1.0, 1.0), &config)),
            EscalateReason::PreCheckBelowThreshold
        );
    }

    #[test]
    fn a_threshold_of_zero_decides_any_score() {
        let config = AutoAnswerConfig::with_thresholds(Some(0.0), Some(0.0));
        let outcome = decide(&scores(0.0, 0.5), &config);
        assert!(
            matches!(outcome, AutoAnswerOutcome::Decided { .. }),
            "threshold 0.0 decides every score (D-22): {outcome:?}"
        );
    }

    #[test]
    fn a_question_without_sendable_text_escalates_as_not_sendable() {
        let config = AutoAnswerConfig::with_thresholds(Some(0.0), Some(0.0));
        let not_sendable = Some(AutoAnswerOutcome::Escalated {
            reason: EscalateReason::NotSendable,
            scores: None,
        });
        let with_option_b = |id: &str, label: &str| {
            spec(
                vec![option("a", "Flat", None), option(id, label, None)],
                None,
            )
        };
        let with_question = |question: &str| QuestionSpec {
            question: question.to_string(),
            ..two_options()
        };
        let mut cases: Vec<(QuestionSpec, String, &str)> = Vec::new();
        for &(input, kept) in RECOMMENDATION_CASES {
            cases.push((
                with_option_b(input, "Nested"),
                input.to_string(),
                "option id",
            ));
            if kept.is_empty() {
                cases.push((with_question(input), input.to_string(), "question"));
                cases.push((with_option_b("b", input), input.to_string(), "label"));
            }
        }
        cases.push((with_question("**"), "**".to_string(), "question"));
        cases.push((
            with_option_b("b", "(Recommended)"),
            "(Recommended)".to_string(),
            "label",
        ));
        cases.push((
            with_option_b("recommended-a", "Nested"),
            "recommended-a".to_string(),
            "option id",
        ));
        for (spec, input, surface) in cases {
            assert_eq!(
                pre_decide(&spec, &config),
                not_sendable,
                "input {input:?} as the {surface} was not escalated as not_sendable"
            );
        }
        assert_eq!(EscalateReason::NotSendable.as_str(), "not_sendable");
    }

    #[test]
    fn a_neutral_question_is_sendable() {
        assert!(sendable(&two_options()), "two neutral options");
        for id in ["rec-a", "a"] {
            let spec = spec(
                vec![option(id, "Flat", None), option("b", "Nested", None)],
                None,
            );
            assert!(sendable(&spec), "id {id:?} is not a recommendation");
        }
        let marked = QuestionSpec {
            question: "Which layout? Recommended: b".to_string(),
            ..two_options()
        };
        assert!(
            sendable(&marked),
            "a question that keeps text is sent stripped"
        );
        assert_eq!(
            jev_request(&marked, &[], MODEL)["state"]["question"],
            "Which layout?"
        );
    }

    #[test]
    fn a_blocking_human_question_is_never_scored() {
        let config = AutoAnswerConfig::with_thresholds(Some(0.0), Some(0.0));
        let of_kind = |kind| QuestionSpec {
            kind,
            ..two_options()
        };
        assert_eq!(
            pre_decide(&of_kind(QuestionKind::BlockingHuman), &config),
            Some(AutoAnswerOutcome::Escalated {
                reason: EscalateReason::BlockingHuman,
                scores: None,
            })
        );
        assert_eq!(pre_decide(&of_kind(QuestionKind::Discuss), &config), None);
        assert_eq!(pre_decide(&of_kind(QuestionKind::Decision), &config), None);
    }

    #[test]
    fn shadow_scoring_scores_and_escalates() {
        let config = AutoAnswerConfig {
            shadow_scoring: Some(EscalateReason::CalibratedEscalateAll),
            ..AutoAnswerConfig::with_thresholds(None, None)
        };
        let decision = QuestionSpec {
            kind: QuestionKind::Decision,
            ..two_options()
        };
        assert_eq!(
            pre_decide(&decision, &config),
            None,
            "the question is scored"
        );
        assert_eq!(
            decide(&scores(0.99, 0.99), &config),
            AutoAnswerOutcome::Escalated {
                reason: EscalateReason::CalibratedEscalateAll,
                scores: Some(scores(0.99, 0.99)),
            }
        );
        assert_eq!(
            EscalateReason::CalibratedEscalateAll.as_str(),
            "calibrated_escalate_all"
        );
        let blocking = QuestionSpec {
            kind: QuestionKind::BlockingHuman,
            ..two_options()
        };
        assert_eq!(
            pre_decide(&blocking, &config),
            Some(AutoAnswerOutcome::Escalated {
                reason: EscalateReason::BlockingHuman,
                scores: None,
            })
        );
    }

    #[test]
    fn no_threshold_escalates_without_a_request() {
        let no_threshold = Some(AutoAnswerOutcome::Escalated {
            reason: EscalateReason::NoThreshold,
            scores: None,
        });
        let decision = QuestionSpec {
            kind: QuestionKind::Decision,
            ..two_options()
        };
        let without_option_threshold = AutoAnswerConfig::with_thresholds(None, Some(0.5));
        assert_eq!(
            pre_decide(&decision, &without_option_threshold),
            no_threshold
        );
        let without_pre_check = AutoAnswerConfig::with_thresholds(Some(0.5), None);
        assert_eq!(pre_decide(&decision, &without_pre_check), no_threshold);
    }

    #[test]
    fn a_single_option_question_escalates_whatever_it_scores() {
        let spec = spec(vec![option("a", "Flat", None)], None);
        let config = AutoAnswerConfig::with_thresholds(Some(0.9), Some(0.5));
        let body = response(MODEL, 0.5, "a", json!({"a": 1.0}));
        let scores = parse_jev_response(&body, &spec, MODEL).expect("the fixture parses");
        assert!(
            matches!(decide(&scores, &config), AutoAnswerOutcome::Decided { .. }),
            "the scores alone clear both thresholds"
        );
        let outcome = pre_decide(&spec, &config).unwrap_or_else(|| decide(&scores, &config));
        assert_eq!(escalation(outcome), EscalateReason::SingleOption);
    }

    /// Every object key anywhere in `value`.
    fn keys_at_any_depth(value: &Value, keys: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    keys.push(key.clone());
                    keys_at_any_depth(child, keys);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| keys_at_any_depth(item, keys)),
            _ => {}
        }
    }

    #[test]
    fn jev_never_sees_the_recommended_option() {
        let spec = spec(
            vec![
                option("a", "Flat", Some("one module")),
                option("b", "Nested (Recommended)", Some("one module per stage")),
            ],
            Some("b"),
        );
        let request = jev_request(&spec, &[], MODEL);
        let mut keys = Vec::new();
        keys_at_any_depth(&request, &mut keys);
        assert!(
            !keys.iter().any(|key| key == "recommended"),
            "the request carries no `recommended` key: {request}"
        );
        let criteria = &request["questions"]["pick"]["criteria"];
        assert_eq!(criteria["a"], "Flat — one module");
        assert_eq!(criteria["b"], "Nested — one module per stage");
        assert_eq!(request["state"]["options"][1]["label"], "Nested");
    }

    #[test]
    fn a_recommendation_line_in_the_context_never_reaches_jev() {
        let spec = QuestionSpec {
            context: Some(
                "planning\nRecommended: b\n  I recommend the nested layout.\nkeep the old path"
                    .to_string(),
            ),
            ..two_options()
        };
        let request = jev_request(&spec, &[], MODEL);
        let serialized = serde_json::to_string(&request).expect("the request serializes");
        assert!(!serialized.contains("Recommended: b"), "{serialized}");
        assert!(!serialized.contains("I recommend"), "{serialized}");
        assert_eq!(request["state"]["context"], "planning\nkeep the old path");
    }

    #[test]
    fn a_recommended_marker_in_the_question_never_reaches_jev() {
        let spec = QuestionSpec {
            question: "Which layout? (Recommended: b)".to_string(),
            context: Some("planning [recommended]".to_string()),
            ..two_options()
        };
        let request = jev_request(&spec, &[], MODEL);
        assert_eq!(request["state"]["question"], "Which layout?");
        assert_eq!(request["state"]["context"], "planning");
    }

    #[test]
    fn a_recommended_marker_in_a_label_is_stripped() {
        for (label, stripped) in [
            ("Use X (Recommended)", "Use X"),
            ("Use Y [recommended]", "Use Y"),
            ("Use Z — recommended", "Use Z"),
            ("Use W (recommended option)", "Use W"),
            ("Use V (recommended default)", "Use V"),
            ("Use U (Recommended — keeps the old path)", "Use U"),
            ("Use T - recommended", "Use T"),
        ] {
            assert_eq!(
                strip_recommended_marker(label),
                (stripped.to_string(), true),
                "{label}"
            );
            let spec = spec(vec![option("a", label, None)], None);
            let request = jev_request(&spec, &[], MODEL);
            assert_eq!(request["questions"]["pick"]["criteria"]["a"], stripped);
        }
        for kept in [
            "The recommended Rust layout",
            "Keep it (not recommended for CI)",
        ] {
            assert_eq!(strip_recommended_marker(kept), (kept.to_string(), false));
        }
    }

    #[test]
    fn the_public_marker_stripper_leaves_an_emphasised_marker_unchanged() {
        for input in ["Use SQLite (**Recommended**)", "Use SQLite — _Recommended_"] {
            assert_eq!(
                strip_recommended_marker(input),
                (input.to_string(), false),
                "{input}"
            );
            let spec = spec(vec![option("a", input, None)], None);
            let request = jev_request(&spec, &[], MODEL);
            assert_eq!(
                request["questions"]["pick"]["criteria"]["a"], "Use SQLite",
                "{input}"
            );
            assert_eq!(
                request["state"]["options"][0]["label"], "Use SQLite",
                "{input}"
            );
            assert!(
                !request.to_string().to_lowercase().contains("recommend"),
                "{input}: {request}"
            );
        }
    }

    #[test]
    fn no_recommendation_reaches_jev_from_the_question_or_context() {
        for &(input, kept) in RECOMMENDATION_CASES {
            let spec = QuestionSpec {
                question: input.to_string(),
                ..two_options()
            };
            let request = jev_request(&spec, &[], MODEL);
            assert_no_recommendation(&request, input, "question");
            assert_eq!(request["state"]["question"], kept, "question {input:?}");

            let spec = QuestionSpec {
                context: Some(format!("{input}\nkeep the old path")),
                ..two_options()
            };
            let request = jev_request(&spec, &[], MODEL);
            assert_no_recommendation(&request, input, "context");
            let context = if kept.is_empty() {
                "keep the old path".to_string()
            } else {
                format!("{kept}\nkeep the old path")
            };
            assert_eq!(request["state"]["context"], context, "context {input:?}");
        }
    }

    #[test]
    fn no_recommendation_reaches_jev_from_an_option_label_or_description() {
        for &(input, kept) in RECOMMENDATION_CASES {
            let label = sqlite_label(kept);
            let labelled = spec(
                vec![
                    option("a", &format!("Use SQLite {input}"), None),
                    option("b", "Nested", None),
                ],
                None,
            );
            let request = jev_request(&labelled, &[], MODEL);
            assert_no_recommendation(&request, input, "label");
            assert_eq!(
                request["state"]["options"][0]["label"], label,
                "label {input:?}"
            );
            let criterion = request["questions"]["pick"]["criteria"]["a"]
                .as_str()
                .expect("the criterion is a string");
            assert!(
                criterion.starts_with(&label),
                "criterion {criterion:?} for label {input:?}"
            );

            let described = spec(
                vec![
                    option("a", "Flat", Some(input)),
                    option("b", "Nested", None),
                ],
                None,
            );
            let request = jev_request(&described, &[], MODEL);
            assert_no_recommendation(&request, input, "description");
            let entry = &request["state"]["options"][0];
            let criterion = &request["questions"]["pick"]["criteria"]["a"];
            if kept.is_empty() {
                assert!(
                    entry.get("description").is_none(),
                    "description {input:?}: {entry}"
                );
                assert_eq!(criterion, "Flat", "criterion for description {input:?}");
            } else {
                assert_eq!(entry["description"], kept, "description {input:?}");
                assert_eq!(*criterion, format!("Flat — {kept}"), "criterion {input:?}");
            }
        }
    }

    #[test]
    fn no_recommendation_reaches_jev_from_a_precedent() {
        for &(input, kept) in RECOMMENDATION_CASES {
            let precedents = [precedent_asking(input, &format!("Use SQLite {input}"))];
            let request = jev_request(&two_options(), &precedents, MODEL);
            assert_no_recommendation(&request, input, "precedent");
            let precedent = &request["state"]["precedents"][0];
            assert_eq!(precedent["question"], kept, "precedent question {input:?}");
            assert_eq!(
                precedent["options"][0]["label"],
                sqlite_label(kept),
                "precedent label {input:?}"
            );
        }
    }

    #[test]
    fn neutral_text_reaches_jev_unchanged() {
        for text in [
            "The recommended Rust layout",
            "Keep it (not recommended for CI)",
        ] {
            let spec = QuestionSpec {
                question: text.to_string(),
                context: Some(text.to_string()),
                ..spec(
                    vec![option("a", text, Some(text)), option("b", "Nested", None)],
                    None,
                )
            };
            let precedents = [precedent_asking(text, text)];
            let request = jev_request(&spec, &precedents, MODEL);
            let state = &request["state"];
            assert_eq!(state["question"], text, "question");
            assert_eq!(state["context"], text, "context");
            assert_eq!(state["options"][0]["label"], text, "label");
            assert_eq!(state["options"][0]["description"], text, "description");
            assert_eq!(
                state["precedents"][0]["question"], text,
                "precedent question"
            );
            assert_eq!(
                state["precedents"][0]["options"][0]["label"], text,
                "precedent label"
            );
        }
        let neutral = Precedent {
            question: "Which layout?".to_string(),
            options: vec![option("a", "Flat", Some("one module"))],
            answer: PrecedentAnswer::Option {
                option_id: "a".to_string(),
            },
        };
        assert_eq!(
            precedent_state(&neutral),
            json!({
                "question": "Which layout?",
                "options": [{"id": "a", "label": "Flat", "description": "one module"}],
                "operator_answer": {"option": "a"},
            })
        );
    }

    #[test]
    fn stripping_keeps_non_ascii_text_before_the_marker() {
        let spec = spec(
            vec![
                option("a", "Größe — Recommended: b", None),
                option("b", "Größe Recommended: b", None),
            ],
            None,
        );
        let request = jev_request(&spec, &[], MODEL);
        assert_eq!(request["state"]["options"][0]["label"], "Größe");
        assert_eq!(request["state"]["options"][1]["label"], "Größe");
        assert_eq!(strip_recommendation("Résumé layout"), "Résumé layout");
        assert_eq!(strip_recommendation("RECOMMENDED: b"), "");
        assert_eq!(strip_recommendation("recommended: b"), "");
    }

    #[test]
    fn stripping_empty_input_returns_empty() {
        assert_eq!(strip_recommendation(""), "");
        assert_eq!(strip_recommendation("   "), "");
        for markup in ["-", "**", " — "] {
            assert!(!has_content(markup), "{markup:?}");
        }
    }

    #[test]
    fn a_description_or_context_left_empty_is_omitted() {
        let spec = QuestionSpec {
            context: Some("Recommended: b".to_string()),
            ..spec(
                vec![
                    option("a", "Flat", Some("(Recommended)")),
                    option("b", "Nested", None),
                ],
                None,
            )
        };
        let request = jev_request(&spec, &[], MODEL);
        let state = &request["state"];
        assert!(state.get("context").is_none(), "context: {state}");
        assert!(state["options"][0].get("description").is_none(), "{state}");
        assert_eq!(request["questions"]["pick"]["criteria"]["a"], "Flat");
    }

    /// The scope of the Jev-only stripper under D-01 rules 1 and 2 as amended
    /// by the operator decision of 2026-12-08: only a parenthetical that
    /// starts with "recommended", any case, is cut, and only the
    /// parenthetical, not the rest of its line. Every other form reaches Jev
    /// unchanged.
    mod jev_only_stripper {
        use super::*;

        fn assert_question_reaches_jev_unchanged(question: &str) {
            let spec = QuestionSpec {
                question: question.to_string(),
                ..two_options()
            };
            assert_eq!(
                jev_request(&spec, &[], MODEL)["state"]["question"],
                question,
                "question {question:?} did not reach Jev unchanged"
            );
            assert!(sendable(&spec), "question {question:?} was not sendable");
        }

        fn assert_question_reaches_jev_as(question: &str, expected: &str) {
            let spec = QuestionSpec {
                question: question.to_string(),
                ..two_options()
            };
            assert_eq!(
                jev_request(&spec, &[], MODEL)["state"]["question"],
                expected,
                "question {question:?} did not reach Jev as {expected:?}"
            );
        }

        fn assert_label_reaches_jev_stripped(label: &str) {
            let spec = spec(
                vec![option("a", label, None), option("b", "Nested", None)],
                None,
            );
            let request = jev_request(&spec, &[], MODEL);
            assert_eq!(request["state"]["options"][0]["label"], "Use SQLite");
            assert_no_recommendation(&request, label, "label");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_which_approach_you_recommend_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged(
                "Which approach do you recommend: SQLite or Postgres?",
            );
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_what_you_would_recommend_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("What would you recommend here: a or b?");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_for_the_recommended_setup_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("What is the recommended setup: flat or nested?");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_for_a_recommended_way_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("Is there a recommended way: a or b?");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_for_a_recommendation_service_backend_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged(
                "Which backend for the recommendation service: Redis or Postgres?",
            );
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_about_our_recommendation_service_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged(
                "Should we cache results in our recommendation service?",
            );
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_whether_we_should_recommend_nextest_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged(
                "Do you think we should recommend nextest in the README?",
            );
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_whether_we_also_recommend_a_guide_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("Should we also recommend the migration guide?");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_whether_we_only_recommend_b_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("Should we only recommend b?");
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_which_crate_i_would_recommend_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged(
                "Which crate would I normally recommend to new users?",
            );
        }

        /// The question carries no recommendation and must reach Jev with its
        /// meaning intact (D-03 neutral-text control).
        #[test]
        fn asking_whether_we_recommend_nextest_reaches_jev_unchanged() {
            assert_question_reaches_jev_unchanged("Should we recommend nextest?");
        }

        /// By the operator decision of 2026-12-08, a non-parenthetical
        /// recommendation is not a marker and reaches Jev unchanged.
        #[test]
        fn i_would_recommend_b_reaches_jev_unchanged_by_decision() {
            assert_question_reaches_jev_unchanged("I'd recommend b");
        }

        /// By the operator decision of 2026-12-08, a colon label is not a
        /// marker and reaches Jev unchanged.
        #[test]
        fn a_recommended_label_reaches_jev_unchanged_by_decision() {
            assert_question_reaches_jev_unchanged("Recommended: b");
        }

        /// By the operator decision of 2026-12-08, a third-person
        /// recommendation is not a marker and reaches Jev unchanged.
        #[test]
        fn the_planner_recommends_reaches_jev_unchanged_by_decision() {
            assert_question_reaches_jev_unchanged("The planner recommends B.");
        }

        #[test]
        fn a_capitalised_recommended_parenthetical_is_stripped() {
            assert_label_reaches_jev_stripped("Use SQLite (Recommended)");
        }

        #[test]
        fn a_lowercase_recommended_parenthetical_is_stripped() {
            assert_label_reaches_jev_stripped("Use SQLite (recommended)");
        }

        #[test]
        fn a_recommended_parenthetical_with_more_words_is_stripped() {
            assert_label_reaches_jev_stripped("Use SQLite (Recommended by researcher)");
        }

        /// By the operator decision of 2026-12-08 (paren-only), only the
        /// parenthetical is cut: the text after it on the line is kept.
        #[test]
        fn only_the_recommended_parenthetical_is_cut_from_its_line() {
            assert_question_reaches_jev_as("Option a (Recommended) is flat", "Option a is flat");
        }
    }

    fn unparsable(body: &Value) -> String {
        match parse_jev_response(body, &two_options(), MODEL) {
            Err((FallbackReason::Unparsable, detail)) => detail,
            other => panic!("expected an unparsable response, got {other:?}"),
        }
    }

    #[test]
    fn a_response_missing_probabilities_is_unparsable() {
        let mut body = response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        body["answers"]["pick"]
            .as_object_mut()
            .unwrap()
            .remove("probabilities");
        unparsable(&body);
    }

    #[test]
    fn a_missing_sibling_probability_is_unparsable() {
        let detail = unparsable(&response(MODEL, 0.9, "a", json!({"a": 0.99})));
        assert!(
            detail.contains("`b`"),
            "the detail names the missing id: {detail}"
        );
    }

    #[test]
    fn a_wrong_answer_type_is_unparsable() {
        let mut pick_is_noul = response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        pick_is_noul["answers"]["pick"]["type"] = json!("noul");
        unparsable(&pick_is_noul);
        let mut accept_is_choice = response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        accept_is_choice["answers"]["accept"]["type"] = json!("choice");
        unparsable(&accept_is_choice);
    }

    #[test]
    fn a_distribution_that_does_not_sum_to_one_is_unparsable() {
        unparsable(&response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.5})));
        let inside_tolerance = response(MODEL, 0.9, "a", json!({"a": 0.6, "b": 0.395}));
        parse_jev_response(&inside_tolerance, &two_options(), MODEL)
            .expect("a sum of 0.995 is inside the tolerance");
    }

    /// A value an endpoint might echo into a response field: a token and a
    /// terminal clear-screen sequence.
    const PLANTED: &str = "echoed\u{1b}[2J";

    /// Assert `detail` names `field` and repeats neither [`PLANTED`] nor an
    /// escape character.
    fn assert_names_only(detail: &str, field: &str) {
        assert!(
            detail.contains(field),
            "the detail names {field}: {detail:?}"
        );
        assert!(
            !detail.contains("echoed"),
            "the detail repeats the planted value: {detail:?}"
        );
        assert!(
            !detail.contains('\u{1b}'),
            "the detail carries the escape: {detail:?}"
        );
    }

    #[test]
    fn a_choice_that_was_not_offered_is_unparsable() {
        let detail = unparsable(&response(MODEL, 0.9, PLANTED, json!({"a": 0.5, "b": 0.5})));
        assert_names_only(&detail, "answers.pick.choice");
    }

    #[test]
    fn a_wrong_answer_type_names_the_field_not_the_value() {
        let mut body = response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        body["answers"]["pick"]["type"] = json!(PLANTED);
        let detail = unparsable(&body);
        assert_names_only(&detail, "answers.pick.type");
        assert!(
            detail.contains("`choice`"),
            "the detail names the expected type: {detail}"
        );
    }

    #[test]
    fn an_unoffered_probability_key_names_the_field_not_the_key() {
        let mut probabilities = json!({"a": 0.5, "b": 0.5});
        probabilities[PLANTED] = json!(0.0);
        let detail = unparsable(&response(MODEL, 0.9, "a", probabilities));
        assert_names_only(&detail, "answers.pick.probabilities");
    }

    #[test]
    fn an_out_of_range_probability_names_the_field_not_the_value() {
        let detail = unparsable(&response(MODEL, 1.5, "a", json!({"a": 0.9, "b": 0.1})));
        assert!(
            detail.contains("answers.accept.noul"),
            "the detail names the field: {detail}"
        );
        assert!(
            !detail.contains("1.5"),
            "the detail repeats the value: {detail}"
        );
    }

    #[test]
    fn a_distribution_off_one_names_the_field_not_the_sum() {
        let detail = unparsable(&response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.5})));
        assert!(
            detail.contains("answers.pick.probabilities"),
            "the detail names the field: {detail}"
        );
        assert!(
            !detail.contains("1.4"),
            "the detail repeats the sum: {detail}"
        );
    }

    #[test]
    fn an_out_of_range_probability_is_unparsable() {
        unparsable(&response(MODEL, 1.5, "a", json!({"a": 0.9, "b": 0.1})));
        unparsable(&response(MODEL, 0.9, "a", json!({"a": -0.1, "b": 1.1})));
    }

    #[test]
    fn a_different_model_is_a_mismatch() {
        let body = response("jev-1.13.0", 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        match parse_jev_response(&body, &two_options(), MODEL) {
            Err((FallbackReason::ModelMismatch, detail)) => {
                assert!(
                    detail.contains("model") && detail.contains("jev-1.14.0"),
                    "the detail names the field and the configured id: {detail}"
                );
                assert!(
                    !detail.contains("jev-1.13.0"),
                    "the detail repeats the response's model: {detail}"
                );
            }
            other => panic!("expected a model mismatch, got {other:?}"),
        }
    }

    #[test]
    fn two_equal_probabilities_use_the_named_choice() {
        let body = response(MODEL, 0.9, "b", json!({"a": 0.5, "b": 0.5}));
        let scores = parse_jev_response(&body, &two_options(), MODEL).expect("parses");
        let config = AutoAnswerConfig::with_thresholds(Some(0.4), Some(0.4));
        match decide(&scores, &config) {
            AutoAnswerOutcome::Decided { option_id, .. } => assert_eq!(option_id, "b"),
            other => panic!("expected b to be decided, got {other:?}"),
        }
    }

    #[test]
    fn the_threshold_reads_the_chosen_probability_not_confidence() {
        let mut body = response(MODEL, 0.9, "a", json!({"a": 0.9, "b": 0.1}));
        body["answers"]["pick"]["confidence"] = json!(0.2);
        let scores = parse_jev_response(&body, &two_options(), MODEL).expect("parses");
        let config = AutoAnswerConfig::with_thresholds(Some(0.5), Some(0.5));
        assert!(matches!(
            decide(&scores, &config),
            AutoAnswerOutcome::Decided { ref option_id, .. } if option_id == "a"
        ));
    }

    /// The literals are copied from the Phase 54 measurement report
    /// (54-BAKEOFF.md): model jev-1.14.0, pre-check 0.37, option 0.92.
    #[test]
    fn the_shipped_defaults_are_the_measured_ones() {
        assert_eq!(DEFAULT_MODEL, "jev-1.14.0");
        assert_eq!(DEFAULT_PRE_CHECK_THRESHOLD, Some(0.37));
        assert_eq!(DEFAULT_THRESHOLD, Some(0.92));
    }
}
