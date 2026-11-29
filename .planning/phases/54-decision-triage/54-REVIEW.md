---
phase: 54-decision-triage
reviewed: 2026-11-27T13:36:20Z
depth: deep
files_reviewed: 5
files_reviewed_list:
  - OPERATIONS.md
  - crates/devflow-cli/src/ask_server.rs
  - crates/devflow-cli/tests/triage_e2e.rs
  - crates/devflow-core/src/corpus.rs
  - crates/devflow-core/src/triage.rs
findings:
  critical: 0
  warning: 3
  info: 1
  total: 4
  necessity: 0
status: issues_found
---

# Phase 54: Code Review Report (WR-03/04/05 fix re-review)

**Reviewed:** 2026-11-27T13:36:20Z
**Depth:** deep
**Files Reviewed:** 5
**Status:** issues_found

## Summary

This incremental re-review covers the diff `ebdcc02..HEAD` over the 5 listed files, plus the code it calls or feeds: `ask_server.rs`'s `triage`/`record_decision`/`emit_question_asked`, `history.rs`'s `ledger`/`apply_event`/`phase_events`, `corpus.rs`'s `read_events`/`event_label`/`precedents_for`, and `question.rs`'s option and id rules. I checked it by inspection, with one exception. I compiled a copy of `triage.rs:328-422` (`strip_recommendation` and its helpers) with `rustc` and ran it on sample inputs. A positive control (`"Recommended: b"` gives `""`) confirmed the copy works. I did not run the crate's own test suite.

Prior findings this fix set targeted:

- **WR-03: resolved.** `pre_decide` now takes the spec and returns `SingleOption` when `spec.options.len() == 1` (`triage.rs:606-608`). Validation requires at least one option (`question.rs:51, 209`), so `== 1` covers the only degenerate case. The CLI caller is updated (`ask_server.rs:1353`). Both new tests have a built-in negative control. The unit test asserts that the same scores alone would give `Decided` (`triage.rs:794-805`). The e2e test runs with `TriageToml::at(0.5)` and a fake reply of `accept = 0.5`, `a = 1.0`, which would decide without the new check, and asserts that Jev got 0 requests (`triage_e2e.rs:386-416`). No crate code matches on reason strings: `history.rs` passes `reason` through, so `single_option` reaches the ledger unchanged. `pre_decide` changed signature, but that is not a semver concern, because `triage.rs` does not exist on `origin/develop`.
- **WR-04: resolved for the cited case, with a residual gap (see WR-01, WR-02 below).** `jev_request` now runs `question` and `context` through `strip_recommendation` (`triage.rs:269-275`). That drops a line that starts with `Recommended:` or `I recommend` and strips `(recommended…)`, `[recommended…]` and trailing `— recommended` markers. The context and question tests cover those shapes. Other common shapes still go through.
- **WR-05: resolved.** `mine_events` keeps the first `question_answered` or `question_closed` for each `question_id` (`corpus.rs:224-226`) and uses it as the answer only when it is an answer (`corpus.rs:236-238`). That matches `history.rs::apply_event` (`history.rs:452-460`). Both read in the same `(ts, line index)` order (`corpus.rs:159`, `history.rs:97`), and question ids are fresh server-side ids (`question.rs:135, 355`), so keying across phases does not collide. Both new tests would fail on the old `insert` code. One gap remains next to this fix: the ledger collapses a re-asked question into one entry, but the corpus does not (WR-03 below).

## Structural Findings (fallow)

No structural pre-pass was provided.

## Narrative Findings (AI reviewer)

## Warnings

### WR-01: An inline, bulleted, bold or quoted recommendation still reaches Jev

**File:** `crates/devflow-core/src/triage.rs:330-363`
**Issue:** `is_recommendation_line` matches only when the prefix starts the trimmed line, and `strip_recommended_marker` matches only bracketed groups and a dash that follows whitespace. I ran the compiled copy of these functions on these inputs, and each one came back unchanged, so it is sent to Jev:
- `"Which layout? Recommended: b"` (mid-line)
- `"- Recommended: b"` (a markdown bullet; the dash is at index 0, so `trailing_recommended_dash`'s after-whitespace test fails)
- `"**Recommended:** b"` (bold)
- `"> Recommended: b"` (a quote)
- `"* I recommend b"`
- `"We recommend b."`
- `"Recommendation: b"`

Agents commonly format context this way, so D-10 ("Jev never sees the agent's `recommended` option") still fails in ordinary use. That biases Jev toward the agent's pick and weakens the recommendation-baseline comparison D-10 exists for. This is a Warning, not a Blocker, because the structured `recommended` field, which is the main channel, is never sent.
**Fix:** Normalise each line before testing the prefix: strip leading list, quote and emphasis markers (`-`, `*`, `+`, `>`, `#`, digits followed by `.`/`)`, `**`, `__`). Also treat a `Recommended:`, `Recommendation:` or `(I|we) recommend` match anywhere in a line as the start of a recommendation clause, and drop from there to the end of the sentence or line. Add one test per shape listed above, each asserting that the marker is absent from `serde_json::to_string(&jev_request(..))`.

### WR-02: A precedent's question text is sent without stripping the recommendation

**File:** `crates/devflow-core/src/triage.rs:316-326` (`precedent_state`); source at `crates/devflow-core/src/corpus.rs:300` and `:738`
**Issue:** `precedent_state` strips markers from precedent options (`options_state`) but sends `precedent.question` verbatim. That text is the raw `question` of a past `question_asked` event or discussion-log block. If an earlier agent wrote "(Recommended: b)" or a `Recommended:` line into it, Jev gets that recommendation together with the operator's answer. It can then learn that the operator follows recommendations and apply that to the current question, which D-10 is meant to prevent. The WR-04 fix added `strip_recommendation` but did not apply it here, so the stripping is asymmetric: options are stripped, the question is not.
**Fix:** In `precedent_state`, use `"question": strip_recommendation(&precedent.question)`. Add a test that builds a `Precedent` whose question holds a marker and asserts that the marker is absent from the serialized request.

### WR-03: The corpus yields two entries for a question re-asked after `ledger_unwritable`

**File:** `crates/devflow-core/src/corpus.rs:223, 234-264`; producer at `crates/devflow-cli/src/ask_server.rs:783-796` with `:1312-1318` and `:1253`
**Issue:** `record_decision` first appends a `question_asked` with no gate. If the following `question_answered` append fails, `triage` falls back to `LedgerUnwritable` and the gate opens, which emits a second `question_asked` with the same `question_id`. `history::ledger` handles this on purpose: "A later ask of the same question … replaces it in the first one's place" (`history.rs:375-381`). `mine_events` instead pushes every `question_asked` into `asked` (`corpus.rs:223`) and pairs each one with the same resolution. One operator answer therefore becomes two `CorpusEntry` values with the same id `events:{qid}`. The duplicate is a duplicated precedent in `precedents_for`, and it adds 2 to `n` and to the hits in the threshold and agreement calculation (`MIN_ANSWERED`, `MIN_AGREEMENT_PERCENT`, `corpus.rs:870-874`). The corpus still disagrees with the ledger, which is what WR-05 set out to fix.
**Fix:** Collapse asks by `question_id` as the ledger does. Keep a `HashMap<&str, &Value>` of the last `question_asked` per id, in first-seen order (for example, a `Vec` of ids plus the map). Add a test with two `question_asked` lines for `q1`, the first carrying a `decided` triage object and no `gate_id`, then one operator `question_answered`, and assert `report.entries.len() == 1`.

## Info

### IN-01: A benign "I recommend …" line is dropped, and a question can be sent empty

**File:** `crates/devflow-core/src/triage.rs:330-340, 347-363`
**Issue:** Any line that starts with `I recommend` is removed whole, even when it does not name an option. For example, `"I recommend reading the RFC before choosing."` gives `""` in the compiled copy. If the question itself is such a line, for example `"I recommend b; which do you pick?"`, `jev_request` sends `"question": ""` and Jev scores a question with no text.
**Fix:** If `strip_recommendation(&spec.question)` is empty, escalate before scoring. Or strip only the recommendation clause and keep the rest of the sentence, which also helps WR-01.

---

_Reviewed: 2026-11-27T13:36:20Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
