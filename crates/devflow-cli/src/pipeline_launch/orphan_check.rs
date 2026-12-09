//! The orphan check after a Code success (#215, D-10). A Code stage can exit
//! as a success while a plan has executor commits and no SUMMARY (its executor
//! stopped mid-plan). Such a plan is reported at the stage-failure gate, not
//! validated as done. The check runs only after the agent exited: it never
//! kills, signals or relaunches anything.

use super::StageLaunch;
use crate::CliError;
use crate::pipeline_gate::transition;
use crate::pipeline_outcomes::{
    evidence_root, handle_stage_failure, read_plan_progress, truncate_reason,
};
use devflow_core::plan_snapshot::{self, PhasePlans};
use devflow_core::stage::Stage;
use devflow_core::state::State;
use std::path::Path;

/// Move a successful Code stage to Validate unless a plan is orphaned; an
/// orphaned plan opens the stage-failure gate at Code naming it and the refs
/// carrying its commits. Commits are read against the run's persisted base
/// (CR-02), and GSD is asked only when a plan has commits. A failed read
/// opens the same gate naming the read, never "nothing orphaned".
pub(super) fn after_code_success(
    project_root: &Path,
    state: &mut State,
) -> Result<Option<StageLaunch>, CliError> {
    let phase = state.phase;
    let root = evidence_root(project_root, state);
    let base =
        devflow_core::config::git_flow_for_run(project_root, state.base_branch.as_deref()).develop;
    let snapshot = PhasePlans::read(&root, phase);
    let plan_files: Vec<String> = snapshot
        .plans
        .iter()
        .map(|plan| plan.plan_file.clone())
        .collect();
    let refs = match plan_snapshot::read_commit_refs(&root, &base, &plan_files) {
        Ok(refs) => refs,
        Err(error) => {
            let first_line = error.lines().next().unwrap_or_default();
            let reason = format!(
                "the orphan check could not read `git commit refs against {base}`: {first_line}"
            );
            return handle_stage_failure(
                project_root,
                state,
                Stage::Code,
                Some(truncate_reason(&reason)),
            );
        }
    };
    if refs.is_empty() {
        return transition(project_root, state, Stage::Validate);
    }
    let progress = match read_plan_progress(&root, phase) {
        Ok(progress) => progress,
        Err(failure) => {
            let reason = format!(
                "the orphan check could not read which plans remain: \
                 `gsd query init.execute-phase {phase}` failed ({})",
                failure.label()
            );
            return handle_stage_failure(project_root, state, Stage::Code, Some(reason));
        }
    };
    match snapshot
        .with_progress(&progress)
        .with_commit_refs(&refs)
        .orphan_reason()
    {
        Some(reason) => handle_stage_failure(project_root, state, Stage::Code, Some(reason)),
        None => transition(project_root, state, Stage::Validate),
    }
}
