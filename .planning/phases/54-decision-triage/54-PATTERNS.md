# Phase 54: Decision Triage - Pattern Map

**Mapped:** 2026-11-24
**Files analyzed:** 21 (new and modified)
**Analogs found:** 18 / 21 (all analog paths are git-tracked source; checked with `git ls-files`)

Line numbers are from the `feature/phase-54` worktree at `c1ce469`.

## File Classification

| New/Modified File | Role | Data Flow | Closest Analog | Match Quality |
|---|---|---|---|---|
| `crates/devflow-core/src/triage.rs` (new) | service (pure logic) | transform | `history.rs` (event fold), `config.rs` (warn-and-default resolve) | partial |
| `crates/devflow-core/src/config.rs` | config | file-I/O | `FallbackAgentKey` (config.rs:456-471), `capture_retention_with` (config.rs:221-246) | exact |
| `crates/devflow-core/src/state.rs` | model | CRUD | `fallback_consumed` field (state.rs:302-310) | exact |
| `crates/devflow-core/src/events.rs` | config (event contract) | event-driven | `QUESTION_*` consts (events.rs:205-223) | exact |
| `crates/devflow-core/src/history.rs` | utility (renderer) | transform | `question_rows` (history.rs:145-180) | exact |
| `crates/devflow-core/src/prompt.rs` | utility (renderer) | transform | `note_block` / `note_markers` (prompt.rs:282-331) | exact |
| `crates/devflow-core/src/agents/codex.rs` | provider (driver) | request-response | `interactivity_mode` (codex.rs:136-145), `ask_wiring` (codex.rs:105-126) | exact |
| `crates/devflow-core/src/agents/antigravity.rs` (if #331 spike passes) | provider (driver) | request-response | `PiDriver::ask_support`/`ask_wiring` (pi.rs:77-120) | role-match |
| `crates/devflow-cli/src/triage_client.rs` (new) | service (transport) | request-response | none (no HTTP in workspace) | none |
| `crates/devflow-cli/src/ask_server.rs` | controller (MCP tool) | request-response | itself: `AskServer::call` (ask_server.rs:633-662) | exact |
| `crates/devflow-cli/src/commands.rs` (ledger, override, answerer, status, discard) | controller (CLI verbs) | CRUD over events | `history_cmd` (commands.rs:5024-5036), `gate_answer_report` (commands.rs:3998-4045), `fallback_line` (commands.rs:3341-3349) | exact |
| `crates/devflow-cli/src/main.rs` | route (clap) | request-response | `GateCmd::Answer` (main.rs:344-364), `Command::Gate` (main.rs:177-180), `__ask` hidden (main.rs:117-128), `fallback_agent` flag (main.rs:84-93) | exact |
| `crates/devflow-cli/src/pipeline_launch.rs` | service (launch seam) | transform | `prepare_stage_launch` (pipeline_launch.rs:138-142) | exact |
| Hidden measurement subcommand (CLI) + corpus file under user data dir | utility (batch) | batch / file-I/O | `__ask` hidden command (main.rs:117); `registry::cache_dir` (registry.rs:53-62) for the dir | role-match |
| `crates/devflow-cli/tests/common/fake_jev.rs` (new) | test (fixture) | request-response | none (no `TcpListener` anywhere under `crates/`) | none |
| `crates/devflow-cli/tests/triage_e2e.rs` (new) | test (e2e) | request-response | `tests/ask_e2e.rs` + `tests/common/ask_client.rs` | exact |
| `crates/devflow-cli/tests/common/ask_client.rs` | test (fixture) | — | itself: `AskOverrides` (ask_client.rs:151-158) | exact |
| `crates/devflow-cli/tests/discard_debris_e2e.rs` (D-16 test) | test (e2e) | CRUD | itself | exact |
| `deny.toml` + `crates/devflow-cli/Cargo.toml` (ureq, D-21) | config | — | `[licenses] exceptions` (deny.toml:102-106, empty) | role-match |
| Docs (`docs/guides/` or OPERATIONS.md) / `doc-check-allowlist.toml` / `.planning/user/DEV-SETUP-CHECKLIST.md` | config (docs) | — | existing doc_check contract | role-match |
| `.planning/ROADMAP.md` criterion 1 + `.planning/REQUIREMENTS.md` TRIAGE-01 reword (D-22) | docs | — | — | none needed |

## Pattern Assignments

### `crates/devflow-core/src/triage.rs` (new, pure logic, transform)

**Analogs:** `history.rs` for reading the log; `config.rs` for resolve-with-warning; `question.rs` for the types it consumes (`QuestionSpec`, `QuestionChoice`, `AskAnswer`).

**Event-log read pattern** (history.rs:28-43) — copy for the ledger fold and the corpus miner; filter on `v == 1` and phase, sort by `(ts, line index)`:
```rust
let mut indexed_events = std::fs::read_to_string(events::events_path(project_root))
    .unwrap_or_default()
    .lines()
    .enumerate()
    .filter_map(|(index, line)| {
        let event = serde_json::from_str::<serde_json::Value>(line).ok()?;
        (event.get("v").and_then(|v| v.as_u64()) == Some(1)
            && phase.matches_json(event.get("phase")))
        .then(|| { let timestamp = event.get("ts").and_then(|ts| ts.as_u64()).unwrap_or(0);
                   (timestamp, index, event) })
    })
    .collect::<Vec<_>>();
indexed_events.sort_by_key(|(timestamp, index, _)| (*timestamp, *index));
```
Note: the ledger needs every phase entry, so the corpus miner over other projects reuses this with no phase filter (or loops phases).

**Fold rule to preserve** (history.rs:164-168): history prints a second `question_answered`/`question_closed` for an id as "ignored", so an override must be its own `question_overridden` kind (RESEARCH Pattern 3).

**Threshold resolve:** follow the warn-and-default shape below (config.rs), but the default for an invalid value is escalate-all (D-07), not a number. Response parsing: index required fields and fail the parse on absence; no `.get().unwrap_or(0.0)` (global rule, RESEARCH Pattern 2).

**Semver:** new pub module, enums, fns are additive. Do not add fields to `AskAnswer` (question.rs:316) or `GateResponse` (gates.rs:180).

---

### `crates/devflow-core/src/config.rs` (config, `[triage]` keys)

**Analog:** `FallbackAgentKey` (config.rs:456-471) — crate-private key struct because `DevflowConfig` is pub, all-pub fields, not `#[non_exhaustive]`:
```rust
#[derive(serde::Deserialize)]
struct FallbackAgentKey {
    #[serde(default)]
    fallback_agent: Option<String>,
}
```
Public resolver delegates to a `_to(&mut dyn Write)` twin for testable warnings (config.rs:495-500):
```rust
pub fn fallback_agent(project_root: &Path) -> Result<Option<AgentKind>, String> {
    fallback_agent_to(project_root, &mut std::io::stderr())
}
```
**Warn-and-default shape** (config.rs:221-246) — a bad value logs `tracing::warn!` AND writes a `warning:` line to `err`, then falls back:
```rust
Err(error) => {
    tracing::warn!(value, %error, "invalid DEVFLOW_CAPTURE_RETENTION; using devflow.toml or default");
    let _ = writeln!(err, "warning: DEVFLOW_CAPTURE_RETENTION={value:?} is not a count ({error}); \
                     using devflow.toml or the default");
}
```
Difference: `fallback_agent` is fail-hard on a bad value; triage keys must instead fail-safe (bad `enabled` → off, bad threshold → escalate-all) with the warning line.

---

### `crates/devflow-core/src/state.rs` (model, per-run off flag)

**Analog:** state.rs:302-310 — `State` is `#[non_exhaustive]` (state.rs:34), so a `#[serde(default)]` bool is additive; document what `false` means for older state files:
```rust
/// `false` means EITHER "the fallback has not been used" OR "the state was
/// written by a binary predating this field" — both behave identically.
#[serde(default)]
pub fallback_consumed: bool,
```

---

### `crates/devflow-core/src/events.rs` (event contract)

**Analog:** events.rs:205-223 — the field list lives in the doc comment on the first const; new kinds get a one-line doc pointing there:
```rust
/// A question was answered; fields under [`QUESTION_ASKED`].
pub const QUESTION_ANSWERED: &str = "question_answered";
/// The `policy` value of a `question_answered` event: the operator answered
/// the question gate.
pub const ANSWERING_POLICY_OPERATOR_VIA_GATE: &str = "operator_via_gate";
```
Add `QUESTION_OVERRIDDEN`, `TRIAGE_FALLBACK`, `ANSWERING_POLICY_TRIAGE`, `RUN_DISCARDED` the same way and extend the field-list doc. Emit only through `events::emit(project_root, phase, kind, json!{...})` (events.rs:36).

---

### `crates/devflow-core/src/history.rs` (renderer)

**Analog:** `question_rows` (history.rs:145-180). The answered row already prints the answerer and policy, so #343 and triage need only a new arm for `question_overridden` and a gate-less `question_asked` (no `gate_id`):
```rust
Some(events::QUESTION_ANSWERED) => format!(
    "  answer {id}: {} by {} via {}\n",
    answer_text(event),
    text_field(event, "answered_by"),
    text_field(event, "policy")
),
```
Absent-field rendering uses `MISSING_FIELD` (history.rs:156-157) — reuse for an escalated entry with no answer in human output; in JSON output the key must be absent (criterion 2).

---

### `crates/devflow-core/src/prompt.rs` (override block renderer, D-17)

**Analog:** `note_block` (prompt.rs:322-328), private; add a new pub fn beside it that calls it, so operator free text cannot close its own block:
```rust
fn note_block(introduction: &str, note: &str) -> Option<String> {
    let note = sanitize_note(note);
    if note.is_empty() { return None; }
    let (begin, end) = note_markers(&note);
    Some(format!("{introduction}\n\n{begin}\n{note}\n{end}\n\n"))
}
```
Do not add a field to `StageIntent` (pub enum with pub struct-variant fields, prompt.rs:162) — semver break. Snapshot-test the block with insta like the existing note tests.

---

### `crates/devflow-core/src/agents/codex.rs` (#330)

**Refusal to flip if the spike passes** (codex.rs:136-145):
```rust
fn interactivity_mode(&self, stage: crate::stage::Stage) -> InteractivityMode {
    match stage {
        Stage::Plan => InteractivityMode::RequiresExistingArtifact,
        _ => InteractivityMode::HeadlessSafe,
    }
}
```
Enforced at commands.rs:1067, :1232 and preflight.rs:720 (per RESEARCH; check before editing).
**Key forwarding (Pitfall 6):** add an `env_vars=[...]` entry to the `-c mcp_servers.devflow.*` override list (codex.rs:115-123), quoted with the existing `quoted` closure:
```rust
let overrides = [
    format!("command={}", quoted(exe)),
    format!("args=[{server_args}]"),
    format!("tool_timeout_sec={}", ASK_HOLD_CAP_SECS + ASK_CLIENT_TIMEOUT_MARGIN_SECS),
    format!("default_tools_approval_mode={}", quoted("approve")),
    "enabled=true".to_string(),
];
```

---

### `crates/devflow-core/src/agents/antigravity.rs` (#331, conditional on spike)

**Analog:** `PiDriver` (pi.rs:77-120). Agy today inherits the default refusal (agents/mod.rs:237-245):
```rust
fn ask_support(&self) -> Result<(), String> { Err(no_ask_registration(self.name())) }
fn ask_wiring(&self, _reg: &AskRegistration) -> Result<AskWiring, String> { Err(no_ask_registration(self.name())) }
```
Pi's override builds the server JSON with `serde_json::json!` from `reg.utf8_paths()` and `reg.server_args()` plus `--hold-cap-secs`, and returns `AskWiring { args, placement: ArgPlacement::BeforeLast, file: Some((path, text)) }` (pi.rs:91-120). An agy `--settings '{"mcpServers":{…}}'` route would be `file: None` with the JSON in `args`. `AskRegistration` (agents/mod.rs:80) is pub with pub fields: no new field.

---

### `crates/devflow-cli/src/ask_server.rs` (triage plug point)

**Insertion point** — `AskServer::call` (ask_server.rs:633-662); triage goes in the `recall_id == None` arm, after `check_run_binding` and before `self.hold(...)`:
```rust
if let Err(why) = check_run_binding(&self.args) {
    return Some(tool_error(&why));
}
let question = match recall_id {
    None => OpenQuestion { spec, deadline: control.arrived + Duration::from_secs(self.args.timeout_secs), gate: None },
    Some(id) => match self.open.remove(&id) { /* re-call: no triage */ },
};
self.hold(question, control)
```
A decided question returns `Some(answered_result(&answer))` and records it in `self.finished` without `take_ask_lock` / `open_question_registered`.

**Wording to change** — `answered_result` (ask_server.rs:821-832) hard-codes the operator:
```rust
QuestionChoice::Option { option_id } => format!("The operator chose option `{option_id}`."),
QuestionChoice::Text { text } => format!("The operator answered: {text}"),
```
**Event emit** — `emit_question_asked` (ask_server.rs:1122-1138) always writes `gate_id`; a decided question needs a variant with `gate_id` absent and a `triage` object (and `run_started_at`, from `AskArgs`, for D-16).
**Answerer copy** — ask_server.rs:1255-1263 copies `responded_by` into `answered_by` (`unwrap_or_else(|| "unknown")`); keep the copy, the prefix comes from the CLI side.

---

### `crates/devflow-cli/src/commands.rs` (ledger, override, answerer, status, discard)

**`ledger <phase>` analog:** `history_cmd` (commands.rs:5024-5036) — resolve phase, call a core fold, print:
```rust
pub(crate) fn history_cmd(project_root: &Path, phase: Option<PhaseId>) -> Result<(), CliError> {
    let phase = match phase { Some(phase) => phase, None => single_active_phase(project_root)?.ok_or_else(|| {
        CliError::Message("no active phase — pass a phase number to `devflow history`".into()) })?, };
    println!("{}", history::render_timeline(&history::attempt_timeline(project_root, phase)));
    Ok(())
}
```
**`ledger override` refusals analog:** `gate_answer_report` (commands.rs:3998-4045) — validate before writing, each refusal names the right verb and says nothing was written:
```rust
if gate.gate_kind != Some(GateKind::Question) {
    return Err(CliError::Message(format!(
        "phase {phase} {stage}'s gate is not a question gate, so `gate answer` cannot answer \
         it; no response was written. Answer it with `devflow gate approve`, ..."
    )));
}
if let QuestionChoice::Option { option_id } = choice
    && !spec.options.iter().any(|offered| offered.id == *option_id)
{ /* "`{option_id}` is not an option ...; no response was written. The options offered: ..." */ }
```
Apply to: unknown id (D-15, events.jsonl byte-identical), open escalated (D-18, name `gate answer`), discarded run (D-16, name discard).
**Answerer resolver (#343)** — replace the two duplicated reads (commands.rs:3892-3895 and 4007-4010) with one fn:
```rust
let responded_by = std::env::var("USER")
    .ok()
    .filter(|user| !user.is_empty())
    .unwrap_or_else(|| "devflow-cli".into());
```
A new `DEVFLOW_ANSWERED_BY` read is a doc_check literal (docs or allowlist in the same change).
**Status line (D-19)** — model on `fallback_line` (commands.rs:3341-3349), pushed in `status_run_lines` (commands.rs:3354-3378) after `lines.push(fallback_line(state));`:
```rust
fn fallback_line(state: &State) -> String {
    match state.fallback_agent {
        Some(agent) if state.fallback_consumed => format!("  fallback: spent ({agent} already took over this run)"),
        Some(agent) => format!("  fallback: armed ({agent} takes over if Code is rate-limited)"),
        None => "  fallback: none".to_string(),
    }
}
```
`status_run_lines` takes only `&State`; the triage line needs the events read, so it takes `project_root` too or is pushed by the caller (commands.rs:~3460 reads per-phase events).
**Discard (D-16)** — `discard` (commands.rs:2194-2215) emits no event today; emit `run_discarded {started_at}` from `existing` state once removal succeeds. Never touch `events.jsonl`.

---

### `crates/devflow-cli/src/main.rs` (clap surface)

**Subcommand group analog** (main.rs:177-180):
```rust
Gate {
    #[command(subcommand)]
    action: GateCmd,
},
```
`ledger <phase>` plus `ledger override <phase>` needs `args_conflicts_with_subcommands` or a `ledger list` spelling (Pitfall 8); test both spellings.
**Override flags analog** — `GateCmd::Answer` (main.rs:344-364): `phase: PhaseId` positional, `#[arg(long)] option: Option<String>`, `#[arg(long)] text: Option<String>`, `#[arg(long, default_value = ".")] project: PathBuf`; dispatch reuses `answer_choice(option, text)?` (main.rs:603).
**Per-run off flag** — a bool like `no_worktree` (main.rs:64) on `Start` and `Resume`, doc-commented; `fallback_agent` (main.rs:84-93) shows the doc style that names `devflow.toml` precedence.
**Hidden measurement tool** — `#[command(name = "__ask", hide = true)]` (main.rs:117) pattern, e.g. `__triage-measure`. Every new `Command` variant is a doc_check item.

---

### `crates/devflow-cli/src/pipeline_launch.rs` (D-17 delivery)

**Analog:** `prepare_stage_launch(state: &mut State, prompt: String, archived_stage: Option<Stage>)` (pipeline_launch.rs:138-142) — receives the final prompt for every launch path (default from `default_stage_prompt`, pipeline_launch.rs:70-105; loop-back override from pipeline_gate.rs:332). Append the override block to `prompt` at the top of this fn, before the driver builds the command. Existing pin test: `every_no_override_launch_renders_through_default_stage_prompt` (named at pipeline_launch.rs:69).

---

### Corpus data dir (measurement tool)

**Analog:** `registry::cache_dir` (registry.rs:53-62) — mirror for the data dir, with `XDG_DATA_HOME` and `.local/share`:
```rust
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("DEVFLOW_CACHE_DIR") { return Some(PathBuf::from(dir)); }
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") { return Some(PathBuf::from(dir).join("devflow")); }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".cache").join("devflow"))
}
```
No `dirs` crate (registry.rs:51-52). A `DEVFLOW_DATA_DIR` literal is a doc_check item. Corpus file 0600, never committed (D-05).

---

### `crates/devflow-cli/tests/triage_e2e.rs` + `tests/common/ask_client.rs`

**Analog:** `tests/ask_e2e.rs:51-54`:
```rust
#[test]
fn a_call_blocks_until_answered_and_returns_the_option() {
    let fixture = AskFixture::new(Stage::Code);
    let mut client = AskClient::spawn(&fixture);
```
**Harness seam to extend** — `AskOverrides` (ask_client.rs:151-158) has no env slot; add one (e.g. `env: Vec<(String, String)>`) applied in `spawn_with` (ask_client.rs:175-200) next to the existing `.env_remove(devflow_core::gates::GATE_NOTIFY_CMD_ENV)`, so `TYPESAFE_BASE_URL`/`TYPESAFE_API_KEY` reach only the child (no process-global env). Triage on/off comes from the fixture's `devflow.toml` / saved `State`, not argv.

### `crates/devflow-cli/tests/discard_debris_e2e.rs` (D-16)

Uses `mod common;`, `common::hermetic_devflow`, and the `git(root, args)` helper (discard_debris_e2e.rs:7-30). Add the ledger-survives-discard test here, with the override-refused-naming-discard assertion on message text.

### `deny.toml` + `crates/devflow-cli/Cargo.toml` (D-21)

Global allow-list (deny.toml:89-94) stays `MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `Unicode-3.0`. Fill the empty per-crate list (deny.toml:102-106) in its documented form:
```toml
exceptions = [
    #{ allow = ["Zlib"], crate = "adler32" },
]
```
Crates per RESEARCH's probe: ring (ISC), untrusted (ISC), rustls-webpki (ISC), subtle (BSD-3-Clause), webpki-roots (CDLA-Permissive-2.0). Verify the list with `cargo deny check licenses` after `cargo add -p devflow ureq@3 --no-default-features -F rustls`; update `.planning/user/DEV-SETUP-CHECKLIST.md` in the same commit.

## Shared Patterns

### Fail-safe resolution with a warning line
**Source:** `config.rs:221-246` (`capture_retention_with`)
**Apply to:** triage `enabled`, `threshold`, `pre_check_threshold`, `model`; every invalid value resolves to off/escalate-all, never to decide.

### Refusal messages name the right verb and say nothing changed
**Source:** `commands.rs:4017-4022` (`gate answer` on a non-question gate)
**Apply to:** `ledger override` (unknown id, open question → `gate answer`, discarded run → discard), CLI refusal of `--answered-by triage:*`. Tests assert on message text.

### Event append only via `events::emit`
**Source:** `events.rs:36` (fail-soft, whole-line O_APPEND)
**Apply to:** `question_asked`/`question_answered` triage fields, `question_overridden`, `triage_fallback`, `run_discarded`.

### Semver-additive core changes
**Source:** crate-private key struct (config.rs:456-471), `#[non_exhaustive] State` (state.rs:34)
**Apply to:** all devflow-core edits. No new fields on `AskAnswer`, `GateResponse`, `DevflowConfig`, `AskRegistration`, `StageIntent`. Run the CLAUDE.md semver-checks command before committing.

### doc_check coverage
**Apply to:** every `std::env::var("DEVFLOW_…")`/`var_os(` literal (e.g. `DEVFLOW_ANSWERED_BY`, `DEVFLOW_DATA_DIR`) and every new `Command` variant (`Ledger`, the hidden measurement command), in the same change. `TYPESAFE_*` reads are not `DEVFLOW_*` literals, but document them for operators anyway.

## No Analog Found

| File | Role | Data Flow | Reason |
|---|---|---|---|
| `crates/devflow-cli/src/triage_client.rs` | service (transport) | request-response | No HTTP client anywhere in the workspace; use ureq 3 API docs (find-docs / ctx7), one `fn(request) -> Result<Response, TriageFailure>` seam, 10 s timeout, key never in errors or events |
| `crates/devflow-cli/tests/common/fake_jev.rs` | test fixture | request-response | No `TcpListener` under `crates/`; use RESEARCH.md "Code Examples" sketch (loopback `127.0.0.1:0`, status/body/delay, request capture) |
| ROADMAP/REQUIREMENTS reword (D-22) | docs | — | Text edit only |

## Metadata

**Analog search scope:** `crates/devflow-core/src/{config,state,events,history,prompt,registry,question}.rs`, `crates/devflow-core/src/agents/{mod,codex,pi}.rs`, `crates/devflow-cli/src/{ask_server,commands,main,pipeline_launch}.rs`, `crates/devflow-cli/tests/{ask_e2e,discard_debris_e2e}.rs`, `crates/devflow-cli/tests/common/ask_client.rs`, `deny.toml`
**Files scanned:** 16
**Pattern extraction date:** 2026-11-24
