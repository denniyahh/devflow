# Phase 54: Decision Triage - Research

**Researched:** 2026-11-24
**Domain:** calibrated-model triage of `devflow_ask` questions (TypeSafe Jev HTTP API), event-log ledger, answerer provenance, codex/agy discuss route
**Confidence:** HIGH for the Jev contract and the DevFlow seams (read this session); MEDIUM for the corpus figures (counted with ad-hoc scripts, not a parser); LOW for codex/agy runtime behaviour (spike-only facts).

<user_constraints>
## User Constraints (from CONTEXT.md)

### Locked Decisions

#### Model (gray area B, settled by the operator up front)
- **D-01:** The model is **TypeSafe's Jev, through its hosted API**. Laya is dropped ("not realistic on this
  hardware"), so there is no Jev-vs-Laya bake-off. The roadmap's "bake-off" becomes a measurement of Jev alone
  (D-02..D-05), and its record still names the model, the corpus and the scores (criterion 1). The `typesafe-ai`
  skill and the live TypeSafe docs (https://docs.typesafe.ai/llms.txt) are the API reference. Do not use training
  data for the API's shape. — **Reversibility:** costly — a second model would mean a model-agnostic client
  boundary and a new measurement.

#### Corpus and measurement (gray area A)
- **D-02:** **The corpus is mined from the operator's own past answers**: answered gates in `.devflow/events.jsonl`
  whose answerer is the operator, and the answers in `*-DISCUSSION-LOG.md` files. Picks marked `[auto]` are excluded,
  and so are answers given by an agent or session (#343: only operator answers are reference labels). Each entry is
  labelled: question, options, context, the operator's answer (option id or free text), project, and source.
- **D-03:** **"Training" means precedent, not fine-tuning.** Jev has no training endpoint. Each question goes to Jev
  with relevant past answers from the corpus as precedent. The operator approved sending past answers to TypeSafe's
  API.
- **D-04:** **Every GSD project on the host is mined for scoring** (DevFlow, wsx, universal-dev-env, and any other
  project under the operator's GitHub directory with `.planning/`). **At run time, precedents come only from the
  project being run.**
- **D-05:** **The raw corpus stays local** under the user data dir (for example `~/.local/share/devflow/`) and is
  never committed: the denniyahh/devflow repo is public. The committed phase record holds only counts and scores
  (corpus size per project and per kind, agreement, calibration, the threshold chosen, the recommendation baseline,
  the free-text miss count). Tests use synthetic fixtures. — **Reversibility:** reversible.
- **D-06 (Claude's call, stated to the operator):** Scoring is **leave-one-out**: a question's own answer is never
  among its precedents, or the agreement figure would be inflated.
- **D-07:** **The threshold rule, fixed before scoring:** the default threshold is the lowest one at which Jev
  matched the operator on at least 95% of the questions it would have answered, with at least 20 such questions
  (leave-one-out). If no threshold qualifies, **the shipped default escalates everything**. A configured threshold
  overrides the default. An unparsable or out-of-range value falls back to escalate-all, never to "decide
  everything" (the fail-safe pattern from Phase 23's threshold knobs).

#### What triage may decide (gray area C)
- **D-08:** Triage may answer **`discuss` and `decision`** questions. **`blocking-human` always goes to the operator**,
  whatever the score.
- **D-09:** **Off by default; switched on per project** by a project config key. A `devflow start` / `resume` flag
  turns it off for one run. Config and flag names are left to the planner (each `DEVFLOW_*` env read and any new
  `Command` variant must be in the docs or `doc-check-allowlist.toml`, per the repo traps).
- **D-10:** **Jev never sees the agent's `recommended` option.** The record also reports a baseline: how often the
  operator picked the agent's recommendation. Jev has to beat it for the measurement to mean anything.
- **D-11:** **A free-text answer in the corpus counts as a miss** for Jev, whatever it picked. **At run time a yes/no
  (`noul`) pre-check comes first**: "would the operator accept one of these options as offered?" A low score
  escalates before any option is scored. That costs one extra Jev call per question; the operator accepted it. The
  pre-check's threshold is measured on the same corpus (text answers are its positives), by the same rule written
  down before scoring.
- **D-12 (Claude's call):** An auto-answer records `answered_by` as `triage:jev`, and its policy as triage (not
  `operator_via_gate`). An escalated question opens a gate exactly as Phase 53 does, and the notify hook fires.

#### Provenance (#343, Claude's call within the roadmap criterion)
- **D-13:** `answered_by` takes one of three values: the operator, `agent:<name>` (a delegated agent or session), or
  `triage:jev`. It shows in the events, `history` and `gate show`. An answer with no agent marker records the
  operator (criterion 6 control). Only operator answers count as corpus labels.

#### Ledger and override (gray area D)
- **D-14:** **The ledger is a view over `.devflow/events.jsonl`**, with no second file. Triage adds its fields to the
  question events (the yes/no pre-check score, the top option's probability, the threshold in force, the policy,
  answered_by) and adds a `question_overridden` event. A model failure adds a fallback event (D-19).
- **D-15:** Verbs: **`devflow ledger <phase>`** lists decided and escalated entries in separate sections. An
  escalated entry has **no chosen answer, the field absent rather than an empty string**, until the operator answers
  (criterion 2 control). **`devflow ledger override <phase> --question-id <id> (--option <id> | --text <t>)`**
  records the override. An id not in the ledger is refused and changes nothing (criterion 3 control). Both are new
  `Command` surface: docs or allowlist in the same change.
- **D-16:** **The ledger survives `devflow discard`**, and a discard test proves it. Overriding a question from a
  discarded run is refused with a message naming discard.
- **D-17:** **An override is carried into the next launch's prompt.** The next stage DevFlow launches for the phase
  (any stage, including a resume) gets a prompt section: the operator overrode question X, the answer is now Y (was
  Z), revisit work that depended on it. DevFlow reruns nothing itself and does not interrupt a live stage. The ledger
  shows both the original decision and the override (criterion 3).
- **D-18 (Claude's call):** Overriding an **escalated question that is still open is refused**, naming `gate answer`
  (one verb, one job). Any answered question can be overridden, whether triage or the operator answered it. An
  override is an operator answer: it becomes that question's corpus and precedent label, replacing the earlier
  answer.

#### Fallback (TRIAGE-04, Claude's call within the roadmap criterion)
- **D-19:** These all escalate every question to the operator policy: no TypeSafe API key, an unreachable endpoint, a
  call error, a timeout, or a response that will not parse. The run says so on the event log and in `status`, and
  nothing is auto-decided. **Control:** the same fixture with a fake Jev that answers decides the above-threshold
  questions, so the fallback comes from the model's absence and not from triage being off. Tests use a fake Jev
  endpoint; no test calls TypeSafe.

#### Codex and antigravity discuss route (#330, #331)
- **D-20:** Run as the roadmap's criterion 5 states: a spike per agent. The agent either takes the in-Plan discuss
  route (a real discuss question reaches the operator as a `discuss` gate, and its scripted answer appears in the
  written CONTEXT.md) or the spike record says why it cannot and the named refusal stays. **Control:** with a
  CONTEXT.md present, no discuss gate opens. Lesson from 53.2-16: put the proof marker in content the agent must keep,
  not in a prefix it can strip.

### Claude's Discretion
- Config key and flag names, the corpus file format and its location under the user data dir, the event field names,
  the `ledger` output layout, the precedent selection method (how many, and how "relevant" is judged), the HTTP client
  crate (the workspace has no async runtime, so a blocking client), and the shape of the scoring tool (a hidden
  subcommand or a dev-only binary).

### Deferred Ideas (OUT OF SCOPE)
- Laya as a local alternative: dropped for this hardware. It could return with a model-agnostic client if the
  hardware changes.
- Remote operator replies (REMOTE-01/02): a later milestone, unchanged.
</user_constraints>

<phase_requirements>
## Phase Requirements

| ID | Description | Research Support |
|----|-------------|------------------|
| TRIAGE-01 | Calibrated model scores each question's candidates; above threshold (or `route: auto`) DevFlow answers, else operator policy | Jev contract (§Jev HTTP contract), threshold on `probabilities[choice]` not `confidence` (Pitfall 1), plug point in `AskServer::call` before `hold` (Pattern 1); `route: auto` has no Jev analogue (Open Q1) |
| TRIAGE-02 | Ledger: question, options, chosen answer, probability/route, policy | Ledger = fold over `question_*` events (Pattern 3); additive fields on `question_asked`/`question_answered` |
| TRIAGE-03 | List ledger decided vs escalated; override re-opens to agent on next launch | `ledger` verbs, `question_overridden` event, override block appended in `prepare_stage_launch` seam (Pattern 4); discard keeps events (verified) |
| TRIAGE-04 | Unavailable/failing model falls back and says so; never auto-decides | `triage_fallback` event + `status` line (Pattern 5); every error path returns Escalate by type (Pattern 2) |
| #330 | codex in-Plan discuss route or named refusal | `RequiresExistingArtifact` at codex.rs:142; codex already registers `devflow_ask`; workflow-style prompt already carries the discuss branch (prompt.rs:500-519, 688-717) |
| #331 | antigravity per-launch `devflow_ask` + discuss route or named refusal | agy driver has no `ask_support` override → default refusal (agents/mod.rs:237-245); candidate routes `--settings` (session-only JSON) and ACP — unproven (Open Q4) |
| #343 | Answerer provenance: operator vs `agent:<name>` | `responded_by` = `$USER` at commands.rs:3892-3895 and :4007-4010 → `answered_by` at ask_server.rs:1258-1262; prefix scheme keeps pub types unchanged (Pattern 6) |
</phase_requirements>

## Project Constraints (from CLAUDE.md)

- `devflow-core` is published: changing/removing a `pub` item or variant is semver. Prefer additive; run `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (exit 0 with non-zero `Checked N checks`).
- Tests: `cargo test -p devflow-core --lib`; `cargo test -p devflow --bin devflow` (CLI package is `devflow`, binary-only); full `scripts/check.sh all`; container parity `scripts/check-in-container.sh`.
- Gates: one named test per command, `cargo nextest run -p <pkg> --lib --no-tests=fail -E 'test(=module::path::name)'` (`--bin devflow` for CLI), chained with `&&`. No `rg -c`/filtered `cargo test` as a gate. Prefer a named Rust test over a shell pipeline.
- Every literal `std::env::var("DEVFLOW_…"` / `var_os(` / `env_value(` under `crates/` (tests included) and every `Command` variant must be named in README/ARCHITECTURE/CONTRIBUTING/OPERATIONS.md or `docs/guides/`, or allowlisted in `doc-check-allowlist.toml`, in the same change. `doc_check` also runs docs→source: a documented flag must exist.
- `build.rs` embeds commit+dirty: never compare a rebuilt binary's sha256.
- `core.fileMode=false`: exec bit via `git add <f> && git update-index --chmod=+x <f>`.
- Phases run in `.worktrees/phase-N`; dogfood rule: phases driven by `devflow start`; defects found while dogfooding are filed as GitHub issues, not bypassed.
- Tooling/CI/hook changes update `.planning/user/DEV-SETUP-CHECKLIST.md` in the same commit (relevant if `deny.toml` changes).
- Global rules (operator): no process-global env mutation in tests (set env on the spawned subprocess); fixtures in `TempDir` with `HOME`/`XDG_*` pointed at scratch; each control asserts on the intended failure text; regex alternation never stands in for two required facts.

## Summary

Jev is one endpoint, `POST https://api.typesafe.ai/v1/systemone`, `Authorization: Bearer <key>`, body `{model, state, questions}`, where `questions` is a map of named questions typed `choice` (criteria map of option name → description) or `noul` (yes/no). A choice answer returns `choice`, `confidence` and `probabilities` per option; a noul answer returns one number `noul` in 0..1. Errors are plain HTTP statuses with a JSON `detail` (400, 401, 413, 415, 422, 429, 529). The SDK's defaults are `TYPESAFE_API_KEY`, `TYPESAFE_BASE_URL`, model `jev-latest`, 10 s per HTTP operation. Price is $0.042 per million input tokens, output free; the whole corpus measurement costs cents. The docs say to threshold the chosen option's probability, not `confidence` (confidence depends on option count), and to pin a versioned model id (`jev-1.14.0`) when thresholds were tuned on it.

Triage plugs into `AskServer::call` (crates/devflow-cli/src/ask_server.rs:634-662) after payload validation and run binding, before `hold` opens a gate, and only for a first call (no `question_id` re-call). A decided question returns `AskAnswer` straight away with `answered_by: "triage:jev"`; an escalated or failed one falls through to the unchanged Phase 53 gate path. The ledger is a fold over the existing `question_asked`/`question_answered`/`question_closed` events plus new `question_overridden` and `triage_fallback` events; `discard` never touches `.devflow/events.jsonl` (verified by reading `discard`, `discard_debris`, `remove_discarded`), but it emits no event either, so the "refuse an override from a discarded run" rule needs a new `run_discarded` event or a run id on question events. Answerer provenance fits in the existing `responded_by: Option<String>` / `answered_by: String` fields as a prefix (`agent:<name>`, `triage:jev`, else operator), which leaves every pub struct unchanged.

The workspace has no HTTP stack at all, and its `deny.toml` license allowlist is MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception and Unicode-3.0. `ureq` 3.5.2 with rustls fails `cargo deny check licenses` on five crates (ISC, BSD-3-Clause, CDLA-Permissive-2.0), checked this session with a control. So the HTTP client is an operator choice: widen `deny.toml` for ureq, or spawn the host `curl` with the key on stdin (`-H @-`, checked this session), which adds no dependency.

**Primary recommendation:** Put pure triage logic (request building, response parsing, threshold rule, precedent selection, ledger fold) in a new additive `devflow_core::triage` module with no new dependencies. Put the transport and the triage call in the CLI crate behind one `fn(request) -> Result<Response, TriageFailure>` seam, so the tests use a `std::net::TcpListener` fake Jev. Get the operator's decision on the client (Open Q2) before planning the transport task.

## Architectural Responsibility Map

| Capability | Primary Tier | Secondary Tier | Rationale |
|------------|-------------|----------------|-----------|
| Decide/escalate a question | CLI `__ask` server process (ask_server.rs) | devflow-core `triage` (pure logic) | `__ask` already owns the question lifecycle and gate work (53 D-05); a decided question must reply without a gate |
| Jev HTTP call | CLI crate transport | — | Keeps the published core crate dependency-free; one seam for the fake endpoint |
| Triage config (on/off, thresholds, model) | `devflow.toml` read by a crate-private key struct in core config.rs | `State` field for the per-run off flag | Precedent `FallbackAgentKey` (config.rs:456-471); `State` is `#[non_exhaustive]` (state.rs:34) so a field is additive |
| Ledger list/override | CLI `ledger` command over core fold of events.jsonl | — | D-14: no second file |
| Override delivery | CLI `prepare_stage_launch` / `default_stage_prompt` seam + core prompt block renderer | — | Single rendering seam (pipeline_launch.rs:70-105, 121-127) |
| Fallback visibility | events.jsonl (`triage_fallback`) | `status` line | `status` already reads per-phase events in one pass (commands.rs:3460) |
| Answerer provenance | CLI gate verbs (`responded_by`) | ask_server copies to `answered_by`; history renders it | #343 fix shape |
| Corpus mining + measurement | Hidden CLI subcommand (or dev tool) writing under user data dir | core triage logic reused | D-05: raw corpus local; committed record counts only |
| codex/agy discuss route | core agent drivers (`interactivity_mode`, `ask_support`, `ask_wiring`) | live spike record | #330/#331 |

## Jev HTTP contract (read from live docs this session)

All `[CITED]` from https://docs.typesafe.ai/api.md (OpenAPI 0.2.0), /api/errors.md, /models.md, /confidence.md, /primitives/choice.md, /primitives/noul.md, /sdk/python/api/constants.md, fetched 2026-11-24.

| Fact | Value |
|------|-------|
| Endpoint | `POST https://api.typesafe.ai/v1/systemone`; `GET /v1/models` lists aliases |
| Auth | `Authorization: Bearer <API_KEY>`; 401 = missing/invalid key |
| Env names (SDK) | `TYPESAFE_API_KEY`, `TYPESAFE_BASE_URL` (default `https://api.typesafe.ai`), `TYPESAFE_DEFAULT_MODEL` (default `jev-latest`); SDK `DEFAULT_TIMEOUT = 10.0` s per HTTP operation |
| Request | `{"model": str, "state": str or object or array, "questions": {<name>: Question}}`; `questions` minProperties 1; names are not sent to the model |
| Choice question | `{"type":"choice","instructions":..., "criteria": {<option name>: <description or null>}}`; criteria 1..255 entries; option names AND descriptions are sent to the model |
| Noul question | `{"type":"noul","instructions":..., "criteria": {"true": ..., "false": ...}?}` |
| Choice answer | `{"type":"choice","choice": <name>, "confidence": 0..1, "probabilities": {<name>: 0..1}}` (all required; probabilities sum ≈ 1) |
| Noul answer | `{"type":"noul","noul": 0..1}` (probability of yes; no confidence) |
| Response | `{"model": <versioned id that answered>, "answers": {<name>: Answer}, "usage": {"input_tokens", "output_tokens"}}` |
| Errors | 400 rule break (incl. `max_tokens_exceeded`), 401, 413 (>32 MiB), 415, 422 (`detail` array of `{loc,msg,type}`), 429 rate limit (honour `retry-after`), 529 overloaded |
| Request rules | UTF-8 JSON, no BOM, ≤64 nesting levels, finite numbers only, ≤32 MiB |
| Context | Jev 1.14: 64k tokens per request, 32k per question (state + one question); long-context header raises both to 262k but is slower and less accurate |
| Models | `jev-1.14.0` (from 2026-10-14), `jev-1.13.0`; `jev-latest` → `jev-1.14.0`; aliases move. Docs: "If you have tuned confidence thresholds against one version, send that version's ID instead of the alias" |
| Price | $0.042 per Mtok input; output free |
| Rate limits | per organization, tokens/s and requests/s, in the developer console; not in the docs |
| Data | "Jev is not trained on customer requests or responses"; ZDR for enterprise only |
| Batching | several questions in one request share one ingestion of `state` and are evaluated in parallel, without seeing each other's answers |

Confidence semantics: Choice `confidence` is a transform of the top probability for a fixed option count ("2 options 0.75 → 0.5; 10 options 0.55 → 0.5"), so a threshold on `confidence` means different things for questions with different option counts. The docs' example thresholds on `action.probabilities[action.choice]` [CITED: /confidence.md]. Noul: "A good starting point is 0.7 for yes" [CITED: /primitives/noul.md]. That is a starting point only; D-07 measures the real one.

Recommended request per question (one request, both questions; see Open Q3 on D-11's "one extra call"):

```json
{
  "model": "jev-1.14.0",
  "state": {
    "question": "<spec.question>",
    "context": "<spec.context or omitted>",
    "options": [{"id": "a", "label": "...", "description": "..."}],
    "precedents": [
      {"question": "...", "options": [...], "operator_answer": {"option": "b"}},
      {"question": "...", "options": [...], "operator_answer": {"own_words": "..."}}
    ]
  },
  "questions": {
    "accept": {"type": "noul",
      "instructions": "Would the operator accept one of the offered `options` as offered, rather than answering `question` in their own words? Use `precedents` as evidence of how this operator answers."},
    "pick": {"type": "choice",
      "instructions": "Which offered option would this operator choose for `question`, given `context` and how they answered `precedents`?",
      "criteria": {"a": "<label> — <description>", "b": "..."}}
  }
}
```

`recommended` is never put in `state` (D-10). Criteria keys are the option ids (`MAX_OPTIONS` is 32 ≤ 255 [VERIFIED: crates/devflow-core/src/question.rs:22 `pub const MAX_OPTIONS: usize = 32;`]); the description carries the meaning, because a bare id such as `a` means nothing to the model [CITED: /primitives/choice.md "The option names and their descriptions are both sent to the model"].

## Standard Stack

### Core
| Component | Version | Purpose | Why |
|-----------|---------|---------|-----|
| serde / serde_json (workspace) | 1 (preserve_order) | Build the request, parse the response into typed structs with `deny_unknown_fields` off | Already in both crates [VERIFIED: Cargo.toml workspace.dependencies] |
| toml (workspace) | 1 | `[triage]` table in `devflow.toml` | Already used by config.rs |
| std::process / std::net | std | Transport (curl option) and the fake Jev in tests (`TcpListener`) | Zero new deps; repo rule "no `dirs` crate … zero new dependencies" (registry.rs:50-51) |

### HTTP client: operator decision (Open Q2)
| Option | Deps added | deny.toml | Notes |
|--------|-----------|-----------|-------|
| A. `ureq = { version = "3", default-features = false, features = ["rustls"] }` in `devflow` (CLI) only | ~40 crates incl. rustls 0.23.46, ring 0.17.14, webpki-roots 1.0.12 | **Fails today**: `cargo deny check licenses` rejected ring (`Apache-2.0 AND ISC`), untrusted and rustls-webpki (`ISC`), subtle (`BSD-3-Clause`), webpki-roots (`CDLA-Permissive-2.0`): 5 `error[rejected]`. Control: the same probe crate without ureq printed `licenses ok`, exit 0 [VERIFIED: cargo deny run on a scratch probe with this repo's deny.toml]. Needs ISC, BSD-3-Clause, CDLA-Permissive-2.0 added to `[licenses] allow` | In-process timeouts and typed errors; plain `http://127.0.0.1` works for the fake; ring needs a C compiler, which the Rust image already has for linking [ASSUMED] |
| B. Spawn host `curl` | none | unchanged | Key off argv via headers on stdin: `printf 'Authorization: Bearer …\nContent-Type: application/json\n' \| curl -sS --max-time 10 -H @- --data-binary @<body> -w '\n%{http_code}' <url>` returned the header and body to a local echo server, exit 0 [VERIFIED: curl 8.23.0 probe this session]. A missing curl is "model unavailable" and escalates. Exit codes and status are parsed from `-w` output |

Recommendation: **A** if the operator accepts the three licenses (a Rust client, no host-tool dependency in CI, and errors typed rather than parsed); otherwise **B**. Either way the transport sits behind one function, so the choice touches one file.

**Installation (option A only):** `cargo add -p devflow ureq@3 --no-default-features -F rustls`, then edit `deny.toml` `[licenses] allow` and `.planning/user/DEV-SETUP-CHECKLIST.md` in the same commit.

## Package Legitimacy Audit

| Package | Registry | Age | Downloads | Source Repo | Verdict | Disposition |
|---------|----------|-----|-----------|-------------|---------|-------------|
| ureq 3.5.2 | crates.io | first published 2018-06-22 | 7,330,348/wk | github.com/algesten/ureq | OK (`package-legitimacy check`) | Conditional: only if operator picks option A and approves the deny.toml license change; name came from training knowledge plus registry, so [ASSUMED] per the provenance rule; planner adds `checkpoint:human-verify` before install |

**Packages removed due to [SLOP] verdict:** none
**Packages flagged as suspicious [SUS]:** none
Option B installs nothing.

## Architecture Patterns

### System Architecture Diagram

```
agent ──tools/call devflow_ask──▶ __ask (AskServer::call)
                                   │ parse_ask_arguments → QuestionSpec (refuse malformed)
                                   │ check_run_binding (state, stage, runner lock)
                                   │ recall_id? ──yes──▶ existing hold path (no triage)
                                   ▼ no
                         triage gate: enabled? (devflow.toml [triage] on, State not off-for-run)
                                   │ kind == blocking-human ──▶ escalate (reason: kind)
                                   ▼
                         precedents = project corpus (operator labels, this project only, minus this question)
                                   ▼
                         Jev POST /v1/systemone {accept: noul, pick: choice}
                 ┌─────────────────┼────────────────────────┐
         error/timeout/       accept < t_pre          accept ≥ t_pre and
         401/429/529/parse    or p_top < t_choice     p_top ≥ t_choice
                 │                 │                        │
     emit triage_fallback     emit question_asked      emit question_asked{triage…, outcome:decided}
                 │            {triage…, escalated}     emit question_answered{policy:triage, answered_by:triage:jev}
                 ▼                 ▼                        ▼
           existing Phase 53 path: take ask lock → open question gate →   reply AskAnswer to agent
           notify hook → await `gate answer` → question_answered            (no gate, no notify)
                                   ▼
               .devflow/events.jsonl ──fold──▶ `devflow ledger <phase>` / `ledger override`
                                                         │ question_overridden
                                                         ▼
                          next launch: prepare_stage_launch appends override block to the prompt
```

### Recommended structure

```
crates/devflow-core/src/triage.rs        # pure: TriageConfig resolve, Jev request/response types,
                                          # decide(), precedent selection, threshold rule, ledger fold,
                                          # override prompt block, answerer classification
crates/devflow-core/src/config.rs        # + crate-private TriageKeys struct (FallbackAgentKey pattern)
crates/devflow-core/src/state.rs         # + #[serde(default)] per-run off flag (State is non_exhaustive)
crates/devflow-core/src/events.rs        # + consts QUESTION_OVERRIDDEN, TRIAGE_FALLBACK, ANSWERING_POLICY_TRIAGE, RUN_DISCARDED
crates/devflow-cli/src/triage_client.rs  # transport (ureq or curl) behind one fn; key resolution
crates/devflow-cli/src/ask_server.rs     # triage step in AskServer::call; answered_result wording per answerer
crates/devflow-cli/src/commands.rs       # ledger + ledger override; DEVFLOW_ANSWERED_BY / --answered-by; status line; discard event
crates/devflow-cli/src/main.rs           # Command::Ledger, start/resume off flag, hidden measurement subcommand
crates/devflow-cli/tests/triage_e2e.rs   # fake Jev + ask_client harness (tests/common/ask_client.rs)
```

### Pattern 1: triage before the gate, first call only
In `impl Worker for AskServer` `call` (ask_server.rs:634-662), insert between `check_run_binding` and building the `OpenQuestion`, inside the `recall_id == None` arm. A decided question returns `Some(answered_result(&answer))`, records `self.finished.insert(id, reply)`, and never touches `take_ask_lock` or `open_question_registered`. An escalated question continues to `self.hold(question, control)` unchanged, so the notify hook and gate behave as in Phase 53 (D-12).
- `answered_result` (ask_server.rs:821-832) hard-codes "The operator chose option `{option_id}`." [VERIFIED: ask_server.rs:824]. A triage answer must say who chose it, for example "DevFlow triage (Jev) chose option `x`", or the agent and the transcript misattribute it.
- `emit_question_asked` (ask_server.rs:1122-1138) records `gate_id`; a decided question has no gate, so it gets a variant that leaves `gate_id` absent and adds the triage object.

### Pattern 2: every failure is an escalation, by type
```rust
// devflow-core::triage (sketch; names are the planner's)
pub enum TriageOutcome {
    Decided { option_id: String, top_probability: f64, pre_check: f64 },
    Escalated { reason: EscalateReason, top_probability: Option<f64>, pre_check: Option<f64> },
    Fallback { reason: FallbackReason, detail: String }, // no key, unreachable, http status, timeout, unparsable, model mismatch
}
```
`decide()` returns `Decided` only from a parsed response whose `answers.pick.choice` is an offered id and whose `probabilities[choice]` and `answers.accept.noul` are finite and in [0,1] and clear both thresholds in force. Every other path is `Escalated` or `Fallback`. Thresholds resolve through one function: absent config → measured default (or escalate-all when D-07 found none); unparsable, NaN, <0 or >1 → escalate-all, plus a warning line (Phase 23 pattern; config.rs:221-246 for the warn-and-default shape). Index the response fields and let a missing one fail the parse; never `.get().unwrap_or(0.0)`.

### Pattern 3: ledger = fold over question events
Per phase, in log order (events.jsonl is project-wide, keyed by `phase` [VERIFIED: events.rs:27-29 `project_root.join(".devflow").join("events.jsonl")`]):
- `question_asked` with a `triage` object → a triaged entry (`outcome` decided | escalated | fallback).
- `question_answered` with `policy` = triage → the decided answer; with `operator_via_gate` → the operator answer to an escalated entry.
- `question_overridden` → appended to the entry; the effective answer is the last override.
- An escalated entry with no answer event has **no** `answer` key in `--json`/structured output (criterion 2 control: absent, not `""`).
Existing contract to extend, not replace [VERIFIED: events.rs:216-223]: `pub const QUESTION_ASKED: &str = "question_asked";`, `pub const QUESTION_ANSWERED: &str = "question_answered";`, `pub const QUESTION_CLOSED: &str = "question_closed";`, `pub const ANSWERING_POLICY_OPERATOR_VIA_GATE: &str = "operator_via_gate";`. `history::question_rows` (history.rs:145-180) applies only the first answer/close per `question_id` and prints later ones as "ignored": an override must therefore be its own event kind, not a second `question_answered`, or history mislabels it.

Run identity for D-16: no question event carries a run id today (fields seen in the live log: `context, gate_id, kind, options, question, question_id, recommended, stage`), and `discard` emits nothing. Add `run_started_at` (AskArgs already holds it, ask_server.rs:82) to the triage fields and emit `run_discarded {started_at}` from `discard`. `ledger override` then refuses when the entry's run has a later `run_discarded`, with a message naming discard.

### Pattern 4: override delivery at the single launch seam
`default_stage_prompt` (pipeline_launch.rs:70-105) is the only default render; `launch_stage_inner` → `prepare_stage_launch(state, prompt, …)` (pipeline_launch.rs:121-127) receives both default and override prompts (loop-back passes `Some(prompt)`, pipeline_gate.rs:332). Append the override block in `prepare_stage_launch` so every launch path (start, resume, relaunch, loop-back) gets it. Render the block with a new pub fn in prompt.rs that reuses `note_block`'s marker scheme (prompt.rs:282-331), so operator free text cannot close its own block. Do **not** add a field to `StageIntent`: it is a pub enum with pub struct-variant fields (prompt.rs:162), so a field is a semver break. Pending = `question_overridden` events for the phase with `ts` after the last `stage_launched` of the current run; once a later `stage_launched` exists it has been delivered. (An explicit `override_delivered` event is the alternative if a failed launch must not redeliver; planner's call.)

### Pattern 5: fallback says so
`triage_fallback {question_id, reason, detail}` per failed call; the question then takes the gate path. `status_run_lines` (commands.rs:3354-3379) already prints `fallback_line(state)` for agent failover; add a triage line read from the last `triage_fallback` after the run's latest `workflow_started`. Do not write `State` from `__ask` for this: `__ask` is a different process, and the event is enough.

### Pattern 6: answerer provenance as a prefix in existing strings
- Today: `let responded_by = std::env::var("USER").ok().filter(|user| !user.is_empty()).unwrap_or_else(|| "devflow-cli".into());` [VERIFIED: commands.rs:3892-3895 and 4007-4010]; ask_server copies `answer.response.responded_by.clone().unwrap_or_else(|| "unknown".to_string())` [VERIFIED: ask_server.rs:1258-1262].
- Add one resolver used by `gate_respond_report` and `gate_answer_report`: an `--answered-by agent:<name>` flag or a `DEVFLOW_ANSWERED_BY` env read (doc_check). Validate `agent:[a-z0-9_-]{1,32}`; refuse `triage:*` and anything else from the CLI, so only `__ask` writes `triage:jev`. With no marker, record `$USER` as today (criterion 6 control).
- Classification (`operator` | `agent` | `triage`) is a pure core fn on the string: prefix `agent:` → agent, `triage:` → triage, else operator. `GateResponse.responded_by: Option<String>` (gates.rs:180) and `AskAnswer.answered_by: String` (question.rs:316) keep their types, so no pub struct changes. Both are pub structs with all-pub fields; adding a field to either is a semver break.
- `gate show` (commands.rs:4780-4800) shows **open** gates only (`Gates::list_open`) and renders no answer. To meet criterion 6 there, show the answer slot's `responded_by` when an answer is written but not yet claimed, or say that `gate show` shows the answerer only in that window (Open Q5).
- The marker is cooperative, not a security boundary: an agent that omits it is recorded as the operator. Pre-#343 events cannot be told apart (Pitfall 4).

### Pattern 7: config and per-run off flag
- `devflow.toml` `[triage]` read by a crate-private `TriageKeys` struct, as `FallbackAgentKey` is (config.rs:456-471), because `DevflowConfig` is pub with pub fields and not `#[non_exhaustive]` (config.rs:76-102). Suggested keys: `enabled` (bool, default false), `threshold`, `pre_check_threshold`, `model` (default the measured version id). A non-bool `enabled` → off plus a warning.
- Per-run off flag: a `#[serde(default)]` bool on `State` (non_exhaustive, state.rs:34-35), set by `start --no-triage` and `resume --no-triage`; `__ask` already loads `State` in `check_run_binding` (ask_server.rs:839). No new `__ask` argv: `AskRegistration` (agents/mod.rs:80) is a pub struct with pub fields, so a new field is a semver break, and the argv contract is pinned by tests.

### Anti-Patterns to Avoid
- **Thresholding `confidence`:** varies with option count; threshold `probabilities[choice]`.
- **Sending `recommended` to Jev:** violates D-10 and inflates agreement.
- **A second ledger file:** violates D-14.
- **Using `jev-latest` with a measured threshold:** the alias moves; the calibration silently stops applying. Pin `jev-1.14.0`; when the response `model` differs from the configured one, fall back.
- **Retry loops on 429/529 inside a held call:** one attempt with the 10 s budget, then escalate; the operator is the fallback, not a retry.
- **Triage on a `question_id` re-call:** the question was already escalated and is held at its gate.

## Don't Hand-Roll

| Problem | Don't Build | Use Instead | Why |
|---------|-------------|-------------|-----|
| TLS/HTTP | A raw `TcpStream` HTTPS client | ureq+rustls (A) or curl (B) | TLS is not std |
| JSON | String-building the request | `serde_json::json!` / typed `Serialize` structs | escaping; finite-number rule |
| Prompt block quoting | A new delimiter scheme | prompt.rs `note_markers`/`note_block` | proven not to let text close its block |
| Gate/escalation | A triage-specific gate | the existing `hold` path | D-12; notify hook and timeouts already right |
| Event append | Separate writer | `events::emit` (fail-soft, O_APPEND whole-line) | concurrency already handled |
| Data dir resolution | `dirs` crate | `DEVFLOW_DATA_DIR` → `XDG_DATA_HOME/devflow` → `HOME/.local/share/devflow`, mirroring `registry::cache_dir` (registry.rs:52-61) | repo rule: no `dirs` |

## Corpus inputs (counts and formats only; no content copied)

**events.jsonl** (read-only scan, 2026-11-24):

| Project log | question_asked | answered | text answers | answered_by | per phase/kind |
|---|---|---|---|---|---|
| ~/Github/devflow/.devflow | 27 (11 decision, 16 discuss) | 27 | 4 | all `denniyahh` | 53.1 decision 3; 53.2 decision 7; 54 discuss 16 + decision 1 |
| ~/Github/wsx/.devflow | 20 (5 decision, 15 discuss) | 20 | 1 | all `denniyahh` | phase 7: decision 5, discuss 15 |
| ~/Github/trading_bot/.devflow | 0 | 0 | 0 | — | — |

All 47 carry `policy: operator_via_gate` and `answered_by: denniyahh`, but #343 says the driving agent answered the 53.2 Plan question gates, so the field cannot separate operator from agent for historical events (Pitfall 4).

**DISCUSSION-LOG.md** (7 deduplicated projects: devflow, wsx, trading_bot, universal-dev-env, homebase, icloudpd_plasmoid, gsd-core-personal-workspace; copies such as `*-personal-workspace`, `*-phase-03`, `gsd-core-*` review clones skipped): 63 files; 7 marked file-level `**Mode:** \`--auto\`` (29 selected rows, all excluded); outside them, 369 table rows ending in `✓` and 226 `**User's choice:**` lines. The two counts differ because some logs record the pick only as a `✓` row and some questions are multi-select, so the operator-answered entry count is roughly 226-369 [MEDIUM: regex counts, not a parser]. Formats seen:
- Per question: `## <area>` / `### Q<n> — <question>`, then a table `| Option | Description | Selected |` with `✓` in the chosen row(s), then optionally `**User's choice:** <label or free text> → **D-NN**` and `**Notes:** …`.
- Auto runs: file-level `**Mode:** \`--auto\`` and per-pick `**Choice:** [auto] …`; 5 stray `[auto]` markers in non-auto files (trading_bot) need line-level exclusion.
- "You decide" / discretion options exist: picking one is a delegation, not an operator label for a substantive option (Open Q6).
- The recommended option is marked only in option text (32 rows mention "recommended", devflow only), so the D-10 baseline is computable mainly from events (`recommended` field).
- DevFlow-driven discuss logs (54, and wsx phase 7 if present) duplicate their events: skip a phase's log when that (project, phase) has `question_asked` events. The 54 log carries no question ids.

Estimated measurement cost: about 300 questions × 1 request × ~8k input tokens ≈ 2.4 Mtok ≈ $0.10 at $0.042/Mtok [arithmetic from the cited price; token size per request ASSUMED].

## Common Pitfalls

### Pitfall 1: confidence vs probability
**What goes wrong:** a threshold on `confidence` admits a 3-option question at a top probability of 0.67 and a 2-option one only at 0.75. **How to avoid:** threshold `probabilities[choice]`; record both in the event. **Warning sign:** agreement differs by option count in the measurement.

### Pitfall 2: leakage in the measurement
**What goes wrong:** the question's own answer, or its duplicate from the other source (log vs events), appears among its precedents. **How to avoid:** leave-one-out by entry id and by (project, phase, normalized question text); dedupe sources first. **Warning sign:** agreement near 100% on discuss questions.

### Pitfall 3: free text scored as a hit
D-11: a text answer is a miss whatever Jev picked, and a positive for the pre-check's "no". Count text answers separately in the record.

### Pitfall 4: pre-#343 events mislabel agent answers as the operator
All historical `answered_by` values are `$USER`. D-02 excludes agent answers, but they cannot be detected after the fact. **How to avoid:** an operator-confirmed exclusion list of runs or phases (Open Q6); after #343 ships, classify by prefix.

### Pitfall 5: the agent is told "the operator chose"
See Pattern 1; also `ASK_POLICY` prompt text (prompt.rs:49-66) promises an operator answer. Check its wording after triage exists.

### Pitfall 6: the API key may not reach `__ask`
`__ask` is spawned by the agent's MCP client, not by DevFlow, so its environment is whatever the client passes. Codex 0.172 has an MCP `env_vars` config key (the string appears in the binary) [VERIFIED: `strings` on the installed codex binary]; whether codex forwards `TYPESAFE_API_KEY` by default is unknown [ASSUMED]. A missing key escalates safely (D-19), so the risk is a silent "always escalate". **How to avoid:** a key-file fallback (0600, under the DevFlow config dir) and/or codex `env_vars=["TYPESAFE_API_KEY"]` in its `-c mcp_servers.devflow.*` overrides (codex.rs:105-124); a live check per agent that a triage-on run records no `no_api_key` fallback.

### Pitfall 7: semver traps in devflow-core
New fields on `AskAnswer`, `GateResponse`, `DevflowConfig`, `AskRegistration` or `StageIntent` variants are breaking (all pub, all-pub fields, not non_exhaustive). New pub modules, fns, consts and a `State` field are additive. Run the CLAUDE.md semver command before the commit.

### Pitfall 8: `ledger <phase>` vs `ledger override <phase>` parsing
A positional `phase` beside a subcommand needs clap's `args_conflicts_with_subcommands` (or a separate `ledger list`). Test both spellings [ASSUMED clap behaviour; a test settles it].

### Pitfall 9: precedent volume vs context
Jev allows 32k tokens per question; `QuestionSpec.context` alone can be 16,384 chars (question.rs:14). Bound precedents by count (≈8) and characters, and drop them before the question's own context.

### Pitfall 10: proof marker stripped (53.2-16)
The agent paraphrased answers into CONTEXT.md, dropping the `LIVEPROOF-53-2:` prefix. Put the marker inside a decision value the agent must keep, for example a scripted answer that names a unique token as the chosen config key.

## Code Examples

Fake Jev for tests (std only, no network beyond loopback):

```rust
// crates/devflow-cli/tests/common/fake_jev.rs (sketch)
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
pub fn serve_once(body: &'static str, status: u16) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut len = 0; let mut line = String::new();
        loop { line.clear(); reader.read_line(&mut line).unwrap();
               if line == "\r\n" { break; }
               if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); } }
        let mut request = vec![0; len]; reader.read_exact(&mut request).unwrap();
        let mut out = stream;
        write!(out, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        String::from_utf8(request).unwrap() // the test asserts `recommended` is absent from it (D-10)
    });
    (url, handle)
}
```
The e2e test passes the URL and a dummy key to the spawned `devflow __ask` through `Command::env` (no process-global env), using the existing `tests/common/ask_client.rs` harness.

Choice/noul response fixture (shape from the OpenAPI examples):

```json
{"model":"jev-1.14.0","answers":{
  "accept":{"type":"noul","noul":0.93},
  "pick":{"type":"choice","choice":"a","confidence":0.8,"probabilities":{"a":0.9,"b":0.1}}},
 "usage":{"input_tokens":120,"output_tokens":12}}
```

## State of the Art

| Old | Current | When | Impact |
|-----|---------|------|--------|
| Jev vs Laya bake-off (ROADMAP) | Jev only (D-01) | 2026-11-24 | `route: auto` wording in criterion 1 / TRIAGE-01 has no Jev counterpart (Open Q1) |
| `jev-1.13.0` | `jev-1.14.0` = `jev-latest` | 2026-10-14 | pin the version measured |
| `answered_by` = `$USER` | prefix provenance (#343) | this phase | corpus labels trustworthy only from here on |

## Assumptions Log

| # | Claim | Section | Risk if Wrong |
|---|-------|---------|---------------|
| A1 | The pinned Rust image has a C compiler for ring | Standard Stack A | ureq build fails in CI; switch to option B |
| A2 | Codex/claude/pi may not forward `TYPESAFE_API_KEY` to `__ask` | Pitfall 6 | triage silently always escalates; caught by the live per-agent check |
| A3 | clap needs `args_conflicts_with_subcommands` for `ledger <phase>` + `ledger override` | Pitfall 8 | parse ambiguity; a test catches it |
| A4 | ~8k input tokens per request | Corpus cost | cost estimate off by a small factor; still cents |
| A5 | `ureq` package name (OK verdict, but name from training knowledge) | Package audit | none if option B is chosen |
| A6 | agy `--settings` may not accept MCP servers (they live in `~/.gemini/antigravity/mcp_config.json` under `mcpServers`) | Open Q4 | the #331 spike decides |
| A7 | Corpus entry count 226-369 from regex counts | Corpus inputs | D-07 minimum of 20 answered questions is reachable either way |

## Open Questions (RESOLVED)

1. **`route: auto` in criterion 1 / TRIAGE-01.** Jev has no `route` (Laya-only vocabulary; D-01 dropped Laya). What we know: criterion 1's control is "threshold above any attainable probability → always operator; `route: auto` → never". Recommendation: the planner keeps the first half and implements the mirror control as "threshold at 0.0 and pre-check threshold at 0.0 → decided without a gate" (0.0 is in range under D-07, so it is legal). Raise it with the operator as a wording change to the roadmap criterion; do not invent a `route` field. **RESOLVED:** D-22 (threshold-0.0 control; 54-06 Task 3 rewords criterion 1 and TRIAGE-01).
2. **HTTP client (blocks the transport task).** Option A: ureq + add ISC, BSD-3-Clause and CDLA-Permissive-2.0 to `deny.toml`. Option B: host curl, zero deps. Recommendation A, operator decides (deny.toml is project policy). **RESOLVED:** D-21 (ureq in the CLI crate only, per-crate deny.toml exceptions; 54-01).
3. **D-11 "one extra Jev call".** Asking `accept` (noul) and `pick` (choice) in one request ingests `state` once, costs less, and gives the same decision because code reads `accept` first and discards `pick` when it is low. Literal D-11 is two sequential calls. Recommendation: one request; tell the operator. If they hold to the literal, it is two calls with the same logic. **RESOLVED:** D-24 (one request; 54-02).
4. **agy per-launch registration (#331).** `antigravity-cli --help` shows `--settings` ("Settings for this session only, never saved: a JSON object of settings.json keys, inline or as a file path") and an `acp` subcommand. Agy's changelog says an ACP client can pass MCP servers. MCP servers live in `mcp_config.json`, which `mcp add` writes persistently, against 53 D-01. Spike order: (a) `--settings '{"mcpServers":{…}}'` plus a no-registration control; (b) only if (a) fails, record ACP as a larger driver change and keep the refusal. Each spike launch is paid and slow; one launch per item, as 53-MCP-SPIKE.md did. **RESOLVED:** 54-14 (Task 1 probes `--settings` first; ACP is recorded, not built, if it fails).
5. **`gate show` and the answerer.** `gate show` reads open gates only. Recommendation: show the answer slot's `responded_by` when an answer is written and not yet claimed, and take `history`/events as the main proof of criterion 6. **RESOLVED:** 54-03 (`gate show` answerer line for a written, unclaimed answer).
6. **Historical labels (needs the operator).** Which past runs had an agent answering gates: devflow 53.2 (7 decision, per #343), 53.1 (3)? wsx phase 7 (20)? Do "You decide" picks in DISCUSSION-LOGs count as labels? Recommendation: exclude 53.1 and 53.2 events, include 54 (CONTEXT states the operator answered them), ask about wsx 7, and exclude delegation picks. **RESOLVED:** D-23 (exclude devflow 53.1, 53.2 and wsx 7; include devflow 54) and D-24 (delegation picks are not labels).
7. **Measurement order for two thresholds.** Recommendation, written down before scoring: (1) pre-check threshold = lowest `t_pre` where ≥95% of questions with `accept ≥ t_pre` were option-answered, n ≥ 20; (2) choice threshold on that subset with D-07's rule, a text answer counting as a miss; (3) none qualifies → escalate-all. **RESOLVED:** D-24 (this order, fixed before scoring; 54-11).
8. **#330 codex.** The workflow-style Plan prompt already has the discuss branch (prompt.rs:688-717) and codex registers `devflow_ask` with a 900 s hold cap. The only blocker is `Stage::Plan => InteractivityMode::RequiresExistingArtifact` [VERIFIED: codex.rs:142], enforced at commands.rs:1067 and :1232 and preflight.rs:720 (the issue's line numbers are stale). The spike is one live codex Plan launch on a scratch project with no CONTEXT.md, plus the CONTEXT.md-present control. Codex polls a held call about every 21 s (53-MCP-SPIKE.md item 3), so a long discuss costs tokens; scripted answers should come quickly. **RESOLVED:** 54-13 (codex Plan `HeadlessSafe`, live spike with its CONTEXT.md control).

## Environment Availability

| Dependency | Required By | Available | Version | Fallback |
|------------|------------|-----------|---------|----------|
| TypeSafe API key | measurement run, live triage | ✓ (`TYPESAFE_API_KEY` set in this shell; value not read) | — | escalate-all |
| curl | option B transport | ✓ | 8.23.0 (linuxbrew) | option A |
| cargo-deny | license gate | ✓ | mise shim | — |
| cargo-nextest | named-test gates | ✓ | linuxbrew | — |
| cargo-semver-checks | pub API check | ✓ | ~/.cargo/bin | — |
| codex | #330 spike | ✓ | 0.172.0 | named refusal stays |
| agy (antigravity-cli via mise) | #331 spike | ✓ (wrapper `~/.local/bin/agy`; bare `antigravity-cli` shim has no global version set) | 1.0.4 per mise message | named refusal stays |
| claude, pi | regression of the discuss route | ✓ | — | — |

## Validation Architecture

### Test Framework
| Property | Value |
|----------|-------|
| Framework | Rust `#[test]` via cargo-nextest; insta snapshots for prompt text |
| Config file | none beyond Cargo; `scripts/check.sh` runs with `INSTA_UPDATE=no` |
| Quick run command | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=triage::tests::<name>)'` |
| Full suite command | `scripts/check.sh all` (then `scripts/check-in-container.sh`) |

### Phase Requirements → Test Map (test names suggested; module paths are the planner's)
| Req | Behavior | Type | Automated command | Exists? |
|-----|----------|------|-------------------|---------|
| TRIAGE-01 | above both thresholds → `Decided`, no gate file, `question_answered` policy triage, `answered_by` `triage:jev` | e2e (fake Jev) | `cargo nextest run -p devflow --no-tests=fail -E 'test(=an_above_threshold_question_is_answered_without_a_gate)'` | ❌ Wave 0 |
| TRIAGE-01 ctl | same fixture, threshold 1.01-equivalent (unattainable) → gate opens | e2e | `…-E 'test(=an_unattainable_threshold_sends_the_question_to_a_gate)'` | ❌ |
| TRIAGE-01 ctl | thresholds 0.0 → never a gate (the `route: auto` mirror, Open Q1) | e2e | `…-E 'test(=a_zero_threshold_never_opens_a_gate)'` | ❌ |
| D-08 | `blocking-human` with a fake Jev at p=1.0 → gate opens and the fake receives no request | e2e | `…-E 'test(=a_blocking_human_question_is_never_triaged)'` | ❌ |
| D-10 | the fake's captured request body has no `recommended` and no recommended marker | e2e | `…-E 'test(=jev_never_sees_the_recommended_option)'` | ❌ |
| D-07 | threshold resolve: unparsable / NaN / -0.1 / 1.5 → escalate-all; valid 0.9 → 0.9 | unit core | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=triage::tests::an_invalid_threshold_escalates_everything)'` + control `…valid_threshold_is_used` | ❌ |
| D-07 rule | synthetic scores: lowest t with ≥95% at n≥20; n=19 → escalate-all | unit core | `…-E 'test(=triage::tests::threshold_rule_needs_twenty_answered)'` | ❌ |
| D-06 | leave-one-out: an entry never appears in its own precedents, duplicates across sources included | unit core | `…-E 'test(=triage::tests::precedents_exclude_the_question_itself)'` | ❌ |
| TRIAGE-02 | ledger lists decided and escalated sections; escalated JSON has no `answer` key (assert `get("answer").is_none()`, plus a control that a decided entry has it) | unit core + CLI | `…-E 'test(=triage::tests::an_escalated_entry_has_no_answer_field)'` | ❌ |
| TRIAGE-03 | override of a decided entry writes `question_overridden`; the ledger shows original and override; the next launch's prompt contains the override block | CLI + core snapshot | `cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=commands::tests::an_override_is_listed_beside_the_original)'` and `…pipeline_launch::tests::the_next_launch_carries_the_override` | ❌ |
| TRIAGE-03 ctl | unknown question id → refused, events.jsonl byte-identical before/after | CLI | `…-E 'test(=commands::tests::an_override_of_an_unknown_question_changes_nothing)'` | ❌ |
| D-18 | override of an open escalated question refused naming `gate answer` | CLI | `…-E 'test(=commands::tests::an_override_of_an_open_question_names_gate_answer)'` | ❌ |
| D-16 | after `discard`, ledger still lists the entries; an override of the discarded run is refused naming discard | e2e | `…-E 'test(=the_ledger_survives_discard)'` (extend `tests/discard_debris_e2e.rs`) | ❌ |
| TRIAGE-04 | no key / connection refused (bound-then-dropped port) / HTTP 500 / 429 / timeout (fake sleeps past the budget) / non-JSON / missing `probabilities` / `model` mismatch → `triage_fallback` with that reason, gate opens, no `policy: triage` event; `status` prints the fallback line | e2e, one test per reason | `…-E 'test(=a_<reason>_falls_back_to_the_operator)'` | ❌ |
| TRIAGE-04 ctl | same fixture with a fake that answers above threshold → decided (proves triage is on) | e2e | `…-E 'test(=an_answering_model_decides_the_same_fixture)'` | ❌ |
| D-09 | `enabled=false`/absent → fake receives no request; `--no-triage` on start/resume sets the State flag and `__ask` skips triage | e2e + CLI | `…-E 'test(=triage_off_by_default_sends_no_request)'` | ❌ |
| #343 | `--answered-by agent:claude` (or env) → `agent:claude` in `question_answered`, history row, gate show; control: no marker → `$USER`; `triage:jev` from the CLI refused | CLI + e2e | `…-E 'test(=an_agent_marked_answer_records_the_agent)'` + `…an_unmarked_answer_records_the_operator` + `…the_cli_cannot_claim_triage` | ❌ |
| #343 corpus | a fixture with operator, agent and triage answers yields only operator labels | unit core | `…-E 'test(=triage::tests::only_operator_answers_are_labels)'` | ❌ |
| #330/#331 | driver mode/registration unit tests: codex Plan `HeadlessSafe` if spike passes, else the refusal text stays; agy `ask_support`/`ask_wiring` conformance (agents/mod.rs:283 contract check) | unit core | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=agents::codex::tests::…)'` | ❌ |
| #330/#331 live | real launch, scripted `gate answer` with a marker inside a kept decision value, CONTEXT.md contains it; control with CONTEXT.md → zero `question_asked` | manual live spike (paid) | recorded in a spike file; not CI | — |
| doc_check | new env reads and `Command::Ledger` documented | existing | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=doc_check::…)'` (existing names) | ✅ |
| measurement | scoring tool on a synthetic corpus produces counts-only output (no question text) | unit | `…-E 'test(=…measurement_output_has_counts_only)'` | ❌ |

No test calls TypeSafe. Every e2e fake binds `127.0.0.1:0` and passes its URL via `Command::env` on the spawned process.

### Sampling Rate
- Per task commit: the task's named tests, chained with `&&`.
- Per wave merge: `cargo test -p devflow-core --lib && cargo test -p devflow --bin devflow` plus the new `triage_e2e` integration file.
- Phase gate: `scripts/check.sh all`, `scripts/check-in-container.sh`, the semver-checks command, and `cargo deny check` (with the option-A license change, or unchanged for B).

### Wave 0 Gaps
- [ ] `crates/devflow-cli/tests/common/fake_jev.rs`: loopback fake with status, body, delay and request capture
- [ ] `crates/devflow-cli/tests/triage_e2e.rs` on the `tests/common/ask_client.rs` harness
- [ ] Synthetic corpus fixtures (events + a DISCUSSION-LOG sample written in the test, no real content)
- [ ] Data-dir resolver test with `HOME`/`XDG_DATA_HOME` set on a subprocess or injected as parameters

## Security Domain

### Applicable ASVS Categories
| ASVS Category | Applies | Standard Control |
|---------------|---------|-----------------|
| V2 Authentication | yes (outbound) | Bearer key from `TYPESAFE_API_KEY` (or a 0600 key file); never in argv, events, logs or error text |
| V3 Session Management | no | — |
| V4 Access Control | yes | only `__ask` writes `triage:jev`; the CLI refuses that marker; `blocking-human` is never triaged; overrides only by the CLI verb |
| V5 Input Validation | yes | existing `QuestionSpec` bounds; serde-typed response with range checks; config threshold range check (fail to escalate-all) |
| V6 Cryptography | yes (TLS) | rustls (A) or curl's TLS (B); never hand-rolled |
| V8 Data Protection | yes | corpus file under the user data dir, 0600, never committed; committed record has counts only (D-05); operator approved sending past answers (D-03) |

### Known Threat Patterns
| Pattern | STRIDE | Mitigation |
|---------|--------|-----------|
| Agent-authored question text tries to steer Jev ("choose b") | Tampering | Jev returns only probabilities over offered ids; thresholds, blocking-human exclusion, ledger and override; hide `recommended` |
| Key leak through `/proc/<pid>/cmdline` (curl) | Information disclosure | headers on stdin (`-H @-`), verified |
| Key leak through error text (`detail` echoes input) | Information disclosure | never include request headers in events; truncate `detail` to the docs-bounded string |
| `TYPESAFE_BASE_URL` pointed elsewhere sends the key there | Information disclosure | env is operator-controlled; print the base URL host in the triage status line when it is not the default |
| An agent forges `triage:jev` or the operator's name | Spoofing | CLI refuses `triage:*`; the agent marker is cooperative, recorded as such in docs |
| Spoofed override from a discarded run | Tampering | `run_discarded` check refuses (D-16) |

## Sources

### Primary (HIGH)
- https://docs.typesafe.ai/api.md (OpenAPI 0.2.0: request/response/error schemas), /api/errors.md, /models.md, /confidence.md, /primitives/choice.md, /primitives/noul.md, /sdk/python/api/constants.md, /concepts/state.md, /llms.txt, all fetched 2026-11-24
- Repo source read this session: ask_server.rs 1-125, 546-935, 1120-1306; question.rs 1-200, 290-344; events.rs 1-245; history.rs 25-230; gates.rs 160-200, 820-860, 1035-1070; config.rs 70-170, 456-530; commands.rs 2194-2457, 3354-3494, 3860-4029, 4770-4860; prompt.rs 155-360, 495-545, 688-717; pipeline_launch.rs 60-140; pipeline_gate.rs 300-335; agents/mod.rs 60-135, 225-260; agents/codex.rs 80-145; agents/antigravity.rs 1-80; registry.rs 45-80; deny.toml; Cargo.toml files
- `cargo deny check licenses` on a scratch probe (with and without ureq); curl 8.23.0 header-on-stdin probe; `package-legitimacy check` for ureq; `antigravity-cli --help`, `agy help mcp`, `agy changelog`
- GitHub issues #330, #331, #343 (gh issue view)

### Secondary (MEDIUM)
- 53-MCP-SPIKE.md (codex registration, hold and poll behaviour); 53.2-16-SUMMARY.md (discuss route proof, marker lesson)
- Corpus counts from read-only scans of ~/Github/*/.devflow/events.jsonl and *-DISCUSSION-LOG.md

### Tertiary (LOW)
- codex env forwarding to MCP servers (binary strings only); clap subcommand/positional interplay

## Metadata

**Confidence breakdown:**
- Jev contract: HIGH (live OpenAPI read)
- Plug points and semver traps: HIGH (source read with line numbers)
- HTTP client constraint: HIGH (cargo deny run with control)
- Corpus size: MEDIUM (regex counts; historical answerer ambiguity)
- codex/agy route: LOW until the spikes run

**Research date:** 2026-11-24
**Valid until:** 2026-12-08 (Jev aliases and agy CLI change quickly; re-read /models.md before pinning)
