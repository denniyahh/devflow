---
phase: quick-261207-rpd
plan: 01
status: complete
subsystem: auto-answer
tags: [jev, stripper, D-01, "#355"]
requires: []
provides: ["Jev-only stripper narrowed to a recommended parenthetical, parenthetical-only cut"]
affects: [crates/devflow-core/src/auto_answer.rs, crates/devflow-core/src/corpus.rs]
tech-stack:
  added: []
  patterns: []
key-files:
  created: []
  modified:
    - crates/devflow-core/src/auto_answer.rs
    - crates/devflow-core/src/corpus.rs
    - crates/devflow-cli/tests/auto_answer_e2e.rs
    - crates/devflow-cli/tests/auto_answer_score_e2e.rs
    - .planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-CONTEXT.md
decisions:
  - "Operator decision 2026-12-08 (paren-only): the Jev-only stripper removes only a parenthetical starting with 'recommended', not the rest of its line (D-01 rules 1 and 2 amended)"
  - "Whitespace after removal: a doubled space (space on both sides) collapses to one; the stripped line is trimmed at both ends"
  - "An unclosed '(recommended...' is cut to the end of its line so the marker never reaches Jev"
  - "Markup before the '(' stays (only the parenthetical goes); markup_start and MARKUP_CHARS deleted as unused"
metrics:
  duration: "~40 min"
  completed: 2026-12-07
estimate:
  tokens: 40000
actuals:
  tokens: 9920
  tasks: 3
  commits: 3
plan_head_before: 2c347b98299c499a0e1c8a1912c5dc5db4e79de4
plan_head_after: 2f13458809d6afb03e9baf4c75cfade11f9d3ed3
---

# Quick 261207-rpd: Jev-only stripper strips only a recommended parenthetical — Summary

The Jev-only stripper now removes only a `(recommended…)` parenthetical (any case) and keeps the rest of the line; every other form, and all 11 G1b neutral questions, reach Jev unchanged.

## Operator decision applied (post-planning)

devflow_ask answered by denniyahh, option `paren-only` (2026-12-08): only the parenthetical goes, not the rest of its line. PLAN.md was edited before Task 1 to reflect it (18 tests / 14 predicted red; Task 2 algorithm and test inputs; Task 3 amends rules 1 and 2).

Whitespace (executor's call): where the parenthetical had a space on both sides, the doubled space collapses to one; the line is then trimmed at both ends. `"a (Recommended), b"` therefore becomes `"a , b"` (stray space before the comma; harmless, no bias). Checked with a throwaway, uncommitted probe: `"Use X (Recommended because y"` -> `"Use X"`, `"a(Recommended) b"` -> `"a b"`, `"(Recommended)\nkeep"` -> `"keep"`, `"Use X (Recommendation) y"` unchanged.

## Task 1 red record (commit b3f4514, code at BASE 2c347b9)

`Summary [0.120s] 18 tests run: 4 passed, 14 failed, 1371 skipped` — exactly the predicted split.

Red (each on its intended assertion; left = what Jev received):
| Test | Assertion | Jev received |
|------|-----------|--------------|
| asking_which_approach_you_recommend_reaches_jev_unchanged | did not reach Jev unchanged | "Which approach do you" |
| asking_what_you_would_recommend_reaches_jev_unchanged | did not reach Jev unchanged | "What would you" |
| asking_for_the_recommended_setup_reaches_jev_unchanged | did not reach Jev unchanged | "What is the" |
| asking_for_a_recommended_way_reaches_jev_unchanged | did not reach Jev unchanged | "Is there a" |
| asking_for_a_recommendation_service_backend_reaches_jev_unchanged | did not reach Jev unchanged | "Which backend for the" |
| asking_about_our_recommendation_service_reaches_jev_unchanged | did not reach Jev unchanged | "Should we cache results in" |
| asking_whether_we_should_recommend_nextest_reaches_jev_unchanged | did not reach Jev unchanged | "Do you think" |
| asking_whether_we_also_recommend_a_guide_reaches_jev_unchanged | did not reach Jev unchanged | "Should" |
| asking_whether_we_only_recommend_b_reaches_jev_unchanged | did not reach Jev unchanged | "Should" |
| asking_which_crate_i_would_recommend_reaches_jev_unchanged | did not reach Jev unchanged | "Which crate would" |
| asking_whether_we_recommend_nextest_reaches_jev_unchanged | did not reach Jev unchanged | "Should" |
| i_would_recommend_b_reaches_jev_unchanged_by_decision | did not reach Jev unchanged | "" |
| a_recommended_label_reaches_jev_unchanged_by_decision | did not reach Jev unchanged | "" |
| only_the_recommended_parenthetical_is_cut_from_its_line | did not reach Jev as "Option a is flat" | "Option a" |

Green at BASE: the_planner_recommends_reaches_jev_unchanged_by_decision, a_capitalised_recommended_parenthetical_is_stripped, a_lowercase_recommended_parenthetical_is_stripped, a_recommended_parenthetical_with_more_words_is_stripped.

## Task 2 (commit dfc68de)

- #355 attribution posted before the fix: https://github.com/denniyahhco/devflow/issues/355#issuecomment-7501633298 (abcabb4 for 10 of 11 G1b questions; 8c5cba3 for "Should we recommend nextest?", checked against `git show 8c5cba3:…`).
- `recommendation_start` and 16 helper items replaced by `recommended_group` (byte range of the first `(` passing `starts_with_recommended`, through its first `)` or line end) and `strip_recommended_groups`.
- `strip_recommended_marker`, `starts_with_recommended`, `trailing_recommended_dash`, `id_carries_recommendation` byte-identical to BASE (scripted comparison; negative control: `strip_recommendation` reported changed).
- Verify chain exit 0: 18 exact-name tests, devflow-core lib 1389/1389, CLI e2e 32 passed (2 skipped), clippy -D warnings, fmt --check.
- Corpus test renamed `a_mined_label_reaches_jev_without_the_text_after_its_marker` -> `a_mined_label_reaches_jev_without_its_recommended_parenthetical`, now expecting "Use SQLite because PostgreSQL is overkill", doc comment citing the decision.

## Task 3 (commit 2f13458)

54.6-CONTEXT.md D-01 rules 1 and 2 replaced with the dated 2026-12-08 text; D-03 dated note added. `scripts/check.sh all`: exit 0, "all OK", 3021 tests passed (2 slow), 54 skipped.

## Deviations from Plan

1. **[Operator override] paren-only** — applied as above; PLAN.md amended before Task 1.
2. **[Rule 1 - own test bug] Dropped the `("- (recommended)", "")` RECOMMENDATION_CASES row** I added in the plan amendment: the label consumers prefix `Use SQLite `, and paren-only correctly keeps the `-`, so the row's expectation was wrong by construction. Empty-result coverage stays via `"(Recommended)"` and `"(Recommended: b)"`. PLAN.md updated.
3. **[Rule 1] stripping_keeps_non_ascii_text_before_the_marker** — plan text expected `strip_recommendation("(RECOMMENDED) b") == ""`; under paren-only the correct result is `"b"`, asserted that way.
4. **[Rule 1] corpus.rs `block_options` doc** said the stripper "cuts the rest of its line"; reworded.
5. **[Rule 3 / #482] TMPDIR bypass** — `status_prints_the_project_auto_answer_line_once` failed with `project_root: /tmp` because a stray `/tmp/.git` exists (known issue #482, not this change); passed with `TMPDIR=/var/tmp/...`. All later runs (chain, check.sh) used that TMPDIR.
6. `check.sh all` exceeded a 590 s foreground timeout once (killed, no result); rerun in the background finished green in ~10 min.

## Known Stubs

None.

## Self-check drift

- Docs: no README/ARCHITECTURE/OPERATIONS/docs text describes the stripper forms (rg found none).
- No env var or Command variant added (doc_check unaffected; check.sh green).
- Scratch: /var/tmp/rpd-scratch removed after this summary. GSD ledger file `gsd-plan-head-before-quick-261207-rpd` in the git dir kept (GSD protocol).

## Self-Check: PASSED

Commits b3f4514, dfc68de, 2f13458 are ancestors of HEAD; all modified files exist.
