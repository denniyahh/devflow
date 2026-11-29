---
phase: 54-decision-triage
plan: 06
subsystem: ask
tags: [triage, jev, ask-server, gate, e2e]
status: complete

requires:
  - phase: 54-01
    provides: triage_client (endpoint_from_env, post_systemone, EndpointRefused)
  - phase: 54-02
    provides: devflow_core::triage (pre_decide, jev_request, parse_jev_response, decide, event_fields, FallbackReason)
  - phase: 54-03
    provides: the `triage:jev` answerer and ANSWERING_POLICY_TRIAGE
  - phase: 54-04
    provides: corpus::precedents_for
provides:
  - triage step in AskServer::call ahead of Phase 53's gate path, bounded by TRIAGE_GATE_RESERVE and MIN_TRIAGE_BUDGET
  - OpenQuestion::triage (triage result computed once, carried into a re-call's question_asked)
  - gate-less question_asked for a decided question; answered_result naming the answerer
  - AskOverrides::env and the TYPESAFE_* scrub in the test harness
  - crates/devflow-cli/tests/triage_e2e.rs
  - ROADMAP Phase 54 criterion 1 and REQUIREMENTS TRIAGE-01/02 reworded per D-22
affects: [54-07, 54-08, 54-09]

actuals:
  tokens: 25000
  tasks: 3
  commits: 4
plan_head_before: a9f77d4
plan_head_after: 00298c1

tech-stack:
  added: []
  patterns:
    - "a triage decision is returned only after both ledger lines are appended with events::try_emit; any failure escalates to the gate"

key-files:
  created:
    - crates/devflow-cli/tests/triage_e2e.rs
  modified:
    - crates/devflow-cli/src/ask_server.rs
    - crates/devflow-cli/src/triage_client.rs
    - crates/devflow-cli/tests/common/ask_client.rs
    - crates/devflow-cli/tests/common/mod.rs
    - .planning/ROADMAP.md
    - .planning/REQUIREMENTS.md

key-decisions:
  - "TRIAGE_GATE_RESERVE is 5 s and MIN_TRIAGE_BUDGET 1 s (ask_server.rs:67, :71)"

requirements-completed: [TRIAGE-01, TRIAGE-04]

coverage:
  - id: D1
    description: "An above-threshold decision/discuss question is answered by triage with no gate"
    requirement: TRIAGE-01
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/triage_e2e.rs#an_above_threshold_question_is_answered_without_a_gate"
        status: pass
  - id: D2
    description: "Controls: threshold above the scores, zero threshold, blocking-human never triaged, triage off (default and per run), failing/slow/cancelled model, unwritable ledger, capped re-call"
    requirement: TRIAGE-01
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/triage_e2e.rs (13 named tests, plan Task 2)"
        status: pass
  - id: D3
    description: "The Jev request carries only this project's precedents and no recommended marker"
    requirement: TRIAGE-04
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/triage_e2e.rs#the_request_carries_this_projects_precedents"
        status: pass
---

# Phase 54 Plan 06: Triage in front of the gate — Summary

A first-time `decision` or `discuss` question in `devflow __ask` is now scored by Jev with this project's precedents and either answered at once (no gate, `answered_by` `triage:jev`) or sent down Phase 53's unchanged gate path; every failure escalates.

## Close-out note

The executing run committed all three tasks (75fe289, 42edd66, f695cb5, 00298c1) and stopped before writing this SUMMARY. The execute-phase safe-resume gate stopped on that state; the operator chose "close out manually" through `devflow_ask` (2026-11-25). This SUMMARY was written by the orchestrator from the commits and a fresh verification run, not by the executor.

## Verification (run 2026-11-25 at 00298c1)

- `cargo nextest run -p devflow --test triage_e2e --test ask_e2e --no-tests=fail`: 40 passed, 2 skipped. All 16 test names the plan's `<automated>` gates name appear as PASS in that log; a bogus name, as a control, does not.
- `cargo nextest run -p devflow --bin devflow --no-tests=fail`: 588 passed, 3 skipped.
- `route: auto` no longer appears in ROADMAP.md or REQUIREMENTS.md; triage_client.rs has no `expect(dead_code)` left.
- The D-22 hand edit of ROADMAP/REQUIREMENTS has its entry in `~/.config/agents/gsd-manual-fix-incidents.md` (2026-11-24).

The plan's `<verification>` names `cargo test`; it was run under nextest with `--no-tests=fail` (same targets), as in 54-05.

## Deviations from Plan

None known from the commits. The executor's own deviation record was lost with the run that did not reach this step.

## Threat Flags

None found in the diff review at close-out.

## Self-Check: PASSED

All four task commits are ancestors of HEAD; every file in `files_modified` is changed in a9f77d4..00298c1.
