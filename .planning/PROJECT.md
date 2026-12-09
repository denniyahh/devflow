# DevFlow

## What This Is

DevFlow is a Rust CLI that automates the mechanical workflow steps an AI
coding agent needs to drive a development phase end-to-end: branch creation,
agent launch, completion detection, gated human checkpoints, and cleanup. It runs a
3-stage pipeline (Plan → Code → Validate; Define and Ship removed in Phase 52), today against six supported
agents (Claude Code, OpenAI Codex, OpenCode, Pi, Antigravity, Hermes) through the modular
`AgentDriver` contract — opinionated by design,
not a universal agent platform — in either `auto` (unattended) or
`supervise` (gated) mode. Since Phase 52.2 (unreleased, 4.0.0) every run is a systemd user service
(`systemd-run --user`) whose runner holds one per-phase lifetime lock, the only liveness signal; every state write takes one
short lock, a gate answer decides only the gate it names, and a Code stage that hits a
quota denial continues under a configured fallback agent in the same worktree.

## Core Value

A coding session that outlives any one agent: the session is the repository, so when
one agent runs out of quota or budget another continues the same work, and the run
asks a human only for the decisions nothing else can make. (Restated by the operator
2026-11-08 at the v3.0.0 close; the earlier statement — "run `devflow start --phase N`
and walk away; never silently corrupt state or lose a gate decision" — stays true as a
constraint, not as the point.)

## Current Milestone: v4.0 Session Continuity

**Declared 2026-11-08.**

**Goal:** A coding session that outlives any one agent. DevFlow becomes a detached runner for one agent stage plus a
decision channel through which an agent asks DevFlow a question instead of a human; GSD owns the workflow.

**Target features:**
- Subtract and stabilize: remove Define, Ship and the after-ship hooks, the cron-resume file and `devflow ship`; fix the
  supervise gate loop (a rejection's note reaches the agent, no whole-phase re-run, a `gaps_found` verification can be
  closed from inside the run) or narrow gates to approve/abort; `cleanup`, output noise and `--version` fixed. Cut list:
  `.planning/user/V4-CUT-INVENTORY.md`.
- The question channel: an MCP tool any supported agent calls to ask DevFlow a question, with an answer path and the
  policy fixed to "operator via gate".
- Decision triage: a calibrated decision model (Jev, measured on real GSD discuss questions; Laya dropped) scores
  each question, decides above a threshold, records every decision in a ledger and escalates the residue.
- Failover generalized: any stage, rotation across agents, utilization-aware routing, a handoff prompt, the torn-line
  residuals (999.207, 999.209).

**Key context:** phase numbering continues at 52. Success is measured on a project that is not DevFlow: a month of
runs with no by-hand exception. Remote operator replies (Telegram and similar) are a later milestone. Research skipped
(operator, 2026-11-08): the scope comes from the v3.0.0 dogfood evidence; the two unknowns (how each agent consumes an
MCP tool; Jev vs Laya) are spikes in the Phase 53 and 54 discuss steps.

## Last Milestone: v3.0.0 Unattended Run Survivability (closed 2026-11-08)

**Declared 2026-09-03; closed 2026-11-08** as an override closeout (five phases' verification digests were stale from later edits; all seven reports `passed`; no `/gsd-audit-milestone` run, by operator decision). Phases 46-50.1 were released as 3.0.0 on 2026-11-03/04; Phase 51 is merged to `develop` (PR #234) and ships inside 4.0.0 — 3.1.0 was skipped (operator, 2026-11-08).

**Goal:** Prove DevFlow's `--mode auto` chain end to end on a live run, close the decision-policy
and persistence holes that would make such a run misbehave silently, then replace the
PID-addressed monitor so a stalled run is recoverable by design rather than by diagnosis.

**Why a major version.** Phase work here replaces the monitor mechanism and adds a socket path to
`state.json`, breaking state-file compatibility with 2.x. `devflow-core` is a published crate, so
the major bump is the honest semver signal rather than a cosmetic one.

**Target features:**
- The unattended decision policy reaches every Code prompt, including the loop-back path, and
  stops contradicting itself in a resumed session (999.115, 999.116)
- Base-branch and project-root inputs are validated rather than assumed (#204, #206)
- CI can reproduce the sequential load shape that catches exec-visibility races (#174)
- Concurrent state writes cannot silently lose an update (999.118)
- A gate with no consumer reports the recovery that exists instead of asserting a waiter that
  does not (#200)
- A live `devflow start --mode auto` run is recorded end to end, fork point through Ship merge
  target, against a configured base (999.119)
- Monitor liveness is answerable without a PID — GONE / STALE / ALIVE (#185)
- Token exhaustion continues the run under a fallback agent instead of ending the night (#180)

**Sequencing.** Five waves, in this order for a reason: correctness first (999.115, 999.116,
\#204, #206, #174), then survivability (999.118, #200), then the live run that measures them
(999.119), then the supervisor (#185), then failover on top of it (#180). The live run is the
instrument — landing it before the correctness fixes would measure the defects rather than the
chain. 999.116 is deliberately scheduled to resolve *against* that run, since the contradiction it
describes cannot be settled by reading source.

**Verified before scoping (2026-09-03).** Every candidate was re-checked against the v2.12.0 tree
rather than trusted from its filing. Two were dropped as already delivered: 999.90/#163 (fixed by
Phase 45's `06b42fe`) and #147 (`devflow resume --agent` already ships). #180 shrank as a result —
the driver substitution its design needs already exists. 999.119's negative-control arm is already
banked from a live run; only the positive arm and the Ship merge target remain.

<details>
<summary>Previous milestone: v2.8.0 Remaining Harness Support + Pi Dogfood — CLOSED 2026-09-03</summary>

**Delivered.** All six coding harnesses now run on the modular `AgentDriver` contract:

- **Antigravity CLI** — new `AgentKind` + driver; launches `agy` headless (stream-json,
  `--print-timeout 60m`, prompt on stdin), agent-aware `CloseRule` / idle-timeout, conformance
  enrolled (Phase 41). Plus dogfood-hygiene fixes: Phase-7 tests reap their own monitors (0
  leaked, was 43); `check-in-container.sh` passes under uid 0 from a worktree and the main
  checkout (HYG-01 / HYG-02).
- **Hermes** — new `AgentKind` + driver; launches `hermes -z "<prompt>" --yolo --accept-hooks`
  headless (Legacy monitor), process-exit + `DEVFLOW_RESULT` completion contract, conformance
  enrolled (Phase 42). The Antigravity supervised dogfood in this phase unlocked `--mode auto`
  for Antigravity at the C2 preflight gate (ANTG-04).
- **OpenCode** — stub driver completed (28 → 569 lines): real `build_command`
  (`opencode run "<prompt>" --auto --format json`), `parse_opencode_event_result` (torn-tail →
  error-anywhere → last-marker) regression-tested against three real captures, fail-closed
  `health` (requires exit-success AND a positive credential count), header-anchored
  `capabilities` probe (Phase 43). A code review found 4 fail-closed gaps — all fixed same-phase.
- **Codex** — verified end-to-end via a real `devflow resume --phase 900 --agent codex` dogfood
  that drove Code→Validate to a clean finish; surfaced gaps + 7 post-hoc review findings all
  closed; driver contract unchanged (D-04 empty diff). Shipped v2.11.0, PR #154 (Phase 44).
- **Pi** — the shipped v2.7.0 driver proven under real use: a supervised Define→Validate run
  through `--agent pi` with a witnessed reviewer-subagent dispatch and a live Validate gate; the
  two 999.85 stale comments rewritten (MAINT-01); three Pi-transport regression tests
  (marker-less, non-zero-exit, hung) (Phase 40).

Phase 45 (added mid-milestone) hardened unattended `--mode auto`: configurable base-branch
resolution so worktrees fork from the `.planning/`-tracking branch rather than a hardcoded
`develop` (AUTO-01 / 999.110); `affects_compiled_binary` scoped to Cargo workspace members
(AUTO-02 / 999.109); a shared merit-based Code-stage decision-checkpoint policy (DECN-01 /
999.94). Shipped v2.12.0, PR #203.

**Closed 2026-09-03 as `override_closeout`.** All six phases (40-45) verified/passed and the
pre-close artifact audit was clear (9 items still suppressed from a prior close). One known gap:
**DECN-01 is partially delivered** — `CODE_STAGE_POLICY` reaches the first Code pass for both
agent families but not the Claude/OpenCode `fix_prompt` loop-back, and is contradicted by
`checkpoint_auto_decide_prompt` for blocking-human gates. Both holes deferred by operator
decision to backlog **999.115** / **999.116**; AUTO-01's live `--mode auto` end-to-end run
deferred to **999.119**. Milestone audit: `.planning/milestones/v2.8.0-MILESTONE-AUDIT.md`
(status `tech_debt`). Full phase detail archived to `.planning/milestones/v2.8.0-ROADMAP.md`;
phase dirs to `.planning/milestones/v2.8.0-phases/`.

</details>

<details>
<summary>Previous milestone: v2.7.0 Pi End-to-End + Driver Contract Completion — CLOSED 2026-08-18</summary>

**Delivered.** The `AgentDriver` migration is finished and **Pi** runs end-to-end. Phase 37.1
(research spike) returned a **VIABLE** verdict for `@bacnh85/pi-subagent`; Phase 38 removed
`AgentAdapter` + `DriverShim`, wired `InteractivityMode`, and fixed 999.107; Phase 39 landed the Pi
pipeline (provider-aware health, `Legacy` launch, subagent dispatch with no drain gate).

**Target features:**
- Phase 37.1 — Pi subagent-extension spike (research): verdict **VIABLE** (`@bacnh85/pi-subagent`).
- Phase 38 — driver contract completion (999.106 + 999.107).
- Phase 39 — Pi end-to-end: `devflow start --agent pi` completes the pipeline.
- `999.94` (tentative) — unattended `decision` checkpoint takes the first option blindly (carried).

**Closed 2026-08-18, released as `v2.7.0`** (signed tag; `Cargo.toml`/`Cargo.lock` at 2.7.0).
Full phase detail archived to `.planning/milestones/v2.7.0-ROADMAP.md`; phase dirs to
`.planning/milestones/v2.7.0-phases/`.

</details>

<details>
<summary>Previous milestone: v2.6.0 Multi-Agent Adapter Migration — CLOSED 2026-08-16</summary>

**Goal:** Replace the thin `AgentAdapter` trait with a driver architecture that onboards new
agents without agent-specific logic leaking into core — and prove it by onboarding **Pi** as the
first newly-supported agent. The full modular `AgentDriver` refactor (backlog 999.31) is sequenced
*after* the first concrete new driver.

**Target features:**
- Phase 36 — **Pi** support (first new agent driver, alongside Claude/Codex/OpenCode) + three
  small items in the same code this phase touches: 999.67 (agent result parsing lets an agent plant
  its own Layer-0 provenance; XS), 999.96 (`release --check` can't catch a forgotten version bump;
  S), and 999.104 (release-signing key workflow; the SPEC settles the one-line-probe vs. two-key
  question).
- Phase 37 — 999.31 (Modular Agent Driver Architecture: capability discovery, driver-owned prompt
  rendering, command building, completion parsing, health probes, shared conformance suite), with
  Pi from Phase 36 as the second native implementation (999.31 D-02). 999.94 (unattended `decision`
  checkpoints take the first option blindly; HIGH) pencilled here.

**v2.6.0 is a planning label**, next minor after the last shipped v2.5.0 — the actual crate version
is still derived automatically from conventional-commit classification at release time
(`version.rs`), per this project's established versioning policy; it may not land exactly here.

</details>

<details>
<summary>Previous milestone: v2.5.0 Loop-Termination and Release Hardening — CLOSED 2026-08-15</summary>

**Shipped and released** (v2.5.0 tag exists). Closed five confirmed loop-termination / release
defects and one concurrency-blind-spot investigation (999.77, 999.78, 999.79, 999.83, 999.84,
999.86, 999.87). Full phase detail archived to `.planning/milestones/v2.5.0-ROADMAP.md`.

**Delivered.** The Code↔Validate loop's failure-gating mechanics and the release-signing preflight
now behave as documented and are regression-tested; the drain gate's concurrency blind spot was
measured against real production captures (999.83 / Phase 35.3).

</details>

<details>
<summary>Previous milestone: v2.4.0 Resume Unattended Dogfooding — CLOSED 2026-08-06</summary>

**Shipped as a planning milestone; not released.** At close the workspace version was still
`2.3.0`, `CHANGELOG.md` had no 2.4.0 section, the work sat unmerged on `feature/phase-34`, and no
`v2.4.0` tag existed. Closing the milestone archived the planning artifacts; cutting the release is
a separate operation on the project's real release path. Released separately the same day: tagged,
GitHub Release published, `devflow-core` and `devflow` published to crates.io.

**Delivered.** The Code↔Validate loop no longer false-gates on healthy work (999.66), loop-back fix
selection reads the worktree (999.65), Validate's reported outcome reflects derived status rather
than the agent's self-report (999.74), all five stages joined the stream-json launch path on real
captures (999.73), and Layer 0 verification works in worktree mode (999.76).

**Closed as `override_closeout`.** Both phases verified and the pre-close artifact audit was clear,
but DOGFOOD-04's traceability row remains `Pending` and no `/gsd-audit-milestone` was run. See
`.planning/MILESTONES.md` § Known Gaps — chiefly 999.84 / DEN-106, an unguarded call site whose
correctness rests on construction rather than a regression test, now carried into v2.5.0 Phase 35.

<details>
<summary>Original v2.4.0 milestone definition (declared 2026-08-04)</summary>

**Goal:** Close the structural defects blocking unattended, multi-wave `devflow start` runs, so
dogfooding can safely resume. All four items are pre-existing defects found during the Phase 29
dogfood run and Phase 31 planning — none are new regressions from the `gsd-hygiene` milestone.

**Target features:**
- Phase 33 — 999.65 (Validate→Code loop-back issues an impossible `--gaps-only` command on a
  mid-arc phase — confirmed live in the Phase 29 dogfood run, an unresolvable gate) + 999.66
  (`consecutive_failures` never resets across a loop-back, false-gating any 3+ wave phase at
  wave 3 regardless of actual outcome)
- Phase 34 — 999.73 (widen the Phase 30/31 stream-json launch path beyond `Stage::Code` — needs
  real per-stage captures and a re-derivation of the drain-gate reasoning, not just a flag flip)
  + 999.74 (`classify_validate_outcome` trusts the agent's self-reported `verdict` over its own
  derived status, a trust-inversion in the same class as 999.67)

**v2.4.0 is a planning label**, next minor after the last shipped v2.3.0 — the actual crate
version is still derived automatically from conventional-commit classification at release time
(`version.rs`), per this project's established versioning policy; it may not land exactly here.

</details>

</details>

## Requirements

### Validated

- ✓ ROADMAP.md layout restructured so `gsd-tools`' milestone-scoped parsers
  (`roadmap.analyze`, `milestone.complete --dry-run`) correctly find the active milestone's own
  phases instead of misfiring (backlog 999.72), and a `## Progress` table exists so the
  roadmap-derived completion check is used instead of the legacy STATE.md two-scale comparison
  (999.72a) — gsd-hygiene milestone, Phase 32. The fix landed incidentally via
  `gsd-roadmapper`'s own milestone-creation write; Phase 32's own work was confirming it,
  closing the 999.72/999.72a backlog entries, and documenting a durability convention in
  CLAUDE.md for future milestone boundaries.
- ✓ 5-stage GSD-native pipeline (Define→Plan→Code→Validate→Ship), `Mode`
  (auto/supervise) with forced-gate-on-repeated-failure — Phase 11
- ✓ File-based human gate protocol (write/poll/ack, 7-day timeout) — Phase 11
- ✓ Agent-agnostic adapters (Claude Code, Codex, OpenCode) — Phase 11
- ✓ Hybrid git-based SemVer (`version.rs`), hardened against workspace +
  array-of-tables `Cargo.toml` shapes — Phase 11, hardened in Phase 12
- ✓ Crash-safe state persistence (atomic temp+rename `save_state`) — Phase 12
- ✓ Argv-based agent spawn (no shell interpolation of agent-controlled
  data) — Phase 12
- ✓ crates.io publish-readiness (metadata, `--dry-run`, `cargo package`) —
  Phase 12, publish itself intentionally held until Phase 15 (OSS readiness)
- ✓ Reliable terminal finalization, reviewed external post-condition probes,
  retained attempt evidence, deterministic doc/runtime invariants,
  worktree-aware CLI behavior, attempt history, and persistent gates — Phase 16
- ✓ Fail-closed outcome pipeline: typed agent outcomes incl. ResourceKilled/
  AgentUnavailable with exhaustive outcome→action policy, `Unknown`
  non-advance, per-loop infra-failure counter, preflight readiness gate, and
  build provenance + self-dogfood staleness gate — Phase 17 (AC-4 narrowed:
  security-artifact + reviewer-set preflight checks deferred to Phase 18)
- ✓ Dogfood reliability hardening: project-aware `doctor` reconciliation,
  monitor liveness (`State.monitor_pid` + `liveness()` predicate consumed by
  both `status` and `doctor`), Code↔Validate safety-gate reachability
  (`transition_resets_consecutive_failures`), Layer 0/Validate verdict
  reconciliation, worktree-aware build staleness enforcement, preflight-gate
  re-run wedge fix (bounded `preflight_retries`) — Phase 18, v1.5.0
- ✓ Release integrity + `main.rs` decomposition: `.devflow/` artifact hygiene
  (path/username redaction via a single `ensure_devflow_dir()` chokepoint),
  `commit_path` no-longer-allows-empty commits, `main.rs` split 8,467 → 7
  focused modules with zero behavioral change (single shared `ENV_MUTEX`
  preserved across the split), AI change acceptance contract — Phase 19,
  v1.6.0
- ✓ Release correctness + operator control: `VersionBump` rewrites workspace
  member self-pins by construction (20a), `cleanup --force` is fail-closed on
  any live agent/monitor with bounded-backoff retry (20b), `devflow start
  --until <stage>` gives a clean stop point short of Ship (20c), `devflow
  release --check` read-only preflight (self-pin, divergence, publish order,
  signing viability) (20d), `devflow ship --phase N [--force]` manual
  override reusing `finish_workflow` when the monitor is dead (20e) — Phase
  20, v1.7.0
- ✓ End-to-end dogfood blockers: `compute_version` derives from the highest
  *reachable* semver tag plus conventional-commit classification and refuses on
  an unreachable baseline (25c), a major bump opens a human gate and never
  ships unattended, `enforce_build_staleness` is adjudicated once at `start`
  rather than per stage (25b), `ensure_base_ref_current` repairs a stale base
  via a compare-and-swap `git update-ref` behind a repository-wide
  checked-out predicate (25a), `doctor` / `gate sweep --reap-strays` filter the
  structural `/proc` census against a machine-wide registry-reachable pid set
  so a live registered monitor can no longer be reported or SIGKILLed as an
  orphan (25d), the 999.47 cmdline-inheritance CI flake is closed under an
  11-observation streak with human sign-off (25e), and CONTRIBUTING.md's
  release procedure no longer drifts from what 25c implements (25f) — Phase 25,
  shipped v2.1.0
- ✓ The 999.64 arc (a DevFlow-driven phase containing a multi-plan wave
  completing without orphaning delegated work): a Claude `stream-json` (JSONL)
  parser reads Layer-1 verdict, rate-limit classification, `is_error`
  attribution, and `session_id` without regressing the single-document path
  (Phase 30), then a pipe-owning Rust monitor puts that parser on the actual
  production Code-stage launch path — bidirectional `stream-json` argv,
  stdin released only once a `DEVFLOW_RESULT` marker lands in a top-level
  `result` AND the background-task list has drained, a nonce-canary guard
  distinguishing "the behaviour is gone" from "the guard could not run," and
  stream-vs-exit-code arbitration with a `--legacy-claude-launch` opt-out
  (Phase 31). Live acceptance run passed on attempt 1, verified independently
  from git — Phase 31, milestone v2.3.0, shipped v2.3.0. Not yet proven beyond
  the Code stage (999.73, backlog).

- ✓ Loop-back correctness for multi-wave Validate→Code cycles (DOGFOOD-01 +
  DOGFOOD-02, validated in Phase 33): the Validate→Code loop-back distinguishes
  a mid-arc phase (no `{N}-VERIFICATION.md` — issues plain `/gsd-execute-phase
  {N}`) from one with genuine recorded gaps (issues `--gaps-only`), reading that
  signal from the phase's *worktree* rather than the main checkout, since
  `.planning/` is tracked and an in-flight phase's artifacts exist only on its
  own branch; and `consecutive_failures` resets on wave-by-wave forward progress
  measured from a persisted commit-count baseline, so a healthy 3+ wave phase no
  longer false-gates at wave 3 while a genuinely repeated failure still gates.
  Evidence is unit-level (4/4 ROADMAP criteria, 20/20 plan truths). Every test
  drives a tempdir with `PATH` neutralized and builds its "worktree" with
  `create_dir_all` rather than a linked `git worktree` — the end-to-end claim
  ("a 3+ wave unattended `devflow start` phase completes") awaits a real
  dogfood run against this binary.

- ✓ **DOGFOOD-03** — every stream-json stage joined the launch path on real per-stage behavioural
  evidence, with committed PII-scrubbed production captures and per-stage drain analysis, rather
  than on a flag flip — v2.4.0 (Phase 34). The campaign refuted its own premise (zero
  `background_tasks_changed` events across 1063, despite 8 sub-agent dispatches) and that was filed
  as 999.83 rather than absorbed.
- ✓ **DOGFOOD-04 (core claim)** — Validate's reported outcome reflects derived status, not the
  agent's self-reported `verdict` — v2.4.0 (Phase 34), via the status-gated graft and the
  exhaustive classifier, both with live tests and negative controls. **Not fully ticked:** its
  traceability row stayed `Pending` at close because 999.76's second call site has no regression
  guard (999.84 / DEN-106).
- ✓ **HARDEN-01, HARDEN-02, HARDEN-03, HARDEN-04, HARDEN-05, HARDEN-07** — the Code↔Validate loop's
  failure-gating mechanics and the release signing preflight are now enforced by regression tests
  rather than correctness-by-construction: an unmeasurable `git` failure no longer forges a fresh
  baseline or misclassifies a successful agent (999.77/999.87), a never-reset per-phase
  Validate-failure total bounds the loop independent of trivial commits (999.78), a run-scoped
  content fingerprint makes a stale `{N}-VERIFICATION.md` detectable so `--force` no longer inherits
  a stale verdict (999.79), the worktree-mode `GateReview` checkpoint call site is
  revert-and-fail regression-tested (999.84), and `release --check`'s signing result comes from a
  real `ssh-keygen -Y sign` probe, not a predictor that had already false-negatived live twice
  (999.86) — Phase 35, v2.5.0. HARDEN-03's fingerprint keys on artifact bytes rather than run
  identity; that residual gap is filed as its own follow-up, Phase 35.2 (999.89).
- ✓ **PIDG-01, MAINT-01** — the shipped Pi driver (`devflow start --agent pi`, v2.7.0) survived a
  real supervised Define→Code run with a witnessed reviewer-subagent dispatch and a live Validate
  gate (the operator's file-based answer, 40-UAT.md), the two 999.85 protected comments were
  rewritten to cite the structural `verdict: None` defences — the classifier's enumerated status
  position and the graft's status filter — instead of the mechanism Phase 34 deleted (keeping the
  instruction intact and unweakened), and three Pi-transport regression tests (marker-less,
  non-zero-exit, hung) closed the failure-mode gap (D-05) — Phase 40, milestone v2.8.0.
- ✓ **OPCD-01, OPCD-02, OPCD-03** — the OpenCode stub driver is complete: `build_command` emits
  the real headless `opencode run "<prompt>" --auto --format json` argv; completion/verdict is
  parsed by `parse_opencode_event_result` (torn-tail → error-anywhere → last-marker precedence)
  regression-tested against three real captures (`opencode_success.jsonl`,
  `opencode_tool_use.jsonl`, `opencode_error.jsonl`) plus one derived marker fixture, not an
  assumed schema; `health` fails closed on `opencode providers list` requiring both a successful
  exit status AND a positive parsed credential count (not exit code alone, not the free-model
  catalog); `capabilities` probes `opencode agent list` for a genuine header-anchored
  subagent/all-mode marker, failing closed to `false` on any probe failure; `OpenCodeDriver`
  passes the shared 6-driver conformance suite with real (non-default) trait bodies — Phase 43,
  milestone v2.8.0. A code review (`43-REVIEW.md`) found 4 Warning-severity gaps in the initial
  implementation (exit-status ignored, an ANSI stripper unsound on non-SGR sequences, two
  unanchored substring matches) — all 4 fixed same-phase (`43-REVIEW-FIX.md`), independently
  re-verified against source by both a fresh code-reviewer pass and the phase verifier.

- ✓ **ANTG-01, ANTG-02, ANTG-03, ANTG-04, HYG-01, HYG-02** — `--agent antigravity` resolves
  end-to-end and launches `agy` headless (stream-json in/out, `--print-timeout 60m`, prompt on
  stdin, no `-p`); completion parsed from the event stream with an honest process-exit fallback
  and a marker-less run never advances; passes the shared 6-driver conformance suite; the
  Antigravity supervised dogfood measured event cadence (raised the idle floor to 300s for
  workspace test passes) and confirmed the 60m print-timeout holds, which unlocked `--mode auto`
  for Antigravity at the C2 gate. Phase-7 integration tests now reap their own `devflow start`
  monitors (0 leaked, was 43) and `check-in-container.sh` passes under uid 0 from both a worktree
  and the main checkout — Phases 41-42, milestone v2.8.0.
- ✓ **HRMS-01, HRMS-02, HRMS-03** — `--agent hermes` resolves end-to-end (enum / FromStr /
  Display / serde / `driver_for` / `agent_program`) and launches
  `hermes -z "<prompt>" --yolo --accept-hooks` headless with `HERMES_ACCEPT_HOOKS=1` on a Legacy
  monitor; completion is process-exit + the `DEVFLOW_RESULT` prompt contract (no `parse_completion`
  override) and a marker-less run never advances; passes the shared 6-driver conformance suite —
  Phase 42, milestone v2.8.0.
- ✓ **CODE-01** — `--agent codex` verified end-to-end: a real `devflow resume --phase 900 --agent
  codex` dogfood drove a throwaway phase's Code and Validate stages to a clean finish (2 real
  commits, 0-finding review, passing validation); the `phase7_cli.rs` and `pre_push_signing_policy.rs`
  stale assertions the run surfaced are closed with cited commits; the Codex driver contract is
  byte-unchanged from `develop` (D-04). Post-execution adversarial + canonical code review found 7
  further defects — all fixed and regression-tested. Shipped v2.11.0, PR #154 — Phase 44,
  milestone v2.8.0.
- ✓ **AUTO-01, AUTO-02** — worktree creation forks from the branch tracking `.planning/` via a
  configurable `config::base_branch` resolver (env `DEVFLOW_BASE_BRANCH` > `.planning/config.json`
  > `develop`), resolved once and fed to both the fork point and the git-flow merge target so they
  cannot drift; four run-scoped `git_flow_for_run` consumers read the persisted `State::base_branch`;
  `affects_compiled_binary` inspects only Cargo workspace members (`crates/*`) plus root build
  files, ignoring `.planning/spikes/`. Verified at unit/integration level with a real fork-point
  negative control; the live `devflow start --mode auto` end-to-end run is deferred to backlog
  999.119. Shipped v2.12.0, PR #203 — Phase 45, milestone v2.8.0.
- ✓ **INFRA-01, VALID-01, VALID-02** — CI gains an advisory `Sequential 2-CPU check` job that runs
  `scripts/check.sh` `fmt → clippy → test` in one job under `taskset -c 0,1`, with the pin defined
  once in `scripts/lib/ci-cpus.sh` and sourced by both CI and the local gate; the three parallel
  jobs still run, and the new job is not a required check. A configured `base_branch` naming a
  computed revision (`develop~1`, `develop@{0}`, `develop^{}`) is refused by asking git for a ref
  (`show-ref --verify` on `refs/heads/{base}`) rather than a revision; `devflow stop` accepts the
  positional `[PROJECT]` root as `start`, `resume` and `status` do. Verified 3/3, no overrides.
  **Not claimed:** that the advisory job has caught the 999.47 race. **Not delivered:** C-05/C-07
  are deferred to GitHub #207 — the raw `base_branch` value still reaches `git worktree add`.
  Merged to `develop` via PR #208 — Phase 46, milestone v3.0.0.
- ✓ **DECN-02, DECN-03** — the unattended decision policy reaches the Validate loop-back Code prompt
  on the four adapters routed through `render_claude_style` (claude, opencode, hermes,
  antigravity): `fix_prompt`'s `FullExecute` arm carries `CODE_STAGE_POLICY`, decided by one helper
  (`code_policy_applies_to_fix_arm`) that both renderers consult, while `GapsOnly` and `AuditFix`
  still omit it; codex and pi were already correct. Who may resolve a `blocking-human` gate has one
  definition, `GATE_RESOLUTION_RULE`, spliced into `CODE_STAGE_POLICY` and restated affirmatively
  by `checkpoint_auto_decide_prompt`; a delivery test captures each turn from its production
  constructor and failed on the pre-fix tree. The package-verification prohibition is
  unconditional and pinned verbatim. The completion protocol puts the required decision reasoning
  above a last-line `DEVFLOW_RESULT`, with the result parser unchanged. Guarded by `insta`
  baselines run under `INSTA_UPDATE=no` with `INSTA_FORCE_UPDATE` cleared. Verified 39/39 with one
  operator-accepted override (three later gate-detector review fixes) — Phase 47, milestone
  v3.0.0; merged to `develop` via PR #213. **Closure limits:** DECN-03 closes for claude alone (the
  resume route is gated on `AgentKind::Claude`), and which instruction a model actually follows is
  not settled by source — that behavioural arm resolves against Phase 49's live run under
  `47-PHASE49-OBSERVATION.md`'s evidence standard.
- ✓ **SURV-01, SURV-02, CHKPT-01, CHKPT-02, TEST-01** — two writers for one phase can no longer
  silently lose a state update: state and gate writes use collision-retrying sibling temp files, gate
  responses publish first-answer-wins, `start` owns the phase lock before any effect, and `start` and
  `resume` both refuse, under that lock, to launch over a run whose recorded monitor or agent is alive, leaving the
  state and pid files byte-identical (a second-writer test failed pre-fix; the single-writer control
  round-trips). Gate verbs (`approve`/`reject`/`stop`/`sweep`) check for a live waiter and, with none,
  say so and name the repair instead of asserting one; the #200 wedge is reproducible on demand and
  pinned both ways. Preflight and resume share one fence-aware checkpoint parser, and a human-only
  checkpoint added after Code's preflight parks at a human gate. Process-global `PATH` mutation moved
  into child processes, with a clippy `disallowed-methods` ban on new `set_var`/`remove_var`.
  Verified 7/7 on 2026-09-23 after gap closures 48-18..48-20 — Phase 48, milestone v3.0.0; merged
  to `develop` via PR #218 on 2026-09-24, with four CI timing-race fixes. **Closure limits:** the agent-exit → `advance` lock-free window (999.136),
  a state file that will not load hiding a live monitor from `start` (999.139, reproduced; ruled
  outside the criterion by the operator), `stop` in a lock-free run (999.138) and a recycled pid
  falsely refusing `resume` (999.143) stay backlog; SURV-01's field arm is observed, not settled,
  in Phase 49; TEST-01's two-CPU full-suite run is a sanity check, not proof the flakes cannot recur.
- ✓ **VERIFY-01** (999.119) — a real `devflow start --mode auto` run was recorded end to end against
  a configured base on a throwaway GSD project and private repo: one fork point, `Holds`, unattended
  progression apart from the operator-approved Define and Code gates, Ship answered by `--yes-ship`,
  a local first-parent merge into the configured base, and a PR to `main`; the negative arm with
  the same binary still forks from `develop` (attempt 3 of 3, `49-LIVE-RUN.md`). DECN-03's
  behavioural arm was observed **Followed** for claude. Verified 5/5 on 2026-10-09 — Phase 49,
  milestone v3.0.0. **Closure limits:** one sample of one agent, run by a binary built from
  `084625c`; the Ship PR-base wording and the gate-notify path changed afterwards and are covered by
  tests only; the checkpoint detector the run relied on is replaced in Phase 49.1 (CR-01), which
  is unmeasured live unless 49.1 re-runs; notify follow-ups in backlog 999.154, tooling hardening
  in 999.152.
- ✓ **SUPV-01** (#185) — monitor liveness is answerable from disk state alone, without a PID, as
  GONE / STALE / ALIVE: a per-launch Unix socket under the cache dir, probed by `status`, `stop`,
  `cleanup` and `doctor`, each non-ALIVE answer naming its repair — Phase 50, milestone v3.0.0.
  **Closure limits:** a real takeover of a stale supervisor was never driven live.
- ✓ **SURV-03, SURV-04, SUPV-03, SUPV-04, SUPV-05** — every state change takes one short OS lock
  with a re-read, so an update made while another writer waited is not lost; a gate answer decides
  only the gate it names (fresh 16-hex ids, wrong answers quarantined, never consumed); a pending
  supervisor is probeable before it is recorded and a superseded one writes nothing and ends its
  agent; the Phase 50 review residuals are fixed or accepted with a recorded reason — Phase 50.1,
  milestone v3.0.0. Verified 12/12 with one operator override (the live-run criterion: attempt 2
  shipped on the final source but was not unattended). **Closure limits:** 999.172-177 open.
- ✓ **SUPV-02** (#180) — a Code-stage rate limit hands the same stage to a configured fallback agent
  (`--fallback-agent` or `devflow.toml` `fallback_agent`) in the same worktree and branch, with no
  reset, stash or rebase; the fallback reruns the delivery canary and gets no primary session id. A
  refused handoff takes the rate-limit cron arm; a relaunch that fails after the handoff commit ends
  at a gate. Folded in: idle-timeout failures keep their cause (999.102), a torn capture line is never
  read as a rate limit (999.71), notify follow-ups (999.154). Verified 114/114 on 2026-11-08 — Phase
  51, milestone v3.0.0. **Closure limits:** at verification, tests and fixtures only; on 2026-11-08 one live probe on the merged
  build (`fad00ff`) failed over claude → codex on a synthetic denial and codex finished the interrupted
  Code stage (`.planning/audits/2026-11-08-live-failover-probe.md`); the dogfood run's real rate
  limit had no fallback configured (999.186); Plan-stage
  continuation was dropped from scope; open follow-ups in backlog 999.183-187 (999.186: nothing acts
  on the cron instructions yet; 999.187: an ordinary in-supervisor launch failure ends ungated).

### Partially delivered

- ◐ **DECN-01** (999.94) — a shared merit-based Code-stage decision-checkpoint policy
  (`CODE_STAGE_POLICY`) that forbids blind positional selection, treats "recommended" as evidence
  not verdict, demands the comparison that produced the choice, and carves out blocking-human /
  package-verification checkpoints. It reaches the first-pass Code prompt for both agent families
  (`code_stage_prompt` + `workflow_code_prompt` FullExecute). **Not delivered:** it does not reach
  `fix_prompt` (the Claude/OpenCode post-Validate-failure loop-back — the primary agent's common
  path), and `checkpoint_auto_decide_prompt` grants blocking-human authority the policy withholds
  in the same resumed conversation. Both holes deferred by operator decision to backlog **999.115**
  / **999.116** — Phase 45, milestone v2.8.0. **Both holes closed in v3.0.0** as DECN-02 and
  DECN-03 (Phase 47, see Validated); DECN-03's closure covers claude only, and its behavioural arm
  stays open against Phase 49.

### Active

**v3.0.0 Unattended Run Survivability** — declared 2026-09-03. Requirement IDs in
`REQUIREMENTS.md`; the backlog/issue each traces to is named inline. Phases 46-48 delivered
seven of the ten (#174, #204, #206, 999.115, 999.116, 999.118, #200), plus 999.125, 999.126 and
999.38 promoted into Phase 48; those moved to Validated.

**v4.0 Session Continuity** — declared 2026-11-08. Requirement IDs in `REQUIREMENTS.md`.

- [x] Subtract and stabilize (CUT, GATE, OPS) — Phase 52, complete 2026-11-11 (verification and UAT passed; unreleased: ships as 4.0.0)
- [x] Foreground runner replaces the detached supervisor (inserted, no REQ IDs; carries 52.1's plans 09-15) — Phase 52.2, complete 2026-11-17 (verification passed 8/8; unreleased: ships as 4.0.0)
- [ ] The question channel: an MCP ask tool with an operator-gate answer path (ASK)
- [x] Decision triage with a calibrated model and a decision ledger (TRIAGE) — Phase 54, complete 2026-11-27 (verification passed 133/133; unreleased)
- [ ] Failover generalized to any stage with rotation and utilization-aware routing (FAIL)

v3.0.0's ten items were all delivered; #185 (SUPV-01) moved to Validated at its close.

Carried-forward follow-ups NOT in this milestone (backlog): **999.120** (one residual ambient
`git_flow_for_project` re-resolution in the Validate loop-back), **999.121** (OpenCode has no
`devflow start`-level marker-less regression test). Filed by Phase 47 and closed by Phase 48 as
CHKPT-01/CHKPT-02: **999.125** and **999.126**. Phase 48 left 999.136-999.139, 999.141-999.143
in the backlog. Phase 46's C-05/C-07 are deferred to
GitHub #207. Promote with `/gsd-review-backlog` when ready.

*(Historical note on how the project reached this point: **The v2.3.0 milestone was CLOSED
2026-08-04**,
bounded from the start (declared 2026-08-02) — it closed when the 999.64 arc
landed (Phase 30 + Phase 31). This is the first milestone in this project
actually archived, hand-corrected — see ROADMAP.md and
`.planning/milestones/v2.3.0-ROADMAP.md` for why `gsd-tools milestone.complete`
itself was bypassed (filed as upstream GSD-core issue ledger entry 16).
Immediately after, the full project history was retroactively archived the
same day: **v2.0.0** (phases 12-25, 27, 28 — the milestone's own existing
table just hadn't been kept current past Phase 20) and a **retroactively
declared v1.0** (phases 1-11, which shipped before this project used the
milestone concept at all). Phase 26 (closed partial, not shipped) moved to
`.planning/superseded/26-release-cut-automation/`; Phase 29 (aborted, no
directory) needed no move. `.planning/phases/` now holds only active backlog
(`999.x`) directories — every numbered phase (1-31) is archived. See
`.planning/MILESTONES.md` for the full index.
Hermes Support, previously slotted as "Phase 18," was rescoped out during
the 2026-07-20 reprioritization to Dogfood Reliability Hardening and now
sits in the backlog as `999.1` — it is NOT automatically next; backlog
items require `/gsd-review-backlog` promotion. **The `gsd-hygiene` milestone
(GSD Workflow Hygiene, Phase 32) declared and closed the same day, 2026-08-04**
— intentionally unversioned, `.planning/`-documentation-only, closing backlog
999.72/999.72a. `milestone.complete` ran cleanly this time (unlike v2.3.0's
close), confirming the fix. See `.planning/milestones/gsd-hygiene-ROADMAP.md`.)*

### Out of Scope

- Bootstrap tooling (`new-project`, `map-codebase`) — deferred to its own
  future phase; no detailed requirements exist yet (Phase 12 CONTEXT.md,
  2026-07-08)

## Context

- Originally built around `tmux` for agent launching; Phase 11's GSD-native
  refactor replaced this entirely with direct process spawning + a monitor
  daemon (`monitor.rs`) that captures stdout/stderr/exit/pid to files and
  invokes `devflow advance` on completion. `tmux` is no longer a runtime
  dependency.
- The CLI surface was substantially cut and rebuilt in Phase 11, then expanded
  through Phase 16. Operator commands at the v3.0.0 close: `start`, `resume`, `stop`, `gate`
  (`list`/`show`/`approve`/`reject`/`sweep`), `logs`, `history`, `parallel`, `reference`,
  `cleanup`, `status`, `list`, `recover`, `doctor`, `test`, `release`, `ship`, `evidence`;
  `advance` and `__monitor` are hidden/internal. `sequentagent` was removed (Phase 51 guards
  against its return). Evidence tier and v4.0 disposition per command:
  `.planning/user/V4-CUT-INVENTORY.md` (2026-11-08).
- Workspace version is `3.0.0` (shipped 2026-11-03/04, tag `v3.0.0`, signed; `develop` carries Phase 51 untagged). Earlier: `2.6.0` shipped 2026-08-16.
  Code/docs historically over-claimed "v2.0.0" as current; Phase 12 corrected
  this. The `v2.0.0` label named an **open-ended** milestone rather than a
  bounded arc — decided 2026-07-23 (ROADMAP.md "Milestone stays open") — and
  on that basis it spanned the 2.0.0, 2.1.0 and 2.2.0 releases, each a minor
  bump because nothing in them was inherently breaking. **That milestone was
  closed 2026-08-02.** The **v2.3.0** milestone, unlike its predecessor, was
  bounded from declaration: it closed 2026-08-04 when the 999.64 arc landed
  (Phase 30 + Phase 31). Phase 31 changed DevFlow's internal launch path and
  agent adapter rather than the CLI surface, so v2.3.0 shipped as a minor
  bump; the `3.0.0` slot stays reserved for a genuinely breaking change,
  whenever that lands. No milestone has been declared yet for whatever comes
  next — see `/gsd-new-milestone`.
- `.planning/REQUIREMENTS.md` is created fresh per milestone by `/gsd-new-milestone` and
  archived at close to `.planning/milestones/v[X.Y]-REQUIREMENTS.md`. v2.8.0 used formal REQ-IDs
  (ANTG-*, HRMS-*, OPCD-*, CODE-01, AUTO-*, DECN-01, PIDG-01, MAINT-01, HYG-*).

## Constraints

- **Tech stack**: Rust 2024 edition, workspace of `devflow-core` (lib) +
  `devflow-cli` (binary). Dependencies: serde, clap, thiserror, tracing (zero
  network deps).
- **Runtime**: `git` required; no `tmux` dependency since Phase 11.
- **Build**: `cargo build --release` → single static binary (~20MB).
- **Versioning**: git-derived SemVer via `version.rs` — the version derives
  from the highest reachable semver tag (ancestry-checked, semver-ordered,
  never `git describe`) plus the conventional-commit intent of the commits
  added since that baseline was released. The version file (`Cargo.toml`) is
  a derived **output** that `VersionBump` writes, not an input `compute_version`
  reads. A major bump opens a human gate inside preflight and never ships
  unattended. (Phase 25, D-06/D-07/D-09/D-11 — supersedes the June 2026
  commit-message-derivation ban, lifted 2026-07-27.)

## Key Decisions

| Decision | Rationale | Outcome |
|----------|-----------|---------|
| Replace tmux-based agent launch with direct process spawn + monitor daemon | tmux launcher had a monitor deadlock bug; direct spawn + file-based capture is simpler and testable | ✓ Good |
| File-based gate protocol instead of a live RPC/socket | Human response can come from any interface (Hermes, manual file drop, future UI) without DevFlow depending on any one of them | ✓ Good |
| Hold `cargo publish` until Phase 15 (OSS readiness) — after MVP loop (13) + observability (14) | Publishing is irreversible — a version can never be reused or unpublished; first public release should be reliability-hardened and documented | — Pending |
| MVP restructure (2026-07-14): Phase 13 → MVP Core Loop, old 13 → 15 | Priority is dogfooding the core loop on real projects again; OSS packaging is worthless until the loop it packages works end-to-end | — Pending |
| Reintroduce a minimal `devflow.toml` | Phase 16 required typed reliability knobs while preserving hardcoded git-flow branch constants; environment variables override project values | ✓ Good |
| Defer bootstrap (`new-project`/`map-codebase`) out of Phase 12 | Genuinely unscoped — no detailed requirements exist yet; inventing them would be speculative | — Pending |
| Hoist `ENV_MUTEX` into one shared mutex during the `main.rs` split (Phase 19) | Three independent `static Mutex<()>` definitions were sound only by accident (each guarded a disjoint variable set); per-module mutexes would have silently broken the serialization 19i's fix depended on | ✓ Good |
| Split `main.rs` as flat sibling modules, not a `commands/` subdirectory (Phase 19) | Mapping Phase 18's plans onto proposed clusters showed pipeline state machine absorbed 3 of 7 plans vs. commands' 2 — a subdirectory buys zero wave reduction | ✓ Good |
| Tighten `cleanup --force`'s liveness guard to fail-closed on ANY live agent pid, not just Healthy/BetweenStages monitor states (Phase 20b, cross-AI review) | `Liveness::Unknown` (no recorded monitor) and `Stuck` (dead monitor) both still mean the agent process could be alive; a monitor-state-only guard left a real deletion-race hole | ✓ Good |
| Reuse `finish_workflow` verbatim for the manual `ship --phase` override rather than reimplementing Ship logic (Phase 20e) | The existing fail-closed terminal-Ship contract (retry-gate-reopen, `workflow_finished` emission) already does exactly what a second out-of-process trigger needs; reimplementing risks drift between the monitor-driven and manual paths | ✓ Good |
| Never honour an operator-set `GIT_DIR` — scrub the repository-local git vars unconditionally at `Command` construction (Phase 27, D-03) | `GIT_DIR` outranks `current_dir()`, so `mutating_project_root` — the guard added expressly to stop `release --execute`/`sync` acting on an unnamed repo — compared two paths, saw a match, and passed while the executor pushed and published against a different repository. Honouring the variable would have preserved that bypass | ✓ Good |
| Scrub at construction, apply `.envs(...)` after (Phase 27, WR-03 fix) | Ordering is load-bearing: it makes the scrub the default while still letting an adapter that *deliberately* sets one of these vars win — which is what keeps Codex's unsigned-commit override working | ✓ Good |
| Acceptance run exercises the Code stage only, not all 5 pipeline stages (Phase 31, D-10) | Code is where 999.64 was observed and the only stage that backgrounds — widening to other stages on zero evidence would extend the adapter to four stages the parser has never actually been exercised against | ✓ Good |
| Pass criterion is "both plans produce a SUMMARY.md AND both merge," not "the stage reported Success" or "both completions observed in the stream" (Phase 31, D-18) | Both rejected substitutes were identified as signals that could pass while the underlying orphaning defect was still present — the completion oracle had already scored the original 999.64 failure as Success | ✓ Good |
| `milestone.complete`'s CLI archival step bypassed for v2.3.0's close; milestone archived by hand instead | The CLI's phase-scoping inherited the same ROADMAP-layout defect as 999.72, but on a write path — it tried to archive all 48 project phases instead of the milestone's 2. Caught pre-commit, reverted, filed upstream (GSD-core issue ledger entry 16) | ✓ Good |
| gsd-hygiene closes unversioned — no `vX.Y.Z` tag, archived under the plain label `gsd-hygiene` instead of `v[X.Y]` (Phase 32 close, 2026-08-04) | The milestone was declared intentionally unversioned (pure `.planning/` docs, no crates code, nothing published); a semver tag would misrepresent it and pollute the tag namespace shared with real crates.io releases | ✓ Good |
| Backfilled `32-01-PLAN.md`/`32-01-SUMMARY.md` after the fact, explicitly labeled as backfilled, to work around `init.manager`'s `planCount > 0` assumption (Phase 32 close, 2026-08-04) | `buildPhaseCompletionProjection` never reads a phase's real VERIFICATION.md when `plan_count` is 0, so a genuinely complete zero-plan phase reports `phase_complete: false` forever; filed upstream as issue 18. Operator chose this over silently overriding the milestone-close readiness gate | ✓ Good |
| `milestone.complete` ran cleanly (no `--dry-run` bypass needed) for gsd-hygiene's close, unlike v2.3.0's | 999.72's fix (this same milestone) is what made the CLI's phase-scoping correct — direct confirmation the fix holds, not just the earlier `--dry-run` checks | ✓ Good |
| Pi is the second native `AgentDriver` (Phase 37, operator decision — supersedes 999.31 D-02's Claude/OpenCode answer) | Priority is preserving Claude (zero regression) and onboarding Pi; Claude/OpenCode stay legacy via the shim until 999.106 removes it | ✓ Good |
| `-a never` (Codex global flag, before `exec`) and `--no-approve` (Pi) are spawn-verified against the installed CLIs (Phase 37) | The review showed `--ask-for-approval never` on `codex exec` is rejected; flag placement/form must be proven by a real spawn, never assumed | ✓ Good |
| `AgentAdapter` removal deferred (D-11 conditional) → 999.106 | Pi runs through the shim, so removal is not required; deferring avoids a risky launch-path refactor in the same phase | ✓ Good (Phase 38 removed it) |
| Pi end-to-end (JSON unwrapper + monitor `CloseRule`) deferred to 37.1/38 | The migration core is the shared prerequisite; the Pi-specific tail is deferred rather than rushed | ✓ Good (Phase 39, re-scoped to Legacy + no CloseRule) |
| Pi health probes `settings.json`'s `defaultProvider`, not "any ready `models.json` provider" (Phase 39) | `build_command` passes no `--provider`, so the run uses the default; probing a catalog false-greens, and refusing on absent `models.json` false-rejects standard installs | ✓ Good |
| Pi pinned to `MonitorLaunch::Legacy`, never `PipeOwning` (Phase 39) | `PipeOwning`'s stdin wire protocol deadlocks Pi (phase-38 review); the regression test asserts the `claude_stream_launch_enabled` precondition | ✓ Good |
| Subagent dispatch via `@bacnh85/pi-subagent` (in-process, synchronous) under `Legacy` (Phase 39) | The 37.1 verdict: a synchronous extension awaits its children, so process-exit supervision suffices — no `CloseRule`/drain gate | ✓ Good |
| Capability detection matches the vetted `@bacnh85/pi-subagent` name, not `*subagent*` (Phase 39) | Unsafe/deferred packages (`@mystilleef` etc.) must not report "available" | ✓ Good |
| `base_branch` validation asks git for a ref (`show-ref --verify` on `refs/heads/{base}`), not a revision (Phase 46, 46-02) | `rev-parse --verify` is a revision parser and accepted `develop~1`, `develop@{0}` and `develop^{}`; a hand-rolled denylist would drift from git's own ref-name rules | ✓ Good |
| Remove a process-global `PATH` test hazard by moving the empty-`PATH` window into a child process, not by locking every possible victim (Phase 46, C-01) | The `env_lock` sweep in `d525f9a` closed 47 of at least 78 exposures because it could only find direct git spawns; a child process makes the emptied `PATH` invisible to sibling tests. `wr01_…` went from 2/2 failing to 4/4 green under a real `taskset -c 0,1` | ✓ Good |
| One helper, `code_policy_applies_to_fix_arm`, decides which Code arms carry `CODE_STAGE_POLICY` for both renderers (Phase 47, 47-02) | The v2.8.0 defect was two renderers disagreeing for `FullExecute`; hard-coding the policy into that one match arm would pass the presence test while making a widening of the rule unobservable | ✓ Good |
| `GATE_RESOLUTION_RULE` is defined once as a `macro_rules!` literal spliced into `CODE_STAGE_POLICY`, and pinned by a test-owned literal (Phase 47, 47-03) | `concat!` rejects a const name, and a pin built from the constants under test would widen along with them | ✓ Good |
| DECN-03 is closed at the prompt level only, for claude alone; its behavioural arm goes to Phase 49 with a Followed / Not followed / Void evidence standard (Phase 47, 47-05) | Which of two instructions a model follows is not answerable from source, and `checkpoint_auto_decided` is emitted before the spawn, so the event alone would label a failed spawn as followed | — Pending (Phase 49) |
| Result parser left unchanged; the policy's required decision reasoning goes above a last-line `DEVFLOW_RESULT` (Phase 47, 47-06, closing CR-01) | Operator decision A1: no text after the `DEVFLOW_RESULT` line, no second record format, no parser change; the parser's 4000-character tail boundary stays explicit | ✓ Good |
| `start` and `resume` share one live-run guard, run under the phase lock before state is loaded or written, keyed on recorded monitor/agent pid liveness (Phase 48, 48-19/48-20) | Two agents for one phase were reproduced live via `start --force` and then `resume`; pid-only liveness (Option A) accepts a recycled pid's false refusal as the cost of never launching beside a live run | ✓ Good — verified by live probe and a guard-removal mutant |
| 999.139 (an unloadable state file hides a live monitor from `start`) is outside Phase 48's criterion 2 (operator ruling 2026-09-23) | The hole needs a dead agent beside a live monitor — the agent-exit → `advance` window already deferred as 999.136 | — Pending (backlog) |
| TDD commit-shape audit overridden for Phase 48's sequential-worktree plans (operator, 2026-09-19, `48-TDD-OVERRIDE.md`) | The #4799 workaround made the orchestrator commit after verification, so the `test(…)`→`feat(…)` grep cannot see the recorded RED/GREEN evidence | ✓ Accepted; applies to the commit-shape gate only |
| The live unattended run uses a throwaway GSD project in a private throwaway repo with one human-action checkpoint per attempt (Phase 49 re-scope, operator 2026-09-28) | The first 18-plan design bent GSD's own checkpoint semantics; the operator's principle is to operate within GSD's confines and analyse post hoc | ✓ Good — attempt 3 shipped; the same scaffold ran the 2026-11-08 failover probe |
| Supervisor liveness comes from a per-launch socket, never a pid read (Phase 50, D-01) | A pid is recyclable and says nothing about who holds the pipe; a socket answers ALIVE/STALE/GONE and names the repair | ✓ Good — 12 live launches, 0 superseded; superseded in Phase 52.2 by the runner lock (D-07) |
| One short OS lock per state write with a re-read; gate answers bound to fresh gate ids (Phase 50.1) | A held lock across a gate wait and an id-less answer were the two ways a run lost an operator's decision | ✓ Good — verified 12/12; live attempt 2 shipped |
| Failover is Code-only and one hop per run; a Plan-stage rate limit takes the cron arm (Phase 51, R-2) | Keep the first delivery narrow; Plan continuation dropped from scope | ⚠️ Revisit — v4.0 generalizes to any stage with rotation (operator, 2026-11-08) |
| A torn final capture line outranks a parsed quota denial everywhere; the stage ends at a gate (Phase 51, X-01 option B, operator 2026-11-08) | A torn line may be a later event that replaced the denial; a wrong failover is worse than a gate | ✓ Good — residuals 999.207/999.209 filed |
| Dogfooding: DevFlow drives its own phases from Phase 51; every defect is filed as 999.x and never bypassed without approval (operator, 2026-11-04/08) | The point of dogfooding is the defects it produces | ✓ Good — Phase 51 filed 999.183-217; four hand-run exceptions recorded in `51-RUN-NOTES.md` |
| v3.0.0 closed as an override closeout without a milestone audit; 3.1.0 skipped, Phase 51 ships in 4.0.0 (operator, 2026-11-08) | Five verification digests were stale from later edits while every report passed; v4.0 removes much of what an audit would check | ✓ Accepted |
| v4.0 direction: DevFlow becomes a detached runner plus an MCP decision channel; Define, Ship, the after-ship hooks, the cron file and `devflow ship` are removed; GSD owns the workflow (operator, 2026-11-08) | Phase 51 by DevFlow needed four by-hand exceptions and produced 24 backlog entries about DevFlow itself; cross-agent continuation is the one thing neither Claude Code nor GSD provides | — Pending (v4.0) |
| A permitted finish wins over a late `devflow stop`; `stop` answers `already_finished` (operator, 2026-11-11, Phase 52) | Validate already passed, so rerunning it costs an agent run for nothing | ✓ Good — 52-29 |
| A `start` over a finished run resets the per-phase Validate-failure total to zero; a stopped unfinished run carries it (operator, 2026-11-11) | A finished run passed Validate, so its old failures say nothing about the next run | ✓ Good — 96f90b1 |
| An ambiguous Validate verdict always gates, in every GSD status and mode, touching no counter (operator, 2026-11-11, code review CR-01) | Routing it by GSD's status in auto mode let a run loop with no ceiling | ✓ Good — bc88f9a |
| No `--force` deletes an unmerged phase branch; the overloaded `--force` flags are to be replaced by named actions (operator, 2026-11-11, code review CR-02) | In v4 a finished run's branch is the only copy of its work until close-out; one flag authorised several unrelated destructive actions | ✓ Interim fix 3f0714f — redesign is backlog 999.224 |
| Every run is a user service: `start`/`resume` launch the runner with `systemd-run --user` and return; no terminal-held run, no `--foreground` (operator, Phase 52.2 D-01) | A held terminal accepts no DevFlow commands and only shows progress lines, so it is a log tail, not a run type | ✓ Good — 52.2 verification passed 8/8 |
| `devflow stop --phase N [PROJECT]` stops the named run's unit; the runner traps SIGTERM, ends the agent's group and records `stopped` (operator, Phase 52.2 D-05) | Stopping a unit with `systemctl` by hand is unacceptable UX | ✓ Good |
| `devflow recover` removed; `discard` takes over orphan gate files and hold temps (operator, Phase 52.2 D-06) | Its listing duplicated `status` and its state deletion duplicated `discard` | ✓ Good |
| One per-phase lifetime lock (`.devflow/.runner-NN`) is the only liveness signal, asked through one function by every verb; deleting or relaunching verbs also wait, bounded, for the unit to read inactive (operator, Phase 52.2 D-07; D-07a 2026-11-16) | Fixes 999.237: several liveness sources disagreed | ✓ Good |
| `devflow-core` semver `accept-break`: the supervisor's public items are removed under 4.0.0 with no deprecated stubs (operator, 2026-11-16, Phase 52.2) | The CLI is 4.0.0-alpha.1 and unpublished; the major bump already breaks | ✓ Accepted |
| The triage model is TypeSafe's Jev through its hosted API; Laya is dropped (Phase 54 D-01) | Laya is not realistic on the operator's hardware | ✓ Good |
| The decision ledger is a view over `.devflow/events.jsonl`, survives `discard`, and an override is carried into the next launch's prompt (Phase 54 D-14, D-16, D-17) | One record, no second file to drift; an override must reach the agent | ✓ Good |

## Key Files

| File | Purpose |
|---|---|
| `.planning/ROADMAP.md` | Phase plan source of truth (current — not the stale pre-GSD `ROADMAP.md` at repo root, which predates the GSD reorg) |
| `.planning/codebase/` | Codebase map (7 documents, 2026-06-17 — predates Phases 1-12; consider `/gsd-map-codebase` before Phase 13) |
| `.planning/CONCERNS.md` | Top findings from the original pre-Phase-1 codebase audit |

## Evolution

This document evolves at phase transitions and milestone boundaries.

**After each phase transition** (via `/gsd-transition`):
1. Requirements invalidated? → Move to Out of Scope with reason
2. Requirements validated? → Move to Validated with phase reference
3. New requirements emerged? → Add to Active
4. Decisions to log? → Add to Key Decisions
5. "What This Is" still accurate? → Update if drifted

**After each milestone** (via `/gsd-complete-milestone`):
1. Full review of all sections
2. Core Value check — still the right priority?
3. Audit Out of Scope — reasons still valid?
4. Update Context with current state

---
*Last updated: 2026-09-03 after milestone **v2.8.0 Remaining Harness Support + Pi Dogfood** closed
— 6 phases (40-45), 16 plans. All six harnesses (Claude, Codex, OpenCode, Pi, Antigravity, Hermes)
on the `AgentDriver` contract; Codex dogfood-verified; unattended `--mode auto` hardened. Closed
`override_closeout`: DECN-01 partial (→ 999.115/999.116), AUTO-01 live run deferred (→ 999.119).
Released incrementally v2.9.0 … v2.12.0. Milestone audit `tech_debt`
(`.planning/milestones/v2.8.0-MILESTONE-AUDIT.md`). REQUIREMENTS.md archived + deleted (fresh for
next milestone); no active milestone — see `/gsd-new-milestone`.*

---
*Last updated: 2026-09-03 after milestone **v3.0.0 Unattended Run Survivability** was declared —
10 items in 5 waves, scoped from a full re-verification of the open issue set against the v2.12.0
tree rather than from the filings. Two candidates dropped as already delivered (999.90/#163,
\#147); #180 shrank because `resume --agent` already ships; #186 demoted to P2 because Phase 45
delivered most of it. Major version chosen because #185 changes the monitor mechanism and adds a
socket path to `state.json`, breaking state-file compatibility with 2.x on a published crate.
Research skipped by operator decision — every item is a verified defect in this codebase with a
known fix direction, and the #185 socket design is already spike-proven.*

---
*Last updated: 2026-11-08, same day, starting milestone **v4.0 Session Continuity** — scoped through
conversation (research skipped, operator decision): pare DevFlow down to a detached runner plus an MCP
decision channel, then calibrated decision triage and generalized failover. Phase numbering continues at 52.*

---
*Last updated: 2026-11-08 after milestone **v3.0.0 Unattended Run Survivability** closed — 7 phases
(46, 47, 48, 49, 50, 50.1, 51), 120 plans, 2026-09-05 → 2026-11-07 (1,555 scoped commits). Closed
`override_closeout`: all seven verifications `passed` but five digests stale from later edits; no
milestone audit (operator). 48 historical audit items acknowledged as deferred. Phases 46-50.1 released
as 3.0.0; Phase 51 merged to `develop` (PR #234), 3.1.0 skipped. Core Value restated; SUPV-01, SURV-03/04
and SUPV-03/04/05 moved to Validated (their footers had claimed it without writing the rows). Next:
`/gsd-new-milestone` v4.0.*

---
*Last updated: 2026-12-09 after Phase 54.7 (Unattended dead ends, inserted) — 14/14 plans; verification passed after UAT (8 judgment-tier prohibitions confirmed at HEAD). Liveness verdicts recorded for the six dead ends (#315, #278 not live); fixes for #477 (`wait --for`), #306 (clean-tree rule ignores GSD runtime files), #378 (Codex capture idle window; pi self-bounded), #475, #424/#167, #432 (rule 6 counts blocked human-only plans as unexecuted), #460, #339 (Code failure over gaps_found opens the gaps gate), #484 (`gate signoff`) and #215 (orphaned-plan check after Code success). Closed by hand after the Validate loop (#517). Unreleased; #509, #510 and #519 stay open, #515 and #514 accepted for later. Next: Phase 54.8 (Stop, state and recovery integrity).*

---
*Last updated: 2026-11-27 after Phase 54 (Decision Triage) — 16/16 plans; verification passed 133/133. With `[triage]` switched on, DevFlow asks Jev to score each `devflow_ask` question against operator precedents and answers it only above the measured thresholds; a blocking-human or single-option question, a missing key, an unreachable or failing model, or `--no-triage` sends it to the operator, and `status` counts the fallbacks. Every decision is in a ledger (`devflow ledger`) the operator can override, which reaches the next launch's prompt; answers record who gave them (`answered_by`). Codex runs discuss inside Plan; antigravity still has no `devflow_ask` registration. Unreleased; the re-review left three warnings and one info finding open (recommendation prose shapes and precedent question text still reach Jev; a re-asked question counts twice in the corpus). Next: Phase 54.1 (Pause at the stage boundary).*

---
*Last updated: 2026-11-23 after Phase 53.2 (wsx/UDE first-use and dogfood remediation, inserted) — 19/19 plans; verification passed 37/37 (3 overrides). With no CONTEXT.md the Plan stage runs discuss through `devflow_ask` before planning; `devflow start --reviews` and `resume --reviews` run a `--reviews` replan; `status` offers `gate answer` at a question gate, compares a run's branch with the base that run recorded and prints an ISO-8601 start time; `start` warns which `.gitignore` lines GSD's derived files need; `stop` holds the phase holder and `discard` refuses while it does (#341); `resume` after an `--until` halt enters the halted transition's target; test stubs are written through `write_executable` and the fake `systemd-run` reads a start from the runner's `READY=1`. Unreleased; two review warnings and four info findings stay open. Next: Phase 54 (Decision Triage).*

---
*Last updated: 2026-11-21 after Phase 53.1 (Phase 53 remediation, inserted) — 8/8 plans; verification passed 50/50. A Claude stream rate limit is classified as one, the rate-limit gate names its reset in UTC and how far off it is, `resume` after an `--until plan` halt starts Code, gates say how to answer decisions and post-run sign-offs, and a finished run has GSD mark the phase complete. Unreleased; three review warnings stay open. Next: Phase 54 (Decision Triage).*

---
*Last updated: 2026-11-17 after Phase 52.2 (Foreground Runner, inserted) — 26/26 plans; verification passed 8/8. Every run is a systemd user service whose runner holds one per-phase lifetime lock, the only liveness signal (999.237); `recover`, the socket supervisor and `stop --launch` are gone, and `devflow-core` takes a breaking change under 4.0.0. Unreleased. Next: Phase 53 (The Question Channel).*

*Last updated: 2026-11-08 after Phase 51 (Rate-Limit Agent Failover) — 13/13 plans (51-08 dropped by operator ruling); verification passed 114/114. A Code-stage rate limit continues under the configured fallback agent; SUPV-02 validated. Last phase of v3.0.0; no live failover run yet. Backlog 999.183-187 holds what stays open.*

*Last updated: 2026-11-02 after Phase 50.1 (Split-Lock State-Handling Overhaul) — 30/30 plans; verification passed 12/12. Every state write takes one short lock and is durable, and a gate answer decides only the gate it names. SUPV-03, SUPV-04, SUPV-05, SURV-03 and SURV-04 validated. Live attempt 2 shipped on the final production source but was not unattended: the operator answered two extra Code gates. Backlog 999.172-177 holds what stays open, including 999.175 and 999.176, which can stop a headless run short of Ship.*

*Last updated: 2026-10-09 after Phase 49 (Live Unattended Run) — 12/12 plans; verification passed
5/5; VERIFY-01 moved to Validated with its closure limits. Review fixes during close-out reworked the
gate-notify command (state file as the single source, operator decision) and removed a fixture branch
name from the Ship prompt. Phase 49.1 inserted for the CR-01 checkpoint detector. Two of v3.0.0's
Active items remain.*

---
*Last updated: 2026-09-23 after Phase 48 (Survivable State Writes and Honest Gate Recovery) — 20/20
plans, including gap closures 48-18..48-20 (48-20 executed by codex); verification passed 7/7 after
the operator ruled 999.139 on `start` outside criterion 2. SURV-01, SURV-02, CHKPT-01, CHKPT-02 and
TEST-01 moved to Validated with their closure limits; three decisions logged. The 48-20 code review
left 4 test-coverage/duplication warnings unfixed at close. Three of v3.0.0's Active items remain.*

---
*Last updated: 2026-09-13 after Phase 47 (Unattended Decision Policy Consistency) — 7/7 plans;
verification recorded passed 39/39 with one operator-accepted override. DECN-02 and DECN-03 moved to
Validated, with DECN-03's claude-only closure limit and its behavioural arm left to Phase 49. The
same pass caught up Phase 46 (INFRA-01, VALID-01, VALID-02), whose transition had not evolved this
file, and logged six decisions across both phases. 999.125 and 999.126 filed as backlog, not
promoted. Five of v3.0.0's ten Active items remain.*

---
*Previous: 2026-08-23 after Phase 43 (OpenCode Driver Completion) — the OpenCode stub driver
completed (launch argv, JSON-event completion parsing against real captures, fail-closed
health/capability probes, conformance suite), OPCD-01/02/03 validated. A code review found and
same-phase fixed 4 fail-closed correctness gaps in the health-check/capability-probe code.*

---
*Previous: 2026-08-19 after Phase 40 (Pi Dogfood) — the shipped Pi driver proven through a
real supervised Define→Validate run, the 999.85 comments corrected (MAINT-01), and Pi-transport
regression tests added. Prior: the v2.7.0 milestone (Pi End-to-End + Driver Contract Completion)*

*Previous: 2026-08-16 after the v2.6.0 milestone (Multi-Agent Adapter Migration) — 2/2 phases (36, 37), 6/6 plans, verified + validated + secured (threats_open: 0). Released as `v2.6.0`: signed tag on `main`, both crates published (devflow-core → devflow), main→develop synced (merge commit), GitHub Release published, milestone archived to `.planning/milestones/v2.6.0-*`; phase dirs archived to `v2.6.0-phases/`.*

*Previous: 2026-07-28 after Phase 25 (End-to-End Dogfood Blockers)
shipped as v2.1.0 — 18/19 plans (25-10 superseded by 25-13), verified 10/10
across five gap-closure rounds, 129/129 threats closed, broken-windows ledger at
0 open / 1 waived / 4 fixed. PR #47 → develop, #50 squash-merged to main,
signed tag `v2.1.0` (maintainer key, fingerprint verified), main→develop sync
merge-committed (#51), GitHub Release published, and both crates published to
crates.io in order (devflow-core → devflow). The v2.0.0 milestone stayed open at
this point (no fixed closing phase); it was closed 2026-08-02*

*Phase 27 (Scrub Redirecting Git Environment From Production Calls) completed and
verified 2026-07-30 — 6/6 plans, 7/7 must-haves, all 41 production
`Command::new("git")` sites routed through `devflow_core::git::{hermetic_command,
git_command}`, Sweep A at 0, both hostile-`GIT_DIR` acceptance commands green at
HEAD (411/0 core, 188/0 cli). This unblocks 999.25 (release executor) and 999.52
(`devflow sync`), which named it prerequisite #1. Not yet shipped/merged.*

---
*Last updated: 2026-08-04. The v2.3.0 milestone ("the unattended run", Phases
30-31) closed, then the full prior project history was retroactively archived
in the same session: v2.0.0 (phases 12-25, 27, 28) and a retroactively
declared v1.0 (phases 1-11). Phase 26 (not shipped) and Phase 29 (aborted)
were excluded from both archives — see their own dispositions in ROADMAP.md
and `.planning/superseded/`. Individual phase accomplishments are not
reproduced above; see `.planning/MILESTONES.md` for the authoritative
phase-by-phase and milestone-by-milestone record.*

---
*Last updated: 2026-08-04 after the gsd-hygiene milestone (Phase 32, ROADMAP Layout Hygiene)
closed the same day it was declared — intentionally unversioned, no crates code. Closed backlog
999.72/999.72a; `.planning/REQUIREMENTS.md` deleted (fresh for next milestone); no active
milestone declared yet — see `/gsd-new-milestone`.*

---
*Last updated: 2026-08-04, same day, starting milestone v2.4.0 Resume Unattended Dogfooding —
Phase 33 (999.65 + 999.66) and Phase 34 (999.73 + 999.74), scoped through conversation rather
than fresh domain research (these are pre-existing internal defects with fix directions already
sketched in ROADMAP.md, not new user-facing capability).*

---
*Last updated: 2026-08-06 after milestone **v2.4.0 Resume Unattended Dogfooding** closed —
2 phases (33, 34), 12 plans, 25 tasks. Closed as `override_closeout`: both phases verified and the
pre-close artifact audit clear, but DOGFOOD-04's traceability row remained `Pending` and no
`/gsd-audit-milestone` was run. The milestone is a planning close, not a release — workspace version
still 2.3.0, no 2.4.0 changelog section, work unmerged on `feature/phase-34`, no `v2.4.0` tag.
Phase 34's UAT closed on operator attestation rather than demonstration, leaving 999.84 / DEN-106 as
the standing gap.

---
*Last updated: 2026-08-06, same day, v2.4.0 released (signed tag, GitHub Release, `devflow-core`
and `devflow` published to crates.io — separate operation from the planning close above) and
milestone **v2.5.0 Loop-Termination and Release Hardening** started — Phase 35 (999.77 + 999.78 +
999.79 + 999.84 + 999.86) and Phase 35.3 (999.83), scoped through conversation rather than fresh
domain research (five confirmed pre-existing defects with fix directions already decided, plus one
investigation-shaped item, none new user-facing capability). Scope agreed with the operator before
this workflow ran; confirmed rather than re-derived at the milestone-summary checkpoint.*

---
*Last updated: 2026-08-07 after Phase 35 (Loop-Termination and Baseline Correctness) completed and
verified — 6/6 plans, 6/6 ROADMAP success criteria, `cargo test --workspace` clean (576 + 303
passed, 0 failed). Code review's 1 Critical (CR-01) and 7 Warnings (WR-01..07) all independently
re-confirmed resolved against current source, not just commit presence. UAT 17/18 passed, 1 issue
resolved. HARDEN-01, 02, 03, 04, 05, 07 now Complete in REQUIREMENTS.md traceability. Scope grew
mid-phase: Phase 35.1 (999.93, unattended-launch prerequisites) and Phase 35.2 (999.89/HARDEN-03
provenance, a residual gap in the fingerprint-keys-on-bytes-not-run-identity limitation) were
inserted into the roadmap 2026-08-07, not yet planned or executed.*
