//! #451 (D-13): a test fixture whose shell script backgrounds a child
//! (`sleep 30 &`) must put that shell in its own process group, so the
//! test's teardown reaches the child. A lost child holds the test's stdio and
//! nextest's leak check fails the run (#449; f5f5460 grouped the 999.47
//! fixture in `agent.rs`). A builder whose child is grouped elsewhere is
//! allowlisted in `doc-check-allowlist.toml` under kind `background_child`
//! with the reason it is grouped there.
//!
//! The scanned builders are `Command::new` of `sh`, `bash`, `/bin/sh`,
//! `/bin/bash`, `/usr/bin/sh` or `/usr/bin/bash`. A builder's window is its
//! head line and the next ten uncommented lines.
//!
//! Only one-line string literals inside the builder's window are read. A
//! script built by a function or a literal split across lines is out of
//! reach; nextest's leak check stays the backstop for those.

use crate::doc_check::{
    allowlisted_tokens, load_allowlist, rust_file_paths, uncommented_lines, workspace_root,
};

/// Shell names whose `Command` builders are scanned.
const SHELLS: [&str; 6] = [
    "sh",
    "bash",
    "/bin/sh",
    "/bin/bash",
    "/usr/bin/sh",
    "/usr/bin/bash",
];
/// Uncommented source lines after a builder's head that belong to its chain.
const CHAIN_WINDOW_LINES: usize = 10;
/// The allowlist kind of a builder whose child is grouped elsewhere.
const ALLOWLIST_KIND: &str = "background_child";
/// Built with `concat!` so this file never reads as a builder head itself.
const BUILDER: &str = concat!("Command::", "new(");
const OWN_PROCESS_GROUP: &str = ".process_group(0)";

/// `(head line, first backgrounding literal)` for every shell builder whose
/// window holds a literal with a lone `&` and no `.process_group(0)`.
fn background_child_findings(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<(usize, &str)> = uncommented_lines(source).collect();
    let mut findings = Vec::new();
    for (position, &(head, head_line)) in lines.iter().enumerate() {
        if !is_shell_head(head_line) {
            continue;
        }
        let window = chain_window(&lines[position..]);
        if window
            .iter()
            .any(|line| code_text(line).contains(OWN_PROCESS_GROUP))
        {
            continue;
        }
        let backgrounding = window
            .iter()
            .flat_map(|line| string_literals(line))
            .find(|literal| backgrounds(literal));
        if let Some(literal) = backgrounding {
            findings.push((head, literal));
        }
    }
    findings
}

fn is_shell_head(line: &str) -> bool {
    line.match_indices(BUILDER).any(|(index, _)| {
        let rest = &line[index + BUILDER.len()..];
        SHELLS
            .iter()
            .any(|shell| rest.starts_with(&format!("\"{shell}\")")))
    })
}

/// The head line (`lines[0]`) plus up to `CHAIN_WINDOW_LINES` uncommented
/// lines after it, stopping before the next builder. Comment lines are
/// already gone from `lines`, so they do not use up the window.
fn chain_window<'a>(lines: &[(usize, &'a str)]) -> Vec<&'a str> {
    let following = lines[1..]
        .iter()
        .take(CHAIN_WINDOW_LINES)
        .map(|&(_, line)| line)
        .take_while(|line| !line.contains(BUILDER));
    std::iter::once(lines[0].1).chain(following).collect()
}

/// The one-line string literals of `line`, as written in the source: plain
/// `"…"` with its escapes kept, raw `r"…"` and `r#"…"#`. Char literals are
/// skipped so `'"'` opens no string; an unterminated literal ends the line.
fn string_literals(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut literals = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let next = match chars[index] {
            '"' => plain_literal(&chars, index),
            'r' if raw_hashes(&chars, index).is_some() => raw_literal(&chars, index),
            '\'' => Some((None, char_literal_end(&chars, index))),
            _ => Some((None, index + 1)),
        };
        let Some((literal, end)) = next else {
            break;
        };
        literals.extend(literal);
        index = end;
    }
    literals
}

/// The code of `line`: its text outside string and char literals, up to a
/// `//` that starts outside a literal. An unterminated literal ends the code.
fn code_text(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut code = String::new();
    let mut index = 0;
    while index < chars.len() {
        let end = match chars[index] {
            '/' if chars.get(index + 1) == Some(&'/') => break,
            '"' => plain_literal(&chars, index).map(|(_, end)| end),
            'r' if raw_hashes(&chars, index).is_some() => {
                raw_literal(&chars, index).map(|(_, end)| end)
            }
            '\'' => Some(char_literal_end(&chars, index)),
            other => {
                code.push(other);
                Some(index + 1)
            }
        };
        let Some(end) = end else {
            break;
        };
        index = end;
    }
    code
}

type Scanned = Option<(Option<String>, usize)>;

fn plain_literal(chars: &[char], open: usize) -> Scanned {
    let mut index = open + 1;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 2,
            '"' => return Some((Some(chars[open + 1..index].iter().collect()), index + 1)),
            _ => index += 1,
        }
    }
    None
}

/// The `#` count of a raw literal opening at `index`, when one does.
fn raw_hashes(chars: &[char], index: usize) -> Option<usize> {
    let preceded_by_identifier = index
        .checked_sub(1)
        .is_some_and(|before| chars[before].is_alphanumeric() || chars[before] == '_');
    if preceded_by_identifier {
        return None;
    }
    let hashes = chars[index + 1..].iter().take_while(|&&c| c == '#').count();
    (chars.get(index + 1 + hashes) == Some(&'"')).then_some(hashes)
}

fn raw_literal(chars: &[char], open: usize) -> Scanned {
    let hashes = raw_hashes(chars, open)?;
    let start = open + hashes + 2;
    let closes = |at: usize| {
        chars[at] == '"' && (1..=hashes).all(|offset| chars.get(at + offset) == Some(&'#'))
    };
    let close = (start..chars.len()).find(|&at| closes(at))?;
    Some((
        Some(chars[start..close].iter().collect()),
        close + hashes + 1,
    ))
}

/// The index after a char literal opening at `open`, or after the quote of a
/// lifetime. After a backslash the escaped character is skipped, so `'\''`,
/// `'\\'`, `'\n'` and `'\u{..}'` each end at their own closing quote.
fn char_literal_end(chars: &[char], open: usize) -> usize {
    if chars.get(open + 1) == Some(&'\\') {
        return (open + 3..chars.len())
            .find(|&at| chars[at] == '\'')
            .map_or(open + 1, |close| close + 1);
    }
    if chars.get(open + 2) == Some(&'\'') {
        return open + 3;
    }
    open + 1
}

/// A lone `&`: not beside another `&`, not after `>` or `<` (`2>&1`, `<&0`)
/// and not before `>` (`&>/dev/null`).
fn backgrounds(literal: &str) -> bool {
    let chars: Vec<char> = literal.chars().collect();
    chars.iter().enumerate().any(|(index, &c)| {
        let before = index.checked_sub(1).map(|at| chars[at]);
        c == '&'
            && !matches!(before, Some('&' | '>' | '<'))
            && !matches!(chars.get(index + 1), Some('&' | '>'))
    })
}

fn finding_message(relative: &str, line: usize, literal: &str) -> String {
    format!(
        "{relative}:{line}: a shell fixture backgrounds a child with no .process_group(0) on its builder: {literal}"
    )
}

fn allowlist_token(relative: &str, literal: &str) -> String {
    format!("{relative}: {literal}")
}

/// `(path relative to the workspace, head line, literal)` for every Rust file
/// under `crates/`.
fn workspace_findings() -> Vec<(String, usize, String)> {
    let root = workspace_root();
    let paths = rust_file_paths();
    assert!(!paths.is_empty(), "the walker must find Rust sources");
    paths
        .into_iter()
        .flat_map(|path| {
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            let relative = path
                .strip_prefix(&root)
                .expect("a Rust source must live under the workspace")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            background_child_findings(&source)
                .into_iter()
                .map(move |(line, literal)| (relative.clone(), line, literal))
        })
        .collect()
}

#[test]
fn no_shell_fixture_backgrounds_a_child_outside_its_own_process_group() {
    let allowlist = load_allowlist();
    let allowed = allowlisted_tokens(&allowlist, ALLOWLIST_KIND);
    let unexplained: Vec<String> = workspace_findings()
        .into_iter()
        .filter(|(relative, _, literal)| {
            !allowed.contains(&allowlist_token(relative, literal).as_str())
        })
        .map(|(relative, line, literal)| finding_message(&relative, line, &literal))
        .collect();
    assert!(
        unexplained.is_empty(),
        "{}\nAdd .process_group(0) to each builder, or allowlist the token \
         `<relative path>: <literal>` in doc-check-allowlist.toml under kind \
         `{ALLOWLIST_KIND}` with the reason its child is grouped elsewhere.",
        unexplained.join("\n")
    );
}

/// The 999.47 fixture's script line in `agent.rs`, as written in the source.
const FIXTURE_SCRIPT_LINE: &str = r#"            .arg("trap 'kill \"$child\"; exit 0' TERM INT; sleep 30 & child=$!; wait \"$child\"")"#;
const FIXTURE_SCRIPT: &str =
    r#"trap 'kill \"$child\"; exit 0' TERM INT; sleep 30 & child=$!; wait \"$child\""#;

/// The 999.47 fixture with its builder head on line 3; `grouped` adds the
/// `.process_group(0)` f5f5460 gave it.
fn planted_999_47_fixture(grouped: bool) -> String {
    let mut lines = vec![
        "#[test]",
        "fn planted() {",
        concat!(
            "    let mut child = std::process::",
            "Command::",
            "new(\"sh\")"
        ),
        "        .arg(\"-c\")",
        FIXTURE_SCRIPT_LINE,
    ];
    if grouped {
        lines.push("        .process_group(0)");
    }
    lines.extend(["        .spawn();", "}"]);
    lines.join("\n")
}

/// A `sh -c <script>` builder with no `.process_group(0)`.
fn planted_shell_script(script: &str) -> String {
    planted_builder_of("sh", script)
}

/// A `<shell> -c <script>` builder with no `.process_group(0)`, its head on
/// line 1.
fn planted_builder_of(shell: &str, script: &str) -> String {
    [
        format!(
            concat!("    let mut command = ", "Command::", "new(\"{}\");"),
            shell
        ),
        format!("    command.arg(\"-c\").arg(\"{script}\");"),
    ]
    .join("\n")
}

#[test]
fn the_fixture_before_f5f5460_is_reported_naming_its_file_and_line() {
    let findings = background_child_findings(&planted_999_47_fixture(false));
    assert_eq!(findings.len(), 1, "{findings:?}");
    let (line, literal) = &findings[0];
    let message = finding_message("planted.rs", *line, literal);
    assert!(message.starts_with("planted.rs:3: "), "{message}");
    assert!(message.ends_with(FIXTURE_SCRIPT), "{message}");
}

#[test]
fn the_fixture_after_f5f5460_passes() {
    let findings = background_child_findings(&planted_999_47_fixture(true));
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_script_joined_by_double_ampersand_is_not_a_background() {
    let findings = background_child_findings(&planted_shell_script("true && sleep 1"));
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_redirect_ampersand_is_not_a_background() {
    let script = "echo x >/dev/null 2>&1; cat <&0 &>/dev/null";
    let findings = background_child_findings(&planted_shell_script(script));
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_builder_of_an_absolute_shell_path_is_reported() {
    for shell in ["/bin/bash", "/usr/bin/sh", "/usr/bin/bash"] {
        let findings = background_child_findings(&planted_builder_of(shell, "sleep 30 &"));
        assert_eq!(
            findings,
            vec![(1, "sleep 30 &".to_owned())],
            "a builder of {shell} that backgrounds a child must be reported"
        );
    }
}

#[test]
fn comment_lines_do_not_use_up_the_chain_window() {
    let mut lines = vec![
        concat!(
            "    let mut command = std::process::",
            "Command::",
            "new(\"sh\")"
        )
        .to_owned(),
    ];
    lines.extend((0..CHAIN_WINDOW_LINES).map(|_| "        // comment".to_owned()));
    lines.extend([
        "        .arg(\"-c\")".to_owned(),
        "        .arg(\"sleep 30 &\");".to_owned(),
    ]);
    let findings = background_child_findings(&lines.join("\n"));
    assert_eq!(
        findings,
        vec![(1, "sleep 30 &".to_owned())],
        "comment lines must not push the script out of the builder's window"
    );
}

/// A `sh` builder head on line 1 followed by `script_line`.
fn planted_sh_builder_with(script_line: &str) -> String {
    [
        concat!("    let mut command = ", "Command::", "new(\"sh\");"),
        script_line,
    ]
    .join("\n")
}

#[test]
fn a_process_group_call_in_a_trailing_comment_does_not_silence_the_scan() {
    let findings = background_child_findings(&planted_sh_builder_with(
        r#"    command.arg("-c").arg("sleep 30 &"); // .process_group(0) is set by the caller"#,
    ));
    assert_eq!(
        findings,
        vec![(1, "sleep 30 &".to_owned())],
        "a .process_group(0) inside a comment must not count as the builder's own"
    );
}

#[test]
fn a_quote_char_literal_does_not_hide_the_script_literal() {
    let findings = background_child_findings(&planted_sh_builder_with(
        r#"    command.arg(['\'','"'].len().to_string()).arg("sleep 30 &");"#,
    ));
    assert_eq!(
        findings,
        vec![(1, "sleep 30 &".to_owned())],
        "a '\\'' char literal must end at its own closing quote"
    );
}

#[test]
fn every_background_child_allowlist_entry_matches_a_finding() {
    let found: Vec<String> = workspace_findings()
        .iter()
        .map(|(relative, _, literal)| allowlist_token(relative, literal))
        .collect();
    let allowlist = load_allowlist();
    let stale: Vec<&str> = allowlisted_tokens(&allowlist, ALLOWLIST_KIND)
        .into_iter()
        .filter(|token| !found.iter().any(|finding| finding == token))
        .collect();
    assert!(
        stale.is_empty(),
        "stale `{ALLOWLIST_KIND}` allowlist entries match no finding of the scan: {stale:?}"
    );
}
