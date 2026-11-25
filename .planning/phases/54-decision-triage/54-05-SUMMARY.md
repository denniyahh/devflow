---
phase: 54-decision-triage
plan: 05
subsystem: history
tags: [ledger, triage, events, history, cli]
status: complete

requires:
  - phase: 54-02
    provides: question_asked `triage` object (TriageOutcome::event_fields), new event kinds TRIAGE_FALLBACK, QUESTION_OVERRIDDEN, OVERRIDES_DELIVERED, RUN_DISCARDED
  - phase: 54-03
    provides: ANSWERING_POLICY_TRIAGE and the `triage:jev` answerer
provides:
  - devflow_core::history::{Ledger, LedgerEntry, LedgerOverride, LedgerFallback, ledger, render_ledger}
  - devflow ledger <phase> [PROJECT] [--json] (Command::Ledger, commands::ledger_report)
  - devflow history rows for question_overridden, overrides_delivered, triage_fallback, run_discarded and a question's triage scores
affects: [54-06, 54-07, 54-08]

actuals:
  tokens: 9900
  tasks: 3
  commits: 6
plan_head_before: d6840d59a7b8a17da8ece7b23306fc7dc0b63e62
plan_head_after: 9624f0290e023a8464e3685aa2f802e1a95fadc5

tech-stack:
  added: []
  patterns:
    - "history.rs's event read is now one helper, phase_events, shared by attempt_timeline and ledger"
    - "ledger entries keep every optional field as Option with skip_serializing_if, so an unrecorded value is an absent JSON key"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/history.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/main.rs
    - OPERATIONS.md
    - crates/devflow-cli/tests/snapshots/devflow-help.txt

key-decisions:
  - "A question is decided only when its last question_asked carries triage.outcome decided; escalated reason is triage.reason, else triage.outcome, else not_triaged"
  - "The last question_asked of an id replaces the entry's fields (triage, gate id, text) in the first ask's position, keeping the first ask's asked_at"
  - "A question_answered with no answer field still sets answer (to null), so an answered question never reads as unanswered"
  - "LedgerFallback is an added pub struct for the triage_fallback reason and detail; LedgerOverride carries override_id for 54-08's delivery records"

patterns-established:
  - "Ledger text uses the history renderers (options_line, answer_text, render_gate_context), so question and answer text is terminal-safe the same way"

requirements-completed: [TRIAGE-02, TRIAGE-03]

coverage:
  - id: D1
    description: "devflow ledger <phase> lists decided and escalated questions in two sections, text and --json"
    requirement: TRIAGE-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::ledger_prints_decided_and_escalated_sections"
        status: pass
    human_judgment: false
  - id: D2
    description: "An unanswered escalated entry has no answer key; it gains one after question_answered; a decided entry has one"
    requirement: TRIAGE-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/history.rs#history::tests::an_escalated_entry_has_no_answer_field"
        status: pass
    human_judgment: false
  - id: D3
    description: "Edge cases: empty phase, same-second order, override order and last-wins, not_triaged, a later ask superseding a decided one"
    requirement: TRIAGE-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/history.rs#history::tests::{an_empty_phase_lists_two_empty_sections, entries_keep_log_order_within_one_second, overrides_are_listed_in_order_and_the_last_wins, a_question_without_a_triage_object_is_escalated_as_not_triaged, a_later_question_asked_supersedes_a_decided_one}"
        status: pass
    human_judgment: false
  - id: D4
    description: "devflow history shows the new event kinds and a triage-decided question's scores, none as ignored"
    requirement: TRIAGE-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/history.rs#history::tests::{history_shows_an_override_a_fallback_and_a_discard, a_triage_decided_question_shows_its_scores}"
        status: pass
    human_judgment: false
  - id: D5
    description: "OPERATIONS.md documents devflow ledger; help snapshot gains only the ledger line; devflow-core change is additive"
    requirement: TRIAGE-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/tests/help_snapshot.rs#help_output_matches_committed_snapshot; doc_check::source_devflow_env_vars_and_subcommands_are_documented; doc_check::doc_referenced_identifiers_exist_in_source"
        status: pass
      - kind: command
        ref: "cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor"
        status: pass
    human_judgment: false

duration: 12min
completed: 2026-11-25
---

# Phase 54 Plan 05: Decision Ledger Summary

`devflow ledger <phase>` folds `.devflow/events.jsonl` into Decided and Escalated sections, with a JSON form in which an unanswered escalated question has no `answer` key; `devflow history` now renders overrides, override delivery, triage fallbacks, run discards and triage scores.

## Performance

- **Duration:** 12 min
- **Started:** 2026-11-25T03:02:37Z
- **Completed:** 2026-11-25T03:14:59Z
- **Tasks:** 3
- **Files modified:** 5

## Accomplishments

- `history::ledger` reads only the event log (through the shared `phase_events` helper, `(ts, line index)` order), keys entries by `question_id`, applies the first answer or close, appends overrides in log order and attaches a triage fallback. `effective_answer` is the last override's answer, else the answer.
- `render_ledger` prints `decision ledger for phase N`, `Decided (N)` and `Escalated (N)`, each with `none` when empty. An entry shows id, stage, kind, gate, question, options, reason, the triage line (scores and thresholds, model), fallback, answer (or `no answer yet — answer it with devflow gate answer`, or `none, closed (<reason>)`), overrides and the effective answer.
- `Command::Ledger { phase, project, --json }` dispatches to `commands::ledger_report`, which prints the text or pretty JSON.
- `question_rows` renders `override <id>: <answer> (was <was>) by <who>`, `overrides delivered to the launch: <n>`, `triage fell back for <id>: <reason>`, `run discarded: started at <started_at>`, and a `triage:` row under a question that has a triage object.

## Task Commits

1. **Task 1 (tracer): `devflow ledger` lists decided and escalated questions**: `228370f` (RED), `bb14018` (GREEN)
2. **Task 2: absent-answer control and edge cases**: `28dde15` (RED), `e501586` (GREEN)
3. **Task 3: history rows, docs, help snapshot**: `281ee39` (RED), `9624f02` (GREEN)

## Verification Evidence

- **Task 1 RED:** `ledger_prints_decided_and_escalated_sections` failed on its assertion `no \`Escalated (1)\` section in ` (empty output) against compiling stubs, exit 100. GREEN: 1 passed. Tracer gate re-run after clippy fixes: 1 passed.
- **Task 2 RED:** only `a_later_question_asked_supersedes_a_decided_one` failed, on `assert!(ledger.decided.is_empty())` with `["q-1"]` (the first-ask-wins fold of Task 1). The other five passed at RED because Task 1's fold already did what they check: `an_escalated_entry_has_no_answer_field`, `an_empty_phase_lists_two_empty_sections`, `entries_keep_log_order_within_one_second`, `overrides_are_listed_in_order_and_the_last_wins`, `a_question_without_a_triage_object_is_escalated_as_not_triaged`. The absent-answer test carries its control in the same test: `is_some()` on the decided entry, and `answer` present once `question_answered` is appended. The same-second test uses ids in reverse alphabetical order, so an id sort would fail it. GREEN: all six passed, one per command as the plan's gate runs them.
- **Task 3 RED:** both history tests failed on assertions (no override row; no triage row). GREEN: the full six-command verify chain passed: 2 history tests, `help_output_matches_committed_snapshot`, both `doc_check` tests, and semver-checks `Checked 202 checks: 202 pass, 58 skip`, `no semver update required`.
- **doc_check negative control:** with the OPERATIONS.md row removed, `doc_check::source_devflow_env_vars_and_subcommands_are_documented` failed (exit 100) with `CLI subcommand \`devflow ledger\` is missing from scoped operator docs`. Row restored afterwards.
- **Help snapshot:** regenerated with `cargo run -q -p devflow -- --help`. The diff adds only the `ledger` line.
- **D-14 single source:** in `ledger` through `render_ledger`, the only file access is `phase_events`, which reads `events::events_path(project_root)`.
- **Plan verification:** `cargo nextest run -p devflow-core --lib` 1013 passed; `cargo nextest run -p devflow --bin devflow` 588 passed, 3 skipped; `cargo nextest run -p devflow --test help_snapshot` 3 passed, 1 skipped. `cargo clippy -p devflow-core -p devflow --all-targets -- -D warnings` and `cargo fmt --all --check` exit 0.

## TDD Gate Compliance

Every task has a `test(54-05)` RED commit followed by a `feat(54-05)` GREEN commit. The RED evidence is the nextest console output above, not a classifier record. No supported reporter format is set up for cargo/nextest here, as in 54-01 to 54-04.

## Decisions Made

- Decided means the last ask's `triage.outcome` is `decided`. An escalated entry's reason is `triage.reason`, else `triage.outcome`, else `not_triaged`.
- A later `question_asked` for the same id replaces the entry in the first ask's place, keeping the first `asked_at` (Task 2's rule for 54-06's `ledger_unwritable` escalation).
- `LedgerEntry` keeps `stage`, `kind`, `question`, `options` and `recommended` optional too. A field the log lacks is absent from the JSON, not an empty string. The text shows it as `<missing field>`, as history does.
- `LedgerFallback` (reason, detail) is a pub struct the plan did not name. `LedgerOverride` carries `override_id`, which 54-08 needs to match `overrides_delivered`.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] Plan-level `<verification>` ran under nextest, not `cargo test`**
- **Found during:** final verification
- **Issue:** the Bash guard hook refused `( cargo test -p devflow-core --lib && cargo test -p devflow --bin devflow && cargo test -p devflow --test help_snapshot ) > … 2>&1`. Its message: "Blocked by bash-command-guard: `cargo test` with a name filter ()) exits 0 when the filter matches nothing, so it cannot gate anything. Use nextest, one test per command". It read the subshell's closing `)` as a name filter, which is a false positive.
- **Fix:** ran the same three targets with `cargo nextest run … --no-tests=fail`, one command each.
- **Files modified:** none
- **Commit:** none

**Total deviations:** 1 (a verification command form, no code change). **Impact:** none on the delivered code.

## Issues Encountered

None.

## Threat Flags

None. T-54-11 holds: ledger text goes through `render_gate_context`, the path history already uses (`safe_text`, `options_line`, `answer_text`), and the JSON form is escaped by serde.

## Next Phase Readiness

Ready for 54-06. It can rely on a re-ask with `fallback`/`ledger_unwritable` reading as escalated. 54-07 adds `ledger override` on this fold, and 54-08 reads `LedgerEntry::overrides` and `override_id`.

## Self-Check: PASSED

All six task commits are ancestors of HEAD; all five modified files exist.
