# DevFlow — Project Instructions

Deliberately minimal. Global agent rules live in `~/.config/agents/AGENTS.md`; this file holds only constraints specific to how *this* repository is built, verified, and worked on.

`CLAUDE.md` is a symlink to this file, so every harness reads the same rules. Edit this file; never replace the link with a copy.

## Crate Topology
- `crates/devflow-core`: Core state machine, pipeline engines, and workflow abstractions (`lib`).
- `crates/devflow-cli`: CLI interface and driver commands (`bin: devflow`).
- `devflow-core` is published on crates.io, so changing or removing a `pub` item or variant is a semver change. Prefer an additive change, and run `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` before committing one: exit 0 with a non-zero `Checked N checks` count means additive. The bare command compares against the published crate, and while the workspace version is a major bump over it (4.0.0-alpha.1 over 3.x) it runs `0 checks` and exits 0.

## Canonical Verification & Test Commands
Always run targeted package tests first, then full workspace validation:
- Test `devflow-core` library: `cargo nextest run -p devflow-core --lib`
- Test `devflow` CLI binary: `cargo nextest run -p devflow --bin devflow`
  *(Note: `devflow` is binary-only; `cargo nextest run -p devflow --lib` matches nothing and fails under `--no-tests=fail`).*
- The gate's test runner is cargo-nextest (install it with `scripts/install-nextest.sh`): `scripts/check.sh test` runs `cargo nextest run --workspace` (a process per test, `--retries 0`) plus the doctests (`cargo test --workspace --doc`). Plain `cargo test` still works locally but is not the gate.
- Full check suite (formatting, clippy, tests): `scripts/check.sh all`
- Container parity check: `scripts/check-in-container.sh`

## Repo Traps (verification gates)
Shapes that have shipped a false green, or a gate that fails correct work, here. `scripts/lint-plan-bashisms.sh` (pre-commit, staged `*PLAN.md`) refuses the first two inside `<automated>` blocks.
- A filtered `cargo test` exits 0 on no match and `rg -c` prints nothing on zero matches. `~/.config/agents/hooks/bash-command-guard.py` catches both in Claude Code and Antigravity (`agy`). Gate on one named test per command, chained with `&&`: `cargo nextest run -p <pkg> --lib --no-tests=fail -E 'test(=module::path::name)'` (`--bin devflow` for the CLI); count with a Rust source-scan test (like `doc_check.rs`).
- The CLI package is `devflow`, not `devflow-cli`.
- Prefer a named Rust test to any shell pipeline; keep shell to the invocation.
- Every literal `std::env::var("DEVFLOW_…"` / `var_os(` / `env_value(` read under `crates/` (tests included) and every `Command` variant must be named in README/ARCHITECTURE/CONTRIBUTING/OPERATIONS.md or `docs/guides/`, or allowlisted in `doc-check-allowlist.toml`, in the same change; otherwise `doc_check` fails `scripts/check.sh all`.
- `crates/devflow-cli/build.rs` embeds the commit and dirty flag, so a rebuilt binary's sha256 changes after every commit: never compare it with a stored one.
- `core.fileMode=false`: set an executable bit with `git add <f> && git update-index --chmod=+x <f>`; `--chmod` alone exits 128 on an untracked file.

## Workspace & Worktrees
- Development phases run inside dedicated worktrees under `.worktrees/phase-N`.
- Use `scripts/phase-worktree.sh <phase>` to initialize or attach to a phase worktree.
- Never run concurrent git operations on the main checkout while an executor holds the working tree.
- `graphify-out/` is ignored and never committed (since 2026-11-08). The operator's global auto-refresh hook rebuilds each checkout's graph after commits, and seeds a new worktree from the main checkout's graph. Do not delete the main checkout's `graphify-out/`: it holds the only copy of the LLM-derived semantic nodes.

## Parallel / Backlog Development (secondary agents)
- **Worktree & scope:** Cut standalone backlog branches directly from `origin/develop` via `scripts/backlog-worktree.sh <issue> <slug> --claim <agent>`. Keep one issue in flight at a time, avoid modules modified in active `.worktrees/phase-*` worktrees, and never touch the main checkout (`workspace/*`), `.worktrees/phase-*`, or main `graphify-out/`.
- **PR & merge policy:** Rebase onto `origin/develop` before pushing (`pre-push` runs `scripts/check-in-container.sh all`; expect 2–9 min on cold runs). Secondary agents push feature branches and open PRs against `develop`; the operator or Claude merges them (avoid merging while a primary phase is in Code or Validate).
- **CI failures:** Record CI failures on the PR or issue, never in `.planning/user/CI-FAILURES.md` (workspace-only and refused on clean branches).

## Dogfooding (operator rule, 2026-11-04)
- From Phase 51 on, DevFlow drives its own phases: run them with `devflow start --phase N --mode <auto|supervise>` and the pipeline's gates, not by hand-running GSD commands in an agent session. A stage run by hand is an exception: say so and give the reason in the phase's notes.
- Run the installed release binary. Check `devflow --version` against the version you mean to test before a run, and reinstall (`cargo install --path crates/devflow-cli --locked --force`) after any source change the run depends on.
- Run conventions (operator, 2026-11-04, set for Phase 51 and carried forward): Discuss runs in GSD auto (`/gsd-discuss-phase N --auto`) in an agent session BEFORE `devflow start`, because DevFlow has no discuss step (the 3.x Define stage never ran it; Phase 52 removes Define, so a v4 run starts at Plan); then `devflow start --phase N --agent claude --mode supervise --until plan`, since supervise gates Validate, not the Plan→Code boundary; after Plan, run an external review with the challenge lens on codex and agy (see the `external-review` skill) before Code starts. A replan from that review runs through DevFlow: commit the phase's `NN-REVIEWS.md`, then `devflow resume --phase N --reviews`, which reruns Plan as `/gsd-plan-phase N --reviews` and halts again after Plan (the `--until plan` cap still holds). State the review tier (global rules, External review) in the phase notes when planning starts; a Tier B phase gets one external review round. Close-out is done by hand with `scripts/cut-pr-branch.sh` from `feature/phase-N`. On a 3.x binary, keep Ship blocked during the run (`yes_ship` false); from the release that carries Phase 52 there is no Ship stage and no `yes_ship`, and a run ends as finished after Validate.
- Defects found while dogfooding (operator rule, 2026-11-08). The point of dogfooding is to prove DevFlow works and to improve it, so a defect is the most valuable thing a run produces:
  - **Learn it, then tell the operator.** When DevFlow misbehaves, errors, or has a gap, find out what it actually does and why (read the source of the installed version, reproduce it), and put it in front of the operator in the next report, in plain words, under its own item. Do not let it pass as a side note.
  - **Do not bypass it on your own.** Do not route around a defect with independent action (hand-editing `.devflow/` state, hand-running a stage, killing a process, answering a gate a way that dodges the behavior) unless the operator approves that step. Stop and present the defect with options instead. If a step must be taken outside DevFlow, it is the operator's call and gets recorded as an exception in the phase notes. Exception (operator, 2026-11-15): a defect outside the behaviour the phase is proving follows the standing delegation in the global rules: file it as a GitHub issue, take the smallest documented bypass, record it in the phase notes, continue.
  - **Log it right away.** File every defect as a GitHub issue (`gh issue create`, repo `denniyahh/devflow`) in the same session: what happened, the evidence, what is not established, and a fix shape. GitHub Issues is the only issue store (operator, 2026-11-22): no ROADMAP `999.x` backlog entries, `.planning/todos/` items or other trackers for defects; `scripts/hooks/pre-commit.d/10-no-backlog.sh` refuses a commit that re-adds the backlog. An old `999.x` id resolves through `.planning/audits/2026-11-22-backlog-migration.md` or the GitHub title prefix `999.N:`. Defects are fixed as soon as practically possible, not parked: say which upcoming phase or fix branch should take it.
  - **Propose enhancements.** When a run shows a weakness, an awkward step, a missing signal, or a gap (not only a hard bug), suggest the improvement to the operator, with a recommendation.
- Phase 50.1 was executed with `/gsd-execute-phase` in a session, not by DevFlow. Its last live run used an earlier build, and no run has exercised the final 3.0.0 code.

## Development Setup Checklist
- When modifying CI workflows, hooks, devcontainers, or tooling dependencies, keep `.planning/user/DEV-SETUP-CHECKLIST.md` updated in the same commit (warned by `scripts/hooks/post-commit`).
