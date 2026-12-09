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

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::gsd_reader::{self, ReaderFailure};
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

    /// Set `executed` from GSD's view: `Some(false)` for a plan GSD lists as
    /// incomplete, `Some(true)` for every other plan.
    #[must_use]
    pub fn with_progress(mut self, progress: &PlanProgress) -> PhasePlans {
        for plan in &mut self.plans {
            plan.executed = Some(!progress.is_incomplete(&plan.plan_file));
        }
        self
    }
}

/// The plans GSD's `init.execute-phase` still counts as incomplete, by plan
/// file name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanProgress {
    incomplete: BTreeSet<String>,
}

impl PlanProgress {
    /// Read an `init.execute-phase` result.
    ///
    /// GSD answers a phase it cannot find with `phase_found: false` and an
    /// empty `incomplete_plans`, so the phase must be found (with a non-empty
    /// `phase_dir`) before the list means anything. Then `incomplete_plans`
    /// must be an array of bare plan file names (no `/`, ending `-PLAN.md`,
    /// [`verify::phase_plan_files`]'s rule): a plan id or a path would never
    /// match a listed plan and so would read as "executed".
    pub fn from_init_json(value: &Value) -> Result<PlanProgress, ReaderFailure> {
        let phase_found = &value["phase_found"];
        let phase_dir = &value["phase_dir"];
        let found = phase_found.as_bool() == Some(true)
            && phase_dir.as_str().is_some_and(|dir| !dir.is_empty());
        if !found {
            return Err(ReaderFailure::PhaseDirNotFound {
                message: format!(
                    "init.execute-phase answered phase_found {phase_found} and phase_dir {phase_dir}"
                ),
            });
        }
        let not_a_plan_list = || ReaderFailure::MissingField {
            key: "incomplete_plans".to_owned(),
        };
        let incomplete = value["incomplete_plans"]
            .as_array()
            .ok_or_else(not_a_plan_list)?
            .iter()
            .map(|element| match element.as_str() {
                Some(name) if !name.contains('/') && name.ends_with("-PLAN.md") => {
                    Ok(name.to_owned())
                }
                _ => Err(not_a_plan_list()),
            })
            .collect::<Result<_, _>>()?;
        Ok(PlanProgress { incomplete })
    }

    /// Whether GSD counts any plan as incomplete.
    #[must_use]
    pub fn any_incomplete(&self) -> bool {
        !self.incomplete.is_empty()
    }

    /// Whether GSD counts `plan_file` as incomplete.
    #[must_use]
    pub fn is_incomplete(&self, plan_file: &str) -> bool {
        self.incomplete.contains(plan_file)
    }
}

/// Ask GSD, through the launcher under `home`, which of `phase`'s plans are
/// still incomplete. A reader failure is a value, never "no incomplete plans".
pub fn read_progress(
    home: &Path,
    evidence_root: &Path,
    phase: PhaseId,
) -> Result<PlanProgress, ReaderFailure> {
    PlanProgress::from_init_json(&gsd_reader::init_execute_phase(home, evidence_root, phase)?)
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

    fn progress(json: serde_json::Value) -> Result<PlanProgress, ReaderFailure> {
        PlanProgress::from_init_json(&json)
    }

    #[test]
    fn progress_reads_gsd_s_incomplete_plans() {
        let read = progress(serde_json::json!({
            "phase_found": true, "phase_dir": "p", "incomplete_plans": ["54.7-03-PLAN.md"]
        }))
        .unwrap();
        assert!(read.any_incomplete());
        assert!(read.is_incomplete("54.7-03-PLAN.md"));
        assert!(!read.is_incomplete("54.7-02-PLAN.md"));
    }

    #[test]
    fn a_found_phase_with_no_incomplete_plans_reads_as_all_executed() {
        let read = progress(serde_json::json!({
            "phase_found": true, "phase_dir": "p", "incomplete_plans": []
        }))
        .unwrap();
        assert!(!read.any_incomplete());
    }

    #[test]
    fn an_init_json_without_incomplete_plans_is_a_reader_failure() {
        for json in [
            serde_json::json!({"phase_found": true, "phase_dir": "p"}),
            serde_json::json!({"phase_found": true, "phase_dir": "p", "incomplete_plans": "x"}),
        ] {
            assert!(
                matches!(progress(json.clone()), Err(ReaderFailure::MissingField { ref key }) if key == "incomplete_plans"),
                "{json} must not read as a plan list"
            );
        }
    }

    #[test]
    fn an_init_json_for_a_phase_gsd_did_not_find_is_a_reader_failure() {
        for json in [
            serde_json::json!({
                "phase_found": false, "phase_dir": null, "incomplete_plans": [], "incomplete_count": 0
            }),
            serde_json::json!({"phase_found": true, "phase_dir": null, "incomplete_plans": []}),
            serde_json::json!({"phase_found": true, "phase_dir": "", "incomplete_plans": []}),
            serde_json::json!({"incomplete_plans": []}),
        ] {
            assert!(
                matches!(progress(json.clone()), Err(ReaderFailure::PhaseDirNotFound { .. })),
                "{json} must not read as a found phase"
            );
        }
    }

    #[test]
    fn an_incomplete_plans_element_that_is_not_a_plan_file_name_is_a_reader_failure() {
        let reply = |element: serde_json::Value| {
            progress(serde_json::json!({
                "phase_found": true, "phase_dir": "p", "incomplete_plans": [element]
            }))
        };
        for element in [
            serde_json::json!("54.7-03"),
            serde_json::json!(".planning/phases/54.7-x/54.7-03-PLAN.md"),
            serde_json::json!(3),
        ] {
            assert!(
                matches!(reply(element.clone()), Err(ReaderFailure::MissingField { ref key }) if key == "incomplete_plans"),
                "{element} is not a plan file name"
            );
        }
        assert!(reply(serde_json::json!("54.7-03-PLAN.md")).is_ok());
    }

    #[test]
    fn with_progress_marks_only_incomplete_plans_unexecuted() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(dir.path(), "92-01-PLAN.md", &task("type=\"auto\""));
        write_plan(dir.path(), "92-02-PLAN.md", &task("type=\"auto\""));
        let read = progress(serde_json::json!({
            "phase_found": true, "phase_dir": "p", "incomplete_plans": ["92-02-PLAN.md"]
        }))
        .unwrap();

        let snapshot = PhasePlans::read(dir.path(), PhaseId::new(92)).with_progress(&read);

        let executed: Vec<_> = snapshot.plans.iter().map(|p| p.executed).collect();
        assert_eq!(executed, [Some(true), Some(false)]);
    }

    #[test]
    fn read_progress_through_an_unscripted_stub_reads_nothing_incomplete() {
        let dir = tempfile::tempdir().unwrap();
        let (home, logs) = (dir.path().join("home"), dir.path().join("logs"));
        crate::test_support::plant_gsd_run_stub(&home, &[], &logs);

        let read = read_progress(&home, dir.path(), PhaseId::new(92)).unwrap();

        assert!(!read.any_incomplete());
    }
}
