# Plan: scripts/close-phase.sh (workspace-only phase close-out, option A) — revision 1

Tier B (workspace tooling; it never merges a PR and deletes nothing, so it is neither merge automation nor data deletion): one external review round (codex, agy, 2026-12-01, see REVIEW-SUMMARY.md), criticals/majors folded once.

## Goal
One script runs every mechanical close-out step of a DevFlow phase in order, is safe to re-run, and stops with a clear message wherever judgment is needed. It never runs `gh pr merge`, `devflow discard`, `git branch -d/-D` or any deletion of a phase worktree; it prints those for the operator.

## Interface
`scripts/close-phase.sh pr <N>`, then (after the operator merges) `scripts/close-phase.sh finish <N>`.
- Run from the main checkout on a `workspace/*` branch with a clean tree.
- State and logs live OUTSIDE the repo: `${XDG_STATE_HOME:-$HOME/.local/state}/devflow-close-out/<repo-hash>/<N>/` (`<repo-hash>` = sha256 of the main checkout path, first 12 chars). Files: `cut.ok` (lines `source=<sha>` `pr_branch=<sha>`), `pr` (lines `number=` `head=` `phase_tip=`), and one `<step>.log` per step. So no log ever dirties the checkout.
- bash, `set -euo pipefail`; prerequisites git, gh, cargo, devflow checked first; every refusal prints to stderr what was expected and what blocked it, and exits non-zero.
- Phase directory resolution: `git ls-tree -r --name-only feature/phase-<N>` matched against `^\.planning/phases/0*<N>-[^/]+/0*<N>-VERIFICATION\.md$` with N's dots escaped; exactly one match or refuse. Branch name is `feature/phase-<N>` as given (54.2 style; DevFlow pads only in state file names).
- Test seam: `CLOSE_PHASE_CUTTER` (default `scripts/cut-pr-branch.sh`) — the only override.

## pr <N>
1. Preflight: workspace branch, clean tree, `feature/phase-N` exists, VERIFICATION.md read from `feature/phase-N` (git show) has frontmatter `status: passed` (else refuse naming the status found).
2. Cut. Let SRC = tip of feature/phase-N.
   - If `cut.ok` exists with source=SRC and pr_branch = current tip of local `feature/phase-N-pr`: skip.
   - Else if `feature/phase-N-pr` exists locally or on origin (`git ls-remote`): refuse — "a PR branch exists that this script did not approve; inspect it, delete it yourself, and re-run" (the script deletes nothing).
   - Else run the cutter with `--phase N` from a checkout of feature/phase-N (its worktree `.worktrees/phase-N` if registered, else refuse asking for one), stdout and stderr captured together to cut.log and shown. Non-zero → stop. Any line matching `^ *skipped [0-9a-f]+ ` or containing `warning: these paths do not match` → stop, print them. Else write cut.ok.
3. Push. `git fetch origin` the PR branch if it exists remotely. Skip if origin's tip equals local. Else use a fixed temporary worktree `.worktrees/_close-out-push` (removed by an EXIT trap; if it is already registered at start, remove it first — it is the script's own), push `-u origin feature/phase-N-pr` from there with timeout 45 min, git's own exit code captured, log to push.log. Failure → stop, print log path and the line "record it in .planning/user/CI-FAILURES.md". If the push did not run the pre-push hook (`git config core.hooksPath` unset), refuse before pushing.
4. PR. Find an open PR for head `feature/phase-N-pr` (`gh pr list --head … --state open --json number,headRefOid`); else create one: base develop, title `Phase N: <name>` from the `### Phase N:` heading of `git show feature/phase-N:.planning/ROADMAP.md`, body = the Goal line + "Verification: passed" + attribution line. Then require PR headRefOid == local feature/phase-N-pr tip, else refuse.
5. Checks. Sleep 30 s, then `gh pr checks <PR> --required --watch --interval 30` (timeout 90 min). Then `gh pr checks <PR> --required --json name,bucket`: require ≥1 entry and every bucket == "pass". Re-read headRefOid: must still equal the recorded head.
6. Graphify. Poll (≤10 min, 30 s interval) the head SHA's check-runs for one named `Graphify` to complete; then print every `graphify-labs[bot]` review body whose commit_id == head. If no check run or no review: say so plainly.
7. Write `pr` state (number, head, phase_tip=SRC) and print: triage the review above, then `gh pr merge <PR> --merge --match-head-commit <head>`, then `scripts/close-phase.sh finish <N>`.

## finish <N>
1. Preflight: workspace branch, clean tree, `pr` state exists. `gh pr view <number> --json state,mergeCommit,headRefOid`: state MERGED and headRefOid == recorded head; `git fetch origin develop` and the merge commit is an ancestor of origin/develop. Else refuse.
2. Merge back. Skip if phase_tip is an ancestor of HEAD. Else require feature/phase-N tip == phase_tip (refuse if it moved), `git merge-tree --write-tree HEAD <phase_tip>`; conflict → stop listing paths, HEAD unchanged. Else `git merge --no-ff <phase_tip> -m "chore: merge phase N into <branch>"`.
3. Sync. `git fetch origin develop`; skip if origin/develop is an ancestor of HEAD; else merge-tree pre-check (conflict → stop, list paths, HEAD unchanged), then `scripts/sync-workspace.sh`.
4. Push the workspace branch: skip if origin matches; else push with the same timeout/log/exit capture (from the main checkout, which is on that branch).
5. Install. Skip if `devflow --version` already contains the full `git rev-parse HEAD` and `clean`. Else `cargo install --path crates/devflow-cli --locked --force` (log), then require that the version line contains HEAD and `clean`, else fail naming the line.
6. Print the remaining steps, none run: `devflow discard --phase N` (removes the run state, the phase worktree with --force, and feature/phase-N — check the worktree for untracked work first); `git branch -d feature/phase-N-pr`; `/gsd-extract-learnings N` (runs estimate-calibrate); harness retro (`retro_metrics.py measure`, report, `record`); `/gsd-mempalace-capture N`.

## Placement
Workspace-only: `only scripts/close-phase.sh` and `only crates/devflow-cli/tests/close_phase_script.rs` in .workspace-divergence; DEV-SETUP-CHECKLIST.md updated in the same commit.

## Tests: crates/devflow-cli/tests/close_phase_script.rs (workspace-only)
No `mod common;` (test_home_isolation forbids `.env("PATH")` in suites that declare it). TempDir per test: a bare origin, a main clone on workspace/x with a feature/phase-7.1 branch and its worktree; HOME, XDG_STATE_HOME and XDG_CONFIG_HOME in the TempDir; GIT_* scrubbed; fake `gh`, `cargo`, `devflow` scripts on a PATH prefix, each appending its argv to a log and answering from files the test writes; fake cutter via CLOSE_PHASE_CUTTER. Each test asserts on message text, not only exit codes.
1. pr refuses when the phase branch's VERIFICATION says human_needed, while the main tree's copy says passed (message names human_needed).
2. control: same layout with the phase branch passed reaches the cutter (cutter log has --phase 7.1).
3. pr stops on a cutter output carrying `skipped abc1234 fix(x): y` and prints it; cut.ok absent; no push happened.
4. re-run after test 3: pr refuses because feature/phase-7.1-pr exists without approval; still no push.
5. pr stops when the PR's headRefOid differs from the local PR branch tip.
6. pr fails when the required-checks JSON is empty, and when one bucket is "fail"; control: all pass reaches the merge-command print, which names the head SHA; across that run gh's log has `pr create` and `pr checks` and never `pr merge`; devflow's log never has `discard`.
7. finish refuses when gh reports OPEN, and when headRefOid differs from the recorded head.
8. finish stops on a merge-tree conflict, lists the path, HEAD unchanged.
9. finish fails when devflow --version names another SHA; control: names HEAD + clean passes.
10. finish twice: the second run does no merge, no push (git push counted by a pre-push hook in the scratch repo writing a counter) and no cargo install.
