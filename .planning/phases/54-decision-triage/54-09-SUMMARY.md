---
phase: 54-decision-triage
plan: 09
subsystem: cli (__ask, status)
status: complete
tags: [triage, D-19, TRIAGE-04, fallback, status]
requires: ["54-06 (triage step, TriageOutcome::Fallback on OpenQuestion)", "54-07", "54-10 (--no-triage / State::triage_off)", "54-01 (no response-body text in failure detail)", "54-02 (run_started_at, [triage] config)"]
provides:
  - "triage_fallback event appended in hold_question beside question_asked once the gate opens"
  - "commands::{triage_line, triage_fallback_tallies, fallback_tallies_from, FallbackTally, status_triage_config, url_host} (crate-private), printed by the status loop"
  - "crates/devflow-cli/tests/triage_fallback_e2e.rs: one test per fallback reason, the ask-lock case, the answering control and the no-leak check"
  - "OPERATIONS.md Decision triage section, triage_fallback event row, status row"
affects: [devflow status output for projects with a [triage] table, 54-13 live check of no_api_key]
tech-stack:
  added: ["toml (workspace dependency, already in Cargo.lock via devflow-core) on the devflow CLI crate"]
  patterns: ["status reads devflow.toml and the fallback tallies once per call, only when a [triage] table exists", "a run's fallbacks matched by run_started_at value, not timestamps"]
key-files:
  created:
    - crates/devflow-cli/tests/triage_fallback_e2e.rs
  modified:
    - crates/devflow-cli/src/ask_server.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/Cargo.toml
    - Cargo.lock
    - OPERATIONS.md
decisions:
  - "triage_line takes Option<&TriageConfig> (None = no [triage] table) instead of &TriageConfig, because TriageConfig cannot tell a missing table from enabled = false"
  - "A fallback count for the run takes precedence over the off/on lines in status"
  - "status_triage_config reads the table with toml in the CLI rather than adding a pub fn to devflow-core, keeping the published crate's API unchanged"
metrics:
  duration: ~20min
  completed: 2026-11-25
actuals:
  tokens: 10300
  tasks: 3
  commits: 4
plan_head_before: 4edf7d1f24768f15fce76dea7d9588ed0c1c402e
plan_head_after: b5587edefc6fac3dbc89754d2228c9058fd55981
requirements-completed: [TRIAGE-04]
---

# Phase 54 Plan 09: Triage fallback visibility Summary

A failing or missing Jev model now leaves a `triage_fallback` event (question id, `run_started_at`, reason, fixed-text detail) beside the question's `question_asked` when its gate opens, and `devflow status` prints a `triage:` line for every phase of a project with a `[triage]` table: its fallback count and last reason this run, or off / off for this run / escalating every question / on with thresholds and model, plus `via <host>` for a non-TypeSafe endpoint.

## Tasks

| Task | Name | Commits |
|------|------|---------|
| 1 (tracer) | An unreachable model is visible in the event log and in status | e8929e5 (RED), 48981dd |
| 2 | One test per failure reason, and the answering-model control | 6dbb4f6 |
| 3 | Status lines for every triage state, and the operator docs | b5587ed |

## Verification

- Task 1 chain (3 named tests): pass. RED before the emit: both e2e tests failed on `timed out after 30s waiting for the triage_fallback lines` (2 run, 0 passed); after it, 2/2 passed. Tracer gate: the verify chain re-ran green before Task 2.
- Task 2 chain (9 named tests): pass, 9 x `1 test run: 1 passed`. The whole target: 11 passed.
- Task 3 chain (4 status tests + `doc_check::doc_referenced_identifiers_exist_in_source`): pass.
- `cargo nextest run -p devflow --bin devflow`: 606 passed, 3 skipped (after Task 1; existing status tests unchanged).
- `scripts/check.sh all`: exit 0, last line `==> check.sh: all OK`; no `test result: FAILED` line in the output.

## TDD notes

- Task 1 e2e tests: real RED (target assertion, the missing event), then GREEN.
- `status_says_triage_fell_back` and the Task 3 status tests were written with `triage_line` (Task 1's action specifies every line), so they had no separate RED; their controls are inside each test (earlier-run event not counted, `via` absent for `api.typesafe.ai`, `on` line has no `off`).
- Task 2 tests pass first time: they exercise 54-06's reason mapping plus Task 1's emit; no reason needed an ask_server change.

## Deviations from Plan

**1. [Rule 3 - Blocking] `toml` dependency on the CLI crate**
- **Found during:** Task 1
- **Issue:** `TriageConfig` (54-02) is the same for "no `[triage]` table" and `enabled = false`, and the CLI could not parse devflow.toml itself.
- **Fix:** `toml.workspace = true` in `crates/devflow-cli/Cargo.toml` (already locked through devflow-core; Cargo.lock gains one dependency edge, no new package); `status_triage_config` checks the table, then calls `config::triage_config`.
- **Commit:** 48981dd

**2. [Plan signature] `triage_line(state, Option<&TriageConfig>, ...)`**
- The plan wrote `config: &TriageConfig`; `None` now means "no table", which the "no triage line" truth needs. Recorded under decisions.

**3. [Tooling] nextest instead of `cargo test`**
- Per the project notes, the bash-command-guard hook misreads `cargo test -p <pkg> --lib`; the same targets ran under `cargo nextest run ... --no-tests=fail`.

**4. [Test shape] Key reached the child: asserted from the fake's captured `authorization` header**
- `no_fallback_event_carries_the_key` asks for an assertion on the `Command`'s envs; `AskClient` builds the command internally, so the control asserts the key arrived at the fake as the bearer header instead (a stronger proof that the key was in the child's environment). The status output also must show the `fell back ... 1 time(s)` line, so the scan is not over empty output.

## Known Stubs

None.

## Threat Flags

None: the only new surface is reading devflow.toml and events.jsonl in `status`, both already read by DevFlow; T-54-18 is covered by `no_fallback_event_carries_the_key`, T-54-19 by the event and the status line.

## Self-Check: PASSED

- FOUND: crates/devflow-cli/tests/triage_fallback_e2e.rs, crates/devflow-cli/src/ask_server.rs, crates/devflow-cli/src/commands.rs, OPERATIONS.md
- FOUND commits: e8929e5, 48981dd, 6dbb4f6, b5587ed
