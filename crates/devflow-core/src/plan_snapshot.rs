//! One typed snapshot of a phase's plans (D-21).
//!
//! DevFlow used to infer plan state from files in several places, and the
//! inferences drifted apart (#424, #460, #432, #215, #167). [`PhasePlans`] is
//! the one place a caller reads it. Each field has one source of truth:
//!
//! | Field | Source |
//! |-------|--------|
//! | `plan_file` | [`verify::phase_plan_files`] (file names only) |
//! | `human_only_checkpoint` | [`verify::phase_checkpoint_declarations`], `blocking_human OR human_action` |
//! | `committed` | a caller-supplied list of uncommitted plan paths (git, #305) |
//! | `executed` | GSD's `init.execute-phase` `incomplete_plans`, which drops superseded plans and does not count a `status: blocked` SUMMARY |
//! | `commit_refs` | git subjects `{type}(<plan id>): …` on `base..HEAD` and `base..worktree-agent-*` |
//!
//! A fact not yet read is `None`, never `false`: a fresh [`PhasePlans::read`]
//! fills only what the plan files themselves say.

use std::path::Path;

use crate::phase_id::PhaseId;
use crate::verify;

/// What DevFlow knows about one plan of a phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanState {
    /// The plan file name only, e.g. `54.7-02-PLAN.md`.
    pub plan_file: String,
    /// Whether a task declares a checkpoint no GSD mode auto-approves.
    pub human_only_checkpoint: bool,
    /// Whether the plan file is committed; `None` until read.
    pub committed: Option<bool>,
    /// Whether GSD counts the plan as executed; `None` until read.
    pub executed: Option<bool>,
    /// The refs carrying this plan's executor commits; `None` until read.
    pub commit_refs: Option<Vec<String>>,
}

/// Every plan of one phase, sorted by plan file name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhasePlans {
    /// One entry per plan file.
    pub plans: Vec<PlanState>,
}

impl PhasePlans {
    /// Read the phase's plan files under `project_root`.
    ///
    /// A missing or unreadable phase directory is an empty snapshot, as
    /// [`verify::phase_plan_files`] reads it. The caller owns root resolution
    /// (in worktree mode the plans live in the worktree).
    #[must_use]
    pub fn read(project_root: &Path, phase: PhaseId) -> PhasePlans {
        let declarations = verify::phase_checkpoint_declarations(project_root, phase);
        let plans = verify::phase_plan_files(project_root, phase)
            .into_iter()
            .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
            .map(|plan_file| {
                let human_only_checkpoint = declarations.iter().any(|declaration| {
                    declaration.plan_file == plan_file
                        && (declaration.blocking_human || declaration.human_action)
                });
                PlanState {
                    plan_file,
                    human_only_checkpoint,
                    committed: None,
                    executed: None,
                    commit_refs: None,
                }
            })
            .collect();
        PhasePlans { plans }
    }

    /// Whether the phase has no plan files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
    }

    /// The plans that declare a checkpoint no GSD mode auto-approves.
    pub fn human_only(&self) -> impl Iterator<Item = &PlanState> {
        self.plans.iter().filter(|plan| plan.human_only_checkpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Gate values assembled at runtime, as verify.rs's tests do, so this file
    // never carries the raw marker literals.
    const HUMAN_GATE_VALUE: &str = "blocking-human";
    const PLAIN_GATE_VALUE: &str = "blocking";
    const HUMAN_ACTION_TYPE_VALUE: &str = "checkpoint:human-action";

    fn write_plan(root: &Path, file_name: &str, contents: &str) {
        let dir = root.join(".planning/phases/92-probe");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file_name), contents).unwrap();
    }

    fn task(attributes: &str) -> String {
        format!("---\nphase: 92\n---\n\n<task {attributes}>\n</task>\n")
    }

    #[test]
    fn a_read_marks_only_the_human_only_plans() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(
            dir.path(),
            "92-02-PLAN.md",
            &task(&format!(
                "type=\"checkpoint:human-verify\" gate=\"{HUMAN_GATE_VALUE}\""
            )),
        );
        write_plan(
            dir.path(),
            "92-01-PLAN.md",
            &task(&format!(
                "type=\"checkpoint:human-verify\" gate=\"{PLAIN_GATE_VALUE}\""
            )),
        );
        write_plan(
            dir.path(),
            "92-03-PLAN.md",
            &task(&format!("type=\"{HUMAN_ACTION_TYPE_VALUE}\"")),
        );

        let snapshot = PhasePlans::read(dir.path(), PhaseId::new(92));

        let names: Vec<_> = snapshot
            .plans
            .iter()
            .map(|p| p.plan_file.as_str())
            .collect();
        assert_eq!(names, ["92-01-PLAN.md", "92-02-PLAN.md", "92-03-PLAN.md"]);
        let human_only: Vec<_> = snapshot
            .human_only()
            .map(|p| p.plan_file.as_str())
            .collect();
        assert_eq!(human_only, ["92-02-PLAN.md", "92-03-PLAN.md"]);
    }

    #[test]
    fn a_read_of_a_missing_phase_directory_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(PhasePlans::read(dir.path(), PhaseId::new(92)).is_empty());
    }

    #[test]
    fn a_fresh_read_leaves_every_unread_fact_none() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(dir.path(), "92-01-PLAN.md", &task("type=\"auto\""));

        let snapshot = PhasePlans::read(dir.path(), PhaseId::new(92));

        let plan = &snapshot.plans[0];
        assert_eq!(plan.committed, None);
        assert_eq!(plan.executed, None);
        assert_eq!(plan.commit_refs, None);
    }
}
