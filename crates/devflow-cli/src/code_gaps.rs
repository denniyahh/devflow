//! A Code failure over GSD's `gaps_found` (#339, D-04): the failure opens the
//! existing GapsFound verification gate at Code, whose approve takes the gap
//! loop, instead of a stage-failure gate whose answers only relaunch Code. No
//! gate kind, answer or route is added; the routing table is unchanged.

use crate::CliError;
use crate::pipeline_gate::transition;
use crate::pipeline_launch::{StageLaunch, close_gate, recorded_canary_refusal};
use crate::pipeline_outcomes::{
    Evidence, evidence_root, gsd_status_name, handle_stage_failure, lead_with_way_on,
    open_verification_gate, read_verification_status, reopen_verification_gate, truncate_reason,
};
use devflow_core::gates::{GateKind, GateLabel};
use devflow_core::gsd_reader::GsdStatus;
use devflow_core::stage::Stage;
use devflow_core::state::State;
use std::path::Path;

/// Gate a failed Code stage that declared no checkpoint. GSD's verification
/// status is read once, after the agent exited: an `Ok` read of `gaps_found`
/// opens the GapsFound gate at Code and counts no failure; any other status,
/// or a failed read, opens the stage-failure gate with `reason` as before. A
/// reader failure is never read as gaps (T-54.7-27).
pub(crate) fn after_code_failure(
    project_root: &Path,
    state: &mut State,
    reason: Option<String>,
) -> Result<Option<StageLaunch>, CliError> {
    let read = read_verification_status(&evidence_root(project_root, state), state.phase);
    match read {
        Ok(report) if report.status == GsdStatus::GapsFound => {
            let cause = format!(
                "[never-silent] stage {} failed while GSD verification reads {}: {}.",
                Stage::Code,
                gsd_status_name(report.status),
                truncate_reason(reason.as_deref().unwrap_or("no details available"))
            );
            let canary_refusal = recorded_canary_refusal(state);
            let context = lead_with_way_on(
                GateKind::GapsFound,
                (state.phase, Stage::Code),
                canary_refusal.as_deref(),
                &cause,
            );
            let label = GateLabel {
                kind: GateKind::GapsFound,
                gsd_status: Some(report.status),
                not_before: None,
            };
            open_verification_gate(
                project_root,
                state,
                (Stage::Code, label),
                (&context, &context),
                false,
            )
        }
        Ok(_) | Err(_) => handle_stage_failure(project_root, state, Stage::Code, reason),
    }
}

/// An approve's reopen at `stage` over the fresh read in `evidence`. A fresh
/// `human_needed` at any stage but Validate closes the gate and moves the run
/// to Validate, as `Step::ValidateAgain` does: the HumanNeeded gate and its
/// sign-off route belong to Validate, and `gate signoff` answers only there
/// (D-15), so a HumanNeeded gate reopened at Code would have no verb. Every
/// other case, a failed read included, reopens the gate at `stage`.
pub(crate) fn reopen_over_fresh_read(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    evidence: &Evidence,
) -> Result<Option<StageLaunch>, CliError> {
    if evidence.status() == Some(GsdStatus::HumanNeeded) && stage != Stage::Validate {
        let _ = close_gate(project_root, state.phase, stage);
        state.gate_pending = false;
        return transition(project_root, state, Stage::Validate);
    }
    reopen_verification_gate(project_root, state, stage, evidence)
}
