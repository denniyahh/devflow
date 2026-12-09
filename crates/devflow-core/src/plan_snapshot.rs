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
//! | `executed` | GSD's `init.execute-phase`: not in `incomplete_plans` (which drops superseded plans and counts any SUMMARY as done), and the plan's SUMMARY in `summaries` is not `status: blocked` |
//! | `commit_refs` | git subjects `{type}(<plan id>): …` on `base..HEAD` and `base..worktree-agent-*` |
//!
//! A fact not yet read is `None`, never `false`: a fresh [`PhasePlans::read`]
//! fills only what the plan files themselves say.

use std::collections::{BTreeMap, BTreeSet};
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

impl PlanState {
    /// A fresh entry for `plan_file` with every unread fact `None`.
    fn unread(plan_file: String, human_only_checkpoint: bool) -> PlanState {
        PlanState {
            plan_file,
            human_only_checkpoint,
            committed: None,
            executed: None,
            commit_refs: None,
        }
    }

    /// Whether the plan has executor commits but GSD does not count it as
    /// executed (#215). `None` while either fact is unread.
    #[must_use]
    pub fn orphaned(&self) -> Option<bool> {
        let refs = self.commit_refs.as_ref()?;
        let executed = self.executed?;
        Some(!refs.is_empty() && !executed)
    }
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
                PlanState::unread(plan_file, human_only_checkpoint)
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

    /// Set `executed` from [`PlanProgress::is_executed`]: `Some(false)` for a
    /// plan GSD lists as incomplete or whose SUMMARY is `status: blocked`,
    /// `Some(true)` for every other plan.
    #[must_use]
    pub fn with_progress(mut self, progress: &PlanProgress) -> PhasePlans {
        for plan in &mut self.plans {
            plan.executed = Some(progress.is_executed(&plan.plan_file));
        }
        self
    }
}

impl PhasePlans {
    /// Set `committed` from git's uncommitted plan paths (repo-relative, as
    /// #305's `uncommitted_plan_files` returns them), matched on file name:
    /// `Some(false)` for a listed plan, `Some(true)` for every other. A listed
    /// plan the snapshot did not read from disk (a deleted tracked plan) is
    /// added, so no listed plan is dropped.
    #[must_use]
    pub fn with_uncommitted(mut self, uncommitted: &[String]) -> PhasePlans {
        let names: BTreeSet<&str> = uncommitted
            .iter()
            .map(|path| path.rsplit('/').next().unwrap_or(path))
            .collect();
        for plan in &mut self.plans {
            plan.committed = Some(!names.contains(plan.plan_file.as_str()));
        }
        for name in names {
            if !self.plans.iter().any(|plan| plan.plan_file == name) {
                let mut added = PlanState::unread(name.to_owned(), false);
                added.committed = Some(false);
                self.plans.push(added);
            }
        }
        self.plans.sort_by(|a, b| a.plan_file.cmp(&b.plan_file));
        self
    }

    /// Set `commit_refs` from [`read_commit_refs`]; a plan with no entry has
    /// no executor commits, an empty list.
    #[must_use]
    pub fn with_commit_refs(mut self, refs: &BTreeMap<String, Vec<String>>) -> PhasePlans {
        for plan in &mut self.plans {
            plan.commit_refs = Some(refs.get(&plan.plan_file).cloned().unwrap_or_default());
        }
        self
    }

    /// The plans [`PlanState::orphaned`] reads as orphaned; a plan with an
    /// unread fact is not listed.
    #[must_use]
    pub fn orphaned(&self) -> Vec<&PlanState> {
        self.plans
            .iter()
            .filter(|plan| plan.orphaned() == Some(true))
            .collect()
    }

    /// One line naming each orphaned plan and the refs carrying its commits
    /// (#215), or `None` when no plan is orphaned. At most
    /// [`ORPHAN_REASON_PLANS`] plans, and as many refs per plan, are named; the
    /// rest are counted. Control characters are removed from every name.
    #[must_use]
    pub fn orphan_reason(&self) -> Option<String> {
        let orphaned = self.orphaned();
        if orphaned.is_empty() {
            return None;
        }
        let named = orphaned.iter().map(|plan| {
            let refs = plan.commit_refs.as_deref().unwrap_or_default();
            format!(
                "{} (commits on {})",
                without_controls(&plan.plan_file),
                bounded_list(refs.iter().map(|name| without_controls(name)), ", ")
            )
        });
        Some(format!(
            "{} plan(s) have executor commits and no SUMMARY: {}",
            orphaned.len(),
            bounded_list(named, "; ")
        ))
    }
}

/// The most plans (and refs per plan) [`PhasePlans::orphan_reason`] names.
const ORPHAN_REASON_PLANS: usize = 10;

/// `text` without control characters, so an agent-written name cannot break
/// the line it is quoted in.
fn without_controls(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// The first [`ORPHAN_REASON_PLANS`] of `items` joined by `separator`, then
/// `and N more` for the rest.
fn bounded_list(items: impl ExactSizeIterator<Item = String>, separator: &str) -> String {
    let total = items.len();
    let mut text = items
        .take(ORPHAN_REASON_PLANS)
        .collect::<Vec<_>>()
        .join(separator);
    if total > ORPHAN_REASON_PLANS {
        text = format!("{text} and {} more", total - ORPHAN_REASON_PLANS);
    }
    text
}

/// Map each of `plan_files` to the refs carrying its executor commits.
///
/// Reads commit subjects on `<base>..HEAD` (recorded under the current branch
/// name) and on `<base>..<ref>` for every `refs/heads/worktree-agent-*` ref,
/// and maps a subject only when its Conventional-Commit scope
/// (`type(scope)` or `type(scope)!`, then `:`) equals a listed plan's id (the
/// file name without `-PLAN.md`) exactly. The list rules out a well-formed id
/// such as `54.7-031`, and its padded ids (`05-01`) rule out `5-01`. Keys are
/// only plans with at least one matching commit. A git failure is `Err` with
/// git's stderr, never an empty map.
pub fn read_commit_refs(
    evidence_root: &Path,
    base: &str,
    plan_files: &[String],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let ids: BTreeMap<&str, &String> = plan_files
        .iter()
        .filter_map(|file| Some((file.strip_suffix("-PLAN.md")?, file)))
        .collect();
    let head = git_stdout(evidence_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let mut ranges = vec![(head.trim().to_owned(), format!("{base}..HEAD"))];
    let agent_refs = git_stdout(
        evidence_root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/worktree-agent-*",
        ],
    )?;
    for full in agent_refs.lines() {
        let name = full.strip_prefix("refs/heads/").unwrap_or(full);
        ranges.push((name.to_owned(), format!("{base}..{full}")));
    }
    let mut map = BTreeMap::<String, Vec<String>>::new();
    for (name, range) in ranges {
        for subject in git_stdout(evidence_root, &["log", "--format=%s", &range])?.lines() {
            let Some(file) = commit_scope(subject).and_then(|scope| ids.get(scope)) else {
                continue;
            };
            let carried = map.entry((*file).clone()).or_default();
            if !carried.contains(&name) {
                carried.push(name.clone());
            }
        }
    }
    Ok(map)
}

/// The scope of a Conventional-Commit subject `type(scope)[!]: …`.
fn commit_scope(subject: &str) -> Option<&str> {
    let (kind, rest) = subject.split_once('(')?;
    if kind.is_empty() || !kind.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let (scope, rest) = rest.split_once(')')?;
    let rest = rest.strip_prefix('!').unwrap_or(rest);
    rest.starts_with(':').then_some(scope)
}

/// `git <args>`'s stdout in `root`, or git's stderr on failure.
fn git_stdout(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = crate::git::git_command(root)
        .args(args)
        .output()
        .map_err(|error| format!("git {args:?} could not run: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?} exited {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The plans GSD's `init.execute-phase` still counts as incomplete, and the
/// plans whose SUMMARY is `status: blocked`, by plan file name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanProgress {
    incomplete: BTreeSet<String>,
    blocked: BTreeSet<String>,
}

impl PlanProgress {
    /// Read an `init.execute-phase` result's `incomplete_plans`; no SUMMARY
    /// is read, so no plan is blocked ([`read_progress`] reads them).
    ///
    /// GSD answers a phase it cannot find with `phase_found: false` and an
    /// empty `incomplete_plans`, so the phase must be found (with a non-empty
    /// `phase_dir`) before the list means anything. Then `incomplete_plans`
    /// must be an array of plan file names as GSD lists them
    /// ([`is_gsd_plan_name`]): a plan id or a path would never match a listed
    /// plan and so would read as "executed".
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
                Some(name) if is_gsd_plan_name(name) => Ok(name.to_owned()),
                _ => Err(not_a_plan_list()),
            })
            .collect::<Result<_, _>>()?;
        Ok(PlanProgress {
            incomplete,
            blocked: BTreeSet::new(),
        })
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

    /// Whether `plan_file` is executed: GSD does not list it as incomplete
    /// and its SUMMARY is not `status: blocked` (#215, #424).
    #[must_use]
    pub fn is_executed(&self, plan_file: &str) -> bool {
        !self.is_incomplete(plan_file) && !self.blocked.contains(plan_file)
    }

    /// Whether any plan is not executed, as [`Self::is_executed`] reads it.
    #[must_use]
    pub fn any_unexecuted(&self) -> bool {
        self.any_incomplete() || !self.blocked.is_empty()
    }
}

/// Ask GSD, through the launcher under `home`, which of `phase`'s plans are
/// still incomplete, then read each SUMMARY GSD lists for a `status: blocked`.
/// A reader failure is a value, never "no incomplete plans".
pub fn read_progress(
    home: &Path,
    evidence_root: &Path,
    phase: PhaseId,
) -> Result<PlanProgress, ReaderFailure> {
    let init = gsd_reader::init_execute_phase(home, evidence_root, phase)?;
    let mut progress = PlanProgress::from_init_json(&init)?;
    // `from_init_json` refused a reply without a non-empty `phase_dir`.
    let phase_dir = evidence_root.join(init["phase_dir"].as_str().unwrap_or_default());
    progress.blocked = blocked_plans(&init, &phase_dir)?;
    Ok(progress)
}

/// The plans in the reply's `plans` whose SUMMARY in `summaries`, read under
/// `phase_dir`, is `status: blocked`. A SUMMARY that cannot be read is a
/// failure, never "executed"; a blocked one that pairs with no live plan (a
/// superseded plan's) is not counted, as GSD does not count it (#525).
fn blocked_plans(init: &Value, phase_dir: &Path) -> Result<BTreeSet<String>, ReaderFailure> {
    let plans = string_list(init, "plans")?;
    let mut blocked = BTreeSet::new();
    for summary in string_list(init, "summaries")? {
        let status_unknown = |message: String| ReaderFailure::SummaryStatus {
            summary: summary.to_owned(),
            message,
        };
        let text = std::fs::read(phase_dir.join(summary))
            .map_err(|error| status_unknown(error.to_string()))?;
        if !frontmatter_status(&String::from_utf8_lossy(&text))
            .is_some_and(|status| status.eq_ignore_ascii_case("blocked"))
        {
            continue;
        }
        let paired: Vec<&str> = plans
            .iter()
            .copied()
            .filter(|plan| summary_candidates(plan).iter().any(|name| name == summary))
            .collect();
        // GSD keeps a superseded plan's SUMMARY in `summaries` but drops the
        // plan from `plans`; a SUMMARY that pairs with no live plan is counted
        // by neither GSD nor DevFlow (#525).
        blocked.extend(paired.into_iter().map(str::to_owned));
    }
    Ok(blocked)
}

/// The reply's `key`, which must be an array of strings.
fn string_list<'a>(init: &'a Value, key: &str) -> Result<Vec<&'a str>, ReaderFailure> {
    let missing = || ReaderFailure::MissingField {
        key: key.to_owned(),
    };
    init[key]
        .as_array()
        .ok_or_else(missing)?
        .iter()
        .map(|element| element.as_str().ok_or_else(missing))
        .collect()
}

/// Whether `name` is a plan file name as gsd-core 1.24.0 lists one: a file of
/// the phase directory, or of its `plans/` directory as `plans/<file>`, whose
/// name carries `PLAN` and ends `.md` (#525).
fn is_gsd_plan_name(name: &str) -> bool {
    let file = name.strip_prefix("plans/").unwrap_or(name);
    !file.contains('/') && file.ends_with(".md") && file.to_ascii_lowercase().contains("plan")
}

/// The SUMMARY names GSD pairs with `plan` (gsd-core 1.24.0's
/// `summaryCandidates`): `PLAN` in the file name replaced by `SUMMARY`,
/// `-SUMMARY.md` appended to the stem, the extended form (`NN-PLAN-MM` to
/// `NN-MM-SUMMARY.md`) and the canonical-id form (`68-01-setup-PLAN.md` to
/// `68-01-SUMMARY.md`), each in the plan's own directory.
fn summary_candidates(plan: &str) -> Vec<String> {
    let (dir, file) = plan
        .rfind('/')
        .map_or(("", plan), |slash| plan.split_at(slash + 1));
    let stem = file.strip_suffix(".md").unwrap_or(file);
    let replaced = match stem.to_ascii_lowercase().find("plan") {
        Some(at) => format!("{}SUMMARY{}", &stem[..at], &stem[at + "plan".len()..]),
        None => stem.to_owned(),
    };
    let mut candidates = vec![
        format!("{dir}{replaced}.md"),
        format!("{dir}{stem}-SUMMARY.md"),
    ];
    if let Some((phase, plan_number)) = extended_plan_ids(stem) {
        candidates.push(format!("{dir}{phase}-{plan_number}-SUMMARY.md"));
    }
    let plan_stem = strip_suffix_ignore_case(stem, "-PLAN").unwrap_or(stem);
    let canonical = canonical_plan_id(stem);
    if canonical != plan_stem {
        candidates.push(format!("{dir}{canonical}-SUMMARY.md"));
    }
    candidates
}

/// `NN` and `MM` of a stem that opens `NN-PLAN-MM` (GSD's
/// `/^(\d+)-PLAN-(\d+)/i`).
fn extended_plan_ids(stem: &str) -> Option<(&str, &str)> {
    let phase_len = stem.bytes().take_while(u8::is_ascii_digit).count();
    let rest = stem.get(phase_len..)?;
    let marker = "-PLAN-";
    if phase_len == 0 || !rest.get(..marker.len())?.eq_ignore_ascii_case(marker) {
        return None;
    }
    let after = &rest[marker.len()..];
    let plan_len = after.bytes().take_while(u8::is_ascii_digit).count();
    (plan_len > 0).then(|| (&stem[..phase_len], &after[..plan_len]))
}

/// GSD's `extractCanonicalPlanId` over `stem` (a plan file name without
/// `.md`): the first phase token and the plan token after it, joined by `-`,
/// or the stem without its `-PLAN`/`-SUMMARY` suffix when there is no pair.
fn canonical_plan_id(stem: &str) -> String {
    let base = strip_suffix_ignore_case(stem, "-PLAN")
        .or_else(|| strip_suffix_ignore_case(stem, "-SUMMARY"))
        .unwrap_or(stem);
    let parts: Vec<&str> = base.split('-').filter(|part| !part.is_empty()).collect();
    let phase_at = parts.iter().position(|part| is_id_token(part, false));
    match phase_at {
        Some(at)
            if parts
                .get(at + 1)
                .is_some_and(|part| is_id_token(part, true)) =>
        {
            format!("{}-{}", parts[at], parts[at + 1])
        }
        _ => base.to_owned(),
    }
}

/// GSD's id-token rule: digits and an optional letter, or one digit and a
/// letter, then `.N` segments. A phase token has two or more digits; a plan
/// token (`exactly_two`) exactly two, so a year in a slug is not an id.
fn is_id_token(part: &str, exactly_two: bool) -> bool {
    let mut segments = part.split('.');
    let head = segments.next().unwrap_or_default();
    let digits = head.bytes().take_while(u8::is_ascii_digit).count();
    let letters = &head[digits..];
    let one_letter = letters.len() == 1 && letters.bytes().all(|b| b.is_ascii_alphabetic());
    let head_ok = match digits {
        1 => one_letter,
        2 => letters.is_empty() || one_letter,
        n => n > 2 && !exactly_two && (letters.is_empty() || one_letter),
    };
    head_ok
        && segments
            .all(|segment| !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit()))
}

/// `text` without a trailing `suffix`, compared ignoring ASCII case.
fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(suffix.len())?;
    (text.is_char_boundary(at) && text[at..].eq_ignore_ascii_case(suffix)).then(|| &text[..at])
}

/// The top-level `status` of a SUMMARY's frontmatter, as GSD reads it: the
/// frontmatter opens on the first line and must be closed, a trailing
/// ` # comment` is dropped, and surrounding quotes are removed.
fn frontmatter_status(text: &str) -> Option<&str> {
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let region: Vec<&str> = lines.collect();
    let end = region.iter().position(|line| line.trim_end() == "---")?;
    let value = region[..end]
        .iter()
        .find_map(|line| line.strip_prefix("status:"))?;
    let comment = value
        .char_indices()
        .find(|&(at, ch)| ch == '#' && value[..at].ends_with(char::is_whitespace))
        .map_or(value.len(), |(at, _)| at);
    let value = value[..comment].trim();
    Some(
        ['"', '\'']
            .iter()
            .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
            .unwrap_or(value),
    )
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
                matches!(
                    progress(json.clone()),
                    Err(ReaderFailure::PhaseDirNotFound { .. })
                ),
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

    /// Read `phase` 92's progress through a stub whose `init.execute-phase`
    /// reply is `reply`, in `dir`.
    fn read_progress_answering(
        dir: &Path,
        reply: &serde_json::Value,
    ) -> Result<PlanProgress, ReaderFailure> {
        let (home, logs) = (dir.join("home"), dir.join("logs"));
        crate::test_support::plant_gsd_run_stub(&home, &[], &logs);
        std::fs::write(logs.join("gsd-init-execute-phase"), reply.to_string()).unwrap();
        read_progress(&home, dir, PhaseId::new(92))
    }

    /// GSD's reply for phase 92 with both plans summarized.
    fn both_plans_summarized() -> serde_json::Value {
        serde_json::json!({
            "phase_found": true,
            "phase_dir": ".planning/phases/92-probe",
            "plans": ["92-01-PLAN.md", "92-02-PLAN.md"],
            "summaries": ["92-01-SUMMARY.md", "92-02-SUMMARY.md"],
            "incomplete_plans": []
        })
    }

    /// GSD's `incomplete_plans` counts any SUMMARY as done; a plan whose
    /// SUMMARY says `status: blocked` is still not executed (#215, #424).
    #[test]
    fn a_plan_whose_summary_is_blocked_reads_as_not_executed() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(dir.path(), "92-01-PLAN.md", &task("type=\"auto\""));
        write_plan(dir.path(), "92-02-PLAN.md", &task("type=\"auto\""));
        write_plan(
            dir.path(),
            "92-01-SUMMARY.md",
            "---\nstatus: blocked\n---\n",
        );
        write_plan(
            dir.path(),
            "92-02-SUMMARY.md",
            "---\nstatus: complete\n---\n",
        );

        let read = read_progress_answering(dir.path(), &both_plans_summarized()).unwrap();
        let snapshot = PhasePlans::read(dir.path(), PhaseId::new(92)).with_progress(&read);

        let executed: Vec<_> = snapshot.plans.iter().map(|p| p.executed).collect();
        assert_eq!(
            executed,
            [Some(false), Some(true)],
            "the blocked plan is not executed; the completed one is"
        );
    }

    /// A SUMMARY GSD lists that cannot be read is a reader failure, never
    /// "executed".
    #[test]
    fn a_listed_summary_that_cannot_be_read_is_a_reader_failure() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(
            dir.path(),
            "92-02-SUMMARY.md",
            "---\nstatus: complete\n---\n",
        );

        let read = read_progress_answering(dir.path(), &both_plans_summarized());

        assert!(
            matches!(read, Err(ref failure) if failure.label() == "gsd_summary_status_unknown"
                && failure.to_string().contains("92-01-SUMMARY.md")),
            "{read:?}"
        );
    }

    /// GSD lists a nested plan as `plans/<file>` and accepts a bare `PLAN.md`
    /// (gsd-core 1.24.0 plan-scan); both are plan names, not a reader failure (#525).
    #[test]
    fn gsd_s_nested_and_bare_plan_names_are_plan_file_names() {
        let read = progress(serde_json::json!({
            "phase_found": true, "phase_dir": "p",
            "incomplete_plans": ["plans/PLAN-01.md", "PLAN.md"]
        }));

        let read = read.expect("GSD's nested and bare plan names are plan file names");
        assert!(read.is_incomplete("plans/PLAN-01.md") && read.is_incomplete("PLAN.md"));
    }

    /// A blocked SUMMARY named by GSD's extended (`NN-PLAN-MM`) or canonical-id
    /// (slugged plan) form pairs with its plan, as gsd-core's
    /// `summaryCandidates` pairs it (#525).
    #[test]
    fn a_blocked_summary_in_gsd_s_extended_and_canonical_forms_pairs_with_its_plan() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(
            dir.path(),
            "92-01-SUMMARY.md",
            "---\nstatus: blocked\n---\n",
        );
        write_plan(
            dir.path(),
            "92-02-SUMMARY.md",
            "---\nstatus: blocked\n---\n",
        );
        let reply = serde_json::json!({
            "phase_found": true,
            "phase_dir": ".planning/phases/92-probe",
            "plans": ["92-PLAN-01.md", "92-02-setup-PLAN.md"],
            "summaries": ["92-01-SUMMARY.md", "92-02-SUMMARY.md"],
            "incomplete_plans": []
        });

        let read = read_progress_answering(dir.path(), &reply).expect("both SUMMARYs pair");

        assert!(
            !read.is_executed("92-PLAN-01.md") && !read.is_executed("92-02-setup-PLAN.md"),
            "a plan whose SUMMARY is blocked is not executed: {read:?}"
        );
    }

    /// GSD drops a superseded plan from `plans` but keeps its old SUMMARY in
    /// `summaries`; a blocked SUMMARY that pairs with no live plan is not
    /// counted, as GSD does not count it (#525).
    #[test]
    fn a_blocked_summary_of_a_superseded_plan_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(
            dir.path(),
            "92-01-SUMMARY.md",
            "---\nstatus: blocked\n---\n",
        );
        write_plan(
            dir.path(),
            "92-02-SUMMARY.md",
            "---\nstatus: complete\n---\n",
        );
        let reply = serde_json::json!({
            "phase_found": true,
            "phase_dir": ".planning/phases/92-probe",
            "plans": ["92-02-PLAN.md"],
            "summaries": ["92-01-SUMMARY.md", "92-02-SUMMARY.md"],
            "incomplete_plans": []
        });

        let read = read_progress_answering(dir.path(), &reply)
            .expect("a superseded plan's blocked SUMMARY is not a reader failure");

        assert!(!read.any_unexecuted(), "{read:?}");
    }

    /// A reply without `summaries` cannot say which SUMMARY is blocked, so it
    /// is a reader failure.
    #[test]
    fn an_init_json_without_summaries_is_a_reader_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut reply = both_plans_summarized();
        reply.as_object_mut().unwrap().remove("summaries");

        let read = read_progress_answering(dir.path(), &reply);

        assert!(
            matches!(read, Err(ReaderFailure::MissingField { ref key }) if key == "summaries"),
            "{read:?}"
        );
    }

    fn git(root: &Path, args: &[&str]) {
        let output = crate::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn commit(root: &Path, subject: &str) {
        git(root, &["commit", "-q", "--allow-empty", "-m", subject]);
    }

    /// A repo on `feature`, cut from `develop` after one base commit.
    fn repo_on_feature() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "-b", "develop"]);
        git(root, &["config", "user.email", "test@example.com"]);
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "commit.gpgsign", "false"]);
        git(root, &["config", "core.hooksPath", "/dev/null"]);
        commit(root, "chore: base");
        git(root, &["checkout", "-q", "-b", "feature"]);
        dir
    }

    /// Commit `subjects` on a new branch `name` off `develop`, then return to
    /// `feature`.
    fn branch_with(root: &Path, name: &str, subjects: &[&str]) {
        git(root, &["checkout", "-q", "-b", name, "develop"]);
        for subject in subjects {
            commit(root, subject);
        }
        git(root, &["checkout", "-q", "feature"]);
    }

    fn refs(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(plan, refs)| {
                let refs = refs.iter().map(|r| (*r).to_owned()).collect();
                ((*plan).to_owned(), refs)
            })
            .collect()
    }

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn commit_refs_match_the_exact_plan_scope() {
        let dir = repo_on_feature();
        let root = dir.path();
        commit(root, "feat(54.7-03): x");
        commit(root, "docs(54.7-04)!: y");
        branch_with(
            root,
            "worktree-agent-controls",
            &[
                "feat(54.7-031): z",
                "chore: 54.7-03",
                "feat(54.7-04) no colon",
            ],
        );

        let read = read_commit_refs(
            root,
            "develop",
            &files(&["54.7-03-PLAN.md", "54.7-04-PLAN.md"]),
        )
        .unwrap();

        assert_eq!(
            read,
            refs(&[
                ("54.7-03-PLAN.md", &["feature"]),
                ("54.7-04-PLAN.md", &["feature"])
            ])
        );
    }

    #[test]
    fn commit_refs_match_a_single_digit_phase_by_its_padded_id() {
        let dir = repo_on_feature();
        let root = dir.path();
        commit(root, "feat(05-01): x");
        branch_with(root, "worktree-agent-unpadded", &["feat(5-01): y"]);

        let read = read_commit_refs(root, "develop", &files(&["05-01-PLAN.md"])).unwrap();

        assert_eq!(read, refs(&[("05-01-PLAN.md", &["feature"])]));
    }

    #[test]
    fn a_worktree_agent_branch_carries_its_plan_commits() {
        let dir = repo_on_feature();
        let root = dir.path();
        branch_with(root, "worktree-agent-abc", &["feat(54.7-05): x"]);

        let read = read_commit_refs(root, "develop", &files(&["54.7-05-PLAN.md"])).unwrap();

        assert_eq!(read, refs(&[("54.7-05-PLAN.md", &["worktree-agent-abc"])]));
    }

    #[test]
    fn commit_refs_report_a_git_failure_as_an_error() {
        let dir = repo_on_feature();

        let read = read_commit_refs(dir.path(), "no-such-base", &files(&["54.7-05-PLAN.md"]));

        assert!(read.is_err(), "{read:?}");
    }

    fn plan(commit_refs: Option<&[&str]>, executed: Option<bool>) -> PlanState {
        PlanState {
            plan_file: "92-01-PLAN.md".to_owned(),
            human_only_checkpoint: false,
            committed: Some(true),
            executed,
            commit_refs: commit_refs.map(|refs| refs.iter().map(|r| (*r).to_owned()).collect()),
        }
    }

    #[test]
    fn a_plan_with_commits_and_no_summary_is_orphaned() {
        let snapshot = PhasePlans {
            plans: vec![plan(Some(&["worktree-agent-abc"]), Some(false))],
        };
        assert_eq!(snapshot.plans[0].orphaned(), Some(true));
        assert_eq!(snapshot.orphaned().len(), 1);
    }

    #[test]
    fn a_plan_with_commits_and_a_summary_is_complete() {
        assert_eq!(plan(Some(&["feature"]), Some(true)).orphaned(), Some(false));
    }

    #[test]
    fn a_plan_with_no_commits_is_not_started() {
        assert_eq!(plan(Some(&[]), Some(false)).orphaned(), Some(false));
    }

    #[test]
    fn a_plan_with_an_unread_fact_is_not_listed_as_orphaned() {
        let snapshot = PhasePlans {
            plans: vec![
                plan(None, Some(false)),
                plan(Some(&["worktree-agent-abc"]), None),
            ],
        };
        assert!(snapshot.plans.iter().all(|p| p.orphaned().is_none()));
        assert!(snapshot.orphaned().is_empty());
    }

    fn orphaned_plans(count: usize) -> PhasePlans {
        PhasePlans {
            plans: (1..=count)
                .map(|number| PlanState {
                    plan_file: format!("92-{number:02}-PLAN.md"),
                    commit_refs: Some(vec![format!("worktree-agent-{number:02}")]),
                    ..plan(None, Some(false))
                })
                .collect(),
        }
    }

    #[test]
    fn the_orphan_reason_names_each_orphaned_plan_and_its_branches() {
        let two = orphaned_plans(2)
            .orphan_reason()
            .expect("two orphaned plans");
        for name in [
            "92-01-PLAN.md",
            "92-02-PLAN.md",
            "worktree-agent-01",
            "worktree-agent-02",
        ] {
            assert!(two.contains(name), "{name} is not named: {two}");
        }
        assert!(!two.contains('\n'), "the reason is one line: {two:?}");

        let fifteen = orphaned_plans(15)
            .orphan_reason()
            .expect("fifteen orphaned plans");
        assert!(fifteen.contains("92-10-PLAN.md"), "{fifteen}");
        assert!(
            !fifteen.contains("92-11-PLAN.md"),
            "an eleventh plan is named: {fifteen}"
        );
        assert!(fifteen.contains("and 5 more"), "{fifteen}");

        let mut hostile = orphaned_plans(1);
        hostile.plans[0].commit_refs = Some(vec!["evil\nbranch\u{1b}[31m".to_owned()]);
        let reason = hostile.orphan_reason().expect("one orphaned plan");
        assert!(
            reason.contains("evilbranch[31m"),
            "the branch is named without its control characters: {reason:?}"
        );
        assert!(!reason.chars().any(char::is_control), "{reason:?}");

        let mut none = orphaned_plans(2);
        none.plans[0].executed = Some(true);
        none.plans[1].commit_refs = Some(Vec::new());
        assert_eq!(none.orphan_reason(), None, "no plan is orphaned");
    }

    #[test]
    fn with_commit_refs_reads_a_plan_without_commits_as_an_empty_list() {
        let snapshot = PhasePlans {
            plans: vec![plan(None, None)],
        }
        .with_commit_refs(&refs(&[("92-02-PLAN.md", &["feature"])]));
        assert_eq!(snapshot.plans[0].commit_refs, Some(Vec::new()));
    }

    #[test]
    fn with_uncommitted_marks_the_listed_plans_and_keeps_absent_ones() {
        let dir = tempfile::tempdir().unwrap();
        write_plan(dir.path(), "92-01-PLAN.md", &task("type=\"auto\""));
        write_plan(dir.path(), "92-02-PLAN.md", &task("type=\"auto\""));
        let read = PhasePlans::read(dir.path(), PhaseId::new(92));

        let marked = read.clone().with_uncommitted(&files(&[
            ".planning/phases/92-probe/92-02-PLAN.md",
            ".planning/phases/92-probe/92-03-PLAN.md",
        ]));
        let committed: Vec<_> = marked
            .plans
            .iter()
            .map(|p| (p.plan_file.as_str(), p.committed))
            .collect();
        assert_eq!(
            committed,
            [
                ("92-01-PLAN.md", Some(true)),
                ("92-02-PLAN.md", Some(false)),
                ("92-03-PLAN.md", Some(false)),
            ]
        );

        let clean = read.with_uncommitted(&[]);
        assert!(clean.plans.iter().all(|p| p.committed == Some(true)));
    }
}
