---
phase: quick-261127-8qu
plan: 01
subsystem: triage
tags: [triage, corpus, jev, d-10, review-fix]
status: complete
requires: []
provides:
  - "EscalateReason::SingleOption (single_option); pre_decide(spec, config)"
  - "question/context recommendation scrub in jev_request"
  - "first-resolution-wins answer fold in corpus::mine_events"
affects: [crates/devflow-core/src/triage.rs, crates/devflow-core/src/corpus.rs, crates/devflow-cli/src/ask_server.rs]
tech-stack:
  added: []
  patterns: ["per-line free-text scrub reusing strip_recommended_marker"]
key-files:
  created: []
  modified:
    - crates/devflow-core/src/triage.rs
    - crates/devflow-core/src/corpus.rs
    - crates/devflow-cli/src/ask_server.rs
    - crates/devflow-cli/tests/triage_e2e.rs
    - OPERATIONS.md
    - .planning/phases/54-decision-triage/54-REVIEW-DISPOSITION.md
decisions:
  - "Single-option check runs after blocking-human and unset-threshold checks, so those keep their reasons"
metrics:
  duration: ~12min
  completed: 2026-11-27
actuals:
  tokens: 5600
  tasks: 3
  commits: 7
plan_head_before: 5483357997725d496b881ac33b5030dfb25f80f7
plan_head_after: b9bcdd6c1a0449b8330d5ff7b3d06dbf8470341d
---

# Quick 261127-8qu: Fix Phase 54 review warnings WR-03, WR-04, WR-05 Summary

A one-option question now escalates as `single_option` without a Jev request; recommendation lines and markers are scrubbed from the question and context Jev receives; the corpus labels a question by its first resolution, so a close before an answer leaves it unanswered, as the ledger does.

## Commits

| Task | Commit | Message |
|------|--------|---------|
| 1 RED | a21ec05 | test(quick-261127-8qu): add failing single-option triage tests |
| 1 GREEN | 52b6dfc | fix(triage): escalate a single-option question (WR-03) |
| 2 RED | 93a6fcd | test(quick-261127-8qu): add failing recommendation-in-context tests |
| 2 GREEN | ded79e7 | fix(triage): strip the recommendation from question and context (WR-04) |
| 3 RED | f5d13d5 | test(quick-261127-8qu): add failing corpus first-resolution tests |
| 3 GREEN | 11da51d | fix(corpus): keep the first answer and honour closes (WR-05) |
| 3 docs | b9bcdd6 | docs(54): record WR-03, WR-04, WR-05 fixed |

## RED evidence (each test failed on an assertion before its fix, then passed)

- `triage_e2e::a_single_option_question_is_never_triaged`: `assertion left == right failed ... left: String("decided") right: "escalated"` (triage_e2e.rs:408).
- `triage::tests::a_single_option_question_escalates_whatever_it_scores`: `expected an escalation, got Decided { option_id: "a", scores: JevScores { accept: 0.5, top_option: "a", top_probability: 1.0, .. } }` (control `decide` alone was `Decided`, as required).
- `triage::tests::a_recommendation_line_in_the_context_never_reaches_jev`: panicked at the `!serialized.contains("Recommended: b")` assert; the request carried `"context":"planning\nRecommended: b\n  I recommend the nested layout.\nkeep the old path"`.
- `triage::tests::a_recommended_marker_in_the_question_never_reaches_jev`: `left: String("Which layout? (Recommended: b)") right: "Which layout?"`.
- `corpus::tests::an_answer_after_a_close_is_not_a_label`: panicked at `report.entries.is_empty()`; entries held `events:q1`.
- `corpus::tests::the_first_answer_is_the_label`: `left: Option { option_id: "b" } right: Option { option_id: "a" }`.

All six pass after their fixes, each gated as one named test with `cargo nextest run ... --no-tests=fail -E 'test(=...)'` (each run reported `1 passed`). Regressions also pass: `a_blocking_human_question_is_never_scored`, `no_threshold_escalates_without_a_request`, e2e `a_blocking_human_question_is_never_triaged`, `jev_never_sees_the_recommended_option` (unit and e2e), `a_recommended_marker_in_a_label_is_stripped`, `an_operator_override_replaces_the_label`.

## Gates

- `cargo fmt --all --check`: exit 0.
- `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`: exit 0, `Checked 202 checks: 202 pass, 58 skip`. This shows the rest of devflow-core is additive; triage.rs and corpus.rs are not in the baseline, so it says nothing about the new variant or the `pre_decide` signature.
- `scripts/check.sh all`: exit 0 (`==> check.sh: all OK`), no `FAILED`/`panicked` line in its output.
- `graphify update .`: exit 0 (no code-graph topology changes).
- Disposition patterns: `fixed` rows for WR-03/04/05 and `^open: 2$` match after the edit; the controls `^| WR-03 | warning | open |` and `^open: 5$` matched before and the first no longer matches.

## Deviations from Plan

None - plan executed exactly as written.

## Manual GSD artifact edit

`54-REVIEW-DISPOSITION.md` was hand-edited at the operator's direction (WR-03/04/05 `fixed`, Source `quick 261127-8qu`, `open: 2`); the entry is appended to `~/.config/agents/gsd-manual-fix-incidents.md`.

## Cleanup

Scratch directory `/var/home/denniyahh/.cache/claude-scratch/261127-8qu` (test and gate logs) removed after this summary was written. No processes were left running.

## Self-Check: PASSED

All six modified files exist; commits a21ec05, 52b6dfc, 93a6fcd, ded79e7, f5d13d5, 11da51d, b9bcdd6 are ancestors of HEAD (`git rev-list --count 5483357..HEAD` = 7).
