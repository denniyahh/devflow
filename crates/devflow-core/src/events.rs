//! Append-only workflow event log — `.devflow/events.jsonl`.
//!
//! One JSON object per line, schema v1:
//!
//! ```json
//! {"v":1,"ts":1752600000,"phase":14,"event":"transition","from":"code","to":"validate"}
//! ```
//!
//! Every line carries `v`, `ts` (unix seconds), `phase`, and `event`; the
//! remaining fields are kind-specific. The log exists so any frontend (TUI,
//! Hermes plugin, web) can observe a running loop by tailing one file instead
//! of integrating with DevFlow internals — it is the read side of the gate
//! notify hook's push side.
//!
//! Emission is **fail-soft**: an unwritable log warns and returns — recording
//! an event must never abort the workflow it records. Appends are a single
//! `write_all` of a complete line on an `O_APPEND` handle, so concurrent
//! phase monitors' lines interleave without tearing. When the log ends in a
//! torn line (a writer killed mid-line), the repair newline goes out in that
//! same single write; a racing appender can at worst add one blank line,
//! which readers skip.

use crate::phase_id::PhaseId;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::warn;

/// Path of a project's event log.
pub fn events_path(project_root: &Path) -> PathBuf {
    project_root.join(".devflow").join("events.jsonl")
}

/// Schema version stamped on every line.
const SCHEMA_VERSION: u32 = 1;

/// Append one event line. `fields` supplies the kind-specific payload and
/// must be a JSON object (anything else is recorded under a `"data"` key).
pub fn emit(project_root: &Path, phase: PhaseId, event: &str, fields: serde_json::Value) {
    emit_to(project_root, phase, event, fields, &mut std::io::stderr());
}

/// Append one event line exactly as [`emit`] does, returning the append's
/// error instead of warning. A caller whose outcome depends on the record
/// (an auto-answer decision, an override, a discard) uses this and fails closed.
pub fn try_emit(
    project_root: &Path,
    phase: PhaseId,
    event: &str,
    fields: serde_json::Value,
) -> std::io::Result<()> {
    append_event(project_root, phase, event, fields).map_err(AppendError::into_io)
}

/// [`emit`], writing the warning line for an event it could not record to
/// `err`: with tracing off by default that line is the operator's only sign
/// that the log is missing an event.
fn emit_to(
    project_root: &Path,
    phase: PhaseId,
    event: &str,
    fields: serde_json::Value,
    sink: &mut dyn Write,
) {
    match append_event(project_root, phase, event, fields) {
        Ok(()) => {}
        Err(AppendError::Dir { path, source }) => {
            warn!("could not create events dir: {source}");
            let _ = writeln!(
                sink,
                "warning: could not record the `{event}` event: could not create {} ({source})",
                path.display()
            );
        }
        Err(AppendError::Append { path, source }) => {
            warn!("could not append to {}: {source}", path.display());
            let _ = writeln!(
                sink,
                "warning: could not record the `{event}` event in {} ({source})",
                path.display()
            );
        }
    }
}

/// Why an event line was not appended.
enum AppendError {
    /// The events directory could not be created.
    Dir {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The log could not be opened or written.
    Append {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl AppendError {
    /// The error as an `io::Error` naming the path it concerns.
    fn into_io(self) -> std::io::Error {
        let (what, path, source) = match self {
            AppendError::Dir { path, source } => ("create", path, source),
            AppendError::Append { path, source } => ("append to", path, source),
        };
        std::io::Error::new(
            source.kind(),
            format!("could not {what} {} ({source})", path.display()),
        )
    }
}

/// Build the event line and append it: the one line format [`emit`] and
/// [`try_emit`] share.
fn append_event(
    project_root: &Path,
    phase: PhaseId,
    event: &str,
    fields: serde_json::Value,
) -> Result<(), AppendError> {
    let mut line = serde_json::json!({
        "v": SCHEMA_VERSION,
        "ts": unix_now(),
        "phase": phase,
        "event": event,
    });
    match fields {
        serde_json::Value::Object(map) => {
            let base = line.as_object_mut().expect("line is an object");
            for (key, value) in map {
                // Envelope keys win — a payload must not be able to forge
                // another phase's identity or a different event kind.
                base.entry(key).or_insert(value);
            }
        }
        serde_json::Value::Null => {}
        other => {
            line["data"] = other;
        }
    }
    let path = events_path(project_root);
    if let Some(parent) = path.parent()
        && let Err(source) = crate::workflow::ensure_devflow_dir(parent)
    {
        return Err(AppendError::Dir {
            path: parent.to_path_buf(),
            source,
        });
    }
    // Write-only, so a log the process may only write still takes the event;
    // the torn-line check reads through its own handle.
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| {
            let record = if ends_torn(&path)? {
                format!("\n{line}\n")
            } else {
                format!("{line}\n")
            };
            f.write_all(record.as_bytes())
        })
        .map_err(|source| AppendError::Append { path, source })
}

/// Whether the log's last byte is not a newline: a writer killed mid-line
/// left a torn last line that the next event must not be glued onto. The
/// log is read through its own handle; a log that cannot be opened for
/// reading is not torn, so its event is appended without a newline prefix.
fn ends_torn(path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::FileExt;
    let Ok(file) = std::fs::File::open(path) else {
        return Ok(false);
    };
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(false);
    }
    let mut last = [0_u8; 1];
    // A log truncated since the length was read yields 0 bytes: nothing torn.
    let read = file.read_at(&mut last, len - 1)?;
    Ok(read == 1 && last[0] != b'\n')
}

/// A phase's latest event plus its newest matching `stage_launched`
/// timestamp, both from the same one-pass read (999.30 / DEN-55 IN-01) —
/// `devflow status` needs the real stage-entry time (21a) alongside the
/// last-action line, and previously re-scanned the whole log per phase to
/// get it (`latest_stage_launched_ts`, now folded in here).
#[derive(Debug, Clone)]
pub struct PhaseEventSummary {
    pub event: serde_json::Value,
    pub stage_launched_ts: Option<u64>,
}

/// The most recent event per phase, from ONE read + parse pass over the log
/// (14-CR-10) — `devflow status` renders N phases without N full-file scans.
/// Each summary's `stage_launched_ts` is the newest matching `stage_launched`
/// event's `ts`, independent of what the latest event overall is: a later
/// `transition`, `gate_fired`, or corrupt line never clears an
/// already-recorded launch timestamp.
pub fn last_events_by_phase(
    project_root: &Path,
) -> std::collections::HashMap<PhaseId, PhaseEventSummary> {
    use std::collections::hash_map::Entry;

    let mut latest: std::collections::HashMap<PhaseId, PhaseEventSummary> =
        std::collections::HashMap::new();
    let Ok(contents) = std::fs::read_to_string(events_path(project_root)) else {
        return latest;
    };
    for event in contents
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    {
        let Some(phase) = PhaseId::from_json(event.get("phase")) else {
            continue;
        };
        let launch_ts = (event.get("event").and_then(|e| e.as_str()) == Some("stage_launched"))
            .then(|| event.get("ts").and_then(|t| t.as_u64()))
            .flatten();
        // Later lines overwrite the latest event by append order; the
        // launch timestamp only moves forward when THIS line is itself a
        // valid stage_launched event.
        match latest.entry(phase) {
            Entry::Occupied(mut occupied) => {
                let summary = occupied.get_mut();
                summary.event = event;
                if let Some(ts) = launch_ts {
                    summary.stage_launched_ts = Some(ts);
                }
            }
            Entry::Vacant(vacant) => {
                vacant.insert(PhaseEventSummary {
                    event,
                    stage_launched_ts: launch_ts,
                });
            }
        }
    }
    latest
}

/// Read the last event line recorded for `phase`, if any.
pub fn last_event_for_phase(project_root: &Path, phase: PhaseId) -> Option<serde_json::Value> {
    last_events_by_phase(project_root)
        .remove(&phase)
        .map(|summary| summary.event)
}

/// Read the last event line for `phase` whose `event` field equals `event`,
/// if any. Scans the log line by line, parsing each as JSON; an unparsable
/// line is skipped, not fatal — the log is append-only and a torn final line
/// must not make the whole history unreadable. A missing file returns `None`.
///
/// This is a targeted, single-event-kind scan, distinct from
/// [`last_events_by_phase`]'s one-pass "latest event of any kind per phase"
/// read — a caller that needs the last occurrence of one *specific* event
/// name cannot use that index, which does not preserve it once a later,
/// different event overwrites it.
pub fn last_event_of_kind_for_phase(
    project_root: &Path,
    phase: PhaseId,
    event: &str,
) -> Option<serde_json::Value> {
    let contents = std::fs::read_to_string(events_path(project_root)).ok()?;
    let mut last = None;
    for value in contents
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    {
        if phase.matches_json(value.get("phase"))
            && value.get("event").and_then(|e| e.as_str()) == Some(event)
        {
            last = Some(value);
        }
    }
    last
}

/// Whether `phase` has ever emitted an event named `event`. Implemented as
/// [`last_event_of_kind_for_phase`]`.is_some()` so there is one scanner, not
/// two.
pub fn has_event_for_phase(project_root: &Path, phase: PhaseId, event: &str) -> bool {
    last_event_of_kind_for_phase(project_root, phase, event).is_some()
}

/// Question-channel event contract (D-15). The ask server emits these three
/// events; `devflow history` pairs them by `question_id`. Every line also
/// carries the envelope `emit` stamps (`v`, `ts`, `phase`, `event`); `ts` is
/// when the question was asked, answered or closed.
///
/// - `question_asked`: `stage`, `question_id`, `gate_id`, `kind`
///   (`decision` | `blocking-human` | `discuss`), `question`, `options`
///   (array of `{id, label, description?}` in payload order), `context`
///   (string or null), `recommended` (option id or null), `run_started_at`
///   (the run's `started_at`) and, when auto-answer ran, [`AUTO_ANSWER_KEY`]
///   (the object [`crate::auto_answer::AutoAnswerOutcome::event_fields`] renders).
///   `gate_id` is absent for a question auto-answer decided, since no gate
///   was written.
/// - `question_answered`: `stage`, `question_id`, `gate_id`, `answer`
///   (`{option_id}` or `{text}`), `policy`
///   ([`ANSWERING_POLICY_OPERATOR_VIA_GATE`], or [`ANSWERING_POLICY_AUTO_ANSWER`]
///   with `answered_by` [`crate::auto_answer::AUTO_ANSWERER`]), `answered_by`.
/// - `question_closed`: `stage`, `question_id`, `gate_id`, `reason` (one of
///   `cancelled_by_client`, `client_disconnected`, `terminated`,
///   `run_stopped`, `runner_gone`, `timed_out`, `aborted_by_operator`,
///   `agent_exited`, `closed_on_resume`), `closed_by` (string or null).
pub const QUESTION_ASKED: &str = "question_asked";
/// A question was answered; fields under [`QUESTION_ASKED`].
pub const QUESTION_ANSWERED: &str = "question_answered";
/// A question ended without an answer; fields under [`QUESTION_ASKED`].
pub const QUESTION_CLOSED: &str = "question_closed";
/// The `policy` value of a `question_answered` event: the operator answered
/// the question gate.
pub const ANSWERING_POLICY_OPERATOR_VIA_GATE: &str = "operator_via_gate";
/// The `policy` value of a `question_answered` event: auto-answer answered
/// the question.
pub const ANSWERING_POLICY_AUTO_ANSWER: &str = "auto_answer";
/// The `question_asked` key holding the object auto-answer scored.
pub const AUTO_ANSWER_KEY: &str = "auto_answer";
/// The `policy` value of a `question_answered` event: an operator standing
/// answer (`[[standing_answer]]` in devflow.toml) answered the question, with
/// `answered_by` `rule:<name>` and no `gate_id` (#379).
pub const ANSWERING_POLICY_STANDING_ANSWER: &str = "standing_answer";
/// The `question_asked` key of a question a standing answer answered:
/// `{name, option_id}`, the rule's name and the option it chose. Such a
/// `question_asked` has no `gate_id`.
pub const STANDING_ANSWER_KEY: &str = "standing_answer";
/// Standing answers matched a question but did not answer it: `stage`,
/// `question_id`, `reason` ([`crate::standing_answer::SkipReason::as_str`]:
/// `conflict`, `option_not_offered` or `recommendation_differs`) and `rules`
/// (rule names in file order: for `recommendation_differs`,
/// the rules whose recommended option differs; otherwise every matching rule).
/// Written only after the question's `question_asked`, at gate open or after
/// the auto-answer it led to.
pub const STANDING_ANSWER_SKIPPED: &str = "standing_answer_skipped";
/// Auto-answer could not score a question, so it went to the operator. Fields:
/// `question_id`, `run_started_at`, `reason`
/// ([`crate::auto_answer::FallbackReason::as_str`]), `detail`. `detail` never
/// carries response-body text or the API key: an HTTP failure is
/// `HTTP <code> <fixed reason>`.
pub const AUTO_ANSWER_FALLBACK: &str = "auto_answer_fallback";
/// The [`AUTO_ANSWER_KEY`] object a binary before the auto-answer rename
/// recorded on `question_asked`. Read only, to fold event logs that binary
/// wrote; never written.
pub const LEGACY_AUTO_ANSWER_KEY: &str = "triage";
/// The [`AUTO_ANSWER_FALLBACK`] event name a binary before the auto-answer rename
/// wrote. Read only, to fold event logs that binary wrote; never written.
pub const LEGACY_AUTO_ANSWER_FALLBACK: &str = "triage_fallback";
/// The `policy` a binary before the auto-answer rename recorded for an
/// auto-answer ([`ANSWERING_POLICY_AUTO_ANSWER`] today). Read only, to fold event
/// logs that binary wrote; never written.
pub const LEGACY_ANSWERING_POLICY: &str = "triage";

/// The object auto-answer scored for a `question_asked` event: the
/// [`AUTO_ANSWER_KEY`] object, else the [`LEGACY_AUTO_ANSWER_KEY`] one. A
/// value that is not an object counts as absent.
#[must_use]
pub fn auto_answer_object(event: &serde_json::Value) -> Option<&serde_json::Value> {
    [AUTO_ANSWER_KEY, LEGACY_AUTO_ANSWER_KEY]
        .iter()
        .find_map(|key| event.get(*key).filter(|object| object.is_object()))
}

/// Whether `event` is an auto-answer fallback, under its current
/// ([`AUTO_ANSWER_FALLBACK`]) or its recorded ([`LEGACY_AUTO_ANSWER_FALLBACK`])
/// name.
#[must_use]
pub fn is_auto_answer_fallback(event: &serde_json::Value) -> bool {
    matches!(
        event.get("event").and_then(|kind| kind.as_str()),
        Some(AUTO_ANSWER_FALLBACK | LEGACY_AUTO_ANSWER_FALLBACK)
    )
}

/// The operator replaced an answer auto-answer gave. Fields: `question_id`,
/// `override_id` (a fresh [`crate::question::new_question_id`]), `answer`,
/// `was` (the auto-answer it replaces), `overridden_by`, `run_started_at`.
pub const QUESTION_OVERRIDDEN: &str = "question_overridden";
/// A launched agent's prompt carried these overrides. Fields:
/// `run_started_at`, `override_ids` (array of `override_id`).
pub const OVERRIDES_DELIVERED: &str = "overrides_delivered";
/// A run was discarded. Fields: `started_at` (the discarded run's).
pub const RUN_DISCARDED: &str = "run_discarded";

/// Render an event as a short human-readable summary ("gate_fired (ship)").
/// A fallback recorded under its old name is shown by its current one.
pub fn describe(event: &serde_json::Value) -> String {
    let kind = match event.get("event").and_then(|e| e.as_str()) {
        Some(LEGACY_AUTO_ANSWER_FALLBACK) => AUTO_ANSWER_FALLBACK,
        Some(kind) => kind,
        None => "unknown",
    };
    let detail = ["to", "stage", "status", "hook", "reason"]
        .iter()
        .find_map(|key| event.get(*key).and_then(|v| v.as_str()));
    match detail {
        Some(detail) => format!("{kind} ({detail})"),
        None => kind.to_string(),
    }
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_lines(root: &Path) -> Vec<serde_json::Value> {
        std::fs::read_to_string(events_path(root))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("every line parses as JSON"))
            .collect()
    }

    #[test]
    fn an_event_dir_that_cannot_be_created_is_reported_without_tracing() {
        let dir = tempfile::tempdir().unwrap();
        // `.devflow` is a file, so the events directory cannot be created.
        std::fs::write(dir.path().join(".devflow"), "").unwrap();
        let mut sink = Vec::new();
        emit_to(
            dir.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({}),
            &mut sink,
        );
        let text = String::from_utf8(sink).unwrap();
        assert!(
            text.starts_with("warning: could not record the `probe` event"),
            "the operator must be told the event was not recorded: {text:?}"
        );
    }

    #[test]
    fn an_event_log_that_cannot_be_appended_is_reported_without_tracing() {
        let dir = tempfile::tempdir().unwrap();
        // The log path is a directory, so the append cannot open it.
        std::fs::create_dir_all(events_path(dir.path())).unwrap();
        let mut sink = Vec::new();
        emit_to(
            dir.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({}),
            &mut sink,
        );
        let text = String::from_utf8(sink).unwrap();
        assert!(
            text.starts_with("warning: could not record the `probe` event")
                && text.contains("events.jsonl"),
            "the operator must be told the event was not recorded: {text:?}"
        );
    }

    #[test]
    fn a_recorded_event_writes_no_warning() {
        // Control for the two tests above.
        let dir = tempfile::tempdir().unwrap();
        let mut sink = Vec::new();
        emit_to(
            dir.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({}),
            &mut sink,
        );
        assert_eq!(read_lines(dir.path()).len(), 1);
        assert!(sink.is_empty());
    }

    #[test]
    fn emit_appends_parseable_lines_with_envelope_fields() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(14),
            "transition",
            serde_json::json!({"from": "code", "to": "validate"}),
        );
        emit(
            dir.path(),
            PhaseId::new(15),
            "gate_fired",
            serde_json::json!({"stage": "validate"}),
        );

        let lines = read_lines(dir.path());
        assert_eq!(lines.len(), 2);
        for line in &lines {
            assert_eq!(line["v"], 1);
            assert!(line["ts"].as_u64().is_some());
            assert!(line["phase"].as_u64().is_some());
            assert!(line["event"].as_str().is_some());
        }
        assert_eq!(lines[0]["phase"], 14);
        assert_eq!(lines[0]["from"], "code");
        assert_eq!(lines[1]["phase"], 15);
        assert_eq!(lines[1]["stage"], "validate");
    }

    #[test]
    fn an_event_after_a_torn_last_line_starts_its_own_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let complete = r#"{"v":1,"ts":4,"phase":54,"event":"question_asked"}"#;
        let torn = r#"{"v":1,"ts":5,"phase":54,"event":"question_ask"#;
        std::fs::write(&path, format!("{complete}\n{torn}")).unwrap();

        emit(
            dir.path(),
            PhaseId::new(54),
            "after_torn",
            serde_json::json!({}),
        );

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "the torn fragment and the event must be separate lines: {text:?}"
        );
        let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["event"], "question_asked");
        assert_eq!(lines[1], torn, "the torn fragment must stand alone");
        let last: serde_json::Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(last["event"], "after_torn");
    }

    #[test]
    fn an_intact_log_gains_no_blank_line() {
        let dir = tempfile::tempdir().unwrap();
        emit(dir.path(), PhaseId::new(7), "first", serde_json::json!({}));
        emit(dir.path(), PhaseId::new(7), "second", serde_json::json!({}));

        let text = std::fs::read_to_string(events_path(dir.path())).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            2,
            "two events must be exactly two lines: {text:?}"
        );
        assert!(
            lines.iter().all(|l| !l.is_empty()),
            "no blank line: {text:?}"
        );
        let events: Vec<serde_json::Value> = read_lines(dir.path());
        assert_eq!(events[0]["event"], "first");
        assert_eq!(events[1]["event"], "second");
    }

    #[test]
    fn an_empty_log_gets_no_leading_newline() {
        let missing = tempfile::tempdir().unwrap();
        emit(
            missing.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({}),
        );
        let bytes = std::fs::read(events_path(missing.path())).unwrap();
        assert_eq!(bytes.first(), Some(&b'{'), "missing log: {bytes:?}");

        let empty = tempfile::tempdir().unwrap();
        let path = events_path(empty.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        emit(
            empty.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({}),
        );
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.first(), Some(&b'{'), "zero-byte log: {bytes:?}");
    }

    #[test]
    fn emit_never_lets_payload_forge_envelope_keys() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(7),
            "transition",
            serde_json::json!({"phase": 99, "event": "forged", "note": "kept"}),
        );

        let lines = read_lines(dir.path());
        assert_eq!(lines[0]["phase"], 7, "envelope phase must win");
        assert_eq!(lines[0]["event"], "transition", "envelope event must win");
        assert_eq!(lines[0]["note"], "kept");
    }

    #[test]
    fn last_event_for_phase_filters_by_phase() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(1),
            "workflow_started",
            serde_json::Value::Null,
        );
        emit(
            dir.path(),
            PhaseId::new(2),
            "workflow_started",
            serde_json::Value::Null,
        );
        emit(
            dir.path(),
            PhaseId::new(1),
            "transition",
            serde_json::json!({"to": "plan"}),
        );

        let last = last_event_for_phase(dir.path(), PhaseId::new(1)).expect("phase 1 events exist");
        assert_eq!(last["event"], "transition");
        let other =
            last_event_for_phase(dir.path(), PhaseId::new(2)).expect("phase 2 events exist");
        assert_eq!(other["event"], "workflow_started");
        assert!(last_event_for_phase(dir.path(), PhaseId::new(3)).is_none());
    }

    /// 14-CR-10: one pass over the log yields every phase's latest event.
    #[test]
    fn last_events_by_phase_collects_latest_per_phase_in_one_pass() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(1),
            "workflow_started",
            serde_json::Value::Null,
        );
        emit(
            dir.path(),
            PhaseId::new(2),
            "workflow_started",
            serde_json::Value::Null,
        );
        emit(
            dir.path(),
            PhaseId::new(1),
            "transition",
            serde_json::json!({"to": "plan"}),
        );
        emit(
            dir.path(),
            PhaseId::new(2),
            "gate_fired",
            serde_json::json!({"stage": "validate"}),
        );

        let latest = last_events_by_phase(dir.path());
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[&PhaseId::new(1)].event["event"], "transition");
        assert_eq!(latest[&PhaseId::new(2)].event["event"], "gate_fired");
        assert!(last_events_by_phase(&dir.path().join("empty")).is_empty());
    }

    /// 999.30 / DEN-55 IN-01: the summary's `stage_launched_ts` tracks the
    /// NEWEST matching `stage_launched` event from the same one-pass read,
    /// independent of the latest event overall — a later non-launch event
    /// or a corrupt line must never clear an already-recorded timestamp.
    #[test]
    fn last_events_by_phase_tracks_newest_stage_launched_ts_across_the_pass() {
        let dir = tempfile::tempdir().unwrap();

        // No stage_launched at all yet.
        emit(
            dir.path(),
            PhaseId::new(1),
            "workflow_started",
            serde_json::Value::Null,
        );
        assert_eq!(
            last_events_by_phase(dir.path())[&PhaseId::new(1)].stage_launched_ts,
            None
        );

        // First stage_launched.
        emit(
            dir.path(),
            PhaseId::new(1),
            "stage_launched",
            serde_json::json!({"stage": "plan"}),
        );
        let first_ts = last_events_by_phase(dir.path())[&PhaseId::new(1)]
            .stage_launched_ts
            .expect("stage_launched recorded a timestamp");

        // A later, unrelated event must not clear the launch timestamp,
        // even though it becomes the new latest event.
        emit(
            dir.path(),
            PhaseId::new(1),
            "transition",
            serde_json::json!({"to": "code"}),
        );
        let after_transition = last_events_by_phase(dir.path());
        assert_eq!(
            after_transition[&PhaseId::new(1)].stage_launched_ts,
            Some(first_ts)
        );
        assert_eq!(
            after_transition[&PhaseId::new(1)].event["event"],
            "transition"
        );

        // A newer stage_launched wins over the first.
        emit(
            dir.path(),
            PhaseId::new(1),
            "stage_launched",
            serde_json::json!({"stage": "code"}),
        );
        let path = events_path(dir.path());
        let mut contents = std::fs::read_to_string(&path).unwrap();
        // A corrupt trailing line must not affect the parsed result.
        contents.push_str("{truncated\n");
        std::fs::write(&path, contents).unwrap();

        let latest = last_events_by_phase(dir.path());
        let newest_ts = latest[&PhaseId::new(1)]
            .stage_launched_ts
            .expect("newest stage_launched timestamp present");
        assert!(newest_ts >= first_ts, "newest launch must not be older");
        assert_eq!(latest[&PhaseId::new(1)].event["event"], "stage_launched");
    }

    #[test]
    fn last_event_skips_corrupt_lines() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(4),
            "workflow_started",
            serde_json::Value::Null,
        );
        let path = events_path(dir.path());
        let mut contents = std::fs::read_to_string(&path).unwrap();
        contents.push_str("{truncated\n");
        std::fs::write(&path, contents).unwrap();

        let last =
            last_event_for_phase(dir.path(), PhaseId::new(4)).expect("valid line still found");
        assert_eq!(last["event"], "workflow_started");
    }

    // These tests deliberately use a generic marker event name rather than
    // any production event literal, keeping this generic scanner's tests
    // decoupled from any one caller's naming choice.
    const MARKER_EVENT: &str = "marker_event";

    #[test]
    fn last_event_of_kind_for_phase_filters_by_phase_and_event_name() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(1),
            "workflow_finished",
            serde_json::Value::Null,
        );
        emit(
            dir.path(),
            PhaseId::new(1),
            MARKER_EVENT,
            serde_json::json!({"stage": "validate"}),
        );
        emit(
            dir.path(),
            PhaseId::new(2),
            MARKER_EVENT,
            serde_json::json!({"stage": "validate"}),
        );

        let phase1 = last_event_of_kind_for_phase(dir.path(), PhaseId::new(1), MARKER_EVENT)
            .expect("phase 1 marker event exists");
        assert_eq!(phase1["stage"], "validate");
        assert!(has_event_for_phase(
            dir.path(),
            PhaseId::new(1),
            MARKER_EVENT
        ));
        assert!(!has_event_for_phase(
            dir.path(),
            PhaseId::new(3),
            MARKER_EVENT
        ));
        assert!(last_event_of_kind_for_phase(dir.path(), PhaseId::new(3), MARKER_EVENT).is_none());
    }

    #[test]
    fn last_event_of_kind_for_phase_skips_corrupt_lines() {
        let dir = tempfile::tempdir().unwrap();
        emit(
            dir.path(),
            PhaseId::new(4),
            MARKER_EVENT,
            serde_json::Value::Null,
        );
        let path = events_path(dir.path());
        let mut contents = std::fs::read_to_string(&path).unwrap();
        contents.push_str("{truncated\n");
        std::fs::write(&path, contents).unwrap();

        assert!(has_event_for_phase(
            dir.path(),
            PhaseId::new(4),
            MARKER_EVENT
        ));
    }

    #[test]
    fn describe_prefers_detail_fields() {
        assert_eq!(
            describe(&serde_json::json!({"event": "transition", "to": "validate"})),
            "transition (validate)"
        );
        assert_eq!(
            describe(&serde_json::json!({"event": "workflow_finished"})),
            "workflow_finished"
        );
        assert_eq!(describe(&serde_json::json!({})), "unknown");
    }

    #[test]
    fn the_auto_answer_object_is_read_under_either_name() {
        use serde_json::json;
        let decided = json!({"outcome": "decided"});
        let escalated = json!({"outcome": "escalated"});
        let new_name = json!({"event": QUESTION_ASKED, "auto_answer": decided});
        assert_eq!(auto_answer_object(&new_name), Some(&decided));
        let old_name = json!({"event": QUESTION_ASKED, "triage": escalated});
        assert_eq!(auto_answer_object(&old_name), Some(&escalated));
        let both = json!({"auto_answer": decided, "triage": escalated});
        assert_eq!(auto_answer_object(&both), Some(&decided));
        assert_eq!(auto_answer_object(&json!({"event": QUESTION_ASKED})), None);
        assert_eq!(auto_answer_object(&json!({"auto_answer": "x"})), None);
        assert_eq!(auto_answer_object(&json!({"triage": "x"})), None);
    }

    #[test]
    fn both_fallback_names_are_auto_answer_fallbacks() {
        use serde_json::json;
        assert!(is_auto_answer_fallback(
            &json!({"event": "auto_answer_fallback"})
        ));
        assert!(is_auto_answer_fallback(
            &json!({"event": "triage_fallback"})
        ));
        // Control: another question event is not a fallback.
        assert!(!is_auto_answer_fallback(&json!({"event": QUESTION_ASKED})));
    }

    #[test]
    fn describe_names_a_legacy_fallback_by_its_current_name() {
        assert_eq!(
            describe(&serde_json::json!({"event": "triage_fallback", "reason": "timeout"})),
            "auto_answer_fallback (timeout)"
        );
        // Control: any other event keeps its recorded name.
        assert_eq!(
            describe(&serde_json::json!({"event": "gate_fired", "stage": "validate"})),
            "gate_fired (validate)"
        );
    }

    #[test]
    fn describe_names_a_question_event_by_its_stage() {
        assert_eq!(
            describe(&serde_json::json!({
                "event": QUESTION_ASKED,
                "stage": "code",
                "question_id": "q-1",
            })),
            "question_asked (code)"
        );
        assert_eq!(QUESTION_ANSWERED, "question_answered");
        assert_eq!(QUESTION_CLOSED, "question_closed");
        assert_eq!(ANSWERING_POLICY_OPERATOR_VIA_GATE, "operator_via_gate");
        assert_eq!(ANSWERING_POLICY_AUTO_ANSWER, "auto_answer");
        assert_eq!(AUTO_ANSWER_KEY, "auto_answer");
        assert_eq!(AUTO_ANSWER_FALLBACK, "auto_answer_fallback");
        // Control: a gate event still describes by its stage.
        assert_eq!(
            describe(&serde_json::json!({"event": "gate_fired", "stage": "validate"})),
            "gate_fired (validate)"
        );
    }

    #[test]
    fn emit_is_fail_soft_on_unwritable_path() {
        // A file where the .devflow directory should be makes create_dir_all
        // fail; emit must not panic.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".devflow"), "not a dir").unwrap();
        emit(
            dir.path(),
            PhaseId::new(1),
            "transition",
            serde_json::Value::Null,
        );
    }

    #[test]
    fn try_emit_reports_a_failed_append() {
        let dir = tempfile::tempdir().unwrap();
        // The log path is a directory, so the append cannot open it.
        std::fs::create_dir_all(events_path(dir.path())).unwrap();
        let failed = try_emit(dir.path(), PhaseId::new(7), "probe", serde_json::json!({}));
        assert!(failed.is_err(), "an unwritable log must be an error");

        let writable = tempfile::tempdir().unwrap();
        try_emit(
            writable.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({"question_id": "q-1"}),
        )
        .expect("a writable log records the event");
        let lines = read_lines(writable.path());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["event"], "probe");
        assert_eq!(lines[0]["question_id"], "q-1");
    }

    /// The unprivileged uid and gid the root branch of the write-only test
    /// switches to, so that mode bits stop a read.
    const NOBODY: u32 = 65534;

    #[test]
    fn a_write_only_event_log_takes_the_append() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = events_path(dir.path());
        let devflow_dir = path.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&devflow_dir).unwrap();
        std::fs::write(
            &path,
            "{\"v\":1,\"ts\":4,\"phase\":7,\"event\":\"intact\"}\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o200)).unwrap();

        // SAFETY: geteuid has no preconditions and cannot fail.
        let as_root = unsafe { libc::geteuid() } == 0;
        if as_root {
            for owned in [dir.path(), devflow_dir.as_path(), path.as_path()] {
                std::os::unix::fs::chown(owned, Some(NOBODY), Some(NOBODY)).unwrap();
            }
            for traversable in [dir.path(), devflow_dir.as_path()] {
                std::fs::set_permissions(traversable, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
            // SAFETY: setfsuid changes only this test thread's filesystem uid;
            // it is restored to 0 below before anything else reads the log.
            unsafe { libc::setfsuid(NOBODY) };
        }
        let read_write = std::fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&path);
        let emitted = try_emit(
            dir.path(),
            PhaseId::new(7),
            "probe",
            serde_json::json!({"question_id": "q-1"}),
        );
        if as_root {
            // SAFETY: restores the filesystem uid this test changed above.
            unsafe { libc::setfsuid(0) };
        }
        assert_eq!(
            read_write.map(|_| ()).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied,
            "precondition: the log must refuse a read-write open"
        );
        emitted.expect("a write-only log takes the append");

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "one intact line and the event: {text:?}");
        let last: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(last["event"], "probe");
    }
}
