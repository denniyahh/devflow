//! End-to-end tests of auto-answer in `devflow __ask` (Phase 54,
//! TRIAGE-01): a question is scored by a loopback Jev fake and either answered
//! at once, with no gate, or sent to the operator's question gate.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`] or a
//! refused loopback port.

mod common;

use common::ask_client::{AskClient, AskFixture, AskOverrides};
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer, refused_url};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The id of the `devflow_ask` call in these tests.
const CALL_ID: u64 = 3;

/// The bearer key the fake is sent; not a real key.
const TEST_KEY: &str = "test-key-not-secret";

/// The model every fixture configures and every fake answers as.
const MODEL: &str = "jev-1.14.0";

/// How long a reply that must come is waited for.
const REPLY_WAIT: Duration = Duration::from_secs(30);

/// `[auto_answer]` as a fixture's `devflow.toml` carries it.
struct AutoAnswerToml {
    threshold: f64,
    pre_check_threshold: f64,
    timeout_secs: u64,
    /// The share of would-decide questions sent to a gate anyway; 0 unless
    /// the test is about auditing, so no decision depends on the draw.
    audit_rate: f64,
}

impl AutoAnswerToml {
    /// Both thresholds at `threshold`, a 2 s model timeout.
    fn at(threshold: f64) -> Self {
        Self {
            threshold,
            pre_check_threshold: threshold,
            timeout_secs: 2,
            audit_rate: 0.0,
        }
    }

    fn text(&self) -> String {
        format!(
            "[auto_answer]\nenabled = true\nthreshold = {:?}\npre_check_threshold = {:?}\n\
             model = \"{MODEL}\"\ntimeout_secs = {}\naudit_rate = {:?}\n",
            self.threshold, self.pre_check_threshold, self.timeout_secs, self.audit_rate
        )
    }
}

/// An ask fixture at Code whose `devflow.toml` turns auto-answer on with `auto_answer`.
fn auto_answer_fixture(auto_answer: &AutoAnswerToml) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(fixture.root().join("devflow.toml"), auto_answer.text())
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

/// A handshaken `devflow __ask` for `fixture` whose Jev is `base_url`.
fn auto_answer_client(fixture: &AskFixture, base_url: &str, overrides: AskOverrides) -> AskClient {
    let mut client = AskClient::spawn_with(
        fixture,
        AskOverrides {
            env: jev_env(base_url),
            ..overrides
        },
    );
    client.handshake();
    client
}

/// A fake Jev reply picking option `a` with probability `score`, its
/// pre-check also at `score`.
fn scoring_a(score: f64) -> FakeReply {
    FakeReply::json(jev_answer(
        MODEL,
        score,
        "a",
        &[("a", score), ("b", 1.0 - score)],
    ))
}

/// The two options every question here offers.
fn options() -> Value {
    json!([
        { "id": "a", "label": "Thirty seconds" },
        { "id": "b", "label": "Sixty seconds" },
    ])
}

/// Ask `question` of `kind` under `id`.
fn ask(client: &mut AskClient, id: u64, kind: &str, question: &str) {
    client.request(
        id,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": question, "options": options(), "kind": kind } }),
    );
}

/// The `question_asked` line of the fixture's only question.
fn only_question_asked(fixture: &AskFixture) -> Value {
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked.len(), 1, "one question_asked: {asked:#?}");
    asked[0].clone()
}

#[test]
fn an_above_threshold_question_is_answered_without_a_gate() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        MODEL,
        0.93,
        "a",
        &[("a", 0.9), ("b", 0.1)],
    ))]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());

    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let reply = client
        .reply(CALL_ID, REPLY_WAIT)
        .expect("auto-answer answers the call");
    let result = &reply["result"];
    assert_ne!(result["isError"], true, "{reply}");
    assert_eq!(
        result["structuredContent"]["answered_by"], "auto:jev",
        "{reply}"
    );
    assert_eq!(
        result["structuredContent"]["answer"]["option_id"], "a",
        "{reply}"
    );
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("DevFlow auto-answer (Jev)"),
        "the reply names auto-answer: {text}"
    );
    assert!(
        !text.contains("The operator chose"),
        "the reply credits the operator: {text}"
    );
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    let asked = only_question_asked(&fixture);
    assert_eq!(asked["auto_answer"]["outcome"], "decided", "{asked}");
    assert_eq!(asked["auto_answer"]["model"], MODEL, "{asked}");
    assert!(asked.get("triage").is_none(), "a triage key: {asked}");
    assert!(
        asked.get("gate_id").is_none(),
        "a gate id was recorded: {asked}"
    );
    assert_eq!(asked["run_started_at"], fixture.started_at(), "{asked}");
    let answered = fixture.events_named("question_answered");
    assert_eq!(answered.len(), 1, "{answered:#?}");
    assert_eq!(answered[0]["policy"], "auto_answer", "{answered:#?}");
    assert_eq!(answered[0]["answered_by"], "auto:jev", "{answered:#?}");
    assert_eq!(fake.request_count(), 1, "one Jev request");
}

/// The server's only proxy variable is `HTTP_PROXY`: the fixture's hermetic
/// command removes every proxy variable ureq reads, `NO_PROXY` and `no_proxy`
/// included, before this test sets it, so the zero below means the client
/// turned the proxy off. In that
/// same environment a client without `.proxy(None)` does use the proxy
/// (`a_client_without_the_proxy_off_setting_uses_an_environment_proxy`).
#[test]
fn an_environment_proxy_never_carries_the_jev_call() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let target = FakeJev::serve(vec![scoring_a(0.9)]);
    let proxy = FakeJev::serve(vec![FakeReply::json("{}")]);
    let mut env = jev_env(&target.url());
    env.push(("HTTP_PROXY".to_string(), proxy.url()));
    let mut client = AskClient::spawn_with(
        &fixture,
        AskOverrides {
            env,
            ..AskOverrides::default()
        },
    );
    client.handshake();

    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    // The question is logged once the Jev call has ended, either way, so the
    // proxy's requests are final here and a gate is never waited on.
    wait_for_questions_asked(&fixture, 1);
    let via_proxy = proxy.requests();
    assert!(
        via_proxy.is_empty(),
        "the proxy received the Jev call: {via_proxy:#?}"
    );
    assert_eq!(target.request_count(), 1, "one Jev request at the target");
    let reply = client
        .reply(CALL_ID, REPLY_WAIT)
        .expect("auto-answer answers the call");
    let result = &reply["result"];
    assert_ne!(result["isError"], true, "{reply}");
    assert_eq!(
        result["structuredContent"]["answered_by"], "auto:jev",
        "{reply}"
    );
    assert!(!fixture.gate_path().exists(), "a gate file was written");
}

#[test]
fn the_hermetic_command_drops_the_typesafe_environment() {
    let fixture = AskFixture::new(Stage::Code);
    let command = fixture.devflow();
    let envs: Vec<_> = command.get_envs().collect();
    for name in ["TYPESAFE_API_KEY", "TYPESAFE_BASE_URL"] {
        let entry = envs
            .iter()
            .find(|(var, _)| *var == name)
            .unwrap_or_else(|| panic!("{name} is not touched by the hermetic command"));
        assert_eq!(entry.1, None, "{name} is removed, not set: {envs:?}");
    }
}

/// How long a reply that must not come is watched for.
const NO_REPLY_WATCH: Duration = Duration::from_secs(2);

/// The id of a second call or a re-call.
const SECOND_ID: u64 = 4;

/// The `audit_draw` of `auto_answer`, asserting it is a number in [0, 1).
fn audit_draw_of(auto_answer: &Value) -> f64 {
    let draw = auto_answer["audit_draw"]
        .as_f64()
        .unwrap_or_else(|| panic!("a numeric audit_draw: {auto_answer}"));
    assert!((0.0..1.0).contains(&draw), "audit_draw in [0, 1): {draw}");
    draw
}

#[test]
fn an_audited_question_goes_to_the_operator_at_a_gate() {
    let fixture = auto_answer_fixture(&AutoAnswerToml {
        audit_rate: 1.0,
        ..AutoAnswerToml::at(0.5)
    });
    let fake = FakeJev::serve(vec![scoring_a(0.99)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert!(fixture.gate_path().exists(), "no gate file was written");
    assert_eq!(auto_answer["outcome"], "audit", "{auto_answer}");
    assert_eq!(auto_answer["audit_rate"], 1.0, "{auto_answer}");
    audit_draw_of(&auto_answer);
    assert!(
        auto_answer.get("reason").is_none(),
        "a reason: {auto_answer}"
    );
    answer_gate(&fixture, &fixture.wait_for_gate_id(), "a");
    let answer = answered(&client, CALL_ID);
    assert_eq!(answer["answer"]["option_id"], "a", "{answer}");
    let answered_by = answer["answered_by"].as_str().unwrap_or_default();
    assert!(
        matches!(
            devflow_core::question::answerer_kind(answered_by),
            devflow_core::question::AnswererKind::Operator
        ),
        "answered by the operator: {answer}"
    );
    let answered_lines = fixture.events_named("question_answered");
    assert_eq!(answered_lines.len(), 1, "{answered_lines:#?}");
    assert_eq!(
        answered_lines[0]["policy"], "operator_via_gate",
        "{answered_lines:#?}"
    );
    assert_eq!(fake.request_count(), 1, "one Jev request");
}

#[test]
fn with_auditing_off_the_same_question_is_decided_and_its_draw_recorded() {
    let fixture = auto_answer_fixture(&AutoAnswerToml {
        audit_rate: 0.0,
        ..AutoAnswerToml::at(0.5)
    });
    let fake = FakeJev::serve(vec![scoring_a(0.99)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let answer = answered(&client, CALL_ID);
    assert_eq!(answer["answered_by"], "auto:jev", "{answer}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    let auto_answer = only_question_asked(&fixture)["auto_answer"].clone();
    assert_eq!(auto_answer["outcome"], "decided", "{auto_answer}");
    assert_eq!(auto_answer["audit_rate"], 0.0, "{auto_answer}");
    audit_draw_of(&auto_answer);
}

#[test]
fn a_blocking_human_question_is_never_audited() {
    let fixture = auto_answer_fixture(&AutoAnswerToml {
        audit_rate: 1.0,
        ..AutoAnswerToml::at(0.0)
    });
    let fake = FakeJev::serve(vec![scoring_a(1.0)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "blocking-human",
        "May I delete the release tag?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "blocking_human", "{auto_answer}");
    assert!(
        auto_answer.get("audit_draw").is_none(),
        "a blocking-human question was drawn: {auto_answer}"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

/// The research-first standing answer, as the repository's devflow.toml
/// carries it.
const RESEARCH_FIRST: &str = "[[standing_answer]]\nname = \"research-first\"\n\
     question_prefix = \"Research before planning\"\nrecommended = \"research\"\n";

#[test]
fn a_rule_answered_question_is_never_audited() {
    let toml = AutoAnswerToml {
        audit_rate: 1.0,
        ..AutoAnswerToml::at(0.5)
    };
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("{}\n{RESEARCH_FIRST}", toml.text()),
    )
    .expect("write the fixture's devflow.toml");
    let fake = FakeJev::serve(vec![scoring_a(0.99)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    client.request(
        CALL_ID,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": "Research before planning? This phase has no research yet.",
            "options": [
                { "id": "research", "label": "research" },
                { "id": "skip", "label": "skip" },
            ],
            "kind": "decision",
            "recommended": "research" } }),
    );

    let answer = answered(&client, CALL_ID);
    assert_eq!(answer["answered_by"], "rule:research-first", "{answer}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

/// Wait until the fixture's log holds `count` `question_asked` lines, and
/// return them.
fn wait_for_questions_asked(fixture: &AskFixture, count: usize) -> Vec<Value> {
    common::wait_for(
        || fixture.events_named("question_asked").len() >= count,
        REPLY_WAIT,
        "the question_asked lines",
    );
    fixture.events_named("question_asked")
}

/// The `auto_answer` object of the fixture's only `question_asked`, once its gate
/// has opened, asserting the line names the gate.
fn gated_auto_answer(fixture: &AskFixture) -> Value {
    let gate_id = fixture.wait_for_gate_id();
    let asked = wait_for_questions_asked(fixture, 1);
    assert_eq!(asked.len(), 1, "one question_asked: {asked:#?}");
    assert_eq!(asked[0]["gate_id"], gate_id.as_str(), "{asked:#?}");
    asked[0]["auto_answer"].clone()
}

/// `question_answered` lines whose policy is `auto_answer`.
fn auto_answers(fixture: &AskFixture) -> Vec<Value> {
    fixture
        .events_named("question_answered")
        .into_iter()
        .filter(|line| line["policy"] == "auto_answer")
        .collect()
}

/// Answer the question gate `gate_id` with `option`. `AskFixture` holds the
/// runner lock with no runner behind it, so the answering call follows for its
/// whole bound and exits 75 with the still-running line as its one stdout line
/// (rule case 2, #376); the line never names the question it answered.
fn answer_gate(fixture: &AskFixture, gate_id: &str, option: &str) {
    let output = fixture
        .devflow()
        .args([
            "gate",
            "answer",
            "1",
            "--gate-id",
            gate_id,
            "--option",
            option,
        ])
        .output()
        .expect("run devflow gate answer");
    let line = common::the_still_running_line(&output, "1");
    assert!(
        !line.contains(gate_id),
        "the answering call reported the question it answered ({gate_id}): {line}"
    );
}

/// The `structuredContent` of the reply to `id`, waiting for it.
fn answered(client: &AskClient, id: u64) -> Value {
    let reply = client.reply(id, REPLY_WAIT).expect("the call replies");
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    reply["result"]["structuredContent"].clone()
}

#[test]
fn a_threshold_above_the_models_scores_sends_the_question_to_a_gate() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(1.0));
    let fake = FakeJev::serve(vec![scoring_a(0.99)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(
        auto_answer["reason"], "pre_check_below_threshold",
        "{auto_answer}"
    );
    answer_gate(&fixture, &fixture.wait_for_gate_id(), "b");
    let answer = answered(&client, CALL_ID);
    assert_eq!(answer["answer"]["option_id"], "b", "{answer}");
    assert_ne!(answer["answered_by"], "auto:jev", "{answer}");
    assert_eq!(fake.request_count(), 1);

    // Control: a threshold at the scores decides (D-24's `>=`).
    let control = auto_answer_fixture(&AutoAnswerToml::at(0.99));
    let fake = FakeJev::serve(vec![scoring_a(0.99)]);
    let mut client = auto_answer_client(&control, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );
    let answer = answered(&client, CALL_ID);
    assert_eq!(answer["answered_by"], "auto:jev", "{answer}");
    assert_eq!(
        only_question_asked(&control)["auto_answer"]["outcome"],
        "decided"
    );
}

#[test]
fn a_zero_threshold_never_opens_a_gate() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.0));
    let fake = FakeJev::serve(vec![scoring_a(0.3), scoring_a(0.3)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());

    for (id, kind) in [(CALL_ID, "discuss"), (SECOND_ID, "decision")] {
        ask(&mut client, id, kind, &format!("A {kind} question"));
        let answer = answered(&client, id);
        assert_eq!(answer["answered_by"], "auto:jev", "{kind}: {answer}");
        assert!(!fixture.gate_path().exists(), "{kind} wrote a gate file");
    }
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked.len(), 2, "{asked:#?}");
    for line in &asked {
        assert!(line.get("gate_id").is_none(), "a gate id: {line}");
        assert_eq!(line["auto_answer"]["outcome"], "decided", "{line}");
    }
    assert!(
        fixture.events_named("gate_fired").is_empty(),
        "a gate fired: {:#?}",
        fixture.events()
    );
    assert_eq!(fake.request_count(), 2);
}

#[test]
fn a_blocking_human_question_is_never_auto_answered() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.0));
    let fake = FakeJev::serve(vec![scoring_a(1.0)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "blocking-human",
        "May I delete the release tag?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "blocking_human", "{auto_answer}");
    assert!(
        client.reply(CALL_ID, NO_REPLY_WATCH).is_none(),
        "the call was answered"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn a_single_option_question_is_never_auto_answered() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        MODEL,
        0.5,
        "a",
        &[("a", 1.0)],
    ))]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    client.request(
        CALL_ID,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": "How long should the poll wait?",
            "options": [{ "id": "a", "label": "Thirty seconds" }],
            "kind": "decision" } }),
    );

    let asked = wait_for_questions_asked(&fixture, 1);
    assert_eq!(asked.len(), 1, "one question_asked: {asked:#?}");
    let auto_answer = &asked[0]["auto_answer"];
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "single_option", "{auto_answer}");
    assert!(asked[0]["gate_id"].is_string(), "{asked:#?}");
    assert!(
        client.reply(CALL_ID, NO_REPLY_WATCH).is_none(),
        "the call was answered"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn a_question_emptied_by_stripping_is_escalated_without_asking_jev() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        MODEL,
        0.99,
        "a",
        &[("a", 0.99), ("b", 0.01)],
    ))]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    client.request(
        CALL_ID,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": "Recommended: b",
            "options": [
                { "id": "a", "label": "Flat" },
                { "id": "b", "label": "Nested" }
            ],
            "kind": "decision" } }),
    );

    let asked = wait_for_questions_asked(&fixture, 1);
    assert_eq!(asked.len(), 1, "one question_asked: {asked:#?}");
    let auto_answer = &asked[0]["auto_answer"];
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "not_sendable", "{auto_answer}");
    assert!(asked[0]["gate_id"].is_string(), "{asked:#?}");
    assert!(
        client.reply(CALL_ID, NO_REPLY_WATCH).is_none(),
        "the call was answered"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

/// Whether `value` has a key `key` at any depth.
fn has_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(name, inner)| name == key || has_key(inner, key)),
        Value::Array(items) => items.iter().any(|item| has_key(item, key)),
        _ => false,
    }
}

#[test]
fn jev_never_sees_the_recommended_option() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    client.request(
        CALL_ID,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": "Should the cache stay?", "kind": "decision", "recommended": "b",
            "options": [
                { "id": "a", "label": "Drop it" },
                { "id": "b", "label": "Keep it (Recommended)" },
            ] } }),
    );
    answered(&client, CALL_ID);

    let requests = fake.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let text = String::from_utf8_lossy(&requests[0].body).into_owned();
    let body: Value = serde_json::from_str(&text).expect("the request is JSON");
    assert!(!has_key(&body, "recommended"), "a recommended key: {text}");
    assert!(
        !text.contains("(Recommended)"),
        "a recommended marker: {text}"
    );
    assert!(text.contains("Keep it"), "the option was sent: {text}");
    // Control: the question did carry a recommendation, on the log.
    let asked = only_question_asked(&fixture);
    assert!(has_key(&asked, "recommended"), "{asked}");
    assert_eq!(asked["recommended"], "b", "{asked}");
}

#[test]
fn auto_answer_off_by_default_sends_no_request() {
    let fixture = AskFixture::new(Stage::Code);
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert!(
        auto_answer.is_null(),
        "an auto-answer object: {auto_answer}"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn auto_answer_off_for_the_run_sends_no_request() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    fixture.edit_state(|state| state.auto_answer_off = true);
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert!(
        auto_answer.is_null(),
        "an auto-answer object: {auto_answer}"
    );
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn an_escalated_question_opens_its_gate_with_the_question() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(1.0));
    let fake = FakeJev::serve(vec![scoring_a(0.5)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    assert_eq!(gated_auto_answer(&fixture)["outcome"], "escalated");
    let gate_id = fixture.wait_for_gate_id();
    common::wait_for(
        || !fixture.events_named("gate_fired").is_empty(),
        REPLY_WAIT,
        "the gate_fired line",
    );
    let fired = fixture.events_named("gate_fired");
    assert_eq!(fired.len(), 1, "one gate_fired: {fired:#?}");
    assert_eq!(fired[0]["gate_kind"], "question", "{fired:#?}");
    assert_eq!(fired[0]["gate_id"], gate_id.as_str(), "{fired:#?}");
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked[0]["gate_id"], gate_id.as_str(), "{asked:#?}");
    assert_eq!(
        asked[0]["question"], "How long should the budget be?",
        "{asked:#?}"
    );
}

#[test]
fn a_failing_model_escalates_the_question() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let mut client = auto_answer_client(&fixture, &refused_url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(auto_answer["outcome"], "fallback", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "unreachable", "{auto_answer}");
    assert!(
        client.reply(CALL_ID, NO_REPLY_WATCH).is_none(),
        "the call was answered"
    );
    assert!(auto_answers(&fixture).is_empty(), "auto_answer answered");
}

#[test]
fn a_slow_model_cannot_overrun_the_ask_budget() {
    let fixture = auto_answer_fixture(&AutoAnswerToml {
        timeout_secs: 10,
        ..AutoAnswerToml::at(0.5)
    });
    let fake = FakeJev::serve(vec![scoring_a(0.93).delayed(Duration::from_secs(6))]);
    let mut client = auto_answer_client(
        &fixture,
        &fake.url(),
        AskOverrides {
            timeout_secs: Some(8),
            ..AskOverrides::default()
        },
    );
    let sent = Instant::now();
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    let opened = sent.elapsed();
    assert!(
        opened < Duration::from_secs(8),
        "the gate opened at {opened:?}"
    );
    assert_eq!(auto_answer["outcome"], "fallback", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "timeout", "{auto_answer}");
    assert!(auto_answers(&fixture).is_empty(), "auto_answer answered");
    assert_eq!(fake.request_count(), 1);
}

#[test]
fn a_question_with_no_budget_left_is_not_sent_to_the_model() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(
        &fixture,
        &fake.url(),
        AskOverrides {
            timeout_secs: Some(5),
            ..AskOverrides::default()
        },
    );
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(auto_answer["outcome"], "fallback", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "ask_budget_spent", "{auto_answer}");
    assert_eq!(fake.request_count(), 0, "Jev was asked");
}

#[test]
fn a_question_cancelled_during_the_model_call_is_not_decided() {
    let fixture = auto_answer_fixture(&AutoAnswerToml {
        timeout_secs: 10,
        ..AutoAnswerToml::at(0.5)
    });
    let fake = FakeJev::serve(vec![scoring_a(0.93).delayed(Duration::from_secs(3))]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );
    common::wait_for(|| fake.request_count() == 1, REPLY_WAIT, "the Jev request");
    std::thread::sleep(Duration::from_secs(1));
    client.cancel(json!(CALL_ID));

    // The model answers 2 s later; watch past that for a reply.
    assert!(
        client.reply(CALL_ID, Duration::from_secs(5)).is_none(),
        "the cancelled call got a reply"
    );
    assert!(
        fixture.events_named("question_answered").is_empty(),
        "an answer was recorded: {:#?}",
        fixture.events()
    );
    assert!(
        fixture.events_named("question_asked").is_empty(),
        "the question was recorded: {:#?}",
        fixture.events()
    );
    assert!(!fixture.gate_path().exists(), "a gate was written");
    assert_eq!(fake.request_count(), 1);
}

#[test]
fn a_decision_that_cannot_be_recorded_is_not_returned() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    std::fs::create_dir_all(devflow_core::events::events_path(fixture.root()))
        .expect("make events.jsonl a directory");
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );

    fixture.wait_for_gate_id();
    assert_eq!(fake.request_count(), 1, "Jev was asked");
    if let Some(reply) = client.reply(CALL_ID, NO_REPLY_WATCH) {
        assert_ne!(
            reply["result"]["structuredContent"]["answered_by"], "auto:jev",
            "an unrecorded decision was returned: {reply}"
        );
    }
}

#[test]
fn a_capped_call_keeps_the_auto_answer_result_for_the_recall() {
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(1.0));
    let first_fake = FakeJev::serve(vec![scoring_a(0.5)]);
    let mut first_client = auto_answer_client(&fixture, &first_fake.url(), AskOverrides::default());
    ask(&mut first_client, CALL_ID, "decision", "First question");
    let first_gate = fixture.wait_for_gate_id();

    let second_fake = FakeJev::serve(vec![scoring_a(0.5), scoring_a(0.5)]);
    let mut second_client = auto_answer_client(
        &fixture,
        &second_fake.url(),
        AskOverrides {
            hold_cap_secs: Some(1),
            timeout_secs: Some(60),
            ..AskOverrides::default()
        },
    );
    ask(&mut second_client, CALL_ID, "decision", "Second question");
    let pending = answered(&second_client, CALL_ID);
    assert_eq!(pending["status"], "pending", "{pending}");
    let question_id = pending["question_id"]
        .as_str()
        .expect("the pending reply names its question")
        .to_string();
    assert_eq!(second_fake.request_count(), 1, "Jev scored the first call");

    answer_gate(&fixture, &first_gate, "a");
    answered(&first_client, CALL_ID);
    second_client.request(
        SECOND_ID,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": {
            "question": "Second question", "options": options(), "kind": "decision",
            "question_id": question_id } }),
    );

    let asked = wait_for_questions_asked(&fixture, 2);
    let recalled = asked
        .iter()
        .find(|line| line["question_id"] == question_id.as_str())
        .unwrap_or_else(|| panic!("no question_asked for {question_id}: {asked:#?}"));
    assert!(recalled["gate_id"].is_string(), "{recalled}");
    assert_eq!(
        recalled["auto_answer"]["outcome"], "escalated",
        "{recalled}"
    );
    assert_eq!(
        recalled["auto_answer"]["reason"], "pre_check_below_threshold",
        "{recalled}"
    );
    assert_eq!(
        second_fake.request_count(),
        1,
        "the re-call asked Jev again"
    );
}

/// Write one operator-answered question about `question` to `root`'s log.
fn write_answered_question(root: &std::path::Path, question_id: &str, question: &str) {
    let path = devflow_core::events::events_path(root);
    std::fs::create_dir_all(path.parent().expect("the log's directory"))
        .expect("create the log's directory");
    let lines = [
        json!({ "v": 1, "ts": 1, "phase": 1, "event": "question_asked", "stage": "plan",
                "question_id": question_id, "gate_id": format!("g-{question_id}"),
                "kind": "decision", "question": question, "options": options(),
                "context": null, "recommended": null, "run_started_at": "1" }),
        json!({ "v": 1, "ts": 2, "phase": 1, "event": "question_answered", "stage": "plan",
                "question_id": question_id, "gate_id": format!("g-{question_id}"),
                "answer": { "option_id": "b" }, "policy": "operator_via_gate",
                "answered_by": "operator-name" }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path, text).expect("write the log");
}

#[test]
fn the_request_carries_this_projects_precedents() {
    const SIBLING_TOKEN: &str = "SIBLING-PRECEDENT-9c2e";
    let fixture = auto_answer_fixture(&AutoAnswerToml::at(0.5));
    write_answered_question(
        fixture.root(),
        "q-here",
        "How long should the budget be here?",
    );
    let sibling = tempfile::tempdir().expect("a sibling project");
    write_answered_question(
        sibling.path(),
        "q-sibling",
        &format!("How long should the budget be {SIBLING_TOKEN}?"),
    );
    let fake = FakeJev::serve(vec![scoring_a(0.93)]);
    let mut client = auto_answer_client(&fixture, &fake.url(), AskOverrides::default());
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
    );
    answered(&client, CALL_ID);

    let requests = fake.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let text = String::from_utf8_lossy(&requests[0].body).into_owned();
    let body: Value = serde_json::from_str(&text).expect("the request is JSON");
    let precedents = body["state"]["precedents"]
        .as_array()
        .unwrap_or_else(|| panic!("no precedents array: {text}"));
    assert_eq!(precedents.len(), 1, "{precedents:#?}");
    assert!(
        precedents[0].to_string().contains("budget be here"),
        "the precedent is this project's: {precedents:#?}"
    );
    assert!(
        !text.contains(SIBLING_TOKEN),
        "another project's precedent: {text}"
    );
}

/// `devflow status ROOT` under `home`: its stdout.
fn status_stdout(home: &common::HermeticHome, root: &std::path::Path) -> String {
    let output = common::hermetic_devflow(home)
        .arg("status")
        .arg(root)
        .current_dir(root)
        .output()
        .expect("run devflow status");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// How many lines of `text` are exactly `line`.
fn lines_equal_to(text: &str, line: &str) -> usize {
    text.lines().filter(|candidate| *candidate == line).count()
}

#[test]
fn status_prints_the_project_auto_answer_line_once() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().expect("a project dir");
    let root = dir.path().canonicalize().expect("canonical project dir");
    std::fs::write(root.join("devflow.toml"), "[triage]\nenabled = true\n")
        .expect("write devflow.toml");

    let idle = status_stdout(&home, &root);
    assert!(idle.contains("stage: idle"), "{idle}");
    assert_eq!(
        lines_equal_to(
            &idle,
            "  auto-answer: off (devflow.toml [triage] was renamed to [auto_answer])"
        ),
        1,
        "{idle}"
    );

    std::fs::write(root.join("devflow.toml"), "[auto_answer]\nenabled = true\n")
        .expect("write devflow.toml");
    for phase in [1, 2] {
        let mut state = devflow_core::state::State::new(
            devflow_core::phase_id::PhaseId::new(phase),
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Auto,
            root.clone(),
        );
        state.stopped = true;
        devflow_core::workflow::save_state(&state).expect("save a stopped run state");
    }

    let runs = status_stdout(&home, &root);
    assert!(runs.contains("phase 1:"), "{runs}");
    assert!(runs.contains("phase 2:"), "{runs}");
    assert_eq!(
        lines_equal_to(
            &runs,
            "  auto-answer: on (Jev, threshold 0.92, pre-check 0.37)"
        ),
        1,
        "{runs}"
    );
}
