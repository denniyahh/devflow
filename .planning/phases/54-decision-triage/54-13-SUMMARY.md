---
phase: 54-decision-triage
plan: 13
subsystem: codex agent driver, preflight interactivity gate, live discuss spike
status: complete
tags: [triage, TRIAGE-01, "#330", D-20, Pitfall-6]
requires: ["54-06", "54-12"]
provides:
  - "codex Plan InteractivityMode::HeadlessSafe (in-Plan discuss through devflow_ask)"
  - "codex ask_wiring env_vars override forwarding TYPESAFE_API_KEY and TYPESAFE_BASE_URL by name"
  - "preflight_interactivity_check_with / generic_preflight_checks_with (driver injection)"
  - "tests/phase7_cli.rs start_codex_without_context_passes_preflight"
affects: [54-14, OPERATIONS.md]
tech-stack:
  added: []
  patterns: ["fake driver declaring RequiresExistingArtifact keeps a gate tested once no production driver declares it"]
key-files:
  created: []
  modified:
    - crates/devflow-core/src/agents/codex.rs
    - crates/devflow-core/src/agents/mod.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/tests/phase7_cli.rs
    - crates/devflow-cli/tests/runner_e2e.rs
    - OPERATIONS.md
decisions:
  - "Codex Plan takes the in-Plan discuss route (#330, D-20): proved live, so the RequiresExistingArtifact refusal stays lifted; the variant and its enforcement remain, with no production driver"
  - "Codex forwards the triage key to its devflow MCP server by name through mcp_servers.devflow.env_vars; live triage scores confirm the key reaches __ask for codex, claude and pi"
metrics:
  duration: "Tasks 1-2 ~25 min; Task 3 live spike run by the Code-stage agent"
  completed: 2026-11-26
estimate:
  tokens: 40000
actuals:
  tokens: 6660
  tasks: 3
  commits: 2
plan_head_before: 2e4c54ca0d3584adeba03bd614083e05a1f81c26
plan_head_after: 3ef1334a49be80afbaf4fefcc4ea05ed6b5a04a8
---

# Phase 54 Plan 13: Codex in-Plan discuss route Summary

Codex Plan now runs discuss through `devflow_ask` like claude and pi (#330). It forwards the triage
key names to its devflow server through `env_vars`. One live codex Plan on a project with no CONTEXT.md
wrote the scripted answer's marker into CONTEXT.md, and the with-context control asked no discuss question.

## Tasks

| Task | Commit | Result |
|------|--------|--------|
| 1: codex `env_vars` forwards `TYPESAFE_API_KEY`, `TYPESAFE_BASE_URL` (names only) | d7c96a9 | RED failed on `no -c mcp_servers.devflow.env_vars=…`; GREEN: `ask_wiring_forwards_the_typesafe_variable_names` and `launch_args_set_tool_timeout_and_approval_before_the_prompt` (12 args, six `-c` pairs) pass. Codex's config docs (`codex-rs/config/src/mcp_types.rs`, `env_vars: Vec<McpServerEnvVar>`, plain name strings) confirm the shape. |
| 2: codex Plan `HeadlessSafe`; gate keeps its test via an injected driver | 3ef1334 | The five plan gates pass. `scripts/check.sh all` passed (last line `==> check.sh: all OK`). |
| 3: live spike (checkpoint:human-verify) | none (no repository change) | Approved by the operator (devflow_ask 18e393353edbfacf, answered_by denniyahh). Evidence below. |

## Task 3 spike record

Scratch binary: devflow 4.0.0-alpha.2, built from worktree HEAD 3ef1334 (clean) into
`$HOME/.cache/devflow-54-scratch/54-13/install`. The operator approved the spend in devflow_ask 18ef75b182934529.
Each project's `[triage]` table set threshold 1.0 and pre-check threshold 1.0. The evidence counts below were
re-read from the raw `events.jsonl` copies.

- **codex no-context (rerun on a fresh fixture):** 2 discuss `question_asked`, matching the 2 discuss answers in
  the drive log, plus 1 decision question (answered). Jev pre_check was 0.46 and 0.5, outcome `escalated`, model
  jev-1.14.0. The worktree `01-CONTEXT.md` reads: "- **D-01:** Create `hello.txt` at the repository root with
  exactly `hello LIVEPROOF54CODEX` followed by one LF." `01-01-PLAN.md` exists, feature/phase-01 commits ab3b1ea
  (context) and e9cc7a1 (plan), advance succeeded, and `workflow_finished` came at `--until plan`.
- **codex with-context control:** 0 discuss `question_asked`; `01-01-PLAN.md` exists. It also asked 1 decision
  question (pre_check 0.54, escalated) and 2 `blocking-human` questions (never scored, D-08). One was a filename
  conflict caused by the session's run-1-style decision answer. The other asked for authorisation of a Tier B
  external review, a rule codex took from the operator's global agent rules. Its Plan advance failed on the
  incomplete external review. The run stopped at an unanswered plan gate and was discarded. The control's two
  acceptance checks (zero discuss questions, a PLAN.md) hold.
- **Key probes (Pitfall 6):**
  - claude: the first discuss `question_asked` (ts 1795690180) follows `stage_launched` {agent claude,
    stream, ts 1795690132}; pre_check 0.51, top_probability 0.97, escalated.
  - pi: the first discuss `question_asked` (ts 1795690156) follows `stage_launched` {agent pi, capture,
    ts 1795690119}; pre_check 0.47, top_probability 0.94, escalated.
  - Every scored `triage` object carries model, pre_check, top_option and top_probability, and no event in any
    project's log contains `no_api_key`. So the key reached `__ask` for codex, claude and pi; no issue was needed.
- **Cleanup:** all four projects were discarded with `--delete-unmerged-branch feature/phase-01`, and only the
  primary worktree remains in each. No scratch systemd units remain, and the scratch root is deleted. Four
  `~/.cache/devflow/roots/*.json` entries still name the deleted roots, which is known issue #336.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] The CLI test does a real start, not `--dry-run`.** Found during Task 2. Written with
`--dry-run`, the test passed with the refusal still in place, because the dry run skips the CONTEXT.md check. As
the plan's fallback required, it now does a real `start --phase 42 --agent codex --mode supervise --until plan`,
which failed RED with `phase 42 has no CONTEXT.md on develop` before the change. It uses supervise mode because
`start`'s refusal ignores the mode, while `--mode auto` hits the unrelated codex capture-shape refusal. The
control checks that the fixture has no `42-*` phase directory. Commit 3ef1334.

**2. [Rule 1 - Bug] Two tests pinned codex's Plan refusal as their failure source.** Found by
`scripts/check.sh all`.
- `generic_preflight_checks_surfaces_the_unattended_reason_alongside_an_earlier_failure`: `generic_preflight_checks`
  now delegates to `generic_preflight_checks_with(driver)`, and the test passes the fake driver.
- runner_e2e `an_approved_preflight_gate_runs_its_stage_in_the_same_runner`: its gate still opens, now through the
  unattended-launch refusal, so the context assertion names that refusal.
- The 18f section comments that named the interactivity check now name the unattended-launch check.

Commit 3ef1334.

**3. [Rule 3 - Blocking] The planned `preflight_interactivity_check` wrapper was removed.** Once production called
`_with` directly, clippy `-D warnings` refused the wrapper as dead code. Tests now call
`preflight_interactivity_check_with(.., agents::driver_for(state.agent).as_ref())`. Commit 3ef1334.

**4. [Task 3] The no-context run was rerun on a fresh fixture.** Run 1's scripted answers followed the plan's
example marker ("Name the file LIVEPROOF54CODEX.txt …"), which contradicts the fixture roadmap (`hello.txt`). Codex
asked 2 discuss questions (pre_check 0.44, escalated), then ended Plan without CONTEXT.md, and the advance failed
naming the conflict. The operator chose "rerun" (devflow_ask 18ed92a81973d85a). The rerun kept `hello.txt` and put
the marker in its content. Lesson for later live proofs: the marker must not contradict the fixture's roadmap.

## Notes

- `InteractivityMode::RequiresExistingArtifact` (a pub variant of the published crate) is kept with its enforcement
  in preflight and `start`, but no production driver declares it now. The `PlanNeedsContext` and `ArtifactAtStage`
  fake drivers keep it tested.
- No pub item changed in devflow-core, so no semver check was needed.

## Self-Check: PASSED

- Commits d7c96a9 and 3ef1334 are ancestors of HEAD.
- The modified files exist, and the rewritten test name is present in tests/phase7_cli.rs.
