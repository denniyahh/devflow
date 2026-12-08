//! Deterministic operator-documentation and runtime-path invariants.

use std::path::{Path, PathBuf};

use crate::phase_id::PhaseId;
use crate::{agent_result, calibration, events, gates::Gates, workflow};

const SCOPED_DOCS: &[&str] = &[
    "README.md",
    "ARCHITECTURE.md",
    "CONTRIBUTING.md",
    "OPERATIONS.md",
];

#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct Allowlist {
    #[serde(default)]
    exceptions: Vec<AllowlistEntry>,
}

#[derive(Debug, serde::Deserialize)]
struct AllowlistEntry {
    kind: String,
    token: String,
    reason: Option<String>,
}

fn validate_allowlist(allowlist: &Allowlist) -> Result<(), String> {
    for entry in &allowlist.exceptions {
        if entry.reason.as_deref().is_none_or(str::is_empty) {
            return Err(format!(
                "allowlist exception `{}` ({}) requires a non-empty reason",
                entry.token, entry.kind
            ));
        }
    }
    Ok(())
}

pub(crate) fn load_allowlist() -> Allowlist {
    let contents = std::fs::read_to_string(workspace_root().join("doc-check-allowlist.toml"))
        .expect("doc-check-allowlist.toml must be readable");
    let allowlist: Allowlist = toml::from_str(&contents).expect("allowlist must be valid TOML");
    validate_allowlist(&allowlist).expect("every allowlist entry must explain its exception");
    allowlist
}

fn is_allowlisted(allowlist: &Allowlist, kind: &str, token: &str) -> bool {
    allowlist
        .exceptions
        .iter()
        .any(|entry| entry.kind == kind && entry.token == token)
}

/// The token of every allowlist entry of `kind`.
pub(crate) fn allowlisted_tokens<'a>(allowlist: &'a Allowlist, kind: &str) -> Vec<&'a str> {
    allowlist
        .exceptions
        .iter()
        .filter(|entry| entry.kind == kind)
        .map(|entry| entry.token.as_str())
        .collect()
}

fn scoped_doc_paths() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut paths: Vec<_> = SCOPED_DOCS.iter().map(|path| root.join(path)).collect();
    let guides = root.join("docs/guides");
    if let Ok(entries) = std::fs::read_dir(guides) {
        paths.extend(entries.flatten().filter_map(|entry| {
            (entry.path().extension().and_then(|ext| ext.to_str()) == Some("md"))
                .then(|| entry.path())
        }));
    }
    paths.sort();
    paths
}

fn read_files(paths: impl IntoIterator<Item = PathBuf>) -> String {
    paths
        .into_iter()
        .map(|path| {
            std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn rust_source() -> String {
    read_files(rust_file_paths())
}

/// Every `.rs` file under `<workspace>/crates`, both crates, src and tests,
/// in sorted order.
pub(crate) fn rust_file_paths() -> Vec<PathBuf> {
    fn visit(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, files);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    visit(&workspace_root().join("crates"), &mut files);
    files.sort();
    files
}

fn extract_tokens(text: &str, prefix: &str, allowed: impl Fn(char) -> bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut offset = 0;
    while let Some(index) = text[offset..].find(prefix) {
        let start = offset + index;
        let end = text[start..]
            .char_indices()
            .take_while(|(index, ch)| *index < prefix.len() || allowed(*ch))
            .last()
            .map(|(index, ch)| start + index + ch.len_utf8())
            .unwrap_or(start + prefix.len());
        found.push(text[start..end].to_owned());
        offset = end.max(start + prefix.len());
    }
    found.sort();
    found.dedup();
    found
}

fn documented_subcommands(docs: &str) -> Vec<String> {
    extract_tokens(docs, "devflow ", |ch| ch.is_ascii_lowercase() || ch == '-')
        .into_iter()
        .filter_map(|token| token.split_whitespace().nth(1).map(str::to_owned))
        .collect()
}

fn documented_flags(docs: &str) -> Vec<String> {
    let mut flags: Vec<_> = docs
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|ch: char| {
                matches!(
                    ch,
                    '`' | '[' | ']' | '(' | ')' | ',' | '.' | ':' | '|' | '"'
                )
            })
        })
        .filter(|word| {
            word.starts_with("--")
                && word.len() > 2
                && word[2..]
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch == '-')
        })
        .map(str::to_owned)
        .collect();
    flags.sort();
    flags.dedup();
    flags
}

fn documented_rust_identifiers(docs: &str) -> Vec<String> {
    let mut identifiers = Vec::new();
    for (index, span) in docs.split('`').enumerate() {
        if index % 2 == 0 || span.chars().any(char::is_whitespace) {
            continue;
        }
        let callable = span.contains('(');
        let qualified = span.contains("::");
        let base = span
            .split('(')
            .next()
            .unwrap_or(span)
            .trim_end_matches("()");
        let identifier = base.rsplit("::").next().unwrap_or(base);
        let upper_camel = identifier.chars().next().is_some_and(char::is_uppercase)
            && identifier.chars().any(char::is_lowercase);
        if (callable || qualified || upper_camel)
            && !identifier.is_empty()
            && identifier
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            identifiers.push(identifier.to_owned());
        }
    }
    identifiers.sort();
    identifiers.dedup();
    identifiers
}

fn enum_variants(source: &str, enum_name: &str) -> Vec<String> {
    let marker = format!("enum {enum_name} {{");
    let body = source
        .split_once(&marker)
        .map(|(_, body)| body)
        .unwrap_or("");
    let mut depth = 1_i32;
    let mut variants = Vec::new();
    for line in body.lines() {
        if depth == 1 {
            let trimmed = line.trim();
            if let Some(name) = trimmed
                .split(['{', ','])
                .next()
                .map(str::trim)
                .filter(|name| {
                    !name.is_empty()
                        && name.chars().next().is_some_and(char::is_uppercase)
                        && name.chars().all(char::is_alphabetic)
                })
            {
                variants.push(name.to_ascii_lowercase());
            }
        }
        depth += line.matches('{').count() as i32;
        depth -= line.matches('}').count() as i32;
        if depth <= 0 {
            break;
        }
    }
    variants.sort();
    variants.dedup();
    variants
}

fn source_read_env_vars(source: &str) -> Vec<String> {
    let all = extract_tokens(source, "DEVFLOW_", |ch| {
        ch.is_ascii_uppercase() || ch == '_' || ch.is_ascii_digit()
    });
    all.into_iter()
        .filter(|token| {
            source.contains(&format!("std::env::var(\"{token}\""))
                || source.contains(&format!("std::env::var_os(\"{token}\""))
                || source.contains(&format!("env_value(\"{token}\""))
        })
        .collect()
}

fn source_contains_path_shape(source: &str, token: &str) -> bool {
    let fragments: Vec<_> = token
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| part.len() >= 3 && !matches!(*part, "devflow" | "phase" | "NN"))
        .collect();
    !fragments.is_empty() && fragments.iter().all(|fragment| source.contains(fragment))
}

pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("devflow-core must live under <workspace>/crates")
        .to_path_buf()
}

fn glob_matches(pattern: &str, value: &str) -> bool {
    let mut rest = value;
    let parts = pattern.split('*');
    let anchored_start = !pattern.starts_with('*');
    let anchored_end = !pattern.ends_with('*');
    let mut first = true;

    for part in parts {
        if part.is_empty() {
            first = false;
            continue;
        }
        if first && anchored_start {
            let Some(next) = rest.strip_prefix(part) else {
                return false;
            };
            rest = next;
        } else if let Some(index) = rest.find(part) {
            rest = &rest[index + part.len()..];
        } else {
            return false;
        }
        first = false;
    }

    !anchored_end || rest.is_empty()
}

fn pattern_covers(pattern: &str, relative_path: &str) -> bool {
    let pattern = pattern.trim_start_matches('/');
    if pattern.ends_with('/') {
        relative_path == pattern.trim_end_matches('/') || relative_path.starts_with(pattern)
    } else {
        glob_matches(pattern, relative_path)
    }
}

#[test]
fn gitignore_covers_all_devflow_paths() {
    let root = Path::new("/representative-project");
    let paths = [
        ("events::events_path", events::events_path(root)),
        (
            "agent_result::stdout_path",
            agent_result::stdout_path(root, PhaseId::new(16)),
        ),
        (
            "agent_result::stderr_path",
            agent_result::stderr_path(root, PhaseId::new(16)),
        ),
        (
            "agent_result::exit_code_path",
            agent_result::exit_code_path(root, PhaseId::new(16)),
        ),
        (
            "agent_result::agent_pid_path",
            agent_result::agent_pid_path(root, PhaseId::new(16)),
        ),
        (
            "agent_result::stop_marker_path",
            agent_result::stop_marker_path(root, PhaseId::new(16)),
        ),
        (
            "agent_result::history_dir",
            agent_result::history_dir(root, PhaseId::new(16)),
        ),
        (
            "workflow::state_path",
            workflow::state_path(root, PhaseId::new(16)),
        ),
        ("Gates::dir", Gates::dir(root)),
        (
            "calibration::calibration_path",
            calibration::calibration_path(root),
        ),
        (
            "calibration::calibration_lock_path",
            calibration::calibration_lock_path(root),
        ),
    ];
    let ignore = std::fs::read_to_string(workspace_root().join(".gitignore"))
        .expect("workspace .gitignore must be readable");
    let patterns: Vec<_> = ignore
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with('!'))
        .collect();

    for (constructor, path) in paths {
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .trim_start_matches('/')
            .to_owned();
        assert!(
            patterns
                .iter()
                .any(|pattern| pattern_covers(pattern, &relative)),
            "{constructor} produced uncovered runtime path `{relative}`; add a matching .gitignore rule"
        );
    }
}

#[test]
fn doc_referenced_identifiers_exist_in_source() {
    let docs = read_files(scoped_doc_paths());
    let source = rust_source();
    let allowlist = load_allowlist();

    for token in extract_tokens(&docs, "DEVFLOW_", |ch| {
        ch.is_ascii_uppercase() || ch == '_' || ch.is_ascii_digit()
    }) {
        assert!(
            source.contains(&token) || is_allowlisted(&allowlist, "docs_to_source", &token),
            "documented environment variable `{token}` does not exist in Rust source"
        );
    }

    let command_variants = enum_variants(&source, "Command");
    let gate_variants = enum_variants(&source, "GateCmd");
    for token in documented_subcommands(&docs) {
        assert!(
            command_variants.contains(&token)
                || gate_variants.contains(&token)
                || is_allowlisted(&allowlist, "docs_to_source", &format!("devflow {token}")),
            "documented command `devflow {token}` does not exist in the CLI enum surface"
        );
    }

    for token in documented_flags(&docs) {
        let field = token.trim_start_matches('-').replace('-', "_");
        assert!(
            source.contains(&token)
                || source.contains(&format!("{field}:"))
                || is_allowlisted(&allowlist, "docs_to_source", &token),
            "documented CLI flag `{token}` does not exist in Rust source"
        );
    }

    for token in documented_rust_identifiers(&docs) {
        assert!(
            source.contains(&token) || is_allowlisted(&allowlist, "docs_to_source", &token),
            "documented Rust identifier `{token}` does not exist in Rust source"
        );
    }

    for token in extract_tokens(&docs, ".devflow/", |ch| {
        ch.is_ascii_alphanumeric() || "_-.*/{}<>".contains(ch)
    }) {
        assert!(
            source.contains(&token)
                || source_contains_path_shape(&source, &token)
                || is_allowlisted(&allowlist, "docs_to_source", &token),
            "documented runtime path `{token}` has no matching source constructor"
        );
    }
}

#[test]
fn source_devflow_env_vars_and_subcommands_are_documented() {
    let docs = read_files(scoped_doc_paths());
    let source = rust_source();
    let allowlist = load_allowlist();

    for token in source_read_env_vars(&source) {
        assert!(
            docs.contains(&token) || is_allowlisted(&allowlist, "source_to_docs", &token),
            "source-read environment variable `{token}` is missing from scoped operator docs"
        );
    }

    for command in enum_variants(&source, "Command") {
        let token = format!("devflow {command}");
        assert!(
            docs.to_ascii_lowercase().contains(&token)
                || is_allowlisted(&allowlist, "source_to_docs", &token),
            "CLI subcommand `{token}` is missing from scoped operator docs"
        );
    }
}

/// What disagrees with `RUST_LOG`'s `off` default, given `main.rs`'s text and
/// the scoped docs' text. `main.rs` must build `EnvFilter::new("off")` in both
/// log-format branches. Every scoped-doc table row whose first cell is
/// `` `RUST_LOG` `` must name `` `off` `` and must not carry a whole cell of
/// `` `info` `` (the 3.0 default). Checking each row, not any line, matters:
/// CONTRIBUTING's row names `info` as a level to choose, which kept the 3.0
/// guard green whatever the other rows said.
fn rust_log_default_findings(main_rs: &str, docs: &str) -> Vec<String> {
    let mut findings = Vec::new();
    if main_rs.matches("EnvFilter::new(\"off\")").count() < 2 {
        findings.push(
            "main.rs must fall back to `EnvFilter::new(\"off\")` in both log-format branches"
                .to_string(),
        );
    }
    let rows: Vec<&str> = docs
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.strip_prefix('|')
                .and_then(|rest| rest.split('|').next())
                .is_some_and(|cell| cell.trim() == "`RUST_LOG`")
        })
        .collect();
    if rows.is_empty() {
        findings.push("no scoped-doc table row documents `RUST_LOG`".to_string());
    }
    for row in rows {
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        if !row.contains("`off`") || cells.contains(&"`info`") {
            findings.push(format!(
                "this `RUST_LOG` row does not name `off` as the default: {row}"
            ));
        }
    }
    findings
}

#[test]
fn pinned_doc_claims_match_source() {
    let docs = read_files(scoped_doc_paths());
    let cli = std::fs::read_to_string(workspace_root().join("crates/devflow-cli/src/main.rs"))
        .expect("CLI source must be readable");

    assert_eq!(
        rust_log_default_findings(&cli, &docs),
        Vec::<String>::new(),
        "RUST_LOG's default in main.rs and the scoped docs must be `off`"
    );

    // Control: the 3.0 main.rs fallback, `info` in both branches.
    let old_fallback = concat!(
        "let filter = tracing_subscriber::EnvFilter::try_from_default_env()\n",
        "    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(\"info\"));\n",
    )
    .repeat(2);
    assert_eq!(
        rust_log_default_findings(&old_fallback, &docs).len(),
        1,
        "the 3.0 `info` fallback in main.rs must be reported"
    );

    // Control: the 3.0 OPERATIONS.md row, default `info`.
    let old_row = "| `RUST_LOG` | `info` | Log verbosity (stderr) |";
    let findings = rust_log_default_findings(&cli, old_row);
    assert!(
        findings.len() == 1 && findings[0].contains(old_row),
        "the 3.0 `RUST_LOG` row must be reported: {findings:?}"
    );
}

#[test]
fn allowlist_entries_require_reasons() {
    let reasonless: Allowlist =
        toml::from_str("[[exceptions]]\nkind = \"docs_to_source\"\ntoken = \"example\"\n").unwrap();
    assert!(validate_allowlist(&reasonless).is_err());
    validate_allowlist(&load_allowlist()).unwrap();
}

#[derive(serde::Deserialize)]
struct RootCargoToml {
    workspace: RootWorkspaceSection,
}

#[derive(serde::Deserialize)]
struct RootWorkspaceSection {
    package: RootWorkspacePackage,
    dependencies: RootWorkspaceDependencies,
}

#[derive(serde::Deserialize)]
struct RootWorkspacePackage {
    version: String,
}

#[derive(serde::Deserialize)]
struct RootWorkspaceDependencies {
    #[serde(rename = "devflow-core")]
    devflow_core: DevflowCoreDependency,
}

#[derive(serde::Deserialize)]
struct DevflowCoreDependency {
    version: String,
}

/// `devflow-core`'s pinned `version` in `[workspace.dependencies]` must equal
/// `[workspace.package].version` (a path dependency's `version` field does not
/// auto-inherit from the workspace, unlike ordinary `.workspace = true`
/// fields). This drifted twice by hand before the pin was consolidated into
/// a single root-Cargo.toml location — this test is the guard against a
/// third occurrence.
#[test]
fn devflow_core_dependency_pin_matches_workspace_version() {
    let contents = std::fs::read_to_string(workspace_root().join("Cargo.toml"))
        .expect("root Cargo.toml must be readable");
    let parsed: RootCargoToml = toml::from_str(&contents).expect("root Cargo.toml must parse");
    assert_eq!(
        parsed.workspace.dependencies.devflow_core.version, parsed.workspace.package.version,
        "workspace.dependencies.devflow-core's pinned version must match workspace.package.version"
    );
}

/// The `State` field 50-16 removed (R-9), assembled from pieces so this file
/// never holds the name contiguously and the scan below cannot flag itself.
const REMOVED_STATE_FIELD: &str = concat!("monitor", "_pid");

/// Lines that survive comment stripping, numbered from 1: a line whose trimmed
/// start is `//` (doc comments included) is dropped.
pub(crate) fn uncommented_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .map(|(index, line)| (index + 1, line))
}

fn is_identifier_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// True when `line`'s trimmed start is `pub ` plus `field`, followed by a
/// non-identifier character (or nothing): the declaration, not a longer name.
fn declares_pub_field(line: &str, field: &str) -> bool {
    line.trim_start()
        .strip_prefix("pub ")
        .and_then(|rest| rest.strip_prefix(field))
        .is_some_and(|after| {
            after
                .chars()
                .next()
                .is_none_or(|ch| !is_identifier_char(ch))
        })
}

/// True when `line` holds `field` wrapped in double quotes — a JSON or event
/// key — whether the closing quote is bare (`"k"`, raw strings, `json!`) or
/// escaped inside an ordinary string literal (`"{\"k\": 1}"`).
fn holds_quoted_key(line: &str, field: &str) -> bool {
    let opened = ["\"", field].concat();
    line.match_indices(&opened).any(|(start, _)| {
        let after = &line[start + opened.len()..];
        after.starts_with('"') || after.starts_with("\\\"")
    })
}

/// Every place the removed field survives (T-50-43): (a) its `pub`
/// declaration on an uncommented line of state.rs, (b) its quoted key on an
/// uncommented line of any Rust file, (c) any mention in a snapshot file.
fn removed_field_findings(
    state_source: &str,
    rust_files: &[(PathBuf, String)],
    snapshots: &[(PathBuf, String)],
) -> Vec<String> {
    let field = REMOVED_STATE_FIELD;
    let mut findings = Vec::new();
    for (number, line) in uncommented_lines(state_source) {
        if declares_pub_field(line, field) {
            findings.push(format!("state.rs:{number}: declaration: {}", line.trim()));
        }
    }
    for (path, text) in rust_files {
        for (number, line) in uncommented_lines(text) {
            if holds_quoted_key(line, field) {
                findings.push(format!(
                    "{}:{number}: quoted key: {}",
                    path.display(),
                    line.trim()
                ));
            }
        }
    }
    for (path, text) in snapshots {
        if text.contains(field) {
            findings.push(format!("{}: snapshot mention", path.display()));
        }
    }
    findings
}

fn read_labelled(paths: Vec<PathBuf>) -> Vec<(PathBuf, String)> {
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            (path, text)
        })
        .collect()
}

/// T-50-43: the socket is the only liveness source once `State`'s monitor
/// pid field is gone (R-9, 50-16). The compiler proves no Rust code reads or
/// writes the field; this scan covers what it cannot see — the declaration
/// itself, a JSON or event key of that name in either crate, and a mention in
/// the CLI's help snapshot. Planted controls prove each check decides.
#[test]
fn no_monitor_pid_field_json_key_or_help_mention_remains() {
    let field = REMOVED_STATE_FIELD;
    let none: &[(PathBuf, String)] = &[];
    let planted = |text: String| vec![(PathBuf::from("planted.rs"), text)];

    // (a) declaration: flagged; a longer name and a commented one are not.
    let declared = ["    pub ", field, ": Option<u32>,"].concat();
    assert_eq!(removed_field_findings(&declared, none, none).len(), 1);
    let longer = ["    pub ", field, "_launch: Option<u32>,"].concat();
    assert!(removed_field_findings(&longer, none, none).is_empty());
    let commented = ["    // pub ", field, ": Option<u32>,"].concat();
    let doc_commented = ["    /// pub ", field, ": Option<u32>,"].concat();
    assert!(removed_field_findings(&commented, none, none).is_empty());
    assert!(removed_field_findings(&doc_commented, none, none).is_empty());

    // (b) quoted key: flagged on a code line, bare or escaped.
    let raw_key = ["    let json = r#\"{\"", field, "\": 4242}\"#;"].concat();
    assert_eq!(removed_field_findings("", &planted(raw_key), none).len(), 1);
    let escaped_key = ["    let json = \"{\\\"", field, "\\\": 4242}\";"].concat();
    assert_eq!(
        removed_field_findings("", &planted(escaped_key), none).len(),
        1
    );
    // ...and not on a comment line, as a local, in a helper's name, or as a
    // prefix of a longer quoted string.
    for clean in [
        ["    // json.contains(\"", field, "\")"].concat(),
        ["    let ", field, " = 4242;"].concat(),
        ["    fn wait_for_", field, "_exit() {}"].concat(),
        ["    let message = \"", field, " must not appear\";"].concat(),
    ] {
        assert!(
            removed_field_findings("", &planted(clean.clone()), none).is_empty(),
            "planted clean line was flagged: {clean}"
        );
    }

    // (c) snapshot mention: flagged.
    let snapshot = vec![(
        PathBuf::from("planted-help.txt"),
        ["      --", field, "  <PID>\n"].concat(),
    )];
    assert_eq!(removed_field_findings("", none, &snapshot).len(), 1);

    // The real scan: state.rs, every Rust file under crates/, every snapshot.
    let root = workspace_root();
    let state_source = std::fs::read_to_string(root.join("crates/devflow-core/src/state.rs"))
        .expect("state.rs must be readable");
    let rust_files = read_labelled(rust_file_paths());
    assert!(!rust_files.is_empty(), "the walker must find Rust sources");
    let snapshot_dir = root.join("crates/devflow-cli/tests/snapshots");
    let mut snapshot_paths: Vec<PathBuf> = std::fs::read_dir(&snapshot_dir)
        .unwrap_or_else(|error| panic!("{} must exist: {error}", snapshot_dir.display()))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    snapshot_paths.sort();
    assert!(
        !snapshot_paths.is_empty(),
        "{} must hold at least one snapshot",
        snapshot_dir.display()
    );
    let snapshots = read_labelled(snapshot_paths);

    let findings = removed_field_findings(&state_source, &rust_files, &snapshots);
    assert!(
        findings.is_empty(),
        "the removed State field survives (T-50-43):\n{}",
        findings.join("\n")
    );
}

/// `text` with every `<!--` … `-->` span removed (an unterminated one runs to
/// the end of the text), so a fragment hidden in an HTML comment never counts
/// as documented.
fn strip_html_comments(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        kept.push_str(&rest[..open]);
        let after_open = &rest[open + "<!--".len()..];
        match after_open.find("-->") {
            Some(close) => rest = &after_open[close + "-->".len()..],
            None => return kept,
        }
    }
    kept.push_str(rest);
    kept
}

/// The `fragments` that `text` does not contain, in the order given.
fn missing_fragments<'a>(text: &str, fragments: &[&'a str]) -> Vec<&'a str> {
    fragments
        .iter()
        .copied()
        .filter(|fragment| !text.contains(fragment))
        .collect()
}

/// Fragments OPERATIONS.md must hold, compared as written (50-17; D-07, D-09): the
/// runner lock, the answers `status` gives that the other verbs act on, the verbs
/// they name, and the cache directory's override.
const RUN_LIVENESS_FRAGMENTS: &[&str] = &[
    "runner lock",
    "`live (stopping)`",
    "`crashed`",
    "`stopped`",
    "`finished`",
    "devflow stop --phase N",
    "devflow resume --phase N",
    "devflow discard --phase N",
    "DEVFLOW_CACHE_DIR",
];

/// Fragments OPERATIONS.md must hold, compared lowercased the way
/// `source_devflow_env_vars_and_subcommands_are_documented` compares (RV-06).
const INTERNAL_SUBCOMMAND_FRAGMENTS: &[&str] = &["devflow runner"];

/// 50-17 (R6-G4; D-07, D-09): OPERATIONS.md documents run liveness as the runner
/// lock answers it (the answers and the verbs they name), the cache directory's
/// override, and the internal runner verb (D-02), outside HTML comments.
#[test]
fn operations_md_documents_run_liveness_and_the_stop_arms() {
    let every: String = RUN_LIVENESS_FRAGMENTS.join("\n");
    let all_but_crashed = every.replace("`crashed`", "");
    assert_eq!(
        missing_fragments(&all_but_crashed, RUN_LIVENESS_FRAGMENTS),
        vec!["`crashed`"],
        "planted control: a text missing only `crashed` must report exactly it"
    );
    let lock_only_in_a_comment = every.replace("runner lock", "<!-- runner lock -->");
    assert!(
        missing_fragments(&lock_only_in_a_comment, RUN_LIVENESS_FRAGMENTS).is_empty(),
        "planted control: before stripping, the commented runner lock still counts"
    );
    assert_eq!(
        missing_fragments(
            &strip_html_comments(&lock_only_in_a_comment),
            RUN_LIVENESS_FRAGMENTS
        ),
        vec!["runner lock"],
        "planted control: a runner lock only inside an HTML comment must be missing after \
         stripping"
    );
    assert_eq!(
        strip_html_comments("kept <!-- dropped"),
        "kept ",
        "planted control: an unterminated comment runs to the end of the text"
    );
    assert!(
        missing_fragments(&every, RUN_LIVENESS_FRAGMENTS).is_empty(),
        "planted control: a text holding every fragment reports none"
    );
    assert_eq!(
        missing_fragments(
            "`devflow monitor` and `devflow advance` are internal",
            INTERNAL_SUBCOMMAND_FRAGMENTS
        ),
        vec!["devflow runner"],
        "planted control: a text naming only the removed verbs misses the runner verb"
    );

    let path = workspace_root().join("OPERATIONS.md");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    let text = strip_html_comments(&text);
    let mut missing = missing_fragments(&text, RUN_LIVENESS_FRAGMENTS);
    missing.extend(missing_fragments(
        &text.to_ascii_lowercase(),
        INTERNAL_SUBCOMMAND_FRAGMENTS,
    ));
    assert!(
        missing.is_empty(),
        "{} does not document run liveness and the stop arms; missing outside HTML comments:\n{}",
        path.display(),
        missing.join("\n")
    );
}

/// For each `(prefix, fragment)`, a finding when no line of `text` starts with
/// `prefix`, or when the FIRST line that does lacks `fragment`. Only that first
/// line is read, so a fragment moved into another row does not count.
fn row_findings(text: &str, rows: &[(&str, &str)]) -> Vec<String> {
    rows.iter()
        .filter_map(|&(prefix, fragment)| {
            match text.lines().find(|line| line.starts_with(prefix)) {
                None => Some(format!("no row starts with {prefix:?}")),
                Some(row) if !row.contains(fragment) => {
                    Some(format!("the row starting {prefix:?} lacks {fragment:?}"))
                }
                Some(_) => None,
            }
        })
        .collect()
}

/// OPERATIONS.md rows that must name the fallback (51-11): the flag and the
/// `devflow.toml` key on `start`, and the flag on `resume`.
const FALLBACK_ROW_FRAGMENTS: &[(&str, &str)] = &[
    ("| `devflow start", "--fallback-agent"),
    ("| `devflow start", "fallback_agent"),
    ("| `devflow resume", "--fallback-agent"),
];

/// The failover events and keys an operator reads in `events.jsonl`, which
/// OPERATIONS.md must name (51-11). Only events this phase emits: none whose
/// producer was dropped from it.
const FAILOVER_EVENT_FRAGMENTS: &[&str] = &[
    "agent_handoff",
    "agent_handoff_refused",
    "agent_handoff_relaunch_failed",
    "rate_limited",
    "tree_dirty",
    "commit_count",
];

/// The other operator docs and the fallback fragment each must hold (51-11).
const FALLBACK_GUIDE_FRAGMENTS: &[(&str, &str)] = &[
    ("README.md", "--fallback-agent"),
    ("docs/guides/unattended-mode.md", "--fallback-agent"),
    ("docs/guides/configuration.md", "fallback_agent"),
];

/// 51-11 (D-01, D-02, D-03, D-04, D-07, D-10, R-3): the operator docs document
/// the rate-limit fallback. Outside HTML comments, OPERATIONS.md's `devflow
/// start` row names `--fallback-agent` and the `fallback_agent` key, its
/// `devflow resume` row names `--fallback-agent`, and the text names the failover
/// events and their keys; README.md and the unattended-mode guide name the flag, and the
/// configuration guide names the key.
#[test]
fn operations_md_documents_the_fallback_agent_and_its_events() {
    // Planted controls, through the same helpers as the real checks.
    let planted_table = "| `devflow start --phase N` | Begin |\n\
                         | `devflow resume --phase N [--fallback-agent <agent>]` | Resume |\n\
                         | `devflow start --fallback-agent x` fallback_agent | a later row |\n";
    assert_eq!(
        row_findings(
            planted_table,
            &[
                ("| `devflow start", "--fallback-agent"),
                ("| `devflow resume", "--fallback-agent"),
            ],
        ),
        vec!["the row starting \"| `devflow start\" lacks \"--fallback-agent\"".to_string()],
        "planted control: a start row lacking the flag is reported, and only it, even when \
         a later row carries the flag"
    );
    assert_eq!(
        row_findings(planted_table, &[("| `devflow status", "fallback")]),
        vec!["no row starts with \"| `devflow status\"".to_string()],
        "planted control: a missing row is reported"
    );
    let every_event = FAILOVER_EVENT_FRAGMENTS.join("\n");
    assert_eq!(
        missing_fragments(
            &every_event.replace("tree_dirty", ""),
            FAILOVER_EVENT_FRAGMENTS
        ),
        vec!["tree_dirty"],
        "planted control: a text missing only tree_dirty must report exactly tree_dirty"
    );
    let flag_only_in_a_comment = "| `devflow resume --phase N <!-- --fallback-agent -->` |";
    assert!(
        row_findings(
            flag_only_in_a_comment,
            &[("| `devflow resume", "--fallback-agent")]
        )
        .is_empty(),
        "planted control: before stripping, the commented flag still counts"
    );
    assert_eq!(
        row_findings(
            &strip_html_comments(flag_only_in_a_comment),
            &[("| `devflow resume", "--fallback-agent")],
        ),
        vec!["the row starting \"| `devflow resume\" lacks \"--fallback-agent\"".to_string()],
        "planted control: a flag only inside an HTML comment must be missing after stripping"
    );

    let operations = read_doc("OPERATIONS.md");
    let mut findings = row_findings(&operations, FALLBACK_ROW_FRAGMENTS);
    findings.extend(
        missing_fragments(&operations, FAILOVER_EVENT_FRAGMENTS)
            .into_iter()
            .map(|fragment| format!("OPERATIONS.md does not name {fragment:?}")),
    );
    for &(relative, fragment) in FALLBACK_GUIDE_FRAGMENTS {
        if !read_doc(relative).contains(fragment) {
            findings.push(format!("{relative} does not name {fragment:?}"));
        }
    }
    assert!(
        findings.is_empty(),
        "the operator docs do not document the fallback agent; outside HTML comments:\n{}",
        findings.join("\n")
    );
}

/// The lines of `text` from the line equal to `heading` up to, not
/// including, the next line starting with `## `, or to the end. `None` when no
/// line equals `heading`.
fn markdown_section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let mut offset = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        match start {
            None if bare == heading => start = Some(offset),
            Some(begin) if bare.starts_with("## ") => return Some(&text[begin..offset]),
            _ => {}
        }
        offset += line.len();
    }
    start.map(|begin| &text[begin..])
}

/// True when `text`, with every whitespace run (line breaks included)
/// collapsed to one space and lowercased, describes a shell monitor or a
/// shell script — so a phrase wrapped across lines still counts.
fn mentions_shell_monitor(text: &str) -> bool {
    let collapsed = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    collapsed.contains("shell monitor") || collapsed.contains("shell script")
}

/// True when some line of `text`, lowercased, claims macOS support.
fn claims_macos_support(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.to_lowercase();
        line.contains("supports macos") || line.contains("macos is supported")
    })
}

/// What ARCHITECTURE.md's `## Monitor daemon` section gets wrong about how a stage
/// runs (50-17; D-02, D-07): too short to describe it, not naming the runner or its
/// in-process stages, or still naming the forked `advance` command or a `sh -c`
/// wrapper.
fn monitor_section_problems(section: &str) -> Vec<String> {
    const MIN_LINES: usize = 8;
    let mut problems = Vec::new();
    let lines = section.lines().count();
    if lines < MIN_LINES {
        problems.push(format!("spans {lines} lines, fewer than {MIN_LINES}"));
    }
    for required in ["in-process", "runner"] {
        if !section.contains(required) {
            problems.push(format!("does not name `{required}`"));
        }
    }
    for forbidden in ["devflow advance", "sh -c"] {
        if section.contains(forbidden) {
            problems.push(format!("still names `{forbidden}`"));
        }
    }
    problems
}

/// Every file under `dir`, recursively, skipping hidden entries and
/// `skip_dir`, in sorted order.
fn files_under(dir: &Path, skip_dir: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, skip_dir: &Path, files: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("failed to list {}: {error}", dir.display()));
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') || path == skip_dir {
                continue;
            }
            if path.is_dir() {
                visit(&path, skip_dir, files);
            } else {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    visit(dir, skip_dir, &mut files);
    files.sort();
    files
}

/// A doc's text through `workspace_root()`, HTML comments stripped; panics
/// naming the path when it cannot be read.
fn read_doc(relative: &str) -> String {
    let path = workspace_root().join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    strip_html_comments(&text)
}

/// 50-17 (R6-G4, T-50-44, T-50-66; D-02, D-07): the docs describe the runner as
/// built and claim nothing unestablished. OPERATIONS.md carries the macOS caveat
/// and D-20's install rule; no operator doc claims macOS support; ARCHITECTURE.md's
/// `## Monitor daemon` section describes the runner and its in-process stages, not a
/// forked `advance` command; the unattended-mode guide gives the capture shape, not
/// a shell monitor, as the reason for its refusals.
#[test]
fn docs_describe_the_runner_not_the_shell_monitor() {
    // Planted controls, through the same helpers as the real checks.
    let two_sections = "# Title\n## First\none\ntwo\n## Second\nthree\n";
    assert_eq!(
        markdown_section(two_sections, "## First"),
        Some("## First\none\ntwo\n")
    );
    assert_eq!(markdown_section(two_sections, "## Absent"), None);
    let planted_section = [
        "## Monitor daemon",
        "",
        "The runner runs each stage and advances in-process.",
        "",
        "Then it runs `devflow advance <project> --phase N`.",
        "",
        "It owns the agent.",
        "",
        "It answers ping and shutdown.",
    ]
    .join("\n");
    assert_eq!(
        monitor_section_problems(&planted_section),
        vec!["still names `devflow advance`".to_string()],
        "planted control: a section naming the forked advance must fail"
    );
    let socket_section = planted_section
        .replace(
            "The runner runs each stage",
            "The supervisor publishes a socket",
        )
        .replace(
            "Then it runs `devflow advance <project> --phase N`.",
            "It answers.",
        );
    assert_eq!(
        monitor_section_problems(&socket_section),
        vec!["does not name `runner`".to_string()],
        "planted control: a section describing the socket supervisor, not the runner, must fail"
    );
    assert!(mentions_shell_monitor("a detached shell\n  monitor"));
    assert!(!mentions_shell_monitor("the capture shape"));
    assert!(claims_macos_support("DevFlow supports macOS."));
    assert!(!claims_macos_support(
        "Socket supervision is unverified on macOS"
    ));

    let operations = read_doc("OPERATIONS.md");
    for claim in ["unverified on macOS", "only while no 2.x run is"] {
        assert!(
            operations.contains(claim),
            "OPERATIONS.md does not state `{claim}`"
        );
    }

    let root = workspace_root();
    let mut operator_docs = vec![(root.join("OPERATIONS.md"), operations.clone())];
    for path in files_under(&root.join("docs"), &root.join("docs/site")) {
        // A binary asset cannot describe the monitor.
        if let Ok(text) = std::fs::read_to_string(&path) {
            operator_docs.push((path, strip_html_comments(&text)));
        }
    }
    assert!(
        operator_docs.len() > 1,
        "the docs/ walk must find files to scan"
    );
    for (path, text) in &operator_docs {
        assert!(
            !claims_macos_support(text),
            "{} claims macOS support, which no macOS host or CI has verified",
            path.display()
        );
    }

    let architecture = read_doc("ARCHITECTURE.md");
    let section = markdown_section(&architecture, "## Monitor daemon")
        .unwrap_or_else(|| panic!("ARCHITECTURE.md has no `## Monitor daemon` section"));
    let problems = monitor_section_problems(section);
    assert!(
        problems.is_empty(),
        "ARCHITECTURE.md's `## Monitor daemon` section does not describe the runner:\n{}",
        problems.join("\n")
    );

    let unattended = read_doc("docs/guides/unattended-mode.md");
    assert!(
        unattended.contains("capture shape"),
        "docs/guides/unattended-mode.md does not name the capture shape"
    );
    assert!(
        !mentions_shell_monitor(&unattended),
        "docs/guides/unattended-mode.md still describes a shell monitor or shell script"
    );
}

/// The helper removed with the rebase handoff (D-14), assembled from pieces
/// so this file's code never holds it contiguously.
const REMOVED_HELPER: &str = concat!("rebase", "_in");

/// The removed verb's long spelling, assembled the same way.
const REMOVED_VERB: &str = concat!("sequent", "agent");

/// Both spellings criterion 4 names for the removed verb.
const REMOVED_VERB_SPELLINGS: [&str; 2] = [REMOVED_VERB, "n"];

/// The `#[command(...)]` keys whose value is a name the subcommand answers to.
const COMMAND_NAME_KEYS: &[&str] = &[
    "name",
    "alias",
    "visible_alias",
    "aliases",
    "visible_aliases",
];

/// The literal starting at `chars[start]`, as `(opening delimiter length, end
/// index exclusive, closing delimiter length)`: a `"…"` string (with `\`
/// escapes), an `r"…"` / `r#"…"#` raw string, or a char literal such as
/// `'"'` or `'\''`. A lifetime or label (`'a`) is not a literal.
fn literal_at(chars: &[char], start: usize) -> Option<(usize, usize, usize)> {
    let at = |index: usize| chars.get(index).copied();
    match chars[start] {
        '"' => {
            let mut index = start + 1;
            while index < chars.len() {
                match chars[index] {
                    '\\' => index += 2,
                    '"' => return Some((1, index + 1, 1)),
                    _ => index += 1,
                }
            }
            Some((1, chars.len(), 0))
        }
        'r' => {
            let starts_token = |index: usize| index == 0 || !is_identifier_char(chars[index - 1]);
            let byte_prefixed = start > 0 && chars[start - 1] == 'b' && starts_token(start - 1);
            if !starts_token(start) && !byte_prefixed {
                return None;
            }
            let hashes = chars[start + 1..]
                .iter()
                .take_while(|&&ch| ch == '#')
                .count();
            if at(start + 1 + hashes) != Some('"') {
                return None;
            }
            let open = 2 + hashes;
            let mut index = start + open;
            while index < chars.len() {
                if chars[index] == '"'
                    && chars[index + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|&&ch| ch == '#')
                        .count()
                        == hashes
                {
                    return Some((open, index + 1 + hashes, 1 + hashes));
                }
                index += 1;
            }
            Some((open, chars.len(), 0))
        }
        '\'' => match at(start + 1) {
            Some('\\') => {
                let close = chars[start + 3..]
                    .iter()
                    .position(|&ch| ch == '\'')
                    .map(|offset| start + 3 + offset)?;
                Some((1, close + 1, 1))
            }
            Some(ch) if ch != '\'' && at(start + 2) == Some('\'') => Some((1, start + 3, 1)),
            _ => None,
        },
        _ => None,
    }
}

/// The end (exclusive) of the block comment opening at `chars[start]`.
/// Rust block comments nest; an unterminated one runs to the end.
fn block_comment_end(chars: &[char], start: usize) -> usize {
    let mut depth = 0_usize;
    let mut index = start;
    while index < chars.len() {
        match (chars[index], chars.get(index + 1)) {
            ('/', Some('*')) => {
                depth += 1;
                index += 2;
            }
            ('*', Some('/')) => {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    return index;
                }
            }
            _ => index += 1,
        }
    }
    chars.len()
}

/// One pass over Rust source that recognises comments and literals. Comments
/// are dropped when `drop_comments` (a block comment leaves a space and its
/// newlines); literal contents are blanked when `blank_literals`, each char
/// replaced by spaces of the same byte length so offsets still line up with
/// the input. Newlines always survive.
fn rewrite_rust(text: &str, drop_comments: bool, blank_literals: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let next = chars.get(index + 1).copied();
        if chars[index] == '/' && next == Some('/') {
            let end = chars[index..]
                .iter()
                .position(|&ch| ch == '\n')
                .map_or(chars.len(), |offset| index + offset);
            if !drop_comments {
                out.extend(&chars[index..end]);
            }
            index = end;
        } else if chars[index] == '/' && next == Some('*') {
            let end = block_comment_end(&chars, index);
            if drop_comments {
                out.push(' ');
                out.extend(chars[index..end].iter().filter(|&&ch| ch == '\n'));
            } else {
                out.extend(&chars[index..end]);
            }
            index = end;
        } else if let Some((open, end, close)) = literal_at(&chars, index) {
            out.extend(&chars[index..index + open]);
            for &ch in &chars[index + open..end - close] {
                if !blank_literals || ch == '\n' {
                    out.push(ch);
                } else {
                    out.extend(std::iter::repeat_n(' ', ch.len_utf8()));
                }
            }
            out.extend(&chars[end - close..end]);
            index = end;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

/// `text` with every `//` line comment (doc comments included) and every
/// `/* … */` block comment removed. String and char literals are kept whole,
/// so a `//` inside one is not a comment. Newlines survive, so line numbers
/// still match the input.
fn strip_rust_comments(text: &str) -> String {
    rewrite_rust(text, true, false)
}

/// `text` with the contents of every string and char literal blanked, so a
/// quoted spelling never counts as code. Byte offsets match the input, so a
/// position found here slices the same span of `text`.
fn strip_string_literal_contents(text: &str) -> String {
    rewrite_rust(text, false, true)
}

/// Comment-stripped `text` and its literal-blanked twin, byte-aligned.
fn code_and_mask(text: &str) -> (String, String) {
    let code = strip_rust_comments(text);
    let mask = strip_string_literal_contents(&code);
    (code, mask)
}

/// The 1-based line holding byte `index` of `text`.
fn line_at(text: &str, index: usize) -> usize {
    text[..index].matches('\n').count() + 1
}

/// The index of the delimiter matching the opener at `bytes[open]`, counting
/// every `(`, `[` and `{` pair. Run over literal-blanked text, so a delimiter
/// inside a literal is never counted.
fn matching_close(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, &byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The `[start, end)` ranges of `mask[start..end]` split at `separator`
/// bytes that sit outside any `()`, `[]` or `{}` nesting.
fn split_top_level(mask: &str, start: usize, end: usize, separator: u8) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut depth = 0_usize;
    let mut piece = start;
    for (index, &byte) in mask.as_bytes()[start..end].iter().enumerate() {
        let index = start + index;
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            byte if byte == separator && depth == 0 => {
                ranges.push((piece, index));
                piece = index + 1;
            }
            _ => {}
        }
    }
    ranges.push((piece, end));
    ranges
}

/// The outer attributes (`#[…]`, as written in `mask`) directly before the
/// item whose keyword starts at `item_start`, after any visibility.
fn outer_attributes_before(mask: &str, item_start: usize) -> Vec<&str> {
    let mut rest = mask[..item_start].trim_end();
    if rest.ends_with(')') {
        let bytes = rest.as_bytes();
        let open = (0..bytes.len()).rev().find(|&index| {
            bytes[index] == b'(' && matching_close(bytes, index) == Some(bytes.len() - 1)
        });
        if let Some(open) = open
            && rest[..open].trim_end().ends_with("pub")
        {
            rest = rest[..open].trim_end();
        }
    }
    if let Some(before) = rest.strip_suffix("pub")
        && before
            .chars()
            .next_back()
            .is_none_or(|ch| !is_identifier_char(ch))
    {
        rest = before.trim_end();
    }
    let mut attributes = Vec::new();
    while rest.ends_with(']') {
        let bytes = rest.as_bytes();
        let Some(open) = (0..bytes.len()).rev().find(|&index| {
            bytes[index] == b'[' && matching_close(bytes, index) == Some(bytes.len() - 1)
        }) else {
            break;
        };
        let before = rest[..open].trim_end();
        let Some(hash) = before.strip_suffix('#') else {
            break;
        };
        attributes.push(&rest[hash.len()..]);
        rest = hash.trim_end();
    }
    attributes
}

/// True when `attribute` (`#[…]`) is a `derive(…)` list naming `Subcommand`,
/// bare or path-qualified.
fn derives_subcommand(attribute: &str) -> bool {
    let body = attribute
        .trim_start_matches('#')
        .trim_start()
        .trim_start_matches('[')
        .trim_start();
    body.strip_prefix("derive")
        .map(str::trim_start)
        .and_then(|rest| rest.strip_prefix('('))
        .is_some_and(|list| {
            list.trim_end_matches(']')
                .trim_end()
                .trim_end_matches(')')
                .split(',')
                .any(|item| item.trim().rsplit("::").next() == Some("Subcommand"))
        })
}

/// The variants directly inside the enum body opening at `mask[open]`, as
/// `(name as written, line)`. Attributes, fields and discriminants nest
/// deeper and are skipped.
fn enum_body_variants(mask: &str, open: usize) -> Vec<(String, usize)> {
    let bytes = mask.as_bytes();
    let mut variants = Vec::new();
    let mut depth = 0_usize;
    let mut expect_variant = true;
    let mut index = open + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            b',' if depth == 0 => expect_variant = true,
            byte if depth == 0
                && expect_variant
                && (byte.is_ascii_alphabetic() || byte == b'_') =>
            {
                let end = mask[index..]
                    .find(|ch: char| !is_identifier_char(ch))
                    .map_or(mask.len(), |offset| index + offset);
                variants.push((mask[index..end].to_owned(), line_at(mask, index)));
                expect_variant = false;
                index = end;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    variants
}

/// Every enum in `mask` (comment-stripped, literal-blanked) whose outer
/// attributes derive `Subcommand`, as `(name, variants)`.
fn subcommand_enums(mask: &str) -> Vec<(String, Vec<(String, usize)>)> {
    let mut enums = Vec::new();
    for (start, _) in mask.match_indices("enum") {
        let before = mask[..start].chars().next_back();
        let rest = &mask[start + "enum".len()..];
        if before.is_some_and(is_identifier_char) || !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let name_start = start + "enum".len() + (rest.len() - rest.trim_start().len());
        let name: String = mask[name_start..]
            .chars()
            .take_while(|&ch| is_identifier_char(ch))
            .collect();
        let Some(open) = mask[name_start..]
            .find('{')
            .map(|offset| name_start + offset)
        else {
            continue;
        };
        if name.is_empty()
            || mask[name_start + name.len()..open].contains(';')
            || !outer_attributes_before(mask, start)
                .into_iter()
                .any(derives_subcommand)
        {
            continue;
        }
        enums.push((name, enum_body_variants(mask, open)));
    }
    enums
}

/// The lowercased name of every enum in `source` that derives `Subcommand`.
fn subcommand_enum_names(source: &str) -> Vec<String> {
    let (_, mask) = code_and_mask(source);
    subcommand_enums(&mask)
        .into_iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect()
}

/// Every identifier-boundary use of the removed helper (definition or call)
/// in comment-stripped, literal-blanked code.
fn rebase_in_findings(files: &[(PathBuf, String)]) -> Vec<String> {
    let token = REMOVED_HELPER;
    let mut findings = Vec::new();
    for (path, text) in files {
        let (_, mask) = code_and_mask(text);
        for (index, _) in mask.match_indices(token) {
            let before = mask[..index].chars().next_back();
            let after = mask[index + token.len()..].chars().next();
            if before.is_none_or(|ch| !is_identifier_char(ch))
                && after.is_none_or(|ch| !is_identifier_char(ch))
            {
                findings.push(format!(
                    "{}:{}: `{token}` in code",
                    path.display(),
                    line_at(&mask, index)
                ));
            }
        }
    }
    findings
}

/// Every `Subcommand` enum variant whose lowercased name is a removed spelling.
fn removed_verb_findings(cli_files: &[(PathBuf, String)]) -> Vec<String> {
    let mut findings = Vec::new();
    for (path, text) in cli_files {
        let (_, mask) = code_and_mask(text);
        for (enum_name, variants) in subcommand_enums(&mask) {
            for (variant, line) in variants {
                let lowered = variant.to_ascii_lowercase();
                if REMOVED_VERB_SPELLINGS.contains(&lowered.as_str()) {
                    findings.push(format!(
                        "{}:{line}: subcommand variant `{enum_name}::{variant}`",
                        path.display()
                    ));
                }
            }
        }
    }
    findings
}

/// The byte index just past `#[command(` when one opens at `mask[start]`,
/// whitespace tolerated between the tokens.
fn command_attribute_body_start(mask: &str, start: usize) -> Option<usize> {
    let after_hash = mask[start..].strip_prefix('#')?.trim_start();
    let after_bracket = after_hash.strip_prefix('[')?.trim_start();
    let after_name = after_bracket.strip_prefix("command")?;
    if after_name.starts_with(is_identifier_char) {
        return None;
    }
    let after_paren = after_name.trim_start().strip_prefix('(')?;
    Some(mask.len() - after_paren.len())
}

/// Every `#[command(...)]` attribute whose `name` or alias value equals a
/// removed spelling: a string value, or one element of a bracketed list,
/// compared whole after decoding Rust string escapes. The body may span
/// lines; the finding names the line the attribute opens on. `#[arg(...)]`
/// is not a command name and is not read.
fn removed_verb_attr_findings(cli_files: &[(PathBuf, String)]) -> Vec<String> {
    let mut findings = Vec::new();
    for (path, text) in cli_files {
        let (code, mask) = code_and_mask(text);
        for (start, _) in mask.match_indices('#') {
            let Some(body_start) = command_attribute_body_start(&mask, start) else {
                continue;
            };
            let Some(body_end) = matching_close(mask.as_bytes(), body_start - 1) else {
                continue;
            };
            for (pair_start, pair_end) in split_top_level(&mask, body_start, body_end, b',') {
                let Some(equals) = mask[pair_start..pair_end]
                    .find('=')
                    .map(|at| pair_start + at)
                else {
                    continue;
                };
                let key = mask[pair_start..equals].trim();
                if !COMMAND_NAME_KEYS.contains(&key) {
                    continue;
                }
                let value_mask = &mask[equals + 1..pair_end];
                let value_start = equals + 1 + (value_mask.len() - value_mask.trim_start().len());
                let value_end = equals + 1 + value_mask.trim_end().len();
                let elements = if mask[value_start..value_end].starts_with('[')
                    && mask[value_start..value_end].ends_with(']')
                {
                    split_top_level(&mask, value_start + 1, value_end - 1, b',')
                } else {
                    vec![(value_start, value_end)]
                };
                for (element_start, element_end) in elements {
                    let Ok(literal) =
                        syn::parse_str::<syn::LitStr>(code[element_start..element_end].trim())
                    else {
                        continue;
                    };
                    let value = literal.value();
                    if REMOVED_VERB_SPELLINGS.contains(&value.as_str()) {
                        findings.push(format!(
                            "{}:{}: `#[command({key} = …)]` names removed verb `{value}`",
                            path.display(),
                            line_at(&mask, start)
                        ));
                    }
                }
            }
        }
    }
    findings
}

/// All three checks: the helper over every crate source, the verb over the
/// CLI sources.
fn removed_handoff_findings(
    files: &[(PathBuf, String)],
    cli_files: &[(PathBuf, String)],
) -> Vec<String> {
    let mut findings = rebase_in_findings(files);
    findings.extend(removed_verb_findings(cli_files));
    findings.extend(removed_verb_attr_findings(cli_files));
    findings
}

#[test]
fn removed_verb_guard_compares_decoded_rust_literals() {
    for (source, expected) in [
        (r##"#[command(alias = "\x6e")]"##, true),
        (r##"#[command(alias = "\u{006e}")]"##, true),
        ("#[command(alias = \"\\\n    n\")]", true),
        (r##"#[command(alias = r#"n"#)]"##, true),
        (r##"#[command(alias = r#"\x6e"#)]"##, false),
        (r##"#[command(alias = "\\x6e")]"##, false),
        (r##"#[command(alias = "\x6ex")]"##, false),
    ] {
        let files = [(PathBuf::from("planted.rs"), source.to_owned())];
        let findings = removed_verb_attr_findings(&files);
        let expected =
            expected.then_some("planted.rs:1: `#[command(alias = …)]` names removed verb `n`");
        assert_eq!(findings.as_slice(), expected.as_slice(), "{source}");
    }
}

/// Criterion 4 (D-14): the rebase handoff removed from issue #180 stays dead.
///
/// History: the removed verb was `Command::Sequentagent` (dbab01a), and the
/// helper was `GitFlow::rebase_in` (0833a6c). No `n` verb ever existed under
/// that spelling (`git log -G` finds none), but criterion 4 names it, so both
/// readings are covered.
///
/// The scan reads declarations, not free text: a variant of any enum that
/// derives `Subcommand`, and the `name` and alias keys of any
/// `#[command(...)]` attribute, compared whole against each spelling. Free
/// text would count the doc comments and messages that legitimately mention
/// the history, this one included. Comments are stripped before any count, so
/// this doc comment may name the tokens.
#[test]
fn the_removed_sequentagent_handoff_stays_dead() {
    let helper = REMOVED_HELPER;
    let verb = REMOVED_VERB;
    let capital_verb = format!("S{}", &verb[1..]);
    let command = "Command";
    let planted = |text: &str| vec![(PathBuf::from("planted.rs"), text.to_owned())];
    let findings = |text: &str| removed_handoff_findings(&planted(text), &planted(text));

    // Planted positives: exactly one finding each.
    for positive in [
        format!("fn {helper}(base: &str) {{}}"),
        format!("    git.{helper}(base)?;"),
        format!(
            "#[derive(Debug, Subcommand)]\nenum {command} {{ {capital_verb} {{ phase: u32 }}, Start }}"
        ),
        format!("#[derive(Debug, Subcommand)]\nenum {command} {{ N, Start }}"),
        format!(
            "#[derive(Subcommand)]\nenum {command} {{ #[command(name = \"{verb}\")] Handoff, Start }}"
        ),
        "#[command(alias = \"n\")]\nStart,".to_owned(),
        // Every other declaration route, both spellings.
        "#[command(alias=\"n\")]\nStart,".to_owned(),
        "#[command(visible_alias = \"n\")]\nStart,".to_owned(),
        "#[command(name = \"n\")]\nStart,".to_owned(),
        "#[command(aliases = [\"x\", \"n\"])]\nStart,".to_owned(),
        "#[command(aliases = [\"nn\", \"n\"])]\nStart,".to_owned(),
        format!("#[command(alias = \"{verb}\")]\nStart,"),
        format!("#[command(visible_aliases = [\"{verb}\"])]\nStart,"),
        // A second subcommand enum: the scan is not limited to `Command`.
        "#[derive(Debug, Subcommand)]\nenum GateCmd { List, N }".to_owned(),
        // A `//` inside a literal is not a comment, so the call after it counts.
        format!("let s = \"// x\"; git.{helper}(base)?;"),
    ] {
        let found = findings(&positive);
        assert_eq!(
            found.len(),
            1,
            "planted positive {positive:?} gave {found:?}"
        );
    }

    // Planted decoys: no finding.
    for decoy in [
        format!("/// {helper}"),
        format!("x(); // {helper}"),
        format!("/* {helper} */"),
        format!("assert!(!s.contains(\"{verb}\"));"),
        "let hint = \"git rebase origin/develop\";".to_owned(),
        "#[derive(Debug)]\nenum Axis { N, S }".to_owned(),
        "#[arg(short = 'n')]\nforce: bool,".to_owned(),
        "#[arg(name = \"n\")]\ncount: u32,".to_owned(),
        format!("let s = \"// {helper}\"; let t = s.len();"),
        format!("/* multi-line\n {helper}\n */\nfn kept() {{}}"),
        // Exact element equality: a value or element that merely contains a
        // spelling is not that spelling.
        format!(
            "#[derive(Debug, Subcommand)]\nenum {command} {{\n    #[command(name = \"__monitor\", hide = true)]\n    Monitor,\n    Start,\n}}"
        ),
        "#[command(alias = \"nx\")]\nStart,".to_owned(),
        "#[command(aliases = [\"nn\", \"x\"])]\nStart,".to_owned(),
        format!("#[command(name = \"{verb}-old\")]\nStart,"),
    ] {
        let found = findings(&decoy);
        assert!(found.is_empty(), "planted decoy {decoy:?} gave {found:?}");
    }

    // A variant and an attribute in one enum: two findings.
    let combined = format!(
        "#[derive(Subcommand)]\nenum {command} {{ N, #[command(name = \"{verb}\")] Handoff }}"
    );
    let found = findings(&combined);
    assert_eq!(found.len(), 2, "combined enum gave {found:?}");

    // Multi-line attributes (the real `#[command(` shape): one finding each,
    // reported at the line the attribute opens on.
    for multi_line in [
        "Start,\n#[command(\n    alias = \"n\",\n)]\nProbe,".to_owned(),
        format!("Start,\n#[command(\n    name = \"{verb}\",\n    about = \"x\"\n)]\nProbe,"),
    ] {
        let found = findings(&multi_line);
        assert_eq!(found.len(), 1, "multi-line {multi_line:?} gave {found:?}");
        assert!(
            found[0].starts_with("planted.rs:2:"),
            "multi-line {multi_line:?} reported the wrong line: {found:?}"
        );
    }

    // The stripper keeps a `//` inside a literal and drops a trailing comment.
    let url = strip_rust_comments("let u = \"https://example.invalid\";");
    assert!(url.contains("\"https://example.invalid\""), "{url:?}");
    let trailing = strip_rust_comments("let a = 1; // note");
    assert!(
        trailing.contains("let a = 1;") && !trailing.contains("note"),
        "{trailing:?}"
    );

    // The real tree: every crate source, and every subcommand enum in the CLI.
    let files = read_labelled(rust_file_paths());
    assert!(
        !files.is_empty(),
        "the walker must find Rust sources under crates/"
    );
    let cli_root = workspace_root().join("crates/devflow-cli/src");
    let cli_files: Vec<_> = files
        .iter()
        .filter(|(path, _)| path.starts_with(&cli_root))
        .cloned()
        .collect();
    assert!(
        !cli_files.is_empty(),
        "the walker must find Rust sources under crates/devflow-cli/src/"
    );
    let enum_names: Vec<String> = cli_files
        .iter()
        .flat_map(|(_, text)| subcommand_enum_names(text))
        .collect();
    for expected in ["command", "gatecmd"] {
        assert!(
            enum_names.iter().any(|name| name == expected),
            "the subcommand-enum finder missed `{expected}`: {enum_names:?}"
        );
    }
    let command_variants: usize = cli_files
        .iter()
        .flat_map(|(_, text)| subcommand_enums(&code_and_mask(text).1))
        .filter(|(name, _)| name == command)
        .map(|(_, variants)| variants.len())
        .sum();
    assert!(
        command_variants > 5,
        "only {command_variants} `Command` variants were read"
    );

    let found = removed_handoff_findings(&files, &cli_files);
    assert!(
        found.is_empty(),
        "the removed rebase handoff is back (D-14):\n{}",
        found.join("\n")
    );
}

/// The word the R-3 scan looks for, split so this file's own needle is not
/// an env-shaped literal the scan would report (R2-11).
const FALLBACK_WORD: &str = concat!("FALL", "BACK");

/// True when `text` is an environment-variable-shaped name: an ASCII
/// uppercase letter, then only ASCII uppercase letters, digits and `_`.
fn is_env_shaped(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|ch| ch.is_ascii_uppercase())
        && chars.all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
}

/// Every string literal in the comment-stripped `sources` whose whole content
/// is environment-variable-shaped and contains `FALLBACK`, as
/// `path:line: "NAME"` (R-3). Char literals are skipped.
fn fallback_env_name_findings(sources: &[(PathBuf, String)]) -> Vec<String> {
    let mut findings = Vec::new();
    for (path, text) in sources {
        let code: Vec<char> = strip_rust_comments(text).chars().collect();
        let mut line = 1;
        let mut index = 0;
        while index < code.len() {
            // A char literal is skipped whole, so a `'"'` never opens a string.
            let string_start = matches!(code[index], '"' | 'r');
            match literal_at(&code, index) {
                Some((open, end, close)) => {
                    let content: String = code[index + open..end - close].iter().collect();
                    if string_start && is_env_shaped(&content) && content.contains(FALLBACK_WORD) {
                        findings.push(format!("{}:{line}: \"{content}\"", path.display()));
                    }
                    line += code[index..end].iter().filter(|&&ch| ch == '\n').count();
                    index = end;
                }
                None => {
                    if code[index] == '\n' {
                        line += 1;
                    }
                    index += 1;
                }
            }
        }
    }
    findings
}

/// A planted `DEVFLOW_`-prefixed name containing FALLBACK, split inside the
/// word so this file never holds an env-shaped piece containing it (R2-11).
const PLANTED_PREFIXED_NAME: &str = concat!("DEVFLOW_X_FALL", "BACK_AGENT");

/// A planted unprefixed name containing FALLBACK, split the same way.
const PLANTED_UNPREFIXED_NAME: &str = concat!("X_FALL", "BACK_MODE");

/// R-3 (Phase 51): no environment variable selects the fallback agent. Over
/// the comment-stripped source of every `.rs` file under `crates/` (tests
/// included), no string literal is an environment-variable-shaped name (an
/// ASCII uppercase letter, then only uppercase letters, digits and `_`)
/// containing `FALLBACK`, whatever its prefix. Matching literals rather than
/// call sites reaches a name held in a `const` and passed by identifier, the
/// form most of this tree's environment reads use; `source_read_env_vars`
/// sees only `DEVFLOW_` names written at the call.
///
/// Limit: a name assembled at runtime (`format!`, `concat!`) is not seen;
/// this test's own planted names are built that way so the real-tree pass
/// cannot report them.
#[test]
fn no_environment_variable_selects_the_fallback_agent() {
    let planted = |text: String| vec![(PathBuf::from("planted.rs"), text)];

    // Planted controls: a prefixed name read by literal, and an unprefixed
    // name held in a `const` and read through it, are each reported once.
    let by_literal = format!("fn f() {{ let _ = std::env::var(\"{PLANTED_PREFIXED_NAME}\"); }}\n");
    assert_eq!(
        fallback_env_name_findings(&planted(by_literal)).len(),
        1,
        "a literal read of a FALLBACK name is reported"
    );
    let by_const = format!(
        "const E: &str = \"{PLANTED_UNPREFIXED_NAME}\";\nfn f() {{ let _ = std::env::var_os(E); }}\n"
    );
    let found = fallback_env_name_findings(&planted(by_const));
    assert_eq!(
        found.len(),
        1,
        "a const-held FALLBACK name is reported: {found:?}"
    );
    assert!(
        found[0].contains("planted.rs:1"),
        "a finding names the file and line: {found:?}"
    );

    // Decoys: the lowercase TOML key, `ship.rs`'s `FALLBACK` identifier, and
    // a quoted name inside a `//` comment are not reported.
    for decoy in [
        "fn f() { let key = \"fallback_agent\"; }\n".to_string(),
        "const FALLBACK: &str = \"- No changes recorded.\";\n".to_string(),
        format!("// let _ = std::env::var(\"{PLANTED_PREFIXED_NAME}\");\nfn f() {{}}\n"),
    ] {
        assert!(
            fallback_env_name_findings(&planted(decoy.clone())).is_empty(),
            "decoy reported: {decoy}"
        );
    }

    // R2-11 self-check: this file's own pieces are not findings, so the
    // real-tree assertion below cannot be failed by this test.
    let this_file = workspace_root().join("crates/devflow-core/src/doc_check.rs");
    let own = fallback_env_name_findings(&read_labelled(vec![this_file]));
    assert!(own.is_empty(), "doc_check.rs reports itself: {own:?}");

    let sources = read_labelled(rust_file_paths());
    assert!(
        sources.len() > 1,
        "the walker read {} Rust sources",
        sources.len()
    );
    let found = fallback_env_name_findings(&sources);
    assert!(
        found.is_empty(),
        "an environment-variable name containing FALLBACK exists (R-3):\n{}",
        found.join("\n")
    );
}

/// A call of the notify-strip helper, assembled from pieces so this file never
/// holds the call text contiguously and the scan below cannot report itself.
const STRIP_NOTIFY_CALL: &str = concat!("strip_notify", "_env(");

/// True when `line`'s first non-blank text opens a `mod tests {` block.
fn opens_test_module(line: &str) -> bool {
    line.trim_start().starts_with("mod tests {")
}

/// The name of the first `fn <name>` item declared on `line`, if any: `fn`
/// as a whole word, then an identifier followed by `(` or `<`.
fn declared_fn_name(line: &str) -> Option<&str> {
    line.match_indices("fn ").find_map(|(start, _)| {
        let word_start = line[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_identifier_char(ch));
        let rest = &line[start + 3..];
        let end = rest.find(|ch: char| !is_identifier_char(ch))?;
        let after = rest[end..].chars().next();
        (word_start && end > 0 && matches!(after, Some('(' | '<'))).then_some(&rest[..end])
    })
}

/// Every call of the notify-strip helper outside test code, as (enclosing fn,
/// `path:line`). Comments and string-literal contents are blanked first; the
/// definition is not a call, and nothing from a file's first `mod tests {`
/// line on is read. Each call is attributed to the nearest preceding
/// `fn <name>` line.
fn strip_notify_call_sites(files: &[(PathBuf, String)]) -> Vec<(String, String)> {
    let mut sites = Vec::new();
    for (path, text) in files {
        let code = rewrite_rust(text, true, true);
        let mut enclosing: Option<&str> = None;
        for (index, line) in code.lines().enumerate() {
            if opens_test_module(line) {
                break;
            }
            if let Some(name) = declared_fn_name(line) {
                enclosing = Some(name);
            }
            let calls = line.match_indices(STRIP_NOTIFY_CALL).any(|(start, _)| {
                let before = &line[..start];
                !before.ends_with("fn ")
                    && before
                        .chars()
                        .next_back()
                        .is_none_or(|ch| !is_identifier_char(ch))
            });
            if calls {
                let name = enclosing.unwrap_or("<no enclosing fn>").to_string();
                sites.push((name, format!("{}:{}", path.display(), index + 1)));
            }
        }
    }
    sites
}

/// The `///` comment directly above the first line `is_item` accepts, attribute
/// lines skipped, as its lines in source order (the `///` prefix removed).
/// `None` when no line is accepted.
fn doc_comment_above(text: &str, is_item: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let lines: Vec<&str> = text.lines().collect();
    let item = lines.iter().position(|line| is_item(line))?;
    let mut doc = Vec::new();
    for line in lines[..item].iter().rev() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[") {
            continue;
        }
        match trimmed.strip_prefix("///") {
            Some(body) => doc.push(body.to_string()),
            None => break,
        }
    }
    doc.reverse();
    Some(doc)
}

/// The backticked names on the `Called from` line of the doc comment above the
/// notify-strip helper's definition, or `None` when there is no definition or
/// no such line.
fn called_from_names(files: &[(PathBuf, String)]) -> Option<Vec<String>> {
    let definition = ["fn ", STRIP_NOTIFY_CALL].concat();
    let doc = files
        .iter()
        .find_map(|(_, text)| doc_comment_above(text, |line| line.contains(&definition)))?;
    let line = doc.iter().find(|line| line.contains("Called from"))?;
    Some(
        line.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect(),
    )
}

/// Where the helper's `Called from` line and its real callers disagree: a
/// caller the line does not name, a name on the line that is not a caller, or
/// no `Called from` line at all.
fn call_site_doc_findings(files: &[(PathBuf, String)]) -> Vec<String> {
    let sites = strip_notify_call_sites(files);
    let Some(named) = called_from_names(files) else {
        return vec!["no `Called from` line in the doc comment above the definition".to_string()];
    };
    let mut findings = Vec::new();
    for (caller, location) in &sites {
        if !named.contains(caller) {
            findings.push(format!(
                "`{caller}` ({location}) calls it, but the Called from line does not name it"
            ));
        }
    }
    for name in &named {
        if !sites.iter().any(|(caller, _)| caller == name) {
            findings.push(format!(
                "the Called from line names `{name}`, which is not a caller outside test code"
            ));
        }
    }
    findings
}

/// The notify-strip helper's doc comment names exactly the functions that call
/// it outside test code, so a new spawn path that strips the variable (or one
/// that stops) fails here until the comment says so. Planted controls run
/// through the same helper.
#[test]
fn strip_notify_env_doc_names_exactly_its_call_sites() {
    let planted = |text: String| vec![(PathBuf::from("planted.rs"), text)];
    let definition = |called_from: &str| {
        [
            "/// Strips the variable.\n/// Called from ",
            called_from,
            ".\npub(crate) fn ",
            STRIP_NOTIFY_CALL,
            "cmd: &mut Command) {}\n",
        ]
        .concat()
    };
    let caller = |name: &str| {
        [
            "fn ",
            name,
            "() {\n    ",
            STRIP_NOTIFY_CALL,
            "&mut c);\n}\n",
        ]
        .concat()
    };

    // An extra call site is reported as unnamed; this also proves the
    // assembled needle matches real call text.
    let extra = [
        definition("`real_site`"),
        caller("real_site"),
        caller("extra_site"),
    ]
    .concat();
    let found = call_site_doc_findings(&planted(extra));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`extra_site`"), "{found:?}");

    // A name that does not call it is reported as a non-caller.
    let stale = [
        definition("`real_site` and `not_a_caller`"),
        caller("real_site"),
    ]
    .concat();
    let found = call_site_doc_findings(&planted(stale));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`not_a_caller`"), "{found:?}");

    // A call inside a `mod tests {` block is not a call site.
    let in_tests = [
        definition("`real_site`"),
        caller("real_site"),
        "#[cfg(test)]\nmod tests {\n".to_string(),
        caller("a_test"),
        "}\n".to_string(),
    ]
    .concat();
    let found = call_site_doc_findings(&planted(in_tests));
    assert!(found.is_empty(), "{found:?}");

    // A comment with no `Called from` line is reported.
    let unlisted = [
        "/// Strips the variable.\npub(crate) fn ",
        STRIP_NOTIFY_CALL,
        "cmd: &mut Command) {}\n",
    ]
    .concat();
    assert_eq!(call_site_doc_findings(&planted(unlisted)).len(), 1);

    // The real scan: every Rust file under crates/devflow-core/src (the helper
    // is `pub(crate)`).
    let core_src = workspace_root().join("crates/devflow-core/src");
    let files = read_labelled(
        rust_file_paths()
            .into_iter()
            .filter(|path| path.starts_with(&core_src))
            .collect(),
    );
    assert!(
        files.len() > 1,
        "the walker read {} core sources",
        files.len()
    );
    let sites = strip_notify_call_sites(&files);
    assert!(!sites.is_empty(), "the scan must find the real call sites");
    let found = call_site_doc_findings(&files);
    assert!(
        found.is_empty(),
        "the notify-strip helper's Called from line does not match its call sites {sites:?}:\n{}",
        found.join("\n")
    );
}

/// The tests `gate_notify_cmd`'s doc comment must cite: they pin the field
/// never being run (#321, D-12), end to end through a real runner and at the
/// runner's gate entry.
const GATE_NOTIFY_CMD_PINNING_TESTS: &[&str] = &[
    "a_command_in_the_state_file_is_never_run_when_the_variable_is_unset",
    "a_notify_command_in_the_state_file_is_never_run",
];

/// For each of `required`, whether the `///` comment above `pub gate_notify_cmd:`
/// in `state_source` cites it and `source` declares it as `fn <name>(`.
fn gate_notify_cmd_citation_findings(
    state_source: &str,
    required: &[&str],
    source: &str,
) -> Vec<String> {
    let Some(doc) = doc_comment_above(state_source, |line| {
        line.trim_start().starts_with("pub gate_notify_cmd:")
    }) else {
        return vec!["no `pub gate_notify_cmd:` declaration".to_string()];
    };
    let doc = doc.join("\n");
    let mut findings = Vec::new();
    for name in required {
        if !doc.contains(name) {
            findings.push(format!("the comment does not cite `{name}`"));
        } else if !source.contains(&format!("fn {name}(")) {
            findings.push(format!(
                "the comment cites `{name}`, which is absent from source"
            ));
        }
    }
    findings
}

/// `gate_notify_cmd`'s doc comment cites the tests that pin the field never
/// being run, and each cited test exists, so a renamed or deleted pinning test
/// fails here until the comment follows it.
#[test]
fn gate_notify_cmd_doc_cites_the_tests_that_pin_it() {
    let declaration = "    pub gate_notify_cmd: Option<String>,\n";
    let comment = |cites: &str| {
        [
            "    /// Pinned by ",
            cites,
            ".\n    #[serde(default)]\n",
            declaration,
        ]
        .concat()
    };
    let cited = format!(
        "`{}` and `{}`",
        GATE_NOTIFY_CMD_PINNING_TESTS[0], GATE_NOTIFY_CMD_PINNING_TESTS[1]
    );
    let source = GATE_NOTIFY_CMD_PINNING_TESTS
        .iter()
        .map(|name| format!("fn {name}() {{}}\n"))
        .collect::<String>();

    // Control: both cited and both declared is clean.
    let clean =
        gate_notify_cmd_citation_findings(&comment(&cited), GATE_NOTIFY_CMD_PINNING_TESTS, &source);
    assert!(clean.is_empty(), "{clean:?}");

    // A comment missing one citation reports it.
    let partial = format!("`{}`", GATE_NOTIFY_CMD_PINNING_TESTS[0]);
    let found = gate_notify_cmd_citation_findings(
        &comment(&partial),
        GATE_NOTIFY_CMD_PINNING_TESTS,
        &source,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains(GATE_NOTIFY_CMD_PINNING_TESTS[1]),
        "{found:?}"
    );

    // A citation of a test no source declares reports it as absent.
    let missing = ["no_such_test_anywhere"];
    let found =
        gate_notify_cmd_citation_findings(&comment("`no_such_test_anywhere`"), &missing, &source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("absent from source"), "{found:?}");

    // The real comment against every Rust file under crates/.
    let state_source =
        std::fs::read_to_string(workspace_root().join("crates/devflow-core/src/state.rs"))
            .expect("state.rs must be readable");
    let found = gate_notify_cmd_citation_findings(
        &state_source,
        GATE_NOTIFY_CMD_PINNING_TESTS,
        &rust_source(),
    );
    assert!(
        found.is_empty(),
        "gate_notify_cmd's doc comment and its pinning tests disagree:\n{}",
        found.join("\n")
    );
}

// ---------------------------------------------------------------------------
// 54.3-11 (#321, D-12): no production code in either crate reads the run
// state's notify command. The hook command comes only from the runner's
// environment; devflow-core's pub notify helpers stay for semver, and every
// caller passes `None` as their fallback.
// ---------------------------------------------------------------------------

/// The `devflow-core/src` files compiled only for tests, which the notify
/// command scan skips. `doc_check.rs` plants a read as its own fixture and has
/// no inner test module to strip. Each must carry a test cfg on its `mod`
/// line in `lib.rs`, which `the_notify_scan_excludes_only_test_only_files`
/// checks, so no file is skipped without one.
const NOTIFY_SCAN_TEST_ONLY_FILES: &[&str] = &["doc_check.rs", "test_support.rs"];

/// An access of the run state's notify command field.
const STATE_NOTIFY_FIELD: &str = ".gate_notify_cmd";

/// A planted read of the field, for the scan's controls.
const PLANTED_NOTIFY_READ: &str = "    let cmd = state.gate_notify_cmd.as_deref();\n";

/// The `.rs` files under `crates/devflow-cli/src` and
/// `crates/devflow-core/src`, less [`NOTIFY_SCAN_TEST_ONLY_FILES`].
fn notify_scan_paths() -> Vec<PathBuf> {
    let root = workspace_root();
    let core_src = root.join("crates/devflow-core/src");
    let cli_src = root.join("crates/devflow-cli/src");
    let skipped: Vec<PathBuf> = NOTIFY_SCAN_TEST_ONLY_FILES
        .iter()
        .map(|name| core_src.join(name))
        .collect();
    rust_file_paths()
        .into_iter()
        .filter(|path| path.starts_with(&core_src) || path.starts_with(&cli_src))
        .filter(|path| !skipped.contains(path))
        .collect()
}

/// `path:line` of every [`STATE_NOTIFY_FIELD`] access in `files`, with
/// comments, literal contents and `#[cfg(test)]` items removed.
fn state_notify_reads(files: &[(PathBuf, String)]) -> Vec<String> {
    let mut findings = Vec::new();
    for (path, text) in files {
        let code = blank_test_cfg_items(&strip_rust_comments(text));
        let mask = strip_string_literal_contents(&code);
        for (start, _) in mask.match_indices(STATE_NOTIFY_FIELD) {
            let after = mask[start + STATE_NOTIFY_FIELD.len()..].chars().next();
            if after.is_none_or(|ch| !is_identifier_char(ch)) {
                findings.push(format!("{}:{}", path.display(), line_at(&mask, start)));
            }
        }
    }
    findings
}

/// Comment-free `code` with every item under `#[cfg(test)]` blanked, from
/// the attribute to the item's end (see [`test_cfg_item_end`]), newlines
/// kept so line numbers still match.
fn blank_test_cfg_items(code: &str) -> String {
    const TEST_CFG: &str = "#[cfg(test)]";
    let mask = strip_string_literal_contents(code);
    let mask = mask.as_bytes();
    let mut out = code.as_bytes().to_vec();
    let mut from = 0;
    while let Some(offset) = code[from..].find(TEST_CFG) {
        let start = from + offset;
        let end = test_cfg_item_end(mask, start + TEST_CFG.len());
        for byte in &mut out[start..=end] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        from = end + 1;
    }
    String::from_utf8(out).expect("blanking ASCII-bounded spans keeps UTF-8")
}

/// The last byte of the item that starts at `after` in `mask`: the `}`
/// closing its body, its `;`, or, for a struct field or struct-literal
/// entry, its `,` or the byte before the `}` that closes the enclosing
/// braces. Only brackets outside the item's own nesting end it.
fn test_cfg_item_end(mask: &[u8], after: usize) -> usize {
    let mut depth = 0_usize;
    for (index, &byte) in mask.iter().enumerate().skip(after) {
        match byte {
            b'{' if depth == 0 => return matching_close(mask, index).unwrap_or(mask.len() - 1),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => return index - 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' | b';' if depth == 0 => return index,
            _ => {}
        }
    }
    mask.len() - 1
}

/// Each of `files` whose `mod` line in `lib_rs` is not directly preceded by a
/// `#[cfg(..)]` attribute naming `test`.
fn exclusions_without_test_cfg(lib_rs: &str, files: &[&str]) -> Vec<String> {
    let mask = strip_string_literal_contents(&strip_rust_comments(lib_rs));
    let lines: Vec<&str> = mask.lines().map(str::trim).collect();
    let names_test = |line: &str| {
        line.starts_with("#[cfg(") && line.ends_with(")]") && holds_bounded_token(line, "test")
    };
    files
        .iter()
        .filter(|name| {
            let stem = name.trim_end_matches(".rs");
            let declared = |line: &&str| {
                let item = line
                    .strip_prefix("pub(crate) ")
                    .or_else(|| line.strip_prefix("pub "))
                    .unwrap_or(line);
                item == format!("mod {stem};")
            };
            let at = lines.iter().position(&declared);
            !at.is_some_and(|at| at > 0 && names_test(lines[at - 1]))
        })
        .map(|name| (*name).to_string())
        .collect()
}

/// No production code in either crate reads `gate_notify_cmd`, so no caller
/// can pass the state's value to a notify helper (#321, D-12).
#[test]
fn no_production_code_reads_the_state_notify_command() {
    let files = read_labelled(notify_scan_paths());
    let holds = |suffix: &str| files.iter().any(|(path, _)| path.ends_with(suffix));
    assert!(
        holds("devflow-cli/src/ask_server.rs"),
        "the CLI crate is read"
    );
    assert!(holds("devflow-core/src/state.rs"), "the core crate is read");
    assert!(
        files
            .iter()
            .any(|(_, text)| text.contains(STATE_NOTIFY_FIELD)),
        "the scanned files hold test-module accesses for the scan to strip"
    );
    let found = state_notify_reads(&files);
    assert!(
        found.is_empty(),
        "production code reads the run state's notify command (#321, D-12):\n{}",
        found.join("\n")
    );
}

/// The scan reports a planted read outside test code, and only there.
#[test]
fn the_notify_command_scan_finds_a_planted_read() {
    let scan = |text: String| state_notify_reads(&[(PathBuf::from("planted.rs"), text)]);
    let in_fn = format!("fn run(state: &State) {{\n{PLANTED_NOTIFY_READ}}}\n");
    assert_eq!(scan(in_fn), ["planted.rs:2"]);

    // Negative controls: the same line in a test module or a comment.
    let in_test_module = format!(
        "#[cfg(test)]\nmod tests {{\n    fn t(state: &State) {{\n{PLANTED_NOTIFY_READ}    }}\n}}\n"
    );
    assert_eq!(scan(in_test_module), Vec::<String>::new());
    let commented = format!("// {}", PLANTED_NOTIFY_READ.trim_start());
    assert_eq!(scan(commented), Vec::<String>::new());

    // Code after a test module is still read.
    let after_test_module = format!(
        "#[cfg(test)]\nmod tests {{\n}}\nfn run(state: &State) {{\n{PLANTED_NOTIFY_READ}}}\n"
    );
    assert_eq!(scan(after_test_module), ["planted.rs:5"]);
}

/// A `#[cfg(test)]` struct field hides only that field: a read in the `impl`
/// after the struct is still reported.
#[test]
fn the_notify_command_scan_reads_past_a_test_only_field() {
    let scan = |text: String| state_notify_reads(&[(PathBuf::from("planted.rs"), text)]);
    let after_test_field = format!(
        "struct Watch {{\n    stop: bool,\n    #[cfg(test)]\n    x: u8,\n}}\n\
         impl Watch {{\n    fn engage(state: &State) {{\n{PLANTED_NOTIFY_READ}    }}\n}}\n"
    );
    assert_eq!(scan(after_test_field), ["planted.rs:8"]);
}

/// The scan skips exactly [`NOTIFY_SCAN_TEST_ONLY_FILES`], and each is
/// declared in `lib.rs` under a cfg naming `test`.
#[test]
fn the_notify_scan_excludes_only_test_only_files() {
    let root = workspace_root();
    let scanned = notify_scan_paths();
    let skipped: Vec<String> = rust_file_paths()
        .into_iter()
        .filter(|path| {
            path.starts_with(root.join("crates/devflow-core/src"))
                || path.starts_with(root.join("crates/devflow-cli/src"))
        })
        .filter(|path| !scanned.contains(path))
        .map(|path| path.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    assert_eq!(
        skipped,
        [
            "crates/devflow-core/src/doc_check.rs",
            "crates/devflow-core/src/test_support.rs"
        ]
    );

    let lib_rs = std::fs::read_to_string(root.join("crates/devflow-core/src/lib.rs"))
        .expect("lib.rs must be readable");
    let found = exclusions_without_test_cfg(&lib_rs, NOTIFY_SCAN_TEST_ONLY_FILES);
    assert!(found.is_empty(), "skipped without a test cfg: {found:?}");

    // Negative controls: an attribute-less declaration, and a cfg that does
    // not name `test`.
    let test_support_cfg = "#[cfg(any(test, feature = \"test-support\"))]\n";
    let declaration = "pub mod test_support;";
    let planted = lib_rs.replace(&format!("{test_support_cfg}{declaration}"), declaration);
    assert_ne!(planted, lib_rs, "the attribute-less control applies");
    assert_eq!(
        exclusions_without_test_cfg(&planted, NOTIFY_SCAN_TEST_ONLY_FILES),
        ["test_support.rs"]
    );
    let feature_only = lib_rs.replace(test_support_cfg, "#[cfg(feature = \"test-support\")]\n");
    assert_ne!(feature_only, lib_rs, "the feature-only control applies");
    assert_eq!(
        exclusions_without_test_cfg(&feature_only, NOTIFY_SCAN_TEST_ONLY_FILES),
        ["test_support.rs"]
    );
}

// ---------------------------------------------------------------------------
// 52-18 (CUT-04, criterion 2, D-40): no literal of the removed v3 surface
// remains in comment-stripped Rust under `crates/` and `tools/`, in
// HTML-comment-stripped Markdown under `docs/` and the top-level docs, or in
// the committed snapshot files. `CHANGELOG.md`, `.planning/` and `CLAUDE.md`
// are out of scope (D-40). The scan has no path, file or test exemption: a
// control test whose subject is that a removed value is rejected or absent
// builds that value with a `concat!` split inside the token, as this file does.
// ---------------------------------------------------------------------------

/// Removed-surface tokens matched on identifier boundaries (`_` counts as an
/// identifier character, so a token is always the whole name the tree spells).
/// Each is split with `concat!` so this file never holds one whole.
const REMOVED_SURFACE_TOKENS: &[&str] = &[
    concat!("cron-", "instructions"),
    concat!("hermes", "_cron"),
    concat!("yes", "_ship"),
    concat!("yes", "-ship"),
    concat!("Version", "Bump"),
    concat!("Changelog", "Append"),
    concat!("Branch", "Cleanup"),
    concat!("Hook::", "Merge"),
    concat!("Docs", "Update"),
    concat!("Stage::", "Define"),
    concat!("Stage::", "Ship"),
    concat!("StageIntent::", "Define"),
    concat!("StageIntent::", "Ship"),
    concat!("devflow s", "hip"),
    concat!("devflow ", "parallel"),
    concat!("devflow ", "evidence"),
    concat!("devflow ", "reference"),
    concat!("devflow ", "release"),
    concat!("reap", "-strays"),
    concat!("legacy-claude", "-launch"),
    concat!("DEVFLOW_CLAUDE_LEGACY", "_LAUNCH"),
    concat!("DEVFLOW_YES", "_SHIP"),
    concat!("DEVFLOW_REVIEW", "_ANGLES"),
    concat!("SHIP_REVIEW", "_ANGLES"),
    concat!("DEVFLOW_FOREGROUND_GATE", "_TIMEOUT_SECS"),
    concat!("DEVFLOW_CHECKOUT_LOCK", "_TIMEOUT_SECS"),
    concat!("shi", "p_evidence"),
    concat!("relaunch_checkpoint", "_session"),
    concat!("checkpoint_auto_decide", "_prompt"),
    concat!("exec_resume", "_command"),
    concat!("GATE_RESOLUTION", "_RULE"),
    concat!("MAX_CHECKPOINT", "_RESUMES"),
    concat!("checkpoint", "_resumes"),
    concat!("RecordCheckpoint", "Set"),
    concat!("phase_has_blocking_human", "_checkpoint"),
    concat!("blocking_human_checkpoint", "_reported"),
    concat!("checkpoint_auto", "_decided"),
];

/// Removed stage names, matched in Rust only as a whole string literal (and in
/// Markdown and snapshots as the double-quoted word), so prose and longer
/// literals such as `"shipped"` are not findings.
const REMOVED_STAGE_LITERALS: &[&str] = &[concat!("sh", "ip"), concat!("def", "ine")];

/// Every place a removed-surface token survives in `files`, one finding per
/// line as `path:line: removed surface <tokens>: <text>`, sorted by path then
/// line.
fn removed_surface_findings(files: &[(PathBuf, String)]) -> Vec<String> {
    let root = workspace_root();
    let mut findings: Vec<(PathBuf, usize, String)> = Vec::new();
    for (path, text) in files {
        let extension = path.extension().and_then(|ext| ext.to_str());
        let is_rust = extension == Some("rs");
        let scanned = match extension {
            Some("rs") => strip_rust_comments(text),
            Some("md") => blank_html_comments(text),
            _ => text.clone(),
        };
        let lines: Vec<&str> = scanned.lines().collect();
        let mut hits: std::collections::BTreeMap<usize, Vec<String>> = Default::default();
        let mut record = |line: usize, shown: String| {
            let tokens = hits.entry(line).or_default();
            if !tokens.contains(&shown) {
                tokens.push(shown);
            }
        };
        for (index, line) in lines.iter().enumerate() {
            for token in REMOVED_SURFACE_TOKENS {
                if holds_bounded_token(line, token) {
                    record(index + 1, format!("`{token}`"));
                }
            }
            if !is_rust {
                for value in REMOVED_STAGE_LITERALS {
                    let quoted = format!("\"{value}\"");
                    if line.contains(&quoted) {
                        record(index + 1, format!("`{quoted}`"));
                    }
                }
            }
        }
        if is_rust {
            for (line, value) in whole_literal_lines(&scanned, REMOVED_STAGE_LITERALS) {
                record(line, format!("`\"{value}\"`"));
            }
        }
        let shown_path = path.strip_prefix(&root).unwrap_or(path);
        for (line, tokens) in hits {
            let text = lines.get(line - 1).copied().unwrap_or_default().trim();
            findings.push((
                path.clone(),
                line,
                format!(
                    "{}:{line}: removed surface {}: {text}",
                    shown_path.display(),
                    tokens.join(", ")
                ),
            ));
        }
    }
    findings.sort();
    findings
        .into_iter()
        .map(|(_, _, finding)| finding)
        .collect()
}

/// True when `token` occurs in `line` with no identifier character on either
/// side. A letter right after a backslash is an escape (`\n` inside a
/// literal), not part of the name.
fn holds_bounded_token(line: &str, token: &str) -> bool {
    line.match_indices(token).any(|(start, _)| {
        let mut before = line[..start].chars().rev();
        let starts_name = match before.next() {
            None => true,
            Some(ch) => !is_identifier_char(ch) || before.next() == Some('\\'),
        };
        let ends_name = line[start + token.len()..]
            .chars()
            .next()
            .is_none_or(|ch| !is_identifier_char(ch));
        starts_name && ends_name
    })
}

/// `text` with every `<!--` … `-->` span blanked except its newlines (an
/// unterminated one runs to the end), so line numbers still match the input.
fn blank_html_comments(text: &str) -> String {
    const OPEN: &str = "<!--";
    const CLOSE: &str = "-->";
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(OPEN) {
        kept.push_str(&rest[..open]);
        let comment = &rest[open..];
        let end = comment[OPEN.len()..]
            .find(CLOSE)
            .map_or(comment.len(), |close| OPEN.len() + close + CLOSE.len());
        kept.extend(comment[..end].chars().filter(|&ch| ch == '\n'));
        rest = &comment[end..];
    }
    kept.push_str(rest);
    kept
}

/// The 1-based lines of comment-stripped Rust `code` holding a string literal
/// whose whole value is one of `values`, each with that value.
fn whole_literal_lines<'a>(code: &str, values: &[&'a str]) -> Vec<(usize, &'a str)> {
    let chars: Vec<char> = code.chars().collect();
    let mut found = Vec::new();
    let mut line = 1;
    let mut index = 0;
    while index < chars.len() {
        if let Some((open, end, close)) = literal_at(&chars, index) {
            let value: String = chars[index + open..end - close].iter().collect();
            if let Some(hit) = values.iter().find(|candidate| **candidate == value) {
                found.push((line, *hit));
            }
            line += chars[index..end].iter().filter(|&&ch| ch == '\n').count();
            index = end;
        } else {
            if chars[index] == '\n' {
                line += 1;
            }
            index += 1;
        }
    }
    found
}

/// One real line per token, copied with the token replaced by `@`, in the
/// order of `REMOVED_SURFACE_TOKENS` then `REMOVED_STAGE_LITERALS`: the v3
/// surface's lines from the b8df457 tree, the checkpoint relaunch surface's
/// (53-03, 53-06, 53-10) from the ec413ef `origin/develop` tree.
const PLANTED_REMOVED_LINES: &[&str] = &[
    r#".expect("the cron arm wrote @-5148.json");"#,
    "if instructions.@.schedule.is_empty() {",
    "@: bool,",
    r#""a stop accepted before the --@ merge must ship nothing: {}","#,
    "@,",
    r#"assert_eq!(hook_runs(root, "@"), 2);"#,
    "@,",
    "if index < progress.completed && *hook != hooks::@ {",
    "@,",
    "@,",
    "@,",
    "@ { phase } => define_stage_prompt(*phase),",
    "@ {",
    r#"format!("@ --phase {phase}")"#,
    r#".expect("run @");"#,
    "| `@ --phase N [--json] [--require-shipped] [--root PATH]` |",
    "| `@ [--refresh]` | Create a static reference worktree for multi-agent handoff |",
    r#""@ accepts exactly one of --check or --verify".to_string(),"#,
    r#"`devflow gate sweep --@` to clear them","#,
    r#".args(legacy_launch.then_some("--@"))"#,
    r#"command.env("@", "true");"#,
    r#"if let Some(value) = env_value("@") {"#,
    r#"if let Some(value) = env_value("@") {"#,
    "const @: &[&str] = &[",
    r#"parse_foreground_gate_timeout(std::env::var("@").ok())"#,
    r#"parse_checkout_lock_timeout(std::env::var("@").ok())"#,
    "use devflow_core::@;",
    "return @(&mut state, &session_id);",
    "let instruction = prompt::@(state.phase);",
    "agents::ClaudeDriver::@(session_id, &instruction)",
    "pub const @: &str = gate_resolution_rule!();",
    "pub const @: u32 = 3;",
    "persisted.@ = 1;",
    r#"StatusLessStep::@ => "record_checkpoint_set","#,
    "&& verify::@(execution_root, phase)",
    "pub fn @(stdout: &str) -> bool {",
    r#""@","#,
    r#"assert_eq!(stage.as_deref(), Some("@"));"#,
    r#"serde_json::json!({"stage": "@", "gate_id": gate_id, "status": "live"})"#,
];

/// The scan's inputs: `.rs` under `crates/` and `tools/`, Markdown under
/// `docs/` plus the top-level docs, and the committed snapshot files.
fn removed_surface_inputs() -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    let root = workspace_root();
    let skip = root.join("target");
    let with_extension = |paths: Vec<PathBuf>, extension: &str| -> Vec<PathBuf> {
        paths
            .into_iter()
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some(extension))
            .collect()
    };
    let mut rust = with_extension(files_under(&root.join("crates"), &skip), "rs");
    rust.extend(with_extension(
        files_under(&root.join("tools"), &skip),
        "rs",
    ));
    let mut markdown = with_extension(files_under(&root.join("docs"), &skip), "md");
    markdown.extend(SCOPED_DOCS.iter().map(|path| root.join(path)));
    markdown.sort();
    let snapshots = files_under(&root.join("crates/devflow-cli/tests/snapshots"), &skip);
    (rust, markdown, snapshots)
}

#[test]
fn no_removed_surface_literal_remains() {
    let planted = |name: &str, text: &str| vec![(PathBuf::from(name), text.to_string())];

    // (a) One real line per token is exactly one finding, naming that token,
    // in Rust and in Markdown.
    let tokens: Vec<String> = REMOVED_SURFACE_TOKENS
        .iter()
        .map(|token| (*token).to_string())
        .chain(
            REMOVED_STAGE_LITERALS
                .iter()
                .map(|value| format!("\"{value}\"")),
        )
        .collect();
    let values: Vec<&str> = REMOVED_SURFACE_TOKENS
        .iter()
        .chain(REMOVED_STAGE_LITERALS)
        .copied()
        .collect();
    assert_eq!(
        values.len(),
        39,
        "the token list is the 29 the 52-18 plan names and the 10 the 53-11 plan names"
    );
    assert_eq!(PLANTED_REMOVED_LINES.len(), values.len());
    for ((value, shown), template) in values.iter().zip(&tokens).zip(PLANTED_REMOVED_LINES) {
        let line = template.replace('@', value);
        for name in ["planted.rs", "planted.md"] {
            let findings = removed_surface_findings(&planted(name, &line));
            assert_eq!(
                findings.len(),
                1,
                "{name}: the planted line `{line}` must be exactly one finding: {findings:?}"
            );
            assert!(
                findings[0].contains(&format!("`{shown}`")),
                "{name}: the finding must name {shown}: {findings:?}"
            );
        }
    }
    // A token right after an escaped newline inside a literal still counts.
    let escaped = [
        "let toml = \"[run]\\n",
        REMOVED_SURFACE_TOKENS[2],
        " = true\";",
    ]
    .concat();
    assert_eq!(
        removed_surface_findings(&planted("planted.rs", &escaped)).len(),
        1
    );

    // (b) Decoys: comments, longer names and prose are not findings.
    let removed_key = REMOVED_SURFACE_TOKENS[2];
    let ship = REMOVED_STAGE_LITERALS[0];
    let define = REMOVED_STAGE_LITERALS[1];
    let rust_decoys = [
        ["// ", removed_key, ": bool,"].concat(),
        ["    /// ", REMOVED_SURFACE_TOKENS[10], " was removed"].concat(),
        ["let x = 1; /* ", REMOVED_SURFACE_TOKENS[21], " */"].concat(),
        ["let ", removed_key, "ment = 1;"].concat(),
        ["let membership = \"", ship, "ped\";"].concat(),
        ["let note = \"--until ", ship, " is refused\";"].concat(),
        ["fn ", ship, "(stage: &str) {}"].concat(),
        ["// let stage = \"", ship, "\";"].concat(),
    ];
    for decoy in rust_decoys {
        let findings = removed_surface_findings(&planted("planted.rs", &decoy));
        assert!(
            findings.is_empty(),
            "Rust decoy `{decoy}` was flagged: {findings:?}"
        );
    }
    let markdown_decoys = [
        ["<!-- ", REMOVED_SURFACE_TOKENS[13], " --phase 1 -->"].concat(),
        ["<!--\n", removed_key, "\n-->"].concat(),
        ["The phase ", ship, "ped; ", ship, " membership."].concat(),
        ["Set ", removed_key, "ment to taste."].concat(),
        [define, " the interface before the plan."].concat(),
    ];
    for decoy in markdown_decoys {
        let findings = removed_surface_findings(&planted("planted.md", &decoy));
        assert!(
            findings.is_empty(),
            "Markdown decoy `{decoy}` was flagged: {findings:?}"
        );
    }

    // Ordering backstop: findings come back sorted by path, then line.
    let unordered = vec![
        (
            PathBuf::from("b.rs"),
            ["\n\nlet x = ", removed_key, ";"].concat(),
        ),
        (
            PathBuf::from("a.md"),
            ["\n\n\n\n", removed_key, "\n"].concat(),
        ),
        (PathBuf::from("a.md.txt"), [removed_key, "\n"].concat()),
        (PathBuf::from("a.md"), ["\n", removed_key].concat()),
    ];
    let ordered: Vec<String> = removed_surface_findings(&unordered)
        .iter()
        .map(|finding| finding.split(": ").next().unwrap_or_default().to_string())
        .collect();
    assert_eq!(ordered, ["a.md:2", "a.md:5", "a.md.txt:1", "b.rs:3"]);

    // (c) Every walker returns files, so a clean result means something.
    let (rust, markdown, snapshots) = removed_surface_inputs();
    assert!(!rust.is_empty(), "the Rust walker found no files");
    assert!(
        rust.iter()
            .any(|path| path.starts_with(workspace_root().join("tools"))),
        "the Rust walker must read tools/"
    );
    assert!(!markdown.is_empty(), "the Markdown walker found no files");
    assert!(!snapshots.is_empty(), "the snapshot walker found no files");

    // (d) The real tree holds no removed-surface literal.
    let mut files = read_labelled(rust);
    files.extend(read_labelled(markdown));
    files.extend(read_labelled(snapshots));
    let findings = removed_surface_findings(&files);
    assert!(
        findings.is_empty(),
        "removed-surface literals remain (CUT-04, criterion 2):\n{}",
        findings.join("\n")
    );
}

/// Violations in reverse order (later file first, later line first) come
/// out sorted by path then by line; a count assertion prevents an empty
/// report from silently passing the order check.
#[test]
fn removed_surface_findings_are_sorted_by_path_then_line() {
    // Three violations planted in an order that is NOT already sorted:
    //   b.rs line 5  (input position 0: same file as position 2 but later line)
    //   z.rs line 1  (input position 1: alphabetically later file)
    //   b.rs line 2  (input position 2: same file as position 0 but earlier line)
    // After sorting by (path, line) the expected order is b.rs:2, b.rs:5, z.rs:1.
    let token = REMOVED_SURFACE_TOKENS[2]; // `yes_ship` — built at runtime, not literal
    let files: Vec<(PathBuf, String)> = vec![
        // b.rs: violation at line 5 (four blank lines push it down)
        (
            PathBuf::from("b.rs"),
            ["\n\n\n\nlet _ = ", token, ";"].concat(),
        ),
        // z.rs: violation at line 1 (later in the alphabet than b.rs)
        (PathBuf::from("z.rs"), ["let _ = ", token, ";"].concat()),
        // b.rs again: violation at line 2 (earlier in the file than the first b.rs entry)
        (PathBuf::from("b.rs"), ["\nlet _ = ", token, ";"].concat()),
    ];

    let findings = removed_surface_findings(&files);

    // Count: three findings. If sort is broken the count still holds, so an
    // empty result cannot pass the order assertion below.
    assert_eq!(
        findings.len(),
        3,
        "three planted violations must yield three findings; got: {findings:?}"
    );

    // Order: b.rs:2 < b.rs:5 < z.rs:1 (sorted by path, then by line).
    let prefixes: Vec<&str> = findings
        .iter()
        .map(|f| f.split(": removed").next().unwrap_or_default())
        .collect();
    assert_eq!(
        prefixes,
        ["b.rs:2", "b.rs:5", "z.rs:1"],
        "findings must be sorted by path then by line"
    );
}

// ---------------------------------------------------------------------------
// 52-18 (CUT-04, D-03): the docs site (`docs/**/*.md`, outside `doc_check`'s
// scoped docs) describes only Plan → Code → Validate, links only pages that
// exist, and maps only modules `lib.rs` declares.
// ---------------------------------------------------------------------------

/// The removed stage names, as the docs site would capitalise them.
const REMOVED_STAGE_WORDS: &[&str] = &[concat!("Def", "ine"), concat!("Sh", "ip")];

/// The docs-site page holding the module map, relative to `docs/`.
const MODULE_MAP_PAGE: &str = "diagrams/module-map.md";

/// Every `.md` path `nav:` in `docs/mkdocs.yml` names, with its 1-based line.
fn nav_entries(nav: &str) -> Vec<(usize, String)> {
    let mut entries = Vec::new();
    let mut in_nav = false;
    for (index, line) in nav.lines().enumerate() {
        if !line.starts_with(' ') && !line.trim().is_empty() {
            in_nav = line.trim_end() == "nav:";
            continue;
        }
        if !in_nav {
            continue;
        }
        let item = line.trim().trim_start_matches("- ");
        let target = item
            .rsplit_once(": ")
            .map_or(item, |(_, value)| value)
            .trim();
        if target.ends_with(".md") {
            entries.push((index + 1, target.to_string()));
        }
    }
    entries
}

/// True for a single lowercase Rust identifier such as `agent_result`.
fn is_lowercase_identifier(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_lowercase() || ch == '_')
        && text
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// Every module name the module map names, with its 1-based line: backticked
/// names in the table's Modules column and mermaid node labels that are a
/// single lowercase identifier.
fn module_map_names(text: &str) -> Vec<(usize, String)> {
    let mut names = Vec::new();
    let mut modules_column = 1;
    let mut in_mermaid = false;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_mermaid = trimmed == "```mermaid";
        } else if in_mermaid {
            let mut rest = line;
            while let Some(open) = rest.find('[') {
                let after = &rest[open + 1..];
                let Some(close) = after.find(']') else {
                    break;
                };
                if is_lowercase_identifier(&after[..close]) {
                    names.push((index + 1, after[..close].to_string()));
                }
                rest = &after[close + 1..];
            }
        } else if trimmed.starts_with('|') {
            let cells: Vec<&str> = trimmed
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if let Some(column) = cells.iter().position(|cell| *cell == "Modules") {
                modules_column = column;
            } else if let Some(cell) = cells.get(modules_column) {
                names.extend(
                    cell.split('`')
                        .skip(1)
                        .step_by(2)
                        .map(|name| (index + 1, name.to_string())),
                );
            }
        }
    }
    names
}

/// Every module `lib_rs` declares as `mod <name>;`, with or without `pub`.
fn declared_modules(lib_rs: &str) -> Vec<String> {
    lib_rs
        .lines()
        .filter_map(|line| {
            let code = line.trim();
            let code = code.strip_prefix("pub ").unwrap_or(code);
            let name = code.strip_prefix("mod ")?.strip_suffix(';')?;
            Some(name.trim().to_string())
        })
        .collect()
}

/// The relative Markdown link targets on `line`, each without its `#anchor`;
/// `http://`, `https://`, `mailto:` and anchor-only targets are skipped.
fn relative_link_targets(line: &str) -> Vec<String> {
    line.match_indices("](")
        .filter_map(|(start, _)| {
            let rest = &line[start + 2..];
            let target = rest[..rest.find(')')?]
                .split_whitespace()
                .next()?
                .trim_matches(['<', '>']);
            let external = ["http://", "https://", "mailto:"]
                .iter()
                .any(|scheme| target.starts_with(scheme));
            let path = target.split('#').next().unwrap_or_default();
            (!external && !path.is_empty()).then(|| path.to_string())
        })
        .collect()
}

/// `path` with `.` and `dir/..` pairs folded away, lexically; a `..` with
/// nothing left to fold is kept.
fn fold_relative(path: &Path) -> PathBuf {
    let mut folded = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if folded.as_os_str().is_empty() || folded.ends_with("..") {
                    folded.push("..");
                } else {
                    folded.pop();
                }
            }
            other => folded.push(other),
        }
    }
    folded
}

/// Every place the docs site names a removed stage, links a missing page,
/// lists a missing page in its nav, or maps an undeclared module, as
/// `docs/<path>:line: <kind>`, sorted by path then line. `pages` and `exists`
/// take paths relative to `docs/`.
fn docs_site_findings(
    pages: &[(PathBuf, String)],
    nav: &str,
    lib_rs: &str,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<String> {
    let mut findings: Vec<(PathBuf, usize, String)> = Vec::new();
    let mut push = |path: &Path, line: usize, kind: String| {
        let shown = Path::new("docs").join(path);
        let finding = format!("{}:{line}: {kind}", shown.display());
        findings.push((shown, line, finding));
    };
    let declared = declared_modules(lib_rs);
    for (page, text) in pages {
        let text = blank_html_comments(text);
        let directory = page.parent().unwrap_or(Path::new(""));
        for (index, line) in text.lines().enumerate() {
            for word in REMOVED_STAGE_WORDS {
                if holds_bounded_token(line, word) {
                    push(
                        page,
                        index + 1,
                        format!("stage word `{word}`: {}", line.trim()),
                    );
                }
            }
            for target in relative_link_targets(line) {
                if !exists(&fold_relative(&directory.join(&target))) {
                    push(
                        page,
                        index + 1,
                        format!("link to a missing page `{target}`"),
                    );
                }
            }
        }
        if page == Path::new(MODULE_MAP_PAGE) {
            for (line, name) in module_map_names(&text) {
                if !declared.contains(&name) {
                    push(
                        page,
                        line,
                        format!("module `{name}` is not declared in lib.rs"),
                    );
                }
            }
        }
    }
    for (line, target) in nav_entries(nav) {
        if !exists(Path::new(&target)) {
            push(
                Path::new("mkdocs.yml"),
                line,
                format!("nav entry names a missing page `{target}`"),
            );
        }
    }
    findings.sort();
    findings
        .into_iter()
        .map(|(_, _, finding)| finding)
        .collect()
}

#[test]
fn docs_site_describes_only_the_kept_pipeline() {
    let lib_rs = "pub mod git;\nmod doc_check;\npub mod stage;\n";
    let known = ["index.md", "guides/quickstart.md", MODULE_MAP_PAGE];
    let exists = |path: &Path| known.iter().any(|page| Path::new(page) == path);
    let nav = "site_name: x\nnav:\n  - Home: index.md\n  - Guides:\n      - Quick Start: guides/quickstart.md\n";
    let findings_for = |page: &str, text: &str, nav: &str| {
        docs_site_findings(
            &[(PathBuf::from(page), text.to_string())],
            nav,
            lib_rs,
            &exists,
        )
    };
    let [define, ship] = [REMOVED_STAGE_WORDS[0], REMOVED_STAGE_WORDS[1]];

    // (a) Each planted defect is exactly one finding.
    let positives = [
        (
            "index.md",
            ["    V[Validate] --> S[", ship, "]"].concat(),
            nav.to_string(),
        ),
        (
            "index.md",
            [define, " the phase before planning it."].concat(),
            nav.to_string(),
        ),
        (
            "index.md",
            "See [Gone](missing.md) for more.".to_string(),
            nav.to_string(),
        ),
        (
            "index.md",
            "Plain text.".to_string(),
            [nav, "  - Gone: diagrams/missing.md\n"].concat(),
        ),
        (
            MODULE_MAP_PAGE,
            "| Git | `git`, `hooks` | Branches |".to_string(),
            nav.to_string(),
        ),
        (
            MODULE_MAP_PAGE,
            "```mermaid\nflowchart LR\n    CLI --> HOOKS[hooks]\n```".to_string(),
            nav.to_string(),
        ),
    ];
    for (page, text, nav) in &positives {
        let findings = findings_for(page, text, nav);
        assert_eq!(
            findings.len(),
            1,
            "`{text}` / nav `{nav}` must be one finding: {findings:?}"
        );
    }

    // (b) Decoys are not findings.
    let decoys = [
        (
            "index.md",
            [ship, "ping and ", ship.to_lowercase().as_str(), "ped work."].concat(),
        ),
        (
            "index.md",
            "We ship code and define interfaces.".to_string(),
        ),
        ("index.md", ["<!-- ", ship, " was removed -->"].concat()),
        ("index.md", ["<!--\n", define, "\n-->"].concat()),
        (
            "index.md",
            "[Site](https://example.com/missing.md) and [Mail](mailto:a@b.c)".to_string(),
        ),
        (
            "index.md",
            "[Top](#section) and [Start](guides/quickstart.md#install)".to_string(),
        ),
        ("guides/quickstart.md", "[Home](../index.md)".to_string()),
        (
            MODULE_MAP_PAGE,
            "| State | `stage`, `git` | Persist |".to_string(),
        ),
        (
            MODULE_MAP_PAGE,
            "```mermaid\n    CLI[devflow-cli] --> WF[workflow and state] --> G[git]\n```\n[Map](../index.md)".to_string(),
        ),
    ];
    for (page, text) in &decoys {
        let findings = findings_for(page, text, nav);
        assert!(
            findings.is_empty(),
            "decoy `{text}` was flagged: {findings:?}"
        );
    }

    // Ordering backstop: sorted by path, then line.
    let unordered = vec![
        (PathBuf::from("index.md"), ["\n\n", ship].concat()),
        (
            PathBuf::from("guides/quickstart.md"),
            [define, "\n", ship].concat(),
        ),
    ];
    let ordered: Vec<String> = docs_site_findings(&unordered, nav, lib_rs, &exists)
        .iter()
        .map(|finding| finding.split(": ").next().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        ordered,
        [
            "docs/guides/quickstart.md:1",
            "docs/guides/quickstart.md:2",
            "docs/index.md:3"
        ]
    );

    // (c) The real inputs are non-empty, so a clean result means something.
    let root = workspace_root();
    let docs = root.join("docs");
    let pages: Vec<(PathBuf, String)> = read_labelled(
        files_under(&docs, &root.join("target"))
            .into_iter()
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("md"))
            .collect(),
    )
    .into_iter()
    .map(|(path, text)| {
        (
            path.strip_prefix(&docs).unwrap_or(&path).to_path_buf(),
            text,
        )
    })
    .collect();
    assert!(!pages.is_empty(), "the docs walker found no pages");
    let nav =
        std::fs::read_to_string(docs.join("mkdocs.yml")).expect("docs/mkdocs.yml must be readable");
    assert!(
        !nav_entries(&nav).is_empty(),
        "docs/mkdocs.yml's nav lists no page"
    );
    let module_map = pages
        .iter()
        .find(|(path, _)| path == Path::new(MODULE_MAP_PAGE))
        .map(|(_, text)| text.as_str())
        .expect("the docs site must keep its module map");
    assert!(
        !module_map_names(module_map).is_empty(),
        "the module map names no module"
    );
    let lib_rs = std::fs::read_to_string(root.join("crates/devflow-core/src/lib.rs"))
        .expect("lib.rs must be readable");
    assert!(declared_modules(&lib_rs).iter().any(|name| name == "stage"));

    // (d) The real docs site has no finding.
    let findings = docs_site_findings(&pages, &nav, &lib_rs, &|path| docs.join(path).is_file());
    assert!(
        findings.is_empty(),
        "the docs site describes removed surface (CUT-04, D-03):\n{}",
        findings.join("\n")
    );
}
