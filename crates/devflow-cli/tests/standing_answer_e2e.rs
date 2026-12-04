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
use std::time::Duration;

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
     pre_check_threshold = 0.9\nmodel = \"jev-1.14.0\"\ntimeout_secs = 2\n";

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
