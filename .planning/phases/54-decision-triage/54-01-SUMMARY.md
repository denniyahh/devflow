---
phase: 54-decision-triage
plan: 01
subsystem: api
tags: [ureq, rustls, http, typesafe, jev, cargo-deny, test-support]
status: complete

requires: []
provides:
  - triage_client::post_systemone (blocking POST to <base>/v1/systemone, one attempt, whole-call timeout)
  - triage_client::endpoint_from / endpoint_from_env (TYPESAFE_API_KEY, TYPESAFE_BASE_URL, parsed-host allowlist)
  - triage_client::TransportFailure (NoApiKey, EndpointRefused, Unreachable, Timeout, HttpStatus { status }, NotJson)
  - triage_client::TYPESAFE_API_HOST
  - devflow_core::test_support::{FakeJev, FakeReply, CapturedRequest, refused_url, jev_answer, FAKE_JEV_NO_CONTENT_LENGTH}
  - deny.toml per-crate license exceptions for the ureq/rustls stack
  - COVERAGE.md (Jev API capability matrix)
affects: [54-06 ask_server triage call, 54-09 status/events, 54-11 measurement report, every later triage test]

actuals:
  tokens: 7344
  tasks: 3
  commits: 4
plan_head_before: 28e3ab842089f2aeedd93e6430028dd91f7f2a67
plan_head_after: ccef3500b7737e7db6041e1d93461e51558f1c2d

tech-stack:
  added: [ureq 3.5.2 (default-features off, feature rustls), rustls, ring 0.17.14, rustls-webpki 0.103.17, untrusted 0.9.0, subtle 2.6.1, webpki-roots 1.0.12]
  patterns:
    - "std-only loopback fake HTTP endpoint in devflow_core::test_support, one connection per queued reply"
    - "cfg_attr(not(test), expect(dead_code)) inner attribute until the first production caller lands (54-06 deletes it)"

key-files:
  created:
    - crates/devflow-cli/src/triage_client.rs
    - .planning/phases/54-decision-triage/COVERAGE.md
  modified:
    - crates/devflow-core/src/test_support.rs
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/Cargo.toml
    - Cargo.lock
    - deny.toml
    - .planning/user/DEV-SETUP-CHECKLIST.md

key-decisions:
  - "Every ureq error other than a timeout maps to Unreachable, and its text is dropped: a ureq error can name the URL"
  - "A non-2xx reply is read to completion and dropped; HttpStatus keeps only the code and a fixed reason"
  - "https on a loopback host is accepted alongside http, per the plan's allowlist; TypeSafe is accepted over https only"

duration: 26min
completed: 2026-11-25
---

# Phase 54 Plan 01: Jev HTTP transport Summary

**The CLI can POST to TypeSafe's Jev through ureq 3 with rustls, with every failure typed and secret-free and the endpoint limited to TypeSafe or this host; all of it is proven only against a std-only loopback fake.**

## Performance

- **Duration:** about 26 min (21:13 to 21:39 local, 2026-11-24)
- **Tasks:** 3 (Task 1 resolved before dispatch)
- **Files modified:** 8

## Accomplishments

- `post_systemone` sends the body as bytes (so it has a Content-Length), with `Authorization: Bearer <key>` and `Content-Type: application/json`. It makes one attempt, the endpoint's timeout covers the whole call, and the body is read whatever the status.
- `TransportFailure` has six variants. The `HttpStatus` Display is `HTTP <code> <fixed reason>`. `JevEndpoint`'s Debug prints the key as `<redacted>`.
- `endpoint_from` checks the parsed `ureq::http::Uri` parts. It accepts https to `api.typesafe.ai`, or http/https to `127.0.0.1`, `localhost` or `[::1]`. It refuses any `@` in the authority and any other scheme or host.
- `FakeJev` lives in `devflow_core::test_support` behind the `test-support` feature. A request with no `content-length` gets a 500 with `fake jev: no content-length`.
- `deny.toml`'s global `allow` list is unchanged (the same four entries). Five `exceptions` entries cover the TLS stack.

## Task Commits

1. **Task 1: Package legitimacy check** — no commit (checkpoint). The operator answered `approved` through devflow_ask (answered_by: denniyahh, question_id 18eb2668e2fcf618) before dispatch. The answer covered ureq 3.x (github.com/algesten/ureq; claim checked: 3.5.2, first published 2018-06-22, ~7.3M downloads/week) and the TLS crates its `rustls` feature pulls in: rustls, ring, rustls-webpki, untrusted, subtle, webpki-roots. No `cargo add` ran before the answer.
2. **Task 2 (tracer): one POST to the loopback fake** — `e1720a6` (RED test), `66480e7` (GREEN feat)
3. **Task 3: typed failures, key resolution, COVERAGE.md** — `a32b13f` (RED test), `ccef350` (GREEN feat)

## Verification Evidence

- **Task 2 RED:** `a_post_reaches_the_endpoint_with_the_key_and_returns_its_json` failed on its first assertion. The stub returned `left: Null` against the served JSON on the right (exit 100, 1 failed). GREEN: 1 passed.
- **cargo deny check:** exit 0, `advisories ok, bans ok, licenses ok, sources ok`. Its one warning is the existing kind: duplicate `windows-sys`. Before the exceptions, `licenses FAILED` rejected exactly the five crates RESEARCH predicted: ring (`Apache-2.0 AND ISC`), rustls-webpki (ISC), untrusted (ISC), subtle (BSD-3-Clause), webpki-roots (CDLA-Permissive-2.0).
- **deny negative control:** `cargo deny --config ~/.cache/devflow-54-scratch/54-01/deny-control.toml check licenses`, run with the `subtle` line removed, exited 4. Its output had `licenses FAILED` and named `subtle v2.6.1`.
- **Clippy, Task 2:** `cargo clippy --workspace --all-targets -- -D warnings` exited 0. Control: with the inner `expect(dead_code)` removed it exited 101, with `SYSTEMONE_PATH`, `JevEndpoint`, `TransportFailure` and `post_systemone` "never used" in `crates/devflow-cli/src/triage_client.rs`.
- **Semver:** `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor --features test-support` exited 0: `Checked 202 checks: 202 pass, 58 skip`, `no semver update required`.
- **Core dependency tree:** `cargo tree -p devflow-core -e normal` has no `ureq`, `rustls` or `ring` (rg exit 1). Control: the same rg on `-p devflow` matched 10 lines.
- **Pinned container** (`mcr.microsoft.com/devcontainers/rust:2.0.13-1-bookworm`), run twice:
  - First run, after the dependency landed: ring compiled, and clippy and the full test suite printed `check.sh: all OK`. The run still hit the plan's 600 s bound, so the wrapper exited 124.
  - Rerun after Task 3, with a 900 s bound: exit 0 in 521 s, `check.sh: all OK`.
- **Task 3 RED:** 7 of the 9 new tests failed on their assertions. Examples: `left: Err(Unreachable) right: Err(Timeout)`, `left: "" right: "https://api.typesafe.ai"`, and `unwrap_err()` on an `Ok(JevEndpoint { .. api_key: "<redacted>" .. })`. Two passed at RED because Task 2's transport already did what they check: `a_refused_connection_is_unreachable` (every error mapped to Unreachable) and `a_non_json_body_is_reported_as_not_json`.
- **Task 3 GREEN:** the plan's nine-command `--no-tests=fail` chain exited 0, and each of the nine runs printed `1 passed`. Workspace clippy `-D warnings` exited 0.
- **Clippy control, Task 3:** with `#[cfg_attr(test, expect(dead_code, ..))]` removed from `endpoint_from_env`, clippy exited 101 with "function `endpoint_from_env` is never used" on `bin "devflow" test`.
- **COVERAGE.md:** one header row and nine capability rows. All four OPT-OUT rows give a reason.

## TDD Gate Compliance

| Plan | RED | GREEN | REFACTOR | Status |
|------|-----|-------|----------|--------|
| 54-01 Task 2 | e1720a6 | 66480e7 | none needed | compliant |
| 54-01 Task 3 | a32b13f | ccef350 | none needed | compliant |

The RED evidence is the nextest console output above, not a classifier record: no supported reporter format is configured for cargo/nextest here, the same as 54-02 and 54-03. Each RED commit carries compiling stubs (the Task 2 `post_systemone` that sends nothing; the Task 3 `endpoint_from` with no default or validation), so the target tests fail on assertions rather than on build errors.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Test design] `an_error_body_is_never_retained` control**
- **Found during:** Task 3
- **Issue:** The plan's control reads "the planted string is present in the served body the fake recorded". `FakeJev` records requests, not replies, so that check could only restate the fixture.
- **Fix:** The test asserts that the fixture plants the string. It then serves the same body with a 200 and asserts that `post_systemone` returns it. So a body that does reach the client is dropped only on the non-2xx path. It also asserts `request_count() == 2`.
- **Files modified:** crates/devflow-cli/src/triage_client.rs
- **Commit:** a32b13f

**2. [Rule 3 - Blocking] Container bound**
- **Found during:** Task 2
- **Issue:** The first `scripts/check-in-container.sh` run printed `check.sh: all OK`, but the plan's 600 s bound fired before the wrapper exited (124), so its own exit code was not observed.
- **Fix:** Reran once after Task 3 with a 900 s bound: exit 0 in 521 s.
- **Commit:** none (verification only)

**Minor additions beyond the plan's names:**
- `CapturedRequest::header(name)` and the `FAKE_JEV_NO_CONTENT_LENGTH` constant in test_support.
- `TYPESAFE_API_HOST` is `pub(crate)` rather than `pub`. In a binary-only crate the two have the same reach.

## Notes for later plans

- 54-06 deletes both `expect(dead_code)` attributes in triage_client.rs once `ask_server` calls `endpoint_from_env` and `post_systemone`.
- ureq honours `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` from the environment by default; that default is unchanged here. With an https proxy, TLS still runs end to end to TypeSafe. Not tested: a test run with an `HTTP_PROXY` set and no `NO_PROXY` for loopback would route the FakeJev calls through that proxy.

## Self-Check: PASSED

- FOUND: crates/devflow-cli/src/triage_client.rs, .planning/phases/54-decision-triage/COVERAGE.md, crates/devflow-core/src/test_support.rs, deny.toml
- FOUND commits: e1720a6, 66480e7, a32b13f, ccef350 (all ancestors of HEAD)
