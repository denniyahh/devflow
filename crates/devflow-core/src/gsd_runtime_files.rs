//! GSD's own runtime files, which the Validate clean-tree read does not count
//! as dirt (D-11, #306).
//!
//! GSD 1.24.0 writes `.planning/state.json` and `.planning/milestone.lock` on
//! every run and its new-project flow ignores neither, so on a project that does
//! not ignore them an unattended run could never reach a Validate pass. It also
//! writes `.gsd/dispatch-isolation-sentinel.json` at executor dispatch; the
//! `.gsd/.gitignore` it seeds hides the sentinel only while `.gsd/` is
//! untracked.
//!
//! The list is exact paths, with no pattern: a near-miss name
//! (`.planning/state.json.bak`, a `.tmp-*` write, a nested or differently cased
//! path) still dirties the tree. GSD's transient locks (`.planning/.lock`,
//! `.planning/STATE.md.lock`) are left out on purpose: a lock or temp write that
//! survives is crash residue the operator should see.
//!
//! Only an untracked or modified entry is exempt. An unmerged, staged-added,
//! deleted or renamed runtime file is a state someone must resolve, so it still
//! dirties the tree.
//!
//! `GSD_DERIVED_PATHS` in the CLI's `commands.rs` (#285) names the same three
//! files for the start warning.

/// GSD's runtime files, as exact paths relative to the repository root.
pub const GSD_RUNTIME_FILES: &[&str] = &[
    ".planning/state.json",
    ".planning/milestone.lock",
    ".gsd/dispatch-isolation-sentinel.json",
];

/// Whether `path` is exactly one of [`GSD_RUNTIME_FILES`].
pub fn is_gsd_runtime_file(path: &str) -> bool {
    GSD_RUNTIME_FILES.contains(&path)
}

/// Whether a `git status --porcelain` entry with status columns `xy` for `path`
/// may be left out of the clean-tree read: `path` is a GSD runtime file and the
/// entry is untracked (`??`) or each column is unchanged (' ') or modified ('M').
pub fn is_ignorable_gsd_runtime_change(xy: &str, path: &str) -> bool {
    if !is_gsd_runtime_file(path) {
        return false;
    }
    xy == "??" || (xy.len() == 2 && xy.chars().all(|column| matches!(column, ' ' | 'M')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_gsd_runtime_paths_match() {
        let rows: &[(&str, bool)] = &[
            (".planning/state.json", true),
            (".planning/milestone.lock", true),
            (".gsd/dispatch-isolation-sentinel.json", true),
            (".planning/state.json.bak", false),
            (".planning/sub/state.json", false),
            (".planning/State.json", false),
            ("planning/state.json", false),
            (".gsd/dispatch-isolation-sentinel.json.tmp-1", false),
            (".gsd/", false),
            ("", false),
        ];
        for (path, expected) in rows {
            assert_eq!(is_gsd_runtime_file(path), *expected, "path {path:?}");
        }
    }

    #[test]
    fn only_untracked_or_modified_runtime_entries_are_ignorable() {
        let rows: &[(&str, &str, bool)] = &[
            ("??", ".planning/state.json", true),
            (" M", ".planning/state.json", true),
            ("M ", ".planning/state.json", true),
            ("MM", ".planning/state.json", true),
            ("UU", ".planning/state.json", false),
            ("AA", ".planning/state.json", false),
            ("DU", ".planning/state.json", false),
            ("A ", ".planning/state.json", false),
            (" D", ".planning/state.json", false),
            ("R ", ".planning/state.json", false),
            ("??", "notes.txt", false),
        ];
        for (xy, path, expected) in rows {
            assert_eq!(
                is_ignorable_gsd_runtime_change(xy, path),
                *expected,
                "status {xy:?} for {path:?}"
            );
        }
    }
}
