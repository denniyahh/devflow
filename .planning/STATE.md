---
gsd_state_version: "1.0"
milestone: v4.0
milestone_name: milestone (ACTIVE — Session Continuity)
current_phase: "54.8"
current_phase_name: Stop, state and recovery integrity
status: planning
stopped_at: Phase 54.8 context gathered
last_updated: "2026-12-10T13:06:10.520Z"
last_activity: 2026-12-09
last_activity_desc: Phase 54.7 complete, transitioned to Phase 54.8
state_head: 6805764ce174438e7763a25d8fbc019f57a64077
progress:
  total_phases: 17
  completed_phases: 1
  total_plans: 222
  completed_plans: 222
  percent: 6
---

# DevFlow — Project State

> Last updated: 2026-09-13

## Deferred Items

Items acknowledged and deferred at the v3.0.0 milestone close on 2026-11-08 (37 through `audit-open acknowledge`, 11 resolved in place; 9 earlier acknowledgements carried forward):

| Category | Item | Status |
|----------|------|--------|
| debug_sessions | planner-wait-observability | diagnosed; heisenbug, left open |
| debug_sessions | probe-sleep-survives-group-kill | investigating; not root-caused, left open |
| deferred_items | Phase 47 deferred-items.md: 1 entry (PathGuard hides git/sh from concurrent tests) | acknowledged |
| deferred_items | Phase 50 deferred-items.md: 13 entries (reap audit under nextest, sentinel-HOME leftovers, retired shell-monitor text, backstop message, stop_marker_path, /tmp leftovers, safe-point-3 stop, 2026-10-19 external review set, stale 47-49 verifications, sanitizer identity fragments, sock/ listability) | acknowledged; each marked resolved or fixed in its own text |
| deferred_items | Phase 50.1 deferred-items.md: 19 entries (parallel stop reach, wrong pid in not-marked message, flaky liveness/hermes/stop tests, lock-name comments, RecoverError::Lock, recover guard vs STALE, resume wording, stopped flag during gate wait, live pid in pid file, six external-review defects, lock held with socket gone, superseded supervisor kept its agent, signal mask, launch beside exiting supervisor) | acknowledged; most marked resolved in their own text |
| deferred_items | Phase 25 (archived v2.0.0) deferred-items.md: doc_check::documented_flags has no command context | acknowledged; open |
| deferred_items | Phase 46 deferred-items.md: D-46-01-A (wr01_ under the 2-CPU pin) and its 10 evidence-table rows | resolved in place (status field set to the bare word; tables converted to bullets) — GSD read the tables as items and could not acknowledge them; see the GSD manual-fix incident log |

Items acknowledged and deferred at milestone close on 2026-08-04:

| Category | Item | Status |
|----------|------|--------|
| debug | stale-blockers-gate-gsd-next | **resolved 2026-08-04** during gsd-hygiene's close — the STATE.md `## Blockers` fix was already live (`547a401`), and the coupled `complete`-verdict concern is now correctly resolved by Phase 32's own `## Progress` table fix. See `.planning/debug/resolved/stale-blockers-gate-gsd-next.md`. |
| uat_gap | 24-UAT.md (Phase 24) | acknowledged — audit flagged it but the file's own frontmatter reads status:passed, 1/1 passed, 0 pending/issues/blocked; treated as an audit-tool false positive, skipped, will not revisit |

Items acknowledged/deferred for the **v2.8.0 milestone close** (2026-09-02) — `audit-open` now
reports all-clear with these suppressed:

| Category | Item | Status | Deferred At | Milestone |
|----------|------|--------|-------------|-----------|
| uat_gap | 40-UAT.md (Phase 40) | acknowledged via `audit-open acknowledge` (commit 2057c12) | 2026-09-02 | v2.8.0 |
| uat_gap | 41-UAT.md (Phase 41) | acknowledged via `audit-open acknowledge` (commit 2057c12) | 2026-09-02 | v2.8.0 |
| uat_gap | 42-UAT.md (Phase 42) | acknowledged via `audit-open acknowledge` (commit 2057c12) | 2026-09-02 | v2.8.0 |
| deferred_item | v2.4.0-phases/34-…/deferred-items.md #1 — widening `STREAM_JSON_STAGES` breaks 5 integration tests | status line set to `acknowledged` in-file; carried v2.4.0 debt, needs a decision before any plan widens the constant | 2026-09-02 | v2.8.0 |
| deferred_item | v2.4.0-phases/34-…/deferred-items.md #2 — `embedded_commit_is_stale…` flake (pre-existing) | status line set to `acknowledged` in-file; pre-existing `PATH`/`ENV_MUTEX` race, fix identified not applied | 2026-09-02 | v2.8.0 |
| deferred_item | v2.3.0-phases/30-…/deferred-items.md #1 — `30a-evidence/raw_output*.jsonl` carry home path / OS username / session id | status line set to `acknowledged` in-file; low-but-real, no credential-shaped match; sanitiser exists | 2026-09-02 | v2.8.0 |
| verification_override | 45-VERIFICATION.md — AUTO-01 live `devflow start --mode auto` end-to-end run | `PASSED (override)`, accepted by Dennis Kim; tracked as backlog 999.119 | 2026-09-02 | v2.8.0 |

The two evidence tables inside the Phase 34 and Phase 30 entries were reformatted from GFM
pipe-tables to bullet lists in the same edit — `audit-open`'s deferred-items scanner reads any
`|`-prefixed line as a table row and was emitting each evidence row as its own phantom open item
(8 fragments from 2 real entries). Content is unchanged; only the table syntax.

The three `deferred_item` Status cells above describe the in-file marker in prose instead of quoting
its bold label. `gsd-tools`' `stateReplaceField` matches the first bold Status label anywhere in this
body, case-insensitively, before it tries the plain Status line under `## Current Position`, and
replaces the rest of the matched line. Row #1 was truncated that way twice (to
`v2.8.0 milestone complete`, then to `Ready to plan` in `4bb9504`) while the real Status line stayed
stale; it was restored from `9411158` on 2026-09-13. Do not reintroduce the bold label in this table.

## Active Phase

**Milestone v4.0 Session Continuity started 2026-11-08** — roadmap of 4 phases (52 Subtract and Stabilize, 53 The
Question Channel, 54 Decision Triage, 55 Failover Generalized), 27 requirements, none started. Next: `/gsd-discuss-phase 52`.
Phase 51 (Rate-Limit Agent Failover) closed v3.0.0 on 2026-11-08: see `.planning/MILESTONES.md` and
`.planning/milestones/v3.0.0-ROADMAP.md`.

## Project Reference

See: `.planning/PROJECT.md` (updated 2026-11-27)

**Core value:** a coding session that outlives any one agent — the session is the repository, so another agent
continues the same work when one runs out of quota or budget, and the run asks a human only for the decisions nothing
else can make (restated by the operator 2026-11-08).
**Current focus:** Phase 54.8 — Stop, state and recovery integrity

## Operator Next Steps

**Next (2026-11-22): Phase 53.2, before Phase 54.** Inserted after 53.1 with its scope in ROADMAP.md (wsx/UDE
first-use issues #246–#250, six dogfood defects, nine flaky tests; issues live on GitHub only since 2026-11-22). Phase
54 waits on #246. Steps: `/gsd-discuss-phase 53.2 --auto` in an agent session, then `devflow start --phase 53.2
--agent claude --mode supervise --until plan` on the installed binary (check `devflow --version` first), then the
Tier B external review on codex and agy. The frontmatter still names 54 until discuss records 53.2. The text below is
from Phase 52.1 and is history.

Phase 52.1 is planned (15 plans, 11 waves; review applied in `6d37732`, reconciled in `3f9a430`; plan-checker round 2
on 2026-11-14: 0 blockers, its one warning closed by recording the pi S7 ruling in CONTEXT D-09.5). In order:

1. **Done — external review and replan.** The `--reviews` replan ran as `/gsd-plan-phase 52.1 --reviews` in an agent
   session, a hand-run stage, because DevFlow's Plan stage has no reviews mode. Operator ruled pi S7 on 2026-11-14:
   cleanup keeps an incomplete stopped run (CONTEXT D-09.5 amendment, plan 11).
2. **Create the phase worktree:** `scripts/phase-worktree.sh 52.1` (D-18). Every plan's precondition stops without
   `.worktrees/phase-52.1` on `feature/phase-52.1`.
3. **MemPalace capture once the plans are final** (`/gsd-mempalace-capture`): supersede, not add beside, the palace's
   2026-11-11 copy of 52.1-CONTEXT (pre-D-20) and the two "auto, unconfirmed" KG facts on "Phase 52.1";
   `52.1-MEMORY-RECALL.md` names them. The MemPalace daemon is left stopped (operator, 2026-11-12), so this session's
   MCP server is the writer; see `~/.config/agents/AGENTS.md` § MemPalace.
4. **Execute:** `/gsd-execute-phase 52.1` from the worktree. Plan 52.1-14 Task 2 (the live proof run and its
   control) needs the operator at a shell outside any agent worktree.
5. **Push `workspace/denniyahh`** after the 2026-11-14 ruling commits.

### Historical — superseded phase notes

The entries below describe earlier phases and are retained for context. They are
**not** the active phase; the `## Active Phase` and `## Current Position` sections above
(milestone v3.0.0, Phase 47 next and unplanned) are authoritative.

**Phase 23 — End-to-End Dogfood: One Phase, Define→Ship, Unattended, With
Claude** — **scoped 2026-07-25.** The goal was the
"basic development workflow works end to end" milestone: `devflow start --phase
N` drives one real phase Define→Ship with Claude, unattended, with no manual
`ps`, no manual `devflow advance`, and no silent stall.

The phase previously read "Test Suite & CI Hardening" with a `[To be planned]`
placeholder goal. That theme (999.15/17/18/19/20/22) advances the end-to-end
goal by ~zero, so it returned to the backlog and the phase was repurposed —
nothing was lost, the entry had no content beyond its title.

**Grounded in the run record**, not speculation: `.devflow/events.jsonl` shows
**no phase has ever completed a full five-stage devflow-driven run.** Phase 17
(Claude) is the high-water mark — it reached Ship, looped back to Code, then
died to two silent monitor deaths costing ~4h. Phase 21 stopped after Define.
Phase 22 (Codex) stops dead at a Plan relaunch with no `advance_evaluated`.

Four units, sequencing load-bearing: **23a** dogfood probe (first — it can
invalidate the rest of the scope), **23b** socket-addressable supervisor
(999.33/DEN-58, spike-proven, makes the `advance` tail in-process and thereby
removes the Phase 17 failure mode by construction), **23c** `devflow stop`
(999.34/DEN-59, cheap once the socket handle exists), **23d** drop
`sequentagent` (subtractive; shrinks 23b and closes DEN-58's untested
`wait_for_agent_exit` gap).

**Deliberately deferred:** 999.31/DEN-56 (Modular Agent Driver) — highest-priority
backlog item by label but a *Codex* blocker, not a Claude one; 999.25/DEN-50
(release-cut executor) — "end to end" stops when the Ship stage completes, the
crates.io publish stays manual.

**Phase 22 — Concurrency & Governance Correctness** — the **light dogfooding
trial** slice is **complete** (2/2 plans: 22-01, 22-02, resolving 999.30 /
DEN-55), shipped in v1.8.1. Re-verified independently after 999.37, since the
original "tests green" claim was recorded the same day this repository was
corrupted: 537 tests across 13 binaries, 0 failed, and zero coupling to the
process-management model being revamped. The branch was then reused as the
staging branch for that release. Its SUMMARY and VERIFICATION artifacts were
never written by the executor and were backfilled 2026-07-25 (`9eb4010`).

The **broader** "Concurrency & Governance Correctness" scope remains unplanned
and explicitly out of the trial's boundary: 999.4 (version-tag contention),
999.26 (object-store races), 999.28 (`--base`).

**Also delivered in this release — 999.37 (unplanned, urgent):** the test suite
escaped its sandbox and corrupted this repository (main repo flipped to
`core.bare=true`, committer identity rewritten to a fixture's, 10 fixture
commits stacked onto local `main`, the first deleting all 511 tracked files).
Root-caused to git exporting `GIT_DIR` into pre-push hooks when pushing from a
linked worktree, which outranks `.current_dir()`. Fixed in three layers (hook
scrub, per-command containment, fail-fast guard) and validated by controlled
A/B. Two follow-ups filed: 999.38 (test PATH race) and 999.39 (production
inherits a redirecting environment).

Phase 21 (Operator Legibility & Observability) **complete + verified 21/21**,
**shipped as v1.8.0** (2026-07-24) — 4/4 plans: 21a discoverability (999.3), 21b
doctor staleness reconciliation (999.14), 21c sequentagent second-process
tracking (999.2), 21d dogfood staleness content-awareness (999.29). Optional 21e
(changelog content, 999.5) was left out of scope. The v2.0.0 milestone stays
open (no fixed closing phase); numbering continues forward until a breaking
change earns 2.0.

## Current Position

Phase: 54.8 — Stop, state and recovery integrity
Plan: Not started
Status: Ready to plan
Last activity: 2026-12-09 — Phase 54.7 complete, transitioned to Phase 54.8
## Recently Shipped

- **Phase 21 — Operator Legibility & Observability (Complete + Verified +
  Shipped as v1.8.0 — 4/4 plans, 2026-07-24).** Recut from "Operator Usability &
  Release Execution" (operator decision, 2026-07-23): the release-cut executor
  (999.25) and `--base` (999.28) were removed to their own phase / Phase 22, and
  the phase backfilled with legibility/observability units. Not
  `/gsd-review-backlog`-promoted; scope was operator-decided. Units: 21a — 999.3
  operator discoverability (DEN-28); 21b — 999.14 doctor planning-doc staleness
  reconciliation (DEN-39); 21c — 999.2 sequentagent second-process tracking,
  narrowed (DEN-27); 21d — 999.29 dogfood staleness guard content-awareness,
  sequenced first (DEN-54).

  **Executed 2026-07-23** via 4 sequential waves in isolated git worktrees
  (`worktree.baseRef: head`, no #683/#1369 degrade) — 21-01→21-02→21-03→21-04,
  each a single-plan wave by DAG construction (all four touch
  `crates/devflow-cli/src/commands.rs`, forbidding same-wave parallelism). Post-merge
  gates green after every wave; final workspace suite 535/0.

  **Code-reviewed** (`21-REVIEW.md`): 0 critical / 3 warning / 1 info — all
  advisory (no correctness or security defect). WR-01 (`gate_show` copy-pastes
  `gate_respond`'s stage resolution despite a "can never drift" doc comment),
  WR-02 (hardcoded `"main"` instead of `config::MAIN`), WR-03 (narrow TOCTOU:
  `gate_show` calls `Gates::list_open` twice), IN-01 (a per-phase event rescan
  reintroducing the pattern 14-CR-10 eliminated). Deferred to backlog **999.30**
  / Linear **DEN-55** by operator decision rather than fixed inline.

  **Verified** (`21-VERIFICATION.md`): 21/21 must-haves confirmed against live
  source (re-run tests, both unanimous 3/3 cross-AI review MUST-FIXes
  independently confirmed present). **Security** (`21-SECURITY.md`): 20 threats
  built from all 4 plans' `<threat_model>` blocks (16 mitigate + 4 accept), 0
  open, ASVS L1 short-circuit (plan-time register, grep-depth evidence for every
  mitigation).

  **PR #23** (`release/v1.8.0 → main`) opened, CI green (8/8 checks),
  squash-merged to `main` (`cfa9167`) 2026-07-24. Signed tag `v1.8.0` (ED25519,
  verified) pushed. [GitHub Release](https://github.com/denniyahh/devflow/releases/tag/v1.8.0)
  published. `scripts/sync-main-to-develop.sh` run (content-preserving `-X ours`
  merge, tree verified byte-identical) via **PR #24** (`sync/main-to-develop-v1.8.0
  → develop`, merge method — not squash, to preserve the main-ancestor link), CI
  green (8/8), merged (`01ad9e4`). `devflow doctor` self-check post-release: `devflow
  v1.8.0 ✓`, planning-doc drift check shows only expected pre-v1.5.0 legacy warns
  (phases 6/7), zero new problems.

  **Published to crates.io** (2026-07-24, operator-approved retry after the
  auto-mode classifier blocked the first attempt) — `devflow-core` published
  first (35 files, 532.9KiB), then `devflow` (25 files, 594.0KiB), which
  correctly resolved `devflow-core` from the registry rather than the local
  path, confirming publish order held. Both confirmed live at `1.8.0` via
  `cargo search`.

- **Phase 20 — Release Correctness + Operator Control (Complete + Verified +
  Shipped as v1.7.0 — 5/5 plans, 2026-07-23).** Promoted from backlog
  2026-07-22 via `/gsd-review-backlog` as five units: 20a — 999.24
  `VersionBump` workspace member self-pins (High/S, DEN-49); 20b — 999.23
  `phase7_cli.rs` git-fixture reliability + `cleanup --force` liveness gate
  (High/M, DEN-48); 20c — 999.6 `devflow start --until <stage>` (High/M,
  DEN-31); 20d — 999.13 `devflow release --check` preflight (High/L,
  DEN-38); 20e — 999.7 manual `devflow ship --phase N [--force]` override
  (High/L, DEN-32).

  **Executed 2026-07-23** on `feat/phase-20-release-correctness-operator-control`
  via parallel git worktrees (Wave 1: 20-01+20-02 disjoint-file parallel;
  Waves 2-4 single-plan by DAG construction — 20-03→20-04→20-05 share
  `main.rs`). Post-merge gates green after every wave; final workspace suite
  480/0 pre-review-fixes.

  **Code-reviewed** (`20-REVIEW.md`): 2 blocker + 3 warning findings, all
  fixed inline before merge (11 new regression tests) — CR-01 (`version.rs`
  read/write asymmetry on a trailing TOML comment), CR-02 (a genuine
  cross-plan regression: `cleanup` never learned 20c's new `state.stopped`,
  so it could delete a `--until`-parked phase's worktree), WR-01 (dry-run
  `--until` visibility), WR-02 (bounded foreground `ship --phase` timeout),
  WR-03 (long-form `[dependencies.NAME]` publish-order parsing). INF-01
  (inline signing-key classification) deferred to backlog `999.27` / Linear
  DEN-52. Final: 491 tests / 0 failed, clippy + fmt clean.

  **Verified** (`20-VERIFICATION.md`): 37/37 must-haves confirmed against
  live source (re-run tests, not self-report). **UAT** (`20-UAT.md`): 2/2
  passed — the real ssh-agent signing-viability check was live-verified
  against the operator's actual setup across all 4 states (correct key / no
  agent / empty agent / unrelated key), and CI-on-branch sign-off for the
  two ex-flaky `phase7_cli.rs` fixtures was confirmed from PR #20's own CI
  logs (both named fixtures pass on both workflow runs). **Security**
  (`20-SECURITY.md`): 18 threats built from all 5 plans' `<threat_model>`
  blocks, 0 open, ASVS L1 short-circuit (register authored at plan time,
  all 11 named regression tests grep-confirmed present).

  **PR #20** (`feat/... → develop`) opened, CI green (8/8 checks), squash-
  merged to `develop` (`e78bc82`) 2026-07-23. **Ships as v1.7.0, not
  v2.0.0** — decided at ship time: nothing across the five units is
  breaking, and the v2.0.0 milestone stayed open rather than closing here
  (see ROADMAP.md "Milestone stays open," 2026-07-23 — superseded 2026-08-02
  when v2.0.0 closed and the bounded v2.3.0 milestone was declared).

  **Fully released 2026-07-23.** `sync-main-to-develop.sh` run first (had
  not been run after v1.6.0 — `origin/main` had diverged from `develop`;
  caught by this phase's own new `devflow release --check` tool, then
  fixed the standard way). Version bump PR #21 (`chore/release-v1.7.0`,
  `Cargo.toml`/`Cargo.lock`/`CHANGELOG.md`) squash-merged to `develop`
  (`d1cf508`). Release PR #22 (`release: v1.7.0`, `develop → main`)
  squash-merged to `main` (`5c7259a`). Signed tag `v1.7.0` pushed
  (ED25519, verified). [GitHub Release](https://github.com/denniyahh/devflow/releases/tag/v1.7.0)
  published. `devflow-core` then `devflow` published to crates.io
  (`cargo search` confirms both at `1.7.0`). `develop` re-synced from
  `main` post-release. `devflow release --check` — the tool this very
  phase built — passed clean at every stage of the cut.

- **Phase 19 — Release Integrity + `main.rs` Decomposition (Complete + Verified
  2026-07-22 — 11/11 plans).** Targets **v1.6.0**. Promoted from backlog 2026-07-21 via
  `/gsd-review-backlog` as four units:

  - **19a** — 999.10 `.devflow/` artifact hygiene (Urgent/S). The only item
    whose blast radius reaches other people's repositories: `hooks.rs:184`'s
    `commit_all` sweeps unredacted agent stdout into a *user's* commit, and
    `main.rs:902` writes the operator's absolute home path and OS username
    into `events.jsonl`.

  - **19b** — 999.11 `commit_path` empty commits (High/S). `--allow-empty`
    means a release tag can sit on a commit containing nothing.

  - **19c–19f** — 999.8 split `main.rs` (High/L). Pure move, zero behavioral
    change. Now unblocked by Phase 18.

  - **19g** — 999.16 AI change acceptance contract (High/M). No Rust source;
    fully parallel track.

  Sequencing is load-bearing: 19a/19b land *before* the split so they are
  small diffs against the familiar file, not against seven new modules.

  **Principal risk — `ENV_MUTEX`** (18 `.lock()` sites / 63 refs in
  `main.rs`): a repeat root cause across 19i, GAP-2 and 999.4. If its
  serialization guarantees cannot survive distribution across module
  boundaries, that is a finding to surface, not to patch around. Verification
  must be CI-on-branch — local-green is explicitly insufficient.

  **Re-verified at promotion time:** all four source claims still hold at
  HEAD. `main.rs` is now **8,467 lines** (4,025 production + 4,442 test, 106
  tests) — **+35%** since 999.8 was written at 6,239, so its recorded cluster
  line ranges are stale and must be re-measured at plan time.

  **Discussed 2026-07-21** (`19-CONTEXT.md`, 21 decisions across 5 areas;
  alternatives preserved in `19-DISCUSSION-LOG.md`). Two decisions were made
  against evidence gathered during scouting rather than preference:

  - **`ENV_MUTEX` is not one mutex.** Three independent `static Mutex<()>`
    definitions exist (`main.rs:4034`, `gates.rs:348`, `config.rs:174`), sound
    today only because each guards a disjoint variable set — an accident,
    documented nowhere. `PATH` is mutated 36 times across 12 lock regions
    spanning 3+ target clusters, so per-module mutexes would silently break the
    exact serialization 19i raced on. **Decision: hoist one shared mutex into a
    test-support module.**

  - **The bottleneck is the pipeline state machine, not commands.** Mapping
    Phase 18's plans onto clusters: pipeline absorbed 3 of 7 plans (~1,040
    lines), commands only 2. A `commands/` subdirectory buys zero wave
    reduction. **Decision: flat siblings + split `pipeline.rs` at its natural
    seams**, which is what takes Phase 18's shape from 3 waves to 2.

  **Planned 2026-07-21 — 11 plans across 6 waves.** Research (HIGH confidence),
  pattern map, and VALIDATION.md all produced; `gsd-plan-checker` returned
  **VERIFICATION PASSED with 0 blockers and 0 warnings on the first
  iteration**. Wave 1 runs four plans in parallel (19a/19b/19g, disjoint file
  sets); waves 3–5 are one plan each by construction, since every split plan
  edits `main.rs`.

  **Two locked decisions were corrected against live source during planning:**

  - **D-14's named target does not exist.** `lock::ensure_devflow_dir` has zero
    matches in `crates/`; `.devflow/` is created from **7 independent
    `create_dir_all` sites**. RESEARCH.md's proposed `save_state` chokepoint was
    also verified **wrong** — `run_agent_blocking` (`main.rs:2417`), the
    `sequentagent`/`parallel` path, writes `.devflow/` on *"synthetic,
    never-persisted state"* and never calls `save_state`, so that chokepoint
    would leave the whole parallel path leaking. Corrected design: a new
    `workflow::ensure_devflow_dir()`, all 7 sites converted, plus a coverage
    test. Also reconciles the **duplicate `devflow_dir()`** (`workflow.rs:33`
    public, `agent_result.rs:872` private).

  - **D-20 was implemented but uncited**, so the blocking decision-coverage gate
    failed at 20/21. Now cited explicitly in 19-06 (the first split plan) with a
    halt-and-report branch if any 19a/19b work is still open when it starts.

  **Cross-AI reviewed 2026-07-21** (`19-REVIEWS.md`: Codex, OpenCode
  [`deepseek/deepseek-v4-pro`], Antigravity [via `agycli` — the working
  `antigravity-cli` binary, not the broken `agy`-\>GUI wrapper]; Cursor
  failed on an account usage limit, not a plan defect). All three completing
  reviewers independently re-derived and confirmed the phase's core source
  claims (the 7 `create_dir_all` sites, `ENV_MUTEX`'s single-mutex design,
  the `commit_path` dead-arm). One HIGH-severity claim (OpenCode: a 19g
  reference file "doesn't exist") was checked and refuted — the file exists;
  likely an OpenCode sandbox read-access artifact.

  **Incorporated via `/gsd-plan-phase 19 --reviews`** the same day — 9 of 11
  plans revised (19-04, 19-10 untouched), re-verified `VERIFICATION PASSED`
  with 0 blockers on the first iteration:

  - Baseline durability (Codex + OpenCode, MEDIUM): 19-06 now writes a
    **committed** `19-SPLIT-BASELINE-names.txt`; 19-07/08/09/11 diff against
    it instead of an ephemeral `/tmp` file.

  - `depends_on` metadata (Codex, downgraded HIGH\->MEDIUM after checking
    `execute-phase.md` — wave-number gating already enforces order
    regardless of `depends_on` content): 19-06 and 19-11's `depends_on`
    arrays corrected to match their stated prerequisites.

  - Five more LOW/MEDIUM fixes: CI-wording precision (19-11), monitor-process
    cleanup (19-01), a second dogfood anti-pattern shape (19-05), a
    deleted-`.gitignore` doc gap (19-01), locale-independent git string
    matching (19-03), and an `ensure_devflow_dir` relative-path edge case
    (19-01).

  **Completed and verified 2026-07-22.** The verifier passed 7/7 observable
  truths. The final proof matched all 438 test names and per-target counts,
  preserved the single CLI `ENV_MUTEX`, and passed three CI attempts on pushed
  SHA `aa95873`. The approved checkpoint records that symbol and name-set proofs
  ran locally against that exact SHA because the existing CI workflow does not
  contain those jobs.

- **Phase 18 (Complete + Verified + review-fixed + Released as v1.5.0 — 7/7 plans):** Dogfood
  Reliability Hardening — reprioritized 2026-07-20 from Hermes Support.
  `devflow doctor` reconciliation (18a), monitor liveness (18b),
  worktree-aware staleness enforcement (18c), Code↔Validate safety-gate
  reachability (18d), Layer 0/Validate verdict fix (18e), preflight-gate
  re-run wedge fix (18f), WR-03 test stabilization (18g). Replaces the
  fixed Phase 19 roadmap entry — see `## Backlog` in ROADMAP.md for the
  items not pulled into 18. Depends on Phase 17 (typed outcomes, build
  provenance).

  **Verified + reviewed 2026-07-21.** `gsd-verifier`: 7/7 must-haves,
  each traced to source plus an independently-executed passing test;
  both binding operator decisions (18e, 18f) confirmed exactly
  implemented (`18-VERIFICATION.md`, status passed). `gsd-code-reviewer`:
  0 critical / 4 warning (`18-REVIEW.md`). All findings dispositioned in
  a `18-fix` batch (6 commits `f635adf`..`4ff6b37`): WR-01 `doctor --json`
  now emits one JSON object `{environment, reconciliation}` (was two
  concatenated arrays = invalid single-doc JSON; proven fixed against the
  live binary); WR-04 `launch_stage_inner` clears `monitor_pid` before any
  fallible step so a failed relaunch no longer false-reports "Stuck";
  WR-03 the `unreachable!()` in `handle_validate_outcome` eliminated by
  construction (`ValidateResult` two-variant enum); WR-02 the
  `self_dogfood_stale_blocked` event now persists a path-free reason (third
  instance of that leak class — noted closed in `999.10`, the two original
  instances remain); and the new 18c worktree-staleness test hardened under
  `ENV_MUTEX` against the 19i PATH-race flake the verifier caught. Final
  gates: 426 tests / 0 failed, clippy `--workspace --all-targets` clean,
  fmt clean, all on `develop`. **Merged to main and released as v1.5.0**
  (2026-07-21, PR #12 squash-merged to `main`, signed tag `v1.5.0`,
  `devflow-core` + `devflow` published to crates.io). `develop` synced
  back from `main` post-release via `scripts/sync-main-to-develop.sh`.

  Planned 2026-07-20: research (HIGH confidence, all 7 defects re-verified
  as still reproducing at HEAD), VALIDATION.md (Nyquist), 7 plans, and a
  plan-checker pass that returned VERIFICATION PASSED with zero blockers
  and zero warnings on the first iteration. Waves are near-serial by
  necessity, not choice — six of seven fixes touch `main.rs` (6,239
  lines), and the same-wave zero-file-overlap rule forces one `main.rs`
  plan per wave.

  Executed 2026-07-20: **18-01 complete** (`8fdbd8a`, `3ce77a1`) —
  `devflow doctor` project-aware reconciliation (18a). `Severity`/
  `PhaseFacts`/`PhaseFinding`/`reconcile_phase` pure core plus
  `collect_phase_facts`/`render_reconciliation` wiring into `doctor()`'s
  text and `--json` output; 5 named checks (gate-pending-without-gate,
  orphan-gate, dead-agent, stage/event drift, missing feature branch), 10
  new tests, proven read-only by a twice-run fixture. See
  `18-01-SUMMARY.md`.

  Executed 2026-07-21: **18-02 complete** (`84afc3b`, `8dcc9ef`) — WR-03
  test stabilization (18g). `parallel_creates_two_worktrees_and_spawns_two_monitors`
  now asserts each stdout capture inside its own `wait_for` window instead
  of after a later, unrelated re-check. The plan's literal combined-assertion
  instruction was itself still racy — the mandated 25x loop reproduced a
  real failure at run 15/25 — so it was corrected to interleaved per-wait
  assertions, matching the plan's own must_haves.truths. 25/25 clean after
  the fix; `cargo test --workspace` 0 failed, `build_provenance` (WR-07,
  still open, out of scope) passed cleanly. See `18-02-SUMMARY.md`. Next:
  18-03 (wave 2).

  Executed 2026-07-21: **18-03 complete** (`9f33b75`, `05556a2`, `dbbff40`,
  `e60271d`) — monitor liveness (18b), "who watches the watcher."
  `State.monitor_pid: Option<u32>` persisted by `launch_stage` immediately
  after `monitor::spawn_monitor` returns (re-saved because `transition()`
  saves state before `launch_stage` runs, or the pid is lost); pure
  `liveness()` predicate (`Healthy`/`BetweenStages`/`Stuck`/`Unknown`,
  `None` matched first so an unrecorded monitor can never render `Stuck`)
  shared verbatim by `devflow status`'s new `monitor_pid`/`liveness` lines
  and `doctor`'s new `check_dead_monitor` finding, extending 18-01's
  `reconcile_phase` array right after `check_dead_agent`. 9 new tests;
  `cargo test --workspace` 405/405 (0 failed), clippy/fmt clean.
  Manually verified end-to-end against a synthetic dead-monitor fixture —
  `status` and `doctor` both correctly report `stuck — needs devflow
  resume` with a `devflow resume --phase N` repair, no filesystem paths
  or usernames leaked (WR-02 class). See `18-03-SUMMARY.md`. Next: 18-04
  (wave 3, 18d — make `MAX_CONSECUTIVE_FAILURES` reachable for the
  Code↔Validate loop).

  Executed 2026-07-21: **18-04 complete** (`37b74ac`, `3036927`) —
  Code↔Validate safety-gate reachability (18d). New pure `mode.rs`
  predicate `transition_resets_consecutive_failures(from, to)` — `false`
  only for `(Code, Validate)`, the mid-cycle hop that previously defeated
  the counter — consulted by `transition()` instead of an unconditional
  reset; `infra_failures`' unconditional reset is untouched, and the
  frozen regression test `transition_resets_infra_failures` passes
  byte-for-byte unchanged, proving 18d neither widened nor narrowed the
  infra counter's scope. `handle_validate_outcome`'s increment switched to
  `saturating_add`. RED-then-GREEN proven live:
  `consecutive_failures_reaches_ceiling_across_cycles` failed
  (`left: 0, right: 3`) against the unfixed `transition()`, passes after
  the fix. 6 new tests (2 in `mode.rs`, 4 in `main.rs` covering ceiling,
  saturation, idempotency, cross-phase independence); `cargo test
  --workspace` 411/411 (0 failed, up from 405), clippy/fmt clean. See
  `18-04-SUMMARY.md`. Next: 18-05 (wave 4, 18e — Layer 0/Validate verdict
  fix, causally entangled with 18d per 18-RESEARCH.md Pitfall 1).

  Executed 2026-07-21: **18-05 complete** (`1313ef9`, `e3eda07`,
  `1157d35`) — Layer 0/Validate verdict reconciliation (18e). New
  `reconcile_layer0_verdict` in `agent_result.rs` consults Layer 1's
  verdict when Layer 0 affirmatively succeeds at `Stage::Validate`
  instead of discarding it (copies ONLY `verdict`; `status`/
  `decided_by_layer`/etc. stay exactly as Layer 0 set them). New
  `ValidateOutcome` enum (`Passed`/`Failed`/`Ambiguous(String)`) and pure
  `classify_validate_outcome` in `main.rs` replace `handle_validate_outcome`'s
  old `passed: bool` — `Some(Verdict::Pass)` wins first (ordinary Validate
  unchanged), `(probe-pass, gaps)` and `(probe-pass, no-verdict)` classify
  `Ambiguous` and force an immediate `[never-silent]` gate that never
  touches `consecutive_failures` and never consults `Mode::should_gate`,
  per the binding 2026-07-20 operator decision (D-18e). Combined
  integration test `external_verify_cycles_reach_ceiling_without_unbounded_loop`
  proves 18d and 18e hold TOGETHER (18-RESEARCH.md Pitfall 1): an
  ambiguous outcome gates on cycle one without touching the counter, and
  a genuine repeated failure still reaches the now-reachable ceiling. 6
  new tests (2 in `agent_result.rs`, 4 in `main.rs`); `cargo test
  --workspace` 417/417 (0 failed, up from 411), clippy/fmt clean. See
  `18-05-SUMMARY.md`. Next: 18-06 (wave 5, 18c — worktree-aware staleness
  enforcement).

  Executed 2026-07-21: **18-06 complete** (`a80079f`, `10730ea`) —
  worktree-aware build staleness enforcement (18c), closing Round 4 CR-01.
  `enforce_build_staleness` now derives
  `execution_root = state.worktree_path.as_deref().unwrap_or(project_root)`
  (the same idiom `evaluate_layer0` already uses in `agent_result.rs`) and
  threads it through `embedded_commit_is_stale`/
  `tree_has_modified_build_inputs`/`combined_staleness` (parameter rename +
  call-site change only; ancestry exit-code contract untouched).
  `is_self_dogfood_workspace` and `events::emit` stay `project_root`-scoped
  (Assumption A3, documented in source) since they answer workspace-identity
  and bookkeeping-location questions, not staleness. Block message now names
  `execution_root` and states whether a worktree was in play. New
  `worktree_staleness_fixture` builds a real `git worktree add` fixture
  (sibling, not nested, directories — a nested worktree path would contain
  `project_root`'s path as a string prefix, making "message contains
  worktree path" and "message does not contain project_root path" mutually
  exclusive assertions). RED-then-GREEN proven live: manually reverted
  `execution_root` to `project_root` and confirmed the fix's own regression
  test fails, then restored and confirmed it passes. 3 new tests; `cargo
  test --workspace` 420/420 (0 failed, up from 417), clippy/fmt clean. See
  `18-06-SUMMARY.md`. Next: 18-07 (wave 6, 18f — preflight-gate re-run
  wedge fix).

  Executed 2026-07-21: **18-07 complete** (`a397d46`, `950a358`,
  `1ca79dd`) — preflight-gate re-run wedge fix (18f), the final plan of
  Phase 18. `launch_stage` split into itself (resolution + the
  `run_preflight` guard) and a new `launch_stage_inner` (everything after
  the guard); `run_preflight`'s `GateAction::Advance` arm now calls
  `launch_stage_inner` directly — skipping the just-adjudicated check
  entirely, per the binding 2026-07-20 operator decision (D-18f) — while
  `GateAction::LoopBack` still calls the full `launch_stage` (deliberately
  re-checking, since the operator may have fixed the condition). Either
  arm's recursion is bounded by a new persisted `State.preflight_retries: u32`
  against `mode::MAX_PREFLIGHT_RETRIES = 3`, checked BEFORE any new gate is
  written; reaching the ceiling emits `preflight_retry_ceiling_reached` and
  aborts instead of polling a second 7-day gate timeout. The counter resets
  to 0, persisted, on both a passing preflight and a human Advance. RED-
  then-GREEN proven live: manually reverted the Advance arm back to calling
  `launch_stage` and reproduced the documented wedge exactly (two gates
  written, then a bounded `"gate for stage define timed out awaiting a
  response"` error), then restored the fix and confirmed green. Deviated
  from the plan's literal Task 3 test setup (`Stage::Plan` +
  `AlwaysFailAdapter`) after confirming empirically it cannot reproduce a
  failure that survives a relaunch — `launch_stage`'s recursion always
  re-resolves the REAL production adapter via `agents::adapter_for`,
  discarding whatever adapter was passed into the outer `run_preflight`
  call — and used `preflight_interactivity_check` (a pure function of
  state, so it fails identically on retry) instead, the check CONTEXT.md
  actually attributes the wedge to. 4 new tests (1 in `state.rs`, 3 in
  `main.rs`); `cargo test --workspace` 424/424 (0 failed, up from 420),
  clippy/fmt clean. See `18-07-SUMMARY.md`. **Phase 18 (7/7 plans, 18a–18g)
  complete.**

## Backlog

**20 unsequenced items** remain in `.planning/phases/999.N-*/` and the
`## Backlog` section of ROADMAP.md. The first 16 were
reviewed/prioritized/sized 2026-07-21 (mirrored in Linear as
`DEN-26`..`DEN-45`); 999.21 and 999.22 were filed 2026-07-22 from Phase 19's
two retained non-blocking findings and mirrored as `DEN-46`/`DEN-47`:
acceptance-contract review wiring (999.21, High, DEN-46 — 19-05's dogfood found the
contract's wording works but its wiring doesn't: an isolated reviewer reaches
the right verdicts without citing the contract or grading at its blocking
severity) and refactor equivalence guard in CI (999.22, Medium, DEN-47 — the
symbol/name-set equivalence proof that validated the `main.rs` split runs only
locally; Phase 19 shipped with an explicit accepted override for exactly this).
999.23 (High, DEN-48) was filed the same day from the v1.6.0 release PR: a
flaky worktree-cleanup test in the release gate, proven a flake rather than a
regression. 999.24 (High, DEN-49) followed from the v1.6.0 release itself:
`VersionBump` bumps `[workspace.package] version` but not the
`[workspace.dependencies]` self-pin, so the pin has silently shipped stale two
releases running — invisible until `cargo publish` rejects it as a duplicate.
The 2026-07-21 sixteen: Hermes Support (999.1, Low),
phase-process tracking model (999.2, Medium — half-addressed by 18b's
`monitor_pid`), CLI operator discoverability (999.3, Low), version-tag
contention on concurrent ship (999.4, Medium), changelog placeholder content
(999.5, Low), plan-only pipeline mode (999.6, High), manual ship override
(999.7, High), dependency update review (999.9, Medium), Layer 0 veto test
coverage (999.12, Medium), release-cut automation (999.13, High), doctor
reconciliation for planning-doc staleness (999.14, Medium), shell-entrypoint
hermetic tests (999.15, High), mutation testing (999.17, Medium),
property/fuzz testing for parsers (999.18, Medium), fast/slow CI lanes
(999.19, Medium), differential coverage enforcement (999.20, Medium).
Promote with `/gsd-review-backlog`.

**Promoted into Phase 19 on 2026-07-21** (removed from the backlog):
999.10 `.devflow/` artifact hygiene (Urgent, DEN-35), 999.11 `commit_path`
empty commits (High, DEN-36), 999.8 split `main.rs` (High, DEN-33), 999.16
AI change acceptance contract (High, DEN-41). Their accumulated context was
consolidated into
`.planning/milestones/v2.0.0-phases/19-release-integrity-main-rs-decomposition/CONTEXT.md`
as units 19a/19b/19c–19f/19g. Linear synced 2026-07-21: all four moved to the
`Phase 19: Release Integrity + main.rs Decomposition` project milestone,
retitled to their unit IDs, and set to Todo.

**Earmarked for Phase 20 (v2.0.0):** 999.6, 999.7, 999.13, likely 999.3 —
all four land in `main.rs`, which is why Phase 19's split precedes them.

Note: that same QA pass independently found and fixed an *unrelated* defect
in `verify.rs` (external-verification approval/frontmatter parsing accepted
empty commands, which `sh -c ""` silently passes) — not part of any backlog
item, already fixed and committed (`b1dcec7`), not a promotion candidate.

## Completed

| Phase | Description | Version | Date |
|---|---|---|---|
| 0 | Codebase map + Assessment | — | 2026-06-17 |
| 1 | CI Foundation + Test Coverage | — | 2026-06-17 |
| 2 | Version Bumper Expansion | — | 2026-06-17 |
| 3 | Verify & Docs Execution | — | 2026-06-17 |
| 4 | Hermes Skill | — | 2026-06-17 |
| 5 | Agent Trait Refactor | — | 2026-06-17 |
| 6 | Agent Completion + Ship Readiness | — | 2026-06-17 |
| 7 | Git Worktrees + PR Integration | — | 2026-06-18 |
| 8 | Docs + OSS Onboarding | v1.0.1 | 2026-06-18 |
| 9 | OSS Polish | v1.2.0 | 2026-06-18 |
| 10 | Logging + Planning Step | — | 2026-06-19 |
| 11 | GSD-Native Architecture + Remediation | v1.2.0 | 2026-06-20 |
| 12 | Bootstrap + Housekeeping | — | 2026-07-10 |
| 13 | MVP Core Loop | — | 2026-07-15 |
| 14 | Parallel Safety + Observability | — | 2026-07-16 |
| 15 | Dogfood Enablement + OSS Readiness | — | 2026-07-17 |
| 16 | Pipeline Reliability Hardening | — | 2026-07-17 |
| 17 | Pipeline Dogfood Follow-Up | — | 2026-07-19 |
| 18 | Dogfood Reliability Hardening | v1.5.0 | 2026-07-21 |
| 19 | Release Integrity + `main.rs` Decomposition | v1.6.0 | 2026-07-22 |
| 20 | Release Correctness + Operator Control | v1.7.0 | 2026-07-23 |

*Phases 8 and 10 shipped without a SUMMARY.md at the time; both were retroactively documented 2026-07-08 (see `8-SUMMARY.md`, `10-SUMMARY.md`) after reconstruction from git history. Phase 11 was reviewed and found already adequately closed out via `11-VALIDATION.md`/`11r-VALIDATION.md` (Nyquist-compliant, sign-off dated 2026-06-20) — no retroactive SUMMARY.md was needed.*

## Blockers

currently open.

<!-- This section is a LIVE SET, not a log. GSD's smart-entry scan promotes EVERY hyphen-bullet
     here to an open blocker and returns situation:"blocked" — including one whose text begins
     with RESOLVED. It matches on `^-\s+` alone and reads nothing else, so a resolved record
     retained "for the archive" gates the whole project. Resolved entries must be REMOVED, not
     annotated or reworded in place (gsd-core templates/state.md: "Clear resolved blockers",
     "Cleared when addressed"). Do not reintroduce hyphen-bullets here for history.

     A first draft of this very cleanup kept both notes as bullets under a "Resolved" sub-heading
     and measured identically broken: blockers=2, still "blocked". The scan does not care what a
     bullet says. Provenance has to leave the section, not be relabelled inside it.

     Two stale entries removed 2026-08-03; provenance below, full investigation in
     .planning/debug/stale-blockers-gate-gsd-next.md.

     Do not use `gsd-tools state resolve-blocker` on this section: it reported success for a
     string that appears nowhere in the document, and orphaned the body of a multi-line entry. -->

Provenance for the two entries removed 2026-08-03, neither of which was a live blocker:

(a) 17-09 concurrent-ship hang, RESOLVED 2026-07-19 (`cb9359f`). Full record retained in
    `17-VALIDATION.md` GAP-2 and `17-09-SUMMARY.md`. Its still-open remainder — product-level
    version-tag contention on concurrent ship — was tracked as backlog 999.4 and closed
    `(REMOVED — 2026-07-29)`; it does not block current work.

(b) Phase 23 acceptance item. Stale as written: it required Phase 23 merged before Phase 24 was
    reachable, and Phases 24-28 and 30 have since completed. Its live concern — one phase
    Define-to-Ship unattended — is now owned by **Phase 31's acceptance criterion** (the live
    Phase 29 wave-2 re-run), i.e. tracked as phase scope rather than as a blocker. Removing the
    entry does not drop the concern.

Provenance for the entry removed 2026-09-13 at the Phase 47 transition:

(c) D-46-01-A — `scripts/check-in-container.sh all` exiting 101 under the 2-CPU pin. Phase 46's
    `deferred-items.md` records it RESOLVED by the child-process migration (46-06, 46-07), and
    `46-VERIFICATION.md` re-ran the failing test 4/4 green under a real `taskset -c 0,1`. The stale
    bullet was still making `smart-entry` report `situation: blocked`.
- 54.5 plan 13: question deadline D=259200 s < required R=324498 s for the before-fix campaign; operator must stop the run, export DEVFLOW_GATE_TIMEOUT_SECS=324498, then devflow resume --phase 54.5

### Quick Tasks Completed

| # | Description | Date | Commit | Directory |
|---|-------------|------|--------|-----------|
| 261120-89i | Mark 53-UAT complete (3/3 passed) and 53-VERIFICATION passed with UAT citations | 2026-11-20 | f71d9ec | [261120-89i-update-53-uat-md-status-summary-counts-a](./quick/261120-89i-update-53-uat-md-status-summary-counts-a/) |
| 261123-bv2 | Fix #341 by option B: discard refuses while stop holds the phase holder; rewrite the straggler service_e2e test, add service suite to final gate | 2026-11-23 | 921fca6 | [261123-bv2-fix-341-by-option-b-discard-refuses-whil](./quick/261123-bv2-fix-341-by-option-b-discard-refuses-whil/) |
| 261123-fp8 | Fix the Phase 53.2 external code review findings (VERDICTS.md, operator 2026-11-23) | 2026-11-23 | 56f2eac | [261123-fp8-fix-the-phase-53-2-external-code-review-](./quick/261123-fp8-fix-the-phase-53-2-external-code-review-/) |
| 261127-8qu | Fix 54-REVIEW warnings WR-03, WR-04, WR-05 | 2026-11-27 | b9bcdd6 | [261127-8qu-fix-54-review-warnings-wr-03-wr-04-wr-05](./quick/261127-8qu-fix-54-review-warnings-wr-03-wr-04-wr-05/) |
| 261130-azp | Phase 54.1 Validate fix pass: WR-01..WR-04 (operator decisions 2026-11-30) | 2026-11-30 | 5d1e55c | [261130-azp-phase-54-1-validate-fix-pass-wr-01-wr-04](./quick/261130-azp-phase-54-1-validate-fix-pass-wr-01-wr-04/) |
| 261201-8nv | Record the operator's 54.2 human_verification sign-offs in UAT and RUN-NOTES | 2026-12-01 | 1406653 | [261201-8nv-record-54-2-human-verification-sign-offs](./quick/261201-8nv-record-54-2-human-verification-sign-offs/) |
| 261203-2vn | Record 54.3 D-16/D-17 operator sign-offs in RUN-NOTES and UAT | 2026-12-03 | 6cab270 | [261203-2vn-record-d-16-d-17-operator-sign-offs-in-5](./quick/261203-2vn-record-d-16-d-17-operator-sign-offs-in-5/) |
| 261203-5xx | 54.3 VERIFICATION: record D-16 sign-off and D-17 close-out decision, status passed | 2026-12-03 | ba8dd19 | [261203-5xx-54-3-verification-record-d-16-sign-off-a](./quick/261203-5xx-54-3-verification-record-d-16-sign-off-a/) |
| 261207-pj1 | Close 54.6 D-01 gap: widen strip_recommendation markers (operator fix note) | 2026-12-07 | abcabb4 | [261207-pj1-close-54-6-d-01-gap-widen-strip-recommen](./quick/261207-pj1-close-54-6-d-01-gap-widen-strip-recommen/) |
| 261207-rpd | Jev-only stripper: strip only (recommended...) parentheticals; revert abcabb4 widening; amend D-01 rules 1-2 | 2026-12-07 | 2f13458 | [261207-rpd-jev-only-stripper-strip-only-recommended](./quick/261207-rpd-jev-only-stripper-strip-only-recommended/) |
| 261209-d20 | Record operator decisions of 2026-12-09 in the 54.7 verification and validation reports; re-verify (human_needed) | 2026-12-09 | ea77736 | [261209-d20-record-operator-decisions-2026-12-09-in-](./quick/261209-d20-record-operator-decisions-2026-12-09-in-/) |

## Decisions

| Date | Decision |
|---|---|
| 2026-09-05 | **46-03: `devflow stop` now takes its project root as a positional, and the empty-root premise the plan was built on turned out to be wrong.** `Command::Stop` gained `project: PathBuf` with `#[arg(default_value = ".")]`, and the dispatch arm resolves `root.unwrap_or(project)` — no `conflicts_with` (it would make the both-supplied case an ERROR, which D-12 forbids) and no `overrides_with` (it relates a repeated flag to itself, not a flag to a positional); either would also change `--help`. The arm's old `unwrap_or_else(|| PathBuf::from("."))` was DELETED so the positional's own default is the single source, which is what makes the shape identical to `Resume`/`Status` rather than merely similar. `project_root` was NOT touched: D-13 is a routing fix, and changing that function would alter every root-resolving subcommand. **EDGE measured, and it OVERTURNED the plan's prediction:** the plan expected both empty spellings to reach `project_root` and render `project path does not exist: ` with an invisible value, and filed that illegibility as an UNRESOLVED gap. Measured, clap refuses an empty value at the PARSER for both — exit 2, `a value is required for '[PROJECT]'` / `'--root <ROOT>'` — so `project_root` is never reached and the refusal already names the offending argument, which is what D-13 asks for. The gap as *described* is vacuous for empty arguments; the underlying `project_root` weakness is untouched and no claim is made that D-13 covers it. Post-fix behaviour was measured by proxy against `status` (identical field shape) BEFORE the fix existed, then re-measured directly on `stop` after. Precedence proven in BOTH orderings — one direction alone is equally consistent with the positional silently winning. D-12 control holds: all nine pre-existing `stop --root` call sites pass unedited (the whole-plan diff of `stop_e2e.rs` removes exactly two lines, both doc-comment lines of the widened help test; `reap_strays_e2e.rs` untouched). Purely additive — nothing migrated, no breaking change. `evidence` and `gate sweep` deliberately NOT converged, per Deferred Ideas. |
| 2026-09-05 | **46-02: `base_branch` validation now asks git for a REF, not for a revision.** `ensure_base_is_a_local_branch` used `git rev-parse --verify` — a revision *parser* — as a ref existence check, so revision suffix syntax surviving the `refs/heads/` prefix was accepted: `workspace/example~1`, `develop@{0}` and `develop^{}` all exited 0 (re-measured this session under git 2.55.0, with negative controls). Replaced by two ORDERED calls on one shared `refs/heads/{base}` binding: `show-ref --verify --quiet` alone decides accept-versus-reject, then `check-ref-format` runs only on an already-decided refusal to choose which of two messages to emit (D-07/D-08). Order is load-bearing — `check-ref-format` exits 0 for a well-formed name that does not exist, so reversing them would decide nothing. The `unwrap_or` defaults deliberately differ: existence fails CLOSED (`false`, unchanged behaviour for an unspawnable git), the classifier fails OPEN toward the pre-existing message (`true`) so a git that cannot run never emits a malformed claim it has no evidence for. The raw `base` reaches neither call — it is option-shaped for a value starting with `-`. Ref-name validity is delegated wholly to git's plumbing; a hand-rolled denylist was prohibited because it drifts from git's own rules. **EDGE measured, not predicted:** an empty base yields `refs/heads/`, on which both probes exit 1, so it lands in the malformed arm — matching the plan's prediction. **R-01 remains OPEN and is explicitly not closed:** the validator qualifies `refs/heads/{base}` while `devflow-core`'s `worktree::add` forwards the RAW value to `git worktree add`, so a value that is both a legal ref name and a revision expression (`@`) still validates here and forks from elsewhere. Test extended in place per D-10 rather than duplicated; each RED arm was observed failing individually rather than inferred, and one broken probe (an escaping error that produced non-compiling Rust and therefore silent empty output) was caught and re-run rather than read as a pass. |
| 2026-07-23 | **Phase 20 executed on `feat/phase-20-release-correctness-operator-control` via parallel worktrees, not the #683 sequential degrade.** HEAD was 11 planning-only commits ahead of `origin/develop`, tripping the auto-degrade; operator chose to set `worktree.baseRef:"head"` and branch properly rather than commit straight onto `develop` (per the standing git-flow preference). Wave 1 (20-01+20-02, disjoint files) ran genuinely parallel; waves 2-4 were single-plan by DAG construction (20-03→20-04→20-05 share `main.rs`). Code review found 2 blockers (CR-01 version-read/comment asymmetry, CR-02 a genuine cross-plan regression where `cleanup` never learned 20c's `state.stopped`) + 3 warnings — operator chose to fix all 5 inline (11 new regression tests) rather than ship-then-backlog, since the branch wasn't merged yet. PR #20 opened `feat/... → develop`, CI green (8/8 checks, both named ex-flaky fixtures pass). Phase marked complete via `/gsd-verify-work 20` after live-verifying the ssh-signing UAT item against the real operator ssh-agent (4 states) and confirming CI-on-branch sign-off from PR #20's logs. `/gsd-secure-phase 20` ran State B (18 threats built from all 5 plans' `<threat_model>` blocks, 0 open, L1 short-circuit) since `workflow.security_enforcement=true` gated completion. **Milestone-boundary bug caught and corrected:** `phase.complete`'s next-phase detection picked up backlog heading `999.1` (Hermes Support) as if it were the next sequential phase — STATE.md's `current_phase`/`status` were corrected back to reflect that the v2.0.0 milestone (Phase 11-20) is 100% complete (`progress.percent: 100`, 9/9 phases) and awaiting an explicit `/gsd-complete-milestone` decision, not auto-continuation into a backlog item. PROJECT.md was also 3 phases stale (still described Phase 18 as "Hermes Support," which was rescoped away 2026-07-20) — evolved through Phases 18/19/20 in the same pass. INF-01 (signing-key inline-classification, Info-severity) deferred to backlog `999.27`/Linear DEN-52 rather than blocking the fix pass. |
| 2026-07-20 | **18-01: `cargo test -p devflow --lib` does not work on this crate — corrected in verification, not source.** 18-01-PLAN.md's own `<verify>`/`<acceptance_criteria>` blocks (and 18-RESEARCH.md's Validation Architecture table) specify `cargo test -p devflow --lib <name>`, but `devflow` (the `devflow-cli` package) is binary-only (no `[lib]` target), so `--lib` hard-errors (`no library targets found`, exit 101) rather than filtering tests. Used the working equivalent, `cargo test -p devflow <name>` (no `--lib`), for all verification in this plan and going forward. Flag this in future 18-0N plans' verify blocks so the same false-error isn't hit again. |
| 2026-07-20 | **18-01: two-task pure-core/wiring split requires staged `#[allow(dead_code)]` on a binary-only crate.** `crates/devflow-cli` has no `[lib]` target, so `cargo clippy --workspace --all-targets -- -D warnings` compiles the plain `bin` target *without* `#[cfg(test)]` — unit-test-only usage of a not-yet-wired item does not satisfy that build's dead-code check. Task 1 (pure `reconcile_phase` core) added `#[allow(dead_code)]` to its new items with a comment naming the exact commit that removes them; Task 2 removed every one once `doctor()` became the real caller. Verified clean independently after each commit (not just at the end). Pattern to reuse for any future plan that splits a pure-core commit from its wiring commit in this crate. |
| 2026-07-20 | **17-REVIEW.md WR backlog triaged to completion; four fixed, five backlogged, one annotated.** The 2026-07-20 Phase 18 restructure flagged WR-01/02/03/04/07/08/09/10/11 as never triaged into the roadmap. All were re-verified against HEAD rather than trusted from the review text (the WR-06 lesson). **Fixed immediately in `234f080`** as one quality-gate-integrity bundle: WR-10 (`devflow test` ran the narrow `cargo clippy -- -D warnings`, which does not compile test targets — a live false-green generator directly in Phase 18's path, since that phase adds substantial `#[cfg(test)]` code), WR-08 (no regression guard on clippy scope in either workflow; added guards over both workflow files plus `devflow test`, each RED-proven by reverting to the narrow form and confirming the intended diagnostic), WR-07 (no job timeouts — sharper after `f25c670` enabled all-branch CI, since a hung `build_provenance` would burn GitHub's 6-hour default), WR-09 (`CONTRIBUTING.md` still advertised the narrow clippy form). **Backlogged:** WR-01+WR-02 → `999.10` (grouped — WR-02 puts the developer's home path and OS username in `events.jsonl`, WR-01 commits it into the *user's* repo; highest severity of the batch since blast radius extends to other people's repositories, and Phase 18 fixes neither, citing WR-02 only as a prevention constraint), WR-03 → `999.11` (`--allow-empty` commits rather than skips, so a terminal-batch retry can tag a release on an empty commit), WR-04 → `999.12` (coverage debt on a deliberate trade). **Annotated in place:** WR-05 — `17-VERIFICATION.md`'s "at current HEAD" claim is scoped to `f5c399a` and does not cover 17-13's three commits; corrected with a scope note rather than re-running verification on a closed, shipped, merged phase, since 17-13's substance is independently confirmed by RED-proven regression tests and the Phase 18 research pass. **Already closed before triage:** WR-06 (by the roadmap restructure), WR-11 (is Phase 18's 18d). WR-04 was deliberately NOT folded into plan 18-05 despite touching the same file — 18-05 had passed the plan-checker clean, and growing a verified plan with adjacent debt is the scope-creep pattern that made prior phases balloon. |
| 2026-07-20 | **Phase 18 reprioritized to Dogfood Reliability Hardening; fixed Phase 19 eliminated in favor of a backlog:** operator call — dogfooding has repeatedly surfaced legitimate functional bugs that tax every subsequent run, so pipeline-self-correctness work (18a–18g, was 18d/18e + 19a/19d/19g/19k/19l) takes Phase 18's slot ahead of Hermes. Auditing the move surfaced two stale-documentation bugs of its own: 19e and 19f were already closed by 17-13 (`12b5b98`, `e421ebd` — RED-proven regression tests exist) but ROADMAP.md still described them as open; `17-REVIEW.md` WR-06 had already flagged this. Not carried forward. 19i was already resolved (`96411eb`/`40dade3`) before this restructure. Rather than open a new fixed Phase 19, the remaining real-but-lower-priority items (Hermes, 19b, 19c, 19h, 19j) moved to a GSD-native 999.x backlog (`## Backlog` in ROADMAP.md, `/gsd-review-backlog` to promote) — every prior phase renumbering in this project's history exists because "the next phase" kept absorbing newly-discovered work; the backlog gives that work a home that isn't a phase number. Dir renames: `18-hermes-support` → `999.1-hermes-support`; new `18-dogfood-reliability-hardening`, `999.2-phase-process-tracking-model`, `999.3-cli-operator-discoverability`, `999.4-version-tag-contention-concurrent-ship`, `999.5-changelog-placeholder-content`. `17-REVIEW.md`'s WR-07 (build_provenance test flake, no CI job timeout) and WR-01/02/03/04/08/09/10/11 were noticed during this audit but not triaged here — flagged for a follow-up review pass, not assumed resolved or added to the backlog sight-unseen. |
| 2026-07-18 | **Phase 17 scoped to four units; P5/P6 deferred to Phase 18:** source verification against final HEAD resolved decision-gate Q2 — `Unknown` auto-advance is not an edge case but an explicit design choice (`main.rs:854` classifies only `Failed \| RateLimited` as failure; `main.rs:871`'s comment states "Success (or Unknown — advance…)"). It is also broader than the retrospective recorded: `evaluate_layer3` (`agent_result.rs:610-620`) returns `Unknown` for the zero-commit "agent process gone, no commits" case too, so a vanished agent that did nothing advances Code→Validate. Two retrospective assumptions corrected: `devflow doctor` already exists but is project-blind (`_project_root` unused), and `RateLimited` is already typed — the missing outcomes are `resource_killed` (exit 137, absent workspace-wide) and `agent_unavailable`. Provenance has no foundation at all (no `build.rs`, no `vergen`; `workflow_started` carries only agent/mode/worktree). Phase 17 keeps 17a `Unknown` non-advance, 17b typed outcomes + retry policy, 17c preflight gate, 17d build provenance. Q4 answered: focused Phase 17 repair, **not** a Phase 16 remediation — only 17d traces to the proven Phase 16 defect; the rest is capability Phase 16 never claimed. Deferred to Phase 18 as 18d/18e: doctor reconciliation (forensic tooling, depends on 17b+17d) and the WR-03 test fix (test-only debt). Q3 (universal vs. adapter-specific preflight checks) remains open for discuss-phase. |
| 2026-07-17 | **New Phase 16 (Pipeline Reliability Hardening) inserted, Hermes Support renumbered 16→17:** dogfooding Phase 15 through DevFlow itself surfaced real pipeline gaps — two Code-stage false positives on the crates.io publish plan (Layer-2 commit-count heuristic once, an incorrect agent self-report once) and four consecutive Ship-review failures on distinct legitimate findings (leaked telemetry, incomplete gitignore fix, CI job that couldn't fail loud, a doc/behavior mismatch) that a single-pass standard-depth reviewer caught one at a time instead of together. Dir renamed `16-hermes-support` → `17-hermes-support`; new `16-pipeline-reliability-hardening` (neither had plans yet). |
| 2026-07-18 | **New Phase 17 (Pipeline Dogfood Follow-Up) inserted, Hermes Support renumbered 17→18:** Phase 16 execution evidence may show a failed Merge followed by VersionBump, BranchCleanup, and `workflow_finished`, contradicting the phase's fail-closed terminal contract. The Phase 17 spike captures this required final-HEAD reproduction plus outcome classification, preflight readiness, state/event reconciliation, and WR-03 test stabilization. Dir renamed `17-hermes-support` → `18-hermes-support`; Hermes remains scoped and blocked on the decision gate. |
| 2026-07-16 | **Phase 15 rescoped dogfood-first:** operator priority is a fully functional MVP for dogfooding. The MVP engine is done (13 + 14); the remaining friction is operational: gate responses required hand-writing `.devflow/gates/NN-stage.response.json`, and no accurate operator reference exists. Phase 15 now leads with 15a Dogfood Enablement (`devflow gate` list/approve/reject, OPERATIONS.md, plus pulled-forward accuracy items: `.devflow.yaml` decoy removal, IN-01 lib.rs rustdoc, `--help` snapshot test); 15b OSS packaging follows and is to be executed through DevFlow itself as the first post-MVP dogfood run. Antigravity adapter (old 15c) deferred to unscheduled backlog — serves neither priority. Phase 14 was merged to develop (431c743) before this rescope. |
| 2026-07-16 | **Phase 14 post-ship code review + fixes:** independent high-effort review (8 finder angles, 1-vote verification) found 10 issues — 2 critical (recover --clean wiped live sibling phases; checkout-lock timeout ran hooks unserialized), 7 warning, 1 info — all documented in `14-REVIEW.md` and resolved in `14-REVIEW-FIX.md` (7 fixed, 2 mitigated, 1 accepted-by-design). Notable policy calls: `recover --clean` now sweeps stale phases only with `--phase N` as the explicit escape hatch; a checkout-lock timeout skips the hook batch rather than ever mutating the checkout unserialized (`DEVFLOW_CHECKOUT_LOCK_TIMEOUT_SECS` tunable); agent binaries are preflighted before any monitor spawns. |
| 2026-07-16 | **Phase 14 complete — CR-03 closed:** per-phase `state-{NN}.json` + `advance --phase N` threaded from the monitor at spawn time (no shared singleton, pre-lock read deleted), two-level locking (per-phase advance lock + seconds-scale `lock-project` around all primary-checkout git mutation), per-phase `cron-instructions-{NN}.json`, sequentagent behind a no-advance monitor holding its phase lock (sync `launch_agent`/`capture_agent_output` deleted), `events.jsonl` schema v1, `devflow logs [--follow]`, multi-phase `status`/`recover`. Legacy `state.json`/`cron-instructions.json` migrate/read-compat on first touch. Checkout-lock acquisition in the hook path is fail-soft (warn + proceed unserialized after 120s) — a wedged sibling must not abort an advance; integrate paths fail hard instead. Validated: 252 tests, clippy/fmt clean, live two-phase e2e with both Ship gates open concurrently and both version-bump tags landing. |
| 2026-07-16 | **Phase 14 split — Hermes work (14c–e) moved to new Phase 16:** the 2026-07-14 move of Hermes into 14 was a workload-balance call made before CR-03 was deferred there (2026-07-15), which made 14 the heaviest phase instead of the slimmest. Phase 14 is now Parallel Safety + Observability, ordered 14a (CR-03) → 14b (capture_agent_output sync-path) → 14c (observability) because per-phase state files dictate what `status`/`logs`/`events.jsonl` enumerate — building observability first would mean rebuilding it. Phase 16 (Hermes Support) sits after Phase 15 so personal-infrastructure work doesn't gate OSS readiness; it depends on 14's `events.jsonl` and 13's notify hook. Dir renamed: `14-observability-hermes` → `14-parallel-safety-observability`; new `16-hermes-support` (neither 14 nor 16 had plans yet). |
| 2026-07-15 | **CR-03 follow-up deferred to Phase 14:** per-phase locks are correct, but `state.json` and main-checkout git ops stayed project-global, so `devflow parallel` remains unsafe. Fix shape (per-phase state files, phase-threaded monitor advance, coarse lock for checkout mutations) + acceptance criteria in `milestones/v2.0.0-phases/13-mvp-core-loop/13-DEFERRED-CR-03.md`. |
| 2026-06-19 | **v2.0.0 architecture:** DevFlow is a GSD-native execution engine with gate file protocol. Two modes (full auto, supervise). State machine: Define→Plan→Code→Validate→Ship. All skip logic removed. Conventional commits permanently deprecated. |
| 2026-06-19 | **Versioning:** Hybrid Git-Based SemVer. MAJOR from project version file. MINOR = git tag count. PATCH = commit count since last minor tag. Zero human decisions per release. |
| 2026-06-19 | **Config eliminated:** No `.devflow.yaml` needed. Hardcode git-flow (main/develop/feature/), auto-detect version file, CLI flag for mode. |
| 2026-06-19 | **Hermes Plugin (Phase 13):** First-class DevFlow session mode — prevents prompt confusion, handles gate responses, surfaces state. |
| 2026-06-19 | **Phase reorganization:** Phase 10 shipped. Phase 11 refactors architecture. Bootstrap pushed to Phase 12. OSS + Hermes plugin to Phase 13. |
| 2026-06-19 | Phase 11: Git-flow — `devflow finish` (feature→develop), `devflow release` (release→main+tag), guard rails (`git_flow.enforce`). Merged into new Ship stage. |
| 2026-06-17 | Use GSD for project management going forward |
| 2026-07-08 | External code review (verified against codebase before scoping): confirmed README/ARCHITECTURE describe the pre-Phase-11 product, agent prompts are hardcoded to GSD slash commands, completion protocol conflates "stage ran" with "stage verdict," and defaults (7-day silent gate timeout, worktree opt-in with permission bypass always on) favor a personal setup over general use. Routed to Phase 13 (docs accuracy) and new Phase 14 (reliability/observability). |
| 2026-07-08 | **Reconsidering "Config eliminated" (2026-06-19):** open to reintroducing a `devflow.toml` (agent-agnostic stage/command templates, branch model) per review feedback, but deliberately **shelved** — not part of Phase 13 or 14. Revisit as its own phase when picked up. |
| 2026-07-14 | **Hermes support moved 15 → 14:** all Hermes work (HermesAgent adapter, skill-file rewrite, Hermes plugin) moved from Phase 15 to Phase 14 (retitled "Observability + Hermes Support"). Rationale: workload balance (14 was the slimmest phase) and synergy — the plugin's gate watcher and status display consume 14's `events.jsonl` and 13's notify hook, so building them in the same phase removes a cross-phase integration seam. Phase 15 retitled "OSS Readiness"; keeps Antigravity adapter, docs, dev container, contributing, crates.io publish. Dirs renamed: `14-reliability-observability-hardening` → `14-observability-hermes`, `15-oss-hermes-plugin` → `15-oss-readiness` (neither had plans yet). |
| 2026-07-14 | **MVP restructure:** priority shifted to getting the core loop (Define→Plan→Code→Validate→Ship) working end-to-end so DevFlow can be dogfooded on real projects again. Operator-confirmed scope: agents = Claude + Codex (Hermes/Antigravity deferred); gates answered via pluggable notify hook (ntfy/desktop), not terminal babysitting or Hermes plugin; MVP includes the automated Ship stage. Phase 13 repurposed as **MVP Core Loop** — claims the previously unclaimed `ship.rs` GSD-native rewrite (11h-1…4) and absorbs old-14's verdict-vs-ran split, native envelope parsing, WR-11 silent-halt fix, notify hook + configurable gate timeout, and worktree-by-default; exit criterion is a real dogfood run incl. the Full-Ship verification left BLOCKED in 12-12. Old Phase 13 (OSS + Hermes plugin) renumbered to **Phase 15** unchanged (+ actual crates.io publish). Phase 14 rescoped to pure observability (`logs`/`events.jsonl`/`status`) and now claims the previously unclaimed `capture_agent_output()` sync-path decision — both flagged-unclaimed items from the 2026-07-08 audit are now assigned. |
| 2026-07-08 | **Phase 11 closeout audit:** reviewed `11-REVIEW.md`/`11-VALIDATION.md`/`11r-VALIDATION.md`. All 5 CRITICAL findings confirmed fixed and verified. All 11 WARNING + 5 INFO findings confirmed still open in current code (spot-checked directly, none touched since Phase 11 shipped) — these were explicitly deferred to Phase 12 by `11r-CONTEXT.md` and are now scoped there (12d/12e), plus 9 untested orchestration paths (12f) and 4 never-executed manual verifications (12g) from `11-VALIDATION.md`. Two items routed to their overlapping phase instead of 12: WR-11 → Phase 14, IN-01 → Phase 13. Two items (`ship.rs` GSD-native rewrite, `capture_agent_output()` sync-path decision) remain **unclaimed by any phase** — flagged in Phase 12 CONTEXT.md, not assigned. |

- [Phase 12]: 12-09: added advance()/Ship-finish and Validate-threshold/abort terminal-path tests to close the last two 12f unit-test gaps
- [Phase 12-10]: widened shell_quote's safe set additively, documented parse_rfc3339ish's timezone-safe second-restoration, and closed the negative-UTC-offset test gap (WR-05, WR-08, 12f)
- [Phase 12]: 12-11: renamed Agent enum -> AgentKind (deleting the AgentKind=Agent alias) and adapter trait Agent -> AgentAdapter workspace-wide; removed dead State.agent_result/agent_stdout_path fields (IN-02, IN-03 closed)
- [Phase 12]: 12-12: manual-verified live Hermes gate round-trip, real Claude CLI launch+capture, and DocsUpdate fail-soft WARN visibility against the real compiled devflow binary; Full-Ship workflow recorded BLOCKED on out-of-scope ship.rs rewrite. Phase 12 (12/12 plans) complete.
- [Phase 13]: 13-01: split loop_back_to_code into prepare_loop_back_to_code (pure state mutation) + launch_stage so ReviewFailed dispatch is unit-testable without spawning the real configured agent CLI
- [Phase 13]: 13-01: non_validate_failure_fires_gate_and_hook asserts notify-hook-fired + a pure should_gate() check rather than the exact env value, since DEVFLOW_GATE_NOTIFY_CMD is process-global and races other concurrently-running gate tests
- [Phase 13]: 13-02: Made no-ship-on-Critical MANDATORY in the Ship prompt (not just review-first sequencing) so a headless run never reaches /gsd-ship's interactive optional_review step
- [Phase 13]: 13-02: Adopted the review: reason-string prefix convention (trim + case-fold) for ReviewFailed instead of a new AgentStatus enum variant, to avoid a serde-format break
- [Phase 13]: 13-03: is_error checked before DEVFLOW_RESULT marker in evaluate_layer1, so a Claude envelope's is_error: true always overrides a stale success marker
- [Phase 13]: 13-03: Codex turn.completed returns None (defers), never Success -- a marker-less turn cannot silently advance a stage
- [Phase 13]: 13-03: Layer 2 commit gate uses explicit matches!(stage, Stage::Plan | Stage::Code), not is_agent_stage(), since is_agent_stage() also includes Define
- [Phase 13]: 13-04: Retained --worktree as a hidden deprecated no-op alias for one release instead of removing it, per cross-AI review consensus (#6)
- [Phase 13]: 13-04: Computed effective worktree flag as !no_worktree in the Start match arm, leaving start()'s internal signature and parallel()/sequentagent() call sites unchanged
- [Phase 13]: 13-05: Verdict deserializer uses exact-case matching (not case-folding) per the plan's explicit fail-safe test contract.
- [Phase 13]: 13-05: Excluded Stage::Validate from the generic single-command-template prompt test (renamed it) since Validate now has its own dedicated verdict-requiring prompt, mirroring Ship's existing special-case exclusion.
- [Phase 15]: 15-01: SECURITY.md Supported Versions (v1.0.0+) already covers Cargo.toml 1.2.0 — left unchanged; DEPENDENCIES.md's "Required for Shipping" header also dropped the phantom `devflow ship` command (alongside the plan-flagged `devflow confirm`) in favor of the real gate-driven Ship flow (`devflow gate approve <phase> --stage ship`)
- [Phase 15]: 15-02: ARCHITECTURE.md full rewrite also corrected the Agent model (trait renamed `Agent`->`AgentAdapter` in 12-11; prompts are per-stage via `prompt.rs::stage_prompt`, not one shared template) and Completion evaluation's Layer 2 commit gate (scoped to Plan/Code only, not every stage) — both classified "already accurate" by 15-PATTERNS.md but found stale on direct source verification; CONTRIBUTING.md's "Adding a New Agent" section left untouched (out of files_modified scope) despite already duplicating the checklist inline with the stale trait name — flagged for a future cleanup
- [Phase 15]: 15-03: Verified devcontainer base image tag live against registry (2.0.13-1-bookworm, not stale illustrative 1-1-bookworm) and pinned devcontainers/ci action to @v0.3; CODE_OF_CONDUCT.md spot-checked and left unmodified (contact wording current)
- [Phase 15]: 15-04: Sourced canonical Apache-2.0 body from an already-vendored copy in the local Cargo registry cache (byte-diffed) after an initial from-memory reconstruction was self-caught with garbled Section 8/9 text; kept dual license per plan's locked resolution
- [Phase 16]: 16-01: absent feature branches are treated as already merged so terminal retries are safe after feature_finish deletes the branch
- [Phase 16]: 16-01: merge_result telemetry separates actual merge effects from successful no-op hook execution
- [Phase 17]: 17-01: typed-outcome taxonomy + fail-closed policy table — ResourceKilled/AgentUnavailable, as_wire_str(), outcome_policy::decide_action, State.infra_failures/MAX_INFRA_FAILURES
- [Phase 17]: 17-02: first workspace build.rs — resolves git-common-dir via `git rev-parse --git-common-dir` from CARGO_MANIFEST_DIR (not a relative `.git/HEAD`) and emits absolute rerun-if-changed paths for HEAD/refs/packed-refs; DEVFLOW_BUILD_COMMIT/DIRTY/TIMESTAMP via cargo:rustc-env, degrading gracefully with no git
- [Phase 17]: 17-03: evaluate_layer3 zero-commit/no-declaration reclassified Unknown->Failed (D-02/D-03 case 3, human review flag); commits-present stays Unknown for Plan 04's gate. evaluate_layer0 now runs every stage (not just Code) and returns affirmative Success when all approved declared probes pass even at zero commits; PLAN discovery now reads project_root while probe execution keeps execution_root (fixes a worktree PLAN-removed false veto pre-existing since 16-01).
- [Phase 17]: 17-04: advance() dispatches exhaustively on outcome_policy::decide_action (Unknown/Failed/RateLimited/ResourceKilled/AgentUnavailable each gate/resume/abort, never silently advance); GateInfra path (handle_infra_outcome) bumps infra_failures on every stage incl. Validate/Ship, never consecutive_failures; new devflow resume --phase N relaunches saved state (no State::new/branch/worktree reset) as the safe rate-limit auto-resume target; advance_evaluated now emits decided_by_layer + AgentStatus::as_wire_str()
- [Phase 17]: 17-05: preflight_interactivity_check scoped to AgentKind::Codex only (not every adapter) — a blanket check broke 3 passing start() integration tests since Claude/OpenCode complete Define headlessly; launch_stage signature changed to &mut State so run_preflight/enforce_build_staleness can drive run_gate
- [Phase 17]: 17-06: infra_failures reset scoped to transition() (forward-stage-transition path) only, not gate-driven retry branches — MAX_INFRA_FAILURES bounds a stuck loop across forward progress, not every same-stage retry
- [Phase 17]: 17-08: run_preflight returns Result<bool, CliError> to disambiguate 'preflight passed' from 'a resolved gate already relaunched everything' (CR-01 double-agent-spawn fix, GAP-1 closed, nyquist_compliant: true); regression tests inject a Cell<bool> FailOnceAdapter directly into run_preflight and stub PATH under ENV_MUTEX so a real, completing launch_stage never risks spawning a real agent CLI
- [Phase 17]: 17-09: GAP-2 (concurrent_ship_advances_finish_both_phases_independently unbounded wedge) resolved test-level: DEVFLOW_GATE_TIMEOUT_SECS bounded to 2s under ENV_MUTEX for the reopened loser gate's poll only, 7-day production default untouched. RED reproduced the hang under 120s external timeout; debug instrumentation caught both phases computing the identical version tag ~1.8ms apart, proving the checkout lock occasionally fails to fully serialize the two threads' terminal hooks -- recorded as an explicit OUT-OF-SCOPE product-level version-tag contention question for future ship/version-bump concurrency work, not fixed here. 25 consecutive isolated runs: 0 hangs, 9 hit the race and resolved via the bounded path.
- [Phase 17]: 17-11: CR-02 resolved -- build.rs always reruns via an unfingerprintable sentinel, DEVFLOW_BUILD_TIMESTAMP removed entirely, staleness's second signal replaced by a (build_dirty, tree_has_modified_build_inputs) decision table (Stale when built clean and now dirty; Indeterminate, never blocking, when built dirty and still dirty)
- [Phase 17]: 17-12: WR-04 resolved -- ChangelogAppend reordered strictly after VersionBump in hooks_after_ship() (removed from the Validate->Ship transition), reads version::read_version (new, git-free) instead of compute_version to avoid deriving a version one higher than the tag VersionBump just cut, and commits its own write via a new GitFlow::commit_path; version_bump had the identical uncommitted-write defect on its own version-file write and is fixed the same way
- [Phase 17]: 17-13: GAP-6/GAP-7 closed via write_version remainder-preservation fix and HookContext.shipped_version threading; row 12 restored to green
- [Phase 18]: 18-01: 18a doctor project-aware reconciliation -- pure PhaseFacts/PhaseFinding/reconcile_phase core (5 named checks: gate-pending-without-gate, orphan-gate, dead-agent, stage/event drift, missing branch) wired into doctor()'s text and --json output via collect_phase_facts/render_reconciliation; proven read-only by a twice-run fixture asserting state-file size/mtime and events.jsonl line count are unchanged
- [Phase 18]: 18-02: WR-03 test stabilization -- `parallel_creates_two_worktrees_and_spawns_two_monitors` asserts each stdout capture inside its own `wait_for` window (mirrors `wait_for_pid`'s already-fixed archive-timing pattern); plan's literal combined-assertion instruction was itself racy (25x loop reproduced it at run 15/25), corrected to interleaved per-wait assertions matching the plan's own must_haves.truths
- [Phase 18]: 18-03: monitor liveness (18b) — State.monitor_pid persisted at spawn (launch_stage re-saves after spawn_monitor, since transition() saves before launch_stage runs), pure liveness() predicate (None-first match so an unrecorded monitor can never render Stuck) shared verbatim by devflow status's new monitor row and doctor's new check_dead_monitor finding, spliced into reconcile_phase immediately after check_dead_agent per 18-01's extend-not-reorder contract. Manually verified end-to-end against a synthetic dead-monitor fixture: status prints stuck — needs devflow resume, doctor prints a matching finding with a devflow resume --phase N repair, neither leaks a filesystem path or username (WR-02 class).
- [Phase 18]: 18-04: transition_resets_consecutive_failures added as a pure mode.rs predicate (not a Mode method) resolving Open Question 1 -- false only for (Code, Validate), making MAX_CONSECUTIVE_FAILURES reachable; infra_failures' unconditional reset is untouched (transition_resets_infra_failures passes byte-for-byte unchanged); handle_validate_outcome's increment switched to saturating_add to close the overflow-wrap reintroduction risk
- [Phase 18]: 18-05: classify_validate_outcome checks Some(Verdict::Pass) first (ordinary Validate verdict:pass still advances directly, unchanged from pre-18e); the combined 18d+18e test is one #[test] fn calling two ~30-line helpers to satisfy both the exact-name acceptance criterion and the function-length convention; ValidateOutcome::Ambiguous's final match arm is unreachable!() rather than silently folded into Failed, since forced=true always returns via the gate branch above
- [Phase 18]: 18-06: enforce_build_staleness derives execution_root = state.worktree_path.unwrap_or(project_root); is_self_dogfood_workspace stays project_root-scoped (Assumption A3)
- [Phase 18]: 18-07: launch_stage split into launch_stage (resolution + run_preflight guard) + launch_stage_inner (everything after); run_preflight's Advance arm calls launch_stage_inner directly (skip), LoopBack still calls full launch_stage (re-check), either bounded by persisted State.preflight_retries / mode::MAX_PREFLIGHT_RETRIES=3 checked before any new gate is written; counter resets to 0 (persisted) on preflight pass and human Advance. Phase 18 (18a-18g) complete.
- [Phase 18]: 18-07: AlwaysFailAdapter cannot reproduce a preflight failure that survives a relaunch (launch_stage always re-resolves the REAL production adapter via agents::adapter_for, discarding whatever was passed into the outer run_preflight call) -- used preflight_interactivity_check (a pure function of state) as the deterministic wedge-reproduction trigger for the three new tests instead; verified empirically both ways (unfixed code + literal plan setup = no observable difference; unfixed code + interactivity-check setup = reproduces the exact documented wedge).
- [Phase 19]: 19-01: ensure_devflow_dir(dir) returns std::io::Result (not a crate error enum) so ? converts at all 7 sites across 6 error enums with zero signature churn; marker resolution walks dir.components() (not ancestors()) so relative .devflow-leaf paths resolve correctly
- [Phase 19]: 19-02: exe_path in workflow_started_payload redacted via .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) (WR-02); to_string_lossy (not to_str) keeps non-UTF-8 names as a string, preserving null as the distinct "could not resolve" signal; worktree field's own full-path exposure (T-19-09) left untouched and surfaced, not fixed, per D-15's scope
- [Phase 19]: 19-03: commit_path no longer passes --allow-empty, closing 19b/D-16 (a repeat call with unchanged content now creates zero commits, not a forced empty one); discovered mid-fix that git's "nothing to commit" message is on stdout not stderr, so the plan's literal reuse of git_raw's stderr-only error mapping could never surface it -- added a sibling git_raw_combined helper (stdout+stderr) used only by commit_path, leaving git_raw's own error-mapping branch and commit_all byte-identical; git_raw and git_raw_combined both pin LC_ALL=C/LANG=C (T-19-14); D-17 finding: commit_all's empty-commit behavior is not load-bearing (its only caller, docs_update, already treats a commit failure as non-fatal, and no test asserts a commit exists after it runs) -- commit_all left unmodified regardless
- [Phase 19]: 19-04: ai-change-acceptance project skill (D-19's 5 requirements + 4 rejection patterns) plus a CONTRIBUTING.md section, wired into /gsd-code-review per D-18; also fixed .gitignore's blanket .claude/ ignore (carved out !.claude/skills/**, mirroring the existing .codex/* pattern) since it would otherwise have silently prevented the new skill from ever being committed
- [Phase 19]: 19-06: no D-12 ENV_MUTEX finding — three consecutive cargo test -p devflow runs post-hoist stable, 0 failed each time
- [Phase 19]: 19-05: dogfood checkpoint for 19g approved on combined evidence — an in-session five-diff run (same agent authored and reviewed, so it could not prove isolated wiring by itself) plus an independently-spawned, context-isolated gsd-code-reviewer subagent that caught both anti-pattern shapes cold. Recorded gap for later triage: the isolated reviewer's generic judgment agreed but did not cite the ai-change-acceptance contract by name unless the dispatch explicitly loaded it — review-dispatch prompts should load the skill explicitly, and part of that wiring surface lives outside this repository.
- [Phase 19]: 19-07: staleness + preflight clusters extracted into staleness.rs/preflight.rs (shakedown run for the mechanical extraction procedure ahead of 19-08/19-09's larger clusters); 438/438 tests unchanged, every moved function diffs clean against the 19-06 baseline SHA modulo pub(crate); preflight <-> pipeline bidirectional call preserved as direct calls, not abstracted. Two findings recorded for 19-08/19-09: a wider-than-estimated pub(crate) surface (worktree_writable_roots, ensure_agent_binary, agent_program, phase_artifact_on_develop all needed it beyond the plan's run_preflight/launch_stage_inner estimate), and a bug in the plan's own literal name-set extraction command (`rg '::tests::' | sed 's/.*::tests:://'` silently drops main.rs's own top-level mod tests entries; corrected to `sed 's/.*:://'`).
- [Phase 19]: 19-08: pipeline state machine split into pipeline_launch.rs/pipeline_outcomes.rs/pipeline_gate.rs (D-06 seams A/B/C), main.rs down to 3,313 lines from phase-start 8,467; three-way module cycle preserved as direct pub(crate) calls, zero unexplained diffs against baseline
- [Phase 23]: 23-10 Task 4: operator authorized PROCEED against backlog 999.27 (-> phase 24), accepting both content preconditions (security artifact, no self-attested Ship claim) unmitigated rather than remedied — devflow's Define/Plan stages are designed to author an unplanned target's own plan set, so pre-resolving either precondition would remove the thing the acceptance run tests.
- [Phase 23]: 23-10: the real develop restore mechanism is a GitHub ruleset (develop-merge-or-squash, required_approving_review_count: 0), not the classic branch-protection API (which reported a contradictory value of 1) — determined by cross-checking against this repo's own PR history rather than trusting the first API response; force-push is refused categorically (no bypass_actors, current_user_can_bypass: never), real undo is a revert PR measured at ~2 minutes.
- [Phase 23]: Acceptance run (23-11): record valid, acceptance FAILED — target Phase 24 unreachable from develop at launch (orchestrator sequencing gap, not a DevFlow defect); recovery point not needed/not used
- [Phase 23]: Third precondition class named for future acceptance attempts: verify target phase ROADMAP entry is reachable from develop itself before devflow start, not just from the executing branch
- [Phase ?]: 23-13: Local develop is 0 ahead/120 behind origin/develop and is the ref commands.rs:146 actually consults for the reachability guard; fast-forward remedy named but deliberately deferred to 23-14 to preserve the evidence its re-measurement step is designed to catch.
- [Phase ?]: 23-13: Guard (23-12) merged to origin/develop via PR #32 (operator-performed, commit 0dad20d), rebuild proven diff-empty against origin/develop, binary refusal of an unreachable phase demonstrated at runtime in a throwaway clone (exit 1, 'is not reachable from'), phase 24 confirmed reachable from origin/develop.
- [Phase ?]: Fast-forwarded local develop to origin/develop in 23-14 Task 1 (pure fast-forward, 0 ahead/120 behind) rather than deferring a third time.
- [Phase ?]: Operator authorized 23-15's acceptance launch (PROCEED) against origin/develop 0dad20d, predicting version 1.8.2 while informed compute_version will actually produce ~1.11.339 — the mismatch is the accepted finding.
- [Phase ?]: Corrected the compute_version pre-run finding's stated root cause from a --candidates=10 truncation to git describe's nearest-tag-by-commit-distance heuristic colliding with the main/develop sync-merge topology (v1.4.0 and v1.8.1 are on divergent lineages).
- [Phase ?]: Operator verdict: 23-15 record valid, acceptance failed — behavioural acceptance criterion unmet; next step is a new gap-closure plan 23-16 with a develop-built binary
- [Phase ?]: Recovery-ref disposition: both origin refs retained; local pre-23-11 copy not restored per 23-FINDINGS SS B2a; pre-23-15 ref retained unused for 23-16
- [Phase ?]: 24-01: raw inline signingkey allowlist kept to exactly ssh- (D-03), not widened to ecdsa-/sk- as 20-REVIEW.md IN-01 had proposed
- [Phase ?]: 24-02: RED evidence captured via controlled git show/checkout HEAD -- file overwrite instead of git stash push/pop, since the target file was already committed (not locally modified) and stash pop in that state risks silently applying a sibling worktree's leftover WIP
- [Phase ?]: 24-02: derived redaction assertions from the generated key's own whitespace tokens (base64 body, comment) rather than only the whole blob, per D-08's whole-or-in-part requirement
- [Phase ?]: Plan 25-10 superseded (not re-run) — its 'structurally removed' premise was falsified by 25-CI-OBSERVATION.md
- [Phase ?]: Human declined to substitute CI-shape for local push-gate observation in 25e evidence — CI's Test job lacks the taskset pin and fmt->clippy->test ordering that produced the 2/2 reproduction; conditional pre-authorised approval of truth 7 applied instead
- [Phase ?]: Truth 7 (999.47/DEN-72) recorded as human-verified against 25-CI-TRIALS.md's 11-observation evidence, residuals stated — not upgraded to a closure claim; 25-VALIDATION.md rows 1-3 (25f) human-approved
- [Phase 45]: Accepted workspace_scoped staleness classification: narrow only DevFlow self-dogfood workspaces and preserve broad downstream detection.
- [Phase 46]: 46-01: CI gains an advisory Sequential 2-CPU check job; the pin is ADD-ALONGSIDE, devcontainer.yml's required job untouched (D-01)
- [Phase 46]: 46-01: the CPU pin has one definition site (scripts/lib/ci-cpus.sh), SOURCED by both the local gate and CI — never sed-extracted, which exits 0 on no match (D-03)
- [Phase 46]: 46-01: the 2-CPU pin makes the known PATH/ENV_MUTEX staleness race DETERMINISTIC (2/2) where phase 34 recorded it as a flake — deferred as D-46-01-A, blocks git push
- [Phase 46]: 46-04: a CI guard is a function over text driven by fixtures, not a `contains` search over the live file — a guard that can only run against the real workflow is only ever observed passing. — Two bypasses were demonstrated against the whole-file form (commented-out suite step; decoy job), and the commented-out case was replicated this session: the old guard reported `1 passed`, the new one reports `FAILED`.
- [Phase 46]: 46-04: a CI assertion's decision logic lives in a script that takes the measurements as arguments (scripts/assert-cpu-pin.sh), so its failing branch runs under cargo test rather than only on a runner that happens to disagree with itself. — C-03's finding was that no command in the repository could produce the failing outcome. `scripts/assert-cpu-pin.sh 0,1 4 4` now exits 1.
- [Phase 46]: 46-04: every conditional CI assertion prints the reason it skipped — a silent skip and a pass are indistinguishable in a job log. — The two skips (CPUS=all, and a host reporting 2 or fewer CPUs) are operator dispositions; making them silent would reintroduce C-03 in another shape.
- [Phase 46]: The bashism guard allow rule is CONTAINMENT, not ordering: a bashism is permitted only when it lies inside the single-quoted region a `bash -c '` opened. — Single quotes do not nest in POSIX shell, so the region boundary is unambiguous. Ordering accepts two bypasses the operator named: `bash -c ':'; echo "${PIPESTATUS[0]}"` (region already closed) and `bash -c "echo ${PIPESTATUS[0]}"` (double quotes open no region, outer shell expands first). Both are now fixtures and both fail.
- [Phase 46]: No CI corpus scan of tracked PLAN.md files was added; enforcement is the fixture suite cargo test already runs. — MEASURED: origin/develop tracks ZERO PLAN.md files (223 on this branch). A CI step scanning tracked plans would inspect nothing and report green on every develop PR - the same false-green class C-04 is about.
- [Phase 46]: Remove a process-global test hazard by relocating the window into a child process, not by serialising every possible victim around it (C-01). — d525f9a closed 47 of at least 78 exposures because it scanned only for DIRECT git spawns. A child process makes the emptied PATH invisible to siblings, so the hazard stops existing rather than needing a complete victim inventory.
- [Phase 46]: A child-process test assertion needs a four-part anti-vacuity check on the libtest summary; status.success() alone is a false green because a filter matching nothing exits 0. — Observed directly in negative control NC-B during 46-06 (child printed "test result: ok. 0 passed" and exited 0), not assumed from the CLAUDE.md note.
- [Phase 46]: 46-07: Empty PATH test windows run in child processes; no parent env_lock serialisation.
- [Phase 46]: 46-07: Reassert persisted baseline and streak after child save/load before Validate cycle 2.
- [Phase 46]: 46-07: Delete NoGitPath only after clippy dead-code failure proves no callers.
- [Phase 46]: Removed d525f9a direct-spawner locks only after child-process isolation eliminated all seven empty-PATH windows; preserved 81 pre-existing environment-mutation locks.
- [Phase 46]: Recorded three contended green runs as corroboration only: process isolation is the load-bearing C-01 argument, not a reliability-rate claim.
- [Phase 46]: Staged plan scanning reads the Git index blob only; there is no working-tree fallback.
- [Phase 46]: Cached staged-plan discovery uses ACMR destinations with NUL delimiters; deletions remain intentional zero-file scans.
- [Phase 47]: 47-01 Task 1 TDD split: all wiring (insta dep, hardened run_test, .gitignore, checklist, failing snapshot test) in the RED commit so dependency, CI change and checklist share one commit; the reviewed baseline alone is GREEN
- [Phase 47]: 47-01 gitignore guard uses git check-ignore --no-index with exact exit codes 0/1: without --no-index a TRACKED baseline reads not-ignored even under a *.snap rule (measured exit 1 without, 0 with)
- [Phase 47]: 47-01 run_test guard asserts exactly one env/cargo-first-word cargo test invocation line: a stale-banner mutation showed a presence check would pass while the running line lost env -u
- [Phase 47]: 47-01 gsd-core check tdd-red-evidence parses node TAP only and exits 0 even on INVALID_RED; cargo RED evidence was classified via a mechanical TAP transcription with a wrong-target control
- [Phase 47]: 47-02: fix_prompt consults code_policy_applies_to_fix_arm on every arm (not only FullExecute), so one helper decides policy delivery for both renderers and a widening of it is observable — Hard-coding the policy into the FullExecute match arm would pass the gate but make the D-08 widening demonstration vacuous
- [Phase 47]: 47-02: D-05 extraction held byte-identically (scratch render dump 11 sections, 0 removed lines); fallback not taken, no existing test edited — workflow_code_prompt output unchanged for all four Code arms; only claude-style FullExecute and fix_prompt FullExecute gained the policy
- [Phase 47]: 47-03: resume_launch_shape(phase, session_id) builds the resume instruction itself; relaunch_checkpoint_session keeps its own copy for the pre-spawn checkpoint_auto_decided event, pinned to argv[1] by a debug_assert — Returning the instruction as a third tuple element would put the call before the emit and fail the plan source-order criterion; passing it in would stop the delivery test exercising the real builder
- [Phase 47]: 47-03: GATE_RESOLUTION_RULE is defined once as a macro_rules literal spliced into CODE_STAGE_POLICY by concat!; the package-verification prohibition and carve-out section is pinned verbatim by a test-owned literal — concat! rejects a const name; a pin built from the constants under test would widen along with them
- [Phase 47]: 47-04: the six core D-15 baselines come from one test that walks every AgentKind through an exhaustive match chain and snapshots driver_for(kind).render_prompt, so a new AgentKind variant is a compile error until it is given a baseline — Same enumeration the D-07 test uses; an array literal is a manual list a new variant silently falls outside of. The four byte-identical claude-style baselines are deliberate: an adapter switching render style becomes a diff on its own file.
- [Phase 47]: 47-04: the turn_one_code_prompt / turn_two_resume_prompt snapshots live inside the_gate_rule_holds_in_both_delivered_turns, as two named files and never a joined string — Inside the test they snapshot the exact turn1/turn2 values the gate-rule and distinctness assertions already checked, so no second capture can drift from the first; a joined snapshot would reintroduce the composition D-03 rejects.
- [Phase 47]: 47-04: codex and pi baselines are rendered through their drivers rather than render_workflow_style with a fixed root; workflow_root() returns the literal string "$HOME/..." and never expands it, so the baselines are host-independent — Going through the drivers also catches a change to the workflow root of a driver; reading agents/mod.rs and agents/pi.rs shows no expansion, and the committed baselines carry the unexpanded $HOME token.
- [Phase 47]: 47-05: Kept Phase 49 at five criteria and delegated DECN-03's evidence standard to 47-PHASE49-OBSERVATION.md.
- [Phase 47]: 47-05: Recorded the four/two renderer split and filed 999.125/999.126; the declined adapter-independent-resume follow-on was not filed.
- [Phase 47]: 47-06: the result parser is unchanged — the policy's required decision reasoning goes above a last-line `DEVFLOW_RESULT`, per operator decision A1, and the parser's 4000-character tail boundary stays explicit (closes CR-01)
- [Phase 47]: 47-06: a resumed agent names the resolved gate in prose and must not copy the checkpoint declaration line; the resume prompt is pinned against the gate detector
- [Phase 47]: 47-07: worktree-guard fixture isolation is repository-local — the guard under test keeps its normal environment, and both environment carriers that outrank repository config are cleared at the script boundary
- [Phase 47]: close: the operator accepted three post-47-06 gate-detector review fixes (`bd7bd7c`, `ac3ee42`, `49bb324`) as a verification override; re-verification passed 39/39 before `phase.complete` ran
- [Phase 47]: transition: `phase.complete`'s own ROADMAP.md write (`4bb9504`) staled 47's verification, since ROADMAP.md is one of its covered files; the operator chose to leave it stale rather than re-verify (not durable across later ROADMAP.md writes), hand-correct the `## Progress` row `phase.complete` left at `5/5 | In Progress`, draft an upstream gsd-core issue, and re-verify once near milestone close
- [Phase 48]: CHKPT-01 predicates filter one fence-aware checkpoint declaration parser; human-action remains preflight-only.
- [Phase 48]: Closed fences are ignored; unclosed fence tails rescan unfenced so malformed plans cannot hide declarations.
- [Phase 48]: Child marker value is the exact module-qualified test name, and the guard requires a non-vacuous exact-test result.
- [Phase 48]: Driver fixtures supply PATH and configuration only through the spawned child Command.
- [Phase 48]: close: re-verification after 48-20 (executed by codex) passed 7/7; the operator ruled 2026-09-23 that 999.139 on `start` (corrupt state + dead agent + live monitor, reproduced live) is outside criterion 2, being 999.136's agent-exit → `advance` window. 48-20 review: 0 critical / 4 warnings (test-coverage and duplication), not fixed at close.
- [Phase 48]: close (PR #218): fixed 4 timing races that made the devflow-core suite flake in CI — lock coordination flock inherited by a forked child (bounded settle wait in `acquire`), `agent_running` counting a pid reaped mid-check as alive (NotFound now means gone), and two probe tests racing exec / the group kill. Operator chose fix-before-merge 2026-09-23. Evidence: 3/25 flaky full-suite runs before, 0/50 after; workspace 1451/0; fixed by hand (post-verification PR fixes, same shape as the phase's earlier review fixes), not via /gsd-quick.
- [Phase 49]: 49-11 closed on attempt-gate verdict=shipped attempt=3 (not the reply); attempt 3 ran a fix-branch binary (084625c) not yet on feature/phase-49; why attempt 3 followed attempt 2's shipped verdict is unrecorded — open for 49-12
- [Phase 49]: 49-12: VERIFY-01 written as met on attempt 3 (attempt gate verdict=shipped; committed copy positive 11/0, negative 5/0, pair 3/0); shipped binary is from unmerged fix-branch commit 084625c
- [Phase 49]: 49-12: DECN-03 outcome Followed (gate-derived from attempt 3 committed events/captures; claude only, D-15)
- [Phase 49]: 49-12: attempt 2's two sanitizer-refused captures omitted whole by operator decision 2026-10-08 (option A)
- [Phase 51]: 51-01: a refused failover handoff is a value (HandoffOutcome::Refused), mapped to resume --agent's unchanged refusal texts or to agent_handoff_refused plus the cron arm; failover is reachable only from an explicit AgentStatus::RateLimited arm and only at Code
- [Phase 51]: 51-02: the removed-handoff attribute scan reads every #[command(...)] in the CLI sources and compares name/alias values whole (exact element equality), so name = "__monitor" is clean
- [Phase 51]: 51-03: idle-timeout cause keys live on a crate-private flattened wrapper (IdleTimeoutRecordOnDisk); the published IdleTimeoutRecord is unchanged (R-1)
- [Phase 51]: 51-03: cause bounded in the reader (3 errors, 160 chars, controls replaced); reason clause capped at 200 chars so it closes inside the 300-char gate context
- [Phase 51]: 51-04: every fallback check on resume (D-02 both forms, D-03) runs in refuse_fallback_for_resume before commit_notify_env, so a refused resume writes nothing but the reservation it gives back (review B-3); the re-arm lives in the final commit every resume makes
- [Phase 51]: 51-04: resume is now #[cfg(test)] (signature unchanged); main dispatches Resume to resume_with_fallback. The fallback notice goes through std::io::stdout() so child-process tests can read it
- [Phase 51]: 51-05: detect_claude_stream_rate_limit picks its turn boundary and its rate_limit_event among is_top_level events only, so a subagent's quota event cannot classify RateLimited or trigger failover (T-30-12, R2-3)
- [Phase 51]: 51-05: crate-private CaptureDenial (Denied/NotDenied/TornAfterLastEvent); a torn tail writes the idle record flagged capture_torn_final_line and the reason leads its capped clause with 'torn final line, a quota denial cannot be ruled out'; the read side also re-checks the capture (EOF tee)
- [Phase 51]: 51-06: a failover relaunch that fails after the handoff commit emits agent_handoff_relaunch_failed and calls handle_infra_outcome (gate, or abort at the ceiling), not the cron arm; FailoverRelaunchGuard keeps the supervisor record through that one relaunch so the writes stay owned under the Phase 50 D-03 fence
- [Phase 51]: 51-06: hand_off_agent's commit clears canary and session_id; agent_handoff gains tree_dirty and commit_count (null when unmeasured)
- [Phase 51]: 51-14: devflow.toml fallback_agent is resolved at start before the flag-first choice; an unparseable file or a value naming no agent refuses start even with a valid --fallback-agent (flag wins the value, not a broken file); devflow resume does not read the key
- [Phase 51]: 51-14: a key-supplied fallback refused by validate_fallback_agent is wrapped to name devflow.toml's fallback_agent and the override (--fallback-agent <other> or remove the key); a flag refusal keeps 51-04's text
- [Phase 51]: 51-07: State.code_fix holds the FixType of the Code pass in flight, never a rendered prompt; default_stage_prompt renders it with the current agent's driver at launch, and launch_stage_inner and launch_stage both render through it (D-09)
- [Phase 51]: 51-07: code_fix is written only by prepare_loop_back_to_code's Code-entering commit and cleared by both transition commits (--until stop and stage move)
- [Phase 51]: 51-09: WR-12 and IN-10 closed as no longer reproducing at gate entry (gate_entry_fires_a_notify_cmd_edited_after_the_advance_loaded, gate_entry_over_an_unparseable_state_does_not_rewrite_it; both fail under a blind save_state at entry); the unloadable-state error does not name the file path
- [Phase 51]: 51-09: the WR-13 resume arm reads after the first stage_launched event and runs the resume fixture in supervise mode, because auto mode parks at the D-07 Define preflight gate before any launch; it fails on the apply_notify_env(None) mutant
- [Phase 51]: 51-12: the auto-mode Claude to Antigravity failover at Code is pinned end to end through the binary; each failover_e2e test waits on any run-end event and then asserts which one, so a wrong end reports the event log at once
- [Phase 51]: 51-10: a withheld publish wait fails the failover relaunch and an ordinary Plan to Code launch alike; in a test build the successor's 5 s promotion expiry ends it before the 10 s publish wait, so the release-only end_unpublished_child path is not reached by these tests
- [Phase 51]: 51-10: the SUPV-01 trace adds live_holder, remove_abandoned_waiters and sweep_entry as gap rows; the ordinary path's missing cause record extends 51-06 backlog finding 2 (one 999.x entry for both)
- [Phase 51]: 51-13: the post-save probe seam answers Gone (R2-8); its error arm returns the healthy branch's true and is recorded as settled by reading (pipeline_launch.rs:2555-2560), with no test
- [Phase 51]: 51-13: criterion 3 rests on six experiments plus stated gaps; failover and an ordinary launch, and a cron resume and an ordinary resume, dispose every withheld read identically; only a failed ordinary in-supervisor launch is left ungated (backlog, with 51-06/51-10)
- [Phase 51]: 51-11: the rate-limit failover is documented in a new OPERATIONS.md section (events, gate, 51-06 remedy, idle-timeout wording), pinned row-by-row by doc_check::operations_md_documents_the_fallback_agent_and_its_events
- [Phase 51]: 51-11: the notify limit sentence (999.154) is reworded to WR-12's fixed behaviour — the gate reloads the state file when it opens
- [Phase 52]: 52-01: reset_time::parse_reset_time refuses signed epoch seconds and malformed offsets (None, never a UTC guess); the minute round-up is the hermes caller's job, not the parser's
- [Phase 52]: 52-02: list, reference and test are removed (clap rejects them); worktree::reference_path and worktree::add_detached leave devflow-core with them; removal commits use feat(52-02)!: so cut-release reads a major bump
- [Phase 52]: 52-03: removed gate approve/reject positionals, start --worktree and gate sweep --reap-strays; resolve_gate_target deleted; doctor's stray hint is now manual (ps -o args= -p <pid>, then kill <pid>)
- [Phase 52]: 52-04: e2e suites get the capture shape from a fake codex (common::capture_agent_bin), not --legacy-claude-launch; the capture witness now asserts stage_launched launch == capture, because its stdout/exit-code assertions also pass for a stream launch
- [Phase 52]: 52-05: removed --legacy-claude-launch, DEVFLOW_CLAUDE_LEGACY_LAUNCH and State.legacy_claude_launch; stream_launch_enabled(agent, stage) has no opt-out; capture-shape unit tests run Codex, and Claude-primary failover fixtures keep Claude with a recorded Confirmed canary
- [Phase 52]: 52-06: devflow release is removed; tools/release-preflight (publish = false) runs the six release checks for scripts/cut-release.sh check|verify via cargo run -q -p release-preflight, and git::publish_order skips publish = false members
- [Phase 52]: 52-07: devflow parallel is removed; ensure_phase_worktree moved to phase_worktree.rs and retry_after_from_reason to pipeline_outcomes.rs with their tests; FallbackSource::NoFallback deleted with its only constructor
- [Phase 52]: 52-08: a passing Validate ends the run through pipeline_gate::finish_run (state kept stopped+finished, worktree/branch kept, workflow_finished {reason: finished, shipped: false}, one notify); finish_run ignores stop_until and honours a stop at safe point 6 first
- [Phase 52]: 52-08: the --until halt notifies once with reason stopped_at; resume refuses a finished run inside reserve_launch, naming devflow start
- [Phase 52]: A rate limit with no usable fallback waits at the never-silent stage gate and does not charge infra_failures; its context leads with devflow resume --phase N, then the reset time, then the cause (52-09)
- [Phase 52]: The cron-instructions file has no reader, writer, cleaner, doc or ignore pattern left; ship.rs keeps only ShipError and prepend_changelog, recover has no cron arm, and workflow::clear_state_if lost its after_clear step (52-10)
- [Phase 52]: devflow ship is an unknown subcommand: ship_override, claim_ship_answer, ship_answer_stored, refuse_ship_over_a_live_supervisor, stop's Ship case and DEVFLOW_FOREGROUND_GATE_TIMEOUT_SECS are gone, and no message names devflow ship; gate approve still stores a no-waiter Ship answer until 52-15 (52-11)
- [Phase 52]: An approved Ship gate (reachable only from a 3.x state) ends the run through finish_run, keeping state and branch; handle_ship_outcome goes with Stage::Ship in 52-15 (52-12)
- [Phase 52]: devflow_core::hooks and devflow_core::lock are deleted (semver major, intended); git.rs commit_all is left uncalled and logged for 52-18 (52-12)
- [Phase 52]: until_stop_never_emits_workflow_shipped is kept and reads the workflow_finished event directly instead of through ship_evidence (52-13)
- [Phase 52]: semver stays in Cargo.lock (wasmparser, wit-parser); only git-conventional and unicase were removed (52-13)
- [Phase 52]: generic_preflight_checks now runs the unattended-launch check first, then interactivity; the gh-auth and major-bump checks are gone (52-13)
- [Phase 52]: Concurrent-write tests that used yes_ship as their stand-in field now use base_branch (52-14)
- [Phase 52]: run_gate_with_timeout's auto_response and safe point 5 are kept with no production Some caller; 52-15 removes them with handle_ship_outcome (52-14)
- [Phase 52]: devflow start --yes-ship, DEVFLOW_YES_SHIP, the devflow.toml yes_ship key and State.yes_ship are removed; a leftover key in devflow.toml or a 3.x state file is ignored (52-14)
- [Phase 52]: Stage::Ship, StageIntent::Ship, the Ship prompts, review angles (DEVFLOW_REVIEW_ANGLES and the toml key) and FixType::AuditFix are removed; clap rejects --until ship (52-15)
- [Phase 52]: run_gate_with_timeout's auto_response parameter and safe point 5 are removed with handle_ship_outcome; safe points 4 and 6 keep their numbers (52-15)
- [Phase 52]: StageIntent::for_stage_in_project and stage_prompt_for_project are kept with an unread project_root, because 52-26/52-27 pin the one for_stage_in_project( call (52-15)
- [Phase 52]: 52-16: preflight's first-stage checks (auto-mode CONTEXT.md, D-07 unattended check, not-yet-planned case) now key on Plan instead of Define; a Codex handoff or resume at Plan in auto mode is refused, as it was at Define before
- [Phase 52]: 52-16: run_never_prepared is !verification_baseline_captured alone, so a state that never captured its baseline reads as never prepared at any stage; the pipeline_launch handoff fixture keeps an explicit stage N = Define for 52-17 to move
- [Phase 52]: 52-17: the handoff fixture's stage N is Plan with --until code; its stub's DEVFLOW_RESULT success passes Layer 1 before the zero-commit gate
- [Phase 52]: 52-17: gates::STAGES is three stages, so a 3.x NN-define gate file is no longer cleaned (T-52-20, no migration)
- [Phase 52]: 52-17: controls that used Define as a non-first stage now use Code or Validate, which are weaker controls
- [Phase 52]: 52-18: the removed-surface scan matches "ship"/"define" as whole Rust string literals in .rs files and as the quoted word in Markdown and snapshots; a letter after a backslash escape counts as a token boundary
- [Phase 52]: 52-18: gate_sweep_e2e's reap-strays guard is split with concat! like the other controls, not deleted; its deletion stays in deferred-items.md
- [Phase 52]: 52-19: a gate answer aborts only through its abort field (gate abort, gate sweep, devflow stop); a note never changes the action, and an answer that approves and aborts is refused when written and read as an abort
- [Phase 52]: 52-20: gsd_reader runs gsd_run by argv in the evidence root (GIT_* removed, HOME set to the launcher home, 60 s kill-and-reap deadline); every answer is one of five GsdStatus values or a named ReaderFailure, exit 0 is not success, and events carry only ReaderFailure::label()
- [Phase 52]: 52-21: the build-provenance Warn arm is silent on any project that is not DevFlow's own checkout; a project with no origin remote gets one line and skips the fetch, while a remote that exists but cannot be fetched keeps both lines
- [Phase 52]: 52-22: Validate passes only when the agent says pass and gsd query verification status (read in the worktree) says passed; every other status and every reader failure routes through validate_route, a reader failure is a never-silent gate, an agent PASS records State.validate_pass_head, and every gate records a required GateKind
- [Phase 52]: 52-23: an empty RUST_LOG is treated exactly as an unset one, in main.rs's filter and in doctor's row (both info, tracing off)
- [Phase 52]: 52-23: a non-empty RUST_LOG that does not parse keeps the 3.0 info fallback; doctor still warns on it
- [Phase 52]: 52-23: the never-silent audit adds two labels beside (a)/(b)/(c): (n) not a skip/refusal/failure or an unreachable guard, (h) advisory housekeeping; both are left
- [Phase 52]: 52-23: gate list now also warns when a gate file cannot be read, not only when it does not parse
- [Phase 52]: 52-24: Validate routes on GSD's verification status only; select_loop_back_fix, verification_authored_this_run and stamp_validate_dispatch_window are deleted, and 999.192's case is pinned by a_verifier_written_report_from_code_routes_by_gsd_status
- [Phase 52]: 52-24: State loses last_verification_fingerprint, last_verification_mtime_nanos and verification_run_nonce (old state files load and drop them on save); verification_baseline_captured is kept because commands::run_never_prepared reads it
- [Phase 52]: 52-25: status calls a run active only when it is not stopped and its recorded worktree exists; the active phases header lists only those, and other phases names each other phase's kind
- [Phase 52]: 52-25: cleanup --force removes a run's state only when that state records the removed worktree or none; merged branches still checked out are skipped via the additive GitFlow::cleanup_merged_keeping
- [Phase 52]: 52-25: whether a start over a finished state carries phase_validate_failures is left to the operator (deferred-items.md), recommendation: start at zero
- [Phase 52]: 52-26: a rejection with no note keeps an earlier relaunch_note; a rejection with a note replaces it (record_relaunch_note)
- [Phase 52]: 52-27: the gap-closure marker (State.gap_closure_pass) is set by the Validate->Plan transition and cleared only by a passed read, the finish, an abort or a non-gaps loop-back; the post-check compares file modified times (plan newer than VERIFICATION.md)
- [Phase 52]: 52-28: a stale or missing Validate takes FixType::StaleReverify, whose prompt quotes GSD's status, route and next action from State.code_fix_report (set with code_fix); record_validate_failure is the one streak update and now also counts the no_gap_closure_plan gate
- [Phase 52]: 52-29 (operator decision 2026-11-11): a permitted finish wins over a late stop; finish_run no longer stops at safe point 6, the supervisor answers the pending stop already_finished, and a stop without a finish permit keeps its handling
- [Phase 52]: 52-29: can_finish (FinishPermit, private field) is the one finish check and next_step the one D-45 table; after Validate only a failure_cap label opens ahead of it, so an ambiguous verdict in auto over gaps_found/stale/missing follows the table; a rejected verification gate runs /gsd-quick (FixType::Quick) with the note
- [Phase 52]: Operator 2026-11-11: a start over a FINISHED run resets phase_validate_failures to zero; a stopped unfinished run still carries it (96f90b1)
- [Phase 52]: 52-33: every gate context leads with way_on_sentence, rendered from approve_route_by_kind/reject_route_by_kind (a verification approve clause states the finish rule, U10); gate approve/reject/abort refuse through screen_answer before writing and print the route (gate_respond_report); the gate display bound is 450
- [Phase 52]: 52-33: GATE-03 never-lies checks read the cause after the way-on sentence, whose finish rule names `passed` on every verification gate
- [Phase 52]: 52-30: the notify hook's DEVFLOW_GATE_CONTEXT is cut to the display bound (450 characters, one constant in devflow-core shared with the banner and gate list), not the plan's 300, which predates 52-33's raise
- [Phase 52]: 52-30: a failure reason is stored whole up to GATE_CONTEXT_STORED_MAX_CHARS (4096 characters); the bound applies to each reason, so a context is at most 4096 plus its fixed lead
- [Phase 52]: 52-31: the rate-limit gate is its own kind (gate_kind rate_limit) and records not_before = reset + 60 s when the denial named a reset; gate sweep spares it until then; approve runs relaunch_now, reject relaunch_with_note (canary unread); the live writer opens it, led by the way-on sentence
- [Phase 52]: 52-31: Gates::rate_limit_timer_answer (no boolean, refuses a non-rate_limit gate, responded_by devflow-rate-limit-timer), GateAction::Relaunch with from_gate_answer, rate_limit_wait_bound and State.rate_limit_auto_relaunch_used exist with no production caller; 52-32 wires them
- [Phase 52]: 52-32: the rate-limit timer lives in the gate wait and arms per gate open through rate_limit_timer_deadline only, so first open, resume and takeover decide it alike
- [Phase 52]: 52-32: after the timer writes (or finds an operator's answer) the wait takes the answer before checking the lifetime, so a reset later than the gate timeout relaunches at the wake (U8 fix)
- [Phase 52]: 52-32: a timer write failing other than AlreadyResponded keeps the automatic relaunch spent and reports rate_limit_timer_fired outcome failed
- [Phase 52.1]: 52.1-01: the ETXTBSY retry's give-up control runs in its own process, because a parked fork holds every descriptor of the process it is forked from for the whole 2 s bound
- [Phase 52.1]: 52.1-01: test_support::write_executable sets the stub's mode with chmod(2) from the test process, not the shell's chmod, so nothing is looked up on a child test's stub-only PATH
- [Phase 52.1]: 52.1-01 took backlog number 999.234 (remaining fs::write-then-exec stub writers); 52.1-06 takes 999.235
- [Phase 52.1]: 52.1-02: force_clear_auto_chain reports a leak only when HEAD or the working copy held true. A working copy holding false is recorded under 'chore(gsd): record GSD's workflow._auto_chain_active: false' with no killed-run note and no auto_chain_flag_repaired event; a layout difference with no flag in it is left uncommitted (D-22).
- [Phase 52.1]: 52.1-02: the benign-row e2e drives devflow resume, not start. The fixture the plan names spawns resume; start's call site is covered by the shared helper's unit test (entry point start), not by its own e2e.
- [Phase 52.1]: 52.1-02: an invalid DEVFLOW_EXTERNAL_VERIFY_ENABLED prints one warning: line on stderr, first, at start (a dry run included) and at resume, before any refusal (D-03). The detached supervisor's tracing warning is unchanged.
- [Phase 52.1]: 52.1-03: cut-pr-branch.sh accepts only (N-review) and (N-fix) as new scope suffixes; any other suffix is listed as skipped and needs --include (D-12)
- [Phase 52.1]: 52.1-03: --include without a phase is refused, because non-phase mode replays every commit and would ignore the option silently (T-52.1-06)
- [Phase 52.1]: 52.1-03: the three shellcheck notes cut-pr-branch.sh already carried are marked with directives (comments only), so the plan's shellcheck gate exits 0 and reports new findings alone
- [Phase 52.1]: 52.1-03: an unreadable out-of-scope commit stops the cut before anything is created; an unreadable in-scope commit is still stopped in the replay loop, after the PR branch exists (untested gap)
- [Phase 52.1]: 52.1-05: the default scaffold config follows the live payload's top-level key order (commit_docs, parallelization, workflow, git) with model_profile appended last
- [Phase 52.1]: 52.1-05: the pre-written 01-VALIDATION.md uses the GSD 1.21.0 template columns; its one row is pending, not green, because PROBE.md does not exist at scaffold time
- [Phase 52.1]: 52.1-05: the selftest's 01-VALIDATION.md case reads the plan's automated line and requires the map row to name it
- [Phase 52.1]: 52.1-05: executed on GSD 1.21.0 after the orchestrator amended the 1.20.1 precondition (24c90a6) on re-measured facts; validate-phase State A (A3) was not re-checked and stays untested until 52.1-14
- [Phase 52.1]: The pre-push divergence check judges each pushed commit that carries .workspace-divergence, reading every input from that commit, and the hook runs the script beside itself (D-13, 999.231)
- [Phase 52.1]: check-workspace-divergence.sh captures each git listing before reading it and stops with its own message when git fails; a `done < <(git ...)` loop reads nothing and passes
- [Phase 52.1]: A sixth hook test beyond the five planned proves the manifest and FORBIDDEN_PATHS come from the pushed commit: no planned test told those two reads apart from the checkout
- [Phase 52.1]: A divergence refusal names the commit, and the hook adds a line naming the refused ref, so a push of several refs says which one failed
- [Phase 52.1]: 52.1-06: the released-lock wait's never-released control runs in a child process, because its parked fork holds every descriptor of the process it is forked from for the whole 2 s bound
- [Phase 52.1]: 52.1-06: the note on write_lock_status names the holder's process as the one whose fork keeps the lock, not the reader's; no production code changed
- [Phase 52.1]: 52.1-06: the sibling-test backlog entry is 999.236 (999.235 was already taken by the 52.1-02 follow-up)
- [Phase 52.1]: 52.1-07: discard refuses a phase worktree that is not on feature/phase-NN (another branch or a detached HEAD); the plan text would remove any worktree git lists at the phase path. Fail closed, awaiting the operator
- [Phase 52.1]: 52.1-07: discard refuses a phase branch that any checkout other than the phase worktree holds, not only the primary checkout, so git cannot refuse the branch after the state is gone
- [Phase 52.1]: 52.1-07: a --delete-unmerged-branch value that is not the phase branch is refused whatever the branch merge state
- [Phase 52.1]: 52.1-07: the live-run refusal runs before discard reads the items, so a run that may be live is refused before nothing-to-discard
- [Phase 52.1]: 52.1-07: discard removes a loadable and an unloadable state the same way, with workflow::clear_state, and nothing else under .devflow/
- [Phase 52.2]: 52.2-01: launch_stage_inner keeps its default_stage_prompt render and delegates to prepare_stage_launch; launch_stage_next renders again after preflight
- [Phase 52.2]: 52.2-01: run_runner engages AutoChainGuard around a stream-shape run_stage and drops it before the advance, as run_monitor does
- [Phase 52.2]: 52.2-01: service.rs items not yet called carry cfg_attr(not(test), expect(dead_code)) naming 52.2-06, which errors once they are called
- [Phase 52.2]: 52.2-20: the fake service manager lives in each HermeticHome's service-bin/ and is first on every hermetic_devflow PATH; suites add PATH entries only via HermeticPath::hermetic_path
- [Phase 52.2]: 52.2-02: the runner's monitor::run_stage call lives in run_one_stage, which only run_runner calls; the call-site scan asserts both
- [Phase 52.2]: 52.2-02: fail_over_on_rate_limit keeps FailoverRelaunchGuard around launch_stage_next only; a handed-back relaunch carries HandoffRelaunch so a failed start names the handoff
- [Phase 52.2]: 52.2-03: scripts/check.sh service treats the user manager as present only when systemctl --user show -p Version --value exits 0 AND prints a version (digit first); the pinned image's systemctl shim exits 0
- [Phase 52.2]: 52.2-03: the CI service job is advisory until 52.2-18 sees it green on GitHub
- [Phase 52.2]: Agent guard is its own dir after the test's own PATH entries and before the inherited PATH; service-bin entries would shadow test stubs
- [Phase 52.2]: Agent-guard names come from driver_for(kind).build_command for every AgentKind, plus antigravity and gemini
- [Phase 52.2]: 52.2-04: TIMEOUT_STOP_SEC is a Duration (name kept); UNIT_STOP_WAIT = TIMEOUT_STOP_SEC + 5 s is the D-07a wait bound
- [Phase 52.2]: 52.2-04: an unanswered Version probe reads Absent only under the user's own /run/user/<uid> with no systemd/private; a timed-out probe is Failed
- [Phase 52.2]: 52.2-04: libc moved from dev-dependencies to dependencies for getuid (no new crate)
- [Phase 52.2]: 52.2-05: the runner's signal dispatcher thread is the only reader of the signal pipe; one SIGTERM/SIGINT handler per process, the holder flag reads its atomic
- [Phase 52.2]: 52.2-05: StopToken::begin_agent re-arms the run-long token per stage; a runner-recorded stop writes stop_reason 'stopped by SIGTERM to the runner' and a runner_stopped event
- [Phase 52.2]: 52.2-05: run_runner settles each advance result finished -> stop -> Err -> next, and re-reads finished/stop after a failed-advance recovery
- [Phase 52.2]: A failed unit launch in start clears the run state (WR-11) so start can run again; resume re-marks the run stopped with the launch error
- [Phase 52.2]: resume checks the agent binary right before launching the unit
- [Phase 52.2]: The runner's first step refuses a state still reading gate_pending, naming devflow resume
- [Phase 52.2]: The cfg(test) runner harness only holds the runner lock unless double::set_full_runner(true)
- [Phase 52.2]: stop refuses non-zero, naming the holder's pid, while another verb holds the phase with the runner lock free
- [Phase 52.2]: 52.2-07: held-stdout tests (WR-03 E1, E2) run __runner directly over the seeded Code state; E3's socket stop at safe point 1 is retired
- [Phase 52.2]: 52.2-07: stop's outcome, positional-root, flag-precedence and cleanup tests port onto live runner units, since stop over a seeded state is a no-op
- [Phase 52.2]: 52.2-07: recover_clean_refuses_while_the_supervisor_is_alive retired with 52.2-10's successor row; recover --clean deletes a live runner's state until 52.2-10 removes the verb
- [Phase 52.2]: Ported tests that asserted the driver exited 0 after an abort now assert the runner exits 1, its designed exit for an unfinished run (52.2-02)
- [Phase 52.2]: gate_notify_persist_e2e advance arms run through resume: a bare __runner fires the notify command but saves nothing; committing the variable is start and resume's job
- [Phase 52.2]: Two auto_chain_flag_e2e supervisor-record tests retired with ledger rows; the runner lock leaves no second run to supersede
- [Phase 52.2]: 52.2-22: OPERATIONS.md's doctor orphan paragraph keeps its place for 52.2-26 but says its printed repair names stop's removed --launch flag and no longer parses; the code that prints it is 52.2-23's
- [Phase 52.2]: 52.2-09: reservation-only = state loads and run_never_prepared holds, read after runner_liveness is not live; status shows it as idle naming start
- [Phase 52.2]: 52.2-09: status lists phases from .runner-NN, gate request and state file names; a free runner lock alone is history and gets no row
- [Phase 52.2]: 52.2-09: logs -f prints the run's state line on stderr once the runner leaves the followed stage (60 s bound), or when a quiescent poll finds the runner NotLive
- [Phase 52.2]: 52.2-10: a held or unprobeable gate waiter refuses the whole discard before any removal
- [Phase 52.2]: 52.2-10: discard sweeps orphan hold temps directory-wide via remove_orphan_hold_temps and names each removed path
- [Phase 52.2]: 52.2-10: the recycled agent-pid repair names the pid file, since discard reads it too
- [Phase 52.2]: 52.2-11: the runner test's preflight control is supervise mode; a committed CONTEXT.md does not clear Codex's auto-mode unattended-launch refusal at Plan
- [Phase 52.2]: 52.2-11: launch_stage resolves run_preflight's PreflightOutcome through launch_after_preflight; an approval launches launch_stage_inner(state, None, None) in the runner
- [Phase 52.2]: doctor reports a phase no runner runs that is neither stopped nor finished as a Problem (resume, or start for an unprepared run); an unreadable runner is a path-free Problem pointing at devflow status
- [Phase 52.2]: a launch reservation is a doctor note only while no runner runs; its liveness lock is no longer read (D-07)
- [Phase 52.2]: 52.2-12: devflow-core semver accept-break recorded in 52.2-SEMVER-REMOVALS.txt; scripts/semver-planned-removals.sh gates every later removal plan (guards baseline items only)
- [Phase 52.2]: 52.2-12: stop primitives live in devflow_core::stop, launch-id/boot-id helpers in devflow_core::liveness; old supervisor paths are pub use re-exports until 52.2-24
- [Phase 52.2]: 52.2-23: doctor socket sweep (orphan_supervisors, orphan_supervisor_sweep_error) deleted with the CLI last supervisor:: reader; doctor --json has five keys
- [Phase 52.2]: 52.2-23: Reservation keeps an unbound socket path for its pending record, built from registry::socket_dir_in and path_digest; 52.2-25 deletes the reservation
- [Phase 52.2]: 52.2-23: stage tests that drove run_supervised_stage in a child now drive monitor::run_stage under a run token there, keeping their names
- [Phase 52.2]: 52.2-25: a launch takes no reservation and State records no launch; the phase holder keeps a second launcher out (D-07) and the ownership fence is deleted (accept-break). An old state file with supervisor/pending_supervisor still loads (keys ignored).
- [Phase 52.2]: 52.2-24: recover.rs deleted whole; format_age and state_age_secs moved to commands.rs with their tests
- [Phase 52.2]: 52.2-24: unused public stop/registry/agent_result items kept (ReplyHandedOff, StopSource::Socket, note_group_signalled, socket_dir_in, prompt_path, monitor_log_path): the PLAN does not name their removal
- [Phase 52.2]: 52.2-13: start refuses a leftover phase branch before feature_start, so the --no-worktree arm never switches the primary checkout; worktree mode refuses a leftover branch with no worktree the same way
- [Phase 52.2]: 52.2-13: GitFlow::feature_start_force stays as an uncalled public item: the PLAN does not name its removal (deferred-items.md)
- [Phase 52.2]: 52.2-14: start takes every refusal from one pure launch_guards over GuardFacts gathered under the phase holder before the write lock; order live, finished, incomplete, unloadable, orphan gate files, leftover worktree or branch
- [Phase 52.2]: 52.2-14: reservation-only = loads, not finished, run_never_prepared; start proceeds over it; an unloadable state stays in place and start names discard
- [Phase 52.2]: 52.2-14: resume_guards refuse a live run, a finished run (close-out or discard), no state (start) and an unloadable state (discard)
- [Phase 52.2]: 52.2-15: start --dry-run runs the real guard sequence (manager probe, launch_guards over facts read without holder, lock or reservation), then ensure_agent_binary and preflight::resolve_start_base, and prints one line naming the skipped checks
- [Phase 52.2]: 52.2-16: a stopped state counts as an incomplete run even when no start prepared it, so cleanup keeps it naming resume and discard; only a state that neither stopped nor finished and was never prepared is a dead start's reservation
- [Phase 52.2]: 52.2-16: a held runner lock keeps that phase and cleanup goes on to the next phase, exiting non-zero at the end, instead of aborting the whole pass
- [Phase 52.2]: 52.2-16: a phase worktree cleanup decided to remove but git refused makes the exit non-zero; a .worktrees/ entry no phase owns is handled as before
- [Phase 52.2]: 52.2-16: cleanup counts merged against the base the run recorded, else the project's, through discard_base, so cleanup and discard agree
- [Phase 52.2]: 52.2-17: cleanup visits every phase whose .devflow/.runner-NN does not probe free, so a held runner lock with no state keeps its phase and makes the exit non-zero; a free lock file names no phase
- [Phase 52.2]: 52.2-17: the removed --force surface is guarded by two scans in crates/devflow-cli/tests/removed_surface_scan.rs (CLI code lines outside test modules, and the scoped docs), each with planted controls
- [Phase 52.2]: 52.2-18: the green commit CI saw is d3be8c7 on feature/phase-52.2-pr, the cut-pr-branch.sh replay of 9de8b28, because the pre-push hook refuses .planning/ on feature/* (operator chose the filtered-branch route)
- [Phase 52.2]: 52.2-18: 999.222's repeat row uses gsd_reader::tests::a_gaps_found_report_reads_as_gaps_found, the test that failed in 52-24
- [Phase 52.2]: 52.2-19: operator chose fix (a) for 999.238: the proof fixture commits .gitignore lines for GSD's derived files
- [Phase 52.2]: 52.2-19: operator: use attempt 1 as the dirty-tree control; 52.1 D-15's premise (the committed _auto_chain_active key keeps the tree clean) did not hold on attempt 2
- [Phase 52.2]: 52.2-19: operator approved all 342 subject removed test-ledger rows
- [Phase 52.2]: CONTEXT D-01 (operator): every run is a systemd user service; start/resume return once the runner holds its lock; no --foreground
- [Phase 52.2]: CONTEXT D-07 (operator): the per-phase runner lock is the only liveness signal (999.237 fixed); recover removed (D-06)
- [Phase 52.2]: CONTEXT (operator, 2026-11-16): devflow-core semver accept-break under 4.0.0, no deprecated stubs
- [Phase 53]: 53-01: an abort answered on a question gate is claimed and closed by the ask server, which returns a tool error; ending the run stays with the runner's stop path
- [Phase 53]: 53-01: on stdin EOF the ask server returns without joining a held call; cleanup is 53-07's
- [Phase 53]: 53-01: question gate wire format is a top-level question key in the gate file and a choice key in the answer body, added through serde flatten wrappers
- [Phase 53]: 53-02: a second answer or close for one question_id is shown as ignored in devflow history; only the first resolution applies
- [Phase 53]: 53-03: a failed stage declaring checkpoint: blocking-human opens the stage failure gate naming devflow_ask, for every agent and stage; Validate bypasses the fix loop (D-13, review concern 12)
- [Phase 53]: 53-03: checkpoint auto-decide relaunch and its four devflow-core readers deleted (D-12); rescan_gate_context deleted too, CheckpointDeclaration gate kind still goes in 53-10
- [Phase 53]: 53-12: failover_e2e handoff tests run supervised on claude and codex; the fixture commits a CONTEXT.md so a codex primary passes the codex interactivity preflight
- [Phase 53]: 53-12: deleted hermes and antigravity e2e launch tests; their properties are pinned by the codex capture-shape tests and agents::antigravity driver tests
- [Phase 53]: 53-04: the exact gate answer line for a refused approve/reject is rendered in gate_respond_report from the on-disk gate kind; Refusal stays static
- [Phase 53]: 53-04: gate sweep leaves a question gate alone by kind (also when its question key is unreadable); status names it as gate: question <id>
- [Phase 53]: 53-05: a JSON null optional field (context, recommended, description) reads as absent; a wrong-typed one is refused naming the field
- [Phase 53]: 53-05: whitespace-only option ids are refused like a blank question; recommended has no own bound since it must equal an offered id
- [Phase 53]: 53-05: kind is parsed through QuestionKind's serde wire names so accepted strings track the enum
- [Phase 53]: 53-06: pinned checkpoint sentences moved under a new '## Operator-only checkpoints' heading; the old 'must not pause' sentence deleted as contradicting devflow_ask
- [Phase 53]: 53-06: checkpoint declaration closes with 'not for a gate the operator answered'
- [Phase 53]: 53-07: an operator abort records question_closed{aborted_by_operator} with closed_by and replies devflow_ask closed:
- [Phase 53]: 53-07: non-D-06 failures (gate open, unreadable answer, lost claim) reply isError with no question_closed
- [Phase 53]: 53-07: nothing is written to stdout after stdin EOF; on SIGTERM/SIGINT the server replies closed: terminated and exits 128+signal
- [Phase 53]: 53-07: a call ending while waiting for the ask lock opens no gate and records no question event
- [Phase 53]: 53-08: the conformance case ask_declarations_agree is the one allowed non-launch ask_wiring caller; the launch site is wire_ask_registration, called only by prepare_stage_launch
- [Phase 53]: 53-08: refusal text is prefixed 'refusing to launch `<agent>`:' so it names the CLI agent name and devflow_ask
- [Phase 53]: 53-09: abort_requested is consumed by abort() removing the state file; no separate clear
- [Phase 53]: 53-09: the ask server commits abort_requested before claiming the answer, closing the kill window
- [Phase 53]: 53-09: resume records closed_on_resume for a leftover question gate but does not apply a bound abort (resume is the later word)
- [Phase 53]: 53-10: verify::phase_checkpoint_declarations and CheckpointDeclaration kept, since phase_has_human_only_checkpoint (the unattended-launch refusal) still reads them
- [Phase 53]: 53-11: all ten relaunch-surface tokens kept (no legitimate occurrence left); removed-surface count is 39
- [Phase 53]: 53-13: a re-call's question_id is parsed by the additive QuestionSpec::from_call_arguments; from_arguments and QuestionError are unchanged
- [Phase 53]: 53-13: the idle guard bounds continuous silence at 960 s while the stage's question gate is open (planner/orchestrator decision tied to operator answer OD-1 (b), review concern 13)
- [Phase 53]: 53-14: pi registers devflow_ask through a per-launch -e .devflow/ask-NN.mcp.ts extension calling pi.registerMcpServer, keeping --no-approve (spike verdict BUILD)
- [Phase 53]: 53-14: pi holds one call at most 900 s (ASK_HOLD_CAP_SECS) with a 960 s per-server timeout; pi cancels at its 60 s default
- [Phase 53]: 53-14: owned-file rule for registrations outside .devflow/ not built; no driver writes one
- [Phase 53.1]: 53.1-01: stream rate-limit detector reads rate_limit_event then the final top-level result subtype, each read returning None from every exit
- [Phase 53.1]: 53.1-02: RATE_LIMIT_FAR_RESET_SECS is 6 h, a constant with no env var
- [Phase 53.1]: 53.1-02: a far rate-limit gate names the route (stop, then resume --agent) before the reset so it survives the 450-char display cut
- [Phase 53.1]: 53.1-02: a far gate names the run's fallback only when it is spent; otherwise <other>, since resume --agent onto an unused fallback is refused
- [Phase 53.1]: resume past a fired --until cap advances via the shared pipeline_gate::enter_stage, judged on a never-written clone before any write; transition is recorded before agent_handoff (999.251)
- [Phase 53.1]: ask_server records a cancel only for the in-flight id, read under the queue lock; a cancel for an id neither queued nor in flight is dropped (999.258)
- [Phase 53.1]: cleanup prints 'removed nothing; kept N' when it removed nothing but kept N; 'no worktrees to clean up' only when nothing was kept
- [Phase 53.1]: an unparsable question gate id warns with phase, stage, gate id and error, and still reads as no question gate
- [Phase 53.1]: 53.1-05: post-commit stale-state marker lives in the per-worktree git dir (git rev-parse --git-path devflow-stale-state.json); old path ignored by .planning/user/errors/.gitignore while the main checkout runs the old hook
- [Phase 53.1]: 53.1-06: the decisions sentence and the post-run sign-off route name `devflow gate reject N --note`, never a bare `--note`, because `gate approve` also takes `--note`; C2 admits exactly that rendered sentence on gates whose reject route is offered
- [Phase 53.1]: 53.1-06: a cut stage-failure reason is bounded by bound_stage_reason (phase-specific suffix); truncate_reason and the core TRUNCATED display suffix are unchanged
- [Phase 53.1]: 53.1-07: the planning-root check compares canonical paths (falling back to the given path), so a symlinked evidence root is not read as a scoped planning directory
- [Phase 53.1]: 53.1-07: a phase.complete reply with all four write flags false commits nothing and records ok true, committed false, commit_failure null
- [Phase 53.1]: 53.1-08: 999.251's Plan->Validate residual filed as 999.260; the resume row names it
- [Phase 53.2]: 53.2-01: D-02 discuss-before-plan is prompt text only (shared no_plan_branch in both Plan renderers); no StageIntent variant, no driver/refusal/preflight change; codex keeps its RequiresExistingArtifact Plan refusal
- [Phase 53.2]: 53.2-01: the Plan prompt names no GSD mode flag, and a discussion that writes no CONTEXT.md is a reported stage failure
- [Phase 53.2]: 53.2-02: #265 not reproduced (base/after/changed 40/40 each); reap decided on one reading with /proc diagnostics; #265 stays open (D-16 branch b)
- [Phase 53.2]: 53.2-02: gsd_reader.rs launcher_whose_writer_a_fork_holds kept as raw writer (held-writer reproduction fixture); 53.2-07 allowlist must name it
- [Phase 53.2]: 53.2-03: every 0o755 site in the CLI's src stubs and shared e2e fakes writes text, so all converted to write_executable; none left for 53.2-07's allowlist
- [Phase 53.2]: 53.2-04: every 0o755 site in the eleven CLI e2e files writes text, so none is left for 53.2-07's allowlist
- [Phase 53.2]: 53.2-05: an open-branch base is resolve-checked only when it has branches to compare; a run whose recorded base equals the project's is labelled the run's base
- [Phase 53.2]: 53.2-06: the cross-phase readiness control holds .runner-01 via the test binary re-run as an #[ignore] child (claim_runner_lock), not flock(1), so it does not depend on the pinned image
- [Phase 53.2]: 53.2-07: raw stub writer guard keeps 5 set_permissions sites with reasons (write_executable chmod, ETXTBSY control, gsd_reader held-writer launcher and 0o644 chmod, registry dir mode)
- [Phase 53.2]: 53.2-08: no phase7_cli caller expects a helper timeout, so all seven wait helpers panic on the shared poll budget
- [Phase 53.2]: 53.2-09: #310 left open per D-16; base and after loops both 0/40 target failures, so the post-release read waits are by construction
- [Phase 53.2]: 53.2-10: StageIntent::PlanReviews is declared last on the enum so semver-checks reports only the planned variant addition, not discriminant shifts
- [Phase 53.2]: 53.2-11: #178 measured with TMPDIR outside the checkout; zero leak, closed with no code change; project_root walk-up defect filed as #335
- [Phase 53.2]: 53.2-12: the #258 resume sibling reproduced; re_mark_stopped_after_failed_launch keeps a stop_reason its runner wrote
- [Phase 53.2]: 53.2-12: a NotLive timed-out start clears its run only on JSON equality with the state read back after start_reserved
- [Phase 53.2]: 53.2-13: stop claims the phase holder via liveness::claim_phase_holder right before stop_unit (no write-lock barrier) and holds it through the reload; a stop while any verb holds the phase now refuses, Live runner or not
- [Phase 53.2]: 53.2-14: the --until halt records its transition's target in State::until_halt_target; resume_advance reads it (else Stage::next); enter_stage clears it on every stage entry
- [Phase 53.2]: start --reviews checks NN-REVIEWS.md on the resolved base (phase_artifact_on_base), after the CONTEXT.md refusal; a primary-checkout copy is refused
- [Phase 53.2]: resume re-renders Plan from state, so a stopped reviews pass needs no resume flag; a run halted after Plan takes 53.2-17's resume --reviews
- [Phase 53.2]: resume --reviews reruns the halted Plan as a reviews pass and keeps the --until plan cap; a plain resume then advances
- [Phase 53.2]: resume --reviews is refused before any write unless the --until plan cap halted Plan, and without NN-REVIEWS.md in the run's checkout
- [Phase 53.2]: a failed resume --reviews launch restores the --until plan halt so the run stays retryable
- [Phase 53.2]: 53.2-18: #337 replaces D-14's readiness clause; the fake systemd-run reads a start only from the runner's READY=1 on a per-launch NOTIFY_SOCKET listener, not from a held runner lock in /proc fdinfo
- [Phase 53.2]: 53.2-19: a failed resume launch whose state changed since resume committed it is kept with its reviews pass; the --until plan halt is restored only over the untouched state (#338 WR-01)
- [Phase 53.2]: 53.2-19: the #285 warning probes check-ignore --no-index and gives git rm --cached advice for tracked GSD derived files under a separate header (#338 WR-02)
- [Phase 54]: 54-02: recommendation markers are also stripped from precedent options sent to Jev (D-10)
- [Phase 54]: 54-02: response values echoed in a triage fallback detail are cut to 64 characters
- [Phase 54]: 54-03: gate_*_report delegate to *_report_by(answerer: Result) so answerer refusals are testable without process env
- [Phase 54]: 54-03: gate show sanitizes the answered-by name read from the answer file
- [Phase 54]: 54-01: every ureq error other than a timeout maps to TransportFailure::Unreachable with its text dropped (a ureq error can name the URL)
- [Phase 54]: 54-01: a non-2xx Jev reply is read to completion and dropped; HttpStatus keeps only the code and a fixed reason
- [Phase 54]: 54-01: TYPESAFE_BASE_URL accepted only as https://api.typesafe.ai or http/https to 127.0.0.1, localhost or [::1], decided on parsed Uri parts; userinfo refused
- [Phase 54]: 54-04: a corpus label is the last operator-kind override, else an operator-kind answer; D-23 phase exclusion drops event-log labels only
- [Phase 54]: 54-04: precedent budget is measured on the Jev wire form; selection stops at the first precedent that would pass 24,000 chars
- [Phase 54]: Ledger: decided only when the last question_asked has triage.outcome decided; escalated reason is triage.reason, else triage.outcome, else not_triaged
- [Phase 54]: Ledger: a later question_asked replaces the entry in the first ask's place, so a ledger_unwritable escalation lists as escalated with no answer key
- [Phase 54]: TRIAGE_GATE_RESERVE is 5 s and MIN_TRIAGE_BUDGET 1 s
- [Phase 54]: 54-07: ledger override refuses any DEVFLOW_ANSWERED_BY marker; a discarded run is matched by run_started_at == run_discarded started_at, an entry without run_started_at is never discarded
- [Phase 54]: 54-08: an override without an override_id, a readable answer or an operator overridden_by is not pending; delivery is recorded by id only after the agent ran
- [Phase 54]: 54-10: --no-triage refusal order on resume: devflow.toml not enabling triage is named before 'already off'
- [Phase 54]: 54-09: status triage_line takes Option<&TriageConfig>; None means devflow.toml has no [triage] table, read with toml in the CLI so devflow-core's API is unchanged
- [Phase 54]: 54-11: a blocking-human entry is written to scores.jsonl unscored so choose_thresholds counts it from the list it decides on
- [Phase 54]: 54-11: the option rule reads agreement from the operator's answer against Jev's pick, so an own-words answer is always a miss
- [Phase 54]: 54-11: an --exclude naming no --project is refused before any request
- [Phase 54]: Phase 54 ships triage defaults pre-check 0.37 and option 0.92 on jev-1.14.0, measured on 338 operator answers across seven projects; agreement 99/104 (95.2%) beats the recommendation baseline 8/9 (88.9%) on the same answered set, so the D-10 operator decision was not triggered
- [Phase 54]: Codex Plan takes the in-Plan discuss route (#330, D-20), proved live; RequiresExistingArtifact stays with no production driver
- [Phase 54]: Codex forwards the triage key by name via mcp_servers.devflow.env_vars; live scores show the key reaches __ask for codex, claude and pi
- [Phase 54]: agy --settings cannot register MCP servers; antigravity keeps its refusal; ACP route filed as #353
- [Phase 54]: 54-15: Jev call ignores proxy env vars for every base URL (operator answer all); proxy-only networks fall back as unreachable
- [Phase 54]: 54-15: a 3xx from the Jev endpoint is returned as HttpStatus, never followed (WR-01)
- [Phase 54]: 54-16: WR-02 closed at the source; Jev fallback details name only the field path and a fixed problem, never a response value
- [Phase 54.1]: 54.1-01: doc_check allowlists devflow pause until Plan 02 adds Command::Pause; Plan 02 removes the entry
- [Phase 54.1]: Progress-row drop-in passes rows from awk to bash on an ASCII unit separator, not a tab, so raw lines with tabs compare exactly against HEAD
- [Phase 54.1]: Progress-row drop-in feeds text to awk through here-strings, never a pipe, so an early awk exit cannot become a pipefail refusal
- [Phase 54.1]: devflow pause keeps its own preamble rather than sharing stop_report's: stop takes no state write lock and pause does (54.1-02)
- [Phase 54.1]: Resume of a pause halt advances to its recorded until_halt_target with no Stage::next fallback; the loop-back pause relaunches Code with its fix
- [Phase 54.1]: 54.1-05: pause re-probes the runner lock inside its state-lock closure (non-blocking try-lock) and refuses a runner that exited during the wait as crashed
- [Phase 54.2]: 54.2-01: idle_secs keeps its meaning (the budget in force); the measured silence goes in silence_secs, which the gate reason reads
- [Phase 54.2]: 54.2-02: all 19 idle-replay streams survive at short 120 s, so D-12's first value stands
- [Phase 54.2]: 54.2-06: the Progress-row drop-in judges only commits that newly complete a phase (STATE.md 'Phase N complete' or a new Complete ROADMAP row); verification commits pass (D-17)
- [Phase 54.2]: 54.2-06: the completion step runs roadmap.update-plan-progress before its commit; a failed update is recorded in progress_row_failure and never stops the commit
- [Phase 54.2]: 54.2-07: the question hold is an input to judge_wake; Antigravity keeps today's single-window arithmetic and gets no class tracker
- [Phase 54.2]: 54.2-03: the overflow item untracked items wins every tie at the extended budget
- [Phase 54.2]: 54.2-03: a tool_result closing an attached-partway item opens no transient item (differs from the 54.2-02 model; no fixture carries the shape)
- [Phase 54.2]: 54.2-04: the denial, torn line and delta process test compares the verdict with the unfiltered stream's; the verdict half (Failed, not RateLimited) is the pre-existing monitor/verdict split filed as #384
- [Phase 54.2]: 54.2-05: DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS is 120, the floor; every Rust replay survives at it and Plan 02's corpus max min_surviving_short_ms is 65,581 ms
- [Phase 54.2]: 54.2-05: only Claude falls back to DEFAULT_CLAUDE_IDLE_TIMEOUT_SECS; Antigravity, Codex and pi keep the 900 s single window
- [Phase 54.3]: 54.3-01: the chain-flag guard is engaged for every launch shape; ensure_ask_registration is the one agent check for an unattended run (#393)
- [Phase 54.3]: 54.3-02: the stop-point line's answer verbs come from approve_route_by_kind/reject_route_by_kind over the gate's kind; no second verb table (D-11)
- [Phase 54.3]: 54.3-02: every printed gate answer carries --stage and --gate-id because the handler resolves the stage before matching the id (R2-M5, R3-M5)
- [Phase 54.3]: 54.3-02: gate contexts hold a --gate-id slot; devflow wait and devflow status print the filled-in command
- [Phase 54.3]: 54.3-03: wait finds an open question from the stage's own gate file, not open_question_of (which lists the gates directory)
- [Phase 54.3]: 54.3-03: a gate whose answer or claim file is on disk reads as still running
- [Phase 54.3]: 54.3-03: a liveness read that ran out of time never decides a stop; terminal state still wins, else 75 naming the service manager
- [Phase 54.3]: 54.3-12: the no-record abort variant is a second function, abort_recorded; abort records abort_started then calls it
- [Phase 54.3]: 54.3-12: wait's no-state branch holds every recorded end (not only an abort) while the runner still holds its lock
- [Phase 54.3]: 54.3-12: launch_failure stores the launch error (why) through render_gate_context at 300 chars
- [Phase 54.3]: 54.3-13: base-ref fetch bounded by BASE_REF_FETCH_BOUND (10 s), killed with its process group, expiry takes the fetch-failed path
- [Phase 54.3]: 54.3-13: start's pre-follow lines go to stderr; pre_follow_out keeps a dry run's carried-failures warning, fallback notice and devflow.toml note on stdout
- [Phase 54.3]: 54.3-04: a follow holds the answered gate as still running until gate_resolved, question_answered or question_closed names it; gate_answer_refused keeps it held until a gate with another id opens
- [Phase 54.3]: 54.3-04: a followed launch's record whose state names a later launch is reported in its own line and code; a launch with no record and a later launch's state is superseded (exit 1)
- [Phase 54.3]: 54.3-05: every e2e call that expects a stop goes through common::follow_to_a_stop (returns at once when the first code is not 75), so no assertion depends on a stop arriving inside one 8 s follow
- [Phase 54.3]: 54.3-05: Plan 12's launch_id on workflow_finished is asserted as a 16-digit hex id and left out of supervisor_e2e's payload comparisons
- [Phase 54.3]: 54.3-06: an answer on AskFixture with a queued question stops at that question's gate (exit 0) and is asserted directly, not via follow_to_a_stop
- [Phase 54.3]: 54.3-06: suites passing with a bare success() on a following answer were adapted anyway (the plan's first truth wins over 'unchanged stays unchanged')
- [Phase 54.3]: 54.3-07: the runner's gates, run end and stale-build block take the notify command only from DEVFLOW_GATE_NOTIFY_CMD; start/resume/advance never write gate_notify_cmd (#321 still open until Plan 11 removes the __ask read)
- [Phase 54.3]: 54.3-11: the __ask server records a question gate's gate_fired only; Notifier removed, no state-file read, no hook (D-12, #321)
- [Phase 54.3]: 54.3-11: doc_check scan fails any production .gate_notify_cmd access in either crate's src, skipping only devflow-core's test-only doc_check.rs and test_support.rs
- [Phase 54.3]: 54.3-08: the question watch reads the gate file once for its id and question and cancels its hook when that gate closes or the watch drops
- [Phase 54.3]: 54.3-08: StopKind::of_gate is the one GateKind-to-StopKind map, used by wait and by the gate entry
- [Phase 54.3]: 54.3-08: only the Stopped and failed-resume hooks are cut at STOP_NOTIFY_BOUND (2 s); abort, refused relaunch and run ends keep NOTIFY_HOOK_TIMEOUT
- [Phase 54.3]: 54.3-09: RejectRoute::Verification carries the on-disk gate kind; run_step arms the #389 mark only for a reject at a human_needed Validate gate, in the loop-back's one commit
- [Phase 54.3]: 54.3-09: route d (stale after the sign-off reject's quick pass) is evaluated ahead of the failure counter and the cap and ambiguous gates, in either mode; the re-verify loop-back commit consumes the mark
- [Phase 54.3]: 54.3-10: a check.sh all failure on the #407 triage_e2e flake is rerun alone and the full suite rerun on the same head; both results recorded, flake not fixed here
- [Phase 54.4]: 54.4-01: status shows 'off for this run' only for an enabled [auto_answer]; a disabled table shows the project-level off line
- [Phase 54.4]: 54.4-01: status runs the config reader for a leftover [triage] table and an unparsable devflow.toml so the warning reaches stderr
- [Phase 54.4]: 54.4-02: --no-triage renamed to --no-auto-answer with no alias; run state key auto_answer_off (Rust field triage_off until Plan 03), old triage_off key ignored
- [Phase 54.4]: devflow-core triage API renamed to auto-answer in one breaking commit, no aliases (D-03); semver-checks 7 major failures all mapped to the #380 rename table
- [Phase 54.4]: 54.4-04: the no-triage scan strips allowed substrings before checking, so an allowlisted phrase cannot hide a second use on the same line
- [Phase 54.4]: 54.4-05: standing answers run before auto-answer and independent of it; a recommended rule whose option is not the agent's recommendation sends the question to the operator, never to Jev (#379)
- [Phase 54.4]: 54.4-06: Ledger sorts a standing_answer-policy answer into its own standing section; verbs look questions up through Ledger::entries
- [Phase 54.4]: 54.4-06: DEVFLOW_ANSWERED_BY=rule:* is refused by name; rule answers stay non-operator in corpus mining, an operator override of one is a label
- [Phase 54.4]: 54.4-07: an invalid audit_rate audits every would-decide question (rate 1.0) instead of escalating everything, so scoring continues
- [Phase 54.4]: 54.4-07: jev_agreed is recorded only when the operator answered an audit first; agent-answered audits stay unscored even after an override (R3-M3)
- [Phase 54.4]: 54.4-08: calibration Window carries last_label; Proposal.outcome is a serde enum so unknown outcomes are unreadable lines; read_history refuses malformed proposal ids
- [Phase 54.4]: 54.4-12: escalate-all proposals keep bounded_by computed from the rule's own values
- [Phase 54.4]: 54.4-09: calibration warnings print as 'warning: <message>' (about .devflow/calibration.jsonl), not under the devflow.toml prefix
- [Phase 54.4]: 54.4-09: under shadow scoring only the NoThreshold pre_decide skip is lifted; single-option and blocking-human questions still skip Jev
- [Phase 54.4]: 54.4-13: status prints thresholds and calibration lines once per call in the project-level block; calibration_line order is errors, pending, since latest proposal, assess
- [Phase 54.4]: 54.4-13: a ledger override triggers record_if_due only after its event is appended (D-15)
- [Phase 54.4]: 54.4-10: calibration approve checks model and measured-with keys with the pre-lock config; only the cap check re-resolves thresholds in force inside the lock
- [Phase 54.4]: 54.4-10: with neither a pending nor an approved proposal for the model, approval refuses with 'is not pending' instead of unwrapping
- [Phase 54.4]: 54.4-10: one explicit key appends '. devflow.toml sets <key>, which still wins', naming the key as in devflow.toml
- [Phase 54.4]: 54.4-11: an unmeasured model (any model other than DEFAULT_MODEL) gets no default thresholds; every question escalates with reason unmeasured_model while Jev scores it
- [Phase 54.4]: 54.4-11: a model change starts a calibration epoch after the last question another model scored; window, proposals and approvals are epoch-scoped and approve refuses an earlier epoch's proposal under the lock
- [Phase 54.4]: 54.4-14: a question's standing rules and auto-answer config come from one parse of devflow.toml (config::question_config)
- [Phase 54.4]: 54.4-15: standing_answer_skipped docs follow match_rules: for recommendation_differs, rules lists only the rules whose recommended option differs
- [Phase 54.4]: An unreadable event line is an error for the calibration epoch and window; config clears the free keys with UNAVAILABLE_EVENT_LOG (DR-5)
- [Phase 54.4]: A held window reports the lowest allowed pair whose pre-check meets the rule; Held stays the outcome (DR-6)
- [Phase 54.4]: Calibration runs from the ask server's after_reply hook, after the operator's answer is sent and the ask lock is released (WR-02)
- [Phase 54.4]: A proposal write waits at most 5 s for the calibration lock, then skips; the next label retries it; calibration approve keeps blocking (WR-02)
- [Phase 54.4]: A proposal write or approval is refused when the thresholds in force cannot be resolved again under the calibration lock (skip reason, another model, Unavailable source) (DR-3)
- [Phase 54.4]: approve refuses a proposal outside its floors via calibration::outside_floors, the check config uses to ignore one (DR-9)
- [Phase 54.4]: A damaged calibration history (any unreadable line) clears the free keys, shows as history unreadable in status, and stops approve (WR-01)
- [Phase 54.4]: approve exits non-zero with 'was recorded, but ... is not in force' when the calibration epoch changed during the append (DR-10)
- [Phase 54.5]: Interim bug phases 54.5-54.8 run before 55/56 (operator 2026-12-05): 54.5 test isolation + flakes first (#314 before any flake fix), 54.6 auto-answer + close-out tooling, 54.7 unattended dead ends, 54.8 stop/state integrity.
- [Phase 54.5]: Push CI runs only for main and develop; PRs to them unchanged (D-01, #263)
- [Phase 54.5]: Both rulesets require five contexts (gh api 2026-12-05); Service tests (host user manager) is required, not advisory
- [Phase 54.5]: Notify runs only in a process that called gate_notify::arm(); main() arms the shipped binary, in-process tests are unarmed whatever the host exports (#372)
- [Phase 54.5]: The gate runs cargo nextest with --retries 0 on the command line; cargo test runs only the doctests (D-07, D-08)
- [Phase 54.5]: slow-timeout terminate-after is 5 (300 s): the profile rerun measured 81.4 s, and 3 x 81.4 s exceeds 240 s
- [Phase 54.5]: Core env-reading tests use private seams; tests reaching the var through a pub fn (empty-env filter, git_flow_*) run as children with the var on the child Command
- [Phase 54.5]: 54.5-05: four tests leaked a forked sleep holding the test's stdio (two found only in the pinned container); each fixture now runs in its own process group and is killed and reaped as a group
- [Phase 54.5]: 54.5-05: nextest leak-timeout 1s result fail is on in [profile.default]; it does not see fake-systemd-run runners (detached stdio), and no recorded-PID runner leak check is claimed
- [Phase 54.5]: 54.5-05: D-15 fallback not triggered; the container gate stood in for CI and passed at the plan head
- [Phase 54.5]: 54.5-06: CLI test env values go on the child Command via extra_env; an empty DEVFLOW_BASE_BRANCH shields a child because env_value reads empty as unset
- [Phase 54.5]: 54.5-06: ENV_MUTEX and env_lock() deleted (115 calls); GUARDED_ENV_MUTATION_CEILING is 0 via assert_eq!
- [Phase 54.5]: 54.5-06: test_home_isolation.rs guards both crates' src and tests for set_var, remove_var, ENV_MUTEX and env_lock with comments and literals stripped
- [Phase 54.5]: 54.5-15: flake-loop.sh stops setup, load and loop by session id (nextest puts each test in its own process group inside the session)
- [Phase 54.5]: 54.5-15: #414 calibration L = 1.45 was measured beside the load's first compile (0 load iterations finished during the 3 runs), not beside the running suite
- [Phase 54.5]: 54.5-07: L = 1.45 kept for campaign estimates; re-measured beside the running suite at 1.40 (compile phase about 1.9)
- [Phase 54.5]: 54.5-07: flake-loop.sh ignores INT/TERM once cleanup starts, because timeout(1) signals the child twice
- [Phase 54.5]: 54.5-07: campaign worst case counts timeout's 30 s kill margin per row: R = 324498 s
- [Phase 54.5]: Before-fix campaign: #333 (recipe, 1/40) and #422 (host, 1/50) reproduced; #414 #408 #383 #354 #310 #265 0 named failures; sibling failures recorded, not counted
- [Phase 54.5]: #414 fixed per D-17a (visible race) though before-fix loops showed 0 of 50 host and image; pending gate classified from one read
- [Phase 54.5]: #422: ask watch waits (bounded by REPLY_WAIT) for the first question_asked event; NO_REPLY_WATCH stays 2 s
- [Phase 54.5]: 54.5-10: #333 was a test race only (stop tests released the hold before the dispatcher set the token); the pre-launch check honours a set token, no product change
- [Phase 54.5]: 54.5-11: D-17a read as an ordering no wait or bound covers; 1 s bounds that are a test's subject (#408) are D-18 margins, edited only when reproduced
- [Phase 54.5]: 54.5-11: #383 fixed per D-17a in the test only (agent files published by rename); 5 s launch window unchanged
- [Phase 54.5]: 54.5-12: #354, #310, #265 not reproduced, not edited; after-fix queue closed at 9 entries (5164 s est, 15888 s caps), D 1209600 >= R 275088
- [Phase 54.5]: 54.5-14: every fix held its after-fix loop at 0 named failures (9 of 9 entries); closing comments for 12 issues prepared, none posted
- [Phase 54.6]: 54.6-01: a recommendation marker cuts the rest of its line; only cut lines left empty are dropped, unmarked lines reach Jev byte-for-byte
- [Phase 54.6]: 54.6-03: both auto-answer arms share one AUTO_ANSWER_PROVENANCE const so the pinned sentences cannot drift apart
- [Phase 54.6]: 54.6-04: a busy calibration lock is a WouldBlock error the callers print; a damaged history refuses proposals on both writer paths (InvalidData)
- [Phase 54.6]: 54.6-10: pipe-holder fixtures publish their status by write-then-rename and the probe tests refuse an empty status as well as 0 (#445, D-05a)
- [Phase 54.6]: 54.6-11: run_logged reads PIPESTATUS in the || branch and fails a step whose log cannot be written; fix be58997 is cherry-pickable alone (D-19)
- [Phase 54.6]: 54.6-12: cut fidelity judges a differing path benign when the PR's changed lines equal the phase's, counted from the first replayed commit's parent; mode/binary differences always warn
- [Phase 54.6]: 54.6-13: the build dirty flag reads tracked files only (git status --porcelain --untracked-files=no, D-10), matching staleness.rs porcelain_tracked_path; git failure still yields false
- [Phase 54.6]: 54.6-14: follow_capture takes the HeartbeatCollapse from logs so the initial print and the polls share one filter
- [Phase 54.6]: 54.6-14: WaitEnd::CaptureRestarted carries expect(dead_code) until plan 15 constructs it at a rollover
- [Phase 54.6]: 54.6-16: commit-msg chains to the global guard on every pass-through path; exempt subjects skip only the local format check (#457)
- [Phase 54.6]: #451: a shell fixture that backgrounds a child must set .process_group(0) on its builder or carry a background_child allowlist entry naming where the child is grouped; every entry must match a live finding
- [Phase 54.6]: 54.6-18: SigBlk leader sampled up to 100x20ms until TERM/INT clear; inherited mask read once, must be 0; unreadable status is the row's Err (#383)
- [Phase 54.6]: 54.6-02: one sendable() rule (strip_recommended_marker then strip_recommendation; ids without recommend) gates pre_decide, precedent selection and the batch scorer; not_sendable runs right after blocking_human
- [Phase 54.6]: 54.6-08: FIFO fixture counts each reader before closing its write end so a reader at EOF sees its read counted
- [Phase 54.6]: 54.6-08: calibration e2e controls need a scratch delay longer than gate answer's ~8 s follow window; a 1 s delay is masked
- [Phase 54.6]: 54.6-15: a logs capture restarts when the open handle's (dev, ino) differs from the cursor's or the file is shorter than the offset; a missing file keeps the cursor
- [Phase 54.6]: 54.6-15: at a rollover follow_poll calls finish(WaitEnd::CaptureRestarted) before the restart line and the new capture's bytes
- [Phase 54.6]: 54.6-05: in_force_now_explained explains a skip_reason refusal by the locked read's warnings when it wrote any; other refusals are the reason followed by the warnings
- [Phase 54.6]: 54.6-05: record_if_due after an intervening approval stays Ok(None) (it measures from the post-approval config); the cap Err is asserted on commit_proposal only
- [Phase 54.6]: 54.6-09: the proxy e2e fixture already strips all eight proxy variables; the env-proxy control runs in a re-invoked child test with HTTP_PROXY as its only proxy variable
- [Phase 54.6]: 54.6-06: the unreadable event-line error names the first five line numbers and elides the rest with an ellipsis (#426)
- [Phase 54.6]: 54.6-07: question_config_to and status read standing-answer rules through a variant without the file-level warning; the auto-answer read owns it, so a broken devflow.toml warns once (#429)
- [Phase 54.6]: 54.6-19: marker widening goes into Jev-only helpers; strip_recommended_marker stays at develop behaviour (D-01a)
- [Phase 54.6]: 54.6-20: a fidelity path with no replayed parent, or one git still C-quotes, warns before any comparison
- [Phase 54.6]: 54.6-21: cut_step keeps grep's status; exit above 1 dies naming the cut log (G-54.6-10)
- [Phase 54.6]: 54.6-22: D-05 lock tests use a #[cfg(test)] waiter record keyed by lock path so a test changes the pin or approves while the writer is known to wait on the lock
- [Phase 54.6]: 54.6-23: FIFO publish tests share status_published_over_a_fifo with a 10 s bound that kills and reaps the writer before failing
- [Phase 54.6]: 54.6-24: fixture_scan's process-group check reads code only (code_text); string_literals unchanged, so literals in a trailing comment are still read as scripts
- [Phase 54.6]: 54.6-25: ends_torn opens its own read handle; an unreadable log is not torn, so a write-only log takes its event without a prefix (prefix and line stay one write_all)
- [Phase 54.6]: 54.6-25: follow_poll keeps dropping finish's error; finish now resets before writing, which makes that harmless
- [Phase 54.6]: 54.6-26: cut-pr-branch removal and leak audit read names NUL-delimited; classifier and unmerged lists use core.quotePath=false (a name still quoted there fails safe)
- [Phase 54.7]: 54.7-01: #315 not live on 8cc9831 (three reproductions green, no 51-era supervisor path in production)
- [Phase 54.7]: 54.7-01: #278 bounded on 8cc9831 (FailureCap at round 3 without progress, round 10 with progress)
- [Phase 54.7]: 54.7-01: Open Question 4 - a failed ambiguous re-drive launch counts two infra failures
- [Phase 54.7]: 54.7-01: liveness #306 LIVE, #167 LIVE, #378 LIVE, #215 GUARDED (fix half: post-exit orphan check)
- [Phase 54.7]: 54.7-02: init_execute_phase refuses a GSD error key like the other gsd_reader readers
- [Phase 54.7]: 54.7-02: read_commit_refs keys only plans with a matching commit; with_commit_refs reads a missing key as Some(empty)
- [Phase 54.7]: 54.7-03: --for lives on Command::Wait only; start, resume and the gate verbs pass wait::WAIT_BOUND explicitly
- [Phase 54.7]: 54.7-03: --for -1 is refused by clap before parse_wait_for; no allow_hyphen_values
- [Phase 54.7]: 54.7-04: GSD_RUNTIME_FILES keeps all three paths; installed GSD 1.24.0 still writes the dispatch sentinel
- [Phase 54.7]: #378 trial verdicts: codex progressive and hangs on a never-returning tool call; pi final-only and self-bounded (exited 0 at 31 s)
- [Phase 54.7]: Longest silence is counted from launch, not first byte, because pi writes nothing before exit
- [Phase 54.7]: 54.7-06: gate verbs' one line is built only in verb_line.rs; post-write pickup counts a live waiter, a claim file or a gate_resolved naming the gate as taken
- [Phase 54.7]: Re-verify route reads GSD init.execute-phase: incomplete plan -> FullExecute, none -> StaleReverify, failed read -> stage-failure gate (#424)
- [Phase 54.7]: read_plan_progress re-export carries #[expect(unused_imports)]; the first of plans 09/11/12 to call it must drop the attribute
- [Phase 54.7]: #378: only Codex (trial verdict progressive) gets the capture idle window; pi (final-only, self-bounded) keeps plain capture with its workload B evidence recorded
- [Phase 54.7]: Capture window is CAPTURE_IDLE_TIMEOUT_SECS = EXTENDED_BUDGET (1800 s), fixed, no new variable; Codex, pi, OpenCode and Hermes no longer read Claude's variable
- [Phase 54.7]: An open question never shortens a single window: judge_wake kills a held silence at max(bound, window); Antigravity arithmetic unchanged
- [Phase 54.7]: #432: rule 6 refuses only a human-only plan GSD lists in incomplete_plans; a failed plan read is Undetermined (refuses)
- [Phase 54.7]: #460: a Plan counts as done only when every PLAN.md is committed (git status --porcelain --untracked-files=all) and STATE.md records phase N ready to execute
- [Phase 54.7]: #339: a Code failure over Ok(gaps_found) opens the GapsFound gate at Code; approve runs the gap loop Code -> Plan; any other read keeps the stage-failure gate
- [Phase 54.7]: #339: an approve over a fresh human_needed at any non-Validate verification gate (Code or Plan) moves to Validate instead of reopening there
- [Phase 54.7]: #484: gate signoff is accepted only at an open Validate verification gate while a fresh GSD read returns human_needed; checks run before any write (stage, note, id, open gate, family before the GSD read, waiter, GSD status)
- [Phase 54.7]: #484: route_answer refuses a stored SignOff on any non-verification family (SIGNOFF_OUTSIDE_VERIFICATION); a decision read failure at the pickup is an error, never a silent reject
- [Phase 54.7]: #215: after a Code success the orphan check reads commits against the run's persisted base; an orphaned plan or any failed git/GSD read opens StageFailure at Code naming it; no plan commits moves to Validate with no GSD call
- [Phase 54.7]: #484 (D-15): reject_route_by_kind has no kind-keyed arm; a reject with a note runs /gsd-quick at every verification gate, and the Quick arm still arms the stale re-verify mark at a human_needed Validate gate
- [Phase 54.7]: #484 (D-15): signoff is listed by kind (human_needed, disagreement_over_human_needed) on the answer clause and the way-on sentence, and on no other kind

## Roadmap Evolution

- Phases 52-55 added (2026-11-08): **v4.0 Session Continuity** roadmapped the day the milestone was declared; dirs TBD, not yet planned. The operator's proposed shape was followed as-is (no requirement dependency forced a change): **Phase 52 Subtract and Stabilize** (CUT-01..04, GATE-01..04, OPS-01..04; kept as one phase because CUT-02 and GATE-02/03 both decide what happens at the Validate gate once it is the run's last gate, with the subtraction as the first plan wave inside it), **Phase 53 The Question Channel** (ASK-01..05, depends on 52), **Phase 54 Decision Triage** (TRIAGE-01..04, depends on 53: its recorded questions are the bake-off corpus), **Phase 55 Failover Generalized** (FAIL-01..06, depends on 52 only; sequenced last by the operator). Coverage 27/27, no duplicates. Placement: the two-line `## 🚧 Next: v4.0` placeholder was replaced by `## 🚧 v4.0 milestone (ACTIVE — Session Continuity)` with the four `### Phase N:` sections inside its window; the v3.0.0 summary above it and every section below it are unchanged, the `## Backlog` section byte-for-byte (sha256 `6ada1ff8…43ce3` before and after, 199 entries). Verified live: `roadmap.analyze` phase_count 45 (cross-milestone garbage matches, next_phase 26) → 4 (52-55, next_phase 52). Research skipped (operator); the two unknowns (how each agent consumes an MCP tool; Jev vs Laya) are spikes in the Phase 53 and 54 discuss steps.
- Phase 33 + Phase 34 added (2026-08-04): **Resume Unattended Dogfooding** milestone (v2.4.0), declared and roadmapped the same day — dirs TBD, not yet planned. Operator-decided split (not re-derived): **Phase 33** bundles **999.65** (Validate→Code loop-back issues an impossible `--gaps-only` command on a mid-arc phase, High/S–M) and **999.66** (`consecutive_failures` never resets across a loop-back, false-gating any 3+ wave phase at wave 3, High/S–M) — 999.66's fix is independent of 999.65 but only *validatable* once a 3rd-wave loop-back actually works, so 999.65 lands first inside the phase. **Phase 34** bundles **999.73** (widen `STREAM_JSON_STAGES` beyond `Stage::Code`, needing real per-stage production captures and a re-derived drain-gate reasoning, not a flag flip) and **999.74** (`classify_validate_outcome` trusts the agent's self-reported `verdict` over its own derived status — same trust-inversion family as 999.67) — split OUT of Phase 33 because both are open-ended investigation rather than known mechanical fixes; Phase 31's own ROADMAP entry for 999.74 already deferred it on the same basis (wouldn't fit an M-capped phase). All four requirements (DOGFOOD-01..04) mapped 1:1, coverage 4/4. **Placement:** the new `## 🚧 v2.4.0 milestone (ACTIVE)` heading was inserted as the FIRST heading in ROADMAP.md (before the now-closed `## gsd-hygiene milestone` and `## v2.3.0 milestone` headings), with Phase 33/34's own `### Phase N:` detail sections landing inside that heading's own window — same durability fix Phase 32 established for 999.72, spot-checked live per CLAUDE.md's own convention (`roadmap.analyze` phase_count 0->2, next_phase "33", `milestone.complete v2.4.0 --dry-run` correctly scoped to 2 phases instead of the pass-all degrade).
- Phase 32 added (2026-08-04): **ROADMAP Layout Hygiene** (dir TBD, not yet planned) — first phase of the new **GSD Workflow Hygiene** milestone (unversioned, `.planning/`-only). Closes backlog **999.72** (`roadmap.analyze` / `milestone.complete --dry-run` misfiring because the active milestone's own window had no `### Phase N:` heading inside it) and **999.72a** (missing `## Progress` table). Fix mechanism: a new `## ð§ GSD Workflow Hygiene milestone (ACTIVE)` heading was inserted as the FIRST heading in `ROADMAP.md` (before the existing `## v2.3.0 milestone (CLOSED...)` heading), with Phase 32's own `### Phase 32:` detail section landing inside that heading's own window, plus a `## Progress` table (30 rows, phases 1-25/27/28/30/31 Complete, 32 Not started; 26/29 excluded as never shipped). The three existing closed-milestone sections and the Backlog section are otherwise byte-for-byte unchanged (`git diff --stat`: insertions only, 0 deletions). Verified live, with negative controls against the pre-fix content (via `git stash`): `roadmap.analyze` phase_count went from 4 (garbage cross-milestone matches: 26, 29 x2, 30 — none belonging to this milestone) to 1 (Phase 32 only); `gsd-tools milestone complete Hygiene --dry-run` sweeps 0 directories (vs. the same command on the unfixed content erroring `no phases found`, and `milestone complete v2.3.0 --dry-run` on either version still sweeping all 17 backlog directories — confirming this fix is scoped to the ACTIVE milestone only, as required; the two already-closed milestones' own windows are unchanged and out of scope per REQUIREMENTS.md's Out of Scope table); a throwaway `32-test-throwaway/` phase directory was correctly picked up as belonging to phase 32 and removed after the check (positive control). `smart-entry --json`'s `signals.roadmap_total_phases`/`roadmap_completed_phases` went from `null`/`null` (legacy STATE.md-comparison fallback) to `30`/`29` (roadmap-derived path). See REQUIREMENTS.md HYGIENE-01/02/03.
- Phase 31 added (2026-08-03): **Claude Adapter Launch Path — Pipe-Owning Monitor (999.64 arc close)** (dir `31-claude-adapter-launch-path-pipe-owning-monitor-999-64-arc-cl`) — the second half of the 999.64 arc, split off from Phase 30 under the operator's "no phase exceeds M" sizing cap. Created only because `30c-VERDICT.md` resolved `delivery: confirmed`; the locked precondition was that a refuted delivery premise **cancels this phase before it is planned**. Its ROADMAP entry is **compiled from existing sources, not newly authored** — Phase 30's "Next phase (31)" section, binding constraints 1/4/5/7/8/9, `30-H1-CONTEXT-FOR-31.md`, and `30d-MEASUREMENTS.md` — so discuss-phase still owns turning it into decisions. Two known-stale documents are flagged in the entry for correction before planning, because Phase 31 will read exactly those two (`30-VERIFICATION.md`'s deferred-items table lists constraint 9 items 1–2 as open when they were closed in Phase 30 by `a557805`; `30-05-SUMMARY.md` names the wrong gate predicate). **Placement note:** `gsd-tools query phase.add` inserted the stub at `lastIndexOf('\n---')`, which on this 3300-line roadmap landed it mid-prose inside the historical *Phase 29 (original scope)* section; it was moved by hand to sit directly after Phase 30, ahead of the shelved-phase block. Same class of document-order hazard recorded in Phase 27's entry below.
- Phase 28 added (2026-07-30): **Close the Checkpoint Answer Return Path** (dir `28-close-the-checkpoint-answer-return-path`) — bundles **999.57/DEN-82** (parts A+C; part B deferred), **999.59/DEN-84**, **999.60/DEN-85**, all re-verified open at HEAD `8072ab6`. Chosen over 999.25, which has only 1 of 5 prerequisites met and whose remaining ones are findings inside unmerged `feature/phase-26` code rather than schedulable work. **999.57's entry was corrected during promotion:** it implies `session_id` is available for the session-resume fix, but `session_id` exists only in a test fixture string (`agent_result.rs:1362`) — never parsed or persisted — and the Claude adapter has no `--resume` support, so unit 28a must add all of that plumbing. 999.31 (Modular Agent Driver, High/L) was considered as a fourth unit and excluded: it reworks the same adapter layer, but folding an L into an M+S+S cluster recreates Phase 26's scope-creep shape.
- Phase 27 added (2026-07-30): **Scrub Redirecting Git Environment From Production Calls** (dir `27-scrub-redirecting-git-environment-from-production-calls`) — promotes backlog **999.39 / DEN-66**, re-verified open at HEAD `b3cab1c`. Promoted immediately after Phase 26 closed PARTIAL: `26-REVIEW.md` CR-01 showed `mutating_project_root` is bypassed by an inherited `GIT_DIR`, making this prerequisite #1 for 999.25's re-attempt and blocking 999.52 (`sync`) from shipping independently. Appended at end-of-milestone rather than after Phase 26's entry, because a stray Phase 23 historical-record block sits between Phase 26 and Phase 24 in document order and would have mis-attributed to 27.
- Phase 18 reprioritized, fixed Phase 19 eliminated (2026-07-20): Dogfood Reliability Hardening (dir `18-dogfood-reliability-hardening`) takes Phase 18's slot from Hermes Support (dir renamed to `999.1-hermes-support`); the fixed "Phase 19: Operator Observability" entry is replaced entirely — its content is absorbed into 18, confirmed already fixed, or moved to backlog dirs `999.2`–`999.5`. See 2026-07-20 decision entry.
- Phase 14 split (2026-07-16): Hermes work (adapter, skill rewrite, plugin) moved out of 14 to new Phase 16 (`16-hermes-support`); 14 retitled Parallel Safety + Observability (dir `14-parallel-safety-observability`), leading with the deferred CR-03 flaw. See 2026-07-16 decision entry.
- MVP restructure (2026-07-14): Phase 13 repurposed as MVP Core Loop (dir `13-mvp-core-loop`); old Phase 13 OSS/Hermes content moved to new Phase 15; Phase 14 rescoped to observability. Later same day: Hermes work moved 15 → 14 (now `14-observability-hermes`), 15 slimmed to OSS Readiness (`15-oss-readiness`). See 2026-07-14 decision entries.
- Phase 14 added: Reliability & Observability Hardening — verdict-vs-ran split in completion protocol, native per-agent JSON envelope parsing, worktree-isolation-by-default for `start`, observability (`devflow logs`, `events.jsonl`, gate notify hook, configurable gate timeout). Scoped from external code review (2026-07-08). Extended 2026-07-08 with WR-11 (silent halt on non-Validate stage failure, from Phase 11 code review).
- Phase 13 scope extended: ARCHITECTURE.md full rewrite, `.devflow.yaml` decoy removal, `--help` snapshot CI test, Hermes skill file rewrite — added to existing 13b alongside the already-scoped README rewrite. Extended 2026-07-08 with IN-01 (stale lib.rs rustdoc, from Phase 11 code review).
- Phase 12 scope extended: publish `devflow` to crates.io (name confirmed available 2026-07-08). Fully scoped 2026-07-08 (CONTEXT.md written): bootstrap/versioning/crates.io plus Phase 11's deferred code-review debt (WR-01–10, IN-02–05), test coverage gaps, and never-executed manual verifications.
- Phase 12 and 13 given full `### Phase N:` sections in ROADMAP.md (2026-07-08) — previously only table rows, which meant `gsd-tools roadmap.analyze` could not see them as active phases (a real forensic gap found during `/gsd-progress --forensic`).

## Performance Metrics

| Phase | Plan | Duration | Notes |
|-------|------|----------|-------|
| Phase 12-bootstrap-housekeeping P09 | 15min | 2 tasks | 1 files |
| Phase 12-bootstrap-housekeeping P10 | 15min | 3 tasks | 1 files |
| Phase 12-bootstrap-housekeeping P11 | 15min | 2 tasks | 13 files |
| Phase 12-bootstrap-housekeeping P12 | n/a | 3 tasks | 0 files |
| Phase 13-mvp-core-loop P01 | 17min | 3 tasks | 3 files |
| Phase 13-mvp-core-loop P02 | 10min | 2 tasks | 2 files |
| Phase 13-mvp-core-loop P03 | 12min | 3 tasks | 1 files |
| Phase 13-mvp-core-loop P04 | 7min | 2 tasks | 2 files |
| Phase 13-mvp-core-loop P05 | 15min | 2 tasks | 3 files |
**Per-Plan Metrics:**

| Plan | Duration | Tasks | Files |
|------|----------|-------|-------|
| Phase 15-oss-readiness P01 | 15min | 3 tasks | 3 files |
| Phase 15-oss-readiness P02 | 40min | 3 tasks | 3 files |
| Phase 15-oss-readiness P03 | 10min | 3 tasks | 3 files |
| Phase 15-oss-readiness P04 | 12min | 2 tasks | 1 files |
| Phase 16-pipeline-reliability-hardening P01 | 5min | 3 tasks | 3 files |
| Phase 16 P02 | 23min | 3 tasks | 5 files |
| Phase 16 P03 | 4min | 2 tasks | 5 files |
| Phase 16 P04 | 2min | 2 tasks | 2 files |
| Phase 16 P05 | 8min | 2 tasks | 14 files |
| Phase 16 P06 | 3min | 2 tasks | 2 files |
| Phase 16 P07 | 4min | 2 tasks | 7 files |
| Phase 17 P01 | 15min | 2 tasks | 6 files |
| Phase 17 P02 | 2min | 2 tasks | 2 files |
| Phase 17-pipeline-dogfood-followup P03 | 5min | 2 tasks | 1 files |
| Phase 17-pipeline-dogfood-followup P04 | 25min | 2 tasks | 4 files |
| Phase 17-pipeline-dogfood-followup P05 | 45min | 2 tasks | 2 files |
| Phase 17-pipeline-dogfood-followup P06 | 25min | 3 tasks | 5 files |
| Phase 17-pipeline-dogfood-followup P08 | 20min | 3 tasks | 3 files |
| Phase 17-pipeline-dogfood-followup P09 | 50min | 2 tasks | 2 files |
| Phase 17-pipeline-dogfood-followup P11 | 40min | 3 tasks | 4 files |
| Phase 17-pipeline-dogfood-followup P12 | 20min | 3 tasks | 5 files |
| Phase 17-pipeline-dogfood-followup P13 | 15min | 3 tasks | 4 files |
| Phase 18-dogfood-reliability-hardening P01 | 35min | 2 tasks | 1 files |
| Phase 18 P02 | 15min | 2 tasks | 1 files |
| Phase 18 P03 | 30min | 3 tasks | 3 files |
| Phase 18 P04 | 35min | 2 tasks | 2 files |
| Phase 18 P05 | 50min | 3 tasks | 2 files |
| Phase 18 P06 | 21min | 2 tasks | 1 files |
| Phase 18 P07 | 25min | 3 tasks | 4 files |
| Phase 19-release-integrity-main-rs-decomposition P01 | 55min | 3 tasks | 8 files |
| Phase 19-release-integrity-main-rs-decomposition P02 | 12min | 1 tasks | 1 files |
| Phase 19 P03 | 20min | 2 tasks | 1 files |
| Phase 19-release-integrity-main-rs-decomposition P04 | 20min | 2 tasks | 5 files |
| Phase 19 P06 | 22min | 3 tasks | 6 files |
| Phase 19 P05 | n/a | 1 tasks | 0 files |
| Phase 19 P07 | 71min | 2 tasks | 3 files |
| Phase 19 P08 | 37min | 3 tasks | 5 files |
| Phase 23 P10 | ~65min (across 2 checkpoints) | 4 tasks | 1 files |
| Phase 23 P11 | 42min | 3 tasks | 2 files |
| Phase 23 P13 | 18min | 3 tasks | 1 files |
| Phase 23 P14 | N/A (continuation) | 3 tasks | 2 files |
| Phase 23 P15 | 17min | 3 tasks | 1 files |
| Phase 24 P01 | 7min | 2 tasks | 1 files |
| Phase 24 P02 | 8min | 2 tasks | 1 files |
| Phase 25 P13 | ~30min automated + human review turnaround | 3 tasks | 6 files |
| Phase 34 P05 | 110m | 6 tasks | 19 files |
| Phase 45 P02 | 32min | 2 tasks | 1 files |
| Phase 46 P01 | 26min | 3 tasks | 5 files |
| Phase 46 P04 | 15 min | 3 tasks | 11 files |
| Phase 46 P05 | 20 min | 3 tasks | 13 files |
| Phase 46 P06 | 25 min | 2 tasks | 2 files |
| Phase 46 P07 | 13 min | 3 tasks | 4 files |
| Phase 46 P08 | 20 min minimum | 2 tasks | 7 files |
| Phase 46 P09 | 4 min | 2 tasks | 2 files |
| Phase 47 P01 | 26min | 3 tasks | 11 files |
| Phase 47 P02 | 12min | 3 tasks | 2 files |
| Phase 47 P03 | 28min | 3 tasks | 4 files |
| Phase 47 P04 | 9min | 2 tasks | 10 files |
| Phase 47 P05 | 7min | 3 tasks | 4 files |
| Phase 48 P02 | 10min | 3 tasks | 1 files |
| Phase 48 P03 | 12m | 2 tasks | 3 files |
| Phase 48 P20 | 16m | 2 tasks | 4 files |
| Phase 49 P11 | 6h operator | 1 tasks | 1 files |
| Phase 49 P12 | 24h 26m | 3 tasks | 255 files |
| Phase 51 P01 | 16 min | 2 tasks | 2 files |
| Phase 51 P02 | 6min | 2 tasks | 1 files |
| Phase 51 P03 | 12 min | 2 tasks | 3 files |
| Phase 51 P04 | 15 min | 3 tasks | 6 files |
| Phase 51 P05 | 15 min | 2 tasks | 2 files |
| Phase 51 P06 | 14 min | 3 tasks | 1 files |
| Phase 51 P14 | 12 min | 2 tasks | 4 files |
| Phase 51 P07 | 11 min | 2 tasks | 4 files |
| Phase 51 P09 | 12 min | 3 tasks | 5 files |
| Phase 51 P12 | 5 min | 2 tasks | 1 files |
| Phase 51 P10 | 26 min | 3 tasks | 4 files |
| Phase 51 P13 | 20 min | 3 tasks | 3 files |
| Phase 51 P11 | 25 min | 2 tasks | 5 files |
| Phase 52 P01 | 38 min | 2 tasks | 4 files |
| Phase 52 P02 | 13 min | 3 tasks | 12 files |
| Phase 52 P03 | 21 min | 2 tasks | 10 files |
| Phase 52 P04 | 22 min | 2 tasks | 8 files |
| Phase 52 P05 | 31 min | 2 tasks | 14 files |
| Phase 52 P06 | 19 min | 3 tasks | 19 files |
| Phase 52 P07 | 11 min | 2 tasks | 17 files |
| Phase 52 P08 | 32 min | 3 tasks | 8 files |
| Phase 52 P09 | 18 min | 2 tasks | 7 files |
| Phase 52 P10 | 23 min | 2 tasks | 16 files |
| Phase 52 P11 | 25 min | 2 tasks | 17 files |
| Phase 52 P12 | 32 min | 2 tasks | 24 files |
| Phase 52 P13 | 20 min | 2 tasks | 23 files |
| Phase 52 P14 | 22 min | 2 tasks | 13 files |
| Phase 52 P15 | 45 min | 3 tasks | 42 files |
| Phase 52 P16 | 57 min | 3 tasks | 16 files |
| Phase 52 P17 | 24 min | 3 tasks | 27 files |
| Phase 52 P18 | 31 min | 3 tasks | 20 files |
| Phase 52 P19 | 25 min | 3 tasks | 17 files |
| Phase 52 P20 | 20 min | 3 tasks | 3 files |
| Phase 52 P21 | 11 min | 2 tasks | 2 files |
| Phase 52 P22 | 59 min | 4 tasks | 24 files |
| Phase 52 P23 | 32 min | 3 tasks | 14 files |
| Phase 52 P24 | 26 min | 2 tasks | 6 files |
| Phase 52 P25 | 23 min | 3 tasks | 5 files |
| Phase 52 P26 | 33 min | 3 tasks | 10 files |
| Phase 52 P27 | 41 min | 3 tasks | 12 files |
| Phase 52 P28 | 38 min | 3 tasks | 10 files |
| Phase 52 P29 | 86 min | 3 tasks | 16 files |
| Phase 52 P33 | 46 min | 3 tasks | 10 files |
| Phase 52 P30 | 23 min | 2 tasks | 7 files |
| Phase 52 P31 | 34 min | 3 tasks | 9 files |
| Phase 52 P32 | 60min | 3 tasks | 7 files |
| Phase 52.1 P01 | 23min | 3 tasks | 4 files |
| Phase 52.1 P02 | 23 min | 3 tasks | 7 files |
| Phase 52.1 P03 | 22 min | 3 tasks | 3 files |
| Phase 52.1 P05 | 15 min | 2 tasks | 1 files |
| Phase 52.1 P04 | 23 min | 2 tasks | 5 files |
| Phase 52.1 P06 | 23 min | 2 tasks | 3 files |
| Phase 52.1 P07 | 50 min | 3 tasks | 5 files |
| Phase 52.2 P01 | 30 min | 2 tasks | 10 files |
| Phase 52.2 P20 | 10 min | 2 tasks | 7 files |
| Phase 52.2 P02 | 30 min | 3 tasks | 5 files |
| Phase 52.2 P03 | 41 min | 2 tasks | 8 files |
| Phase 52.2 P21 | 25min | 3 tasks | 10 files |
| Phase 52.2 P04 | 22 min | 3 tasks | 5 files |
| Phase 52.2 P05 | 26 min | 3 tasks | 5 files |
| Phase 52.2 P06 | 60min | 3 tasks | 9 files |
| Phase 52.2 P07 | 32 min | 3 tasks | 9 files |
| Phase 52.2 P08 | 28 min | 3 tasks | 7 files |
| Phase 52.2 P22 | 15min | 2 tasks | 7 files |
| Phase 52.2 P09 | 30 min | 3 tasks | 2 files |
| Phase 52.2 P10 | 18 min | 3 tasks | 14 files |
| Phase 52.2 P11 | 47 min | 3 tasks | 14 files |
| Phase 52.2 P26 | 34 min | 3 tasks | 10 files |
| Phase 52.2 P12 | 19 min | 3 tasks | 13 files |
| Phase 52.2 P23 | 38 min | 3 tasks | 21 files |
| Phase 52.2 P25 | 37min | 3 tasks | 12 files |
| Phase 52.2 P24 | 28min | 3 tasks | 22 files |
| Phase 52.2 P13 | 16 min | 2 tasks | 9 files |
| Phase 52.2 P14 | 28 min | 3 tasks | 8 files |
| Phase 52.2 P15 | 17 min | 3 tasks | 8 files |
| Phase 52.2 P16 | 26 min | 3 tasks | 7 files |
| Phase 52.2 P17 | 27 min | 3 tasks | 10 files |
| Phase 52.2 P18 | 133 min | 3 tasks | 2 files |
| Phase 52.2 P19 | 66 min | 3 tasks | 3 files |
| Phase 53 P01 | 28min | 3 tasks | 13 files |
| Phase 53 P02 | 6min | 2 tasks | 2 files |
| Phase 53 P03 | 78min | 2 tasks | 8 files |
| Phase 53 P12 | 13min | 2 tasks | 4 files |
| Phase 53 P04 | 19min | 3 tasks | 4 files |
| Phase 53 P05 | 70min | 2 tasks | 3 files |
| Phase 53 P06 | 11min | 2 tasks | 8 files |
| Phase 53 P07 | 72min | 3 tasks | 7 files |
| Phase 53 P08 | 30min | 3 tasks | 11 files |
| Phase 53 P09 | 14 min | 3 tasks | 5 files |
| Phase 53 P10 | 12 min | 1 tasks | 9 files |
| Phase 53 P11 | 15 min | 2 tasks | 2 files |
| Phase 53 P13 | 19 min | 3 tasks | 10 files |
| Phase 53 P14 | 26min | 3 tasks | 12 files |
| Phase 53.1 P01 | 25min | 2 tasks | 2 files |
| Phase 53.1 P02 | 14 min | 2 tasks | 4 files |
| Phase 53.1 P03 | 11min | 2 tasks | 4 files |
| Phase 53.1 P04 | 7min | 2 tasks | 2 files |
| Phase 53.1 P05 | 25min | 3 tasks | 10 files |
| Phase 53.1 P06 | 17min | 3 tasks | 3 files |
| Phase 53.1 P07 | 17min | 3 tasks | 6 files |
| Phase 53.1 P08 | 8min | 2 tasks | 2 files |
| Phase 53.2 P01 | 9 min | 2 tasks | 1 files |
| Phase 53.2 P02 | 17 min | 3 tasks | 4 files |
| Phase 53.2 P03 | 9 min | 2 tasks | 5 files |
| Phase 53.2 P04 | 3 min | 3 tasks | 11 files |
| Phase 53.2 P05 | 9min | 2 tasks | 2 files |
| Phase 53.2 P06 | 13min | 2 tasks | 2 files |
| Phase 53.2 P07 | 6min | 2 tasks | 2 files |
| Phase 53.2 P08 | 7 min | 3 tasks | 7 files |
| Phase 53.2 P09 | 27min | 2 tasks | 1 files |
| Phase 53.2 P10 | 13min | 2 tasks | 2 files |
| Phase 53.2 P11 | unrecorded | 3 tasks | 0 files |
| Phase 53.2 P12 | 14min | 3 tasks | 5 files |
| Phase 53.2 P13 | 35min | 2 tasks | 7 files |
| Phase 53.2 P14 | 10min | 2 tasks | 4 files |
| Phase 53.2 P15 | 14 min | 3 tasks | 8 files |
| Phase 53.2 P17 | 10 min | 2 tasks | 5 files |
| Phase 53.2 P18 | 11 min | 2 tasks | 2 files |
| Phase 53.2 P19 | 9min | 3 tasks | 4 files |
| Phase 54 P02 | 11min | 3 tasks | 6 files |
| Phase 54 P03 | 12min | 2 tasks | 5 files |
| Phase 54 P01 | 26min | 3 tasks | 8 files |
| Phase 54 P04 | 13min | 3 tasks | 3 files |
| Phase 54 P05 | 12 min | 3 tasks | 5 files |
| Phase 54 P06 | unknown | 3 tasks | 7 files |
| Phase 54 P07 | 70min | 3 tasks | 4 files |
| Phase 54 P08 | 11min | 3 tasks | 11 files |
| Phase 54 P10 | 11min | 2 tasks | 5 files |
| Phase 54 P09 | 20min | 3 tasks | 6 files |
| Phase 54 P11 | 24min | 3 tasks | 10 files |
| Phase 54 P12 | 6 min | 2 tasks | 4 files |
| Phase 54 P13 | 25 min | 3 tasks | 6 files |
| Phase 54 P15 | 12min | 2 tasks | 5 files |
| Phase 54 P16 | 11m | 2 tasks | 2 files |
| Phase 54.1 P01 | 29min | 3 tasks | 5 files |
| Phase 54.1 P04 | 10min | 3 tasks | 10 files |
| Phase 54.1 P02 | 15min | 2 tasks | 7 files |
| Phase 54.1 P03 | 10m | 3 tasks | 2 files |
| Phase 54.1 P05 | 8m | 2 tasks | 1 files |
| Phase 54.2 P01 | 24min | 2 tasks | 4 files |
| Phase 54.2 P02 | 4min | 2 tasks | 20 files |
| Phase 54.2 P06 | 10min | 2 tasks | 7 files |
| Phase 54.2 P07 | 12min | 1 tasks | 2 files |
| Phase 54.2 P03 | 20min | 3 tasks | 1 files |
| Phase 54.2 P04 | 13min | 3 tasks | 3 files |
| Phase 54.2 P05 | 16 min | 3 tasks | 5 files |
| Phase 54.3 P01 | 11m | 2 tasks | 9 files |
| Phase 54.3 P02 | 100m | 3 tasks | 4 files |
| Phase 54.3 P03 | 37m | 3 tasks | 11 files |
| Phase 54.3 P12 | 31m | 3 tasks | 8 files |
| Phase 54.3 P13 | 16min | 2 tasks | 5 files |
| Phase 54.3 P04 | 30m | 3 tasks | 10 files |
| Phase 54.3 P05 | 34m | 3 tasks | 14 files |
| Phase 54.3 P06 | 18m | 2 tasks | 8 files |
| Phase 54.3 P07 | 22m | 2 tasks | 8 files |
| Phase 54.3 P11 | 25m | 2 tasks | 7 files |
| Phase 54.3 P08 | 42m | 3 tasks | 11 files |
| Phase 54.3 P09 | 25m | 2 tasks | 6 files |
| Phase 54.3 P10 | 45min | 2 tasks | 1 files |
| Phase 54.4 P01 | 35min | 3 tasks | 13 files |
| Phase 54.4 P02 | 75min | 3 tasks | 17 files |
| Phase 54.4 P03 | 25min | 2 tasks | 19 files |
| Phase 54.4 P04 | 18min | 3 tasks | 11 files |
| Phase 54.4 P05 | 22min | 3 tasks | 16 files |
| Phase 54.4 P06 | 26min | 3 tasks | 8 files |
| Phase 54.4 P07 | 26min | 3 tasks | 9 files |
| Phase 54.4 P08 | 18min | 3 tasks | 4 files |
| Phase 54.4 P12 | 16min | 3 tasks | 2 files |
| Phase 54.4 P09 | 31min | 3 tasks | 5 files |
| Phase 54.4 P13 | 29min | 3 tasks | 2 files |
| Phase 54.4 P10 | 23min | 3 tasks | 10 files |
| Phase 54.4 P11 | 37min | 3 tasks | 7 files |
| Phase 54.4 P14 | 45min | 3 tasks | 5 files |
| Phase 54.4 P15 | 13min | 3 tasks | 4 files |
| Phase 54.4 P16 | 22min | 2 tasks | 1 files |
| Phase 54.4 P17 | 38min | 3 tasks | 3 files |
| Phase 54.4 P18 | 28min | 3 tasks | 4 files |
| Phase 54.4 P19 | 31min | 3 tasks | 4 files |
| Phase 54.5 P01 | 75 min | 2 tasks | 5 files |
| Phase 54.5 P02 | 35min | 3 tasks | 6 files |
| Phase 54.5 P03 | 67 min | 3 tasks | 10 files |
| Phase 54.5 P04 | 14min | 3 tasks | 3 files |
| Phase 54.5 P05 | 65min | 2 tasks | 3 files |
| Phase 54.5 P06 | 45 min | 2 tasks | 8 files |
| Phase 54.5 P15 | 25 min | 2 tasks | 4 files |
| Phase 54.5 P07 | 39 min | 3 tasks | 9 files |
| Phase 54.5 P13 | 15 min | 2 tasks | 1 files |
| Phase 54.5 P08 | 5 min | 2 tasks | 3 files |
| Phase 54.5 P09 | 3 min | 2 tasks | 2 files |
| Phase 54.5 P10 | 7 min | 2 tasks | 2 files |
| Phase 54.5 P11 | 25min | 3 tasks | 3 files |
| Phase 54.5 P12 | 30 min | 2 tasks | 2 files |
| Phase 54.5 P14 | 30 min | 3 tasks | 3 files |
| Phase 54.6 P01 | 15min | 2 tasks | 1 files |
| Phase 54.6 P03 | 12min | 1 tasks | 9 files |
| Phase 54.6 P04 | 5min | 2 tasks | 2 files |
| Phase 54.6 P10 | 3min | 2 tasks | 1 files |
| Phase 54.6 P11 | 12 min | 2 tasks | 2 files |
| Phase 54.6 P12 | 4min | 2 tasks | 2 files |
| Phase 54.6 P13 | 2min | 2 tasks | 3 files |
| Phase 54.6 P14 | 9m | 3 tasks | 5 files |
| Phase 54.6 P16 | 5 min | 3 tasks | 5 files |
| Phase 54.6 P17 | 10min | 2 tasks | 4 files |
| Phase 54.6 P18 | 6 min | 2 tasks | 1 files |
| Phase 54.6 P02 | 12min | 3 tasks | 6 files |
| Phase 54.6 P08 | 5min | 2 tasks | 3 files |
| Phase 54.6 P15 | 9m | 2 tasks | 2 files |
| Phase 54.6 P05 | 12m | 3 tasks | 3 files |
| Phase 54.6 P09 | 15min | 2 tasks | 2 files |
| Phase 54.6 P06 | 12min | 2 tasks | 5 files |
| Phase 54.6 P07 | 12 min | 2 tasks | 3 files |
| Phase 54.6 P19 | 15min | 3 tasks | 2 files |
| Phase 54.6 P20 | 5 min | 3 tasks | 2 files |
| Phase 54.6 P21 | 2min | 2 tasks | 2 files |
| Phase 54.6 P22 | 12min | 2 tasks | 1 files |
| Phase 54.6 P23 | 15min | 2 tasks | 1 files |
| Phase 54.6 P24 | 7min | 2 tasks | 1 files |
| Phase 54.6 P25 | 15min | 3 tasks | 4 files |
| Phase 54.6 P26 | 12min | 2 tasks | 2 files |
| Phase 54.7 P01 | 16 min | 3 tasks | 3 files |
| Phase 54.7 P02 | 14min | 3 tasks | 6 files |
| Phase 54.7 P03 | 6min | 3 tasks | 8 files |
| Phase 54.7 P04 | 20min | 2 tasks | 3 files |
| Phase 54.7 P05 | 28min | 3 tasks | 1 files |
| Phase 54.7 P06 | 28 min | 3 tasks | 10 files |
| Phase 54.7 P07 | 22 min | 3 tasks | 10 files |
| Phase 54.7 P08 | 25min | 3 tasks | 5 files |
| Phase 54.7 P09 | 15min | 2 tasks | 2 files |
| Phase 54.7 P10 | 16min | 2 tasks | 1 files |
| Phase 54.7 P11 | 37min | 2 tasks | 6 files |
| Phase 54.7 P13 | 36min | 3 tasks | 9 files |
| Phase 54.7 P12 | 27min | 2 tasks | 3 files |
| Phase 54.7 P14 | 52min | 3 tasks | 6 files |

## Session

**Last session:** 2026-12-10T13:05:47.318Z
**Stopped at:** Phase 54.8 context gathered
**Resume file:** /var/home/denniyahh/Github/devflow/.planning/phases/54.8-stop-state-and-recovery-integrity/54.8-CONTEXT.md

## Operator Next Steps

- See `## Operator Next Steps` near the top of this file.

## Accumulated Context

### Pending Todos

None pending in `.planning/todos/pending/` (the two phase-48 merge-back todos closed 2026-09-23).

### Roadmap Evolution

- Phase 34 edited: edited fields: title, goal, depends_on, requirements, success_criteria — rewritten after adversarial review (34-REVIEW.md); 999.76 folded in
- 999.97 filed and hotfixed (2026-08-07), no phase cycle: `devflow start --phase 35.1` was rejected by clap (`invalid digit found in string`) — the phase identifier was `u32` at 182 sites and `prompt.rs` globbed it as `{phase:02}`, so decimal phases could not be launched at all. Briefly filed as Phase 37 via `phase.add` and then withdrawn on the operator's call to fix it directly. Recording the tool defect while it is fresh: `phase.add` again placed the new entry at the document's last `---` (inside archived 999.25 prose, outside the active milestone window) and wrote neither the phase-table nor the Progress-table row.
- Phase 49 edited: edited fields: goal, success_criteria (criterion 1), execution note — Phase 49 re-scoped to a disposable GSD project with one operator checkpoint per attempt (operator, 2026-09-28)
- Phase 49.1 inserted after Phase 49: Declared checkpoint detection: replace e3f9ddd's prose heuristic (agent_result.rs marker_reports_human_gate auto-resumes any Failed reason containing blocking-human plus gate/checkpoint/halted) with an explicit checkpoint field in the DEVFLOW_RESULT marker; fixes 49-REVIEW.md CR-01; decide whether a new live attempt is needed, since Phase 49's VERIFY-01 evidence ran the heuristic binary (084625c) (URGENT)
- Phase 50.1 inserted after Phase 50: Split-Lock State-Handling Overhaul, promoted from backlog 999.130 (50-CONTEXT D-11)
- Phase 51 edited: edited fields: depends_on (Phase 50 -> Phase 50.1)
- Phase 50.1 edited: edited fields: success_criteria
- Phase 52.1 inserted after Phase 52: Stabilize for Dogfooding: make DevFlow stable enough to resume dogfooding; not dogfooded itself (operator 2026-11-11) (URGENT)
- Phase 52.1 edited: edited fields: goal, candidate scope
- Phase 53 edited: edited fields: depends_on (now Phase 52.1)
- Phase 52.2 inserted after Phase 52: Foreground runner replaces the detached supervisor (operator, 2026-11-15); carries Phase 52.1 plans 09-15, which are replanned there (URGENT)
- Phase 53.1 inserted after Phase 53: Phase 53 remediation: Phase 53 dogfood/review defects plus earmarked backlog (URGENT)
- Phase 54 edited: edited fields: requirements, success_criteria (added #330 codex and #331 antigravity discuss route, operator 2026-11-22)
- Phase 54.1 inserted after Phase 54: Pause at the stage boundary (GitHub #342), operator 2026-11-23
- Phase 54 edited: edited fields: requirements, success_criteria (added #343 answerer provenance, operator 2026-11-23)
- Phase 54.1 edited: edited fields: requirements, success_criteria (#363)
- Phase 54.2 inserted after Phase 54.1: Per-class idle budgets (GitHub #362), operator 2026-11-29
- Phase 54.1 edited: edited fields: goal, success_criteria (handoff flag and reboot auto-resume cut, gate cases pinned; operator 2026-11-29)
- Phase 54.1 edited: success criterion 4 retargeted: #363 as a repo pre-commit hook that sees the runner commit (operator 2026-11-29)
- Phase 54.1 edited: success criterion 2: a pause at a gate is refused (no gate sits between stages), operator 2026-11-29
- Phase 54.4 inserted after Phase 54.3: Continual Jev calibration (#386)
- Phase 54.5 inserted after Phase 54: Defect burn-down: auto-answer, triage text, flaky tests, close-out tooling (operator 2026-12-05)
- Phase 54.6 inserted after Phase 54: Defect burn-down: run control and state, split from 54.5 for size (operator 2026-12-05)
- Phase 56 added: devflow init (#261) and run chaining (#423) (operator 2026-12-05)
- Phase 54.5 edited after Phase 54: recast as auto-answer correctness and close-out tooling (category review), operator 2026-12-05
- Phase 54.6 edited after Phase 54: recast as unattended dead ends (category review), operator 2026-12-05
- Phase 54.7 inserted after Phase 54: Stop, state and recovery integrity (category review), operator 2026-12-05
- Phase 54.8 inserted after Phase 54: Test isolation and flaky tests (category review), operator 2026-12-05
- Phase 54.5 edited after Phase 54: Reordered: test isolation and flaky tests now 54.5 (runs first); auto-answer 54.6, unattended dead ends 54.7, stop/state 54.8, operator 2026-12-05
