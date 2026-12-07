//! End-to-end tests of operator standing answers in `devflow __ask` (#379):
//! a `[[standing_answer]]` rule in `devflow.toml` answers a matching question
//! before auto-answer and without a gate, recorded as `rule:<name>`.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and a
//! server that may score a question gets `TYPESAFE_BASE_URL` pointing at a
//! [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture, AskOverrides};
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The id of the `devflow_ask` call in these tests.
const CALL_ID: u64 = 3;

/// The bearer key the fake is sent; not a real key.
const TEST_KEY: &str = "test-key-not-secret";

/// The model every auto-answer table configures and every fake answers as.
const MODEL: &str = "jev-1.14.0";

/// How long a reply that must come is waited for.
const REPLY_WAIT: Duration = Duration::from_secs(30);

/// The operator's rule from #379.
const RESEARCH_FIRST: &str = "[[standing_answer]]\nname = \"research-first\"\n\
     question_prefix = \"Research before planning\"\nrecommended = \"research\"\n";

/// The question the rule is for, as GSD asks it.
const RESEARCH_QUESTION: &str = "Research before planning? This phase has no research yet.";

/// `[auto_answer]` on, both thresholds at their defaults' side of 0.99.
const AUTO_ANSWER_ON: &str = "[auto_answer]\nenabled = true\nthreshold = 0.9\n\
     pre_check_threshold = 0.9\nmodel = \"jev-1.14.0\"\ntimeout_secs = 2\naudit_rate = 0\n";

/// An ask fixture at Code whose `devflow.toml` is `toml`.
fn rules_fixture(toml: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(fixture.root().join("devflow.toml"), toml)
        .expect("write the fixture's devflow.toml");
    fixture
}

/// The server environment that sends Jev requests to `base_url`.
fn jev_env(base_url: &str) -> Vec<(String, String)> {
    vec![
        ("TYPESAFE_BASE_URL".to_string(), base_url.to_string()),
        ("TYPESAFE_API_KEY".to_string(), TEST_KEY.to_string()),
    ]
}

/// A handshaken `devflow __ask` for `fixture` with `overrides`.
fn client_with(fixture: &AskFixture, overrides: AskOverrides) -> AskClient {
    let mut client = AskClient::spawn_with(fixture, overrides);
    client.handshake();
    client
}

/// A handshaken `devflow __ask` for `fixture` whose Jev is `fake`.
fn client_with_jev(fixture: &AskFixture, fake: &FakeJev) -> AskClient {
    client_with(
        fixture,
        AskOverrides {
            env: jev_env(&fake.url()),
            ..AskOverrides::default()
        },
    )
}

/// A fake Jev that picks `choice` of `research`/`skip` at accept 0.99 and
/// probability 0.99, above both thresholds.
fn jev_deciding(choice: &str) -> FakeJev {
    let other = if choice == "research" {
        "skip"
    } else {
        "research"
    };
    FakeJev::serve(vec![FakeReply::json(jev_answer(
        MODEL,
        0.99,
        choice,
        &[(choice, 0.99), (other, 0.01)],
    ))])
}

/// Ask `question` of `kind` under `id`, offering `options` (each id its own
/// label) and recommending `recommended`.
fn ask_with(
    client: &mut AskClient,
    id: u64,
    kind: &str,
    question: &str,
    options: &[&str],
    recommended: Option<&str>,
) {
    let options: Vec<Value> = options
        .iter()
        .map(|option| json!({ "id": option, "label": option }))
        .collect();
    let mut arguments = json!({ "question": question, "options": options, "kind": kind });
    if let Some(recommended) = recommended {
        arguments["recommended"] = json!(recommended);
    }
    client.request(
        id,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": arguments }),
    );
}

/// Ask the research question as a `decision` recommending `recommended`.
fn ask_research(client: &mut AskClient, id: u64, recommended: Option<&str>) {
    ask_with(
        client,
        id,
        "decision",
        RESEARCH_QUESTION,
        &["research", "skip"],
        recommended,
    );
}

/// The reply to `id`, which must come.
fn reply(client: &AskClient, id: u64) -> Value {
    client
        .reply(id, REPLY_WAIT)
        .unwrap_or_else(|| panic!("no reply to call {id}"))
}

/// Assert `reply` was answered by the research-first rule with `research`.
fn assert_rule_answered(reply: &Value) {
    let result = &reply["result"];
    assert_ne!(result["isError"], true, "{reply}");
    assert_eq!(
        result["structuredContent"]["answered_by"], "rule:research-first",
        "{reply}"
    );
    assert_eq!(
        result["structuredContent"]["answer"]["option_id"], "research",
        "{reply}"
    );
}

/// Assert no rule answer was recorded in `fixture`'s log.
fn assert_no_rule_answer(fixture: &AskFixture) {
    let answered = fixture.events_named("question_answered");
    assert!(
        answered.is_empty(),
        "a question was answered: {answered:#?}"
    );
    let asked = fixture.events_named("question_asked");
    assert!(
        asked
            .iter()
            .all(|line| line.get("standing_answer").is_none()),
        "a question_asked carries a standing answer: {asked:#?}"
    );
}

#[test]
fn a_matching_question_is_answered_by_the_rule_without_a_gate() {
    let fixture = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&fixture, AskOverrides::default());

    ask_research(&mut client, CALL_ID, Some("research"));

    let reply = reply(&client, CALL_ID);
    assert_rule_answered(&reply);
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        text.contains("standing answer `research-first`"),
        "the reply names the standing answer: {text}"
    );
    assert!(
        !text.contains("The operator chose"),
        "the reply credits the operator: {text}"
    );
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked.len(), 1, "one question_asked: {asked:#?}");
    assert_eq!(asked[0]["standing_answer"]["name"], "research-first");
    assert_eq!(asked[0]["standing_answer"]["option_id"], "research");
    assert!(
        asked[0].get("gate_id").is_none(),
        "a gate id was recorded: {}",
        asked[0]
    );
    let answered = fixture.events_named("question_answered");
    assert_eq!(answered.len(), 1, "one question_answered: {answered:#?}");
    assert_eq!(answered[0]["policy"], "standing_answer", "{answered:#?}");
    assert_eq!(
        answered[0]["answered_by"], "rule:research-first",
        "{answered:#?}"
    );
}

#[test]
fn a_rule_answer_records_nothing_for_a_stopped_run() {
    let stopped = rules_fixture(RESEARCH_FIRST);
    stopped.edit_state(|state| state.stopped = true);
    let mut client = client_with(&stopped, AskOverrides::default());

    ask_research(&mut client, CALL_ID, Some("research"));

    let ended = reply(&client, CALL_ID);
    assert!(
        ended["result"]["structuredContent"]
            .get("answered_by")
            .is_none(),
        "a stopped run got an answer: {ended}"
    );
    assert_no_rule_answer(&stopped);

    let live = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&live, AskOverrides::default());
    ask_research(&mut client, CALL_ID, Some("research"));
    assert_rule_answered(&reply(&client, CALL_ID));
}

#[test]
fn a_rule_answer_records_nothing_past_its_deadline() {
    let fixture = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(
        &fixture,
        AskOverrides {
            timeout_secs: Some(0),
            ..AskOverrides::default()
        },
    );

    ask_research(&mut client, CALL_ID, Some("research"));

    let ended = reply(&client, CALL_ID);
    assert!(
        ended["result"]["structuredContent"]
            .get("answered_by")
            .is_none(),
        "an expired call got an answer: {ended}"
    );
    assert_no_rule_answer(&fixture);
    assert!(!fixture.gate_path().exists(), "a gate file was written");

    let live = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&live, AskOverrides::default());
    ask_research(&mut client, CALL_ID, Some("research"));
    assert_rule_answered(&reply(&client, CALL_ID));
}

#[test]
fn a_rule_answer_that_cannot_be_recorded_goes_to_the_gate_not_to_jev() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"));
    let fake = jev_deciding("research");
    let mut client = client_with_jev(&fixture, &fake);
    let events = devflow_core::events::events_path(fixture.root());
    if events.exists() {
        std::fs::remove_file(&events).expect("remove the event log");
    }
    std::fs::create_dir_all(&events).expect("make the event log a directory");

    ask_research(&mut client, CALL_ID, Some("research"));

    fixture.wait_for_gate_id();
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

/// Two rules for the research question naming different options.
const CONFLICTING: &str = "[[standing_answer]]\nname = \"a\"\n\
     question_prefix = \"Research before planning\"\noption = \"research\"\n\n\
     [[standing_answer]]\nname = \"b\"\n\
     question_prefix = \"Research before planning\"\noption = \"skip\"\n";

/// A question no rule here matches.
const UNRULED_QUESTION: &str = "Should the plan research first?";

/// The id of a second `devflow_ask` call.
const SECOND_ID: u64 = 4;

/// The id of a third `devflow_ask` call.
const THIRD_ID: u64 = 5;

/// The id of a ping.
const PING_ID: u64 = 6;

/// How long a reply that must not come is watched for.
const NO_REPLY_WATCH: Duration = Duration::from_secs(2);

/// The `standing_answer_skipped` events, waiting until `count` are logged.
fn wait_for_skips(fixture: &AskFixture, count: usize) -> Vec<Value> {
    let started = Instant::now();
    loop {
        let skips = fixture.events_named("standing_answer_skipped");
        if skips.len() >= count || started.elapsed() >= REPLY_WAIT {
            return skips;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The log position of `event` for `question_id`.
fn position(fixture: &AskFixture, event: &str, question_id: &Value) -> usize {
    fixture
        .events()
        .iter()
        .position(|line| line["event"] == event && line["question_id"] == *question_id)
        .unwrap_or_else(|| panic!("no {event} for question {question_id}"))
}

/// Assert `skip` records `reason` for `rules` and follows its question's
/// `question_asked` in the log.
fn assert_skip(fixture: &AskFixture, skip: &Value, reason: &str, rules: &[&str]) {
    assert_eq!(skip["reason"], reason, "{skip}");
    assert_eq!(skip["rules"], json!(rules), "{skip}");
    let question_id = &skip["question_id"];
    assert!(
        position(fixture, "question_asked", question_id)
            < position(fixture, "standing_answer_skipped", question_id),
        "the skip precedes its question_asked: {:#?}",
        fixture.events()
    );
}

#[test]
fn the_same_question_recommending_skip_reaches_the_operator() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"));
    let fake = jev_deciding("skip");
    let mut client = client_with_jev(&fixture, &fake);

    ask_research(&mut client, CALL_ID, Some("skip"));

    fixture.wait_for_gate_id();
    let skips = wait_for_skips(&fixture, 1);
    assert_eq!(fake.request_count(), 0, "Jev was asked");
    assert!(
        fixture.events_named("question_answered").is_empty(),
        "the question was answered"
    );
    assert_eq!(skips.len(), 1, "one standing_answer_skipped: {skips:#?}");
    assert_skip(
        &fixture,
        &skips[0],
        "recommendation_differs",
        &["research-first"],
    );
}

#[test]
fn with_the_same_jev_a_question_no_rule_matches_is_auto_answered() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"));
    let fake = jev_deciding("skip");
    let mut client = client_with_jev(&fixture, &fake);

    ask_with(
        &mut client,
        CALL_ID,
        "decision",
        UNRULED_QUESTION,
        &["research", "skip"],
        Some("skip"),
    );

    let reply = reply(&client, CALL_ID);
    let content = &reply["result"]["structuredContent"];
    assert_eq!(content["answered_by"], "auto:jev", "{reply}");
    assert_eq!(content["answer"]["option_id"], "skip", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
}

#[test]
fn a_non_matching_question_opens_a_gate() {
    let fixture = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&fixture, AskOverrides::default());

    ask_with(
        &mut client,
        CALL_ID,
        "decision",
        UNRULED_QUESTION,
        &["research", "skip"],
        Some("research"),
    );

    fixture.wait_for_gate_id();
    assert_no_rule_answer(&fixture);
}

#[test]
fn a_rule_answers_with_auto_answer_on_and_jev_is_not_asked() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"));
    let fake = jev_deciding("skip");
    let mut client = client_with_jev(&fixture, &fake);

    ask_research(&mut client, CALL_ID, Some("research"));

    assert_rule_answered(&reply(&client, CALL_ID));
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn a_rule_answers_with_auto_answer_off_for_the_run() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"));
    fixture.edit_state(|state| state.auto_answer_off = true);
    let fake = jev_deciding("skip");
    let mut client = client_with_jev(&fixture, &fake);

    ask_research(&mut client, CALL_ID, Some("research"));

    assert_rule_answered(&reply(&client, CALL_ID));
}

#[test]
fn a_blocking_human_question_is_never_answered_by_a_rule() {
    let fixture = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&fixture, AskOverrides::default());

    ask_with(
        &mut client,
        CALL_ID,
        "blocking-human",
        RESEARCH_QUESTION,
        &["research", "skip"],
        Some("research"),
    );

    fixture.wait_for_gate_id();
    assert_no_rule_answer(&fixture);
}

#[test]
fn conflicting_rules_send_the_question_to_a_gate_and_say_why() {
    let fixture = rules_fixture(CONFLICTING);
    let mut client = client_with(&fixture, AskOverrides::default());

    ask_research(&mut client, CALL_ID, Some("research"));

    fixture.wait_for_gate_id();
    let skips = wait_for_skips(&fixture, 1);
    assert_no_rule_answer(&fixture);
    assert_eq!(skips.len(), 1, "one standing_answer_skipped: {skips:#?}");
    assert_skip(&fixture, &skips[0], "conflict", &["a", "b"]);
}

#[test]
fn a_question_that_never_got_the_ask_lock_writes_no_skip_event() {
    let fixture = rules_fixture(CONFLICTING);
    let mut client = client_with(&fixture, AskOverrides::default());
    ask_with(
        &mut client,
        CALL_ID,
        "decision",
        UNRULED_QUESTION,
        &["research", "skip"],
        None,
    );
    let first = fixture.wait_for_gate_id();
    ask_research(&mut client, SECOND_ID, Some("research"));
    client.cancel(json!(SECOND_ID));
    // The reader handles lines in order: once the ping is answered, the cancel was read.
    client.request(PING_ID, "ping", json!({}));
    reply(&client, PING_ID);

    fixture
        .devflow()
        .args([
            "gate",
            "answer",
            "1",
            "--gate-id",
            &first,
            "--option",
            "skip",
        ])
        .output()
        .expect("run devflow gate answer");

    reply(&client, CALL_ID);
    assert!(
        client.reply(SECOND_ID, NO_REPLY_WATCH).is_none(),
        "a reply sent for the cancelled queued call"
    );
    assert!(
        fixture.events_named("standing_answer_skipped").is_empty(),
        "a skip for a question never asked: {:#?}",
        fixture.events()
    );
    assert_eq!(fixture.events_named("question_asked").len(), 1);

    ask_research(&mut client, THIRD_ID, Some("research"));
    fixture.wait_for_gate_id();
    let skips = wait_for_skips(&fixture, 1);
    assert_eq!(skips.len(), 1, "one standing_answer_skipped: {skips:#?}");
    assert_skip(&fixture, &skips[0], "conflict", &["a", "b"]);
}

#[test]
fn a_skipped_rule_is_recorded_after_the_auto_answer_it_led_to() {
    let fixture = rules_fixture(&format!("{AUTO_ANSWER_ON}\n{CONFLICTING}"));
    let fake = jev_deciding("research");
    let mut client = client_with_jev(&fixture, &fake);

    ask_research(&mut client, CALL_ID, Some("research"));

    let reply = reply(&client, CALL_ID);
    assert_eq!(
        reply["result"]["structuredContent"]["answered_by"], "auto:jev",
        "{reply}"
    );
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    let skips = wait_for_skips(&fixture, 1);
    assert_eq!(skips.len(), 1, "one standing_answer_skipped: {skips:#?}");
    assert_skip(&fixture, &skips[0], "conflict", &["a", "b"]);
    let question_id = &skips[0]["question_id"];
    assert!(
        position(&fixture, "question_answered", question_id)
            < position(&fixture, "standing_answer_skipped", question_id),
        "the skip precedes the auto-answer: {:#?}",
        fixture.events()
    );
}

/// `devflow status` on a project with no run whose devflow.toml is `toml`:
/// its exit status and stderr.
fn status_stderr(toml: &str) -> (std::process::ExitStatus, String) {
    let home = common::HermeticHome::new();
    let root = tempfile::tempdir().expect("create the project root");
    std::fs::write(root.path().join("devflow.toml"), toml).expect("write devflow.toml");
    let output = common::hermetic_devflow(&home)
        .arg("status")
        .arg(root.path())
        .current_dir(root.path())
        .output()
        .expect("run devflow status");
    (
        output.status,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn status_warns_about_an_invalid_standing_answer() {
    let (status, stderr) = status_stderr(&format!(
        "{RESEARCH_FIRST}\n[[standing_answer]]\nname = \"Bad Name\"\n\
         question_prefix = \"Q\"\noption = \"a\"\n"
    ));
    assert!(status.success(), "{stderr}");
    assert!(
        stderr.contains("warning: devflow.toml [[standing_answer]] #2 (Bad Name)"),
        "{stderr}"
    );
    assert!(stderr.contains("; it is skipped"), "{stderr}");

    let (status, stderr) = status_stderr(RESEARCH_FIRST);
    assert!(status.success(), "{stderr}");
    assert!(!stderr.contains("[[standing_answer]]"), "{stderr}");
}

/// A fixture whose research-first rule has answered the research question,
/// and the question's id.
fn rule_answered_fixture() -> (AskFixture, String) {
    let fixture = rules_fixture(RESEARCH_FIRST);
    let mut client = client_with(&fixture, AskOverrides::default());
    ask_research(&mut client, CALL_ID, Some("research"));
    assert_rule_answered(&reply(&client, CALL_ID));
    let asked = fixture.events_named("question_asked");
    let question_id = asked[0]["question_id"]
        .as_str()
        .unwrap_or_else(|| panic!("no question_id: {asked:#?}"))
        .to_string();
    (fixture, question_id)
}

/// `devflow <args>` in `fixture` as the operator: stdout, and the exit
/// status with stderr when it failed.
fn devflow_as_operator(fixture: &AskFixture, args: &[&str]) -> String {
    let output = fixture
        .devflow()
        .args(args)
        .env_remove("DEVFLOW_ANSWERED_BY")
        .output()
        .expect("run devflow");
    assert!(
        output.status.success(),
        "devflow {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_rule_answer_is_listed_as_a_standing_answer_in_the_ledger() {
    let (fixture, _question_id) = rule_answered_fixture();
    let phase = fixture.phase().to_string();
    let root = fixture.root().display().to_string();

    let text = devflow_as_operator(&fixture, &["ledger", &phase, &root]);
    assert!(text.contains("Standing answers (1)"), "{text}");
    assert!(
        text.contains("answer: option research by rule:research-first via standing_answer"),
        "{text}"
    );
    assert!(text.contains("Decided (0)"), "{text}");
    assert!(text.contains("Escalated (0)"), "{text}");

    let json = devflow_as_operator(&fixture, &["ledger", &phase, &root, "--json"]);
    let json: Value = serde_json::from_str(&json).expect("the ledger JSON parses");
    assert_eq!(
        json["standing"][0]["answered_by"], "rule:research-first",
        "{json}"
    );
    assert_eq!(json["decided"], json!([]), "{json}");
    assert_eq!(json["escalated"], json!([]), "{json}");
}

#[test]
fn the_operator_overrides_a_rule_answer_from_the_ledger() {
    let (fixture, question_id) = rule_answered_fixture();
    let phase = fixture.phase().to_string();
    let root = fixture.root().display().to_string();

    let before = devflow_core::corpus::mine_project(fixture.root(), "p", &[]);
    assert!(before.entries.is_empty(), "{:?}", before.entries);
    assert_eq!(before.excluded.non_operator, 1, "{:?}", before.excluded);

    let args = ["ledger", "override", &phase, "--question-id", &question_id];
    devflow_as_operator(
        &fixture,
        &[&args[..], &["--option", "skip", "--project", &root]].concat(),
    );
    let overridden = fixture.events_named("question_overridden");
    assert_eq!(overridden.len(), 1, "{overridden:#?}");
    assert_eq!(
        overridden[0]["answer"]["option_id"], "skip",
        "{overridden:#?}"
    );
    assert_eq!(
        overridden[0]["was"]["option_id"], "research",
        "{overridden:#?}"
    );

    let after = devflow_core::corpus::mine_project(fixture.root(), "p", &[]);
    assert_eq!(after.entries.len(), 1, "{:?}", after.entries);
    assert_eq!(after.entries[0].id, format!("events:{question_id}"));
    assert_eq!(
        after.entries[0].answer,
        devflow_core::auto_answer::PrecedentAnswer::Option {
            option_id: "skip".into()
        }
    );
}

/// How long the FIFO writer waits after closing, so the reader it served
/// reaches end of file before the next open can join the same pipe.
const FIFO_READER_DRAIN: Duration = Duration::from_millis(250);

/// The writer serving a FIFO made by [`serve_two_files`].
/// Dropping it stops and joins the writer, so no thread outlives the test.
struct FifoServer {
    served: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    path: PathBuf,
    writer: Option<JoinHandle<()>>,
}

impl FifoServer {
    /// How many readers the writer has served.
    fn served(&self) -> usize {
        self.served.load(Ordering::SeqCst)
    }
}

/// How long dropping a [`FifoServer`] may take to stop its writer.
const FIFO_WRITER_STOP_BOUND: Duration = Duration::from_secs(2);

/// How often a dropping [`FifoServer`] opens the FIFO's read end to wake a
/// writer blocked in `open`.
const FIFO_WAKE_INTERVAL: Duration = Duration::from_millis(10);

impl Drop for FifoServer {
    fn drop(&mut self) {
        use std::os::unix::fs::OpenOptionsExt;
        let Some(writer) = self.writer.take() else {
            return;
        };
        self.stop.store(true, Ordering::SeqCst);
        let started = Instant::now();
        // A writer in its drain sleep blocks in `open` only afterwards, so
        // keep waking it until it has returned.
        while !writer.is_finished() {
            assert!(
                started.elapsed() < FIFO_WRITER_STOP_BOUND,
                "the FIFO writer for {} did not stop within {FIFO_WRITER_STOP_BOUND:?}",
                self.path.display()
            );
            // Opening the read end without blocking releases a writer blocked
            // in `open`; it then sees `stop` and returns without writing.
            drop(
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&self.path),
            );
            std::thread::sleep(FIFO_WAKE_INTERVAL);
        }
        writer.join().expect("the FIFO writer did not panic");
    }
}

/// Make `path` a FIFO whose first opener reads `first` and every later
/// opener reads `later`, served by a writer thread the returned guard counts
/// and stops.
fn serve_two_files(path: &std::path::Path, first: String, later: String) -> FifoServer {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("a path without NUL");
    // SAFETY: `c_path` is a valid NUL-terminated string that outlives the
    // call, and mkfifo reads nothing else.
    let status = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(status, 0, "mkfifo {}", path.display());
    let served = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (path, served, stop) = (path.to_path_buf(), Arc::clone(&served), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut text = first;
            // Opening for writing blocks until a reader opens the FIFO; an
            // open that fails means the fixture is gone.
            while let Ok(mut writer) = std::fs::OpenOptions::new().write(true).open(&path) {
                if stop.load(Ordering::SeqCst) || writer.write_all(text.as_bytes()).is_err() {
                    return;
                }
                // Counted before the close, so a reader that has reached end
                // of file always sees its own read counted.
                served.fetch_add(1, Ordering::SeqCst);
                drop(writer);
                text.clone_from(&later);
                std::thread::sleep(FIFO_READER_DRAIN);
            }
        })
    };
    FifoServer {
        served,
        stop,
        path: path.to_path_buf(),
        writer: Some(writer),
    }
}

#[test]
fn a_fifo_served_twice_counts_two_readers() {
    let dir = tempfile::tempdir().expect("create a scratch dir");
    let path = dir.path().join("served.toml");
    let fifo = serve_two_files(&path, "first".to_string(), "later".to_string());

    assert_eq!(std::fs::read_to_string(&path).expect("first read"), "first");
    assert_eq!(
        std::fs::read_to_string(&path).expect("second read"),
        "later"
    );
    assert_eq!(fifo.served(), 2);

    let started = Instant::now();
    drop(fifo);
    assert!(
        started.elapsed() < FIFO_WRITER_STOP_BOUND,
        "stopping the writer took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_fifo_read_once_counts_one_reader() {
    let dir = tempfile::tempdir().expect("create a scratch dir");
    let path = dir.path().join("served.toml");
    let fifo = serve_two_files(&path, "first".to_string(), "later".to_string());

    assert_eq!(std::fs::read_to_string(&path).expect("only read"), "first");
    assert_eq!(fifo.served(), 1);

    // The writer is now waiting for a second reader that never comes.
    let started = Instant::now();
    drop(fifo);
    assert!(
        started.elapsed() < FIFO_WRITER_STOP_BOUND,
        "stopping the writer took {:?}",
        started.elapsed()
    );
}

#[test]
fn one_question_takes_its_rules_and_auto_answer_from_one_read_of_devflow_toml() {
    let fixture = AskFixture::new(Stage::Code);
    // Each file on its own sends the question to a gate: the first has no
    // rule and auto-answer off, the second's research-first rule sends a
    // `skip` recommendation to the operator. Only the first file's rules
    // paired with the second file's auto-answer let Jev answer it.
    let fifo = serve_two_files(
        &fixture.root().join("devflow.toml"),
        "[auto_answer]\nenabled = false\n".to_string(),
        format!("{AUTO_ANSWER_ON}\n{RESEARCH_FIRST}"),
    );
    let fake = jev_deciding("skip");
    let mut client = client_with_jev(&fixture, &fake);

    ask_research(&mut client, CALL_ID, Some("skip"));

    fixture.wait_for_gate_id();
    assert_eq!(fake.request_count(), 0, "Jev was asked");
    assert!(
        fixture.events_named("question_answered").is_empty(),
        "the question was answered"
    );
    assert_eq!(fifo.served(), 1, "devflow.toml was not read exactly once");
}
