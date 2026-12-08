---
phase: quick-261207-rpd
plan: 01
type: execute
wave: 1
depends_on: []
files_modified:
  - crates/devflow-core/src/auto_answer.rs
  - crates/devflow-core/src/corpus.rs
  - crates/devflow-cli/tests/auto_answer_e2e.rs
  - crates/devflow-cli/tests/auto_answer_score_e2e.rs
  - .planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-CONTEXT.md
autonomous: true
requirements: ["#355", "D-01", "D-01a", "D-03"]

estimate:
  tokens: 40000
  raw_tokens: 80000
  tasks: 3
  confidence: high

must_haves:
  truths:
    - "Each of the 11 neutral questions in the 54.6-VERIFICATION.md G1b probe table reaches Jev unchanged and sendable (one named test each)"
    - "'I'd recommend b', 'Recommended: b' and 'The planner recommends B.' reach Jev unchanged and sendable, by the operator decision of 2026-12-08 (one named test each, the decision cited in each test's doc comment)"
    - "A parenthetical that starts with the word 'recommended', any case, is cut with its parentheses: '(Recommended)', '(recommended)', '(Recommended by researcher)' (one named test each)"
    - "Operator decision 2026-12-08 (devflow_ask, option paren-only): ONLY the parenthetical is removed, not the rest of the line; D-01 rule 2 is amended too: 'Option a (Recommended) is flat' reaches Jev as 'Option a is flat' (one named test); D-01 rule 3 (empty result) stays"
    - "A test(54.6) commit adding the 18 tests lands before the fix(54.6) commit; at the test commit the 14 tests predicted red fail and the 4 predicted green pass, and the SUMMARY records the nextest summary line and each failure's assertion text"
    - "pub fn strip_recommended_marker, starts_with_recommended and trailing_recommended_dash keep identical bytes (D-01a); the option-id rule id_carries_recommendation is unchanged (D-01 rule 1 slug rule)"
    - "54.6-CONTEXT.md D-01 rules 1 and 2 state the 2026-12-08 decisions with their date, and D-03 carries a dated note that its labelled and pronoun inputs are no longer markers"
  artifacts:
    - path: "crates/devflow-core/src/auto_answer.rs"
      provides: "recommendation_start narrowed to a '(' whose text starts with the word 'recommended'; the jev_only_stripper test module; RECOMMENDATION_CASES reduced to parenthetical rows"
      contains: "mod jev_only_stripper"
    - path: ".planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-CONTEXT.md"
      provides: "D-01 rules 1 and 2 amended 2026-12-08"
      contains: "2026-12-08"
  key_links:
    - from: "crates/devflow-core/src/auto_answer.rs"
      to: "crates/devflow-core/src/auto_answer.rs"
      via: "strip_recommendation -> recommendation_start is the only filter on the question, context, label, description and precedent surfaces of jev_request (callers ~:407, :440, :458, :818, :828) and on text_sendable (~:1048)"
    - from: "crates/devflow-core/src/auto_answer.rs"
      to: "crates/devflow-core/src/corpus.rs"
      via: "RECOMMENDATION_CASES is iterated by corpus::tests::a_precedent_that_is_not_sendable_is_never_selected; precedent_sendable gates select_precedent_entries (corpus.rs ~:818)"
    - from: "crates/devflow-core/src/auto_answer.rs"
      to: "crates/devflow-cli/tests/auto_answer_e2e.rs"
      via: "pre_decide escalates not_sendable only when strip_recommendation empties the question; the e2e input must be one the narrowed stripper still empties"
---

<objective>
Apply the operator decision of 2026-12-08, which supersedes the 2026-12-07 widening (commit abcabb4): the Jev-only stripper `strip_recommendation` in crates/devflow-core/src/auto_answer.rs (~:475) removes only a parenthetical that starts with "recommended", any case, parentheses included: "(Recommended)", "(recommended)", "(Recommended by researcher)". Every other form reaches Jev unchanged. This closes the G1b regression in .planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-VERIFICATION.md (ordinary questions cut to sendable fragments such as "Which approach do you") by deciding that the non-parenthetical forms are not markers.

Reading of the decision this plan implements (stated so the executor does not drift):
- "Only" removes every other Jev-only form, including forms that predate abcabb4: the colon label ("Recommended: b" must reach Jev unchanged), the I/We verb phrase ("Should we recommend nextest?" is one of the 11 G1b questions and must reach Jev unchanged), the possessive, the heading, the bracket ("[recommended]") and the dash (" - recommended") forms.
- "Starts with 'recommended'" is the test the public stripper already uses for its groups: `starts_with_recommended` (after optional whitespace, the first word is "recommended", ASCII case ignored). Reusing it adds no matching code. Consequences: "(Recommendation) ..." and "(**Recommended**)" are not markers and reach Jev unchanged.
- ~~The operator amended rule 1 only, so D-01 rule 2 (cut to the end of the line) stands.~~ SUPERSEDED by operator decision 2026-12-08 (devflow_ask, answered_by denniyahh, option `paren-only`), made after planning: the stripper removes ONLY the parenthetical, parentheses included, not the rest of the line. This amends D-01 rule 2 as well as rule 1. "Option a (Recommended) is flat" -> "Option a is flat"; "Use SQLite (Recommended) because PostgreSQL is overkill" -> "Use SQLite because PostgreSQL is overkill", so corpus::tests::a_mined_label_reaches_jev_without_the_text_after_its_marker changes in the fix commit, citing the decision. Rule 3 (a line left with no letter or digit is dropped; nothing left = empty) stands. Whitespace (executor's call): where the parenthetical leaves a space on both sides, the doubled space collapses to one; the stripped line is trimmed at both ends. An unclosed "(recommended..." is cut to the end of its line, so the marker never reaches Jev. Markup before the "(" is no longer carried away (only the parenthetical goes), so markup_start and MARKUP_CHARS become unused and are deleted.
- The option-id slug rule (`id_carries_recommendation`, ~:1054) is not the stripper and stays unchanged. `pub fn strip_recommended_marker` (~:761) stays unchanged (D-01a).

Tracer: not used. The change narrows one private function on a path that is already wired and tested end to end; a thin slice adds no information.

Purpose: the phase goal clause "never sends Jev a biased or empty question" must not be bought by sending Jev a question nobody asked. The operator chose to accept unstripped non-parenthetical recommendations over damaged neutral questions.
Output: three commits on feature/phase-54.6: `test(54.6): ...` (18 new tests, 14 red), `fix(54.6): ...` (narrowed stripper, superseded tests updated), `docs(54.6): ...` (D-01 rule 1 amended).
</objective>

<execution_context>
@~/.claude/gsd-core/workflows/execute-plan.md
@~/.claude/gsd-core/templates/summary.md
</execution_context>

<context>
@.planning/STATE.md
@./CLAUDE.md
@.planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-CONTEXT.md
@.planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-VERIFICATION.md

Working tree root: /var/home/denniyahh/Github/devflow/.worktrees/phase-54.6, branch feature/phase-54.6. Before the first commit run `git rev-parse --show-toplevel` and `git rev-parse --abbrev-ref HEAD` and confirm both. Record `BASE=$(git rev-parse HEAD)` before Task 1; Task 2 compares against it.

Facts checked while planning (2026-12-07):
- `git log abcabb4..HEAD -- crates/` is empty, so the verifier's compiled HEAD probe (54.6-VERIFICATION.md "Probe results") describes the code this plan starts from.
- The 11 G1b questions, exact text (the first 11 rows of the probe table): "Which approach do you recommend: SQLite or Postgres?", "What would you recommend here: a or b?", "What is the recommended setup: flat or nested?", "Is there a recommended way: a or b?", "Which backend for the recommendation service: Redis or Postgres?", "Should we cache results in our recommendation service?", "Do you think we should recommend nextest in the README?", "Should we also recommend the migration guide?", "Should we only recommend b?", "Which crate would I normally recommend to new users?", "Should we recommend nextest?".
- Tests that encode forms this decision removes (all must change in Task 2): in auto_answer.rs RECOMMENDATION_CASES (~:1074) and its four consumers (~:1325, :1606, :1632, :1681), a_neutral_question_is_sendable (~:1385), a_recommendation_line_in_the_context_never_reaches_jev (~:1525), a_recommended_marker_in_the_question_never_reaches_jev (~:1544, the "[recommended]" context), a_recommended_marker_in_a_label_is_stripped (~:1553, Jev criterion for the bracket and dash labels), the_public_marker_stripper_leaves_an_emphasised_marker_unchanged (~:1581, its Jev assertions), stripping_keeps_non_ascii_text_before_the_marker (~:1744), a_description_or_context_left_empty_is_omitted (~:1772); in corpus.rs a_precedent_with_a_marker_in_its_question_is_sent_stripped (~:1850) and the RECOMMENDATION_CASES loop (~:1789); in the CLI, auto_answer_e2e.rs a_question_emptied_by_stripping_is_escalated_without_asking_jev (~:589) and auto_answer_score_e2e.rs a_not_sendable_entry_is_skipped_and_not_counted_as_sent (~:186). corpus.rs a_not_sendable_entry_is_not_counted_as_sent (~:2588) builds ScoredEntry::not_sendable directly and does not depend on the stripper: leave it.
- #355 already carries an `## Attribution` comment, but it attributes the original under-stripping (ded79e7), not the abcabb4 over-stripping. The global commit-msg guard checks only that a fix's issue has an Attribution section; the global rule requires the bug being fixed to be attributed before the fix.
- The verifier ran nextest with TMPDIR on a /var/tmp scratch dir (#482). Do the same if a run fails on temp space; /tmp is RAM-backed.
</context>

<tasks>

<task type="auto" tdd="true">
  <name>Task 1: Add the 18 one-scenario tests and commit them red</name>
  <files>crates/devflow-core/src/auto_answer.rs</files>
  <behavior>
    - Each of the 11 G1b questions, as the question, is sendable and reaches Jev unchanged (state.question equals the input). Predicted RED at BASE: the verifier's HEAD probe cuts all 11 to fragments.
    - "I'd recommend b" and "Recommended: b", as the question, are sendable and reach Jev unchanged, by the 2026-12-08 decision. Predicted RED at BASE: both strip to "" (probe table).
    - "The planner recommends B.", as the question, is sendable and reaches Jev unchanged, by the 2026-12-08 decision. Predicted GREEN at BASE, from code reading: "recommends" is not a whole-word match for any current marker and the line has no "(", "[", dash or "#".
    - Option label "Use SQLite (Recommended)", "Use SQLite (recommended)" and "Use SQLite (Recommended by researcher)" each reaches Jev as "Use SQLite" with no "recommend" in the body. Predicted GREEN at BASE: the current group marker already cuts them.
    - (Operator decision 2026-12-08, paren-only) "Option a (Recommended) is flat", as the question, reaches Jev as "Option a is flat". Predicted RED at BASE: the current stripper cuts to the end of the line, leaving "Option a".
  </behavior>
  <action>
Inside `mod tests` of crates/devflow-core/src/auto_answer.rs add a nested `mod jev_only_stripper` (with `use super::*;`) after the existing stripper tests, so its tests are named `auto_answer::tests::jev_only_stripper::<name>`. Give the module a doc comment saying it holds the scope of the Jev-only stripper under D-01 rule 1 as amended by the operator decision of 2026-12-08: only a parenthetical that starts with "recommended" is cut.

Add two helpers in the module:
- `assert_question_reaches_jev_unchanged(question: &str)`: builds `QuestionSpec { question: question.to_string(), ..two_options() }`, asserts `jev_request(&spec, &[], MODEL)["state"]["question"]` equals `question` with the message `question {question:?} did not reach Jev unchanged`, then asserts `sendable(&spec)` with the message `question {question:?} was not sendable`.
- `assert_question_reaches_jev_as(question: &str, expected: &str)`: same spec as above; asserts `state.question == expected` with the message `question {question:?} did not reach Jev as {expected:?}`.
- `assert_label_reaches_jev_stripped(label: &str)`: builds `spec(vec![option("a", label, None), option("b", "Nested", None)], None)`, asserts `request["state"]["options"][0]["label"] == "Use SQLite"` and calls the existing `assert_no_recommendation(&request, label, "label")`.

Add 18 tests, each calling one helper with one input, one scenario per test (global test rule). Names describe behaviour, never review rounds or finding ids:
1. `asking_which_approach_you_recommend_reaches_jev_unchanged` with "Which approach do you recommend: SQLite or Postgres?"
2. `asking_what_you_would_recommend_reaches_jev_unchanged` with "What would you recommend here: a or b?"
3. `asking_for_the_recommended_setup_reaches_jev_unchanged` with "What is the recommended setup: flat or nested?"
4. `asking_for_a_recommended_way_reaches_jev_unchanged` with "Is there a recommended way: a or b?"
5. `asking_for_a_recommendation_service_backend_reaches_jev_unchanged` with "Which backend for the recommendation service: Redis or Postgres?"
6. `asking_about_our_recommendation_service_reaches_jev_unchanged` with "Should we cache results in our recommendation service?"
7. `asking_whether_we_should_recommend_nextest_reaches_jev_unchanged` with "Do you think we should recommend nextest in the README?"
8. `asking_whether_we_also_recommend_a_guide_reaches_jev_unchanged` with "Should we also recommend the migration guide?"
9. `asking_whether_we_only_recommend_b_reaches_jev_unchanged` with "Should we only recommend b?"
10. `asking_which_crate_i_would_recommend_reaches_jev_unchanged` with "Which crate would I normally recommend to new users?"
11. `asking_whether_we_recommend_nextest_reaches_jev_unchanged` with "Should we recommend nextest?"
12. `i_would_recommend_b_reaches_jev_unchanged_by_decision` with "I'd recommend b"
13. `a_recommended_label_reaches_jev_unchanged_by_decision` with "Recommended: b"
14. `the_planner_recommends_reaches_jev_unchanged_by_decision` with "The planner recommends B."
15. `a_capitalised_recommended_parenthetical_is_stripped` with "Use SQLite (Recommended)"
16. `a_lowercase_recommended_parenthetical_is_stripped` with "Use SQLite (recommended)"
17. `a_recommended_parenthetical_with_more_words_is_stripped` with "Use SQLite (Recommended by researcher)"
18. `only_the_recommended_parenthetical_is_cut_from_its_line` with ("Option a (Recommended) is flat", "Option a is flat"), doc comment citing the operator decision of 2026-12-08 (paren-only)
Tests 12-14 each carry a doc comment citing the operator decision of 2026-12-08 (this is what "by decision" means). Tests 1-11 share one doc line each saying the question carries no recommendation and must reach Jev with its meaning intact (D-03 neutral-text control). Copy the 11 question strings byte for byte from the probe table in 54.6-VERIFICATION.md.

Do not change any non-test code in this task. Run the module, save its full output under a scratch directory you create (not /tmp, not the repo), and record in the SUMMARY: the nextest summary line, the 14 red test names with each first assertion message, and the 4 green names. Predicted: 14 failed (tests 1-13 and 18), 4 passed (14-17). If any of tests 1-11 passes at BASE, stop and report: that contradicts the verifier's compiled probe. If test 14 fails at BASE, record it as red; do not adjust the test to fit the prediction. Then run cargo fmt on the file and commit only auto_answer.rs with `git commit` (no `--no-verify`): subject `test(54.6): pin the Jev-only stripper scope of the 2026-12-08 decision`, a body naming the predicted and observed red/green split, `Refs #355`, and the trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  </action>
  <verify>
    <automated>cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::the_planner_recommends_reaches_jev_unchanged_by_decision)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_capitalised_recommended_parenthetical_is_stripped)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_lowercase_recommended_parenthetical_is_stripped)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_recommended_parenthetical_with_more_words_is_stripped)'</automated>
    Red-direction check (expected to exit non-zero at this task, output saved for the SUMMARY): cargo nextest run -p devflow-core --lib --no-tests=fail --no-fail-fast -E 'test(/^auto_answer::tests::jev_only_stripper::/)'
  </verify>
  <done>The test commit exists on feature/phase-54.6 with only auto_answer.rs changed; the module run at that commit reports 18 tests run with 14 failed (tests 1-13 and 18, each failing on the "did not reach Jev unchanged" or "was not sendable" message, not on a compile error or panic elsewhere) and 4 passed, or the SUMMARY records the observed split and why it differs; the 4 green tests pass by exact name.</done>
</task>

<task type="auto" tdd="true">
  <name>Task 2: Narrow the Jev-only stripper to the recommended parenthetical and update the superseded tests</name>
  <files>crates/devflow-core/src/auto_answer.rs, crates/devflow-core/src/corpus.rs, crates/devflow-cli/tests/auto_answer_e2e.rs, crates/devflow-cli/tests/auto_answer_score_e2e.rs</files>
  <behavior>
    - All 18 jev_only_stripper tests pass.
    - "The recommended Rust layout" and "Keep it (not recommended for CI)" still reach Jev unchanged (neutral_text_reaches_jev_unchanged, unedited).
    - A question that is only a recommended parenthetical ("(Recommended)"; under paren-only "(Recommended) b" keeps "b") strips to empty and escalates not_sendable on the live path, and the batch scorer skips it without counting it as sent (D-02, unchanged).
    - strip_recommended_marker keeps its current results for every label in a_recommended_marker_in_a_label_is_stripped and the_public_marker_stripper_leaves_an_emphasised_marker_unchanged (D-01a).
  </behavior>
  <action>
Attribution first (global rule: no fix before the bug is attributed in its issue). Write an `## Attribution` comment for the G1b over-stripping to a scratch file outside the repo and post it with `gh issue comment 355 --repo denniyahh/devflow --body-file <file>`, then delete the file. Content, each item checked before posting and "unknown" where the evidence does not settle it: Introduced: abcabb4 (2026-12-07, "fix(54.6): widen the Jev-only recommendation stripper to D-01 forms"): labelled_marker accepted one free word before a colon, possessive_marker took any noun use of "our recommendation", pronoun_marker walked back over modals and adverbs inside a question; the bare "Should we recommend nextest?" cut predates abcabb4 (find the commit that added pronoun_marker with `git log -S 'fn pronoun_marker' --oneline -- crates/devflow-core/src/auto_answer.rs`). Who: the Co-Authored-By trailer of each commit (abcabb4: Claude Opus 5.5, quick task 261207-pj1). Why it got through: neutral_text_reaches_jev_unchanged had two inputs that reach none of the new branches, and the pj1 plan gated only the stripping direction (54.6-VERIFICATION.md WR-02 row). Resolution: the operator decision of 2026-12-08 narrows the stripper to the recommended parenthetical.

Stripper change in crates/devflow-core/src/auto_answer.rs, per D-01 rules 1 and 2 as amended 2026-12-08 (operator decision paren-only): replace `recommendation_start` with a function returning the byte range of the first `(` on the line whose following text satisfies the existing `starts_with_recommended`, through its first `)` (or to the end of the line when unclosed); `None` when no such `(` exists. `strip_recommendation` removes every such range from a marked line, collapses the doubled space left where a space stood on both sides, trims the line's ends, and drops it when no letter or digit is left (rule 3). markup_start and MARKUP_CHARS become unused and are deleted. Iterate `line.char_indices()` on the line itself (no lowercasing is needed: `starts_with_recommended` ignores ASCII case, and `(` is one byte so `index + 1` is a char boundary). Do not edit `starts_with_recommended`, `strip_recommended_marker` or `trailing_recommended_dash`: their bytes must stay identical to BASE (D-01a). Keep `strip_recommendation` and `has_content` (D-01 rule 3 is unchanged). Delete every item that becomes unused: labelled_marker, pronoun_marker, possessive_marker, heading_marker, group_opens_with_marker, marker_dash, is_dash, word_starts_at, skip_emphasis_and_spaces, previous_word_end, word_ending, is_modifier, MODALS, PLAIN_ADVERBS, PRONOUN_SUFFIXES, MAX_MODIFIERS; let `cargo clippy -D warnings` (dead_code) confirm nothing orphaned remains and nothing still used was removed. Rewrite the doc comment of `recommendation_start` to name the one marker (a "(" whose text starts with the word "recommended", any ASCII case, after optional whitespace, via `starts_with_recommended`, the same group test the public stripper uses), the markup it carries back over, and "D-01 rule 1, operator decision 2026-12-08: no other form is a marker". Leave `id_carries_recommendation` unchanged.

Superseded tests in auto_answer.rs (edit inputs, keep each test's intent, do not touch the jev_only_stripper module or neutral_text_reaches_jev_unchanged):
- Replace the RECOMMENDATION_CASES rows with parenthetical rows only, kept text per paren-only: ("(Recommended) Use SQLite", "Use SQLite"), ("(Recommended: b) Which layout?", "Which layout?"), ("Which layout? (Recommended)", "Which layout?"), ("Which layout? (recommended)", "Which layout?"), ("Which layout? (Recommended by researcher)", "Which layout?"), ("- (Recommended) b", "- b"), ("1) (recommended) b", "1) b"), ("> ( Recommended ) b", "> b"), plus rows that empty: ("(Recommended)", ""), ("(Recommended: b)", ""). Rewrite its doc comment: parenthetical inputs that D-01 rule 1 as amended 2026-12-08 still cuts, each with what it keeps; markup before the "(" goes with it; the removed forms reach Jev unchanged and are pinned in `tests::jev_only_stripper`.
- a_neutral_question_is_sendable: "Which layout? Recommended: b" becomes "Which layout? (Recommended: b)" (expected request question stays "Which layout?").
- a_recommendation_line_in_the_context_never_reaches_jev: context lines "Recommended: b" and "  I recommend the nested layout." become "(Recommended: b)" and "  (Recommended by the researcher: the nested layout.)" (paren-only: a line must hold only the parenthetical to be dropped); the two `contains` assertions check those two new literals; the expected context stays "planning\nkeep the old path".
- a_recommended_marker_in_the_question_never_reaches_jev: context "planning [recommended]" becomes "planning (recommended)".
- a_recommended_marker_in_a_label_is_stripped: keep every `strip_recommended_marker` assertion unchanged; run the jev_request criterion assertion only for the four labels whose marker is a parenthetical (Use X, Use W, Use V, Use U).
- the_public_marker_stripper_leaves_an_emphasised_marker_unchanged: keep the `strip_recommended_marker` assertion; remove the Jev request assertions (an emphasised group no longer starts with "recommended" under the 2026-12-08 decision).
- stripping_keeps_non_ascii_text_before_the_marker: labels become "Größe (Recommended: b)" and "Größe(Recommended)" (both expected "Größe"); the two upper/lower-case assertions become `strip_recommendation("(RECOMMENDED) b") == ""` and `strip_recommendation("(recommended) b") == ""`.
- a_description_or_context_left_empty_is_omitted: context "Recommended: b" becomes "(Recommended: b)".
- corpus.rs a_mined_label_reaches_jev_without_the_text_after_its_marker: under paren-only the text after the parenthetical is kept; update its expectation (and name/comment if they state cut-to-end), citing the operator decision 2026-12-08.
In crates/devflow-core/src/corpus.rs a_precedent_with_a_marker_in_its_question_is_sent_stripped: "Which layout? Recommended: b" becomes "Which layout? (Recommended: b)". In crates/devflow-cli/tests/auto_answer_e2e.rs (~:589) and crates/devflow-cli/tests/auto_answer_score_e2e.rs (~:186): the question "Recommended: b" becomes "(Recommended)" (paren-only keeps "b" of "(Recommended) b"). Update any comment next to those inputs that names the old form.

After the change run `rg -n -i '2026-12-07|pronoun|possessive|labelled|heading_marker' crates/devflow-core/src/auto_answer.rs` and fix any doc comment that still describes a removed form (the read is for you; the gates below decide). Run cargo fmt, then the verify chain, then commit the four files: subject `fix(54.6): strip only a recommended parenthetical before Jev`, body naming the 2026-12-08 decision, the G1b regression it closes, that strip_recommended_marker and the id rule are unchanged, and `Refs #355`, trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Gate the commit on the verify chain's exit code (`<chain> && git commit ...`).
  </action>
  <verify>
    <automated>cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_which_approach_you_recommend_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_what_you_would_recommend_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_for_the_recommended_setup_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_for_a_recommended_way_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_for_a_recommendation_service_backend_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_about_our_recommendation_service_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_whether_we_should_recommend_nextest_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_whether_we_also_recommend_a_guide_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_whether_we_only_recommend_b_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_which_crate_i_would_recommend_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::asking_whether_we_recommend_nextest_reaches_jev_unchanged)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::i_would_recommend_b_reaches_jev_unchanged_by_decision)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_recommended_label_reaches_jev_unchanged_by_decision)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::the_planner_recommends_reaches_jev_unchanged_by_decision)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_capitalised_recommended_parenthetical_is_stripped)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_lowercase_recommended_parenthetical_is_stripped)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::a_recommended_parenthetical_with_more_words_is_stripped)' && cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=auto_answer::tests::jev_only_stripper::only_the_recommended_parenthetical_is_cut_from_its_line)' && cargo nextest run -p devflow-core --lib --no-tests=fail && cargo nextest run -p devflow --no-tests=fail --test auto_answer_e2e --test auto_answer_score_e2e && cargo clippy -p devflow-core --all-targets -- -D warnings && cargo fmt --all -- --check</automated>
  </verify>
  <done>Each of the 18 exact-name jev_only_stripper runs passes; the full devflow-core lib run and both CLI e2e targets pass; clippy -D warnings and fmt --check exit 0; `git diff $BASE -- crates/devflow-core/src/auto_answer.rs` shows no hunk inside strip_recommended_marker, starts_with_recommended, trailing_recommended_dash or id_carries_recommendation; the #355 attribution comment is posted (URL recorded in the SUMMARY) before the fix commit; the fix commit lands after the test commit.</done>
</task>

<task type="auto">
  <name>Task 3: Amend D-01 rules 1 and 2 in 54.6-CONTEXT.md and run the full check</name>
  <files>.planning/phases/54.6-auto-answer-correctness-and-close-out-tooling/54.6-CONTEXT.md</files>
  <action>
Operator-directed amendment, made with Edit (scoped), not a rewrite. In D-01 replace the text of rule 1 with: "(Amended 2026-12-08, operator decision; supersedes the 2026-12-07 widening, abcabb4.) The Jev-only stripper (`strip_recommendation`) recognises one marker, anywhere on a line: a parenthetical that starts with the word "recommended", in any case, parentheses included: `(Recommended)`, `(recommended)`, `(Recommended by researcher)`. Only the parenthetical is removed. Every other form reaches Jev unchanged by decision, including `Recommended: b`, `I'd recommend b`, `I/We recommend …`, `My recommendation is b`, bracket, dash and heading forms, and `The planner recommends B.`; ordinary questions that use the word ("Which approach do you recommend: SQLite or Postgres?") are never cut. The adjective in prose is not a marker: "The recommended Rust layout" and "Keep it (not recommended for CI)" pass through unchanged. An **option id** is a slug, so it keeps the blunter rule: an id that contains "recommend" in any case is treated as carrying a recommendation (`recommended-a`, `Recommended: b`). Rule 3 is unchanged." Replace rule 2 with: "(Amended 2026-12-08, operator decision paren-only.) Only the parenthetical goes, not the rest of its line: `Option a (Recommended) is flat` reaches Jev as `Option a is flat`. Where a space stood on both sides, the doubled space collapses to one, and the line is trimmed at both ends. An unclosed `(recommended…` is cut to the end of its line." Keep the existing Markdown list numbering and indentation of the surrounding rules. Leave D-01 rule 3 and D-01a as they are.

In D-03 append one dated sentence: "(2026-12-08: under amended D-01 rule 1, `**Recommended**: b`, `Recommended: 2. Use SQLite.` and `I recommend option a (e.g. flat). Which layout?` are no longer markers; the table cases use parenthetical inputs, and the 11 G1b questions of 54.6-VERIFICATION.md plus `I'd recommend b`, `Recommended: b` and `The planner recommends B.` are controls that must reach Jev unchanged.)"

Check every path, symbol and quoted string in the amended text against the code from Task 2 before committing. Run `scripts/check.sh all` (allow at least 10 minutes; save output to a scratch file). Gate the commit on it: `scripts/check.sh all && git commit` of the CONTEXT file only, subject `docs(54.6): amend D-01 rules 1-2 to the 2026-12-08 stripper decision`, trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Delete the scratch files from Tasks 1-3 and say so in the SUMMARY.
  </action>
  <verify>
    <automated>scripts/check.sh all</automated>
  </verify>
  <done>54.6-CONTEXT.md D-01 rule 1 carries the 2026-12-08 text and D-03 the dated note; `scripts/check.sh all` exits 0 at the docs commit; three commits in order test(54.6), fix(54.6), docs(54.6) on feature/phase-54.6; scratch files removed.</done>
</task>

</tasks>

<threat_model>
## Trust Boundaries

| Boundary | Description |
|----------|-------------|
| agent question -> Jev request | Question, context, option and precedent text written by a planning agent is serialised into the request Jev scores; Jev's answer can be applied without the operator |

## STRIDE Threat Register

| Threat ID | Category | Component | Severity | Disposition | Mitigation Plan |
|-----------|----------|-----------|----------|-------------|-----------------|
| T-rpd-01 | Tampering | strip_recommendation / recommendation_start | high | mitigate | The narrowed stripper cuts only at a recommended parenthetical, so a neutral question is never cut to a sendable fragment that Jev scores and may answer; 11 one-scenario tests pin the G1b questions, red before the fix |
| T-rpd-02 | Tampering | non-parenthetical recommendations in question/label text | medium | accept | Operator decision 2026-12-08: "Recommended: b", "I'd recommend b" and similar reach Jev unchanged; pinned by the three by-decision tests so the acceptance is explicit, not accidental |
| T-rpd-03 | Tampering | option ids carrying "recommend" | medium | mitigate | id_carries_recommendation unchanged; such a question stays not_sendable (a_question_without_sendable_text_escalates_as_not_sendable keeps the recommended-a case) |
| T-rpd-SC | Tampering | npm/pip/cargo installs | high | accept | No package is added or upgraded by this plan |
</threat_model>

<verification>
- Task 1 red run saved and summarised: 18 run, 14 failed (tests 1-13 and 18), 4 passed, or the observed split recorded with its reason.
- Task 2 chain green: the 18 jev_only_stripper tests by exact name, the full devflow-core lib, CLI auto_answer_e2e and auto_answer_score_e2e, clippy -D warnings, fmt --check.
- strip_recommended_marker, starts_with_recommended, trailing_recommended_dash and id_carries_recommendation unchanged against BASE.
- `scripts/check.sh all` exits 0 at the final commit.
</verification>

<success_criteria>
- Every one of the 11 G1b questions, and "I'd recommend b", "Recommended: b" and "The planner recommends B.", reaches Jev unchanged and sendable.
- "(Recommended)", "(recommended)" and "(Recommended by researcher)" never reach Jev.
- The test commit precedes the fix commit and its recorded red output shows the 14 predicted failures.
- D-01 rules 1 and 2 in 54.6-CONTEXT.md state the 2026-12-08 decisions with their date.
- "Option a (Recommended) is flat" reaches Jev as "Option a is flat" (operator decision 2026-12-08, paren-only).
</success_criteria>

<output>
Create `.planning/quick/261207-rpd-jev-only-stripper-strip-only-recommended/261207-rpd-SUMMARY.md` when done, including the Task 1 red/green record, the #355 attribution comment URL, and the three commit ids.
</output>
