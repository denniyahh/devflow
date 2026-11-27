---
phase: 54-decision-triage
plan: 16
subsystem: triage
status: complete
tags: [triage, jev, fallback, redaction, gap-closure]
requires: ["54-15"]
provides:
  - "parse_jev_response failure details that name only the field path and a fixed problem"
  - "e2e proof that a key and ESC[2J echoed into `model` or `answers.pick.choice` reach neither events.jsonl nor `devflow status`"
affects: [crates/devflow-core/src/triage.rs, crates/devflow-cli/tests/triage_fallback_e2e.rs]
tech-stack:
  added: []
  patterns: ["fallback detail = field path (literals + question-side option ids) + fixed problem text"]
key-files:
  created: []
  modified:
    - crates/devflow-core/src/triage.rs
    - crates/devflow-cli/tests/triage_fallback_e2e.rs
decisions:
  - "WR-02 closed at the source (fix (a)): no response value enters triage_fallback.detail; commands.rs triage_line, events.rs and ask_server.rs unchanged"
  - "54-02's 'detail names `c`' behaviour reversed on purpose: an unoffered choice is named by field path only"
metrics:
  duration: 11m
  completed: 2026-11-26
estimate:
  tokens: 30000
  tasks: 2
actuals:
  tokens: 2840
  tasks: 2
  commits: 4
plan_head_before: 1601b0cb47f4f8ef1abc28153b6732be36260242
plan_head_after: ef550d2c6998c48bc081d4360d3318cf9d852ba0
---

# Phase 54 Plan 16: Jev fallback details repeat no response value Summary

A Jev reply can no longer put its own text into `triage_fallback.detail`: every `parse_jev_response` failure now names only the field path and a fixed problem, so an echoed key or terminal escape reaches neither events.jsonl nor `devflow status` (review WR-02, VERIFICATION gap 2).

## Tasks

| Task | Name | RED commit | GREEN commit |
|------|------|------------|--------------|
| 1 (tracer) | A response model echoing the key stays out of the log and status | 9a613b9 | b3eb020 |
| 2 | No other parse failure repeats a response value | ff24918 | ef550d2 |

New detail texts (`triage.rs`):
- model mismatch: "the response's `model` is not the configured <expected_model>"
- unoffered choice: "`answers.pick.choice` is not an offered option"
- `expect_type`: "`answers.<q>.type` is not `<expected>`"
- unoffered probability key: "`answers.pick.probabilities` has an option that was not offered"
- sum: "`answers.pick.probabilities` does not sum to 1"
- `probability_at`: "`<path>` is not in [0, 1]"

The only `format!` arguments left in these functions are `expected_model` (devflow.toml), the `expected` literal, and question-side option ids through `bounded`. `DETAIL_VALUE_MAX_CHARS`, `bounded` and `parse_jev_response` docs updated to state the rule.

## TDD Gate Compliance

RED runs, made before the detail strings changed (each exit 100, assertion text quoted from nextest output):

- `a_response_model_echoing_the_key_stays_out_of_the_log_and_status`: `the detail carries the key: "response model test-key-not-secret\u{1b}[2J, configured jev-1.14.0"`
- `triage::tests::a_different_model_is_a_mismatch`: `the detail repeats the response's model: response model jev-1.13.0, configured jev-1.14.0`
- `triage::tests::a_choice_that_was_not_offered_is_unparsable`: ``the detail repeats the planted value: "`answers.pick.choice` `echoed\u{1b}[2J` is not an offered option"``
- `triage::tests::a_wrong_answer_type_names_the_field_not_the_value`: ``the detail repeats the planted value: "`answers.pick.type` is `echoed\u{1b}[2J`, expected `choice`"``
- `triage::tests::an_unoffered_probability_key_names_the_field_not_the_key`: ``the detail repeats the planted value: "`answers.pick.probabilities` has `echoed\u{1b}[2J`, which was not offered"``
- `triage::tests::an_out_of_range_probability_names_the_field_not_the_value`: ``the detail repeats the value: `answers.accept.noul` is 1.5, not in [0, 1]``
- `triage::tests::a_distribution_off_one_names_the_field_not_the_sum`: ``the detail repeats the sum: `answers.pick.probabilities` sums to 1.4, not 1``
- `a_response_choice_echoing_the_key_stays_out_of_the_log_and_status`: ``the detail carries the key: "`answers.pick.choice` `test-key-not-secret\u{1b}[2J` is not an offered option"``

GREEN: all 11 named gate commands in the plan's two `<verify>` blocks exit 0 (each `1 passed` under `--no-tests=fail`). Positive controls hold: both e2e tests assert the detail names the field (`model` plus `jev-1.14.0`; `answers.pick.choice`) and `status` prints `triage: fell back to the operator 1 time(s)` and the reason. Non-vacuous controls: the served body contains TEST_KEY (asserted before serving) and `fake.request_count() == 1`.

Tracer feedback gate (Task 1): `<verify>` re-run end to end after GREEN, 3/3 pass; expanded to Task 2.

## Verification

- `cargo nextest run -p devflow-core --lib --no-tests=fail`: 1036 passed, 0 skipped.
- `cargo nextest run -p devflow --test triage_fallback_e2e --no-tests=fail`: 13 passed, 1 skipped (an ignored test that `--run-ignored all` lists; not added by this plan).
- `cargo nextest run -p devflow --test triage_score_e2e --no-tests=fail`: 6 passed, 1 skipped.
- `scripts/check.sh all`: exit 0 (fmt, clippy `-D warnings`, `cargo test --workspace`); last lines of `/home/denniyahh/.cache/gsd-exec54.7afm/exec-54-16/check-all.log`:
  ```
  test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

  ==> check.sh: all OK
  ```
- No `pub` signature changed (`parse_jev_response` body and doc only), so the semver-checks run was not needed.

## Deviations from Plan

None - plan executed exactly as written. The e2e `ECHOED` const is `concat!("test-key-not-secret", "\u{1b}[2J")` because `concat!` takes only literals; the test asserts it equals `format!("{TEST_KEY}\u{1b}[2J")`.

REQUIREMENTS.md: `requirements.mark-complete` for TRIAGE-01/TRIAGE-04 deliberately not run; the phase verifier decides completion after re-verification (orchestrator instruction).

## Threat Flags

None. T-54-40 and T-54-41 mitigated as planned; no new surface.

## Self-Check: PASSED

- FOUND: crates/devflow-core/src/triage.rs, crates/devflow-cli/tests/triage_fallback_e2e.rs
- FOUND commits: 9a613b9, b3eb020, ff24918, ef550d2
