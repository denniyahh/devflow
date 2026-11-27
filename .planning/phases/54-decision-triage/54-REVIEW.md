---
phase: 54-decision-triage
reviewed: 2026-11-27T02:03:31Z
depth: deep
files_reviewed: 7
files_reviewed_list:
  - OPERATIONS.md
  - crates/devflow-cli/src/triage_client.rs
  - crates/devflow-cli/tests/common/mod.rs
  - crates/devflow-cli/tests/triage_e2e.rs
  - crates/devflow-cli/tests/triage_fallback_e2e.rs
  - crates/devflow-core/src/test_support.rs
  - crates/devflow-core/src/triage.rs
findings:
  critical: 0
  warning: 3
  info: 2
  total: 5
  necessity: 0
status: issues_found
---

# Phase 54: Code Review Report (gap-closure re-review)

**Reviewed:** 2026-11-27T02:03:31Z
**Depth:** deep
**Files Reviewed:** 7
**Status:** issues_found

## Summary

This is the gap-closure re-review after plans 54-15 and 54-16. It covers the diff `01f4103..4387c3a` over the 7 listed files, plus the code those changes call: ureq 3.5.2's config, proxy and redirect handling, the `__ask` fallback call sites, `status`'s `triage_line`, and option-id validation. I checked by inspection only. I did not build or run anything, and I did not re-run the RED and GREEN evidence that 54-15-SUMMARY.md records.

Prior findings this gap closure targeted:

- **CR-01: closed.** `post_systemone` now sets `.proxy(None)` (`triage_client.rs:163`). That replaces the `Proxy::try_from_env()` default that `Config::default` installs (`ureq-3.5.2/src/config.rs:1073`, setter at `:557`), so no environment proxy is used, for loopback or for TypeSafe. The e2e test sets `HTTP_PROXY` after `scrubbed()` removes the variables (`ask_client.rs:199-200`), and `NO_PROXY` is now scrubbed too, so the test cannot pass through a developer's exemption.
- **WR-01: closed.** `.max_redirects(0)` (`triage_client.rs:164`) makes ureq return the 3xx without following it, and never as `TooManyRedirects` (`config.rs:261-262, 579-580`). It then becomes `HttpStatus`. This holds for every 3xx code, 307 and 308 included.
- **WR-02: closed.** Fix (a) was applied. Every detail that `parse_jev_response` returns now names only a static path or the configured model (`triage.rs:398-487`). The other detail sources are fixed strings: `transport_fallback` and `TransportFailure`'s `Display`, the budget message, and the ledger-append message (`ask_server.rs:795, 1365, 1389`). The one question-side value left in a detail is an option id (`triage.rs:461, 509`). Validation caps option ids at 64 characters and refuses control characters (`question.rs:256-258`). The contract text at `events.rs:291-293` and `ask_server.rs:1260-1261` is now true. `status` still prints `last_detail` raw (`commands.rs:3519-3520`), but no detail source can now put a response value or an escape character into it.

The gap closure left out WR-03, WR-04 and WR-05 on purpose (54-15/54-16 PLAN "out of gap scope"). I re-read the cited lines: all three are still in the code, so they are listed below under their original IDs. I did not re-check prior IN-01 to IN-07, and they are not counted here. No new Critical or Warning came from the gap-closure diff itself.

## Structural Findings (fallow)

No structural pre-pass was provided.

## Narrative Findings (AI reviewer)

## Warnings

### WR-03: A single-option question is decided on the pre-check alone (carried forward, still open)

**File:** `crates/devflow-core/src/triage.rs:548-562` (`pre_decide`); sum check at `triage.rs:467-473`
**Issue:** This is unchanged since the prior review. With one option, the sum-to-1 check forces that option's probability to at least 0.99, which always clears the option threshold. `pre_decide` has no single-option case, so such a question is decided on `accept` alone.
**Fix:** Add `EscalateReason::SingleOption`, which is additive because the enum is `#[non_exhaustive]`. Return it from `pre_decide` when `spec.options.len() == 1`. Add a test: one option and `accept = 0.5` must give `Escalated`.

### WR-04: The recommendation reaches Jev through the question and context text (carried forward, still open)

**File:** `crates/devflow-core/src/triage.rs:265-268`
**Issue:** This is unchanged. `jev_request` inserts `spec.question` and `spec.context` verbatim. `strip_recommended_marker` runs only over option labels and descriptions (`triage.rs:296-299`), so a "Recommended: b" in the context reaches Jev (D-10).
**Fix:** Pass `question` and `context` through `strip_recommended_marker`, and also drop lines that start with `Recommended:` or `I recommend`. Add a test that puts the marker in the context and asserts it is absent from the serialized request.

### WR-05: The corpus keeps the last answer and ignores closes; the ledger keeps the first (carried forward, still open)

**File:** `crates/devflow-core/src/corpus.rs:222` (outside this review's file list; I checked only the cited line)
**Issue:** `answers.insert(qid, event)` still lets the last `question_answered` win, and `question_closed` is never consulted. So a Jev training label can differ from what the ledger shows the operator.
**Fix:** Use `answers.entry(qid).or_insert(event)` and treat a close as unanswered, as `history.rs` does. Add a test with an answer line after a close.

## Info

### IN-01: "Falls back as `unreachable`" is not the only outcome on a proxy-only network, and the code comment says no proxy variable is read

**File:** `OPERATIONS.md:210-213`; `crates/devflow-cli/src/triage_client.rs:7-9, 151-153`
**Issue:** Some networks reach TypeSafe only through a proxy and silently drop direct outbound connections. There, the direct connect hangs until `timeout_global` fires and maps to `Timeout` (`triage_client.rs:190-195`), so the fallback is recorded as `timeout`, not `unreachable`. An operator who follows the doc will look for the wrong reason. Separately, `Agent::config_builder()` still runs `Proxy::try_from_env()` through `Config::default`, and `.proxy(None)` then discards the result. The variables are read but not used, so "not read" is inaccurate, although the behaviour is correct.
**Fix:** In OPERATIONS.md, say "falls back as `unreachable` or `timeout`". In the code comments, say "not used" instead of "not read".

### IN-02: The in-suite proxy control covers an explicitly configured proxy, not one read from the environment

**File:** `crates/devflow-cli/src/triage_client.rs:270-295`; `crates/devflow-cli/tests/triage_e2e.rs:175-217`
**Issue:** `an_environment_proxy_never_carries_the_jev_call` passes whenever the proxy fake gets nothing. The control that stays in the suite builds an agent with `.proxy(Some(...))`, so it proves the fake can see a proxied call. It does not prove that the spawned `devflow __ask` would honour `HTTP_PROXY` from its environment. The only evidence for that path is a single RED run at b67f004, recorded in 54-15-SUMMARY.md. If a future ureq bump stopped reading `HTTP_PROXY` (for example, lowercase-only for http as curl does), the e2e test would stay green and prove nothing.
**Fix:** Change the unit control to build its agent with `ureq::Agent::config_builder()` and `.proxy(ureq::Proxy::try_from_env())`, with `HTTP_PROXY` set only on a spawned child. Or keep a named e2e control that runs the same flow through a test-only path without `.proxy(None)` and asserts the proxy fake records one `CONNECT`.

---

_Reviewed: 2026-11-27T02:03:31Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
