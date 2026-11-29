---
phase: 54-decision-triage
plan: 04
subsystem: triage
tags: [corpus, precedents, jev, discussion-log, events]

requires:
  - phase: 54-02
    provides: triage::Precedent, PrecedentAnswer, TriageConfig::exclude_label_phases, strip_recommended_marker
  - phase: 54-03
    provides: question::answerer_kind (Operator / Agent / Triage / Unknown)
provides:
  - devflow_core::corpus::{CorpusEntry, CorpusSource, MiningReport, ExclusionCounts}
  - devflow_core::corpus::{mine_project, precedents_for, select_precedents, normalize_question}
  - devflow_core::corpus::{MAX_PRECEDENTS, PRECEDENT_CHAR_BUDGET, DELEGATION_PHRASES}
affects: [54-06, 54-11, 54-12]

actuals:
  tokens: 14900
  tasks: 3
  commits: 6
plan_head_before: 494801302ececceb93468f9172333294fcd1524b
plan_head_after: 1cc3b7c0653e2d1c360dc8b088faab81b9a4f19c

tech-stack:
  added: []
  patterns:
    - "event log read as history.rs does ((ts, line index) order, v == 1), plus a count of lines that are not JSON objects"
    - "precedent budget measured on the Jev wire form (triage::precedent_state), not a local re-serialization"

key-files:
  created:
    - crates/devflow-core/src/corpus.rs
  modified:
    - crates/devflow-core/src/lib.rs
    - crates/devflow-core/src/triage.rs

key-decisions:
  - "A label is the last operator-kind question_overridden, else a question_answered whose answered_by is operator-kind; non-operator overrides are ignored"
  - "excluded_phase counts only operator labels in an excluded phase; non-operator and unanswered questions there count under their own reason"
  - "D-23 phase exclusion applies to event-log labels only, as D-23 states; logs are not filtered by it"
  - "The duplicate-log phase set is taken before phase exclusion, so an excluded phase's events still suppress its restating log"
  - "Precedents with zero similarity are still ranked and may be sent; the 8 / 24,000 bound limits volume"
  - "The character budget is the sum of each precedent's serialized Jev state object; selection stops at the first precedent that would pass it"
  - "An option table whose first column is Option but whose columns differ from Option/Description/Selected is counted as unparsed"

patterns-established:
  - "Every corpus exclusion is a named ExclusionCounts field (non_exhaustive), never a silent drop"

requirements-completed: [TRIAGE-01, "#343"]

coverage:
  - id: D1
    description: "A project's operator answers become precedents for a new question, never for themselves (leave-one-out by entry id)"
    requirement: TRIAGE-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/corpus.rs#corpus::tests::a_projects_operator_answers_become_precedents"
        status: pass
    human_judgment: false
  - id: D2
    description: "Only current operator answers are event-log labels; overrides, phase exclusions and torn lines are counted"
    requirement: "#343"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/corpus.rs#corpus::tests::only_operator_answers_are_labels (and 4 sibling label tests)"
        status: pass
    human_judgment: false
  - id: D3
    description: "Deterministic ranking within 8 precedents and 24,000 characters; run time reads only the run's project"
    requirement: TRIAGE-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/corpus.rs#corpus::tests::precedents_stay_within_the_budget, precedent_ties_break_by_source_then_recency_then_id, run_time_precedents_come_from_this_project_only"
        status: pass
    human_judgment: false
  - id: D4
    description: "DISCUSSION-LOG answers mined by the real files' grammar, every exclusion counted"
    requirement: TRIAGE-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/corpus.rs#corpus::tests (11 log tests)"
        status: pass
    human_judgment: false

duration: 13min
completed: 2026-11-25
status: complete
---

# Phase 54 Plan 04: Corpus and Precedent Selection Summary

**`devflow_core::corpus` turns a project's operator answers (event log and DISCUSSION-LOG files) into counted, labelled entries and picks a question's 8 most similar precedents within 24,000 characters, from that project only.**

## Performance

- **Duration:** about 13 min (02:47:50Z to 03:00:24Z)
- **Tasks:** 3 of 3
- **Files:** 1 created, 2 modified

## Accomplishments

- Event-log labels: the answer's `answered_by` (or the last operator override) decides. Agent, triage and unknown answers are counted out. Excluded phases and unreadable lines are counted.
- `select_precedents` ranks by Jaccard word overlap, then events before logs, then later first, then id. It drops exactly the `exclude_entry_id` entry. `precedents_for` reads one project root.
- DISCUSSION-LOG grammar: reads `phases/*/` and `milestones/*-phases/*/`. Each option table is one question. `**User's choice (…):**` lines are read across lines. Auto, delegation, multi-select, duplicate-log and unparsed picks are counted. A `(Recommended)` marker is stripped and kept as `recommended`.

## Task Commits

1. **Task 1 (tracer): operator answers become precedents** — `743e822` (RED), `9ce9214` (GREEN)
2. **Task 2: event-log label rules and ranking** — `7cac265` (RED), `d99fdbf` (GREEN)
3. **Task 3: DISCUSSION-LOG labels** — `ede231b` (RED), `1cc3b7c` (GREEN)

## Verification Evidence

- **Task 1 RED:** `a_projects_operator_answers_become_precedents` failed on `assert_eq!(precedents.len(), 2)` with `left: 0, right: 2` against compiling empty stubs (exit 100). GREEN: 1 passed. Tracer gate re-run after the GREEN commit: 1 passed.
- **Task 2 RED:** 7 of the 10 tests failed on their assertions, for example `left: 4 right: 1` (operator-only) and `left: 0 right: 2` (unreadable lines). The ties test got `["log:x.md:1", "events:b", "events:a", "events:c"]`. Three passed at RED because Task 1's code already did what they check: `a_text_answer_is_kept_as_own_words`, `run_time_precedents_come_from_this_project_only` and `an_empty_project_gives_no_precedents`. The project-only test has a built-in negative control: the sibling project returns 1 precedent while the run's project returns none.
- **Task 3 RED:** all 12 new log tests failed on assertions (no log half existed). GREEN: every one of the 11 plan-named commands passed, run one per command.
- **Budget test:** the kept list is a prefix of the ranking. Its wire size, measured through the public `triage::jev_request`, is within 24,000. Adding the next-ranked precedent passes 24,000, so the list is not under-filled.
- **Full lib suite:** `cargo nextest run -p devflow-core --lib`: 1005 passed.
- **Clippy:** `cargo clippy -p devflow-core --all-targets -- -D warnings` exit 0.
- **Semver:** `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` exit 0, `Checked 202 checks: 202 pass, 58 skip`, `no semver update required`.
- **Real-corpus probe (throwaway test, not committed, counts only):** mining this repository found 41 discuss logs, the same count as the plan. 31 of them gave 243 log entries. Counted out: auto 25, delegation 2, multi_select 8, unparsed 2. This worktree has no events.jsonl, so the probe yielded no event entries.

## TDD Gate Compliance

Every task has a `test(54-04)` RED commit followed by a `feat(54-04)` GREEN commit. The RED evidence is the nextest console output above, not a classifier record. No supported reporter format is set up for cargo/nextest here, as in 54-01 to 54-03.

## Decisions Made

See `key-decisions` in the frontmatter. The two that change behaviour:
- `exclude_label_phases` drops only event-log labels (D-23's wording). Logs of those phases are still mined.
- A phase's log is still treated as a duplicate when that phase is excluded, so an excluded answer cannot come back through the log.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] `PrecedentAnswer` gained `Serialize`/`Deserialize`; `precedent_state` became `pub(crate)` (triage.rs, outside `files_modified`)**
- **Found during:** Task 1
- **Issue:** `CorpusEntry` must be serde for 54-11's corpus file, and its `answer` field is a `PrecedentAnswer`, which had no serde derive. The character budget needed the Jev wire form, which is private to triage.rs.
- **Fix:** I added the derive, `snake_case` externally tagged (`{"option":{"option_id":..}}` / `{"own_words":{"text":..}}`), and widened `precedent_state` to `pub(crate)`. Semver-checks: additive.
- **Files modified:** crates/devflow-core/src/triage.rs
- **Commit:** 743e822, d99fdbf

**2. [Rule 2 - Correctness] Two tests beyond the named ones**
- `normalize_question_folds_case_punctuation_and_spacing`: `normalize_question` is a provided artifact with no named test.
- `a_question_heading_names_the_question_and_its_area_is_context`: the `### Q<n> —` and context rules had no named test.
- Both commits: 743e822 / ede231b.

## Known Gaps (for 54-11)

- Four tracked logs use prose formats the plan's grammar does not read, and they add no entries and no count: 11r, 21, 36 and 39 under `.planning/milestones/`. Their shapes are `**Question:**` / `**Decision:**` sections and `- **Options presented:** / - **Decision:**` bullets. 54-11's per-source counts will show these files as contributing nothing. Whether to mine them is a scope choice for 54-11. This plan reads only option tables.

## Issues Encountered

- The Claude Code bash guard refused `cargo test -p devflow-core --lib` (the plan's `<verification>` command). It read `-p devflow-core` as a test-name filter. The full suite ran under `cargo nextest run -p devflow-core --lib --no-tests=fail` instead.

## Threat Flags

None. The new file reads stay inside the project root (fixed-depth `read_dir` under `.planning/` and `.devflow/events.jsonl`). This is the plan's `project files -> precedents` boundary. T-54-09 is covered by `run_time_precedents_come_from_this_project_only`, and T-54-10 by the operator-only and override tests.

## Next Phase Readiness

54-06 can call `corpus::precedents_for(root, &config, &spec)` and pass the result to `triage::jev_request`. 54-11 can call `mine_project` for each project and use `select_precedents(.., Some(&entry.id))` for leave-one-out scoring.

## Self-Check: PASSED

- FOUND: crates/devflow-core/src/corpus.rs
- FOUND commits: 743e822, 9ce9214, 7cac265, d99fdbf, ede231b, 1cc3b7c (all ancestors of HEAD)
