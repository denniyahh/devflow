# Plan: scripts/close-phase.sh (workspace-only phase close-out, option A)

Tier B (workspace tooling; the script never merges a PR, so it is not merge automation): one external review round on this plan, fold criticals/majors once, then build.

## Goal
Replace the hand-run close-out steps of a DevFlow phase with one script that runs every mechanical step in order, is safe to re-run (each step detects it is already done), and stops with a clear message wherever judgment is needed. It never runs `gh pr merge`: the operator runs the printed merge command.

## Interface
`scripts/close-phase.sh pr <N>` then, after the operator merges, `scripts/close-phase.sh finish <N>`.
Run from the main checkout on `workspace/denniyahh`. Logs go to `.devflow/close-out/<N>/<step>.log` (ignored, per-checkout). Bash, `set -euo pipefail`, prerequisites checked first (git, gh, cargo, devflow, python3), every refusal prints what was expected and what blocked it.

## `pr <N>`
1. Preflight: branch is `workspace/*`; main tree clean; `feature/phase-N` exists; its worktree `.worktrees/phase-N` (if present) is clean; `.planning/phases/N-*/N-VERIFICATION.md` on `feature/phase-N` has frontmatter `status: passed` (read with `git show feature/phase-N:<path>`, not the main tree's copy).
2. Cut (skipped if `feature/phase-N-pr` already exists locally or on origin): run `scripts/cut-pr-branch.sh --phase N` inside the phase worktree (or a temporary worktree of `feature/phase-N` under `.worktrees/` if none). Non-zero exit → stop. If its output contains any `skipped <sha> <subject>` line (a commit the scope filter left out that touches develop-bound files) or the `warning: these paths do not match` fidelity block → stop and print those lines: the operator decides `--include`, the script does not.
3. Push (skipped if `origin/feature/phase-N-pr` equals the local branch): add a temporary worktree of `feature/phase-N-pr` at `.worktrees/phase-N-pr`, `git push -u origin feature/phase-N-pr` from there (pre-push container gate, ~10 min, timeout 30 min), log to file, capture git's own exit code, remove the temporary worktree. On failure: stop, print the log path, remind to log it in `.planning/user/CI-FAILURES.md`.
4. PR (reused if one is open for that head): `gh pr create --base develop --head feature/phase-N-pr`, title `Phase N: <name from ROADMAP heading>`, body listing the phase goal line and the verification status.
5. Checks: read the PR head SHA; `gh pr checks <PR> --watch` bounded (timeout 60 min); then re-read the head SHA and fail if it changed during the wait; fail if any check is not pass/skipping.
6. Graphify review: fetch reviews by `graphify-labs[bot]` whose `commit_id` equals the head SHA; print the body, or say none was found (and whether a Graphify check run exists for that SHA).
7. Print: "Triage the review above, then: `gh pr merge <PR> --merge --match-head-commit <sha>`, then `scripts/close-phase.sh finish <N>`". Exit 0.

## `finish <N>`
1. Preflight: as above, plus `gh pr view feature/phase-N-pr --json state,mergeCommit` reads MERGED and `git fetch origin develop` contains the merge commit.
2. Merge back (skipped if `feature/phase-N` is already an ancestor of HEAD): `git merge-tree --write-tree HEAD feature/phase-N`; conflict → stop and list the paths (resolution is agent/operator work). Else `git merge --no-ff feature/phase-N -m "chore: merge phase N into workspace/denniyahh"`.
3. `scripts/sync-workspace.sh`.
4. Push `workspace/denniyahh` (skipped if origin matches), same logging and exit capture as pr step 3.
5. `devflow discard --phase N` (skipped if `.devflow/state-N.json` is absent).
6. `cargo install --path crates/devflow-cli --locked --force`; then `devflow --version` must contain `git rev-parse HEAD` and `clean`, else fail.
7. `python3 ~/.claude/skills/harness-retro/scripts/retro_metrics.py measure --repo . --phase N`, printed.
8. Print the agent steps left: `/gsd-extract-learnings N` (runs estimate-calibrate), harness retro (report + `retro_metrics.py record`), `/gsd-mempalace-capture N`, and removal of the phase worktree and local `feature/phase-N*` branches after checking the worktree holds nothing untracked. The script deletes nothing.

## Not done by the script (judgment)
Graphify triage, merge, merge-back conflicts, `--include` choice, learnings, retro findings, MemPalace filing, worktree/branch deletion.

## Placement
Workspace-only: `only scripts/close-phase.sh` and its test in `.workspace-divergence`; `.planning/user/DEV-SETUP-CHECKLIST.md` updated in the same commit.

## Tests (named Rust test, crates/devflow-cli/tests/close_phase_script.rs, workspace-only)
Scratch repos in TempDir with HOME/XDG and GIT_* scrubbed; fake `gh`, `devflow`, `cargo` on PATH that log their argv.
- must trip: `pr` refuses when VERIFICATION status is `human_needed` (assert the message names the status).
- must pass: `pr` on a passed phase reaches the cut step (fake cut script).
- safety: across a full `pr` run with fakes, the gh log contains no `pr merge`.
- must trip: `pr` stops on a cut output carrying a `skipped <sha>` line, and prints it.
- must trip: `finish` refuses when gh reports state OPEN.
- must trip: `finish` stops on a merge-tree conflict and lists the path; HEAD unchanged.
- must trip: `finish` fails when `devflow --version` names a different sha.
- re-run: a second `finish` after success performs no merge and no push (fake push counter).
