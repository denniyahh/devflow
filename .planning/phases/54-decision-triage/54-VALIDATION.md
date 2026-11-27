---
phase: "54"
slug: "decision-triage"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: validated
nyquist_compliant: true
wave_0_complete: true
created: "2026-11-24"
---

# Phase 54 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.
> The named tests and controls per roadmap criterion are in `54-RESEARCH.md` § "Validation Architecture"; the planner fills the map below from it.

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | cargo test / cargo-nextest (Rust) |
| **Config file** | `.config/nextest.toml` if present; `Cargo.toml` workspace |
| **Quick run command** | `cargo nextest run -p <pkg> --lib --no-tests=fail -E 'test(=module::path::name)'` (`--bin devflow` for the CLI) |
| **Full suite command** | `scripts/check.sh all` |
| **Estimated runtime** | ~600 seconds (full suite) |

---

## Sampling Rate

- **After every task commit:** Run the task's named nextest command(s)
- **After every plan wave:** Run `scripts/check.sh all`
- **Before `/gsd-verify-work`:** Full suite must be green
- **Max feedback latency:** 120 seconds per named test

---

## Per-Task Verification Map

| Task ID | Plan | Wave | Requirement | Threat Ref | Secure Behavior | Test Type | Automated Command | File Exists | Status |
|---------|------|------|-------------|------------|-----------------|-----------|-------------------|-------------|--------|
| 54-01-T1 | 01 | 1 | TRIAGE-01 | T-54-SC | ureq stack confirmed on crates.io before install | checkpoint (blocking-human) | — (operator answer recorded) | n/a | ✅ green (manual; evidence in SUMMARY/BAKEOFF) |
| 54-01-T2 | 01 | 1 | TRIAGE-01 | T-54-01, T-54-SC | key sent only as Bearer header; deny gate via per-crate exceptions | unit (bin) + cargo deny | `cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=triage_client::tests::a_post_reaches_the_endpoint_with_the_key_and_returns_its_json)'` && `cargo deny check licenses` (control: exit 4, `licenses FAILED`, `subtle`) | ✅ | ✅ green |
| 54-01-T3 | 01 | 1 | TRIAGE-04 | T-54-01, T-54-02, T-54-03 | typed failures carry no key; plain http only to loopback | unit (bin) | `…-E 'test(=triage_client::tests::no_failure_text_contains_the_key)'` (+7 in plan) | ✅ | ✅ green |
| 54-02-T1 | 02 | 1 | TRIAGE-01 | — | — | unit (core) | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=triage::tests::a_scored_question_above_both_thresholds_is_decided)'` | ✅ | ✅ green |
| 54-02-T2 | 02 | 1 | TRIAGE-01 | T-54-05 | invalid config escalates everything | unit (core) | `…-E 'test(=config::tests::an_invalid_threshold_escalates_everything)'` (+12 in plan) | ✅ | ✅ green |
| 54-02-T3 | 02 | 1 | TRIAGE-01 | T-54-04, T-54-06 | Jev never sees `recommended`; bad responses never decide | unit (core) + semver | `…-E 'test(=triage::tests::jev_never_sees_the_recommended_option)'` (+7) && semver-checks | ✅ | ✅ green |
| 54-03-T1 | 03 | 1 | #343 | T-54-08 | agent answers recorded as `agent:<name>` | e2e | `cargo nextest run -p devflow --test answer_provenance_e2e --no-tests=fail -E 'test(=an_agent_marked_answer_records_the_agent)'` (+ unmarked control) | ✅ | ✅ green |
| 54-03-T2 | 03 | 1 | #343 | T-54-07 | CLI cannot claim `triage:*` | unit (bin, core) | `…-E 'test(=commands::tests::the_cli_cannot_claim_triage)'` (+6) | ✅ | ✅ green |
| 54-04-T1 | 04 | 2 | TRIAGE-01 | — | — | unit (core) | `…-E 'test(=corpus::tests::a_projects_operator_answers_become_precedents)'` | ✅ | ✅ green |
| 54-04-T2 | 04 | 2 | TRIAGE-01, #343 | T-54-09, T-54-10 | operator-only labels; this project only | unit (core) | `…-E 'test(=corpus::tests::only_operator_answers_are_labels)'` (+8) | ✅ | ✅ green |
| 54-04-T3 | 04 | 2 | TRIAGE-01 | T-54-10 | auto/delegation picks excluded and counted | unit (core) | `…-E 'test(=corpus::tests::auto_picks_are_not_labels)'` (+6) | ✅ | ✅ green |
| 54-05-T1 | 05 | 2 | TRIAGE-02, TRIAGE-03 | — | — | unit (bin) | `…-E 'test(=commands::tests::ledger_prints_decided_and_escalated_sections)'` | ✅ | ✅ green |
| 54-05-T2 | 05 | 2 | TRIAGE-02 | — | escalated entry has no `answer` key | unit (core) | `…-E 'test(=history::tests::an_escalated_entry_has_no_answer_field)'` (+4) | ✅ | ✅ green |
| 54-05-T3 | 05 | 2 | TRIAGE-02 | T-54-11 | — | unit (core) + help snapshot + doc_check | `…-E 'test(=history::tests::history_shows_an_override_a_fallback_and_a_discard)'` (+help, doc_check, semver) | ✅ | ✅ green |
| 54-06-T1 | 06 | 3 | TRIAGE-01 | T-54-13, T-54-14 | no test reaches TypeSafe; triage answers attributed | e2e | `cargo nextest run -p devflow --test triage_e2e --no-tests=fail -E 'test(=an_above_threshold_question_is_answered_without_a_gate)'` (+ env-scrub test) | ✅ | ✅ green |
| 54-06-T2 | 06 | 3 | TRIAGE-01, TRIAGE-04 | T-54-12 | blocking-human never triaged | e2e | `…-E 'test(=a_blocking_human_question_is_never_triaged)'` (+7, incl. 1.0 and 0.0 controls) | ✅ | ✅ green |
| 54-06-T3 | 06 | 3 | TRIAGE-01 | T-54-09 | precedents from this project only | e2e + doc diff | `…-E 'test(=the_request_carries_this_projects_precedents)'` | ✅ | ✅ green |
| 54-07-T1 | 07 | 3 | TRIAGE-03 | — | — | unit (bin) | `…-E 'test(=commands::tests::an_override_is_listed_beside_the_original)'` (+ clap parse test) | ✅ | ✅ green |
| 54-07-T2 | 07 | 3 | TRIAGE-03 | T-54-15, T-54-16 | refused overrides leave events.jsonl byte-identical | unit (bin) | `…-E 'test(=commands::tests::an_override_of_an_unknown_question_changes_nothing)'` (+7) | ✅ | ✅ green |
| 54-07-T3 | 07 | 3 | TRIAGE-03 | T-54-15 | discarded run's overrides refused | e2e | `cargo nextest run -p devflow --test discard_debris_e2e --no-tests=fail -E 'test(=the_ledger_survives_discard)'` (+1) | ✅ | ✅ green |
| 54-08-T1 | 08 | 3 | TRIAGE-03 | — | — | unit (bin) | `…-E 'test(=pipeline_launch::tests::the_next_launch_carries_the_override)'` | ✅ | ✅ green |
| 54-08-T2 | 08 | 3 | TRIAGE-03 | T-54-17 | override text cannot close its prompt block | unit + insta | `…-E 'test(=prompt::tests::an_override_text_cannot_close_its_block)'` (+4, semver) | ✅ | ✅ green |
| 54-08-T3 | 08 | 3 | TRIAGE-01 | — | ask policy names who may answer (operator or triage) | unit + insta | `…-E 'test(=prompt::tests::the_ask_policy_says_who_may_answer)'` (+ `code_stage_prompt_is_unchanged_single_command_template` heading pin, + snapshots) | ✅ | ✅ green |
| 54-09-T1 | 09 | 4 | TRIAGE-04 | T-54-19 | fallback visible in events and status | e2e + unit | `cargo nextest run -p devflow --test triage_fallback_e2e --no-tests=fail -E 'test(=an_unreachable_endpoint_falls_back_to_the_operator)'` (+ status test) | ✅ | ✅ green |
| 54-09-T2 | 09 | 4 | TRIAGE-04 | T-54-18 | no event carries the key | e2e | `…-E 'test(=no_fallback_event_carries_the_key)'` (+8 incl. answering control) | ✅ | ✅ green |
| 54-09-T3 | 09 | 4 | TRIAGE-04 | T-54-19 | — | unit (bin) + doc_check + check.sh | `…-E 'test(=commands::tests::status_shows_triage_on_with_its_thresholds)'` (+3) | ✅ | ✅ green |
| 54-10-T1 | 10 | 5 | TRIAGE-01 | — | — | e2e (one real launch) | `cargo nextest run -p devflow --test no_triage_flag_e2e --no-tests=fail -E 'test(=start_with_no_triage_saves_it_in_the_run_state)'` (+1) | ✅ | ✅ green |
| 54-10-T2 | 10 | 5 | TRIAGE-01 | T-54-20 | flag refused where it changes nothing | e2e + unit (bin) | `…-E 'test(=start_with_no_triage_is_refused_when_triage_is_not_enabled)'` (+3) | ✅ | ✅ green |
| 54-11-T1 | 11 | 6 | TRIAGE-01 | — | — | e2e | `cargo nextest run -p devflow --test triage_score_e2e --no-tests=fail -E 'test(=scoring_a_synthetic_corpus_writes_a_counts_only_report)'` (+ doc_check) | ✅ | ✅ green |
| 54-11-T2 | 11 | 6 | TRIAGE-01 | — | — | unit (core) + semver | `…-E 'test(=corpus::tests::threshold_rule_needs_twenty_answered)'` (+7) | ✅ | ✅ green |
| 54-11-T3 | 11 | 6 | TRIAGE-01, #343 | T-54-21, T-54-22 | raw corpus private, report counts-only, leave-one-out | e2e + unit (bin) | `…-E 'test(=the_report_names_no_question_text)'` (+5) && `scripts/check.sh all` | ✅ | ✅ green |
| 54-12-T1 | 12 | 7 | TRIAGE-01, #343 | T-54-23 | — | manual (paid, operator) | — (report counts recorded) | n/a | ✅ green (manual; evidence in SUMMARY/BAKEOFF) |
| 54-12-T2 | 12 | 7 | TRIAGE-01 | T-54-23, T-54-24 | shipped defaults pinned to the record | unit (core) | `…-E 'test(=triage::tests::the_shipped_defaults_are_the_measured_ones)'` | ✅ | ✅ green |
| 54-13-T1 | 13 | 7 | #330 | T-54-25 | key names only, never values, on codex argv | unit (core) | `…-E 'test(=agents::codex::tests::ask_wiring_forwards_the_typesafe_variable_names)'` | ✅ | ✅ green |
| 54-13-T2 | 13 | 7 | #330 | — | — | unit (core, bin) | `…-E 'test(=agents::tests::codex_plan_takes_the_discuss_route)'` (+3) | ✅ | ✅ green |
| 54-13-T3 | 13 | 7 | #330, TRIAGE-01 | T-54-26, T-54-27 | scratch isolation; marker in a kept decision; claude and pi triage-on probes record scores, not no_api_key | manual live spike (paid) | — (evidence in SUMMARY) | n/a | ✅ green (manual; evidence in SUMMARY/BAKEOFF) |
| 54-14-T1 | 14 | 8 | #331 | T-54-28 | per-launch registration only | manual probe (paid) | — (evidence in SUMMARY) | n/a | ✅ green (manual; evidence in SUMMARY/BAKEOFF) |
| 54-14-T2 | 14 | 8 | #331 | — | — | unit (core) | `…-E 'test(=agents::antigravity::tests::ask_wiring_registers_devflow_for_this_launch_only)'` (+2) | ❌ W0 | ➖ skipped (plan's not-registered branch; refusal kept, `start_refuses_an_agent_without_an_ask_registration` passes) |
| 54-14-T3 | 14 | 8 | #331 | T-54-28, T-54-29 | scratch isolation | manual live spike (paid) | — (evidence in SUMMARY) | n/a | ➖ skipped (plan's not-registered branch; refusal kept, `start_refuses_an_agent_without_an_ask_registration` passes) |
| 54-15-T1/T2 (CR-01, WR-01) | 15 | — | TRIAGE-01 | T-54-37, T-54-38 | key and precedents never sent to an environment proxy; no redirects | e2e + unit (bin) | `cargo nextest run -p devflow --test triage_e2e --no-tests=fail -E 'test(=an_environment_proxy_never_carries_the_jev_call)'` && `…--bin devflow … -E 'test(=triage_client::tests::a_redirect_is_returned_as_its_status_not_followed)'` (control: `triage_client::tests::a_configured_proxy_receives_the_call_instead_of_the_target`) | ✅ | ✅ green |
| 54-16-T1/T2 (WR-02) | 16 | — | TRIAGE-04 | T-54-40, T-54-41 | fallback detail and status carry no response-body text | e2e + unit (core) | `cargo nextest run -p devflow --test triage_fallback_e2e --no-tests=fail -E 'test(=a_response_model_echoing_the_key_stays_out_of_the_log_and_status)'` && `…-E 'test(=a_response_choice_echoing_the_key_stays_out_of_the_log_and_status)'` (+5 `triage::tests` in plan) | ✅ | ✅ green |
| quick-261127-8qu (WR-03) | quick | — | TRIAGE-01 | — | a single-option question always escalates | unit (core) + e2e | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=triage::tests::a_single_option_question_escalates_whatever_it_scores)'` && `cargo nextest run -p devflow --test triage_e2e --no-tests=fail -E 'test(=a_single_option_question_is_never_triaged)'` | ✅ | ✅ green |
| quick-261127-8qu (WR-04) | quick | — | TRIAGE-01 | T-54-04 | recommendation stripped from question and context before Jev | unit (core) | `…-E 'test(=triage::tests::a_recommendation_line_in_the_context_never_reaches_jev)'` && `…-E 'test(=triage::tests::a_recommended_marker_in_the_question_never_reaches_jev)'` | ✅ | ✅ green |
| quick-261127-8qu (WR-05) | quick | — | TRIAGE-01 | T-54-10 | first answer is the label; an answer after a close is not | unit (core) | `…-E 'test(=corpus::tests::the_first_answer_is_the_label)'` && `…-E 'test(=corpus::tests::an_answer_after_a_close_is_not_a_label)'` | ✅ | ✅ green |

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

- [x] Fake Jev HTTP endpoint fixture (no test calls TypeSafe): `devflow_core::test_support::FakeJev` (54-01 Task 2), plus the `TYPESAFE_*` scrub in `tests/common/mod.rs` (54-06 Task 1)
- [x] Synthetic corpus fixtures (no real corpus content is committed; D-05): written inside each test (54-04, 54-05, 54-11)
- [x] New test files: `tests/answer_provenance_e2e.rs` (54-03), `tests/triage_e2e.rs` (54-06), `tests/triage_fallback_e2e.rs` (54-09), `tests/no_triage_flag_e2e.rs` (54-10), `tests/triage_score_e2e.rs` (54-11)

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| Scoring Jev on the real local corpus | TRIAGE-01 | Paid API calls on the operator's private corpus | Run the scoring tool and commit only counts and scores |
| codex / antigravity live discuss-route spike | #330, #331 | Paid live agent launches | One launch per agent, plus the CONTEXT.md-present control |

---

## Validation Sign-Off

- [x] All tasks have `<automated>` verify or Wave 0 dependencies
- [x] Sampling continuity: no 3 consecutive tasks without automated verify
- [x] Wave 0 covers all MISSING references
- [x] No watch-mode flags
- [x] Feedback latency < 120s
- [x] `nyquist_compliant: true` set in frontmatter

**Approval:** approved 2026-11-26 — CR-01/WR-01 closed by 54-15, WR-02 closed by 54-16; their named tests (incl. the configured-proxy control) re-run green at 3807310. 54-14-T2/T3 stay skipped by the plan's not-registered branch, not a coverage gap.

## Validation Audit 2026-11-26

| Metric | Count |
|---|---|
| Gaps found | 2 |
| Resolved | 0 |
| Escalated | 0 |

## Validation Audit 2026-11-27

| Metric | Count |
|---|---|
| Gaps found | 2 |
| Resolved | 2 |
| Escalated | 0 |

## Validation Audit 2026-11-27

| Metric | Count |
|---|---|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |
