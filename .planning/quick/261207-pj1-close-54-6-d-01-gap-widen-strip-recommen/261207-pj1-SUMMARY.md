---
phase: quick-261207-pj1
plan: 01
subsystem: devflow-core/auto_answer
tags: [auto-answer, jev, d-01, recommendation-stripper]
status: complete
requires: []
provides: [widened Jev-only strip_recommendation covering the 2026-12-07 D-01 forms]
affects: [crates/devflow-core/src/auto_answer.rs, corpus precedent selection via RECOMMENDATION_CASES]
tech-stack:
  added: []
  patterns: [private marker helpers chained into recommendation_start]
key-files:
  created: []
  modified: [crates/devflow-core/src/auto_answer.rs]
decisions:
  - "Verb-phrase modifiers: closed modal list (can, could, may, might, must, shall, should, will, would) plus adverbs = all-letter -ly words or also/still/not, at most three, before recommend"
  - "In recommendation_start, pronoun_marker and possessive_marker are tried before labelled_marker so the earliest start wins on one match (e.g. 'I recommend: b' cuts at I)"
metrics:
  duration: ~6 min
  completed: 2026-12-07
commits: 2
plan_head_before: 5452377aa89caa370fe28b5f16a110a8cd5db4ef
plan_head_after: abcabb4e9b50f38f0c30d88ef2eb93d14b833f18
actuals:
  tokens: 9000
  tasks: 2
  commits: 2
---

# Phase quick-261207-pj1 Plan 01: Close the 54.6 D-01 gap Summary

The Jev-only recommendation stripper now cuts I/We with a contraction, modal or adverb before `recommend`, `Recommended <noun>:` and `Recommend:`, `My/Our recommendation`, and a heading that is only the marker word, on every Jev surface; the two prose controls still reach Jev unchanged.

## Tasks

| Task | Name | Commit | Files |
|------|------|--------|-------|
| 1 | Add the D-01 gap forms to RECOMMENDATION_CASES (failing) | cc47f92 | crates/devflow-core/src/auto_answer.rs |
| 2 | Widen strip_recommendation to the decided D-01 forms | abcabb4 | crates/devflow-core/src/auto_answer.rs |

## Verification

- Red gate at cc47f92: `auto_answer::tests::no_recommendation_reaches_jev_from_the_question_or_context` exited 100 with `FAIL` and the panic text `input "I strongly recommend b" as the question reached Jev`.
- At abcabb4 (working tree before commit, same bytes): the five RECOMMENDATION_CASES consumers and `neutral_text_reaches_jev_unchanged` each passed (1 passed), the full devflow-core lib suite ran 1371 passed, 0 skipped; `cargo clippy -p devflow-core --all-targets -- -D warnings` and `cargo fmt --all -- --check` exited 0.
- `git diff` hunks touch only recommendation_start, labelled_marker, pronoun_marker and new helpers (heading_marker, possessive_marker, previous_word_end, word_ending, is_modifier, skip_emphasis_and_spaces, MODALS, PLAIN_ADVERBS, PRONOUN_SUFFIXES, MAX_MODIFIERS); strip_recommended_marker, starts_with_recommended and trailing_recommended_dash are unchanged.
- Post-commit gate: fix subject, preceding test subject and `Refs #355` all present.

## Deviations from Plan

**1. [Rule 1 - Bug] Marker precedence in recommendation_start**
- **Found during:** Task 2
- **Issue:** The existing `labelled_marker(...).or(pronoun_marker(...))` order would return the later index when both match one `recommend` (e.g. `I recommend: b` kept `I`); the plan's `.or(possessive_marker)` after pronoun had the same shape for `My recommendation: b`.
- **Fix:** Chain pronoun_marker, then possessive_marker, then labelled_marker, so the earliest start wins.
- **Commit:** abcabb4

**2. Small helper split (style, ~40-line rule):** labelled_marker's markup skip became `skip_emphasis_and_spaces`; pronoun and possessive share `previous_word_end` and `word_ending`.

## Self-Check: PASSED

- FOUND: crates/devflow-core/src/auto_answer.rs
- FOUND: cc47f92 (ancestor of HEAD)
- FOUND: abcabb4 (HEAD)
