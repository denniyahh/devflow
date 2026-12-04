//! End-to-end tests of continual Jev calibration in `devflow __ask` (#386):
//! the operator's gate answers fill the calibration window, and a due window
//! writes a proposal to `.devflow/calibration.jsonl` (D-15, D-16).
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture, AskOverrides};
use devflow_core::auto_answer::DEFAULT_MODEL;
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The id of the first `devflow_ask` call in these tests.
const CALL_ID: u64 = 3;

/// The bearer key the fake is sent; not a real key.
const TEST_KEY: &str = "test-key-not-secret";

/// How long a reply that must come is waited for.
const REPLY_WAIT: Duration = Duration::from_secs(30);

/// The phase the seeded labels belong to: not the fixture's.
const SEEDED_PHASE: u32 = 54;

/// The research-first standing answer, as the repository's devflow.toml
/// carries it.
const RESEARCH_FIRST: &str = "[[standing_answer]]\nname = \"research-first\"\n\
     question_prefix = \"Research before planning\"\nrecommended = \"research\"\n";

/// The question the research-first rule is for, as GSD asks it.
const RESEARCH_QUESTION: &str = "Research before planning? This phase has no research yet.";

/// An ask fixture at Code whose `devflow.toml` turns auto-answer on with
/// `audit_rate = 0` beside `keys`, then carries `rest`. No test here depends
/// on the audit draw.
fn fixture_with(keys: &str, rest: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\ntimeout_secs = 2\naudit_rate = 0\n{keys}\n{rest}"),
    )
    .expect("write the fixture's devflow.toml");
    fixture
}

/// The server environment that sends Jev requests to `fake`.
fn client_for(fixture: &AskFixture, fake: &FakeJev) -> AskClient {
    let mut client = AskClient::spawn_with(
        fixture,
        AskOverrides {
            env: vec![
                ("TYPESAFE_BASE_URL".to_string(), fake.url()),
                ("TYPESAFE_API_KEY".to_string(), TEST_KEY.to_string()),
            ],
            ..AskOverrides::default()
        },
    );
    client.handshake();
    client
}

/// A fake Jev reply as `DEFAULT_MODEL` picking `a` at `accept` / `top`.
fn scoring_a(accept: f64, top: f64) -> FakeReply {
    FakeReply::json(jev_answer(
        DEFAULT_MODEL,
        accept,
        "a",
        &[("a", top), ("b", 1.0 - top)],
    ))
}

/// Ask a `kind` question offering `options` under call `id`.
fn ask(client: &mut AskClient, id: u64, kind: &str, question: &str, options: &[&str]) {
    ask_recommending(client, id, kind, question, options, None);
}

/// [`ask`] with `recommended` set when given.
fn ask_recommending(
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

/// The `structuredContent` of the reply to `id`, waiting for it.
fn answered(client: &AskClient, id: u64) -> Value {
    let reply = client.reply(id, REPLY_WAIT).expect("the call replies");
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    reply["result"]["structuredContent"].clone()
}

/// Answer the gate `gate_id` with `option` as the operator.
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

/// Append `events` to the project's event log.
fn append_events(root: &Path, events: &[Value]) {
    let path = devflow_core::events::events_path(root);
    std::fs::create_dir_all(path.parent().expect("the log has a directory"))
        .expect("create .devflow");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    for event in events {
        text.push_str(&format!("{event}\n"));
    }
    std::fs::write(&path, text).expect("write the event log");
}

/// `count` labels of another phase: `decision` questions scored by
/// `DEFAULT_MODEL` at accept 0.99 / top 0.99 for `a`, each answered `a` by
/// the operator.
fn seed_labels(root: &Path, count: usize) {
    let events: Vec<Value> = (0..count)
        .flat_map(|n| {
            let qid = format!("{:016x}", 0x00ca_1b00 + n);
            let ts = 1_000 + 10 * n as u64;
            [
                json!({
                    "v": 1, "ts": ts, "phase": SEEDED_PHASE, "event": "question_asked",
                    "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
                    "kind": "decision", "question": "Pick a budget",
                    "options": [{"id": "a", "label": "Thirty seconds"},
                                {"id": "b", "label": "Sixty seconds"}],
                    "context": null, "recommended": "a", "run_started_at": 1,
                    "auto_answer": {
                        "outcome": "escalated", "reason": "top_probability_below_threshold",
                        "pre_check": 0.99, "top_option": "a", "top_probability": 0.99,
                        "model": DEFAULT_MODEL,
                    },
                }),
                json!({
                    "v": 1, "ts": ts + 1, "phase": SEEDED_PHASE, "event": "question_answered",
                    "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
                    "answer": {"option_id": "a"}, "policy": "operator_via_gate",
                    "answered_by": "op",
                }),
            ]
        })
        .collect();
    append_events(root, &events);
}

/// Every line of `.devflow/calibration.jsonl`; empty when there is no file.
fn calibration_lines(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(devflow_core::calibration::calibration_path(root))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("every calibration line is JSON"))
        .collect()
}

/// A fixture with `seeded` labels whose live `decision` question Jev scores
/// at accept 0.99 / top 0.91, below the default option threshold 0.92, so a
/// gate opens; the operator answers it `a`.
fn answer_a_gated_question_after(seeded: usize) -> AskFixture {
    let fixture = fixture_with("", "");
    seed_labels(fixture.root(), seeded);
    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        DEFAULT_MODEL,
        0.99,
        "a",
        &[("a", 0.91), ("b", 0.09)],
    ))]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );
    let gate_id = fixture.wait_for_gate_id();
    answer_gate(&fixture, &gate_id, "a");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert_eq!(fake.request_count(), 1, "one Jev request");
    fixture
}

#[test]
fn the_twentieth_label_writes_a_proposal() {
    let fixture = answer_a_gated_question_after(19);

    let lines = calibration_lines(fixture.root());
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let line = &lines[0];
    assert_eq!(line["record"], "proposal", "{line}");
    assert_eq!(line["labels_total"], 20, "{line}");
    assert_eq!(line["outcome"], "thresholds", "{line}");
    assert_eq!(line["pre_check_threshold"], 0.99, "{line}");
    assert_eq!(line["threshold"], 0.91, "{line}");
    assert_eq!(line["bounded_by"], json!([]), "{line}");
}

#[test]
fn the_nineteenth_label_writes_nothing() {
    let fixture = answer_a_gated_question_after(18);

    assert!(
        !devflow_core::calibration::calibration_path(fixture.root()).exists(),
        "19 labels wrote a calibration file: {:#?}",
        calibration_lines(fixture.root())
    );
}

/// Run `devflow <args>` in `fixture` as the operator; it must succeed.
fn devflow_as_operator(fixture: &AskFixture, args: &[&str]) {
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
}

/// The question id of the `question_asked` line asking `question`.
fn question_id_of(fixture: &AskFixture, question: &str) -> String {
    let asked = fixture.events_named("question_asked");
    asked
        .iter()
        .find(|line| line["question"] == question)
        .and_then(|line| line["question_id"].as_str())
        .unwrap_or_else(|| panic!("no question_asked for {question:?}: {asked:#?}"))
        .to_string()
}

/// The project's calibration window under its own `devflow.toml`.
fn window_of(root: &Path) -> devflow_core::calibration::Window {
    devflow_core::calibration::window(root, &devflow_core::config::auto_answer_config(root))
        .expect("the window reads")
}

#[test]
fn an_operator_override_of_a_rule_answer_is_not_a_window_label() {
    let fixture = fixture_with("", RESEARCH_FIRST);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    let (phase, root) = (
        fixture.phase().to_string(),
        fixture.root().display().to_string(),
    );

    ask_recommending(
        &mut client,
        CALL_ID,
        "decision",
        RESEARCH_QUESTION,
        &["research", "skip"],
        Some("research"),
    );
    let rule = answered(&client, CALL_ID);
    assert_eq!(rule["answered_by"], "rule:research-first", "{rule}");
    assert_eq!(rule["answer"]["option_id"], "research", "{rule}");
    assert_eq!(
        fake.request_count(),
        0,
        "a rule-matched question was scored"
    );
    let q1 = question_id_of(&fixture, RESEARCH_QUESTION);
    let asked_q1 = fixture
        .events_named("question_asked")
        .into_iter()
        .find(|line| line["question_id"] == q1.as_str())
        .expect("q1 was asked");
    for key in ["pre_check", "top_probability"] {
        assert!(
            asked_q1.get(key).is_none()
                && asked_q1
                    .get("auto_answer")
                    .and_then(|object| object.get(key))
                    .is_none(),
            "the rule answer carries a {key} score: {asked_q1}"
        );
    }

    let scored_question = "How long should the budget be?";
    ask(
        &mut client,
        CALL_ID + 1,
        "decision",
        scored_question,
        &["a", "b"],
    );
    let auto = answered(&client, CALL_ID + 1);
    assert_eq!(auto["answered_by"], "auto:jev", "{auto}");
    assert_eq!(
        fake.request_count(),
        1,
        "the scored question was not scored"
    );
    let q2 = question_id_of(&fixture, scored_question);

    let override_of = |qid: &str, option: &str| {
        devflow_as_operator(
            &fixture,
            &[
                "ledger",
                "override",
                &phase,
                "--question-id",
                qid,
                "--option",
                option,
                "--project",
                &root,
            ],
        );
    };
    override_of(&q1, "skip");
    let window = window_of(fixture.root());
    assert_eq!(window.labels_total, 0, "{window:#?}");
    let corpus = devflow_core::corpus::mine_project(fixture.root(), "p", &[]);
    assert_eq!(corpus.entries.len(), 1, "{:?}", corpus.entries);
    assert_eq!(corpus.entries[0].id, format!("events:{q1}"));
    assert_eq!(
        corpus.entries[0].answer,
        devflow_core::auto_answer::PrecedentAnswer::Option {
            option_id: "skip".into()
        }
    );

    override_of(&q2, "b");
    let window = window_of(fixture.root());
    assert_eq!(window.labels_total, 1, "{window:#?}");
    assert_eq!(window.labels[0].entry_id, format!("events:{q2}"));
}
