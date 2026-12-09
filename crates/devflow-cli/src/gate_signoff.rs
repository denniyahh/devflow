//! `devflow gate signoff` (#484, D-15): the operator's post-run sign-offs at a
//! Validate gate where GSD reads `human_needed`. One verb, one job: it is
//! accepted only while a fresh GSD read returns `human_needed` at the open
//! verification gate, and refused with nothing written in every other state.

use crate::CliError;
use crate::verb_line::Confirmation;
use crate::wait::WaitFrom;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::path::Path;

/// Write the operator's sign-offs `note` to `phase`'s open Validate gate
/// `gate_id`, and return the confirmation and the follow of the run from a
/// cursor taken before the answer.
pub(crate) fn gate_signoff(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &str,
    note: &str,
) -> Result<Option<(Confirmation, WaitFrom)>, CliError> {
    let _ = (project_root, phase, stage, gate_id, note);
    Err(CliError::Message(
        "gate signoff is not built yet".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{GsdStub, gsd_says, validate_evidence};
    use devflow_core::gates::{GateDecision, GateId, GateKind, Gates, WaiterRegistration};
    use devflow_core::gsd_reader::GsdStatus;
    use devflow_core::mode::Mode;
    use devflow_core::state::{AgentKind, State};
    use devflow_core::test_support::gate_answer_files;
    use devflow_core::workflow;

    const NOTE: &str = "checked the UI";

    /// A supervise run of `phase` saved at `stage`, with an open gate of `kind`
    /// there whose waiter is registered, and GSD answering `replies` in order.
    fn open_at(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        kind: GateKind,
        replies: &[&str],
    ) -> (GateId, WaiterRegistration, GsdStub) {
        let gsd = validate_evidence(root, phase, replies);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = stage;
        workflow::save_state(&state).unwrap();
        let (opened, registration) =
            Gates::open_registered(root, phase, stage, kind, "ctx").unwrap();
        (opened.gate_id, registration, gsd)
    }

    /// The refusal of a signoff `note` at `stage`'s gate `gate`, after which the
    /// answer slot is empty.
    fn refused(root: &Path, phase: PhaseId, stage: Stage, gate: &GateId, note: &str) -> String {
        let result = gate_signoff(root, phase, stage, gate.as_str(), note);
        assert!(result.is_err(), "the signoff is refused: {result:?}");
        assert!(
            gate_answer_files(root, phase, stage).is_empty(),
            "the answer slot is empty after a refusal"
        );
        result.err().unwrap().to_string()
    }

    /// The three answers a verification gate takes are named in `message`.
    fn names_the_status_answers(message: &str) {
        assert!(message.contains("devflow gate approve"), "{message}");
        assert!(message.contains("devflow gate reject"), "{message}");
        assert!(message.contains("devflow gate abort"), "{message}");
    }

    /// D-15: any GSD status but `human_needed`, and a failed read, refuse the
    /// signoff with nothing written, naming what GSD read and the answers
    /// that apply.
    #[test]
    fn gate_signoff_is_refused_unless_gsd_reads_human_needed() {
        let rows = [
            ("gaps_found", gsd_says(GsdStatus::GapsFound)),
            ("passed", gsd_says(GsdStatus::Passed)),
            ("stale", gsd_says(GsdStatus::Stale)),
            ("gsd_reader_not_json", "not json"),
        ];
        for (named, reply) in rows {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(5413);
            let (gate, registration, gsd) = open_at(
                root,
                phase,
                Stage::Validate,
                GateKind::HumanNeeded,
                &[reply],
            );
            let message = refused(root, phase, Stage::Validate, &gate, NOTE);
            assert!(message.contains(named), "{named}: {message}");
            names_the_status_answers(&message);
            assert_eq!(gsd.calls().len(), 1, "{named}: one fresh read");
            registration.finish();
        }
    }

    /// D-15: a stage other than Validate, and a blank note, are refused before
    /// GSD is read and before anything is written.
    #[test]
    fn gate_signoff_at_another_stage_is_refused_before_anything_is_written() {
        let rows = [
            ("stage code", Stage::Code, NOTE, "validate"),
            ("empty note", Stage::Validate, "", "note"),
            ("blank note", Stage::Validate, " \n\t", "note"),
        ];
        for (row, stage, note, named) in rows {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(5413);
            let (gate, registration, gsd) = open_at(
                root,
                phase,
                stage,
                GateKind::HumanNeeded,
                &[gsd_says(GsdStatus::HumanNeeded)],
            );
            let message = refused(root, phase, stage, &gate, note);
            assert!(message.contains(named), "{row}: {message}");
            names_the_status_answers(&message);
            assert!(gsd.calls().is_empty(), "{row}: GSD was not read");
            registration.finish();
        }
    }

    /// Review round 1 (critical 2): an open question gate at Validate is
    /// refused while GSD reads `human_needed`, naming the line that answers it,
    /// before GSD is read.
    #[test]
    fn gate_signoff_at_an_open_question_gate_is_refused_while_gsd_reads_human_needed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5413);
        let (gate, registration, gsd) = open_at(
            root,
            phase,
            Stage::Validate,
            GateKind::Question,
            &[gsd_says(GsdStatus::HumanNeeded)],
        );
        let message = refused(root, phase, Stage::Validate, &gate, NOTE);
        assert!(
            message.contains(&crate::commands::question_answer_line(
                phase,
                Stage::Validate,
                &gate
            )),
            "{message}"
        );
        assert!(message.contains("devflow gate abort"), "{message}");
        assert!(gsd.calls().is_empty(), "a wrong family costs no GSD read");
        registration.finish();
    }

    /// Review round 1 (critical 2): an open stage-failure gate at Validate is
    /// refused while GSD reads `human_needed`, naming the answers it takes,
    /// before GSD is read.
    #[test]
    fn gate_signoff_at_an_open_stage_failure_gate_is_refused_while_gsd_reads_human_needed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5413);
        let (gate, registration, gsd) = open_at(
            root,
            phase,
            Stage::Validate,
            GateKind::StageFailure,
            &[gsd_says(GsdStatus::HumanNeeded)],
        );
        let message = refused(root, phase, Stage::Validate, &gate, NOTE);
        names_the_status_answers(&message);
        assert!(gsd.calls().is_empty(), "a wrong family costs no GSD read");
        registration.finish();
    }

    /// D-15: accepted at either human_needed gate kind while GSD reads
    /// `human_needed`: the slot holds a signoff.
    #[test]
    fn gate_signoff_is_accepted_for_both_human_needed_gate_kinds() {
        for kind in [GateKind::HumanNeeded, GateKind::DisagreementOverHumanNeeded] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(5413);
            let (gate, registration, _gsd) = open_at(
                root,
                phase,
                Stage::Validate,
                kind,
                &[gsd_says(GsdStatus::HumanNeeded)],
            );
            let result = gate_signoff(root, phase, Stage::Validate, gate.as_str(), NOTE);
            assert!(result.is_ok(), "{kind:?}: {result:?}");
            assert_eq!(
                Gates::read_gate_decision(root, phase, Stage::Validate, &gate).unwrap(),
                Some(GateDecision::SignOff),
                "{kind:?}"
            );
            registration.finish();
        }
    }

    /// Review round 1: an accepted signoff records one `gate_response_written`
    /// naming its decision.
    #[test]
    fn an_accepted_signoff_emits_gate_response_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5413);
        let (gate, registration, _gsd) = open_at(
            root,
            phase,
            Stage::Validate,
            GateKind::HumanNeeded,
            &[gsd_says(GsdStatus::HumanNeeded)],
        );
        let result = gate_signoff(root, phase, Stage::Validate, gate.as_str(), NOTE);
        assert!(result.is_ok(), "{result:?}");
        let written: Vec<serde_json::Value> =
            std::fs::read_to_string(devflow_core::events::events_path(root))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|event| event["event"] == "gate_response_written")
                .collect();
        assert_eq!(written.len(), 1, "{written:?}");
        let event = &written[0];
        assert_eq!(event["gate_id"], gate.as_str(), "{event}");
        assert_eq!(event["approved"], false, "{event}");
        assert_eq!(event["abort"], false, "{event}");
        assert_eq!(event["via"], "cli", "{event}");
        assert_eq!(event["decision"], "sign_off", "{event}");
        registration.finish();
    }
}
