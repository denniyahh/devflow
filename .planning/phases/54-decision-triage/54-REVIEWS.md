# Phase 54: External Plan Review (round 1)

**Date:** 2026-11-24
**Tier:** B (reversible; triage is off by default; no release path). One review round; fold every CRITICAL and MAJOR finding once, record MINOR findings for GitHub issues, then execute. No second round.
**Lens:** adversarial
**Target:** plan set at commit fb8edd5 (feature/phase-54), git archive snapshot
**Lanes:**
- agy — gemini-4-neon-high, high effort: completed
- codex — gpt-6.2-sol, high effort: completed
- pi/DeepSeek — SKIPPED (DeepSeek peak hours, 19:43 ET)

## Orchestrator spot-checks against source (snapshot fb8edd5)

Confirmed:
- agy 1: 34 DISCUSSION-LOG.md files live under .planning/milestones/*-phases/, which the 54-04 glob `.planning/phases/*/*-DISCUSSION-LOG.md` misses; 52-DISCUSSION-LOG.md has no `### ` heading.
- agy 2: `Gates::list_open` skips a gate with a bound answer (crates/devflow-core/src/gates.rs:1687-1695).
- agy 5 / codex (resume): `resume_with_fallback` and `resume_loaded` are in crates/devflow-cli/src/pipeline_launch.rs:2183/2597, not commands.rs.
- codex (ledger write): `events::emit` returns `()` (crates/devflow-core/src/events.rs:36).
- agy 6: crates/devflow-core/src/agents/mod.rs:579/639/654 hardcode the Claude/Codex/Pi registration set.

Every other finding is unverified by the orchestrator; the replan must check each against source before acting on it.

Where both lanes flag the same defect (strict `>` vs D-24's `≥`; agent-marked overrides attributed to the operator; resume wiring), treat it as consensus.

---

## Lane: codex

## CONFIRMED (verified against source)

- **CRITICAL — The endpoint override expands who receives the corpus and the key.** D-01 and D-03 approve sending precedents to TypeSafe. Plan 01 accepts HTTPS to **any** host, sends that host the bearer key and request body, and retains up to 200 characters of its error response. Plan 09 copies that detail into `events.jsonl` and `status`. The key-leak tests use ordinary error bodies, so they miss an endpoint that echoes the fake key or a private precedent. Require both controls before accepting the transport. [54-CONTEXT.md:25](.planning/phases/54-decision-triage/54-CONTEXT.md:25), [54-01-PLAN.md:130](.planning/phases/54-decision-triage/54-01-PLAN.md:130), [54-01-PLAN.md:138](.planning/phases/54-decision-triage/54-01-PLAN.md:138), [54-09-PLAN.md:72](.planning/phases/54-decision-triage/54-09-PLAN.md:72)

- **CRITICAL — A failed ledger write can still produce a successful decision.** Plan 06 emits two events and returns the auto-answer. Plan 07 uses the same emitter and tells the operator the override will reach the next launch. `events::emit` returns `()` and warns on append failure. Force a failed append and the specified path can return an answer without an auditable decision, acknowledge an override that never existed, or remove a run without recording its discard. D-14 makes this log the sole ledger. [54-06-PLAN.md:100](.planning/phases/54-decision-triage/54-06-PLAN.md:100), [54-07-PLAN.md:78](.planning/phases/54-decision-triage/54-07-PLAN.md:78), [54-07-PLAN.md:135](.planning/phases/54-decision-triage/54-07-PLAN.md:135), [events.rs:36](crates/devflow-core/src/events.rs:36)

- **MAJOR — The launch marker can swallow an override the agent never saw.** Plan 08 reads overrides during prompt construction and considers every override before the next `stage_launched` delivered. Append an override after that read but before the marker. It misses the current prompt and is excluded from the next one. The runner also emits the marker before spawning the agent, so a spawn failure consumes pending overrides under the same rule. The same-second ordering test at Plan 08:110 exercises neither interleaving. [54-08-PLAN.md:86](.planning/phases/54-decision-triage/54-08-PLAN.md:86), [pipeline_launch.rs:1424](crates/devflow-cli/src/pipeline_launch.rs:1424)

- **MAJOR — A slow Jev response bypasses the ask deadline and cancellation path.** Plan 06 inserts a blocking call after the initial run-binding check and returns a decision before `hold`, where DevFlow applies the arrival-based deadline, hold cap and cancellation checks. A fake that answers above threshold after cancellation or expiry can still produce a triage decision. If a connection failure consumes the question’s entire budget, the fallback can arrive too late for `take_ask_lock` to open the promised operator gate. Test both with a delayed fake and a shorter ask budget. [54-06-PLAN.md:100](.planning/phases/54-decision-triage/54-06-PLAN.md:100), [ask_server.rs:708](crates/devflow-cli/src/ask_server.rs:708), [ask_server.rs:965](crates/devflow-cli/src/ask_server.rs:965)

- **MAJOR — The scorer changes the rule it claims was fixed before measurement.** D-24 specifies `accept ≥ t_pre`. Plans 02 and 11 explicitly use `>`. With two misses at `0.49`, one hit at `0.50` and 19 hits at `0.90`, the inclusive rule picks `0.50` and the planned rule picks `0.49` over the documented candidates. The equality test enforces the divergence. Plan 11 also scores every mined entry, so 19 eligible hits plus one `blocking-human` hit can satisfy the minimum even though D-08 bars that question from runtime scoring. [54-CONTEXT.md:121](.planning/phases/54-decision-triage/54-CONTEXT.md:121), [54-02-PLAN.md:24](.planning/phases/54-decision-triage/54-02-PLAN.md:24), [54-11-PLAN.md:93](.planning/phases/54-decision-triage/54-11-PLAN.md:93), [54-11-PLAN.md:124](.planning/phases/54-decision-triage/54-11-PLAN.md:124)

- **MAJOR — The corpus miner drops real labels and can admit labels D-23 excludes.** Plan 04 recognizes `###` questions and `**User's choice:**`. The checked-in Phase 52 log uses a `##` question followed by a multiline `**User's choice (free text):**`. That label is lost from the miss count. Plan 04 also discards a whole discussion log when *any* `question_asked` exists for its phase. The source emits `question_asked` before an answer exists, so a single unanswered gate can suppress unrelated operator labels. At runtime, the miner reads exclusions only from project config, and Plan 12 leaves the known-bad wsx Phase 7 exclusion as an operator action. [54-04-PLAN.md:84](.planning/phases/54-decision-triage/54-04-PLAN.md:84), [54-04-PLAN.md:147](.planning/phases/54-decision-triage/54-04-PLAN.md:147), [52-DISCUSSION-LOG.md:14](.planning/phases/52-subtract-and-stabilize/52-DISCUSSION-LOG.md:14), [ask_server.rs:898](crates/devflow-cli/src/ask_server.rs:898), [54-12-PLAN.md:111](.planning/phases/54-decision-triage/54-12-PLAN.md:111)

- **MAJOR — A malformed API success can auto-decide.** Plan 02 validates the chosen id and its scalar probability. TypeSafe specifies typed answers and a complete choice distribution. For two offered options, an otherwise matching reply with `choice: "a"` and `probabilities: {"a": 0.99}` passes the specified parser and can decide. The negative control removes the whole map, leaving this case green. Test a missing sibling probability and a wrong answer type as fallback cases. [54-02-PLAN.md:154](.planning/phases/54-decision-triage/54-02-PLAN.md:154), [TypeSafe Choice response contract](https://docs.typesafe.ai/primitives/choice.md)

- **MAJOR — The wave gate runs before the transport has a production caller.** Plan 01 puts `mod triage_client` in the private CLI binary in wave 1, with callers in unit tests. Plan 06 wires the first production caller in wave 3. Validation requires `scripts/check.sh all` after wave 1, which compiles the normal binary with `-D warnings`. The named bin test can pass while the wave gate rejects the unused transport. [54-01-PLAN.md:103](.planning/phases/54-decision-triage/54-01-PLAN.md:103), [54-06-PLAN.md:5](.planning/phases/54-decision-triage/54-06-PLAN.md:5), [54-VALIDATION.md:31](.planning/phases/54-decision-triage/54-VALIDATION.md:31), [scripts/check.sh:39](scripts/check.sh:39)

- **MAJOR — The resume test can pass without wiring the actual resume path.** Plan 10 lists `commands.rs` as the resume implementation and permits testing an extracted state-edit helper. `Command::Resume` dispatches to `pipeline_launch::resume_with_fallback`, whose guarded load and commit path is outside the plan’s file list. Test the CLI resume path through a stub launch and inspect the persisted state the runner receives. [54-10-PLAN.md:58](.planning/phases/54-decision-triage/54-10-PLAN.md:58), [54-10-PLAN.md:97](.planning/phases/54-decision-triage/54-10-PLAN.md:97), [main.rs:534](crates/devflow-cli/src/main.rs:534), [pipeline_launch.rs:2183](crates/devflow-cli/src/pipeline_launch.rs:2183)

- **MAJOR — The Claude and Pi probes copy a project after it has already run.** Plan 13 step 5 copies `no-context/` after the Codex launch and before cleanup. An ordinary copy carries `.devflow` state and worktree artifacts. The next `start --phase 1` refuses the existing run before either probe can measure key forwarding. Create both projects from the pristine fixture and require a fresh event from each launch. [54-13-PLAN.md:125](.planning/phases/54-decision-triage/54-13-PLAN.md:125), [commands.rs:1463](crates/devflow-cli/src/commands.rs:1463)

- **MAJOR — An agent override takes an operator-only action.** D-17 and D-18 define overrides as operator decisions. Plan 07 explicitly tests accepting an agent-marked override, and Plan 08 then tells the next agent that the operator made it. Plan 04 excludes that same override from corpus labels. The resulting answer governs the next launch under a false attribution. [54-CONTEXT.md:87](.planning/phases/54-decision-triage/54-CONTEXT.md:87), [54-07-PLAN.md:112](.planning/phases/54-decision-triage/54-07-PLAN.md:112), [54-08-PLAN.md:86](.planning/phases/54-decision-triage/54-08-PLAN.md:86)

## SUSPECTED

- **MAJOR — Antigravity’s registration probe can mistake model output for tool availability.** Plan 14 treats `devflow_ask` in the agent’s prose reply as registration evidence and treats its absence as grounds to keep the refusal and skip the live route test. The config hash checks persistence only. I did not run Antigravity. An observed MCP `tools/list` exchange or harmless tool invocation would distinguish registration failure from an agent omitting or inventing a name. [54-14-PLAN.md:63](.planning/phases/54-decision-triage/54-14-PLAN.md:63)


---

## Lane: agy

## CONFIRMED (verified against source)

### 1. [CRITICAL] `54-04` corpus miner skips 34/41 DevFlow `DISCUSSION-LOG.md` files and parses 0 entries from the remaining 7
- **Plan:** `.planning/phases/54-decision-triage/54-04-PLAN.md:147`:
  > "The log half of `mine_project` walks `<root>/.planning/phases/*/*-DISCUSSION-LOG.md`, takes the phase from the file name, and parses per question: a `### ` heading (with or without a `Q<n> —` prefix) is the question; the nearest preceding `## ` heading is the context; the following `| Option | Description | Selected |` table gives options in order..."
- **Source reality (verified in snapshot):**
  1. **Wrong directory glob:** In DevFlow itself, **34 of 41** `*-DISCUSSION-LOG.md` files (excluding `.planning/superseded/26-release-cut-automation/26-DISCUSSION-LOG.md`) live under `.planning/milestones/*-phases/*/*-DISCUSSION-LOG.md`, not `.planning/phases/*/`. Walking only `.planning/phases/*/` silently drops 83% of DevFlow's own logs (and all archived milestones in other GSD repos).
  2. **Wrong heading grammar:** Of the 7 files under `.planning/phases/*/*-DISCUSSION-LOG.md`:
     - 4 (`52.1`, `53`, `53.1`, `53.2`) are `**Mode:** --auto` (excluded);
     - 1 (`54`) has `question_asked` events (skipped as duplicate);
     - **all 7** — including the only two eligible files, `.planning/phases/52-subtract-and-stabilize/52-DISCUSSION-LOG.md` (12 tables) and `.planning/phases/52.2-foreground-runner/52.2-DISCUSSION-LOG.md` (3 tables) — contain **zero `### ` headings**. Tables sit directly under `## ` area headings, often with multiple consecutive tables under one `## ` (`52-DISCUSSION-LOG.md:14-48`, `52.2-DISCUSSION-LOG.md:16-49`, `54-DISCUSSION-LOG.md:14-106`).
     - Even among the 34 archived milestone logs, **23 of 34** contain zero `### ` headings.
  3. **Wrong choice-line prefix & phase-id assumption:** Real logs use `**User's choice (text):**` (`54-DISCUSSION-LOG.md:23,34,92`) and `**User's choice (free text):**` (`52-DISCUSSION-LOG.md:22`), not only `**User's choice:**`. Filenames also include non-`PhaseId` prefixes such as `.planning/milestones/v1.0-phases/11-remediation/11r-DISCUSSION-LOG.md` (`PhaseId::from_str` at `crates/devflow-core/src/phase_id.rs:156-180` rejects `"11r"`).
- **Consequence:** `54-04`'s synthetic tests (`54-04-PLAN.md:65`) pass against invented markdown while `mine_project` extracts **zero** `DISCUSSION-LOG` labels from DevFlow itself.

---

### 2. [CRITICAL] `54-03` `gate show` answerer line is unreachable through `Gates::list_open`
- **Plan:** `.planning/phases/54-decision-triage/54-03-PLAN.md:119,125`:
  > "`commands::tests::gate_show_names_who_answered_an_unclaimed_answer`: a question gate with a written, unclaimed answer whose `responded_by` is `agent:claude` → `gate show` output has a line containing `answered by agent:claude`"
  > "In `gate_show`, for each open gate whose answer slot holds a written response not yet claimed, print `answered by <responded_by> (waiting to be claimed)`; nothing else in `gate show` changes."
- **Source reality:**
  - `crates/devflow-cli/src/commands.rs:4785-4797`: `gate_show` looks up the gate exclusively via `Gates::list_open(project_root)`.
  - `crates/devflow-core/src/gates.rs:1643-1644, 1687-1695`: `Gates::list_open` explicitly **hides** any gate that has a bound answer on disk:
    ```rust
    let answered = GateId::parse(&gate.gate_id).is_ok_and(|id| {
        matches!(Self::read_answer(project_root, gate.phase, gate.stage, &id), AnswerRead::Bound(_))
    });
    if answered { continue; }
    ```
- **Consequence:** Whenever a written, unclaimed answer exists, `Gates::list_open` omits the gate and `gate_show` exits with `Err("no open gate for phase {phase} stage {stage} — see devflow gate list")` before rendering anything. `gate_show` must read the gate file directly (e.g. `pipeline_gate::read_gate_file` + `Gates::read_answer`) when `list_open` does not find it (changing `list_open` would break `gate list` and `open_question_gate_id`).

---

### 3. [CRITICAL] `54-08` `pending_overrides` injects a discarded run's overrides into a fresh run of the same phase (violates D-16 / D-17)
- **Plan:** `.planning/phases/54-decision-triage/54-08-PLAN.md:86`:
  > "`pub fn pending_overrides(project_root: &Path, phase: PhaseId) -> Vec<PendingOverride>`, which reads events.jsonl in line order, finds the last `stage_launched` line for the phase, and keeps the `question_overridden` lines after it, one per question..."
- **Source reality:**
  - `events.jsonl` is project-wide, append-only, and explicitly preserved across `devflow discard` (`54-CONTEXT.md` D-16, `54-07-PLAN.md:24`).
  - `crates/devflow-cli/src/pipeline_launch.rs:138-207` vs `1570-1594`: `prepare_stage_launch` builds the stage prompt **before** `begin_runner_stage` emits the new run's `stage_launched`.
- **Failure path:** Run 1 of phase 54 launches Plan (`stage_launched`), gets `q1` answered, and the operator overrides `q1` (`question_overridden`). Run 1 is stopped and discarded (`run_discarded`, events preserved). Run 2 of phase 54 starts (`devflow start --phase 54`). When Run 2 calls `prepare_stage_launch` for Plan, Run 2 has no `stage_launched` yet, so `pending_overrides(project_root, phase)` finds Run 1's `stage_launched`, collects Run 1's `question_overridden`, and injects a discarded run's override into Run 2's prompt.
- **Root defect:** `pending_overrides` does not take `run_started_at: &str` and ignores `run_discarded` / `workflow_started`, even though `54-02-PLAN.md:123` already puts `run_started_at` on `question_overridden`.

---

### 4. [CRITICAL] `54-11` prepending `0.0` to `lowest_qualifying_threshold` silently disables the D-11 pre-check (and choice gating) whenever the corpus base rate ≥ 95%, and alters D-24's operator rule
- **Plan:** `.planning/phases/54-decision-triage/54-11-PLAN.md:25,114,124`:
  > "`lowest_qualifying_threshold(points: &[(f64, bool)]) -> Option<f64>`: candidates 0.0 and every distinct observed value ascending; at candidate t the answered set is the points with value > t; qualifies when `n >= MIN_ANSWERED && hits * 100 >= MIN_AGREEMENT_PERCENT * n`; return the first qualifying candidate."
  > "`corpus::tests::threshold_rule_needs_twenty_answered`: 19 points all hits → None; 20 → Some(0.0)."
- **Contradiction & failure mode:**
  - If ≥ 95% of scored corpus entries were option-answered (very likely across ~300 `DISCUSSION-LOG.md` entries where free-text answers are rare; see `54-RESEARCH.md:355-363`), candidate `0.0` qualifies **first** (`n ≥ 20`, `hits / n ≥ 95%`), so `choose_thresholds` outputs **`DEFAULT_PRE_CHECK_THRESHOLD = Some(0.0)`**.
  - Shipping `pre_check_threshold = Some(0.0)` admits **every** question with `accept > 0.0` (including `accept = 0.001`, where Jev is 99.9% confident the operator wants free text), completely nullifying D-11 ("A low score escalates before any option is scored"). The exact same collapse occurs for `DEFAULT_THRESHOLD = Some(0.0)` if overall agreement ≥ 95%, extrapolating far below the lowest score ever observed in the corpus.
  - Also contradicts `54-CONTEXT.md:124` (D-24), which specifies `accept ≥ t_pre`, whereas `54-02-PLAN.md:66` and `54-11-PLAN.md:25` unilaterally change it to strict `>`. (Additionally, `54-CONTEXT.md:66` D-11 states "text answers are its positives" while `54-11-PLAN.md:26` defines option answers as positives and text answers as negatives; the math works for `accept` = yes, but it contradicts D-11's wording without noting it.)

---

### 5. [CRITICAL] `54-10` puts `resume --no-triage` in the wrong file and function (`commands.rs` instead of `pipeline_launch.rs`)
- **Plan:** `.planning/phases/54-decision-triage/54-10-PLAN.md:7-11, 61, 86-97, 100`:
  - `files_modified` lists only `main.rs`, `commands.rs`, `tests/no_triage_flag_e2e.rs`, `OPERATIONS.md` — **`crates/devflow-cli/src/pipeline_launch.rs` is omitted**.
  - `read_first:61` points to `crates/devflow-cli/src/commands.rs (... resume and resume_guards ~1490)`, and Task 2 places `resume_no_triage_*` unit tests in `commands::tests`.
- **Source reality:**
  - `resume` does not live in `commands.rs`. `crates/devflow-cli/src/main.rs:15` imports `pipeline_launch::resume_with_fallback`. Both `resume_with_fallback` (`crates/devflow-cli/src/pipeline_launch.rs:2183`) and `resume_loaded` (`pipeline_launch.rs:2597`, where `--reviews`, `--fallback-agent`, refusals, and `commit` mutate the loaded `State`) live in **`pipeline_launch.rs`**.
  - `commands.rs:1490` only holds `resume_guards(phase, facts)`, which takes `GuardFacts` (no `State`, no `triage_off`, no `no_triage` flag).

---

### 6. [MAJOR] `54-14` Task 2 breaks four existing tests it fails to list or run
- **Plan:** `.planning/phases/54-decision-triage/54-14-PLAN.md:7-10, 91, 94, 99`:
  - `files_modified` lists only `agents/antigravity.rs`, `agents/mod.rs`, `OPERATIONS.md`.
  - `<acceptance_criteria>` checks only `cargo test -p devflow-core --lib` and `cargo test -p devflow --bin devflow` (no integration tests, no `scripts/check.sh all`).
- **Source reality:** Enabling `AntigravityDriver::ask_support` / `ask_wiring` (with `--hold-cap-secs`) breaks four existing tests:
  1. `crates/devflow-core/src/agents/mod.rs:557-598` (`every_driver_declares_its_ask_registration`): hardcodes `matches!(kind, AgentKind::Claude | AgentKind::Codex | AgentKind::Pi)` and asserts `no_ask_registration` (`mod.rs:162-166`) contains `"--agent claude, --agent codex or --agent pi"`.
  2. `crates/devflow-core/src/agents/mod.rs:603-657` (`only_codex_and_pi_carry_a_hold_cap`): hardcodes `carries_cap == matches!(kind, AgentKind::Codex | AgentKind::Pi)` and `registered == [Claude, Codex, Pi]`.
  3. `crates/devflow-cli/tests/start_refusals_e2e.rs:949-962` (`start_refuses_an_agent_without_an_ask_registration`): explicitly asserts `--agent antigravity` is refused.
  4. `crates/devflow-cli/tests/start_refusals_e2e.rs:967-979` (`start_refuses_a_fallback_agent_without_an_ask_registration`): explicitly asserts `--agent codex --fallback-agent antigravity` is refused.
- Because `54-14` Task 2 never runs `--test start_refusals_e2e` or `scripts/check.sh all`, it exits green while leaving CI red.

---

### 7. [MAJOR] `54-09` `triage_fallback` lacks `run_started_at`, and putting `triage_line` inside `status_run_lines` reintroduces O(phases × log) scans and collides with existing unit tests
- **Plan:** `.planning/phases/54-decision-triage/54-02-PLAN.md:123` and `54-09-PLAN.md:72`:
  - `TRIAGE_FALLBACK` carries only `question_id`, `reason`, `detail` (no `run_started_at`).
  - `triage_line(state: &State)` is pushed inside `status_run_lines` (`commands.rs:3354`) and reads `config::triage_config(&state.project_root)` plus "the phase's events since the run's start (`state.started_at`)".
- **Source reality:**
  - `state.started_at` and event `ts` both have 1-second resolution (`state.rs:173,491`, `events.rs:240`). A run that falls back, is discarded, and restarts in the same second leaks its `triage_fallback` into the new run's `status`. And test fixtures frequently use non-numeric `started_at` strings (e.g., `"2026-11-18T00:00:00Z"` in `codex.rs:245`, `claude.rs:224`), which fail `u64` parsing. Stamping `run_started_at` on `triage_fallback` (as `question_asked` and `question_overridden` already do) avoids timestamp correlation entirely.
  - `status_run_lines` (`commands.rs:3354-3379`) currently does no `events.jsonl` or `devflow.toml` I/O; `status` explicitly does a single pass over `events.jsonl` at `commands.rs:3458-3460` (`14-CR-10`) to avoid per-phase log scans. `54-PATTERNS.md:254` flagged this, yet `54-09-PLAN.md:72` ignored it and put the file scans inside `status_run_lines`.

---

### 8. [MAJOR] `54-07` `discard` partial-removal hazard for `run_discarded`, and `54-07` / `54-08` misattribute agent overrides as operator overrides
- **Plan:** `54-07-PLAN.md:135`: "In `discard`, after the run's state is removed (only when `existing` held a state), emit `events::RUN_DISCARDED` with `started_at`."
- **Source reality:** In `crates/devflow-cli/src/commands.rs:2225-2227` and `3094-3145`, `remove_discarded` removes worktree, state (`workflow::clear_state`), and branch together and returns `Err` if *any* step fails. If `clear_state` succeeds (`Ok(true)` at `commands.rs:3115`) but branch deletion fails, emitting `RUN_DISCARDED` only after `discard` returns `Ok` leaves a removed run without `run_discarded`; conversely, emitting unconditionally when `existing` held a state marks a run discarded even when `clear_state` itself failed. `RUN_DISCARDED` must be emitted specifically when `workflow::clear_state` returns `Ok(true)`.
- **Provenance mismatch (`54-07` vs `54-08` vs `#343`):** `54-07-PLAN.md:26,106` allows `ledger override` with `DEVFLOW_ANSWERED_BY=agent:claude`, recording `overridden_by: "agent:claude"`. Yet `54-08-PLAN.md:86` collects all `question_overridden` events without checking `overridden_by` and `override_block` unconditionally tells the next stage `"The operator overrode answers given through devflow_ask"`, misattributing an agent override to the operator.

---

### 9. [MAJOR] Wave 7 runs `54-12` and `54-13` concurrently in the same worktree while both edit Rust code and run `cargo install --path`
- **Plan:** `.planning/ROADMAP.md:511-513`, `54-12-PLAN.md:5,11,73`, `54-13-PLAN.md:5,6,12,125`:
  - Both `54-12` and `54-13` are `wave: 7` and `autonomous: false` (both pause on `blocking-human` checkpoints).
  - `54-12` edits `crates/devflow-core/src/triage.rs` + `devflow.toml` and runs `cargo install --path crates/devflow-cli --locked`.
  - `54-13` edits `codex.rs`, `agents/mod.rs`, `preflight.rs`, `OPERATIONS.md`, runs `cargo install --path crates/devflow-cli --locked`, and on its failure branch runs `git revert`.
- **Consequence:** Parallel execution in one worktree races `target/`, `git` commits/reverts, and what code each scratch `cargo install` actually compiles (e.g. `54-13` installing mid-edit while `54-12` modifies `triage.rs`). They must be sequenced in separate waves.

---

### 10. [MAJOR] `54-09` (Wave 4) surfaces `--no-triage` before `54-10` (Wave 5) implements it, and dependency graph has a missing direct edge + an unnecessary human-checkpoint blocker
- **Wave inversion (`54-09` vs `54-10`):**
  - `54-09-PLAN.md:72` (Wave 4) prints `triage: off for this run (--no-triage)` in `devflow status` and runs `scripts/check.sh all` (`54-09-PLAN.md:142`), while `54-10-PLAN.md:5-6,70` (Wave 5, `depends_on: ["54-09"]`) is what actually adds `--no-triage` to `Command::Start` and `Command::Resume`. `54-10` only needs `54-02` (`State::triage_off`, `config::triage_config`) and does not depend on `54-09`.
- **Missing direct dependency (`54-06`):** `54-06-PLAN.md:6` has `depends_on: ["54-01", "54-02", "54-04"]`, omitting `54-03` even though `54-06-PLAN.md:100` directly calls `question::answerer_kind` (created by `54-03-PLAN.md:29`). It only works transitively through `54-04`.
- **Spurious blocker (`54-05`):** `54-05-PLAN.md:6` lists `depends_on: ["54-01", "54-02", "54-03"]`, even though `54-05` never touches `triage_client`, `ureq`, or `FakeJev` (`54-05-PLAN.md:59`: "synthetic events written with `events::emit` ... no test needs a live `__ask`"). Depending on `54-01` (`autonomous: false`) needlessly blocks `54-05`, `54-07`, and `54-08` on Task 1's human crates.io checkpoint.

---

### 11. [MAJOR] `54-04` / `54-11` leave-one-out id check (`events:<spec.question_id>`) is dead code at run time and never matches `DiscussionLog` entries during scoring
- **Plan:** `54-04-PLAN.md:84` and `54-11-PLAN.md:93`:
  - `select_precedents(entries: &[CorpusEntry], spec: &QuestionSpec)` excludes an entry whose `id` is `events:<spec.question_id>` or whose normalized question matches `spec.question`.
- **Source reality:**
  - At run time, `QuestionSpec::from_arguments` (`crates/devflow-core/src/question.rs:135`) always mints a fresh random `new_question_id()`, so `events:<spec.question_id>` can never match any historical entry in `events.jsonl`.
  - During `54-11` scoring, `DiscussionLog` entries have `id = log:<rel>:<line>`, so `events:<spec.question_id>` never matches them either. Leave-one-out therefore degrades entirely to `normalize_question` text matching — which breaks whenever two distinct questions share a normalized heading/text (common in `DISCUSSION-LOG` files, e.g., `16-DISCUSSION-LOG.md` or multi-table `## ` sections). `select_precedents` should take `exclude_entry_id: Option<&str>` explicitly.

---

### 12. [MINOR] `54-06` / `54-09` `ask_server.rs` emits `triage_fallback` before `take_ask_lock` and omits `OpenQuestion` persistence across `--hold-cap-secs` re-calls
- **Plan:** `54-06-PLAN.md:100` and `54-09-PLAN.md:72` run triage in `AskServer::call` (`ask_server.rs:643-661`) before `self.hold(...)` and emit `triage_fallback` "before the gate opens".
- **Source reality:** In `crates/devflow-cli/src/ask_server.rs:875-900`, `hold_question` waits on `take_ask_lock` before opening the gate and calling `emit_question_asked`.
  1. If the call is cancelled or timed out while waiting for the ask lock, `triage_fallback` is already written for a `question_id` that has no `question_asked` event in `events.jsonl` (invisible to `ledger`, counted by `status`).
  2. If `--hold-cap-secs` returns `CallOutcome::Pending` before acquiring the ask lock (`ask_server.rs:878-880`), `OpenQuestion` (`ask_server.rs:604-610`) must persist the computed `triage` object so the subsequent re-call still attaches it to `question_asked`. `54-06` neither specifies that field nor tests the pending-before-lock path.

---

### 13. [MINOR] `54-01` `cargo semver-checks` gate does not actually inspect the `test_support` items `54-01` adds
- **Plan:** `54-01-PLAN.md:106,115`: runs `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` "for the new `test_support` pub items".
- **Source reality:** `crates/devflow-core/src/lib.rs:82-83` and `crates/devflow-core/Cargo.toml:20` gate `pub mod test_support` behind `#[cfg(any(test, feature = "test-support"))]`, which is disabled by default. Without `--features test-support`, `cargo semver-checks` checks the unchanged default API and never inspects `test_support`.

---

### 14. [MINOR] `54-07` restructures `Command::Ledger` without listing `devflow-help.txt` or running `help_snapshot`
- **Plan:** `54-05-PLAN.md:12,136` adds `Command::Ledger` and updates `crates/devflow-cli/tests/snapshots/devflow-help.txt`. `54-07-PLAN.md:7-11,78` changes `Command::Ledger` to include `LedgerCmd::Override` but omits `devflow-help.txt` from `files_modified` and omits `help_snapshot` from `<verify>`. Any doc-comment edit on `Command::Ledger` (e.g. mentioning `override`) breaks `help_output_matches_committed_snapshot` (`tests/help_snapshot.rs:27`) without `54-07` noticing.

---

### 15. [MINOR] `54-02` `a_configured_threshold_overrides_the_default` becomes vacuous if `54-12` measures the same literal
- **Plan:** `54-02-PLAN.md:118` tests "absent → `DEFAULT_THRESHOLD`; present valid → the configured value", and `54-12-PLAN.md:104` re-runs it after setting `DEFAULT_THRESHOLD` to the measured value. If `54-02` hardcodes a single test value (e.g. `0.9`) that happens to equal the value `54-12` measures, the test stops proving an override occurred. Testing two distinct configured values (e.g. `0.25` and `0.75`) keeps the assertion non-vacuous regardless of `DEFAULT_THRESHOLD`.

---

### 16. [MINOR] `doc_check` backtick trap in `54-02` / `54-09` doc edits
- **Source reality:** `crates/devflow-core/src/doc_check.rs:158-186, 384-389` (`documented_rust_identifiers`) scans every backticked token in `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `OPERATIONS.md`, and `docs/guides/*.md` that starts with an uppercase letter and contains a lowercase letter (`UpperCamel`), and fails the test if that exact token does not appear in `crates/**/*.rs`. Putting `` `TypeSafe` `` (or `` `Jev` `` before `JevScores` exists) in backticks in `docs/guides/configuration.md` (`54-02-PLAN.md:123`) or `OPERATIONS.md` (`54-09-PLAN.md:133`) will fail `doc_check::doc_referenced_identifiers_exist_in_source`.

---

## SUSPECTED

### 1. [MAJOR — SPECULATION] `http://localhost` / `http://127.0.0.1` prefix-matching bypass in `54-01` `endpoint_from`
- **Plan:** `54-01-PLAN.md:135,138`: accepts `http://` only for `127.0.0.1`, `localhost`, and `[::1]`; negative control tests only `http://example.invalid`.
- **Suspected flaw:** Without proper URL host parsing (or an explicit negative control like `http://localhost.evil.example` and `http://127.0.0.1.evil.example`), a naive `starts_with("http://localhost")` check would pass `TYPESAFE_API_KEY` in cleartext to an attacker-controlled domain. Add explicit subdomain/userinfo (`http://127.0.0.1@evil.example`) negative controls to `plain_http_is_refused_for_a_remote_host`.

### 2. [MAJOR — SPECULATION] `ureq` + `ring` C-compiler build in the pinned devcontainer (`scripts/check-in-container.sh`) is unverified until late in the phase
- **Plan:** `54-RESEARCH.md:224,453` marks Assumption A1 `[ASSUMED]` ("ring needs a C compiler, which the Rust image already has for linking"), and `54-01-PLAN.md:106,174` runs neither `scripts/check-in-container.sh` nor `cargo deny check bans` / `advisories` in its `<automated>` gates (only `cargo deny check licenses`).
- **Suspected flaw:** If the pinned devcontainer lacks a C compiler/headers for `ring 0.17.14` (or `cargo deny check` flags advisories/bans on the ~40 transitive crates), that failure will surface only at phase close-out instead of in Wave 1 (`54-01`).

### 3. [MAJOR — SPECULATION] Dropping RESEARCH's key-file fallback risks triage silently failing (`no_api_key`) on `claude`, `pi`, or `codex` until Wave 7
- **Plan:** `54-01-PLAN.md:138` reads `TYPESAFE_API_KEY` from the process environment only (dropping `54-RESEARCH.md:390`'s 0600 key-file fallback), and `54-13-PLAN.md:72,125` defers verifying whether `claude`, `pi`, and `codex` forward `TYPESAFE_API_KEY` to their spawned `__ask` MCP child until Wave 7.
- **Suspected flaw:** `54-RESEARCH.md:390` only verified that the string `env_vars` appears in the `codex` binary (not its `-c` TOML syntax or runtime behavior), and `claude`/`pi` MCP env inheritance is completely untested (`54-09-PLAN.md:182`, `54-13-PLAN.md:172-173`). If any of those MCP clients sanitizes its child environment, triage will permanently fall back with `no_api_key` on that agent even when the operator set `TYPESAFE_API_KEY` in the shell running `devflow start`.

### 4. [MINOR — SPECULATION] `strip_recommended_marker` misses observed recommendation variants in real `DISCUSSION-LOG.md` files (D-10 leak)
- **Plan:** `54-02-PLAN.md:146,155` strips `(recommended)`, `[recommended]`, and trailing `— recommended` / `- recommended`.
- **Suspected flaw:** Real logs in this repository already contain longer parenthetical forms such as `(recommended option)` (observed in our scan of `.planning/milestones/`) and may contain `(Recommended — ...)`. Anything beyond the exact bare token leaks the agent's recommendation into Jev's `state.options` / `criteria`, violating D-10 and inflating `54-12`'s agreement score.

### 5. [MINOR — SPECULATION] `54-04` `mine_project` is called synchronously on every `devflow_ask` without bounds, and real cross-project log formats are untested until Wave 7
- **Plan:** `54-06-PLAN.md:100` calls `corpus::precedents_for` → `mine_project` on every `devflow_ask` tool call inside `__ask`'s single worker thread, re-reading the entire `.devflow/events.jsonl` and walking `.planning/` each time; `54-04` does not specify skipping corrupt/partial JSONL lines (as `history.rs:34` does) or bounding directory walk depth/symlink loops.
- **Suspected flaw:** In addition to torn-line fragility if `events.jsonl` is concurrently written, waiting until `54-12` (Wave 7) to run `mine_project` against real `~/Github/*` repos risks discovering unparsed log formats across the other 6 projects only at measurement time.

