//! Keeps the old name of auto-answer, "triage", off every surface the operator
//! meets (#380, 54.4 D-06): the code lines of both crates' sources, the CLI's
//! clap help, the scoped docs and the help snapshot. A line that reads recorded
//! history or names the renamed table is allowed only through `ALLOWED`, which is
//! scoped to one file and must match a line, so it cannot go stale.

use std::path::{Path, PathBuf};

/// The CLI entry point: its `///` lines are clap help the operator reads.
const CLAP_HELP_SOURCE: &str = "crates/devflow-cli/src/main.rs";

/// The old feature name, compared against ASCII-lowercased text.
const OLD_NAME: &str = "triage";

/// The minimum number of source files a real scan reads; fewer means the walk
/// missed the sources.
const MIN_SCANNED_SOURCES: usize = 50;

/// The minimum number of doc files a real scan reads.
const MIN_SCANNED_DOCS: usize = 5;

/// Lines allowed to name the old name: (file, exact substring of the line, reason).
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "crates/devflow-core/src/events.rs",
        "pub const LEGACY_AUTO_ANSWER_KEY: &str = \"triage\";",
        "event logs written before the rename carry this key, and the reader folds them",
    ),
    (
        "crates/devflow-core/src/events.rs",
        "pub const LEGACY_AUTO_ANSWER_FALLBACK: &str = \"triage_fallback\";",
        "event logs written before the rename carry this event name, and the reader folds them",
    ),
    (
        "crates/devflow-core/src/events.rs",
        "pub const LEGACY_ANSWERING_POLICY: &str = \"triage\";",
        "event logs written before the rename carry this policy value, and the reader folds them",
    ),
    (
        "crates/devflow-core/src/question.rs",
        "pub const LEGACY_ANSWERER_PREFIX: &str = \"triage:\";",
        "answered_by values recorded before the rename start with this prefix",
    ),
    (
        "crates/devflow-core/src/config.rs",
        "pub const LEGACY_AUTO_ANSWER_TABLE: &str = \"triage\";",
        "names the renamed devflow.toml table so a leftover one is reported",
    ),
    (
        "crates/devflow-core/src/config.rs",
        "pub const RENAMED_TABLE_NOTE: &str = \"[triage] was renamed to [auto_answer]\";",
        "tells the operator a leftover devflow.toml table was renamed",
    ),
    (
        "crates/devflow-core/src/config.rs",
        "the [triage] table is ignored",
        "warns that a leftover devflow.toml table is not read",
    ),
    (
        "crates/devflow-cli/src/auto_answer_score.rs",
        "const SCORE_DATA_DIR: &str = \"triage\";",
        "the scored-data directory keeps its pre-rename name so data scored before it is found",
    ),
    (
        "OPERATIONS.md",
        "(and the pre-rename `triage:*`)",
        "the refused answered_by prefix recorded before the rename",
    ),
    (
        "OPERATIONS.md",
        "`triage/` in the user data dir",
        "the scored-data directory keeps its pre-rename name",
    ),
    (
        "OPERATIONS.md",
        "leftover `[triage]` table",
        "names the renamed devflow.toml table so a leftover one is recognised",
    ),
    (
        "OPERATIONS.md",
        "[triage] was renamed to [auto_answer])",
        "quotes the status line for a leftover devflow.toml table",
    ),
    (
        "OPERATIONS.md",
        "still holding `[triage]` gets a warning",
        "names the renamed devflow.toml table so a leftover one is recognised",
    ),
    (
        "OPERATIONS.md",
        "before the rename (`triage` object, `triage:jev`, policy `triage`,",
        "names the recorded event fields the reader still folds",
    ),
    (
        "OPERATIONS.md",
        "`triage_fallback`) are still read",
        "names the recorded event the reader still folds",
    ),
    (
        "docs/guides/configuration.md",
        ".planning/phases/54-decision-triage/",
        "a planning directory path recorded before the rename",
    ),
    (
        "docs/guides/configuration.md",
        "still holding the old `[triage]` table",
        "names the renamed devflow.toml table so a leftover one is recognised",
    ),
    (
        "docs/guides/configuration.md",
        "`status` says `auto-answer: off (devflow.toml [triage] was renamed",
        "quotes the status line for a leftover devflow.toml table",
    ),
];

/// The workspace root: two levels above this crate's manifest.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the crate sits two levels below the workspace root")
        .to_path_buf()
}

/// Every file under `dir` with extension `ext`, recursively, sorted.
fn files_with_extension(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in
            std::fs::read_dir(&dir).unwrap_or_else(|err| panic!("read {}: {err}", dir.display()))
        {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|found| found == ext) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// The scoped docs `doc_check` reads: README, ARCHITECTURE, CONTRIBUTING, OPERATIONS
/// and `docs/guides/*.md`.
fn scoped_docs() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut docs: Vec<PathBuf> = [
        "README.md",
        "ARCHITECTURE.md",
        "CONTRIBUTING.md",
        "OPERATIONS.md",
    ]
    .iter()
    .map(|name| root.join(name))
    .collect();
    docs.extend(files_with_extension(&root.join("docs/guides"), "md"));
    docs
}

/// The scanned sources, relative to the workspace root: every `.rs` file of both
/// crates' `src` except `doc_check.rs` and `test_support.rs`, which are compiled
/// only for tests and so never reach the operator.
fn scanned_sources() -> Vec<String> {
    const TEST_ONLY: [&str; 2] = [
        "crates/devflow-core/src/doc_check.rs",
        "crates/devflow-core/src/test_support.rs",
    ];
    let root = workspace_root();
    ["crates/devflow-core/src", "crates/devflow-cli/src"]
        .iter()
        .flat_map(|dir| files_with_extension(&root.join(dir), "rs"))
        .map(|path| relative(&root, &path))
        .filter(|path| !TEST_ONLY.contains(&path.as_str()))
        .collect()
}

/// The scanned docs, relative to the workspace root: the scoped docs and the help
/// snapshot. The repository's own `devflow.toml` is not scanned: it is a
/// per-checkout file that develop never carries (.gitignore) and
/// `scripts/cut-pr-branch.sh` strips, so a scan reading it would pass on a phase
/// branch and fail on the PR branch and in CI. Every scanned path is tracked.
fn scanned_docs() -> Vec<String> {
    let root = workspace_root();
    let mut docs: Vec<String> = scoped_docs()
        .iter()
        .map(|path| relative(&root, path))
        .collect();
    docs.push("crates/devflow-cli/tests/snapshots/devflow-help.txt".to_string());
    docs
}

/// `path` relative to `root`, with `/` separators.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// The lines of `text` the scan reads, numbered from 1. A `.rs` file is cut at its
/// first `mod tests {` line, and its `//` comments are skipped except the `///`
/// clap help lines of the CLI entry point; any other file is read whole.
fn scanned_lines<'a>(path: &str, text: &'a str) -> Vec<(usize, &'a str)> {
    let numbered = text
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line));
    if !path.ends_with(".rs") {
        return numbered.collect();
    }
    numbered
        .take_while(|(_, line)| line.trim() != "mod tests {")
        .filter(|(_, line)| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//") || (path == CLAP_HELP_SOURCE && trimmed.starts_with("///"))
        })
        .collect()
}

/// Whether `line` names the old name in any ASCII letter case once every
/// `ALLOWED` substring for `path` is removed, so an allowed phrase does not hide
/// another use of the old name on the same line.
fn names_old_name(path: &str, line: &str) -> bool {
    let rest = ALLOWED
        .iter()
        .filter(|(file, _, _)| *file == path)
        .fold(line.to_string(), |rest, (_, substring, _)| {
            rest.replace(substring, "")
        });
    rest.to_ascii_lowercase().contains(OLD_NAME)
}

/// The scanned lines of `text` (at `path`) that name the old name outside an
/// allowed phrase, as `path:line: text`.
fn findings_for(path: &str, text: &str) -> Vec<String> {
    scanned_lines(path, text)
        .into_iter()
        .filter(|(_, line)| names_old_name(path, line))
        .map(|(number, line)| format!("{path}:{number}: {}", line.trim()))
        .collect()
}

/// The findings over every file in `paths`, relative to the workspace root.
fn findings_in(paths: &[String]) -> Vec<String> {
    let root = workspace_root();
    paths
        .iter()
        .flat_map(|path| {
            let text = std::fs::read_to_string(root.join(path))
                .unwrap_or_else(|err| panic!("read {path}: {err}"));
            findings_for(path, &text)
        })
        .collect()
}

/// D-06: no scanned surface names the old name outside `ALLOWED`.
#[test]
fn no_scanned_surface_names_triage() {
    let sources = scanned_sources();
    assert!(
        sources.len() >= MIN_SCANNED_SOURCES,
        "only {} source files were found: {sources:?}",
        sources.len()
    );
    let docs = scanned_docs();
    assert!(
        docs.len() >= MIN_SCANNED_DOCS,
        "only {} doc files were found: {docs:?}",
        docs.len()
    );

    let mut found = findings_in(&sources);
    found.extend(findings_in(&docs));
    assert_eq!(
        found,
        Vec::<String>::new(),
        "these lines name triage; rename them to auto-answer or, if they read recorded \
         history or name the renamed table, add them to ALLOWED with the reason"
    );
}

/// Controls: a planted string literal, clap help line, doc line and upper-case
/// literal are each one finding naming the path and line.
#[test]
fn the_scan_reports_planted_triage_text() {
    for (path, text, expected) in [
        (
            "crates/devflow-core/src/state.rs",
            "fn f() {\n    let x = \"triage\";\n}",
            "crates/devflow-core/src/state.rs:2: let x = \"triage\";",
        ),
        (
            CLAP_HELP_SOURCE,
            "    /// Turn decision triage off",
            "crates/devflow-cli/src/main.rs:1: /// Turn decision triage off",
        ),
        (
            "OPERATIONS.md",
            "# Ops\nDecision triage asks Jev first.",
            "OPERATIONS.md:2: Decision triage asks Jev first.",
        ),
        (
            "crates/devflow-cli/src/commands.rs",
            "    let label = \"TRIAGE\";",
            "crates/devflow-cli/src/commands.rs:1: let label = \"TRIAGE\";",
        ),
    ] {
        assert_eq!(
            findings_for(path, text),
            vec![expected.to_string()],
            "planted in {path}: {text}"
        );
    }
}

/// Controls: a comment outside the clap help source, a line after `mod tests {` and
/// an allowlisted line in its own file are not findings; the same allowlisted line
/// in another file is one, and so is an allowlisted line that names the old name
/// a second time.
#[test]
fn the_scan_skips_comments_tests_and_allowlisted_lines() {
    let declaration = "pub const LEGACY_ANSWERER_PREFIX: &str = \"triage:\";";
    for (path, text) in [
        ("crates/devflow-cli/src/commands.rs", "    // triage"),
        (
            "crates/devflow-core/src/state.rs",
            "fn f() {}\nmod tests {\n    let x = \"triage\";\n}",
        ),
        ("crates/devflow-core/src/question.rs", declaration),
    ] {
        assert_eq!(
            findings_for(path, text),
            Vec::<String>::new(),
            "decoy in {path}: {text}"
        );
    }
    assert_eq!(
        findings_for("crates/devflow-core/src/history.rs", declaration),
        vec![format!(
            "crates/devflow-core/src/history.rs:1: {declaration}"
        )],
        "an allowlist entry must not apply outside its own file"
    );
    let with_more = format!("{declaration} let other = \"triage\";");
    assert_eq!(
        findings_for("crates/devflow-core/src/question.rs", &with_more),
        vec![format!(
            "crates/devflow-core/src/question.rs:1: {with_more}"
        )],
        "an allowed phrase must not hide another use on the same line"
    );
}

/// The `(path, substring, reason)` entries whose substring is on no line of the
/// text `text_of(path)` returns, as `path: no scanned line contains ...`.
fn stale_entries(entries: &[(&str, &str, &str)], text_of: impl Fn(&str) -> String) -> Vec<String> {
    entries
        .iter()
        .filter(|(path, substring, _)| {
            let text = text_of(path);
            !scanned_lines(path, &text)
                .iter()
                .any(|(_, line)| line.contains(substring))
        })
        .map(|(path, substring, _)| format!("{path}: no scanned line contains `{substring}`"))
        .collect()
}

/// An entry whose substring sits only on a line the scan skips (a `//` comment,
/// or a line inside a `.rs` file's test module) is stale; a scanned line, or any
/// line of a non-`.rs` file, keeps it.
#[test]
fn an_allowlist_entry_on_a_skipped_line_is_stale() {
    let entries = [
        ("crates/x.rs", "triage_marker", "r"),
        ("crates/y.rs", "triage_marker", "r"),
        ("crates/z.rs", "triage_marker", "r"),
        ("docs/x.md", "triage_marker", "r"),
    ];
    let text_of = |path: &str| -> String {
        match path {
            "crates/x.rs" => "// triage_marker\nfn f() {}\n",
            "crates/y.rs" => "fn f() {}\nmod tests {\n    let triage_marker = 1;\n}\n",
            "crates/z.rs" => "let triage_marker = 1;\n",
            "docs/x.md" => "<!-- triage_marker -->\n",
            other => panic!("unexpected path {other}"),
        }
        .to_string()
    };
    assert_eq!(
        stale_entries(&entries, text_of),
        vec![
            "crates/x.rs: no scanned line contains `triage_marker`".to_string(),
            "crates/y.rs: no scanned line contains `triage_marker`".to_string(),
        ]
    );
}

/// Every `ALLOWED` entry has a reason and matches a line the scan reads.
#[test]
fn every_allowlist_entry_matches_a_line() {
    let root = workspace_root();
    for (path, substring, reason) in ALLOWED {
        assert!(
            !reason.trim().is_empty(),
            "{path}: `{substring}` has no reason"
        );
    }
    let stale = stale_entries(ALLOWED, |path| {
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|err| panic!("read {path}: {err}"))
    });
    assert!(stale.is_empty(), "remove the stale entries: {stale:#?}");
}

/// The `standing_answer_skipped` docs say what `match_rules` records in
/// `rules`: for `recommendation_differs`, only the rules whose recommendation
/// differs.
#[test]
fn the_standing_answer_skipped_docs_name_the_rules_the_code_lists() {
    let root = workspace_root();
    let phrase = "the rules whose recommended option differs";
    let lacking: Vec<&str> = ["crates/devflow-core/src/events.rs", "OPERATIONS.md"]
        .into_iter()
        .filter(|path| {
            !std::fs::read_to_string(root.join(path))
                .unwrap_or_else(|err| panic!("read {path}: {err}"))
                .contains(phrase)
        })
        .collect();
    assert!(lacking.is_empty(), "{lacking:?} lack `{phrase}`");
}
