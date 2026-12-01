//! Replays of recorded Claude streams through the live class logic (D-14).
//!
//! Each fixture under `tests/fixtures/idle-replay/` is a scrubbed stream with
//! the offset each line arrived at, written by Plan 02's tool
//! (`.planning/phases/54.2-per-class-idle-budgets/tools/scrub-idle-trial.py`).
//! Its header carries the kill text that tool's own model, which shares no code
//! with this crate, expects when the stream is cut before its closing line and
//! left silent. The replays here drive [`CloseRule::observe_at`],
//! [`CloseRule::budget_in_force`] and [`judge_wake`], the calls
//! `drive_stream_io` makes, on a fake clock at those offsets.
//!
//! Expectations come only from that tool. A failing replay is traced to the
//! implementation that departs from the contract, never fixed by editing a
//! header or an offset.

use super::{IdleBudgets, IdleKill, Wake, judge_wake};
use crate::monitor::{CloseRule, DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS, IDLE_TIMEOUT_FLOOR_SECS};
use crate::state::AgentKind;
use serde::Deserialize;
use std::time::Duration;

/// The line an unparseable fixture line replays as: not JSON, so it changes no
/// tracked state, and it still restarts the silence.
const UNPARSEABLE_LINE: &str = "unparseable stream line";

/// The fixture directory, for the census and the default test.
const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/idle-replay");

/// How many fixtures Plan 02 committed.
const FIXTURE_COUNT: usize = 19;

/// A fixture's first line.
#[derive(Debug, Deserialize)]
struct Header {
    /// 1-based index over the event lines of the line that closes the item the
    /// control leaves open.
    closing_line: usize,
    /// The short budget the header's expectations were computed at.
    short_secs: u64,
    /// The kill text of the control, from Plan 02's model.
    expect_kill_text: String,
    /// The lowest short budget, in ms, at which the full stream survives.
    min_surviving_short_ms: u64,
    /// Whether a top-level result marker precedes the cut. When it does,
    /// production's close rule would have closed stdin and the control's kill
    /// is not one production would make.
    marker_before_cut: bool,
}

/// One event line as the fixture stores it.
#[derive(Debug, Deserialize)]
struct EventLine {
    at_ms: u64,
    #[serde(default)]
    event: Option<serde_json::Value>,
    #[serde(default)]
    unparseable: bool,
}

/// A loaded fixture: its header and its lines with their offsets.
#[derive(Debug)]
struct Fixture {
    header: Header,
    events: Vec<(Duration, String)>,
}

/// Parse a fixture. Lines with equal offsets keep file order; an offset below
/// the previous one is refused, naming the fixture and its 1-based file line.
fn load(name: &str, text: &str) -> Fixture {
    let mut lines = text.lines();
    let header_line = lines
        .next()
        .unwrap_or_else(|| panic!("fixture {name}: no header line"));
    let header: Header = serde_json::from_str(header_line)
        .unwrap_or_else(|error| panic!("fixture {name}: header: {error}"));
    let mut events = Vec::new();
    let mut previous = Duration::ZERO;
    for (index, raw) in lines.enumerate() {
        let file_line = index + 2;
        let line: EventLine = serde_json::from_str(raw)
            .unwrap_or_else(|error| panic!("fixture {name}: line {file_line}: {error}"));
        let at = Duration::from_millis(line.at_ms);
        assert!(
            at >= previous,
            "fixture {name}: offset goes backwards at line {file_line}"
        );
        previous = at;
        let text = match (line.event, line.unparseable) {
            (Some(event), false) => serde_json::to_string(&event)
                .unwrap_or_else(|error| panic!("fixture {name}: line {file_line}: {error}")),
            (None, true) => UNPARSEABLE_LINE.to_string(),
            _ => panic!("fixture {name}: line {file_line} is neither an event nor unparseable"),
        };
        events.push((at, text));
    }
    Fixture { header, events }
}

/// Replay `events` through `rule` on a fake clock and return the first kill.
///
/// Before each line the budget in force after the previous line judges the
/// gap: a line strictly before its deadline counts and restarts the window, a
/// line at its deadline comes too late (`judge_wake`'s `>=`, review #9). With
/// `then_silent`, the stream then stays silent and the budget in force after
/// its last line kills it; without it, a stream that reaches its end survives.
///
/// It does not model the close rule: the scrub drops the result text, and
/// Plan 02's model judges every gap the same way. The controls stay kills
/// production would make because each asserts its header's
/// `marker_before_cut` is false.
fn replay(
    mut rule: CloseRule,
    budgets: &IdleBudgets,
    events: &[(Duration, String)],
    then_silent: bool,
) -> Option<IdleKill> {
    let mut last = Duration::ZERO;
    for (at, line) in events {
        let budget = rule.budget_in_force(budgets);
        if at.saturating_sub(last) >= budget.limit {
            return Some(judge_wake_kill(&budget, last));
        }
        rule.observe_at(line, *at);
        last = *at;
    }
    then_silent.then(|| judge_wake_kill(&rule.budget_in_force(budgets), last))
}

/// The kill [`judge_wake`] decides when the silence since `last` reaches the
/// budget in force, with no question gate open.
fn judge_wake_kill(budget: &super::Budget, last: Duration) -> IdleKill {
    match judge_wake(budget, None, budget.limit, last + budget.limit) {
        Wake::Kill(kill) => kill,
        Wake::Wait(wait) => panic!("a silence of the full budget waited {wait:?} more"),
    }
}

/// The budgets at Claude's default short budget.
fn default_budgets() -> IdleBudgets {
    IdleBudgets::new(Duration::from_secs(DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS))
}

/// The full stream survives at the default short budget.
fn assert_survives(name: &str, text: &str) {
    let fixture = load(name, text);
    let kill = replay(
        CloseRule::for_agent(AgentKind::Claude),
        &default_budgets(),
        &fixture.events,
        false,
    );
    assert_eq!(
        kill.map(|kill| kill.text()),
        None,
        "fixture {name} was killed replaying its full stream"
    );
}

/// The stream cut before its closing line and left silent is killed with the
/// text Plan 02's model expected.
fn assert_control(name: &str, text: &str) {
    let fixture = load(name, text);
    let header = &fixture.header;
    assert!(
        !header.marker_before_cut,
        "fixture {name}: a result marker precedes the cut, so production's close rule \
         would have reaped it and the control claims a kill production never makes"
    );
    assert_eq!(
        header.short_secs, DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS,
        "fixture {name}: expectations were computed at another short budget"
    );
    let cut = &fixture.events[..header.closing_line - 1];
    let kill = replay(
        CloseRule::for_agent(AgentKind::Claude),
        &default_budgets(),
        cut,
        true,
    );
    let actual = kill.map(|kill| kill.text());
    assert_eq!(
        actual.as_deref(),
        Some(header.expect_kill_text.as_str()),
        "fixture {name}: control kill text\n  replayed: {actual:?}\n  expected: {:?}",
        header.expect_kill_text
    );
}

/// One fixture's replay pair: its full stream survives, and its control is
/// killed at its class budget.
macro_rules! replay_pair {
    ($name:ident) => {
        mod $name {
            const FIXTURE: &str = include_str!(concat!(
                "../../../tests/fixtures/idle-replay/",
                stringify!($name),
                ".jsonl"
            ));

            #[test]
            fn survives() {
                super::assert_survives(stringify!($name), FIXTURE);
            }

            #[test]
            fn cut_before_its_closing_line_is_killed_at_its_class_budget() {
                super::assert_control(stringify!($name), FIXTURE);
            }
        }
    };
}

// DERIVED, not a live capture: the Phase 54 Code stage's stdout (#352). Its
// offsets are derived from the assistant/user timestamps (an untimestamped line
// takes the previous offset), and source line 1801, the `task_notification`
// stopped that the kill itself caused, is dropped. The header's `derived_note`
// says the same.
replay_pair!(phase54_kill);
replay_pair!(t1_fg_bash_no_timeout);
replay_pair!(t1b_fg_bash_declared);
replay_pair!(t2_fg_subagent_bash);
replay_pair!(t3_bg_subagent_bash);
replay_pair!(t4_hook_sleep);
replay_pair!(t9_slow_mcp);
replay_pair!(t10_long_thinking);
replay_pair!(t10b_long_thinking_opus);
replay_pair!(t11a_compact_fill);
replay_pair!(t11b_compact);
replay_pair!(t12_overload);
replay_pair!(t13_slow_webfetch);
replay_pair!(t14_nested_subagent);
replay_pair!(t15_main_long_write);
replay_pair!(t16_sub_long_write);
replay_pair!(t17_main_long_write_partial);
replay_pair!(t18_sub_async_long_write);
replay_pair!(t19_sub_async_long_write_partial);

/// `source` with its `/* … */` blocks and `//` line comments removed.
fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while !rest.is_empty() {
        let block = rest.find("/*");
        let line = rest.find("//");
        match (block, line) {
            (Some(start), line) if line.is_none_or(|line| start < line) => {
                out.push_str(&rest[..start]);
                rest = rest[start + 2..]
                    .find("*/")
                    .map_or("", |end| &rest[start + 2 + end + 2..]);
            }
            (_, Some(start)) => {
                out.push_str(&rest[..start]);
                rest = rest[start..]
                    .find('\n')
                    .map_or("", |end| &rest[start + end..]);
            }
            (_, None) => {
                out.push_str(rest);
                rest = "";
            }
        }
    }
    out
}

/// The stems with no `replay_pair!(<stem>)` invocation in `source` once its
/// comments are stripped.
fn cases_missing_pairs(stems: &[String], source: &str) -> Vec<String> {
    let code = strip_comments(source);
    stems
        .iter()
        .filter(|stem| !code.contains(&format!("replay_pair!({stem})")))
        .cloned()
        .collect()
}

/// The `.jsonl` stems in the fixture directory, sorted.
fn fixture_stems() -> Vec<String> {
    let mut stems: Vec<String> = std::fs::read_dir(FIXTURE_DIR)
        .unwrap_or_else(|error| panic!("{FIXTURE_DIR}: {error}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("{FIXTURE_DIR}: {error}"))
                .path()
        })
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_else(|| panic!("{}: stem is not UTF-8", path.display()))
                .to_string()
        })
        .collect();
    stems.sort();
    stems
}

/// Every fixture in the directory, loaded.
fn corpus() -> Vec<(String, Fixture)> {
    fixture_stems()
        .into_iter()
        .map(|stem| {
            let path = format!("{FIXTURE_DIR}/{stem}.jsonl");
            let text =
                std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
            let fixture = load(&stem, &text);
            (stem, fixture)
        })
        .collect()
}

/// An init line shaped like the one the CLI writes first.
const INIT_LINE: &str = r#"{"type":"system","subtype":"init","cwd":"/tmp/work","session_id":"s-1","tools":["Task","Bash"],"uuid":"u-init"}"#;

/// An assistant line carrying only text.
const ASSISTANT_TEXT_LINE: &str =
    r#"{"type":"assistant","message":{"content":[{"type":"text","text":"working"}]}}"#;

fn claude_at(short_secs: u64) -> (CloseRule, IdleBudgets) {
    (
        CloseRule::for_agent(AgentKind::Claude),
        IdleBudgets::new(Duration::from_secs(short_secs)),
    )
}

#[test]
fn the_phase_54_kill_under_one_120s_window_is_killed() {
    let fixture = load(
        "phase54_kill",
        include_str!("../../../tests/fixtures/idle-replay/phase54_kill.jsonl"),
    );
    let kill = replay(
        CloseRule::for_agent(AgentKind::Antigravity),
        &IdleBudgets::new(Duration::from_secs(120)),
        &fixture.events,
        false,
    );
    assert_eq!(
        kill.map(|kill| kill.text()).as_deref(),
        Some("single window budget 120s, silent 120s, nothing open")
    );
}

#[test]
fn an_empty_stream_is_killed_at_the_short_budget_with_nothing_open() {
    let (rule, budgets) = claude_at(DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS);
    let kill = replay(rule, &budgets, &[], true);
    assert_eq!(
        kill.map(|kill| kill.text()),
        Some(format!(
            "short budget {DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS}s, \
             silent {DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS}s, nothing open"
        ))
    );
}

#[test]
#[should_panic(expected = "offset goes backwards")]
fn a_fixture_whose_offsets_go_backwards_is_refused() {
    let planted = concat!(
        r#"{"fixture":"planted","closing_line":1,"short_secs":120,"expect_kill_text":"x","min_surviving_short_ms":0,"marker_before_cut":false}"#,
        "\n",
        r#"{"at_ms":5000,"event":{"type":"system","subtype":"init"}}"#,
        "\n",
        r#"{"at_ms":4999,"event":{"type":"system","subtype":"init"}}"#,
        "\n",
    );
    load("planted", planted);
}

#[test]
fn a_line_one_millisecond_before_its_deadline_resets_the_window() {
    let (rule, budgets) = claude_at(120);
    let events = [
        (Duration::ZERO, INIT_LINE.to_string()),
        (
            Duration::from_millis(119_999),
            ASSISTANT_TEXT_LINE.to_string(),
        ),
        (
            Duration::from_millis(239_998),
            ASSISTANT_TEXT_LINE.to_string(),
        ),
    ];
    let kill = replay(rule, &budgets, &events, false);
    assert_eq!(kill.map(|kill| kill.text()), None);
}

#[test]
fn a_line_at_its_deadline_comes_too_late() {
    let (rule, budgets) = claude_at(120);
    let events = [
        (Duration::ZERO, INIT_LINE.to_string()),
        (Duration::from_secs(120), ASSISTANT_TEXT_LINE.to_string()),
    ];
    let kill = replay(rule, &budgets, &events, false);
    assert_eq!(
        kill.map(|kill| kill.text()).as_deref(),
        Some("short budget 120s, silent 120s, nothing open")
    );
}

#[test]
fn every_fixture_has_a_replay_pair() {
    let stems = fixture_stems();
    assert_eq!(stems.len(), FIXTURE_COUNT, "fixture stems: {stems:?}");
    assert_eq!(
        cases_missing_pairs(&stems, include_str!("replay.rs")),
        Vec::<String>::new()
    );
}

#[test]
fn the_census_names_a_fixture_without_a_replay_pair() {
    let mut stems = fixture_stems();
    stems.push("t99_planted".to_string());
    assert_eq!(
        cases_missing_pairs(&stems, include_str!("replay.rs")),
        vec!["t99_planted".to_string()]
    );
}

#[test]
fn a_commented_out_replay_pair_does_not_count() {
    let source = "// replay_pair!(t99_planted);\n/* replay_pair!(t99_planted); */\n";
    assert_eq!(
        cases_missing_pairs(&["t99_planted".to_string()], source),
        vec!["t99_planted".to_string()]
    );
}

#[test]
fn the_claude_default_is_the_lowest_short_budget_every_replay_survives() {
    let default = DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS;
    let floor = IDLE_TIMEOUT_FLOOR_SECS;
    assert!(
        default >= floor,
        "default {default}s is below the {floor}s floor"
    );
    let corpus = corpus();
    assert_eq!(corpus.len(), FIXTURE_COUNT);
    for (name, fixture) in &corpus {
        let (rule, budgets) = claude_at(default);
        let kill = replay(rule, &budgets, &fixture.events, false);
        assert_eq!(
            kill.map(|kill| kill.text()),
            None,
            "fixture {name} is killed at the {default}s default"
        );
    }
    if default > floor {
        let below = default - 1;
        let kills: Vec<String> = corpus
            .iter()
            .filter_map(|(_, fixture)| {
                let (rule, budgets) = claude_at(below);
                replay(rule, &budgets, &fixture.events, false).map(|kill| kill.text())
            })
            .collect();
        let prefix = format!("short budget {below}s, silent {below}s, ");
        assert!(
            kills.iter().any(|text| text.starts_with(&prefix)),
            "no replay is killed at {below}s, so {default}s is not the lowest surviving \
             short budget; kills: {kills:?}"
        );
    } else {
        let needed = corpus
            .iter()
            .map(|(_, fixture)| fixture.header.min_surviving_short_ms)
            .max()
            .unwrap_or(0);
        assert!(
            needed <= floor * 1000,
            "Plan 02's corpus needs a short budget of {needed} ms, above the {floor}s floor"
        );
    }
}
