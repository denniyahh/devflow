//! Read-only per-phase attempt history assembled from existing DevFlow stores,
//! and the phase's decision ledger: questions auto-answer decided, questions
//! an operator standing answer decided, and questions escalated to the operator.

use crate::phase_id::PhaseId;
use crate::question::{AnswererKind, QuestionChoice, answerer_kind};
use crate::{agent_result, events, gates, question};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// One chronological point in a phase's history, with nearby retained
/// evidence attached to the event that produced it.
#[derive(Debug, Clone)]
pub struct AttemptEntry {
    pub timestamp: u64,
    pub event: Option<serde_json::Value>,
    pub capture_files: Vec<PathBuf>,
    pub review_files: Vec<PathBuf>,
}

/// The complete read-only attempt view for one phase.
#[derive(Debug, Clone)]
pub struct AttemptTimeline {
    pub phase: PhaseId,
    pub entries: Vec<AttemptEntry>,
}

/// Correlate schema-v1 events, retained capture generations, and review
/// artifacts without creating a second history store.
pub fn attempt_timeline(project_root: &Path, phase: PhaseId) -> AttemptTimeline {
    let indexed_events = phase_events(project_root, phase);

    let mut entries = indexed_events
        .into_iter()
        .map(|(timestamp, _, event)| AttemptEntry {
            timestamp,
            event: Some(event),
            capture_files: Vec::new(),
            review_files: Vec::new(),
        })
        .collect::<Vec<_>>();

    for generation in capture_generations(project_root, phase) {
        if let Some(index) = entries.iter().position(|entry| {
            entry
                .event
                .as_ref()
                .and_then(|event| event.get("stamp"))
                .and_then(|stamp| stamp.as_str())
                == Some(generation.stamp.as_str())
        }) {
            entries[index]
                .capture_files
                .extend(generation.capture_files);
            entries[index].review_files.extend(generation.review_files);
        } else {
            attach_artifacts(
                &mut entries,
                generation.timestamp,
                generation.capture_files,
                true,
            );
            attach_artifacts(
                &mut entries,
                generation.timestamp,
                generation.review_files,
                false,
            );
        }
    }
    for review in review_files(project_root, phase) {
        let timestamp = modified_timestamp(&review);
        attach_artifacts(&mut entries, timestamp, vec![review], false);
    }
    entries.sort_by_key(|entry| entry.timestamp);

    AttemptTimeline { phase, entries }
}

/// The phase's schema-v1 events from `.devflow/events.jsonl` with their
/// line index, in `(ts, line index)` order.
fn phase_events(project_root: &Path, phase: PhaseId) -> Vec<(u64, usize, serde_json::Value)> {
    let mut indexed_events = std::fs::read_to_string(events::events_path(project_root))
        .unwrap_or_default()
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let event = serde_json::from_str::<serde_json::Value>(line).ok()?;
            (event.get("v").and_then(|v| v.as_u64()) == Some(1)
                && phase.matches_json(event.get("phase")))
            .then(|| {
                let timestamp = event.get("ts").and_then(|ts| ts.as_u64()).unwrap_or(0);
                (timestamp, index, event)
            })
        })
        .collect::<Vec<_>>();
    indexed_events.sort_by_key(|(timestamp, index, _)| (*timestamp, *index));
    indexed_events
}

/// Human-readable history output; event summaries deliberately reuse the
/// schema-v1 formatter used by `devflow status`.
pub fn render_timeline(timeline: &AttemptTimeline) -> String {
    if timeline.entries.is_empty() {
        return format!("no attempts recorded for phase {}", timeline.phase);
    }

    let resolved = resolved_question_ids(timeline);
    let mut resolved_so_far = HashSet::new();
    let mut rendered = format!("attempt history for phase {}\n", timeline.phase);
    for entry in &timeline.entries {
        let summary = entry
            .event
            .as_ref()
            .map(events::describe)
            .unwrap_or_else(|| "retained artifact".into());
        rendered.push_str(&format!("[{}] {summary}\n", entry.timestamp));
        if let Some(event) = &entry.event {
            rendered.push_str(&question_rows(event, &resolved, &mut resolved_so_far));
        }
        for capture in &entry.capture_files {
            rendered.push_str(&format!("  capture: {}\n", capture.display()));
        }
        for review in &entry.review_files {
            rendered.push_str(&format!("  review: {}\n", review.display()));
        }
    }
    rendered.trim_end().to_string()
}

/// What history prints for a field an event did not record.
const MISSING_FIELD: &str = "<missing field>";

/// The `question_id`s some `question_answered` or `question_closed` event
/// resolves: an asked question outside this set is still open.
fn resolved_question_ids(timeline: &AttemptTimeline) -> HashSet<&str> {
    timeline
        .entries
        .iter()
        .filter_map(|entry| entry.event.as_ref())
        .filter(|event| {
            matches!(
                event.get("event").and_then(|kind| kind.as_str()),
                Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED)
            )
        })
        .filter_map(|event| event.get("question_id").and_then(|id| id.as_str()))
        .collect()
}

/// The indented sub-lines for a question, override, triage fallback,
/// standing-answer skip, override delivery or run discard event (D-16); empty for any other event. Only the first answer or close recorded for a `question_id` is
/// applied; a later one is shown as ignored.
fn question_rows<'a>(
    event: &'a serde_json::Value,
    resolved: &HashSet<&str>,
    resolved_so_far: &mut HashSet<&'a str>,
) -> String {
    let key = event.get("question_id").and_then(|id| id.as_str());
    let id = text_field(event, "question_id");
    match event.get("event").and_then(|kind| kind.as_str()) {
        Some(events::QUESTION_ASKED) => {
            let mut rows = format!("  question {id}: {}\n", text_field(event, "question"));
            rows.push_str(&format!("  options: {}\n", options_line(event)));
            if let Some(scored) = events::auto_answer_object(event) {
                let open = !key.is_some_and(|key| resolved.contains(key));
                let shown = if open && is_audit(Some(scored)) {
                    without_jev_pick(scored)
                } else {
                    scored.clone()
                };
                rows.push_str(&format!("  {}\n", auto_answer_line(&shown, false)));
            }
            if event.get("recommended").is_none() {
                rows.push_str(&format!("  recommended: {MISSING_FIELD}\n"));
            }
            if !key.is_some_and(|key| resolved.contains(key)) {
                rows.push_str("  answer: not yet answered\n");
            }
            rows
        }
        Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED)
            if key.is_some_and(|key| !resolved_so_far.insert(key)) =>
        {
            format!("  ignored {id}: already answered or closed by an earlier event\n")
        }
        Some(events::QUESTION_ANSWERED) => format!(
            "  answer {id}: {} by {} via {}\n",
            answer_text(event),
            current_answerer(&text_field(event, "answered_by")),
            current_policy(&text_field(event, "policy"))
        ),
        Some(events::QUESTION_CLOSED) => {
            format!("  closed {id}: {}\n", text_field(event, "reason"))
        }
        Some(events::QUESTION_OVERRIDDEN) => format!(
            "  override {id}: {} (was {}) by {}\n",
            answer_text(event),
            event
                .get("was")
                .map_or(MISSING_FIELD.into(), answer_value_text),
            text_field(event, "overridden_by")
        ),
        Some(_) if events::is_auto_answer_fallback(event) => {
            format!(
                "  auto-answer fell back for {id}: {}\n",
                text_field(event, "reason")
            )
        }
        Some(events::STANDING_ANSWER_SKIPPED) => {
            let rules = event.get("rules").and_then(|rules| rules.as_array());
            let rules = rules.map_or(MISSING_FIELD.into(), |rules| {
                rules
                    .iter()
                    .map(|rule| rule.as_str().map_or(rule.to_string(), String::from))
                    .map(|rule| gates::render_gate_context(&rule, usize::MAX))
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            format!(
                "  standing answer skipped for {id}: {} ({rules})\n",
                text_field(event, "reason")
            )
        }
        Some(events::OVERRIDES_DELIVERED) => {
            let count = event.get("override_ids").and_then(|ids| ids.as_array());
            let count = count.map_or(MISSING_FIELD.into(), |ids| ids.len().to_string());
            format!("  overrides delivered to the launch: {count}\n")
        }
        Some(events::RUN_DISCARDED) => {
            format!(
                "  run discarded: started at {}\n",
                text_field(event, "started_at")
            )
        }
        _ => String::new(),
    }
}

/// `<id> "<label>"[ (recommended)]` per option, in payload order.
fn options_line(event: &serde_json::Value) -> String {
    let Some(serde_json::Value::Array(options)) = event.get("options") else {
        return text_field(event, "options");
    };
    if options.is_empty() {
        return "(none)".into();
    }
    let recommended = event.get("recommended").and_then(|id| id.as_str());
    options
        .iter()
        .map(|option| {
            let is_recommended = recommended
                .is_some_and(|rec| option.get("id").and_then(|id| id.as_str()) == Some(rec));
            let mark = if is_recommended { " (recommended)" } else { "" };
            let label = text_field(option, "label");
            format!("{} \"{label}\"{mark}", text_field(option, "id"))
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// `option <id>` or `text "<text>"`, marking an empty text answer so it never
/// reads as an open question; any other shape is shown as recorded.
fn answer_text(event: &serde_json::Value) -> String {
    match event.get("answer") {
        Some(answer) if answer.get("option_id").is_some() => {
            format!("option {}", text_field(answer, "option_id"))
        }
        Some(answer) if answer.get("text").is_some() => {
            let text = text_field(answer, "text");
            let empty = if text.is_empty() { " (empty)" } else { "" };
            format!("text \"{text}\"{empty}")
        }
        _ => text_field(event, "answer"),
    }
}

/// A field as terminal-safe text, never truncated (D-16 keeps the full
/// text): a string as is, any other value as JSON, an absent one as
/// [`MISSING_FIELD`].
fn text_field(value: &serde_json::Value, key: &str) -> String {
    let raw = match value.get(key) {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => return MISSING_FIELD.into(),
    };
    gates::render_gate_context(&raw, usize::MAX)
}

/// The decision ledger of one phase (D-14): a fold over the event log, with
/// no store of its own. Questions auto-answer decided are in `decided`,
/// questions a standing answer decided are in `standing`; every other
/// question, answered by the operator or not, is in `escalated`.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct Ledger {
    pub phase: PhaseId,
    pub decided: Vec<LedgerEntry>,
    /// Questions an operator-written standing answer (`[[standing_answer]]`
    /// in devflow.toml) decided, D-07 of Phase 54.4.
    pub standing: Vec<LedgerEntry>,
    /// Questions auto-answer would have decided that the audit draw sent to
    /// the operator anyway (outcome `audit`, D-18 of Phase 54.4).
    pub audited: Vec<LedgerEntry>,
    pub escalated: Vec<LedgerEntry>,
}

impl Ledger {
    /// Every entry of every section: `decided`, `standing`, `audited`, then
    /// `escalated`.
    pub fn entries(&self) -> impl Iterator<Item = &LedgerEntry> {
        self.decided
            .iter()
            .chain(&self.standing)
            .chain(&self.audited)
            .chain(&self.escalated)
    }
}

/// One question in a [`Ledger`]. An optional field the log did not record
/// is absent from the JSON, never empty: an escalated question the operator
/// has not answered has no `answer` key.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct LedgerEntry {
    pub question_id: String,
    /// `ts` of the `question_asked` event.
    pub asked_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// The options array as recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Absent for a question triage decided: no gate was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_started_at: Option<String>,
    /// The object auto-answer scored for the question: scores and
    /// thresholds in force. Serialized as `auto_answer`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_answer: Option<serde_json::Value>,
    /// The standing answer that decided the question, `{name, option_id}`,
    /// as its `question_asked` recorded it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_answer: Option<serde_json::Value>,
    /// Why the question went to the operator; absent for a decided one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<LedgerFallback>,
    /// The first recorded answer; absent until one exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    /// The close reason when the question ended without an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<String>,
    /// Operator overrides of the answer, in log order.
    pub overrides: Vec<LedgerOverride>,
    /// The last override's answer, else `answer`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_answer: Option<serde_json::Value>,
    /// For an audited question the operator answered: whether the effective
    /// answer is Jev's pick. Absent otherwise, including an audit an agent
    /// answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jev_agreed: Option<bool>,
}

/// An operator's replacement of a triage answer, in log order.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct LedgerOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub override_id: Option<String>,
    pub answer: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overridden_by: Option<String>,
    /// `ts` of the `question_overridden` event.
    pub at: u64,
}

/// Why triage could not score a question, from its `triage_fallback` event.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct LedgerFallback {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The `reason` of a question that auto-answer did not score at all.
const NOT_AUTO_ANSWERED: &str = "not_auto_answered";

/// Fold the phase's question events from `.devflow/events.jsonl` into its
/// ledger. Only the first answer or close of a question applies, as in
/// `devflow history`; overrides apply in log order. The last `question_asked`
/// of a question sets its triage outcome and gate; it keeps the first one's
/// place.
pub fn ledger(project_root: &Path, phase: PhaseId) -> Ledger {
    let events = phase_events(project_root, phase);
    let mut entries: Vec<LedgerEntry> = Vec::new();
    let mut positions: std::collections::HashMap<String, usize> = Default::default();
    for (timestamp, _, event) in &events {
        if event_kind(event) != Some(events::QUESTION_ASKED) {
            continue;
        }
        let Some(id) = string_field(event, "question_id") else {
            continue;
        };
        // A later ask of the same question (an escalation of a decision whose
        // answer could not be recorded) replaces it in the first one's place.
        if let Some(&index) = positions.get(&id) {
            let first_asked_at = entries[index].asked_at;
            entries[index] = asked_entry(id, first_asked_at, event);
            continue;
        }
        positions.insert(id.clone(), entries.len());
        entries.push(asked_entry(id, *timestamp, event));
    }

    let mut resolved = HashSet::new();
    for (timestamp, _, event) in &events {
        let Some(&index) = event
            .get("question_id")
            .and_then(|id| id.as_str())
            .and_then(|id| positions.get(id))
        else {
            continue;
        };
        apply_event(&mut entries[index], *timestamp, event, &mut resolved, index);
    }

    let (mut decided, mut standing, mut audited, mut escalated) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for mut entry in entries {
        entry.effective_answer = entry
            .overrides
            .last()
            .map(|last| last.answer.clone())
            .or_else(|| entry.answer.clone());
        if entry.policy.as_deref() == Some(events::ANSWERING_POLICY_STANDING_ANSWER) {
            standing.push(entry);
            continue;
        }
        if is_audit(entry.auto_answer.as_ref()) {
            entry.jev_agreed = audit_agreement(&entry);
            let open =
                entry.answer.is_none() && entry.overrides.is_empty() && entry.closed.is_none();
            if open {
                entry.auto_answer = entry.auto_answer.as_ref().map(without_jev_pick);
            }
            audited.push(entry);
            continue;
        }
        entry.reason = escalation_reason(entry.auto_answer.as_ref());
        if entry.reason.is_none() {
            decided.push(entry);
        } else {
            escalated.push(entry);
        }
    }
    Ledger {
        phase,
        decided,
        standing,
        audited,
        escalated,
    }
}

/// A ledger entry from a `question_asked` event, with no answer yet.
fn asked_entry(question_id: String, asked_at: u64, event: &serde_json::Value) -> LedgerEntry {
    LedgerEntry {
        question_id,
        asked_at,
        stage: string_field(event, "stage"),
        kind: string_field(event, "kind"),
        question: string_field(event, "question"),
        options: event.get("options").cloned(),
        recommended: string_field(event, "recommended"),
        context: string_field(event, "context"),
        gate_id: string_field(event, "gate_id"),
        run_started_at: string_field(event, "run_started_at"),
        auto_answer: events::auto_answer_object(event).cloned(),
        standing_answer: event.get(events::STANDING_ANSWER_KEY).cloned(),
        reason: None,
        fallback: None,
        answer: None,
        answered_by: None,
        policy: None,
        closed: None,
        overrides: Vec::new(),
        effective_answer: None,
        jev_agreed: None,
    }
}

/// Apply an answer, close, override or triage fallback to its entry.
fn apply_event(
    entry: &mut LedgerEntry,
    timestamp: u64,
    event: &serde_json::Value,
    resolved: &mut HashSet<usize>,
    index: usize,
) {
    match event_kind(event) {
        Some(events::QUESTION_ANSWERED) if resolved.insert(index) => {
            entry.answer = Some(event.get("answer").cloned().unwrap_or_default());
            entry.answered_by = string_field(event, "answered_by");
            entry.policy = string_field(event, "policy");
        }
        Some(events::QUESTION_CLOSED) if resolved.insert(index) => {
            entry.closed = Some(string_field(event, "reason").unwrap_or(MISSING_FIELD.into()));
        }
        Some(events::QUESTION_OVERRIDDEN) => entry.overrides.push(LedgerOverride {
            override_id: string_field(event, "override_id"),
            answer: event.get("answer").cloned().unwrap_or_default(),
            was: event.get("was").cloned(),
            overridden_by: string_field(event, "overridden_by"),
            at: timestamp,
        }),
        Some(_) if events::is_auto_answer_fallback(event) => {
            entry.fallback = Some(LedgerFallback {
                reason: string_field(event, "reason").unwrap_or(MISSING_FIELD.into()),
                detail: string_field(event, "detail"),
            });
        }
        _ => {}
    }
}

/// The `auto_answer` outcome of a question the audit draw sent to the
/// operator although Jev would have decided it (D-18).
const AUDIT_OUTCOME: &str = "audit";

/// The `auto_answer` keys that carry Jev's pick, hidden while an audit is
/// open so the pick cannot anchor the operator's answer.
const JEV_PICK_KEYS: [&str; 3] = ["top_option", "top_probability", "pre_check"];

/// Whether `auto_answer` records an audited question.
fn is_audit(auto_answer: Option<&serde_json::Value>) -> bool {
    auto_answer
        .and_then(|auto_answer| auto_answer.get("outcome"))
        .and_then(|outcome| outcome.as_str())
        == Some(AUDIT_OUTCOME)
}

/// A copy of `auto_answer` without Jev's pick.
fn without_jev_pick(auto_answer: &serde_json::Value) -> serde_json::Value {
    let mut shown = auto_answer.clone();
    if let Some(fields) = shown.as_object_mut() {
        for key in JEV_PICK_KEYS {
            fields.remove(key);
        }
    }
    shown
}

/// Whether an audited question's effective answer is Jev's pick; `None`
/// unless the operator gave its first answer, since only the operator's
/// unanchored answer measures Jev (an own-words answer never agrees).
fn audit_agreement(entry: &LedgerEntry) -> Option<bool> {
    let answered_by = entry.answered_by.as_deref()?;
    if answerer_kind(answered_by) != AnswererKind::Operator {
        return None;
    }
    let effective = entry.effective_answer.as_ref()?;
    let pick = entry.auto_answer.as_ref()?.get("top_option")?.as_str()?;
    let chosen = effective.get("option_id").and_then(|id| id.as_str());
    Some(chosen == Some(pick))
}

/// `None` for a question triage decided; otherwise why it was escalated.
fn escalation_reason(auto_answer: Option<&serde_json::Value>) -> Option<String> {
    let Some(auto_answer) = auto_answer else {
        return Some(NOT_AUTO_ANSWERED.into());
    };
    let outcome = auto_answer
        .get("outcome")
        .and_then(|outcome| outcome.as_str());
    if outcome == Some("decided") {
        return None;
    }
    let reason = auto_answer.get("reason").and_then(|reason| reason.as_str());
    Some(reason.or(outcome).unwrap_or(MISSING_FIELD).into())
}

fn event_kind(event: &serde_json::Value) -> Option<&str> {
    event.get("event").and_then(|kind| kind.as_str())
}

fn string_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(String::from)
}

/// One question the operator overrode that no launched agent has been given
/// yet (D-17), merged across its pending overrides: `now` is the latest
/// answer, `was` the answer the first of them replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PendingOverride {
    pub question_id: String,
    /// The text of the question's last `question_asked`, when one is logged.
    pub question: Option<String>,
    pub now: QuestionChoice,
    pub was: Option<QuestionChoice>,
    /// Every merged override's `override_id`, in log line order.
    pub override_ids: Vec<String>,
}

/// The operator's overrides in `run_started_at`'s run of `phase` that no
/// `overrides_delivered` line of that run names, one per question in the order
/// of each question's first pending override, by events.jsonl line order.
/// Delivery is matched by `override_id`, never by `ts`. An override whose
/// `overridden_by` is not an operator, or that lacks an `override_id` or a
/// readable `answer`, is not pending: it cannot be truthfully delivered.
pub fn pending_overrides(
    project_root: &Path,
    phase: PhaseId,
    run_started_at: &str,
) -> Vec<PendingOverride> {
    let mut events = phase_events(project_root, phase);
    events.sort_by_key(|(_, line, _)| *line);
    let in_run = |event: &serde_json::Value| {
        string_field(event, "run_started_at").as_deref() == Some(run_started_at)
    };
    let delivered: HashSet<String> = events
        .iter()
        .filter(|(_, _, event)| {
            event_kind(event) == Some(events::OVERRIDES_DELIVERED) && in_run(event)
        })
        .filter_map(|(_, _, event)| event.get("override_ids")?.as_array().cloned())
        .flatten()
        .filter_map(|id| id.as_str().map(String::from))
        .collect();
    let mut pending: Vec<PendingOverride> = Vec::new();
    for (_, _, event) in &events {
        if event_kind(event) != Some(events::QUESTION_OVERRIDDEN) || !in_run(event) {
            continue;
        }
        let by_operator = string_field(event, "overridden_by")
            .is_some_and(|by| answerer_kind(&by) == AnswererKind::Operator);
        let (Some(question_id), Some(override_id), Some(now)) = (
            string_field(event, "question_id"),
            string_field(event, "override_id"),
            choice_field(event, "answer"),
        ) else {
            continue;
        };
        if !by_operator || delivered.contains(&override_id) {
            continue;
        }
        match pending.iter_mut().find(|p| p.question_id == question_id) {
            Some(merged) => {
                merged.now = now;
                merged.override_ids.push(override_id);
            }
            None => pending.push(PendingOverride {
                question: asked_question_text(&events, &question_id),
                question_id,
                now,
                was: choice_field(event, "was"),
                override_ids: vec![override_id],
            }),
        }
    }
    pending
}

/// The text of the last `question_asked` of `question_id`.
fn asked_question_text(
    events: &[(u64, usize, serde_json::Value)],
    question_id: &str,
) -> Option<String> {
    events
        .iter()
        .rev()
        .map(|(_, _, event)| event)
        .filter(|event| event_kind(event) == Some(events::QUESTION_ASKED))
        .find(|event| string_field(event, "question_id").as_deref() == Some(question_id))
        .and_then(|event| string_field(event, "question"))
}

fn choice_field(event: &serde_json::Value, key: &str) -> Option<QuestionChoice> {
    serde_json::from_value(event.get(key)?.clone()).ok()
}

/// The ledger as text: a `Decided (N)` section, then `Standing answers (N)`,
/// `Audited (N)`, then `Escalated (N)`.
pub fn render_ledger(ledger: &Ledger) -> String {
    let mut rendered = format!("decision ledger for phase {}\n", ledger.phase);
    for (heading, entries) in [
        ("Decided", &ledger.decided),
        ("Standing answers", &ledger.standing),
        ("Audited", &ledger.audited),
        ("Escalated", &ledger.escalated),
    ] {
        rendered.push_str(&format!("{heading} ({})\n", entries.len()));
        if entries.is_empty() {
            rendered.push_str("  none\n");
        }
        for entry in entries {
            rendered.push_str(&ledger_entry_block(entry));
        }
    }
    rendered.trim_end().to_string()
}

/// Optional text as terminal-safe text, an absent value as [`MISSING_FIELD`].
fn safe_text(text: Option<&str>) -> String {
    text.map_or(MISSING_FIELD.into(), |text| {
        gates::render_gate_context(text, usize::MAX)
    })
}

/// One entry: header, options, triage, answer and overrides.
fn ledger_entry_block(entry: &LedgerEntry) -> String {
    let gate = entry
        .gate_id
        .as_deref()
        .map(|gate| format!(", gate {}", safe_text(Some(gate))))
        .unwrap_or_default();
    let mut block = format!(
        "  {} ({}, {}{gate}): {}\n",
        gates::render_gate_context(&entry.question_id, usize::MAX),
        safe_text(entry.stage.as_deref()),
        safe_text(entry.kind.as_deref()),
        safe_text(entry.question.as_deref())
    );
    let options = serde_json::json!({"options": entry.options, "recommended": entry.recommended});
    block.push_str(&format!("    options: {}\n", options_line(&options)));
    if let Some(reason) = &entry.reason {
        block.push_str(&format!("    reason: {}\n", safe_text(Some(reason))));
    }
    if let Some(auto_answer) = &entry.auto_answer {
        block.push_str(&format!("    {}\n", auto_answer_line(auto_answer, true)));
    }
    if let Some(rule) = &entry.standing_answer {
        block.push_str(&format!(
            "    standing answer: {} chose {}\n",
            text_field(rule, "name"),
            text_field(rule, "option_id")
        ));
    }
    if let Some(fallback) = &entry.fallback {
        block.push_str(&format!(
            "    fallback: {} {}\n",
            safe_text(Some(&fallback.reason)),
            safe_text(fallback.detail.as_deref())
        ));
    }
    block.push_str(&format!("    {}\n", ledger_answer_line(entry)));
    for change in &entry.overrides {
        block.push_str(&format!(
            "    override {}: {} (was {}) by {} at {}\n",
            safe_text(change.override_id.as_deref()),
            answer_value_text(&change.answer),
            change
                .was
                .as_ref()
                .map_or(MISSING_FIELD.into(), answer_value_text),
            safe_text(change.overridden_by.as_deref()),
            change.at
        ));
    }
    if let (false, Some(effective)) = (entry.overrides.is_empty(), &entry.effective_answer) {
        block.push_str(&format!(
            "    effective answer: {}\n",
            answer_value_text(effective)
        ));
    }
    if let Some(line) = audit_line(entry) {
        block.push_str(&format!("    {line}\n"));
    }
    block
}

/// `audit: ...` for an audited entry: whether Jev agreed with the operator,
/// who answered it when that was not the operator, or that it is closed or
/// still open.
fn audit_line(entry: &LedgerEntry) -> Option<String> {
    if !is_audit(entry.auto_answer.as_ref()) {
        return None;
    }
    Some(match (entry.jev_agreed, &entry.answer, &entry.closed) {
        (Some(true), _, _) => "audit: Jev agreed".into(),
        (Some(false), _, _) => "audit: Jev disagreed".into(),
        (None, Some(_), _) => format!(
            "audit: answered by {}, not scored",
            safe_text(
                entry
                    .answered_by
                    .as_deref()
                    .map(current_answerer)
                    .as_deref()
            )
        ),
        (None, None, Some(_)) => "audit: closed".into(),
        (None, None, None) => "audit: open, Jev's pick is hidden until you answer".into(),
    })
}

/// `answer: ...` for an answered, closed or still open question.
fn ledger_answer_line(entry: &LedgerEntry) -> String {
    match (&entry.answer, &entry.closed) {
        (Some(answer), _) => format!(
            "answer: {} by {} via {}",
            answer_value_text(answer),
            safe_text(
                entry
                    .answered_by
                    .as_deref()
                    .map(current_answerer)
                    .as_deref()
            ),
            safe_text(entry.policy.as_deref().map(current_policy).as_deref())
        ),
        (None, Some(reason)) => format!("answer: none, closed ({})", safe_text(Some(reason))),
        (None, None) => "answer: no answer yet — answer it with devflow gate answer".into(),
    }
}

/// [`answer_text`] for a bare answer value.
fn answer_value_text(answer: &serde_json::Value) -> String {
    answer_text(&serde_json::json!({ "answer": answer }))
}

/// `answered_by` as shown: an auto-answer recorded under the old prefix
/// reads by its current `auto:` name. The ledger's data keeps what was
/// recorded.
fn current_answerer(answered_by: &str) -> String {
    match answered_by.strip_prefix(question::LEGACY_ANSWERER_PREFIX) {
        Some(model) => format!("auto:{model}"),
        None => answered_by.to_string(),
    }
}

/// `policy` as shown: an auto-answer policy recorded under the old name
/// reads by its current one.
fn current_policy(policy: &str) -> String {
    if policy == events::LEGACY_ANSWERING_POLICY {
        events::ANSWERING_POLICY_AUTO_ANSWER.to_string()
    } else {
        policy.to_string()
    }
}

/// `auto-answer: <outcome>, pre-check .., top probability ..[, model ..]`.
/// `with_model` is the ledger's (D-03 keeps the pinned model there);
/// history shows no model.
fn auto_answer_line(auto_answer: &serde_json::Value, with_model: bool) -> String {
    let outcome = text_field(auto_answer, "outcome");
    let head = if outcome == "decided" {
        format!("decided {}", text_field(auto_answer, "top_option"))
    } else if auto_answer.get("reason").is_some() {
        format!("{outcome} {}", text_field(auto_answer, "reason"))
    } else {
        outcome
    };
    let pre_check = match auto_answer.get("pre_check") {
        Some(_) => format!(
            "pre-check {} (threshold {})",
            text_field(auto_answer, "pre_check"),
            text_field(auto_answer, "pre_check_threshold")
        ),
        None => format!(
            "pre-check threshold {}",
            text_field(auto_answer, "pre_check_threshold")
        ),
    };
    let top = match auto_answer.get("top_probability") {
        Some(_) => format!(
            "top probability {} for {} (threshold {})",
            text_field(auto_answer, "top_probability"),
            text_field(auto_answer, "top_option"),
            text_field(auto_answer, "threshold")
        ),
        None => format!(
            "top probability threshold {}",
            text_field(auto_answer, "threshold")
        ),
    };
    let model = if with_model {
        format!(", model {}", text_field(auto_answer, "model"))
    } else {
        String::new()
    };
    format!("auto-answer: {head}, {pre_check}, {top}{model}")
}

struct CaptureGeneration {
    stamp: String,
    timestamp: u64,
    sequence: u64,
    capture_files: Vec<PathBuf>,
    review_files: Vec<PathBuf>,
}

fn capture_generations(project_root: &Path, phase: PhaseId) -> Vec<CaptureGeneration> {
    let dir = agent_result::history_dir(project_root, phase);
    let Ok(files) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut generations: BTreeMap<String, CaptureGeneration> = BTreeMap::new();
    for file in files.flatten() {
        let path = file.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let stamp = name
            .strip_suffix("-stdout")
            .or_else(|| name.strip_suffix("-exit"))
            .or_else(|| name.strip_suffix("-REVIEW.md"));
        let Some(stamp) = stamp else { continue };
        let Some(nanos) = stamp
            .split('-')
            .next()
            .and_then(|value| value.parse::<u128>().ok())
        else {
            continue;
        };
        let timestamp = (nanos / 1_000_000_000).min(u64::MAX as u128) as u64;
        let sequence = stamp
            .split('-')
            .nth(1)
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let generation =
            generations
                .entry(stamp.to_string())
                .or_insert_with(|| CaptureGeneration {
                    stamp: stamp.to_string(),
                    timestamp,
                    sequence,
                    capture_files: Vec::new(),
                    review_files: Vec::new(),
                });
        if name.ends_with("-REVIEW.md") {
            generation.review_files.push(path);
        } else {
            generation.capture_files.push(path);
        }
    }
    let mut generations = generations.into_values().collect::<Vec<_>>();
    for generation in &mut generations {
        generation.capture_files.sort();
        generation.review_files.sort();
    }
    generations.sort_by_key(|generation| (generation.timestamp, generation.sequence));
    generations
}

fn review_files(project_root: &Path, phase: PhaseId) -> Vec<PathBuf> {
    let phases = project_root.join(".planning").join("phases");
    let prefix = format!("{padded}-", padded = phase.padded());
    let mut reviews = Vec::new();
    let Ok(dirs) = std::fs::read_dir(phases) else {
        return reviews;
    };
    for dir in dirs.flatten() {
        if !dir
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(&prefix))
        {
            continue;
        }
        collect_reviews(&dir.path(), &mut reviews);
    }
    reviews.sort_by_key(|path| (modified_timestamp(path), path.clone()));
    reviews
}

fn collect_reviews(dir: &Path, reviews: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            collect_reviews(&path, reviews);
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("REVIEW.md"))
        {
            reviews.push(path);
        }
    }
}

fn modified_timestamp(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn attach_artifacts(
    entries: &mut Vec<AttemptEntry>,
    timestamp: u64,
    files: Vec<PathBuf>,
    captures: bool,
) {
    if entries.is_empty() {
        entries.push(AttemptEntry {
            timestamp,
            event: None,
            capture_files: Vec::new(),
            review_files: Vec::new(),
        });
    }
    let index = entries
        .iter()
        .rposition(|entry| entry.timestamp <= timestamp)
        .unwrap_or(0);
    if captures {
        entries[index].capture_files.extend(files);
    } else {
        entries[index].review_files.extend(files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn seed_event_log(root: &Path) {
        let path = events::events_path(root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            concat!(
                r#"{"v":1,"ts":30,"phase":16,"event":"hook_run","hook":"Merge"}"#,
                "\n",
                r#"{"v":1,"ts":10,"phase":16,"event":"transition","to":"code"}"#,
                "\n",
                r#"{"v":1,"ts":20,"phase":16,"event":"gate_fired","stage":"validate"}"#,
                "\n",
                r#"{"v":1,"ts":21,"phase":16,"event":"capture_archived","stage":"validate","stamp":"20000000000-0"}"#,
                "\n",
                r#"{"v":1,"ts":15,"phase":99,"event":"workflow_started"}"#,
                "\n",
            ),
        )
        .unwrap();
    }

    /// Render the timeline of phase 53 from these event lines, in order.
    fn render_events(events: &[serde_json::Value]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(path, lines).unwrap();
        render_timeline(&attempt_timeline(dir.path(), PhaseId::new(53)))
    }

    fn asked(ts: u64, question_id: &str, question: &str) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::QUESTION_ASKED,
            "stage": "code", "question_id": question_id, "gate_id": "g-1",
            "kind": "decision", "question": question,
            "options": [
                {"id": "keep", "label": "Keep the cache"},
                {"id": "drop", "label": "Drop the cache", "description": "slower"},
            ],
            "context": null, "recommended": "keep",
        })
    }

    fn answered(ts: u64, question_id: &str, answer: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::QUESTION_ANSWERED,
            "stage": "code", "question_id": question_id, "gate_id": "g-1",
            "answer": answer, "policy": events::ANSWERING_POLICY_OPERATOR_VIA_GATE,
            "answered_by": "operator",
        })
    }

    fn closed(ts: u64, question_id: &str, reason: &str) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::QUESTION_CLOSED,
            "stage": "code", "question_id": question_id, "gate_id": "g-1",
            "reason": reason, "closed_by": null,
        })
    }

    /// `asked` with a `triage` object of this outcome; a decided question
    /// has no gate.
    fn triaged(
        ts: u64,
        question_id: &str,
        outcome: &str,
        reason: Option<&str>,
    ) -> serde_json::Value {
        let mut event = asked(ts, question_id, "Keep the cache?");
        let mut triage = serde_json::json!({
            "outcome": outcome, "pre_check": 0.93, "top_option": "keep",
            "top_probability": 0.91, "threshold": 0.85,
            "pre_check_threshold": 0.8, "model": "jev-test",
        });
        if let Some(reason) = reason {
            triage["reason"] = serde_json::json!(reason);
        }
        event["triage"] = triage;
        if outcome == "decided" {
            event.as_object_mut().unwrap().remove("gate_id");
        }
        event
    }

    fn triage_answered(ts: u64, question_id: &str) -> serde_json::Value {
        let mut event = answered(ts, question_id, serde_json::json!({"option_id": "keep"}));
        event["policy"] = serde_json::json!(events::ANSWERING_POLICY_AUTO_ANSWER);
        event["answered_by"] = serde_json::json!(crate::auto_answer::AUTO_ANSWERER);
        event.as_object_mut().unwrap().remove("gate_id");
        event
    }

    fn overridden(ts: u64, question_id: &str, answer: &str, was: &str) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::QUESTION_OVERRIDDEN,
            "question_id": question_id, "override_id": format!("o-{ts}"),
            "answer": {"option_id": answer}, "was": {"option_id": was},
            "overridden_by": "operator", "run_started_at": "100",
        })
    }

    /// The ledger of phase 53 from these event lines, in order.
    fn ledger_of(events: &[serde_json::Value]) -> Ledger {
        let dir = tempfile::tempdir().unwrap();
        let path = events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(path, lines).unwrap();
        ledger(dir.path(), PhaseId::new(53))
    }

    fn ids(entries: &[LedgerEntry]) -> Vec<&str> {
        entries
            .iter()
            .map(|entry| entry.question_id.as_str())
            .collect()
    }

    /// Three questions written with the record names of one binary: `q-1`
    /// auto-answer decided, `q-2` fell back and the operator answered it,
    /// `q-3` was never scored. `old` writes the names a binary before the
    /// auto-answer rename wrote.
    fn three_question_log(old: bool) -> Vec<serde_json::Value> {
        let (key, policy, answerer, fallback_event) = if old {
            ("triage", "triage", "triage:jev", "triage_fallback")
        } else {
            (
                "auto_answer",
                "auto_answer",
                "auto:jev",
                "auto_answer_fallback",
            )
        };
        let scored = |outcome: &str, reason: Option<&str>| {
            let mut object = serde_json::json!({
                "outcome": outcome, "pre_check": 0.93, "top_option": "keep",
                "top_probability": 0.91, "threshold": 0.85,
                "pre_check_threshold": 0.8, "model": "jev-1.14.0",
            });
            if let Some(reason) = reason {
                object["reason"] = serde_json::json!(reason);
            }
            object
        };
        let mut decided = asked(10, "q-1", "Keep the cache?");
        decided[key] = scored("decided", None);
        decided.as_object_mut().unwrap().remove("gate_id");
        let mut decided_answer = answered(11, "q-1", serde_json::json!({"option_id": "keep"}));
        decided_answer["policy"] = serde_json::json!(policy);
        decided_answer["answered_by"] = serde_json::json!(answerer);
        decided_answer.as_object_mut().unwrap().remove("gate_id");
        let mut fell_back = asked(20, "q-2", "Drop the cache?");
        fell_back[key] = scored("fallback", Some("timeout"));
        let fallback = serde_json::json!({
            "v": 1, "ts": 21, "phase": 53, "event": fallback_event,
            "question_id": "q-2", "run_started_at": "100",
            "reason": "timeout", "detail": "no reply in 5 s",
        });
        vec![
            decided,
            decided_answer,
            fell_back,
            fallback,
            answered(22, "q-2", serde_json::json!({"option_id": "drop"})),
            asked(30, "q-3", "Rename the cache?"),
            answered(31, "q-3", serde_json::json!({"option_id": "keep"})),
        ]
    }

    /// The auto-answer rows of a rendered history.
    fn auto_answer_rows(rendered: &str) -> Vec<String> {
        rendered
            .lines()
            .filter(|line| line.starts_with("  auto-answer"))
            .map(String::from)
            .collect()
    }

    #[test]
    fn an_old_name_log_folds_like_a_new_name_log() {
        let (old, new) = (three_question_log(true), three_question_log(false));
        let (old_ledger, new_ledger) = (ledger_of(&old), ledger_of(&new));

        assert_eq!(ids(&new_ledger.decided), ["q-1"]);
        assert_eq!(ids(&new_ledger.escalated), ["q-2", "q-3"]);
        assert_eq!(ids(&old_ledger.decided), ids(&new_ledger.decided));
        assert_eq!(ids(&old_ledger.escalated), ids(&new_ledger.escalated));
        let reasons = |ledger: &Ledger| -> Vec<Option<String>> {
            ledger.escalated.iter().map(|e| e.reason.clone()).collect()
        };
        assert_eq!(
            reasons(&new_ledger),
            [
                Some("timeout".to_string()),
                Some(NOT_AUTO_ANSWERED.to_string())
            ]
        );
        assert_eq!(reasons(&old_ledger), reasons(&new_ledger));
        let fallbacks = |ledger: &Ledger| -> Vec<Option<String>> {
            ledger
                .escalated
                .iter()
                .map(|e| e.fallback.as_ref().map(|f| f.reason.clone()))
                .collect()
        };
        assert_eq!(fallbacks(&new_ledger), [Some("timeout".to_string()), None]);
        assert_eq!(fallbacks(&old_ledger), fallbacks(&new_ledger));
        let scored = |ledger: &Ledger| -> Vec<Option<serde_json::Value>> {
            ledger
                .decided
                .iter()
                .chain(&ledger.escalated)
                .map(|e| e.auto_answer.clone())
                .collect()
        };
        assert!(scored(&new_ledger)[0].is_some(), "{new_ledger:?}");
        assert_eq!(scored(&old_ledger), scored(&new_ledger));

        let json = serde_json::to_value(&new_ledger).unwrap();
        assert_eq!(
            json["decided"][0]["auto_answer"]["outcome"], "decided",
            "{json}"
        );
        assert!(json["decided"][0].get("triage").is_none(), "{json}");

        let (old_rows, new_rows) = (
            auto_answer_rows(&render_events(&old)),
            auto_answer_rows(&render_events(&new)),
        );
        assert!(
            new_rows
                .iter()
                .any(|row| row.starts_with("  auto-answer: decided keep")),
            "{new_rows:#?}"
        );
        assert!(
            new_rows.contains(&"  auto-answer fell back for q-2: timeout".to_string()),
            "{new_rows:#?}"
        );
        assert_eq!(old_rows, new_rows);
    }

    #[test]
    fn history_output_names_auto_answer_and_no_model_in_either_log_format() {
        let (old, new) = (three_question_log(true), three_question_log(false));
        let (old_history, new_history) = (render_events(&old), render_events(&new));

        assert_eq!(old_history, new_history);
        for history in [&old_history, &new_history] {
            assert!(!history.contains("triage"), "{history}");
            assert!(!history.contains("jev-"), "{history}");
            assert!(history.contains("by auto:jev via auto_answer"), "{history}");
        }

        // Control: the ledger keeps the pinned model and shows the old
        // answerer by its current name, while its JSON keeps what was recorded.
        let old_ledger = ledger_of(&old);
        let ledger_text = render_ledger(&old_ledger);
        assert!(ledger_text.contains("jev-1.14.0"), "{ledger_text}");
        assert!(
            ledger_text.contains("by auto:jev via auto_answer"),
            "{ledger_text}"
        );
        let json = serde_json::to_value(&old_ledger).unwrap();
        assert_eq!(json["decided"][0]["answered_by"], "triage:jev", "{json}");
        assert_eq!(json["decided"][0]["policy"], "triage", "{json}");
    }

    #[test]
    fn an_escalated_entry_has_no_answer_field() {
        let mut events = vec![
            triaged(10, "q-decided", "decided", None),
            triage_answered(11, "q-decided"),
            triaged(
                12,
                "q-escalated",
                "escalated",
                Some("top_probability_below_threshold"),
            ),
        ];
        let json = serde_json::to_value(ledger_of(&events)).unwrap();
        assert!(json["escalated"][0].get("answer").is_none(), "{json}");
        assert!(json["decided"][0].get("answer").is_some(), "{json}");

        events.push(answered(
            13,
            "q-escalated",
            serde_json::json!({"option_id": "drop"}),
        ));
        let json = serde_json::to_value(ledger_of(&events)).unwrap();
        assert_eq!(
            json["escalated"][0].get("answer"),
            Some(&serde_json::json!({"option_id": "drop"})),
            "{json}"
        );
    }

    #[test]
    fn an_empty_phase_lists_two_empty_sections() {
        let ledger = ledger_of(&[]);
        assert!(ledger.decided.is_empty() && ledger.escalated.is_empty());

        let rendered = render_ledger(&ledger);
        assert!(rendered.contains("Decided (0)\n  none\n"), "{rendered}");
        assert!(rendered.ends_with("Escalated (0)\n  none"), "{rendered}");
        let json = serde_json::to_value(&ledger).unwrap();
        assert_eq!(json["decided"], serde_json::json!([]), "{json}");
        assert_eq!(json["escalated"], serde_json::json!([]), "{json}");
    }

    fn skipped(ts: u64, question_id: &str, reason: &str, rules: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::STANDING_ANSWER_SKIPPED,
            "stage": "code", "question_id": question_id, "reason": reason, "rules": rules,
        })
    }

    #[test]
    fn a_standing_answer_skip_is_a_history_row() {
        let rendered = render_events(&[
            asked(10, "q-1", "Research before planning?"),
            skipped(11, "q-1", "conflict", &["a", "b"]),
            skipped(12, "q-1", "recommendation_differs", &["research-first"]),
        ]);
        assert!(
            rendered.contains("  standing answer skipped for q-1: conflict (a, b)"),
            "{rendered}"
        );
        assert!(
            rendered.contains(
                "  standing answer skipped for q-1: recommendation_differs (research-first)"
            ),
            "{rendered}"
        );
    }

    #[test]
    fn a_rule_answer_is_a_history_row() {
        let mut rule_answer = answered(11, "q-1", serde_json::json!({"option_id": "research"}));
        rule_answer["policy"] = serde_json::json!(events::ANSWERING_POLICY_STANDING_ANSWER);
        rule_answer["answered_by"] = serde_json::json!("rule:research-first");
        rule_answer.as_object_mut().unwrap().remove("gate_id");

        let rendered = render_events(&[asked(10, "q-1", "Research before planning?"), rule_answer]);
        assert!(
            rendered.contains(
                "  answer q-1: option research by rule:research-first via standing_answer"
            ),
            "{rendered}"
        );
    }

    /// The question ids of the ledger JSON's `section`, empty when it has none.
    fn section_ids<'a>(json: &'a serde_json::Value, section: &str) -> Vec<&'a str> {
        json[section]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| entry["question_id"].as_str().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A question auto-answer audited: Jev picked `b` at 0.97, pre-check 0.9.
    fn audited_asked(ts: u64, question_id: &str) -> serde_json::Value {
        let mut event = asked(ts, question_id, "Which budget?");
        event["options"] = serde_json::json!([
            {"id": "a", "label": "Thirty seconds"},
            {"id": "b", "label": "Sixty seconds"},
        ]);
        event["recommended"] = serde_json::json!("a");
        event["auto_answer"] = serde_json::json!({
            "outcome": "audit", "pre_check": 0.9, "top_option": "b",
            "top_probability": 0.97, "threshold": 0.92,
            "pre_check_threshold": 0.37, "model": "jev-test",
            "audit_draw": 0.04, "audit_rate": 0.1,
        });
        event
    }

    /// An answer to `question_id` with option `option` by `answered_by`.
    fn answered_by(ts: u64, question_id: &str, option: &str, by: &str) -> serde_json::Value {
        let mut event = answered(ts, question_id, serde_json::json!({"option_id": option}));
        event["answered_by"] = serde_json::json!(by);
        event
    }

    /// The single entry of the ledger's `audited` section, as JSON.
    fn only_audited(ledger: &Ledger) -> serde_json::Value {
        let json = serde_json::to_value(ledger).unwrap();
        let audited = json["audited"].as_array().cloned().unwrap_or_default();
        assert_eq!(audited.len(), 1, "{json:#}");
        audited[0].clone()
    }

    #[test]
    fn an_open_audit_hides_jevs_pick_in_the_ledger() {
        let ledger = ledger_of(&[audited_asked(10, "q-audit")]);
        assert_eq!(ids(&ledger.audited), ["q-audit"]);
        assert!(ledger.escalated.is_empty(), "{:?}", ids(&ledger.escalated));
        let entry = only_audited(&ledger);
        for key in ["top_option", "top_probability", "pre_check"] {
            assert!(
                entry["auto_answer"].get(key).is_none(),
                "an open audit shows {key}: {entry:#}"
            );
        }
        let text = render_ledger(&ledger);
        assert!(text.contains("Audited (1)"), "{text}");
        assert!(
            text.contains("audit: open, Jev's pick is hidden until you answer"),
            "{text}"
        );
        assert!(!text.contains("0.97"), "{text}");
    }

    #[test]
    fn an_answered_audit_shows_the_pick_and_whether_jev_agreed() {
        let disagreed = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "a", "op"),
        ]);
        let text = render_ledger(&disagreed);
        assert!(text.contains("0.97"), "{text}");
        assert!(text.contains("audit: Jev disagreed"), "{text}");
        assert_eq!(only_audited(&disagreed)["jev_agreed"], false);

        let agreed = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "b", "op"),
        ]);
        assert!(render_ledger(&agreed).contains("audit: Jev agreed"));
        assert_eq!(only_audited(&agreed)["jev_agreed"], true);

        let overridden_to_b = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "a", "op"),
            overridden(12, "q-audit", "b", "a"),
        ]);
        assert!(render_ledger(&overridden_to_b).contains("audit: Jev agreed"));
        assert_eq!(only_audited(&overridden_to_b)["jev_agreed"], true);
    }

    #[test]
    fn an_open_audit_hides_jevs_pick_in_history() {
        let open = render_events(&[audited_asked(10, "q-audit")]);
        assert!(!open.contains("0.97"), "{open}");
        assert!(!open.contains(" for b"), "{open}");

        let answered = render_events(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "a", "op"),
        ]);
        assert!(answered.contains("0.97"), "{answered}");
        assert!(answered.contains(" for b"), "{answered}");
    }

    #[test]
    fn an_agent_answer_to_an_audit_is_not_scored() {
        let by_agent = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "b", "agent:helper"),
        ]);
        assert_eq!(ids(&by_agent.audited), ["q-audit"]);
        let entry = only_audited(&by_agent);
        assert!(entry.get("jev_agreed").is_none(), "{entry:#}");
        let text = render_ledger(&by_agent);
        assert!(
            text.contains("audit: answered by agent:helper, not scored"),
            "{text}"
        );
        assert!(!text.contains("audit: Jev agreed"), "{text}");
        assert!(!text.contains("audit: Jev disagreed"), "{text}");

        let then_overridden = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "b", "agent:helper"),
            overridden(12, "q-audit", "b", "b"),
        ]);
        let entry = only_audited(&then_overridden);
        assert!(entry.get("jev_agreed").is_none(), "{entry:#}");

        // Control: the same audit answered by the operator is scored.
        let by_operator = ledger_of(&[
            audited_asked(10, "q-audit"),
            answered_by(11, "q-audit", "b", "op"),
        ]);
        assert_eq!(only_audited(&by_operator)["jev_agreed"], true);
        assert!(render_ledger(&by_operator).contains("audit: Jev agreed"));
    }

    #[test]
    fn a_standing_answer_is_its_own_ledger_section() {
        let mut rule_asked = asked(10, "q-rule", "Research before planning?");
        rule_asked["standing_answer"] =
            serde_json::json!({"name": "research-first", "option_id": "keep"});
        rule_asked.as_object_mut().unwrap().remove("gate_id");
        let mut rule_answer = answered(11, "q-rule", serde_json::json!({"option_id": "keep"}));
        rule_answer["policy"] = serde_json::json!(events::ANSWERING_POLICY_STANDING_ANSWER);
        rule_answer["answered_by"] = serde_json::json!("rule:research-first");
        rule_answer.as_object_mut().unwrap().remove("gate_id");

        let ledger = ledger_of(&[
            rule_asked,
            rule_answer,
            asked(20, "q-op", "Drop the cache?"),
            answered(21, "q-op", serde_json::json!({"option_id": "drop"})),
        ]);

        let json = serde_json::to_value(&ledger).unwrap();
        assert_eq!(section_ids(&json, "standing"), ["q-rule"], "{json}");
        assert_eq!(section_ids(&json, "escalated"), ["q-op"], "{json}");
        assert!(section_ids(&json, "decided").is_empty(), "{json}");
        assert_eq!(
            json["standing"][0]["standing_answer"]["name"], "research-first",
            "{json}"
        );
    }

    #[test]
    fn entries_keep_log_order_within_one_second() {
        let ledger = ledger_of(&[
            asked(10, "q-b", "Second id, first line?"),
            asked(10, "q-a", "First id, second line?"),
        ]);
        assert_eq!(ids(&ledger.escalated), ["q-b", "q-a"]);
    }

    #[test]
    fn overrides_are_listed_in_order_and_the_last_wins() {
        let ledger = ledger_of(&[
            triaged(10, "q-1", "decided", None),
            triage_answered(11, "q-1"),
            overridden(12, "q-1", "drop", "keep"),
            overridden(13, "q-1", "keep", "drop"),
        ]);
        let entry = &ledger.decided[0];
        let answers: Vec<_> = entry.overrides.iter().map(|o| o.answer.clone()).collect();
        assert_eq!(
            answers,
            [
                serde_json::json!({"option_id": "drop"}),
                serde_json::json!({"option_id": "keep"})
            ]
        );
        assert_eq!(
            entry.effective_answer,
            Some(serde_json::json!({"option_id": "keep"}))
        );
        assert_eq!(entry.answer, Some(serde_json::json!({"option_id": "keep"})));

        let rendered = render_ledger(&ledger);
        let first = rendered.find("override o-12: option drop (was option keep)");
        let second = rendered.find("override o-13: option keep (was option drop)");
        assert!(first.is_some() && second > first, "{rendered}");
        assert!(
            rendered.contains("answer: option keep by auto:jev via auto_answer"),
            "{rendered}"
        );
        assert!(
            rendered.contains("effective answer: option keep"),
            "{rendered}"
        );
    }

    #[test]
    fn a_question_without_an_auto_answer_object_is_escalated_as_not_auto_answered() {
        let ledger = ledger_of(&[asked(10, "q-1", "Keep the cache?")]);
        assert!(ledger.decided.is_empty());
        assert_eq!(ids(&ledger.escalated), ["q-1"]);
        assert_eq!(
            ledger.escalated[0].reason.as_deref(),
            Some("not_auto_answered")
        );
    }

    #[test]
    fn a_later_question_asked_supersedes_a_decided_one() {
        let mut fallback = triaged(12, "q-1", "fallback", Some("ledger_unwritable"));
        fallback["triage"]
            .as_object_mut()
            .unwrap()
            .retain(|key, _| {
                [
                    "outcome",
                    "reason",
                    "threshold",
                    "pre_check_threshold",
                    "model",
                ]
                .contains(&key.as_str())
            });
        let ledger = ledger_of(&[
            asked(9, "q-0", "Earlier question?"),
            triaged(10, "q-1", "decided", None),
            asked(11, "q-2", "Later question?"),
            fallback,
        ]);
        assert!(ledger.decided.is_empty(), "{:?}", ids(&ledger.decided));
        assert_eq!(ids(&ledger.escalated), ["q-0", "q-1", "q-2"]);
        let entry = &ledger.escalated[1];
        assert_eq!(entry.reason.as_deref(), Some("ledger_unwritable"));
        assert_eq!(entry.gate_id.as_deref(), Some("g-1"));
        let json = serde_json::to_value(entry).unwrap();
        assert!(json.get("answer").is_none(), "{json}");
    }

    #[test]
    fn history_shows_an_override_a_fallback_and_a_discard() {
        let rendered = render_events(&[
            serde_json::json!({
                "v": 1, "ts": 9, "phase": 53, "event": events::AUTO_ANSWER_FALLBACK,
                "question_id": "q-1", "run_started_at": "100",
                "reason": "timeout", "detail": "no answer in 5s",
            }),
            triaged(10, "q-1", "decided", None),
            triage_answered(11, "q-1"),
            overridden(12, "q-1", "drop", "keep"),
            serde_json::json!({
                "v": 1, "ts": 13, "phase": 53, "event": events::OVERRIDES_DELIVERED,
                "run_started_at": "100", "override_ids": ["o-12", "o-99"],
            }),
            serde_json::json!({
                "v": 1, "ts": 14, "phase": 53, "event": events::RUN_DISCARDED,
                "started_at": "100",
            }),
        ]);

        assert!(
            rendered.contains("  override q-1: option drop (was option keep) by operator"),
            "{rendered}"
        );
        assert!(
            rendered.contains("  overrides delivered to the launch: 2"),
            "{rendered}"
        );
        assert!(
            rendered.contains("  auto-answer fell back for q-1: timeout"),
            "{rendered}"
        );
        assert!(
            rendered.contains("  run discarded: started at 100"),
            "{rendered}"
        );
        assert!(!rendered.contains("ignored"), "{rendered}");
    }

    #[test]
    fn a_triage_decided_question_shows_its_scores() {
        let rendered = render_events(&[
            triaged(10, "q-1", "decided", None),
            triage_answered(11, "q-1"),
        ]);

        let triage_row = rendered
            .lines()
            .find(|line| line.starts_with("  auto-answer: decided keep"))
            .unwrap_or_else(|| panic!("no triage row in {rendered}"));
        assert!(triage_row.contains("pre-check 0.93"), "{triage_row}");
        assert!(triage_row.contains("top probability 0.91"), "{triage_row}");
        assert!(
            rendered.contains("  answer q-1: option keep by auto:jev via auto_answer"),
            "{rendered}"
        );
        assert!(!rendered.contains("ignored"), "{rendered}");
    }

    const QUESTION_ROW_PREFIXES: [&str; 7] = [
        "  question ",
        "  options: ",
        "  recommended: ",
        "  answer: ",
        "  answer ",
        "  closed ",
        "  ignored ",
    ];

    #[test]
    fn an_open_question_renders_not_yet_answered() {
        let rendered = render_events(&[asked(10, "q-1", "Keep the cache?")]);

        assert!(rendered.contains("question_asked (code)"), "{rendered}");
        assert!(
            rendered.contains("  question q-1: Keep the cache?"),
            "{rendered}"
        );
        assert!(
            rendered.contains(
                r#"  options: keep "Keep the cache" (recommended) | drop "Drop the cache""#
            ),
            "{rendered}"
        );
        assert!(
            rendered.contains("  answer: not yet answered"),
            "{rendered}"
        );
    }

    #[test]
    fn an_empty_text_answer_renders_distinct_from_not_yet_answered() {
        let rendered = render_events(&[
            asked(10, "q-1", "Anything to add?"),
            answered(11, "q-1", serde_json::json!({"text": ""})),
        ]);

        assert!(
            rendered.contains(r#"  answer q-1: text "" (empty) by operator via operator_via_gate"#),
            "{rendered}"
        );
        assert!(!rendered.contains("not yet answered"), "{rendered}");
    }

    #[test]
    fn an_agent_answer_shows_its_agent_in_history() {
        let mut by_agent = answered(11, "q-1", serde_json::json!({"option_id": "keep"}));
        by_agent["answered_by"] = serde_json::json!("agent:claude");
        let rendered = render_events(&[asked(10, "q-1", "Keep the cache?"), by_agent]);

        assert!(
            rendered.contains("by agent:claude via operator_via_gate"),
            "{rendered}"
        );
    }

    #[test]
    fn a_run_with_no_questions_has_no_question_rows() {
        let dir = tempfile::tempdir().unwrap();
        seed_event_log(dir.path());
        let rendered = render_timeline(&attempt_timeline(dir.path(), PhaseId::new(16)));

        assert!(rendered.contains("gate_fired (validate)"), "{rendered}");
        for line in rendered.lines() {
            for prefix in QUESTION_ROW_PREFIXES {
                assert!(
                    !line.starts_with(prefix),
                    "question row {line:?} in {rendered}"
                );
            }
        }
    }

    #[test]
    fn question_rows_pair_by_question_id_not_position() {
        let rendered = render_events(&[
            asked(10, "q-1", "First?"),
            asked(11, "q-2", "Second?"),
            answered(12, "q-2", serde_json::json!({"option_id": "drop"})),
            answered(13, "q-1", serde_json::json!({"option_id": "keep"})),
        ]);

        assert!(
            rendered.contains("  answer q-2: option drop by operator via operator_via_gate"),
            "{rendered}"
        );
        assert!(
            rendered.contains("  answer q-1: option keep by operator via operator_via_gate"),
            "{rendered}"
        );
        assert!(!rendered.contains("not yet answered"), "{rendered}");
    }

    #[test]
    fn question_text_is_rendered_terminal_safe() {
        let rendered = render_events(&[asked(10, "q-1", "Clear\u{1b}[2Jthe screen?")]);

        assert!(
            rendered.contains("  question q-1: Clear [2Jthe screen?"),
            "{rendered}"
        );
        assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
    }

    #[test]
    fn a_second_resolution_for_one_question_is_shown_but_not_applied() {
        let rendered = render_events(&[
            asked(10, "q-1", "Keep the cache?"),
            answered(11, "q-1", serde_json::json!({"option_id": "keep"})),
            closed(12, "q-1", "timed_out"),
        ]);

        assert!(
            rendered.contains("  answer q-1: option keep by operator via operator_via_gate"),
            "{rendered}"
        );
        assert!(rendered.contains("question_closed (code)"), "{rendered}");
        assert!(!rendered.contains("  closed q-1:"), "{rendered}");
        assert!(
            rendered.contains("  ignored q-1: already answered or closed by an earlier event"),
            "{rendered}"
        );
    }

    #[test]
    fn timeline_orders_events_and_correlates_retained_captures() {
        let dir = tempfile::tempdir().unwrap();
        seed_event_log(dir.path());
        let captures = agent_result::history_dir(dir.path(), PhaseId::new(16));
        std::fs::create_dir_all(&captures).unwrap();
        std::fs::write(captures.join("20000000000-0-stdout"), "attempt output").unwrap();
        std::fs::write(captures.join("20000000000-0-exit"), "1").unwrap();

        let timeline = attempt_timeline(dir.path(), PhaseId::new(16));

        assert_eq!(timeline.entries.len(), 4);
        assert_eq!(timeline.entries[0].timestamp, 10);
        assert_eq!(timeline.entries[1].timestamp, 20);
        assert_eq!(timeline.entries[2].timestamp, 21);
        assert_eq!(timeline.entries[3].timestamp, 30);
        assert_eq!(timeline.entries[2].capture_files.len(), 2);
        assert!(
            timeline.entries[2]
                .capture_files
                .iter()
                .all(|path| path.starts_with(&captures))
        );
        let rendered = render_timeline(&timeline);
        assert!(rendered.contains("transition (code)"));
        assert!(rendered.contains("gate_fired (validate)"));
        assert!(rendered.contains("capture:"));
    }

    #[test]
    fn empty_phase_has_clean_no_attempts_result() {
        let dir = tempfile::tempdir().unwrap();
        let timeline = attempt_timeline(dir.path(), PhaseId::new(42));

        assert!(timeline.entries.is_empty());
        assert_eq!(
            render_timeline(&timeline),
            "no attempts recorded for phase 42"
        );
    }

    #[test]
    fn orphaned_capture_and_review_artifacts_remain_visible() {
        let dir = tempfile::tempdir().unwrap();
        let captures = agent_result::history_dir(dir.path(), PhaseId::new(16));
        std::fs::create_dir_all(&captures).unwrap();
        let archived_capture = captures.join("20000000000-2-stdout");
        let archived_review = captures.join("20000000000-2-REVIEW.md");
        std::fs::write(&archived_capture, "attempt output").unwrap();
        std::fs::write(&archived_review, "archived review").unwrap();

        let live_review = dir
            .path()
            .join(".planning/phases/16-example/nested/16-REVIEW.md");
        std::fs::create_dir_all(live_review.parent().unwrap()).unwrap();
        std::fs::write(&live_review, "current review").unwrap();

        let timeline = attempt_timeline(dir.path(), PhaseId::new(16));

        assert_eq!(timeline.entries.len(), 1);
        let entry = &timeline.entries[0];
        assert!(entry.event.is_none());
        assert_eq!(entry.capture_files, vec![archived_capture.clone()]);
        assert!(entry.review_files.contains(&archived_review));
        assert!(entry.review_files.contains(&live_review));

        let rendered = render_timeline(&timeline);
        assert!(rendered.contains("retained artifact"));
        assert!(rendered.contains(&archived_capture.display().to_string()));
        assert!(rendered.contains(&live_review.display().to_string()));
    }

    /// The pending overrides of run `run` of phase 53 from these event lines.
    fn pending_of(events: &[serde_json::Value], run: &str) -> Vec<PendingOverride> {
        let dir = tempfile::tempdir().unwrap();
        let path = events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(path, lines).unwrap();
        pending_overrides(dir.path(), PhaseId::new(53), run)
    }

    fn delivered(ts: u64, ids: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": ts, "phase": 53, "event": events::OVERRIDES_DELIVERED,
            "run_started_at": "100", "override_ids": ids,
        })
    }

    fn with_override_id(mut event: serde_json::Value, id: &str) -> serde_json::Value {
        event["override_id"] = serde_json::json!(id);
        event
    }

    fn option(id: &str) -> QuestionChoice {
        QuestionChoice::Option {
            option_id: id.to_string(),
        }
    }

    fn pending_ids(pending: &[PendingOverride]) -> Vec<&str> {
        pending.iter().map(|p| p.question_id.as_str()).collect()
    }

    #[test]
    fn two_overrides_deliver_one_line_with_the_latest_answer() {
        let pending = pending_of(
            &[
                asked(10, "q1", "Which store?"),
                overridden(11, "q1", "b", "a"),
                overridden(12, "q1", "c", "b"),
            ],
            "100",
        );
        assert_eq!(pending.len(), 1, "{pending:?}");
        assert_eq!(pending[0].question.as_deref(), Some("Which store?"));
        assert_eq!(pending[0].now, option("c"));
        assert_eq!(pending[0].was, Some(option("a")));
        assert_eq!(pending[0].override_ids, ["o-11", "o-12"]);
    }

    #[test]
    fn delivery_is_matched_by_override_id() {
        let overrides = [
            with_override_id(overridden(11, "q1", "b", "a"), "o1"),
            with_override_id(overridden(11, "q2", "b", "a"), "o2"),
        ];
        let mut events = overrides.to_vec();
        events.push(delivered(11, &["o1"]));
        assert_eq!(pending_ids(&pending_of(&events, "100")), ["q2"]);

        let mut control = overrides.to_vec();
        control.push(delivered(11, &["o3"]));
        assert_eq!(
            pending_ids(&pending_of(&control, "100")),
            ["q1", "q2"],
            "control: a delivery naming another id delivers neither"
        );
    }

    #[test]
    fn a_discarded_runs_override_does_not_reach_a_new_run() {
        let events = [
            overridden(11, "q1", "b", "a"),
            serde_json::json!({
                "v": 1, "ts": 12, "phase": 53, "event": events::RUN_DISCARDED,
                "started_at": "100",
            }),
        ];
        assert!(pending_of(&events, "200").is_empty());
        assert_eq!(
            pending_ids(&pending_of(&events, "100")),
            ["q1"],
            "control: the override is pending in its own run"
        );
    }
}
