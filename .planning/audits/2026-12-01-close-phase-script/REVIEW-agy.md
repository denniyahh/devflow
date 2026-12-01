### 1. Steps that fail against actual scripts, hooks, and tools

1. **`.devflow/close-out/<N>/<step>.log` is not gitignored — breaks `main tree clean` preflight and `devflow --version` (`clean`).**
   - `CLOSE-PHASE-PLAN.md:10`: `Logs go to .devflow/close-out/<N>/<step>.log (ignored, per-checkout).`
   - `CLOSE-PHASE-PLAN.md:13, 22`: `Preflight: branch is workspace/*; main tree clean;` (both `pr` and `finish`).
   - `CLOSE-PHASE-PLAN.md:27`: `devflow --version must contain git rev-parse HEAD and clean, else fail.`
   - `CLOSE-PHASE-PLAN.md:35` (§ Placement) adds only `.workspace-divergence` and `DEV-SETUP-CHECKLIST.md`, not `.gitignore`.
   - `.gitignore:48-63` lists specific `.devflow/` files (`state.json`, `state-*.json`, `phase-*-*`, `events.jsonl`, `gates/`, `history/`, `ask-*`), **not** `.devflow/close-out/`.
   - Effect: the first log written by `pr` Step 3 creates an untracked file in the main checkout, so (a) re-running `pr` after a Step 3 failure trips Step 1 (`main tree clean`), (b) running `finish <N>` after `pr <N>` succeeds immediately trips Step 1, and (c) `crates/devflow-cli/build.rs:52-54` runs `git status --porcelain`, causing `crates/devflow-cli/src/main.rs:510-511` to emit `dirty`, failing `finish` Step 6.

2. **`finish` Step 5 (`devflow discard --phase N`) deletes the phase worktree and `feature/phase-N` branch — contradicting "The script deletes nothing", making Step 8 false, and breaking `finish` re-runs.**
   - `CLOSE-PHASE-PLAN.md:26`: `5. devflow discard --phase N (skipped if .devflow/state-N.json is absent).`
   - `CLOSE-PHASE-PLAN.md:29`: `...and removal of the phase worktree and local feature/phase-N* branches after checking the worktree holds nothing untracked. The script deletes nothing.`
   - `CLOSE-PHASE-PLAN.md:32`: `Not done by the script (judgment): ... worktree/branch deletion.`
   - `crates/devflow-cli/src/commands.rs:2209-2211, 3175-3212` and `crates/devflow-core/src/worktree.rs:81-88`: `devflow discard --phase N` executes `worktree::remove(project_root, path, true)` (`git worktree remove --force`, deleting uncommitted and ignored files — `commands.rs:3082-3083`) and `git.delete_branch(&items.branch, true)` (unblocked because Step 2 just merged `feature/phase-N` into `workspace/*`, so `items.unmerged` is `Some(0)`).
   - Secondary break in line 26: `crates/devflow-core/src/phase_id.rs:93-103` and `crates/devflow-core/src/workflow.rs:4, 1521` zero-pad single-digit phases (`state-07.json`, not `state-7.json`), and skipping on absent `state-*.json` also skips gate/ask debris.

3. **`finish` Step 7 hardcodes `~/.claude/skills/harness-retro/scripts/retro_metrics.py`, which breaks under scrubbed `HOME` and is unchecked in prerequisites.**
   - `CLOSE-PHASE-PLAN.md:10`: `prerequisites checked first (git, gh, cargo, devflow, python3)` (no check for `retro_metrics.py`).
   - `CLOSE-PHASE-PLAN.md:28`: `7. python3 ~/.claude/skills/harness-retro/scripts/retro_metrics.py measure --repo . --phase N, printed.`
   - `CLOSE-PHASE-PLAN.md:38`: `Scratch repos in TempDir with HOME/XDG and GIT_* scrubbed` — under a scrubbed `HOME`, `~/.claude/skills/...` does not exist, so Step 7 crashes under `set -euo pipefail` in both tests and non-Claude environments *after* Steps 2–6 have already mutated git and reinstalled `devflow`.

4. **`pr` Step 2/4 mismatch against `scripts/cut-pr-branch.sh` streams and `ROADMAP.md` branch source.**
   - `scripts/cut-pr-branch.sh:205-206` writes `skipped <short> <subject>` to **stderr** (`>&2`), while `scripts/cut-pr-branch.sh:361` writes `warning: these paths do not match` to **stdout**. Step 2 (`CLOSE-PHASE-PLAN.md:14`) must capture both streams together or it misses one of the two stop signals.
   - `CLOSE-PHASE-PLAN.md:16` (`title Phase N: <name from ROADMAP heading>, body listing the phase goal line`) does not specify reading `ROADMAP.md` via `git show feature/phase-N:.planning/ROADMAP.md` (unlike Step 1 for `VERIFICATION.md`); an inserted/edited phase whose ROADMAP heading exists only on `feature/phase-N` before merge-back will fail or read stale text from the main tree.

---

### 2. Unstated assumptions that break on re-run, partial failure, or moved PR head

5. **Re-running `pr <N>` after a Step 2 stop or failure silently pushes a broken/incomplete `feature/phase-N-pr`.**
   - `CLOSE-PHASE-PLAN.md:14`: `2. Cut (skipped if feature/phase-N-pr already exists locally or on origin): run scripts/cut-pr-branch.sh --phase N ... Non-zero exit → stop. If its output contains any skipped <sha> <subject> line ... or the warning: these paths do not match fidelity block → stop`
   - `scripts/cut-pr-branch.sh:246` creates `feature/phase-N-pr` *before* cherry-picking or auditing. On `skipped` (lines 204-207) and fidelity mismatch (lines 360-363), it exits 0 leaving `feature/phase-N-pr` in place. On **non-zero** failure from a cherry-pick conflict (lines 296-303), **leaked forbidden files** (lines 330-335), or unexplained paths (lines 345-351), it exits 1 **without deleting `feature/phase-N-pr`** (only line 324 deletes it).
   - On re-run, Step 2 sees `feature/phase-N-pr` exists locally, skips cutting, and Step 3 pushes the incomplete or forbidden-file-leaking branch.
   - Also: if `feature/phase-N-pr` exists only on `origin` (not locally), Step 2 skips creating the local branch and Step 3 (`skipped if origin/feature/phase-N-pr equals the local branch`) fails or compares against a missing ref. And neither Step 2 (`scripts/cut-pr-branch.sh:134` fetches only `origin develop`) nor Step 3 fetches `origin feature/phase-N-pr` before comparing, so a stale tracking ref causes a false skip or non-FF push.

6. **Re-running `finish <N>` breaks on preflight, repeats `cargo install`, and hits dirty merge conflicts in `sync-workspace.sh`.**
   - Because `finish` Step 1 (`Preflight: as above`, line 22) requires `feature/phase-N exists` and `git show feature/phase-N:<path>`, and real `devflow discard` in Step 5 deletes `feature/phase-N`, **every second `finish <N>` fails Step 1**.
   - `CLOSE-PHASE-PLAN.md:24` runs `scripts/sync-workspace.sh`, which runs `git merge "$BASE_REMOTE/$BASE_BRANCH"` directly (`scripts/sync-workspace.sh:37`) without a `merge-tree` pre-check (unlike Step 2). Any conflict with `origin/develop` leaves the main checkout in a dirty `MERGE_HEAD` state.
   - `CLOSE-PHASE-PLAN.md:27` (`cargo install --path crates/devflow-cli --locked --force`) has no skip guard when `devflow --version` already matches `HEAD` + `clean`, causing a full release rebuild on every re-run.

7. **Temporary worktrees in `pr` Step 2/3 lack failure cleanup and leak per-phase Docker volumes.**
   - `CLOSE-PHASE-PLAN.md:14-15` adds `.worktrees/phase-N-pr` (and possibly a temp worktree of `feature/phase-N`), then removes it after `git push`. Under `set -euo pipefail`, a push failure, 30-min timeout, or `SIGINT` exits before removal, leaving `.worktrees/phase-N-pr` registered so the next re-run fails at `git worktree add`. (No `EXIT` trap is specified.)
   - `scripts/check-in-container.sh:83-87` derives `devflow-ci-target-<sha256(REPO_ROOT)>` and `devflow-ci-registry-<sha256(REPO_ROOT)>`. Using a per-phase path `.worktrees/phase-N-pr` forces a cold crates.io download and cold compile every phase and permanently leaks two multi-GB Docker volumes when the worktree is deleted (a fixed reusable path like `.worktrees/_close-phase-pr` avoids both).

---

### 3. Safety gaps (unintended deletion / false green / tier misclassification)

8. **Silent forced deletion under a Tier B label.**
   - `CLOSE-PHASE-PLAN.md:3`: `Tier B (workspace tooling; the script never merges a PR, so it is not merge automation)`
   - `CLOSE-PHASE-PLAN.md:26, 29` claims `The script deletes nothing`, while calling `devflow discard --phase N` which runs `git worktree remove --force` and deletes `feature/phase-N` (`commands.rs:3176, 3202`). Data/state deletion is Tier A under global rules.

9. **`pr` Step 5 can report false green and print a merge command for an unverified head SHA.**
   - `CLOSE-PHASE-PLAN.md:17`: `5. Checks: read the PR head SHA; gh pr checks <PR> --watch bounded (timeout 60 min); then re-read the head SHA and fail if it changed during the wait; fail if any check is not pass/skipping.`
   - **Never checks PR head == local `feature/phase-N-pr`:** if Step 4 reuses an existing open PR whose remote head differs from local `feature/phase-N-pr`, Step 5 validates the remote SHA (unchanged during the wait) and Step 7 prints `gh pr merge <PR> --merge --match-head-commit <sha>` for a commit the script did not cut/verify.
   - **Vacuous pass & skipped required checks:** `"fail if any check is not pass/skipping"` passes vacuously when 0 checks are reported and accepts `skipping` on required checks (`Test`, `Clippy`, `Format`, `Build + test in devcontainer` — `CONTRIBUTING.md:290-293`, `.planning/user/DEV-SETUP-CHECKLIST.md:76`). Right after `gh pr create`, workflows can register asynchronously, so `--watch` can either exit immediately with "no checks reported" or exit as soon as the first workflow finishes before others register.

---

### 4. Tests that are not falsifiable or lack a negative control

10. **The test plan mocks out the exact failure modes and omits critical negative controls (`CLOSE-PHASE-PLAN.md:37-46`).**
    - **Vacuous safety test (line 41):** `safety: across a full pr run with fakes, the gh log contains no pr merge` — passes even if `gh` was never invoked or `pr` aborted early. It must assert exit 0, that the expected `gh` calls (`pr create`, `pr checks`, review lookup) *did* occur, and that stdout printed the `gh pr merge ... --match-head-commit <sha>` command.
    - **Mocks hide the real bugs (lines 38, 40, 46):** faking `cut-pr-branch.sh` and `devflow` makes the `re-run: a second finish` test pass even though real `devflow discard` deletes `feature/phase-N` and breaks re-run, and hides `cut-pr-branch.sh`'s stderr/stdout split and leftover `feature/phase-N-pr` branch.
    - **Missing controls for stated invariants:**
      - No test proving `VERIFICATION.md` comes from `feature/phase-N` rather than the main checkout (main=`passed`, phase=`human_needed`, and vice versa).
      - No test for `pr` Step 2's `warning: these paths do not match` branch or for re-running `pr` after stopping on `skipped <sha>`.
      - Zero tests for `pr` Step 5 (moved head SHA during `--watch`, failing/pending check, 0 checks / missing required check).
      - Zero tests for `finish` Step 1 (`MERGED` PR whose `mergeCommit` is not in `origin/develop`) or Step 6 `dirty` (matching SHA with `dirty` instead of `clean`).
    - **Repo guard collision:** if `crates/devflow-cli/tests/close_phase_script.rs` declares `mod common;` and sets `.env("PATH", ...)` for fake binaries, `crates/devflow-cli/tests/test_home_isolation.rs:603-614, 759-781` will fail `cargo test`.

---

### 5. Scope / complexity to cut

11. **Cut `finish` Step 7 (`retro_metrics.py`) and the `python3` prerequisite.**
    - `CLOSE-PHASE-PLAN.md:10, 28`: Step 7 only prints JSON for a harness retro that Step 8 already tells the agent to run, while coupling a repo script to a host-specific `~/.claude/skills/...` path and adding `python3` to prerequisites (JSON from `gh` can be filtered with `gh ... --jq` directly). Removing Step 7 also removes a post-mutation failure point after Steps 2–6.

---

## CONFIRMED

- **Unignored log dir breaks clean preflight & build provenance:** `.gitignore:48-63` does not ignore `.devflow/close-out/`; `CLOSE-PHASE-PLAN.md:10, 13, 22, 27, 35` writes logs there, requires `main tree clean`, and requires `devflow --version` to say `clean` (`crates/devflow-cli/build.rs:52-54`, `crates/devflow-cli/src/main.rs:510-511`).
- **`devflow discard --phase N` force-deletes `.worktrees/phase-NN` and deletes `feature/phase-NN`:** verified in `crates/devflow-cli/src/commands.rs:2209-2211, 3175-3212` and `crates/devflow-core/src/worktree.rs:81-88`, directly contradicting `CLOSE-PHASE-PLAN.md:29, 32` ("The script deletes nothing") and breaking `finish` Step 1 on re-run (`feature/phase-N exists`).
- **Single-digit state path mismatch:** `CLOSE-PHASE-PLAN.md:26` checks `.devflow/state-N.json`, whereas `crates/devflow-core/src/phase_id.rs:93-103` and `crates/devflow-core/src/workflow.rs:4, 1521` write zero-padded `.devflow/state-NN.json`.
- **Broken/incomplete `feature/phase-N-pr` survives Step 2 stops and is pushed on re-run:** `scripts/cut-pr-branch.sh:246` creates `feature/phase-N-pr` before lines 296-303, 330-335, 345-351 (non-zero exits that do not delete it) and before exiting 0 on `skipped` (lines 204-207, stderr) and `warning: these paths do not match` (lines 360-363, stdout); `CLOSE-PHASE-PLAN.md:14` skips Step 2 whenever `feature/phase-N-pr` exists.
- **Stale remote ref & missing local branch in Step 2/3:** `scripts/cut-pr-branch.sh:134` fetches only `origin develop`, never `origin feature/phase-N-pr`, and skipping Step 2 when `feature/phase-N-pr` exists only on `origin` leaves no local branch for Step 3.
- **Per-phase `.worktrees/phase-N-pr` leaks Docker volumes and forces cold builds:** `scripts/check-in-container.sh:83-87` creates persistent named volumes keyed by `sha256sum` of `REPO_ROOT`.
- **`scripts/sync-workspace.sh:37` runs `git merge` without a conflict pre-check**, leaving a dirty `MERGE_HEAD` on conflict (unlike Step 2's `merge-tree`).
- **`finish` Step 6 (`cargo install`) has no idempotency skip** and **`finish` Step 7 (`~/.claude/skills/harness-retro/scripts/retro_metrics.py`) breaks under scrubbed `HOME`**.
- **Test gaps:** `CLOSE-PHASE-PLAN.md:41` (`no pr merge`) lacks positive assertions on `gh` calls and exit status; `CLOSE-PHASE-PLAN.md:38-46` omits controls for `feature/phase-N` vs main-tree `VERIFICATION.md`, `warning: these paths do not match`, moved PR head / failing or empty checks, `mergeCommit` ancestry, and `dirty` version output; `crates/devflow-cli/tests/test_home_isolation.rs:603-614, 759-781` forbids `.env("PATH", ...)` in suites declaring `mod common;`.

## SUSPECTED

- **`docker run --rm -t` (`scripts/check-in-container.sh:149`) under redirected log capture and non-TTY stdin** (e.g., invoked from an agent tool or with `< /dev/null > log 2>&1`): `-t` without `-i` allocates a container PTY rather than requiring stdin to be a TTY, but log formatting (CR/LF, ANSI) and Flatpak/Docker wrapper behavior under non-interactive redirection were not tested live here.
- **`gh pr view feature/phase-N-pr --json state,mergeCommit` (`CLOSE-PHASE-PLAN.md:22`) when multiple PRs share the branch name or after `delete_branch_on_merge: true` (`.planning/user/DEV-SETUP-CHECKLIST.md:69`):** `gh pr view <branch>` resolves one PR by branch name rather than filtering `--state merged` via `gh pr list --head feature/phase-N-pr --state merged`; ambiguous if an earlier PR for the same branch was closed and a second merged (not tested live against GitHub).
- **`pr` Step 1 globbing with `git show feature/phase-N:<path>` (`CLOSE-PHASE-PLAN.md:13`):** `git show` does not expand globs; an implementation that fails to resolve via `git ls-tree` on `feature/phase-N` (accounting for `0N` padding and avoiding secondary files like `52-GAP-LOOP-VERIFICATION.md`) will fail or match the wrong file.
- **Graphify review race (`CLOSE-PHASE-PLAN.md:17-18`):** if `graphify-labs[bot]` posts its review asynchronously after `gh pr checks --watch` finishes (or without a blocking check run), Step 6 will report "none was found" and still print the `gh pr merge` command.
