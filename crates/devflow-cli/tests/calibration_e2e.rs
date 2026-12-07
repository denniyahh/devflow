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
    seed_labels_by(root, DEFAULT_MODEL, 0, count);
}

/// [`seed_labels`] scored by `model`, numbered from `first`.
fn seed_labels_by(root: &Path, model: &str, first: usize, count: usize) {
    let events: Vec<Value> = (first..first + count)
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
                        "model": model,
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
    assert_after_reply_work_done(client);
    fixture
}

/// Close `client`'s server and wait for it to exit cleanly, so its
/// after-reply calibration has run before the caller reads its output.
fn assert_after_reply_work_done(client: AskClient) {
    let status = client.finish();
    assert!(status.success(), "the ask server exited {status}");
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

/// How long the test waits for a proposal once it releases the calibration
/// lock, and how often it looks.
const PROPOSAL_WAIT: Duration = Duration::from_secs(10);
const PROPOSAL_POLL: Duration = Duration::from_millis(50);

#[test]
fn an_answer_is_sent_before_calibration_takes_its_lock() {
    let fixture = fixture_with("", "");
    let root = fixture.root();
    seed_labels(root, 19);
    let lock_path = devflow_core::calibration::calibration_lock_path(root);
    std::fs::create_dir_all(lock_path.parent().expect("the lock has a directory"))
        .expect("create .devflow");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .expect("open the calibration lock");
    lock.lock().expect("hold the calibration lock");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.91)]);
    let mut client = client_for(&fixture, &fake);

    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );
    let gate_id = fixture.wait_for_gate_id();
    // The lock is released the moment the reply arrives, not after
    // `devflow gate answer` exits, which can outlast the server's bounded
    // lock wait on a loaded host.
    let reply = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let reply = answered(&client, CALL_ID);
            drop(lock);
            reply
        });
        answer_gate(&fixture, &gate_id, "a");
        waiter.join().expect("the reply waiter")
    });
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");

    let started = std::time::Instant::now();
    loop {
        let lines = calibration_lines(root);
        if lines
            .iter()
            .any(|line| line["record"] == "proposal" && line["labels_total"] == 20)
        {
            assert_eq!(lines.len(), 1, "{lines:#?}");
            break;
        }
        assert!(
            started.elapsed() < PROPOSAL_WAIT,
            "no proposal was written after the lock was released: the calibration attempt ran \
             before the answer was sent ({lines:#?})"
        );
        std::thread::sleep(PROPOSAL_POLL);
    }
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

/// An ask fixture at Code whose `devflow.toml` turns auto-answer on with
/// `audit_rate` (`fixture_with` keeps it at 0).
fn audited_fixture(audit_rate: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\ntimeout_secs = 2\naudit_rate = {audit_rate}\n"),
    )
    .expect("write the fixture's devflow.toml");
    fixture
}

const AUDITED_QUESTION: &str = "How long should the budget be?";

#[test]
fn an_audited_questions_operator_answer_is_a_window_label() {
    // Jev at 0.99 / 0.99 is above the default thresholds, so only the audit
    // sends the question to the operator.
    let audited = audited_fixture("1.0");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&audited, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        AUDITED_QUESTION,
        &["a", "b"],
    );

    let auto_answer = gated_auto_answer(&audited);
    assert_eq!(auto_answer["outcome"], "audit", "{auto_answer}");
    answer_gate(&audited, &audited.wait_for_gate_id(), "a");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");

    let window = window_of(audited.root());
    assert_eq!(window.labels_total, 1, "{window:#?}");
    let label = &window.labels[0];
    assert_eq!(label.accept, Some(0.99), "{label:#?}");
    assert_eq!(label.top_probability, Some(0.99), "{label:#?}");
    assert_eq!(label.top_option.as_deref(), Some("a"), "{label:#?}");
    assert!(label.hit, "{label:#?}");

    // Control: with no audit the same question is auto-answered, no label.
    let unaudited = audited_fixture("0");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&unaudited, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        AUDITED_QUESTION,
        &["a", "b"],
    );
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert!(!unaudited.gate_path().exists(), "a gate file was written");
    let window = window_of(unaudited.root());
    assert_eq!(window.labels_total, 0, "{window:#?}");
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

/// The proposal id the history fixtures use.
const PROPOSAL_ID: &str = "a1b2c3d4e5f60718";

/// A `thresholds` proposal line for `DEFAULT_MODEL` at `pre_check` /
/// `option`, recorded with no `devflow.toml` keys.
fn thresholds_line(pre_check: f64, option: f64) -> Value {
    json!({
        "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
        "model": DEFAULT_MODEL, "labels_total": 20, "window_labels": 20,
        "last_label": "20:q20", "outcome": "thresholds",
        "pre_check_threshold": pre_check, "threshold": option,
        "rule_pre_check": {"choice": "chosen", "threshold": pre_check,
                           "answered": 20, "agreeing": 20},
        "rule_option": {"choice": "chosen", "threshold": option,
                        "answered": 20, "agreeing": 20},
        "proposed_pre_check": {"threshold": pre_check, "answered": 20, "agreeing": 20},
        "proposed_option": {"threshold": option, "answered": 20, "agreeing": 20},
        "bounded_by": [], "in_force_threshold": 0.92,
        "in_force_pre_check_threshold": 0.37,
        "explicit_threshold": null, "explicit_pre_check_threshold": null,
    })
}

/// An `escalate_all` proposal line for `DEFAULT_MODEL`.
fn escalate_all_line() -> Value {
    json!({
        "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
        "model": DEFAULT_MODEL, "labels_total": 20, "window_labels": 20,
        "last_label": "20:q20", "outcome": "escalate_all",
        "pre_check_threshold": null, "threshold": null,
        "rule_pre_check": {"choice": "none_qualifies"},
        "rule_option": {"choice": "not_computed"},
        "proposed_pre_check": null, "proposed_option": null,
        "bounded_by": [], "in_force_threshold": 0.92,
        "in_force_pre_check_threshold": 0.37,
        "explicit_threshold": null, "explicit_pre_check_threshold": null,
    })
}

/// The operator's approval of [`PROPOSAL_ID`], in the Plan 08 format.
fn approval_line() -> Value {
    json!({"v": 1, "record": "approval", "proposal_id": PROPOSAL_ID,
           "ts": 2, "approved_by": "op"})
}

/// Write `lines` as the project's `.devflow/calibration.jsonl`.
fn write_history(root: &Path, lines: &[Value]) {
    let path = devflow_core::calibration::calibration_path(root);
    std::fs::create_dir_all(path.parent().expect("the history has a directory"))
        .expect("create .devflow");
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path, text).expect("write the calibration history");
}

/// Ask a two-option `decision` question that Jev scores `a` at accept 0.99 /
/// top 0.91 in a fixture whose history is `history`; the call's fake.
fn ask_scored_at_091(history: &[Value]) -> (AskFixture, AskClient, FakeJev) {
    let fixture = fixture_with("", "");
    write_history(fixture.root(), history);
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
    (fixture, client, fake)
}

#[test]
fn an_approved_threshold_is_in_force_for_the_next_question() {
    let (fixture, client, fake) =
        ask_scored_at_091(&[thresholds_line(0.35, 0.90), approval_line()]);

    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    assert_eq!(fake.request_count(), 1);
}

#[test]
fn a_pending_threshold_is_not_in_force() {
    let (fixture, _client, fake) = ask_scored_at_091(&[thresholds_line(0.35, 0.90)]);

    let gate_id = fixture.wait_for_gate_id();
    assert!(!gate_id.is_empty());
    assert_eq!(fake.request_count(), 1);
}

/// The `auto_answer` object of the fixture's only `question_asked`, once its
/// gate has opened.
fn gated_auto_answer(fixture: &AskFixture) -> Value {
    let gate_id = fixture.wait_for_gate_id();
    common::wait_for(
        || !fixture.events_named("question_asked").is_empty(),
        REPLY_WAIT,
        "the question_asked line",
    );
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert_eq!(asked[0]["gate_id"], gate_id.as_str(), "{asked:#?}");
    asked[0]["auto_answer"].clone()
}

#[test]
fn an_approved_escalate_all_scores_and_escalates() {
    let (fixture, _client, fake) = ask_scored_at_091(&[escalate_all_line(), approval_line()]);

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(
        auto_answer["reason"], "calibrated_escalate_all",
        "{auto_answer}"
    );
    assert_eq!(auto_answer["top_probability"], 0.91, "{auto_answer}");
    assert_eq!(fake.request_count(), 1, "the question was not scored");
}

#[test]
fn a_config_error_escalates_without_asking_jev() {
    let fixture = fixture_with("model = 3", "");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    gated_auto_answer(&fixture);
    assert_eq!(
        fake.request_count(),
        0,
        "Jev was asked under a config error"
    );
}

/// A project with `keys` whose 20 seeded labels make a window that is due;
/// a live `blocking-human` question opens a gate with no Jev request and is
/// answered `a`.
fn answer_a_blocking_human_question_with(keys: &str) -> AskFixture {
    let fixture = fixture_with(keys, "");
    seed_labels(fixture.root(), 20);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "blocking-human",
        "May I delete the release tag?",
        &["a", "b"],
    );
    let gate_id = fixture.wait_for_gate_id();
    answer_gate(&fixture, &gate_id, "a");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert_eq!(
        fake.request_count(),
        0,
        "a blocking-human question was scored"
    );
    assert_after_reply_work_done(client);
    fixture
}

#[test]
fn a_config_error_writes_no_proposal() {
    let broken = answer_a_blocking_human_question_with("exclude_label_phases = \"53.1\"");
    assert!(
        !devflow_core::calibration::calibration_path(broken.root()).exists(),
        "a broken config wrote a proposal: {:#?}",
        calibration_lines(broken.root())
    );

    let valid = answer_a_blocking_human_question_with("");
    let lines = calibration_lines(valid.root());
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert_eq!(lines[0]["labels_total"], 20, "{lines:#?}");
    assert_eq!(lines[0]["threshold"], 0.99, "{lines:#?}");
    assert_eq!(lines[0]["pre_check_threshold"], 0.99, "{lines:#?}");
}

/// Save a stopped run state for `phase` in `root`, with no runner lock.
fn save_stopped_state(root: &Path, phase: u32) {
    let mut state = devflow_core::state::State::new(
        devflow_core::phase_id::PhaseId::new(phase),
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Supervise,
        root.to_path_buf(),
    );
    state.stopped = true;
    devflow_core::workflow::save_state(&state).expect("save a stopped run state");
}

/// `devflow status`'s stdout in `root`; the command must succeed.
fn status_stdout(home: &common::HermeticHome, root: &Path) -> String {
    let output = common::hermetic_devflow(home)
        .current_dir(root)
        .arg("status")
        .output()
        .expect("run devflow status");
    assert!(
        output.status.success(),
        "devflow status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("status prints UTF-8")
}

/// How many lines of `text` are exactly `line`.
fn count_lines(text: &str, line: &str) -> usize {
    text.lines().filter(|candidate| *candidate == line).count()
}

/// The project-level calibration lines print once per `status` call, with
/// no run and with two runs (R1-C8).
#[test]
fn status_prints_the_calibration_lines_once() {
    const CALIBRATION: &str = "  calibration: 8 of 20 labels";
    const THRESHOLDS: &str =
        "  auto-answer thresholds: option from default, pre-check from default";
    let home = common::HermeticHome::new();
    let root = tempfile::tempdir().expect("create the project root");
    std::fs::write(
        root.path().join("devflow.toml"),
        "[auto_answer]\nenabled = true\naudit_rate = 0\n",
    )
    .expect("write devflow.toml");
    seed_labels(root.path(), 8);

    let idle = status_stdout(&home, root.path());
    assert!(idle.contains("stage: idle"), "{idle}");
    assert_eq!(count_lines(&idle, CALIBRATION), 1, "{idle}");
    assert_eq!(count_lines(&idle, THRESHOLDS), 1, "{idle}");

    save_stopped_state(root.path(), 1);
    save_stopped_state(root.path(), 2);
    let two_runs = status_stdout(&home, root.path());
    assert!(two_runs.contains("\nphase 1: "), "{two_runs}");
    assert!(two_runs.contains("\nphase 2: "), "{two_runs}");
    assert_eq!(count_lines(&two_runs, CALIBRATION), 1, "{two_runs}");
    assert_eq!(count_lines(&two_runs, THRESHOLDS), 1, "{two_runs}");
}

/// Run `devflow calibration approve <id> --project <root>` in `fixture`,
/// with `answered_by` as `DEVFLOW_ANSWERED_BY` when given, else unset.
fn approve(fixture: &AskFixture, id: &str, answered_by: Option<&str>) -> std::process::Output {
    let mut command = fixture.devflow();
    command
        .args(["calibration", "approve", id, "--project"])
        .arg(fixture.root());
    match answered_by {
        Some(marker) => command.env("DEVFLOW_ANSWERED_BY", marker),
        None => command.env_remove("DEVFLOW_ANSWERED_BY"),
    };
    command.output().expect("run devflow calibration approve")
}

/// Ask a two-option `decision` question as call `id` that `fake` scores.
fn ask_budget(client: &mut AskClient, id: u64) {
    ask(
        client,
        id,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );
}

#[test]
fn the_operator_approves_the_pending_proposal() {
    let fixture = fixture_with("", "");
    write_history(fixture.root(), &[thresholds_line(0.35, 0.90)]);

    let output = approve(&fixture, PROPOSAL_ID, None);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "approve failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.starts_with(&format!("approved proposal {PROPOSAL_ID}")),
        "{stdout}"
    );
    let lines = calibration_lines(fixture.root());
    assert_eq!(lines.len(), 2, "{lines:#?}");
    let approval = &lines[1];
    assert_eq!(approval["record"], "approval", "{approval}");
    assert_eq!(approval["proposal_id"], PROPOSAL_ID, "{approval}");
    let approved_by = approval["approved_by"]
        .as_str()
        .expect("approved_by is a string");
    assert!(!approved_by.starts_with("agent:"), "{approval}");

    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        DEFAULT_MODEL,
        0.99,
        "a",
        &[("a", 0.91), ("b", 0.09)],
    ))]);
    let mut client = client_for(&fixture, &fake);
    ask_budget(&mut client, CALL_ID);
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
}

#[test]
fn an_agent_marked_caller_cannot_approve() {
    let fixture = fixture_with("", "");
    write_history(fixture.root(), &[thresholds_line(0.35, 0.90)]);
    let path = devflow_core::calibration::calibration_path(fixture.root());
    let before = std::fs::read(&path).expect("read the history");

    let output = approve(&fixture, PROPOSAL_ID, Some("agent:pi"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "an agent approved: {stderr}");
    assert!(stderr.contains("calibration approve"), "{stderr}");
    assert!(stderr.contains("nothing was written"), "{stderr}");
    assert_eq!(std::fs::read(&path).expect("read the history"), before);

    let fake = FakeJev::serve(vec![FakeReply::json(jev_answer(
        DEFAULT_MODEL,
        0.99,
        "a",
        &[("a", 0.91), ("b", 0.09)],
    ))]);
    let mut client = client_for(&fixture, &fake);
    ask_budget(&mut client, CALL_ID);
    assert!(!fixture.wait_for_gate_id().is_empty());
}

/// A pending proposal at option 0.97 and pre-check 0.2, measured as Plan 12
/// measures it under an explicit `pre_check_threshold = 0.2`.
fn pinned_pre_check_line() -> Value {
    let mut line = thresholds_line(0.2, 0.97);
    line["explicit_pre_check_threshold"] = json!(0.2);
    line["in_force_pre_check_threshold"] = json!(0.2);
    line
}

#[test]
fn an_approval_beside_an_explicit_pre_check_below_its_floor_is_in_force() {
    let fixture = fixture_with("pre_check_threshold = 0.2", "");
    write_history(fixture.root(), &[pinned_pre_check_line()]);
    let at_095 = || {
        FakeReply::json(jev_answer(
            DEFAULT_MODEL,
            0.99,
            "a",
            &[("a", 0.95), ("b", 0.05)],
        ))
    };
    let fake = FakeJev::serve(vec![at_095(), at_095()]);
    let mut client = client_for(&fixture, &fake);

    ask_budget(&mut client, CALL_ID);
    let before = answered(&client, CALL_ID);
    assert_eq!(before["answered_by"], "auto:jev", "{before}");
    assert!(
        !fixture.gate_path().exists(),
        "a gate opened before approval"
    );

    let output = approve(&fixture, PROPOSAL_ID, None);
    assert!(
        output.status.success(),
        "approve failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        devflow_core::config::auto_answer_config(fixture.root()).threshold,
        Some(0.97)
    );

    ask_budget(&mut client, CALL_ID + 1);
    assert!(!fixture.wait_for_gate_id().is_empty());
    assert_eq!(fake.request_count(), 2);
}

/// A model the code defaults were not measured for.
const UNMEASURED_MODEL: &str = "jev-1.15.0";

/// A fake Jev reply as `model` picking `a` at accept 0.99 / top 0.99.
fn scoring_a_as(model: &str) -> FakeReply {
    FakeReply::json(jev_answer(model, 0.99, "a", &[("a", 0.99), ("b", 0.01)]))
}

/// With `model` set to a model the defaults were not measured for and no
/// threshold key, Jev scores the question far above the defaults and it
/// still goes to the operator, its scores recorded (R1-C2).
#[test]
fn an_unmeasured_model_escalates_every_question_and_keeps_scoring() {
    let fixture = fixture_with(&format!("model = \"{UNMEASURED_MODEL}\""), "");
    let fake = FakeJev::serve(vec![scoring_a_as(UNMEASURED_MODEL)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(fake.request_count(), 1, "the question was not scored");
    assert_eq!(auto_answer["reason"], "unmeasured_model", "{auto_answer}");
    assert!(auto_answer["top_probability"].is_number(), "{auto_answer}");
    assert_eq!(auto_answer["model"], UNMEASURED_MODEL, "{auto_answer}");
}

/// The control: the same question on the model the defaults were measured
/// for is answered by auto-answer with no gate.
#[test]
fn the_measured_model_keeps_its_defaults() {
    let fixture = fixture_with("", "");
    let fake = FakeJev::serve(vec![scoring_a_as(DEFAULT_MODEL)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    assert_eq!(fake.request_count(), 1);
}

/// `devflow status` in a project with 25 labels scored by `DEFAULT_MODEL`,
/// then 2 scored by `jev-1.15.0`, whose devflow.toml sets `model_key`.
fn status_after_a_model_change(model_key: &str) -> String {
    let home = common::HermeticHome::new();
    let root = tempfile::tempdir().expect("create the project root");
    std::fs::write(
        root.path().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\naudit_rate = 0\n{model_key}\n"),
    )
    .expect("write devflow.toml");
    seed_labels(root.path(), 25);
    seed_labels_by(root.path(), UNMEASURED_MODEL, 25, 2);
    status_stdout(&home, root.path())
}

#[test]
fn after_a_model_change_status_counts_only_the_new_models_labels() {
    let new_model = status_after_a_model_change(&format!("model = \"{UNMEASURED_MODEL}\""));
    assert_eq!(
        count_lines(&new_model, "  calibration: 2 of 20 labels"),
        1,
        "{new_model}"
    );

    // Back on the default model, the other model's questions end its epoch.
    let old_model = status_after_a_model_change("");
    assert_eq!(
        count_lines(&old_model, "  calibration: 0 of 20 labels"),
        1,
        "{old_model}"
    );
}
