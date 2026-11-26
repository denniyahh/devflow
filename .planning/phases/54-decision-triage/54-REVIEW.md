---
phase: 54-decision-triage
reviewed: 2026-11-26T16:54:26Z
depth: deep
files_reviewed: 33
files_reviewed_list:
  - crates/devflow-cli/Cargo.toml
  - crates/devflow-cli/src/ask_server.rs
  - crates/devflow-cli/src/commands.rs
  - crates/devflow-cli/src/main.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - crates/devflow-cli/src/preflight.rs
  - crates/devflow-cli/src/triage_client.rs
  - crates/devflow-cli/src/triage_score.rs
  - crates/devflow-cli/tests/answer_provenance_e2e.rs
  - crates/devflow-cli/tests/common/ask_client.rs
  - crates/devflow-cli/tests/common/mod.rs
  - crates/devflow-cli/tests/discard_debris_e2e.rs
  - crates/devflow-cli/tests/no_triage_flag_e2e.rs
  - crates/devflow-cli/tests/phase7_cli.rs
  - crates/devflow-cli/tests/runner_e2e.rs
  - crates/devflow-cli/tests/snapshots/devflow-help.txt
  - crates/devflow-cli/tests/triage_e2e.rs
  - crates/devflow-cli/tests/triage_fallback_e2e.rs
  - crates/devflow-cli/tests/triage_score_e2e.rs
  - crates/devflow-core/src/agents/codex.rs
  - crates/devflow-core/src/agents/mod.rs
  - crates/devflow-core/src/config.rs
  - crates/devflow-core/src/corpus.rs
  - crates/devflow-core/src/events.rs
  - crates/devflow-core/src/history.rs
  - crates/devflow-core/src/lib.rs
  - crates/devflow-core/src/prompt.rs
  - crates/devflow-core/src/question.rs
  - crates/devflow-core/src/state.rs
  - crates/devflow-core/src/test_support.rs
  - crates/devflow-core/src/triage.rs
  - deny.toml
  - devflow.toml
findings:
  critical: 1
  warning: 5
  info: 7
  total: 13
  necessity: 0
status: issues_found
---

# Phase 54: Code Review Report

**Reviewed:** 2026-11-26T16:54:26Z
**Depth:** deep
**Files Reviewed:** 33
**Status:** issues_found

## Summary

I reviewed the diff from `8831f76` to HEAD across all 33 files. Test files were read only to judge test reliability. The checks were by inspection plus reading the ureq 3.5.2 and ureq-proto 0.7.1 sources from the cargo registry. I did not run `cargo semver-checks`. Nothing was built or run.

What holds up:
- The triage decision path fails closed. Every transport error, parse error, model mismatch, low budget and ledger-write failure becomes an escalation. `blocking-human` questions are never sent. NaN and out-of-range scores never decide, and thresholds that are missing or invalid in config escalate everything.
- The ask-server deadline, cancellation and run-binding re-checks after the Jev call are correctly ordered.
- The devflow-core API changes are additive by inspection: no `pub` item was removed or changed, and `State` is `#[non_exhaustive]`.

What fails:
- One secret-routing gap: ureq picks up proxy settings from the environment, which defeats the host allowlist.
- Allowlist and contract gaps: ureq follows redirects to any host, and fallback details contain response text.
- Two decision-quality gaps: single-option questions skip the option threshold, and the recommendation can reach Jev through the question and context text.
- One labelling inconsistency between the corpus and the ledger.

## Structural Findings (fallow)

No structural pre-pass was provided.

## Narrative Findings (AI reviewer)

## Critical Issues

### CR-01: Environment proxies send the bearer key and precedents to a host outside the allowlist

**File:** `crates/devflow-cli/src/triage_client.rs:154-164`
**Issue:** `post_systemone` builds the agent from `Agent::config_builder()` and does not set a proxy. ureq 3.5.2's default config is `proxy: Proxy::try_from_env()` (`ureq-3.5.2/src/config.rs:1073`), which reads `ALL_PROXY`, `HTTPS_PROXY` and `HTTP_PROXY`. ureq bypasses a proxy only when the host matches `NO_PROXY` (`proxy.rs:341-346`); loopback is not bypassed automatically.

Example: `TYPESAFE_BASE_URL=http://127.0.0.1:<port>` with `HTTP_PROXY` or `ALL_PROXY` set. The request goes to the proxy host in plaintext, carrying `Authorization: Bearer <key>` and the operator's private precedents. This breaks the module's own guarantee: "the key and the precedents go only to TypeSafe or to this host… `endpoint_from` refuses any other base URL before a request is made".

`endpoint_allowed` checks only the URL, not where the connection goes. The test helper knew about this and strips the proxy variables (`tests/common/mod.rs`: "none sends a loopback fake's request through the developer's proxy"), so no test covers the production path. Claude's MCP server inherits the runner's full environment, so a proxy variable reaches `__ask`. Codex's server starts with a cleared environment plus `env_vars`, so codex is not affected.
**Fix:** Never proxy a loopback endpoint. If TypeSafe traffic should also stay direct, disable the proxy always.
```rust
let loopback = endpoint_is_loopback(&endpoint.base_url); // reuse endpoint_allowed's parse
let mut builder = ureq::Agent::config_builder()
    .timeout_global(Some(endpoint.timeout))
    .http_status_as_error(false)
    .max_redirects(0);
if loopback {
    builder = builder.proxy(None);
}
let agent: ureq::Agent = builder.build().into();
```
Add a test with `HTTP_PROXY` pointing at a second FakeJev. It must get zero requests while the loopback fake gets one (negative control: without `.proxy(None)` the proxy fake receives the request).

## Warnings

### WR-01: Redirects bypass the host allowlist, and the redirect target's reply becomes the decision

**File:** `crates/devflow-cli/src/triage_client.rs:154-158`
**Issue:** ureq's default is `max_redirects: 10` (`config.rs:1075`). On a 301, 302 or 303 reply, ureq-proto turns the POST into a GET to the `Location` URL with no scheme or host check (`ureq-proto-0.7.1/src/client/redirect.rs:51-82`). The `Authorization` header is dropped (`RedirectAuthHeaders::Never`), so the key does not leak. But the redirect target, which may be any host over plain http, supplies the JSON that `parse_jev_response` scores and `decide` acts on. So a decision can come from a host `endpoint_allowed` would have refused.
**Fix:** Add `.max_redirects(0)` to the config builder. ureq then returns the 3xx as a status (`http_status_as_error(false)`), which becomes `HttpStatus` and escalates. Add a FakeJev test that serves a `302` and expects `HttpStatus { status: 302 }`.

### WR-02: Fallback `detail` carries response text, against its contract, and `status` prints it to the terminal unescaped

**File:** `crates/devflow-core/src/triage.rs:400, 412, 441, 460`; `crates/devflow-cli/src/commands.rs:3519`; contract at `crates/devflow-core/src/events.rs:293` and `crates/devflow-cli/src/ask_server.rs:1261`
**Issue:** The `triage_fallback` contract says `detail` "never carries response-body text or the API key". But `parse_jev_response` puts response-supplied strings into the detail, each cut to 64 characters by `bounded`: the response `model`, the `choice`, an unexpected probability key, and the found `type`. That detail is written to `events.jsonl` and printed raw by `status` in `triage_line`. `bounded` does not strip control characters, and `status` does not pass the text through `render_gate_context`; the ledger does (`history.rs:641-642`).

Consequences:
- An endpoint can inject terminal escape sequences into `devflow status`.
- An endpoint that echoes the bearer token or a precedent into `model` writes up to 64 characters of it to disk. That is the whole of a typical API key.
**Fix:** Either (a) drop response values from the detail and name only the field path and the problem (`"response model differs from the configured one"`), which matches the stated contract, or (b) keep them, change the contract docs, and print the detail in `status` through `gates::render_gate_context`. (a) fits the secret-handling goal best.

### WR-03: A single-option question is decided on the pre-check alone

**File:** `crates/devflow-core/src/triage.rs:448-480`, `crates/devflow-core/src/triage.rs:523-543`
**Issue:** `complete_distribution` requires the offered ids' probabilities to sum to 1 within 0.01. With one option, its probability is therefore at least 0.99, which always reaches the 0.92 option threshold. A question like "Proceed with X? [proceed]" is then decided whenever `accept >= 0.37`, so D-24's two-score rule becomes a one-score rule. Questions with at least one option are valid (`question.rs:209`).

The measurement scores these entries too, where any option answer is a guaranteed hit. That raises the agreement used to choose the thresholds without testing the option score at all.
**Fix:** Escalate single-option questions in `pre_decide` (new `EscalateReason::SingleOption`, an additive change since the enum is `#[non_exhaustive]`). Or exclude them from the option threshold's measurement and require a separate measured pre-check threshold for them. Add a test: one option, `accept = 0.5`, expect `Escalated`.

### WR-04: The agent's recommendation reaches Jev through the question and context text (D-10)

**File:** `crates/devflow-core/src/triage.rs:264-267`
**Issue:** `jev_request` removes recommendation markers only from option labels and descriptions. `spec.question` and `spec.context` are sent as written. Agents routinely write "Recommended: option b because…" into the context (the policy text asks for context the operator needs). Jev then sees the recommendation that D-10 says it must never see, and the measurement's "beat the recommendation baseline" comparison stops meaning anything.
**Fix:** Run `strip_recommended_marker` over `question` and `context` too. Also strip a line or sentence that starts with `recommend` (`Recommended:` / `I recommend`) from the context. Add a test that plants `Recommended: b` in the context and asserts it is absent from the serialized request.

### WR-05: The corpus keeps the last answer and ignores closes, while the ledger and history keep the first

**File:** `crates/devflow-core/src/corpus.rs:219-222` (against `crates/devflow-core/src/history.rs:455-460`)
**Issue:** `mine_events` does `answers.insert(qid, event)` for every `question_answered`, so the last answer wins, and it never looks at `question_closed`. `ledger` and `attempt_timeline` apply only the first answer or close (`resolved.insert(index)`) and say so ("ignored … already answered or closed by an earlier event").

For a question closed before a late answer line, or one with two answer lines, Jev's training label can differ from what the ledger shows the operator. A question the ledger reports as closed with no answer becomes a labelled precedent.
**Fix:** Take the first `question_answered` or `question_closed` per `question_id`, as the ledger does (`answers.entry(qid).or_insert(event)`), and record a close as unanswered. Add a test with an answer line after a close.

## Info

### IN-01: A partial ledger write leaves two `question_asked` lines, which the corpus mines as two entries

**File:** `crates/devflow-core/src/corpus.rs:216-218`; cause at `crates/devflow-cli/src/ask_server.rs:1312-1342`
**Issue:** If `record_decision` appends `question_asked` and then fails on `question_answered`, the gate path appends a second `question_asked` for the same id. `ledger` replaces the first in place (`history.rs:376-380`), but `mine_events` pushes both, so the operator's eventual answer counts twice as a precedent and in the corpus counts.
**Fix:** Deduplicate `asked` by `question_id`, keeping the last, as the ledger does.

### IN-02: The triage budget ignores the hold cap

**File:** `crates/devflow-cli/src/ask_server.rs:1358-1361`
**Issue:** `budget = min(timeout, deadline - now - 5s)` leaves out `hold_cap_secs` (900 s for codex and pi, whose client timeout is 960 s), and `[triage] timeout_secs` has no upper bound (`config.rs`, `timeout_secs > 0`). A timeout of 960 s or more would block the call past the codex or pi client timeout. While the call blocks, `idle()` does not run either, so other open questions' timeouts and run-ending checks are late by up to the budget.
**Fix:** Also cap the budget at `cap - now - TRIAGE_GATE_RESERVE` when a cap is set, or clamp `timeout_secs` (for example to 60 s) with a warning.

### IN-03: The measurement's leave-one-out uses later answers as precedents

**File:** `crates/devflow-cli/src/triage_score.rs:293-297`
**Issue:** `select_precedent_entries(project_entries, &spec, Some(&entry.id))` can pick entries asked after the scored one. At run time only earlier answers exist, so the measured agreement can read high, and the chosen thresholds with it. This is my judgment, not measured.
**Fix:** Filter to `order < entry.order` when scoring, or report both figures.

### IN-04: An override whose `USER` is `unknown` (or marked `triage:`) is silently never delivered

**File:** `crates/devflow-cli/src/commands.rs:4015-4021`, `crates/devflow-core/src/history.rs:543-545`
**Issue:** `answerer_from` returns `$USER` without checking it. An `overridden_by` of `unknown` is classified `Unknown`, so `pending_overrides` and the corpus both drop it, yet the verb replies that "the next stage … receives it in its prompt". `DEVFLOW_ANSWERED_BY=triage:*` is refused, but a `USER` carrying that prefix is not.
**Fix:** Apply the same `answerer_kind == Operator` check to the resolved name before writing, and refuse otherwise.

### IN-05: New public core types are exhaustive, against the crate's convention

**File:** `crates/devflow-core/src/triage.rs:107, 129`; `crates/devflow-core/src/corpus.rs:50, 59, 116`
**Issue:** `Precedent`, `JevScores`, `CorpusSource`, `CorpusEntry` and `MiningReport` are `pub` and not `#[non_exhaustive]`, while their sibling types are. Adding a field or variant later is then a semver-major change for the published crate (see the rationale on `State`, `state.rs:31-34`).
**Fix:** Add `#[non_exhaustive]` now, while the module is new and the change costs nothing.

### IN-06: `refused_url` has a port-reuse race between parallel tests

**File:** `crates/devflow-core/src/test_support.rs` (`refused_url`)
**Issue:** It binds port 0, reads the port and drops the listener. A concurrently running `FakeJev::serve` can be given the same port. The "refused" request would then consume that fake's queued reply, which would make both tests flaky. This is a low-probability flake.
**Fix:** Keep the listener alive and never accept on it (the connection then hangs and times out), or use a reserved unroutable address with a short timeout and assert `Unreachable | Timeout`.

### IN-07: The `RequiresExistingArtifact` preflight branch is now reachable only from tests

**File:** `crates/devflow-core/src/agents/mod.rs:46`, `crates/devflow-cli/src/preflight.rs:722`
**Issue:** After #330, no production driver returns `RequiresExistingArtifact`; only the test driver `PlanNeedsContext` does. The variant is public in the published crate, so removing it is semver-major. Keeping it is a scope decision; the dead production branch is noted only so it is not mistaken for coverage.
**Fix:** None needed now. Record the variant for removal at the next major release.

---

_Reviewed: 2026-11-26T16:54:26Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
