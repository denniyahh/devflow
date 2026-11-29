---
phase: 54-decision-triage
plan: 15
subsystem: triage-transport
status: complete
tags: [triage, jev, http, proxy, redirect, security, gap-closure]
requires:
  - phase: 54-decision-triage
    provides: post_systemone, FakeJev, the hermetic test command (54-01, 54-04)
provides:
  - "post_systemone connects directly (.proxy(None)) and never follows a redirect (.max_redirects(0))"
  - "FakeReply::redirect and FakeReply.location"
  - "PROXY_VARS scrubs NO_PROXY and no_proxy"
affects: [54-VERIFICATION gap 1, CR-01, WR-01]
tech-stack:
  added: []
  patterns: ["RED e2e with a second FakeJev as the proxy; stays-in-suite control showing a configured proxy does receive a CONNECT"]
key-files:
  created: []
  modified:
    - crates/devflow-cli/src/triage_client.rs
    - crates/devflow-cli/tests/triage_e2e.rs
    - crates/devflow-cli/tests/common/mod.rs
    - crates/devflow-core/src/test_support.rs
    - OPERATIONS.md
decisions:
  - "Proxy is off for every Jev base URL, TypeSafe included (operator's devflow_ask answer `all`, recorded in the plan); a proxy-only network falls back as unreachable (D-19)"
  - "A 3xx from the Jev endpoint is returned as HttpStatus, not followed (WR-01)"
metrics:
  duration: 12min
  completed: 2026-11-27
actuals:
  tokens: 2500
  tasks: 2
  commits: 4
plan_head_before: a0eabdd994fd1b169da46c123c48a8eeb8d392c9
plan_head_after: 36ef7ab3bb7b35937c13a724a7c6799560ad1462
---

# Phase 54 Plan 15: Jev call ignores environment proxies and redirects Summary

The Jev call in `post_systemone` now connects straight to the allowed endpoint (`.proxy(None)`) and returns a 3xx as `HttpStatus` instead of following it (`.max_redirects(0)`), so the key and precedents go only to TypeSafe or this host (D-01/D-03 restored; CR-01, WR-01 closed).

## Tasks

| Task | Name | Commits | Files |
|------|------|---------|-------|
| 1 | An environment proxy never carries the Jev call | b67f004 (RED), 0383a38 (GREEN) | tests/common/mod.rs, tests/triage_e2e.rs, src/triage_client.rs |
| 2 | A redirect is returned as its status, never followed | e6d3091 (RED), 36ef7ab (GREEN) | test_support.rs, src/triage_client.rs, OPERATIONS.md |

## RED evidence (negative controls in the failing direction)

Task 1, `an_environment_proxy_never_carries_the_jev_call`, run at b67f004 before `.proxy(None)` existed (exit 100):

```
thread 'an_environment_proxy_never_carries_the_jev_call' panicked at crates/devflow-cli/tests/triage_e2e.rs:202:5:
the proxy received the Jev call: [
    CapturedRequest {
        method: "CONNECT",
        path: "127.0.0.1:40513",
        headers: [ ("host", "127.0.0.1:40513"), ("user-agent", "ureq/3.5.2"), ("proxy-connection", "Keep-Alive") ],
        body: [],
    },
]
```

Task 2, `triage_client::tests::a_redirect_is_returned_as_its_status_not_followed`, run at e6d3091 before `.max_redirects(0)` existed (exit 100):

```
assertion `left == right` failed
  left: Err(HttpStatus { status: 500 })
 right: Err(HttpStatus { status: 302 })
```

The stays-in-suite control `a_configured_proxy_receives_the_call_instead_of_the_target` passes: an agent with an explicit proxy sends exactly one `CONNECT` naming the target's `127.0.0.1:<port>` to the proxy fake and nothing to the target.

## Verification run

- Task 1 verify chain (4 named nextest commands, `--no-tests=fail`): exit 0, 1 passed each.
- Task 2 verify chain (4 named nextest commands incl. `doc_check::doc_referenced_identifiers_exist_in_source`): exit 0, 1 passed each.
- `cargo nextest run -p devflow --test triage_e2e --no-tests=fail`: 17 passed, 1 skipped.
- `cargo nextest run -p devflow --test triage_fallback_e2e --no-tests=fail`: 11 passed, 1 skipped.
- `cargo nextest run -p devflow --bin devflow --no-tests=fail`: 615 passed, 3 skipped.
- `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`: exit 0, `Checked [ 0.091s] 202 checks: 202 pass, 58 skip`, `Summary no semver update required`.
- `scripts/check.sh all`: exit 0, last line `==> check.sh: all OK` (2158 passed, 0 failed across its `test result` lines).

## TDD Gate Compliance

RED `test(54-15)` commits b67f004 and e6d3091 each precede their GREEN `fix(54-15)` commits 0383a38 and 36ef7ab. No REFACTOR commit was needed.

## Deviations from Plan

The control test was committed with the GREEN commit of Task 1 rather than the RED one; it passes either way (it configures its own proxy), so it carries no RED signal. Otherwise none.

## Threat Flags

None: the change removes surface (T-54-37, T-54-38 mitigated; T-54-39 accepted and documented in OPERATIONS.md).

## Self-Check: PASSED

All five modified files exist; commits b67f004, 0383a38, e6d3091, 36ef7ab are ancestors of HEAD.
