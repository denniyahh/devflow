---
phase: 54-decision-triage
plan: 07
subsystem: cli
tags: [ledger, override, discard, events, clap]
status: complete

requires:
  - phase: 54-02
    provides: events::try_emit, QUESTION_OVERRIDDEN / RUN_DISCARDED constants
  - phase: 54-03
    provides: answerer / answerer_from resolver
  - phase: 54-05
    provides: devflow ledger, history::ledger and LedgerEntry
provides:
  - "devflow ledger override <phase> --question-id <id> (--option | --text) [--project]"
  - "commands::ledger_override_report (operator-only, try_emit, override_id)"
  - "run_discarded written ahead of any removal by devflow discard"
affects: [54-04, 54-08]

actuals:
  tokens: 12300
  tasks: 3
  commits: 4
plan_head_before: 9de8a502f2191def0c7988c6e3a1660d9ec59665
plan_head_after: d48e5e30845ce17e54607eb95634cedeaaee4525

tech-stack:
  added: []
  patterns:
    - "Recorder seam: ledger_override_report_by takes the append as a closure, so a test can break the log between the ledger read and the append and still go through events::try_emit"
    - "Write-ahead event before a destructive step (run_discarded before remove_discarded)"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/tests/discard_debris_e2e.rs
    - OPERATIONS.md

key-decisions:
  - "Command::Ledger uses args_conflicts_with_subcommands + subcommand_negates_reqs with a required Option<PhaseId>, so `devflow ledger 54` and `devflow ledger override 54 ...` both parse and a bare `devflow ledger` is a clap error naming <PHASE>; top-level help is unchanged, so the help snapshot needed no edit"
  - "Any DEVFLOW_ANSWERED_BY value refuses an override: the resolver refuses triage: and malformed markers, and ledger override refuses agent: itself"
  - "A discarded run is matched by run_started_at == a run_discarded started_at of the phase; an entry with no run_started_at is never treated as discarded"

duration: ~70min
completed: 2026-11-25
---

# Phase 54 Plan 07: Ledger Override and Discard Record Summary

`devflow ledger override` replaces one answered question's answer with a single `question_overridden` event (operator-only, through `try_emit`), refuses every other state with nothing written, and `devflow discard` now writes `run_discarded` ahead of removal and keeps the event log, so a discarded run's ledger stays and its overrides are refused.

## Performance

- Tasks: 3 of 3
- Files modified: 4 (831 insertions, 5 deletions)

## Accomplishments

- Criterion 3 / D-15: an override is listed beside the original answer with the effective answer; an append failure exits non-zero with "the override was not recorded ... nothing was acknowledged".
- D-18 refusals in order: any `DEVFLOW_ANSWERED_BY` marker, unknown id (names `devflow ledger <phase>`), discarded run (names `devflow discard`), open question (names `devflow gate answer <phase> --gate-id <id>`), closed without an answer (with the reason), unoffered option (lists the offered ids), empty text, equal to the effective answer.
- The reply says whether the next launch of this run carries the override (entry `run_started_at` equals the saved state's `started_at`) or that no launch of that run remains.
- D-16: discard appends `run_discarded` before removing anything; a failed append removes nothing; a removal failure after the record says the discard is recorded and can be rerun.

## Task Commits

1. Task 1 RED: `f9ad73a` test(54-07): add failing override-beside-the-original tests
2. Task 1 GREEN: `531c74b` feat(54-07): override one ledger decision from the shell
3. Task 2: `c0edfc6` feat(54-07): refuse every override the verb does not serve
4. Task 3: `d48e5e3` feat(54-07): keep the ledger through discard; refuse discarded overrides

## Verification

- Every `<automated>` gate of the plan ran as one named test per command with `--no-tests=fail`: Task 1 four tests, Task 2 eight, Task 3 three e2e plus both doc_check tests, each `1 passed`.
- RED: the two Task 1 commands tests failed against the stub ("ledger override is not built").
- Negative controls (mutation, then restored): with the open/closed/unoffered/empty/equal checks removed, those 5 Task 2 tests failed (the override was accepted); with the write-ahead record and the discarded-run refusal removed, all 3 Task 3 e2e tests failed.
- `cargo test -p devflow --bin devflow`: 599 passed, 3 ignored. `--test discard_debris_e2e`: 6 passed (1 ignored helper, pre-existing). `--test run_liveness_e2e`: 28 passed. `--test help_snapshot`: passed with no snapshot change. `cargo clippy -p devflow --all-targets -- -D warnings`: clean.

## Deviations from Plan

**1. [Rule 3 - Blocking] Recorder seam for the unwritable-log test**
- **Found during:** Task 1
- **Issue:** The plan's test replaces `.devflow/events.jsonl` with a directory "after the fixture is read", but `ledger_override_report` reads the ledger itself, so a directory there before the call makes the ledger empty and the call is refused as an unknown id, not as an unrecorded override.
- **Fix:** `ledger_override_report_by` takes the append as a closure; the test's closure turns the log into a directory and then calls the real `record_override` (`events::try_emit`), so the failure is the genuine append error. Production passes `record_override` directly.
- **Files modified:** crates/devflow-cli/src/commands.rs
- **Commit:** 531c74b

**2. Test fixture ids:** the tests reuse 54-05's `write_triaged_and_escalated_questions` fixture (`q-decided` answered `keep`, `q-escalated` open with gate `g-2`, options `keep`/`drop`) instead of the plan's illustrative `q1`/`a`/`b`; the parse test uses `q1`/`b` as written.

## Issues Encountered

None.

## Next Phase Readiness

54-08 can read `question_overridden` (with `override_id` and `run_started_at`) to deliver overrides to the next launch of the current run; 54-04 labels them as operator overrides.

## Self-Check: PASSED

- FOUND: crates/devflow-cli/src/main.rs, crates/devflow-cli/src/commands.rs, crates/devflow-cli/tests/discard_debris_e2e.rs, OPERATIONS.md
- FOUND: f9ad73a, 531c74b, c0edfc6, d48e5e3 (ancestors of HEAD)
