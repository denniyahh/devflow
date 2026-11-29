---
phase: 54-decision-triage
plan: 11
subsystem: core corpus (threshold rule, report) and cli (__triage-score)
status: complete
tags: [triage, TRIAGE-01, "#343", D-01, D-04, D-05, D-06, D-07, D-08, D-10, D-11, D-24]
requires: ["54-04 (mine_project, select_precedents)", "54-09 (OPERATIONS.md)", "54-10 (main.rs)"]
provides:
  - "hidden `devflow __triage-score` (Command::Score): --project <name>=<path> (repeatable), --exclude <name>:<phase>, --model"
  - "devflow_core::corpus::{lowest_qualifying_threshold, choose_thresholds, ChosenThresholds, ThresholdChoice, ScoredEntry, MeasurementReport, ProjectCounts, CalibrationBucket, Baseline, render_report, select_precedent_entries, MIN_ANSWERED, MIN_AGREEMENT_PERCENT}"
  - "CorpusEntry::precedent, ExclusionCounts::by_reason"
  - "TransportFailure::fallback_reason (crate-private, shared with ask_server)"
affects: [54-12 (runs the tool on the real corpus and ships the thresholds), OPERATIONS.md hidden-command notes]
tech-stack:
  added: []
  patterns: ["threshold candidates are observed scores only, compared with triage::reaches (the run-time >=)", "agreement decided in integers", "files created 0600 and re-chmodded on rewrite"]
key-files:
  created:
    - crates/devflow-cli/src/triage_score.rs
    - crates/devflow-cli/tests/triage_score_e2e.rs
  modified:
    - crates/devflow-core/src/corpus.rs
    - crates/devflow-core/src/triage.rs
    - crates/devflow-core/src/test_support.rs
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/triage_client.rs
    - crates/devflow-cli/src/ask_server.rs
    - crates/devflow-cli/tests/common/mod.rs
    - OPERATIONS.md
decisions:
  - "A blocking-human entry is written to scores.jsonl with no scores (never sent), so choose_thresholds counts it from the same list it decides on"
  - "The option rule reads agreement from the operator's answer against Jev's pick, not the stored hit flag, so an own-words answer is a miss even in a hand-edited scores file"
  - "An --exclude naming no --project is refused before any request, alongside a repeated name and a path with neither .planning/ nor .devflow/"
metrics:
  duration: 24min
  completed: 2026-11-25
actuals:
  tokens: 17200
  tasks: 3
  commits: 4
plan_head_before: 0fc05daeba96025be9040e1839b98c5d187f9c6a
plan_head_after: bae0f52c1f13e32b58fce6f76d06cf271c4cc39c
---

# Phase 54 Plan 11: Jev measurement tool (`__triage-score`) Summary

`devflow __triage-score --project <name>=<path> …` mines each project, prints its mining counts, refuses without `TYPESAFE_API_KEY` before writing or sending anything, then scores every question leave-one-out against its own project's other answers with the run-time `jev_request`. It chooses the pre-check threshold, then the option threshold, by D-07's rule with D-24's `>=` over observed scores only. Everything goes to `triage/` in the user data dir (0700, files 0600), and `report.md` holds counts and scores only.

## Tasks

| Task | Name | Commit | Files |
|------|------|--------|-------|
| 1 (tracer) | Score a synthetic two-project corpus against the fake, counts-only report | 11e2218 | triage_score.rs, main.rs, corpus.rs, triage.rs, triage_client.rs, ask_server.rs, triage_score_e2e.rs, common/mod.rs, OPERATIONS.md |
| 2 | Threshold rule boundaries (D-07, D-11, D-24) | 6d4eea3 | corpus.rs (tests) |
| 3 | Leave-one-out, project scoping, private files, no-key refusal | a860705 | triage_score.rs (tests), triage_score_e2e.rs |
| — | Guard fix (Rule 3) | bae0f52 | test_support.rs |

## Verification

- Task 1 gate: RED first (`unrecognized subcommand '__triage-score'`), then both commands passed (1/1 each). Negative control: renaming `devflow score` and `DEVFLOW_DATA_DIR` in OPERATIONS.md made doc_check fail with "CLI subcommand `devflow score` is missing" and "`DEVFLOW_DATA_DIR` is missing", one control per half. File restored afterwards.
- Tracer feedback gate: the automated `<verify>` re-ran clean, so the later tasks went ahead.
- Task 2 gate: 11/11 named tests passed. `cargo semver-checks … --baseline-rev origin/develop --release-type minor` exit 0, `202 checks: 202 pass, 58 skip`, no semver update required.
  - **All 11 passed on Task 1's code before Task 2.** Task 1 built the full rule because the report needed it. To show the tests bite, a mutation put back both reviewed defects (strict `>` and a prepended 0.0 candidate). Four tests then failed on the intended values: `a_score_equal_to_the_threshold_is_answered` got Some(0.49), not 0.5. `the_threshold_never_goes_below_the_lowest_observed_score` got Some(0.0), not 0.6. `the_lowest_qualifying_threshold_wins` chose 0.4, not 0.5. `threshold_rule_needs_twenty_answered` got Some(0.0), not 0.3. The source was then restored.
- Task 3 gate: 6/6 named tests passed, plus one extra unit test (`a_path_that_is_no_project_or_a_repeated_name_is_refused`). They also passed first time on Task 1's code. Mutation controls: with leave-one-out removed (`None` for the excluded id), `scoring_never_puts_a_question_among_its_own_precedents` failed on `precedent_ids` that held the entry's own id. With modes of 0755/0644, `the_corpus_files_are_private_to_the_user` failed (493 ≠ 448). The source was then restored.
- `scripts/check.sh all`: exit 0, last line `==> check.sh: all OK`. Log: `$HOME/.cache/devflow-54-scratch/54-11/check-all.log`.
- Real-format check, one run, counts only: `env -u TYPESAFE_API_KEY DEVFLOW_DATA_DIR=$HOME/.cache/devflow-54-scratch/54-11/data cargo run -p devflow -- __triage-score --project devflow=<this worktree>`. It exited 1 with `refusing to score: no TYPESAFE_API_KEY is set`, and nothing was written: the data dir does not exist. Mining counts:
  `mined devflow: event entries 0, log entries 243; excluded: non_operator 0, unanswered 0, excluded_phase 0, auto 25, delegation 2, multi_select 8, duplicate_log 0, unparsed 2, unreadable_event_lines 0`
  The 243 log entries are non-zero and `unparsed` (2) is smaller, so the stop rule did not trip and the miner was left as it is.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] The raw permission-setter guard flagged the tool's two private-mode setters**
- **Found during:** `scripts/check.sh all` after Task 3
- **Issue:** `test_support::tests::no_test_writes_an_executable_stub_outside_write_executable` lists every `set_permissions(` outside its kept sites. The tool's 0700/0600 setters are production code, not test stubs.
- **Fix:** I added two `KEPT_PERMISSION_SETTERS` entries with the reason, the same way `registry.rs`'s 0700 directory site is kept.
- **Files modified:** crates/devflow-core/src/test_support.rs
- **Commit:** bae0f52

**2. [Rule 1 - Dedup] The transport-failure → fallback-reason mapping moved to `TransportFailure::fallback_reason`**
- **Found during:** Task 1
- **Issue:** The tool needed the same mapping as `ask_server::transport_fallback`, and a second copy would have drifted.
- **Fix:** One crate-private method in triage_client.rs, used by both callers. `triage::reaches` became `pub(crate)` so the threshold rule uses the run-time `>=`. Neither file is in the plan's `files_modified`.
- **Commit:** 11e2218

**3. [Rule 2] An `--exclude` naming no `--project` is refused**
- **Found during:** Task 3. A typo would otherwise silently exclude nothing (D-23).
- **Commit:** 11e2218 (behaviour), a860705 (test)

### Execution notes

- Tests ran through `cargo nextest run … --no-tests=fail` as the plan's gates specify. The broader `cargo test -p … --lib` line in `<verification>` is covered by `scripts/check.sh all`.
- Task 1 committed the RED test and the implementation together. The RED run is recorded above, not in a separate commit.
- One test control was wrong when first written and was fixed before commit. In `a_text_answer_is_a_miss`, 40/42 is 95.2%, which qualifies. The control now shows that the same 42 points with the two own-words answers turned into agreeing options qualify (41/42).

## Known Stubs

None.

## Self-Check: PASSED

- FOUND: crates/devflow-cli/src/triage_score.rs, crates/devflow-cli/tests/triage_score_e2e.rs
- FOUND in HEAD's history: 11e2218, 6d4eea3, a860705, bae0f52
