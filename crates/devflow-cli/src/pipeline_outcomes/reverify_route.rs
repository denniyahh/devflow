//! The re-verify route's choice of Code pass (#424, D-03): GSD's
//! `init.execute-phase` plan read decides between the full execute pass (a
//! plan is still incomplete or its SUMMARY is `status: blocked`) and the
//! re-verify pass (every plan executed). A
//! failed read is a stage-failure gate, never "every plan executed".

use super::{Evidence, evidence_root, gsd_home, handle_stage_failure, reverify_report};
use crate::CliError;
use crate::pipeline_gate::{LoopBackReason, loop_back_to_code};
use crate::pipeline_launch::StageLaunch;
use devflow_core::gsd_reader::ReaderFailure;
use devflow_core::phase_id::PhaseId;
use devflow_core::plan_snapshot::{self, PlanProgress};
use devflow_core::prompt::FixType;
use devflow_core::stage::Stage;
use devflow_core::state::State;
use std::path::{Path, PathBuf};

/// Which of `phase`'s plans GSD still counts as incomplete, read through
/// GSD's own `init.execute-phase` in `evidence_root`, under the home
/// [`super::read_verification_status`] uses (D-08).
pub(crate) fn read_plan_progress(
    evidence_root: &Path,
    phase: PhaseId,
) -> Result<PlanProgress, ReaderFailure> {
    let home = gsd_home(evidence_root).ok_or_else(|| ReaderFailure::LauncherNotFound {
        home: PathBuf::from("$HOME (unset)"),
    })?;
    plan_snapshot::read_progress(&home, evidence_root, phase)
}

/// Relaunch Code from the re-verify route at `stage`: the full execute pass
/// when a plan is not executed ([`PlanProgress::is_executed`]), else the re-verify pass quoting GSD's
/// words from `evidence`. A failed plan read opens the stage-failure gate
/// naming the read and the failure's path-free label.
pub(super) fn reverify(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    evidence: Option<&Evidence>,
    reason: LoopBackReason,
) -> Result<Option<StageLaunch>, CliError> {
    let phase = state.phase;
    match read_plan_progress(&evidence_root(project_root, state), phase) {
        Ok(progress) if progress.any_unexecuted() => loop_back_to_code(
            project_root,
            state,
            FixType::FullExecute,
            None,
            None,
            reason,
            false,
        ),
        // #389: the loop-back commit consumes the mark.
        Ok(_) => loop_back_to_code(
            project_root,
            state,
            FixType::StaleReverify,
            None,
            evidence.and_then(|evidence| reverify_report(&evidence.read)),
            reason,
            false,
        ),
        Err(failure) => handle_stage_failure(
            project_root,
            state,
            stage,
            Some(format!(
                "the re-verify route could not read which plans remain: \
                 `gsd query init.execute-phase {phase}` failed ({})",
                failure.label()
            )),
        ),
    }
}
