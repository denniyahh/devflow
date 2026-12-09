//! `devflow gate signoff` (#484, D-15): the operator's post-run sign-offs at a
//! Validate gate where GSD reads `human_needed`. One verb, one job: it is
//! accepted only while a fresh GSD read returns `human_needed` at the open
//! verification gate, and refused with nothing written in every other state.

use crate::CliError;
use crate::commands;
use crate::pipeline_outcomes::{
    AnswerFamily, SIGNOFF_OUTSIDE_VERIFICATION, answer_family, evidence_root, gsd_status_name,
    read_verification_status,
};
use crate::verb_line::{self, Confirmation};
use crate::wait::WaitFrom;
use devflow_core::events;
use devflow_core::gates::{GateDecision, GateId, GateKind, Gates};
use devflow_core::gsd_reader::GsdStatus;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::workflow;
use std::path::Path;

/// What the confirmation line names as the answer taken.
const TAKEN: &str = "signoff";

/// Write the operator's sign-offs `note` to `phase`'s open Validate gate
/// `gate_id`, and return the confirmation and the follow of the run from a
/// cursor taken before the answer. Every check runs before anything is
/// written: the stage, the note, the id, the open gate, its family, a live
/// waiter, then a fresh GSD read that must return `human_needed`.
pub(crate) fn gate_signoff(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &str,
    note: &str,
) -> Result<Option<(Confirmation, WaitFrom)>, CliError> {
    let (cursor, launch) = commands::follow_start(project_root, phase);
    let observed = require_open_verification_gate(project_root, phase, stage, gate_id, note)?;
    commands::refuse_a_gate_with_no_waiter(project_root, phase, stage, &observed)?;
    require_human_needed(project_root, phase)?;
    let responded_by = commands::answerer()?;
    Gates::answer_signoff(project_root, phase, stage, &observed, note, &responded_by)?;
    events::emit(
        project_root,
        phase,
        "gate_response_written",
        serde_json::json!({
            "stage": stage.to_string(),
            "gate_id": observed.as_str(),
            "approved": false,
            "abort": false,
            "via": "cli",
            "decision": GateDecision::SignOff,
        }),
    );
    let pickup = verb_line::pickup_after_write(project_root, phase, stage, &observed);
    let confirmation = Confirmation::new(TAKEN.to_owned(), stage, observed.clone(), pickup);
    Ok(Some((
        confirmation,
        WaitFrom::After {
            cursor,
            launch,
            answered: Some(observed),
        },
    )))
}

/// Whether the surfaces that list a gate's answers list `gate signoff` for a
/// gate of `kind`: the two kinds GSD's `human_needed` opens. The verb itself
/// accepts by GSD's fresh status, not by kind.
pub(crate) fn signoff_listed_for(kind: Option<GateKind>) -> bool {
    matches!(
        kind,
        Some(GateKind::HumanNeeded | GateKind::DisagreementOverHumanNeeded)
    )
}

/// The refusal of a signoff at `phase`: why, and the answers that apply.
fn refused(phase: PhaseId, why: &str, applies: &str) -> CliError {
    CliError::Message(format!(
        "phase {phase}: `gate signoff` is refused: {why}; no response was written. The answers \
         that apply: {applies}"
    ))
}

/// The open verification gate at Validate that `gate_id` names, checked from
/// the stage, the note and the gate file alone, before GSD is read.
fn require_open_verification_gate(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &str,
    note: &str,
) -> Result<GateId, CliError> {
    let applies = SIGNOFF_OUTSIDE_VERIFICATION.applies;
    if stage != Stage::Validate {
        let why = format!("it answers only the validate gate, not the {stage} gate");
        return Err(refused(phase, &why, applies));
    }
    if note.trim().is_empty() {
        let why = "a sign-off must carry a note, the sign-off results `/gsd-verify-work` records";
        return Err(refused(phase, why, applies));
    }
    let observed = GateId::parse(gate_id)?;
    commands::open_gate_id_at_stage(&Gates::list_open(project_root), phase, stage)?;
    commands::require_gate_file_names(project_root, phase, stage, &observed)?;
    let gate =
        crate::pipeline_gate::read_gate_file(project_root, phase, stage).ok_or_else(|| {
            CliError::Message(format!(
                "phase {phase} {stage}'s gate file could not be read, so DevFlow cannot tell \
                 what this answer would run; no response was written"
            ))
        })?;
    if answer_family(gate.gate_kind) == AnswerFamily::Verification {
        return Ok(observed);
    }
    let applies = if gate.gate_kind == Some(GateKind::Question) {
        format!(
            "`{}` or `devflow gate abort {phase} --stage {stage} --gate-id {observed}`",
            commands::question_answer_line(phase, stage, &observed)
        )
    } else {
        applies.to_string()
    };
    Err(refused(phase, SIGNOFF_OUTSIDE_VERIFICATION.why, &applies))
}

/// Refuse unless a fresh read of GSD's verification status for `phase`
/// returns `human_needed`.
fn require_human_needed(project_root: &Path, phase: PhaseId) -> Result<(), CliError> {
    let state = workflow::load_state(project_root, phase)?;
    let applies = SIGNOFF_OUTSIDE_VERIFICATION.applies;
    match read_verification_status(&evidence_root(project_root, &state), phase) {
        Ok(report) if report.status == GsdStatus::HumanNeeded => Ok(()),
        Ok(report) => {
            let why = format!(
                "GSD reads `{}`, not `human_needed`, so it is not waiting for sign-offs",
                gsd_status_name(report.status)
            );
            Err(refused(phase, &why, applies))
        }
        Err(failure) => {
            let why = format!(
                "GSD's verification status could not be read ({})",
                failure.label()
            );
            Err(refused(phase, &why, applies))
        }
    }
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
        assert!(
            gate_answer_files(root, phase, stage).is_empty(),
            "the answer slot is empty after a refusal: {result:?}"
        );
        assert!(result.is_err(), "the signoff is refused: {result:?}");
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
