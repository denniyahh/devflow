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

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::auto_answer::AutoAnswerConfig;
use crate::corpus::ScoredEntry;
use crate::workflow;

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

/// The operator's labels the rule runs on.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Window {
    /// The model whose scores the labels carry.
    pub model: String,
    /// Every label for the model, before the window keeps the newest.
    pub labels_total: usize,
    /// The newest [`WINDOW_LABELS`] labels, oldest first.
    pub labels: Vec<ScoredEntry>,
    /// `"{ts}:{question_id}"` of the newest label, if any.
    pub last_label: Option<String>,
}

/// A threshold proposal (RED scaffolding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Proposal {
    /// The proposal's id.
    pub proposal_id: String,
    /// The model.
    pub model: String,
    /// Labels for the model.
    pub labels_total: usize,
    /// Labels in the window.
    pub window_labels: usize,
    /// The window's newest label.
    pub last_label: String,
}

/// Build the window (RED scaffolding).
pub fn window(_project_root: &Path, config: &AutoAnswerConfig) -> std::io::Result<Window> {
    Ok(Window {
        model: config.model.clone(),
        labels_total: 0,
        labels: Vec::new(),
        last_label: None,
    })
}

/// Prepare a proposal (RED scaffolding).
pub fn prepare_proposal(
    _project_root: &Path,
    _config: &AutoAnswerConfig,
) -> std::io::Result<Option<Proposal>> {
    Ok(None)
}

/// Commit a proposal (RED scaffolding).
pub(crate) fn commit_proposal_with(
    _project_root: &Path,
    _proposal: &Proposal,
    _append: impl FnOnce(&Path, &Proposal) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    Ok(false)
}

/// Commit a proposal (RED scaffolding).
pub fn commit_proposal(project_root: &Path, proposal: &Proposal) -> std::io::Result<bool> {
    commit_proposal_with(project_root, proposal, append_proposal_line)
}

fn append_proposal_line(project_root: &Path, proposal: &Proposal) -> std::io::Result<()> {
    let line = serde_json::to_string(proposal).map_err(std::io::Error::other)?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(calibration_path(project_root))
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
}

/// Record a due proposal (RED scaffolding).
pub fn record_if_due(
    _project_root: &Path,
    _config: &AutoAnswerConfig,
) -> std::io::Result<Option<Proposal>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::sync::mpsc;
    use std::time::Duration;
    use tempfile::TempDir;

    const MODEL: &str = "jev-1.14.0";

    fn project() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_path_buf();
        (dir, root)
    }

    fn config() -> AutoAnswerConfig {
        AutoAnswerConfig::default()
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
}
