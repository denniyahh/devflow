//! A gate answer's decision (#484, D-15): what an answer means beyond approve,
//! reject and abort, stored under its own top-level `decision` key of the
//! answer body, so [`GateResponse`], [`GateAnswer`](super::GateAnswer) and
//! [`GateAction`](super::GateAction) are untouched and a reader of any of them
//! ignores the key.

use super::{GateError, GateId, GateResponse, Gates, classify_answer};
use crate::phase_id::PhaseId;
use crate::stage::Stage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What an answer decides, beyond its approve, reject or abort.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateDecision {
    /// The operator's post-run sign-offs at a gate where GSD reads
    /// `human_needed`: the run takes `/gsd-verify-work` with the note.
    SignOff,
}

/// The `decision` key of an answer body, read on its own.
#[derive(Deserialize)]
struct DecisionKey {
    #[serde(default)]
    decision: Option<GateDecision>,
}

impl Gates {
    /// Answer the gate the caller observed with the operator's sign-offs: a
    /// reject-shaped [`GateResponse`] carrying `note`, plus a top-level
    /// `decision` key of [`GateDecision::SignOff`], exactly once. It publishes
    /// the way [`answer`](Self::answer) does, with the same checks.
    pub fn answer_signoff(
        project_root: &Path,
        phase: PhaseId,
        stage: Stage,
        observed: &GateId,
        note: &str,
        responded_by: &str,
    ) -> Result<PathBuf, GateError> {
        let response = GateResponse {
            approved: false,
            abort: false,
            note: Some(note.to_string()),
            responded_by: Some(responded_by.to_string()),
        };
        Self::publish_answer_with_hook(
            project_root,
            phase,
            stage,
            observed,
            &response,
            None,
            Some(GateDecision::SignOff),
            || {},
        )
    }

    /// The decision in `gate`'s answer slot, or `None` when the slot holds no
    /// answer bound to `gate` or the answer carries no decision. Only reads.
    pub fn read_gate_decision(
        project_root: &Path,
        phase: PhaseId,
        stage: Stage,
        gate: &GateId,
    ) -> Result<Option<GateDecision>, GateError> {
        let path = Self::answer_path(project_root, phase, stage, gate);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if classify_answer(&bytes, gate.as_str()).is_err() {
            return Ok(None);
        }
        Ok(serde_json::from_slice::<DecisionKey>(&bytes)?.decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::{AnswerRead, GateKind};

    const NOTE: &str = "sign-offs done: the UI renders";

    /// An open Validate gate of `kind` in a fresh project.
    fn open(root: &Path, phase: PhaseId, kind: GateKind) -> GateId {
        Gates::open_gate(root, phase, Stage::Validate, kind, "ctx")
            .unwrap()
            .gate_id
    }

    /// #484 (D-15): a signoff answer reads back as `SignOff`, and its body is
    /// still a reject-shaped answer carrying the note, so a reader of the
    /// answer alone sees a reject.
    #[test]
    fn a_signoff_answer_round_trips_its_decision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5413);
        let gate = open(root, phase, GateKind::HumanNeeded);
        Gates::answer_signoff(root, phase, Stage::Validate, &gate, NOTE, "operator").unwrap();
        assert_eq!(
            Gates::read_gate_decision(root, phase, Stage::Validate, &gate).unwrap(),
            Some(GateDecision::SignOff),
            "the sign-off is read back from the gate's answer slot"
        );
        match Gates::read_answer(root, phase, Stage::Validate, &gate) {
            AnswerRead::Bound(answer) => {
                assert!(!answer.response.approved, "{answer:?}");
                assert!(!answer.response.abort, "{answer:?}");
                assert_eq!(answer.response.note.as_deref(), Some(NOTE), "{answer:?}");
                assert_eq!(
                    answer.response.responded_by.as_deref(),
                    Some("operator"),
                    "{answer:?}"
                );
            }
            other => panic!("the signoff body binds as an answer: {other:?}"),
        }
    }

    /// Control: a plain reject carries no decision.
    #[test]
    fn a_plain_reject_has_no_decision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5413);
        let gate = open(root, phase, GateKind::HumanNeeded);
        let reject = GateResponse {
            approved: false,
            abort: false,
            note: Some(NOTE.to_string()),
            responded_by: Some("operator".to_string()),
        };
        Gates::answer(root, phase, Stage::Validate, &gate, &reject).unwrap();
        assert_eq!(
            Gates::read_gate_decision(root, phase, Stage::Validate, &gate).unwrap(),
            None
        );
    }
}
