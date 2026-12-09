# Replicating DevFlow's Dev Setup & Workflow — Checklist

Verified live against this repo and this machine on 2026-08-04; trued up against live repository rulesets and global configs on 2026-09-13 (not reconstructed from memory).
Each item is tagged:

- **[GLOBAL]** — lives on this machine outside any repo; reusable as-is on any project, but
  currently **not version-controlled anywhere** (see the gap at the end).
- **[PROJECT]** — specific to DevFlow (Rust/crates.io); needs adapting per language/stack.
- **[TRACKED]** — already captured as a file *in this repo*, pulled in with one setup command.
  These are the parts of "replicate the setup" that are already solved — copy the mechanism.
- **[PATTERN]** — the *mechanism* is generic and worth keeping; the *content* is project-specific.

**Note on scope:** this document overlaps with `CONTRIBUTING.md`, which is the authoritative,
contributor-facing source for everything project-specific below. This document exists for a
different purpose — extracting the *pattern* for reuse on other projects — not to duplicate it.
Where the two diverge, `CONTRIBUTING.md` wins; update it first, then this file.

---

## 1. Git branch model & signing — mostly already [TRACKED]

- [ ] **[TRACKED]** A tracked [`.gitconfig`](../.gitconfig) at repo root, pulled in with one
  command:
  ```bash
  git config --local include.path ../.gitconfig
  ```
  This is the actual answer to "how do I version-control git settings" from the earlier
  conversation — it's already solved *for git config specifically*, just not yet generalized.
  It sets:
  - `gpg.format = ssh`, `commit.gpgsign = true`, `tag.gpgsign = true` — SSH-based signing, not
    GPG, for every contributor.
  - `[gitflow "branch"]` (`master = main`, `develop = develop`) and `[gitflow "prefix"]`
    (`feature/`, `release/`, `hotfix/`, `support/`, `v`) — the full git-flow model, so
    `git flow feature start <name>` works correctly without ever running `git flow init -d`
    (whose defaults assume a `master` branch this repo doesn't have).
  - Deliberately **excludes** anything naming a specific person, key file, or home directory —
    `.gitconfig`'s own header comment states this explicitly, since the repo is public.
- [ ] **[PROJECT, local-only by design]** `user.signingkey` — per-contributor, set locally, never
  tracked. On this machine the repo-local `.git/config` sets the agent's own key,
  `~/.ssh/devflow_signing_ed25519.pub` (comment `devflow-agent-signing`). That overrides the global
  `~/.gitconfig` value, `~/.ssh/github_ed25519.pub`, which is the maintainer's key and is also this
  repo's `devflow.releaseSigningKey`. Agent commits are attributable only by key fingerprint:
  every key in `~/.config/git/allowed_signers` uses the maintainer's email, so GitHub shows them
  as the maintainer's "Verified" commits.
- [ ] **[PATTERN, local-only by design]** `devflow.releaseSigningKey` — a **second signing key,
  for release tags and `main` only**, set once locally (`git config --local
  devflow.releaseSigningKey ~/.ssh/<key>.pub`), enforced by the pre-push hook (§3) by comparing
  key *fingerprints* (not the signer string — both keys share `user.email`, so the string alone
  can't distinguish them). Unset = no enforcement, so non-release contributors need nothing.
- [ ] **[GLOBAL]** `gh auth status` — GitHub CLI authenticated via keyring as `denniyahh`, with scopes
  `repo`, `workflow`, `gist` and `read:org` (checked 2026-09-13). `admin:ssh_signing_key` is **not**
  granted, so `gh api user/ssh_signing_keys` returns 404. Add it with
  `gh auth refresh -h github.com -s admin:ssh_signing_key` only when listing or uploading signing keys.
  Agents merge PRs to `develop` through this token, so GitHub records those merges as `denniyahh`.

- [ ] **[PHASE 49, one-off]** Host requirements for the live-run runbook: `systemd-run --user`
  with user manager `running` or `degraded`, `python3` (stdlib only), `jq`, `flock`, `timeout`,
  `sha256sum`, optional `notify-send`, and `shellcheck` / `ruff` for tool checks. GitHub `repo`
  scope is required for creation/pushes. Request `delete_repo` only at cleanup, using
  `gh auth refresh -s delete_repo`, after Phase 49 verification and committed sanitized evidence.

## 2. GitHub repository settings (not files — verify via `gh api`, not by reading the repo)

- [ ] **[PROJECT]** Default branch: `develop` (changed from `main` 2026-10-23). It decides where scheduled
  workflows run (they run only from the default branch), the default base of a new PR, what `origin/HEAD`
  points at in a fresh clone, and what the graphify-labs PR bot indexes as its health baseline. Releases still
  go `develop` → `main` by PR. An existing clone keeps the old `origin/HEAD` until `git remote set-head origin -a`.
- [ ] **[PROJECT]** Merge button config: squash ✓, merge-commit ✓, rebase ✗.
  `squash_merge_commit_title: PR_TITLE`. `delete_branch_on_merge: true`.
- [ ] **[PROJECT]** GitHub Repository Rulesets govern branch protection (verified 2026-09-13; replaces classic branch protection):
  - **`develop-merge-or-squash`** (id `19616771`):
    - Target: `develop` (`refs/heads/develop`)
    - Enforcement: `active`
    - Allowed merge methods: squash, merge-commit
    - Pull request required, `required_approving_review_count: 0`
    - Required status checks (5 contexts, read 2026-12-05): `Test`, `Clippy`, `Format`, `Service tests (host user manager)`, and `Build + test in devcontainer` (spans `ci.yml` and `devcontainer.yml`)
    - Strict up-to-date policy: `strict: true` (head branch must be up to date before merge)
    - Deletions and force pushes disabled; no bypass actors (`enforce_admins: true` equivalent).
  - **`main-squash-only`** (id `19616766`):
    - Target: `main` (`refs/heads/main`)
    - Enforcement: `active`
    - Allowed merge methods: squash only (`squash_merge_commit_title: PR_TITLE`)
    - Pull request required, `required_approving_review_count: 0`
    - Required status checks (5 contexts, read 2026-12-05): same as `develop`
    - Deletions and force pushes disabled; no bypass actors.
- [ ] Dump / inspect commands, for portability:
  ```bash
  gh api repos/OWNER/REPO/rulesets
  gh api repos/OWNER/REPO/rulesets/19616771
  gh api repos/OWNER/REPO/rulesets/19616766
  gh api repos/OWNER/REPO --jq '{default_branch,allow_squash_merge,allow_merge_commit,allow_rebase_merge,delete_branch_on_merge,squash_merge_commit_title}'
  ```
  **Rulesets must be configured via the Rulesets API or web UI** — classic `.../branches/<branch>/protection` calls do not apply or inspect these repository rulesets.

## 3. Local git hooks — `core.hooksPath`, two layers

- [ ] **[PROJECT]** Repo-local: `git config core.hooksPath scripts/hooks` (tracked in-repo, so
  every clone gets it after one `git config` line — see CONTRIBUTING.md for the exact install
  step in this repo).
- [ ] **[PATTERN]** `scripts/hooks/pre-commit`, `commit-msg` and `post-commit` **chain to whatever hook the
  global `core.hooksPath` already pointed at**, rather than silently replacing it — critical
  because setting a repo-local `core.hooksPath` otherwise disables any global hook wholesale
  (secret scanners, etc.). `commit-msg` chains on every path it lets through, exempt subjects
  (merge, `fixup!`/`squash!`/`amend!`) and `DEVFLOW_ALLOW_ANY_COMMIT=1` included, and only after its own
  format check (#457); tested by `crates/devflow-cli/tests/commit_msg_chain.rs`. `pre-commit` additionally **refuses to commit directly on
  `develop`/`main`** (both PR-protected, so the commit would be rejected at push time), with no
  override — the fix is `git switch -c <branch>` first.
- [ ] **[PROJECT]** `scripts/hooks/pre-commit` also **refuses a staged `*PLAN.md` whose
  `<automated>` verify command uses bash-only syntax** (`${PIPESTATUS[...]}`, any `${name[N]}`
  index, `${BASH_REMATCH[N]}`, `${v,,}`/`${v^^}`, `declare -A`) without wrapping it in `bash -c`.
  GSD executor subagents run their Bash tool under **zsh**, where `PIPESTATUS` does not exist —
  `${PIPESTATUS[0]}` expands to the empty string, so `echo "exit=${PIPESTATUS[0]}"` prints `exit=`
  and every assertion about that exit code passes without ever reading it. That is a green check
  over an unread result, the same class as the `rg -c` dead gate in CLAUDE.md. All three phase-46
  plans shipped with it and each executor rediscovered it independently on the clock.
- [ ] **[PROJECT]** `scripts/hooks/pre-commit` **runs its own secret scan**, `gitleaks git --pre-commit
  --staged --redact`, on every commit (PR #227, 2026-10-23), so a fresh clone or a machine without the
  global hook (§3 [GLOBAL] below) no longer commits unscanned. A missing `gitleaks` refuses the commit
  rather than skipping; a false positive goes in `.gitleaksignore` by fingerprint. Exercised by
  `crates/devflow-cli/tests/pre_commit_secret_scan.rs`. On this machine every commit is now scanned
  twice (repo hook + global hook); that is cheap except for the multi-MB `graphify-out/` refreshes on
  `workspace/denniyahh` (the global scan alone took 5m20s on 18.5 MB, 2026-10-23).
- [ ] **[PROJECT]** Workspace-only drop-in `scripts/hooks/pre-commit.d/10-no-backlog.sh` (declared `only` in
  `.workspace-divergence`) **refuses a commit that adds a `### Phase 999.` heading or `## Backlog` to
  `.planning/ROADMAP.md`, or a new `.planning/phases/999.*` directory**: issues live in GitHub Issues only
  (2026-11-22). The drop-in must be committed `100755` (`git update-index --chmod=+x`).
- [ ] **[PROJECT]** Workspace-only drop-in `scripts/hooks/pre-commit.d/20-progress-row.sh` (declared `only` in
  `.workspace-divergence`, #363, #381) **refuses a commit that completes a phase (its staged
  `.planning/STATE.md` newly records `Phase N complete`, or a `.planning/ROADMAP.md` row for N newly reads
  Complete) while that phase's `## Progress` row is not Complete and its VERIFICATION.md is
  `status: passed`**, and lets every other commit through, GSD's verification commit included. It reads the
  staged index (the temporary one for a pathspec or `-a` commit), never the working tree. Needs bash, awk and
  git; a missing awk refuses the commit rather than skipping. It reads the staged and indexed paths
  NUL-delimited (`-z`), so a path git quotes (non-ASCII, a quote, a backslash, a control character) is
  still checked. Committed `100755`. Exercised by
  `crates/devflow-cli/tests/progress_row_hook.rs`. The drop-ins run from the directory `core.hooksPath` names,
  which on this machine is the primary checkout's `scripts/hooks`, so a phase worktree's own copy runs only
  after it is merged there.
- [ ] **[PROJECT]** Workspace-only drop-in `scripts/hooks/pre-commit.d/30-nyquist-signoff.sh` (declared `only` in
  `.workspace-divergence`) **refuses a staged `.planning/phases/*/*-VALIDATION.md` that ticks the
  `nyquist_compliant: true` sign-off box while its frontmatter `nyquist_compliant:` is not `true`** (absent
  included), reading the staged index only. Committed `100755`. Verify:
  `cargo nextest run -p devflow --test nyquist_signoff_hook --no-tests=fail` (5 passed).
- [ ] **[PROJECT]** `scripts/hooks/pre-commit` also **refuses phase source committed outside the
  phase's own worktree**. When `.planning/STATE.md`'s `current_phase` is N and a worktree exists on
  `feature/phase-N`, a commit made from any other branch is refused if it stages `crates/**`, and
  warned (not blocked) if it stages `.planning/phases/N-*/**`. The asymmetry is deliberate: early
  spec commits before the worktree is populated are legitimate and routine, whereas misplaced
  source is the expensive thing to unpick later. The escape hatch is `DEVFLOW_ALLOW_OFF_WORKTREE=1`
  and **not** `--no-verify` — agents reach for `--no-verify` reflexively and it disables every other
  guard in the hook at the same time, whereas a named variable is deliberate and greppable.
  Existence is asked of `git worktree list --porcelain`, not of the `.worktrees/phase-N` path, so
  the answer stays correct when the hook runs from inside a worktree (where that relative path does
  not resolve at all). Guard: `scripts/lint-phase-worktree.sh`; both directions exercised by
  `scripts/test-phase-worktree-guard.sh` (19 checks, including two negative controls that must PASS —
  a guard only ever observed refusing has not been shown to discriminate). The workspace-only test
  `crates/devflow-cli/tests/worktree_guard_harness.rs` runs it inside the nextest workspace run and
  requires exit 0 plus a `passed=N failed=0` line with N > 0, so `scripts/check.sh test` and the
  pre-push container gate fail when it does, without `check.sh` naming a script `develop` lacks.
  That test file and the harness stay out of every `develop` PR cut. The guard reads staged names
  with `git diff --cached --name-only -z --no-relative`:
  the newline form quotes any name with a non-ASCII byte, a quote or a backslash, so a `^crates/`
  match never saw it, and `diff.relative` hides paths outside the current directory. Case 8 covers
  both, each case beside a control proving its condition is live.
  The harness unsets every repository-local git environment variable (`git rev-parse
  --local-env-vars`), queries the real checkout's recorded modes with the inherited config (CI
  accepts its runner-owned checkout only through a global `safe.directory`), and only then disables
  global and system git config for its fixtures; `worktree_guard_harness.rs` asserts that order.
  Its scratch repository also pins hooks and signing
  locally, and case 7 proves that local isolation under a hostile global git config.
- [ ] **[PROJECT]** **`scripts/phase-worktree.sh <N>` is the one command that creates a phase
  worktree correctly**, replacing a four-step manual sequence every step of which was skippable.
  It validates the phase against a real `### Phase N:` heading in ROADMAP.md (phases get
  renumbered — 36 became 35.3), syncs `workspace/denniyahh`, creates the worktree **based on
  `workspace/denniyahh` and never on `develop`**, and asserts the base actually tracks `.planning/`
  before proceeding. That last assertion is not paranoia: `.gitignore` on `develop` ignores
  `.planning/` wholesale, so a develop-based worktree cannot commit CONTEXT.md/PLAN.md/STATE.md at
  all, and CLAUDE.md itself specified the wrong base until 2026-09-04. Re-running is idempotent —
  an existing worktree is fast-forwarded, and a non-fast-forward refuses rather than rewriting
  phase history.
- [ ] **[PATTERN]** **The scan is a standalone, tested script the hook DELEGATES to** —
  `scripts/lint-plan-bashisms.sh`, exercised by `crates/devflow-cli/tests/plan_bashism_scanner.rs`
  (11 cases, run by the nextest gate and therefore by every CI job through `scripts/check.sh`). A hook
  is early feedback; the test suite is the enforcement. The first version of this guard was inline
  in the hook and **untested**, and an external review (46-REVIEWS.md C-04) bypassed it twice by
  *actually committing through it*.
- [ ] **[PATTERN]** **The allow rule is CONTAINMENT, not ordering, and that distinction is the
  whole guard.** A bashism is permitted only when it lies inside the single-quoted region that a
  `bash -c '` opened; single quotes do not nest in POSIX shell, so the region boundary is
  unambiguous. Four cases, all now regression fixtures — measured against the old hook, which
  **committed all four**:
  - `bash -c 'echo "${PIPESTATUS[0]}"'` — accepted; genuinely runs under bash.
  - `echo "${PIPESTATUS[0]}" # bash -c` — refused; a trailing comment opens no region. The old
    hook's `grep -v 'bash -c'` dropped any line *containing* the substring anywhere.
  - `bash -c ':'; echo "${PIPESTATUS[0]}"` — refused; the region closed before the bashism, which
    runs in the outer shell. An ordering rule ("`bash -c` appears first") accepts this.
  - `bash -c "echo ${PIPESTATUS[0]}"` — refused; double quotes open no single-quoted region and
    the outer shell expands before bash starts. Ordering accepts this too.
- [ ] **[PATTERN]** **Archived plans are outside the staged scan (2026-11-08).** `--staged` skips any path under
  `.planning/milestones/`: a milestone close moves every finished phase's PLAN.md there as a renamed destination
  (the v3.0.0 close staged 120 files carrying 1,788 pre-rule flags and the commit was refused), and no executor
  ever runs an archived plan. It is a path-prefix rule, not a filename rule — the same bytes under
  `.planning/phases/` are still refused — and `plan_bashism_scanner.rs` pins both halves
  (`archived_plan_is_skipped_by_the_staged_scan`, `the_same_plan_under_phases_is_still_refused`). Operator
  decision 2026-11-08, chosen over an env override.
- [ ] **[PATTERN]** **Command rules (2026-10-16).** The same scan splits each command in a block into
  words, reading inside a `bash -c '...'` region too, and refuses four shapes that shipped false
  greens or gates that failed correct work: `cargo test` (a filter matching nothing exits 0); a
  `cargo nextest run` without `--no-tests=fail`, with a positional or `--` filter, more than one
  `-E`/`--skip`, or a filter other than exactly `test(=path)`; `rg -c`/`--count`/`--count-matches`;
  and `-p devflow-cli`. A quote that never closes is refused as unparsable. **This makes
  `cargo-nextest` (§8) a requirement for executing any plan**. Since 54.5 (#314) nextest is also
  the gate's test runner: `scripts/install-nextest.sh` installs the checksum-verified 0.9.152 in
  every gate path (CI's `Test`, `Sequential 2-CPU check` and `Service tests` jobs, the devcontainer
  runCmd, and the pre-push container gate), and a missing nextest fails `scripts/check.sh test`
  with a message naming that installer. The documented local test commands (`AGENTS.md`,
  `CONTRIBUTING.md`, `check.sh`'s usage text) are nextest too, so a fresh machine runs
  `scripts/install-nextest.sh` before following them; plain `cargo test` stays a valid local
  runner but is not the gate. Two awks are in use: gawk on the host and **mawk 1.3.4** in
  the pinned devcontainer image, which runs this suite in CI. Keep the awk program to what both
  accept; on 2026-10-16 the suite ran under gawk and the same inputs were probed under mawk.
  `CLAUDE.md` § Repo Traps lists the rules for planners and the plan checker.
- [ ] **[PATTERN]** **Parse BLOCKS, not lines, and treat an unterminated opening tag as an error.**
  A line-based scan cannot see inside a multi-line `<automated>` block, which was the first proven
  bypass; and a parser that matches only *complete* blocks is bypassed by construction — open a
  tag, never close it, and there is nothing to check. Both are fixtures.
- [ ] **[PATTERN]** **List staged files with `--cached --name-only -z --diff-filter=ACM` and
  consume with `read -r -d ''`.** Without `-z`, git QUOTES a path containing non-ASCII or a tab and
  the subsequent `[ -f "$path" ]` fails, skipping the file *silently*. Keep `--diff-filter=ACM` in
  the same breath: a deleted plan has no content to scan and reintroduces the silent skip from the
  other end. A named path that cannot be read is an **error**, never a skip — a check reporting
  success having inspected nothing is the failure class the guard exists to prevent.
- [ ] **[PATTERN]** **When probing a hook end-to-end in a scratch repo, attribute the refusal.**
  `git commit` failing proves only that *some* hook objected. The first run of this repo's own
  probe read `legit=WRONGLY_REFUSED` and the cause was the **commit-msg** Conventional Commit
  validator rejecting the message `t3` — nothing to do with the guard under test. Use a conforming
  commit message, choose a branch and paths that trip neither the protected-branch nor the
  personal-artifact arm, and grep the captured output for the specific guard's own text.
- [ ] **[PROJECT]** `scripts/hooks/commit-msg`: Conventional Commit validator — enforces
  `<type>(<scope>)!: <description>` against the allowed type list, refuses a subject ending in a
  period, warns (does not refuse) past 72 chars, and exempts merge/fixup/squash subjects.
  `DEVFLOW_ALLOW_ANY_COMMIT=1` is the escape hatch for automated tooling. Chains to the global
  hook, then to a displaced repo-local one, the same way `pre-commit`/`post-commit` do.
- [ ] **[PATTERN]** **Every hook file must be committed mode `100755`, and that is worth checking
  rather than assuming.** A hook git tracks as `100644` is silently skipped — git prints only a
  one-line `hint:` about the file not being executable, which is easy to miss in a wall of commit
  output, and *nothing else* indicates the gate is not running. This repo shipped `commit-msg` as
  `100644` from its introduction until 2026-09-03, so Conventional Commit validation was inert
  that whole time. Verify with `git ls-files -s scripts/hooks/` — the mode in the index is what
  propagates to other clones, so `chmod +x` alone is not enough; the mode change has to be
  committed. This is the same class as a gate that runs but cannot fail (see the `rg -c` dead-gate
  note in CLAUDE.md): documenting a check is not the same as it executing.

  **Root cause on this machine: `core.fileMode` is `false` in this repo, so `chmod +x` is invisible
  to git and stages nothing.** That is why the hook was committed non-executable in the first
  place, and it will silently do the same to the next hook added. The fix for an individual file is
  `git update-index --chmod=+x <path>`, which writes the mode into the index directly. Do not
  "fix" this by flipping `core.fileMode` to `true` on a whim — it is commonly set false to suppress
  spurious mode churn on filesystems that do not preserve the bit, and turning it on can produce a
  large unrelated diff. Prefer `update-index` per hook, and verify with `git ls-files -s`.
- [ ] **[PROJECT]** `scripts/hooks/pre-push`:
  - Scrubs `GIT_DIR`/`GIT_WORK_TREE`/etc. before doing anything (prevents a worktree push from
    retargeting the wrong repo — a real incident here, `999.37`).
  - Enforces the release-signing-key policy from §1 for tags and refuses direct pushes to `main`.
  - Runs the **full CI-equivalent check inside the pinned container** (§5), not host tools —
    `scripts/check-in-container.sh all`, with `DEVFLOW_SKIP_CONTAINER_CHECK=1` as an explicit,
    loudly-non-equivalent escape hatch.
  - Then, on the host and on both branches, runs `scripts/check.sh service` (Phase 52.2, D-07b):
    the `#[ignore]` user-unit tests in `service_e2e.rs`, which need a running **systemd user
    manager** (the pinned container has none) and `cargo-nextest`. The target is not in `all`, and
    it fails, naming the manager, instead of skipping when `systemctl --user show -p Version` gets
    no answer. A push from a host or session with no user bus is therefore refused.
- [ ] **[PROJECT]** `scripts/hooks/pre-push` **runs `scripts/check-workspace-divergence.sh` once for
  each pushed commit that carries `.workspace-divergence`, against that commit** (Phase 52.1,
  999.231). The script takes `[BASE_REF] [SHA]` and reads the manifest, the diff against
  `origin/develop`, the committed script modes and `cut-pr-branch.sh`'s `FORBIDDEN_PATHS` from the
  commit, never from the pushing checkout or its index. A delete and a commit with no manifest are
  skipped. Before this, the hook checked only when the checkout had a manifest on disk and judged
  the checkout: a workspace branch pushed from a develop-based checkout went unchecked, and a clean
  PR branch pushed from a workspace checkout was refused.
  - The hook runs the script **beside itself** (`$(dirname "$0")/../check-workspace-divergence.sh`),
    not the pushing checkout's copy, so hook and script are one version.
  - **`core.hooksPath` is relative on this machine** (`scripts/hooks`, since 2026-11-30; it was the
    main checkout's absolute path before). Git resolves it against the committing or pushing
    checkout's root, so each worktree runs its own branch's hooks. A checkout whose branch has no
    `scripts/hooks/` runs none of them, and git says nothing (scratch probe on git 2.56.1).
  - `git ls-tree` refuses glob pathspec magic, and a `done < <(git ...)` loop does not see git
    fail: it reads nothing and passes. The mode check lists all of `scripts/` and filters in bash,
    and every listing is captured before it is read.
  - Verify: `cargo nextest run -p devflow --test pre_push_divergence_e2e --no-tests=fail` (7 tests,
    each running a byte copy of the hook and the script against a scratch repository). The
    fixture commits a passing `scripts/check.sh` stub, and `a_failing_service_target_refuses_the_push`
    shows a failing one refuses the push.
- [ ] **[PROJECT]** `scripts/hooks/post-commit`: warns (never auto-edits) when a `*-SUMMARY.md`
  lands but `STATE.md`'s authored prose wasn't updated to match. Only a summary directly inside a
  phase directory counts; a nested one (a plan review's `52-plan-review-N/SUMMARY.md`) does not.
  It records a stale-state marker at `$(git rev-parse --git-path devflow-stale-state.json)`,
  inside the per-worktree git dir, so it is never tracked and never dirties the tree. The old
  path `.planning/user/errors/state-stale.json` stays ignored by `.planning/user/errors/.gitignore`
  while any checkout's branch still carries the old hook.
  - Verify: `cargo nextest run -p devflow --test post_commit_marker --no-tests=fail`.
- [ ] **[PROJECT]** `scripts/hooks/post-commit` also warns when a dev-setup file changes without
  this checklist moving too. Its path lives in one variable, `checklist_path`, at the top of that
  block — **if this file ever moves again, change that variable**. From the move into
  `.planning/user/` until 2026-09-02 the hook still matched the old `.planning/` path, so the
  check could never pass: it warned on every setup commit even when the checklist *was* updated,
  and no input could silence it. A guard now fails loudly when `checklist_path` names a file that
  does not exist, so the next move surfaces immediately instead of degrading to noise.
  Note the block resolves its own `checklist_root` — the script's `root` variable is assigned
  only inside the SUMMARY.md branch and is unbound elsewhere under `set -u`.
- [ ] **[GLOBAL]** Machine-wide `core.hooksPath` at `~/.config/git/hooks/pre-commit` runs
  **gitleaks** (`gitleaks protect --staged --verbose`, brew-installed, v8.30.1) on every commit
  across every repo, then chains to the repo-local hook if one exists. This is what the
  repo-local pre-commit hook (above) is careful not to shadow.

## 4. GitHub Actions CI

- [ ] **[PROJECT]** `.github/workflows/ci.yml` — **six** jobs. Five run **inside the exact
  same pinned container image** the devcontainer and the pre-push hook use (§5) — the whole point
  being zero host/CI drift; the sixth, `service`, runs on the hosted VM (below). Four (`Test`,
  `Clippy`, `Format`, `Service tests (host user manager)`) are **required** status contexts;
  `Sequential 2-CPU check` and `Dependency checks` are **advisory**. The **fifth required
  context is `Build + test in devcontainer`, which lives in `devcontainer.yml`, not here** — so
  the required set spans two workflow files, and reading only this one under-counts it (both
  rulesets read 2026-12-05, 54.5-01; `ci_parity_guards::every_required_status_context_names_exactly_one_live_job`
  ties each context to exactly one job).
- [ ] **[PROJECT]** `ci.yml` and `devcontainer.yml` run on `push` only for `main` and `develop`
  (`push: branches: [main, develop]`) and on every PR to them, so a commit to a branch with an
  open PR runs each workflow once, not twice. A branch with no open PR gets no CI run (the
  pre-push container gate still runs), and tag pushes no longer trigger CI (54.5 #263, D-01).
  `ci_parity_guards::ci_and_devcontainer_push_triggers_are_filtered_to_main_and_develop` fails
  if either `push:` loses or widens its filter.
- [ ] **[PROJECT]** `Dependency checks` runs `scripts/check.sh deps`: `cargo deny check` plus
  `cargo machete`. Neither tool ships in the pinned image, so the job first runs
  `scripts/install-dep-tools.sh`, the one place their versions are pinned, and `deps` is
  deliberately **not** in `check.sh all` — the pre-push gate would fail on a missing binary
  rather than on a finding. `check.sh deps` refuses loudly when a tool is missing instead of
  skipping. Advisory because `cargo deny` reads the live RustSec advisory database, so a newly
  published advisory can turn it red on a PR that changed nothing.
- [ ] **[PROJECT]** `Service tests (host user manager)` (job `service`, last in `ci.yml`, Phase 52.2
  D-07b) runs `scripts/check.sh service` on the `ubuntu-24.04` hosted VM with **no `container:`**,
  because the pinned image has no systemd user manager. It installs the checksum-verified
  `cargo-nextest` 0.9.152 with `scripts/install-nextest.sh`, the single pin site every gate path
  runs (54.5 D-09); the gate runs nextest, and a missing nextest fails `scripts/check.sh test`
  naming the installer. A
  negative-control step first runs the target with `XDG_RUNTIME_DIR` and
  `DBUS_SESSION_BUS_ADDRESS` unset and requires it to fail naming the manager; that is a **proxy**
  for an unreachable manager, not a removed one. One step then enables **user lingering**
  (`sudo loginctl enable-linger "$USER"`), exports `XDG_RUNTIME_DIR=/run/user/$UID`, waits up to
  60 s for the user manager (starting `user@$UID.service` after 10 s), and runs the target.
  Both rulesets list it as a required status context (read 2026-12-05). Locally, a host user manager
  needs nothing extra for an interactive session; lingering (`loginctl enable-linger`) is only
  needed where no login session keeps the manager running.
- [ ] **[PROJECT]** `.github/workflows/scheduled-deps.yml` runs the same `scripts/check.sh deps` every
  Monday and on demand (`workflow_dispatch`), so a new advisory surfaces without a push (PR #228,
  2026-10-23). GitHub runs schedules only from the **default branch** (`develop`, §2); a manual run on
  `develop` passed the day it merged. `ci_parity_guards::scheduled_deps_workflow_runs_the_pinned_image`
  fails if it drifts from the devcontainer's pinned image.
- [ ] **[PROJECT]** `.github/dependabot.yml`: one grouped weekly PR against `develop` for GitHub Actions
  versions only. No Cargo version-update PRs (each would run the full container CI; `cargo deny`
  covers advisories) and no devcontainer-image updates (three files must match; bumped by hand).
  Automatic security-fix PRs are **on** (a repo setting, not a file; enabled 2026-10-23). They always
  target the default branch and ignore `target-branch`, which is safe only while `develop` is the
  default (§2).
- [ ] **[PATTERN]** **Any container job whose `run:` steps use bash syntax must declare
  `shell: bash`.** GitHub defaults a `run:` step to `bash -e {0}` only on a *bare runner*; inside
  a `container:` job it is `sh -e {0}`, and these Debian images ship dash as `/bin/sh`. So
  `set -euo pipefail` is a hard error there (`set: Illegal option -o pipefail`, exit 2) and other
  bashisms (`[[`, `${v,,}`, arrays) fail *quietly*. `Sequential 2-CPU check` shipped without it
  and died on line 1 of its first two live runs on PR #208 — 42s to red, having executed none of
  the suite, while presenting as an ordinary failing check rather than a misconfiguration.
  Enforced job-scoped (not file-scoped) by `container_jobs_using_bash_syntax_declare_a_bash_shell`
  in `crates/devflow-cli/tests/ci_parity_guards.rs`; a file-scoped check would pass with the
  declaration sitting on the wrong job. Same false-green family as the zsh `${PIPESTATUS[0]}`
  hazard in CLAUDE.md.
- [ ] **[PATTERN]** **A container job that runs the suite declares `options: --init`** (`Test` and
  `Sequential 2-CPU check`). A job container's PID 1 is otherwise `tail -f /dev/null`, which never
  reaps orphans, so a killed agent's orphaned children stay zombies for the whole job, and any
  `kill(-pgid, 0)` "group gone?" probe reads them as alive. The pre-push gate's PID 1 is
  `check.sh`'s bash, which reaps, so it passed the same SHA that failed 18 tests on PR #225
  (2026-10-22). The liveness probes now skip zombies too (`test_support::live_group_members`,
  the rule `supervisor::backstop`'s census already used); `--init` keeps CI's PID 1 matching the
  gate's instead of relying on that alone.
- [ ] **[PATTERN]** **A workflow guard must be a FUNCTION over text, driven by fixtures — not a
  `contains` search over the live file.** A guard that can only ever run against the real workflow
  cannot be made to fail on demand, so it is only ever observed passing, which is not evidence.
  Measured here: with the pinned suite step commented out, the whole-file version still reported
  `1 passed`; a decoy job supplying the tokens passed it too. The replacement
  (`split_jobs` + `recognise_pinned_sequential_job`, same file) scopes to the target job's own body
  and is exercised by five fixtures in `crates/devflow-cli/tests/fixtures/ci-parity/` — one
  positive control plus four negative. Two details that are load-bearing rather than stylistic: the
  splitter anchors to the top-level `jobs:` key (otherwise `push:`/`pull_request:` under `on:` parse
  as jobs — six headers for four real jobs, which made an `>= 4` anti-vacuity assert satisfiable by
  two non-jobs), and it reads RAW lines because indentation is the only thing separating a top-level
  key from a nested one, so a trim-everything helper destroys the signal before use.
- [ ] **[PATTERN]** The CI CPU pin has exactly **one definition site**, `scripts/lib/ci-cpus.sh`.
  Both consumers source it — `scripts/check-in-container.sh` (the pre-push gate) and the
  `Sequential 2-CPU check` job — rather than re-typing the value, because a second copy lets the
  local gate and CI measure different load shapes while both report green. Same class as the
  image-tag duplication above, and enforced the same way: a test
  (`cpu_pin_has_exactly_one_definition_site`) rather than a "keep in sync" comment.
- [ ] **[PATTERN]** The `DEVFLOW_CI_CPUS=all` escape hatch is decided in **one function**,
  `cpu_pin_prefix()` in that same fragment, which sets an argv-prefix array `CPU_PIN` — empty for
  `all`, `(taskset -c "$CPUS")` otherwise. All three consumers call it: the pre-push gate and
  **both** pin sites in the `Sequential 2-CPU check` job. It builds an array rather than running
  the command because the gate needs the value as a prefix inside `docker run`, where a host-shell
  function does not exist. A shell function cannot cross a GitHub Actions step boundary, so each CI
  step sources the fragment again — that is the one definition site being read twice, not a second
  copy. The value of doing it this way is measured, not stylistic: while the conditional existed
  only in the local gate, `DEVFLOW_CI_CPUS=all` passed locally and killed CI with
  `taskset: failed to parse CPU list: all` (exit 1) — a parity break inside the pair of files whose
  only purpose is parity.
- [ ] **[PATTERN]** **A negative control must ASSERT, and the decider must not be the measurer.**
  The `Sequential 2-CPU check` job compares `nproc` unpinned against `nproc` under the pin, and
  the comparison lives in `scripts/assert-cpu-pin.sh <cpu_list> <unpinned> <pinned>` — a script
  that takes all three values as ARGUMENTS and measures nothing. That split is what makes the
  failing direction runnable: a decider inlined in the workflow can only ever be observed on a
  runner that happens to disagree with itself, so its interesting branch never executes. It
  shipped originally as three bare `echo`s under a comment calling one count the negative control
  for the other, which is the shape to watch for — documenting a gate is not implementing one.
  The assertion is conditional (skipped when the list is `all`, and on a <= 2-CPU host where a
  2-CPU pin cannot narrow anything) and **both skips print their reason**, because a silent skip
  and a pass look identical in a job log. Four decision cases are unit-tested in
  `crates/devflow-cli/tests/ci_parity_guards.rs`. What a pass does NOT establish: that rustc or
  the harness threads were confined, or that the runner had 2 cores — only that the pin narrowed
  the count visible to one child process. Affinity inheritance across fork/exec is the mechanism
  relied on, and `nproc` does not measure it.
- [ ] **[PATTERN]** A dedicated `scripts/assert-image-parity.sh` step fails the build if the
  image tag in CI drifts from `.devcontainer/devcontainer.json` — because GitHub Actions can't
  interpolate `env` into `jobs.*.container.image`, so the tag is duplicated by hand and needs an
  explicit guard against silent rot.
- [ ] **[PROJECT]** `.github/workflows/devcontainer.yml` (separate workflow — check its trigger
  and purpose if replicating).
- [ ] **[PERSONAL]** `.github/workflows/agent-test.yml` — the `ci-run` dispatch workflow (workspace-only, with
  `.github/test-routing.toml`); still the uncustomised template: with no `cmd` input it exits 1.
- [ ] **[PROJECT]** `.github/PULL_REQUEST_TEMPLATE.md`, `.github/ISSUE_TEMPLATE/*.md`.
- [ ] No CODEOWNERS file in this repo (confirmed absent) — not part of the current setup.

## 5. Devcontainer / toolchain pinning

- [ ] **[PROJECT]** `.devcontainer/devcontainer.json` — pins `mcr.microsoft.com/devcontainers/rust:2.0.13-1-bookworm`
  explicitly (never a floating tag), persists cargo registry + `target/` as named Docker volumes.
- [ ] **[PROJECT]** `rust-toolchain.toml` — pins an **exact** rustc version (`1.97.1`), not a
  floating `channel = "stable"`, for the same drift-prevention reason as the image pin.
- [ ] **[PROJECT]** the `aarch64-apple-darwin` rustup target — needed by the macOS compile gate
  (`cargo check --target aarch64-apple-darwin` for `devflow-core` and `devflow` with `--all-targets`,
  Phase 50 MAC-1). Install it with `rustup target add aarch64-apple-darwin`; it is per toolchain, so
  add it again after a `rust-toolchain.toml` bump. Without it the gate fails with
  `error[E0463]: can't find crate for core`. The gate compiles only: it never links or runs anything
  for macOS.
- [ ] **[PATTERN]** `scripts/check.sh` (runs fmt/clippy/tests) and
  `scripts/check-in-container.sh` (the same, but launched inside the pinned image) — the single
  source of truth CI, the pre-push hook, and a developer's manual check all call into.
  `check.sh test` runs `env -u INSTA_FORCE_UPDATE INSTA_UPDATE=no cargo nextest run --workspace
  --no-fail-fast --no-tests=fail --retries 0` under `.config/nextest.toml`'s default profile (a
  process per test, 54.5 D-07), then `cargo test --workspace --doc`, and fails with a message
  naming `scripts/install-nextest.sh` when cargo-nextest is missing. The container command first
  runs `scripts/install-nextest.sh /ctarget/tools/bin` (the checksum-verified pinned release,
  cached on the target volume, so only a cold volume downloads it) and puts that dir on `PATH`.
- [ ] **[PATTERN]** `check-in-container.sh` is WORKTREE-AWARE (phase 41, HYG-02): when the
  invocation runs from a git worktree, its `.git` is a FILE pointing at
  `<main>/.git/worktrees/<N>` and the COMMON gitdir (`<main>/.git`) is a second path outside
  the mount — both are bind-mounted at their absolute host paths (detected via
  `git rev-parse --absolute-git-dir` + `--git-common-dir`). A fresh replication that runs
  phase work from `.worktrees/`-style worktrees must keep this or git dies with
  `fatal: not a git repository` inside the container.
- [ ] **[PATTERN]** `check-in-container.sh` derives the `devflow-ci-target` / `devflow-ci-registry`
  volume names PER CHECKOUT (a hash of `REPO_ROOT` suffix). A single shared volume mounted at
  the same `/workspace` path aliases cargo's path-keyed fingerprints across the main checkout
  and worktrees — the worktree build reuses a stale `devflow-core` rmeta and dies with
  `E0599: no variant named Antigravity` (false RED), and the inverse yields a false GREEN.
- [ ] **[PATTERN]** both container gates set `DEVFLOW_E2E_POLL_BUDGET_SECS` (phase7_cli's
  polling budget, #301; 10 s by default, 30 s when `CI` is set): `devcontainer.yml`'s runCmd
  exports 30, and `check-in-container.sh` passes `-e DEVFLOW_E2E_POLL_BUDGET_SECS` (a host value,
  else 30). Neither container sees `CI`, and it is not forwarded because insta changes its
  snapshot-update default under `CI`. `ci_parity_guards.rs` pins both.
- [ ] **[PATTERN]** `check-in-container.sh exec <command> [args...]` (54.5 D-16) runs a command
  instead of `scripts/check.sh` in the pinned image, for the flake loops (`scripts/flake-loop.sh`,
  `scripts/flake-campaign.sh`): `--init`, no `-t` (docker proxies TERM to the container only
  without a TTY), `--name "$FLAKE_CONTAINER_NAME"` (must match `^devflow-flake-`; refused with
  exit 2 otherwise), every exported `FLAKE_*` forwarded, and an absolute `FLAKE_SCRATCH` mounted at
  its own path. It relies on rootless docker: files the container's root writes into that mount are
  owned by the host user, so the host can delete them. Every other target keeps the gate's run.

## 6. Claude Code / agent tooling — mostly [GLOBAL], currently unversioned

- [ ] **[GLOBAL]** `~/.claude/CLAUDE.md` is a **symlink** to `~/.config/agents/AGENTS.md` — your
  actual global instructions file (RULE ZERO, reporting style, coding methodology, etc.).
- [ ] **[GLOBAL]** `~/.claude/rules/*.md` — `git-workflow.md`, `code-style.md`, `context7.md`,
  `effort-routing.md`, and `claude-subagent-worktrees.md`. Loaded into every session automatically.
- [ ] **[PROJECT]** `CLAUDE.md` at repo root — deliberately minimal (24 lines) public-safe repository
  instructions (crate topology, canonical test/check commands, worktree conventions). All generic
  agent rules and verification habits live in `~/.config/agents/AGENTS.md`.
- [ ] **[PROJECT]** `skills-lock.json` — curated to 9 engineering skills (office tools like docx,
  pptx, xlsx, pdf pruned per Retrospective D1).
- [ ] **[GLOBAL]** GSD-core installed as a global npm package (`@opengsd/gsd-pi`, currently
  `1.12.0`), not vendored per-repo — one install serves every project.
- [ ] **[PROJECT]** `.planning/config.json` — per-project GSD config (branching strategy, phase
  branch template, model overrides, feature toggles). This is the part that's genuinely
  project-specific even though the GSD engine itself is global.
- [ ] **[PATTERN]** **`~/.gsd/defaults.json` is NOT a fallback layer under a project.** Verified
  2026-09-03: a repo containing `.planning/` but no `config.json` inherits *nothing* from the
  global file — every key returns not-found, `commit_docs` included, even though the global sets
  it. The global applies only in the loader's Branch D, which requires **no `.planning/` directory
  at all** (so: `new-project` bootstrap, and GSD commands run outside a project). The lone
  exception is the `effort` block, which the install-time effort sync does merge globally — which
  is why `effort` is excluded from the shadowed-key warning. Consequences when replicating:
  - Never "align" a project with the global by **deleting** the project config. You inherit
    nothing and lose the project-only blocks (`git.*`, `mempalace`, `model_overrides`,
    `review.default_reviewers`, `intel`) that have no global counterpart.
  - Never align by **copying** the global verbatim either. The two files use different shapes:
    the global puts `granularity`, `parallelization`, `runtime`, `resolve_model_ids` and `effort`
    at the top level. Copy blindly and you import values at paths that are never read, believing
    you changed something.
  - Validate values against `gsd-core/references/planning-config.md` before porting. Three invalid
    values were found here in one pass: `granularity: "medium"` (valid: `coarse`/`standard`/`fine`
    — it had been silently falling back to the standard band), `discuss_mode: "exploratory"`
    (valid: `discuss`/`assumptions`), and `subagent_timeout: 900` against a **milliseconds**
    schema whose default is `300000`.
  - When porting `effort`, carry `routing_tier_defaults` across with it. Creating an `effort` block
    without them silently kills the tier defaults.
  - `05e264d` (2026-09-01) hit this exact trap the other direction: it copied `skip_discuss`,
    `research_before_questions` and `use_worktrees` **out of** `~/.gsd/defaults.json` into this
    project's `.planning/config.json`, believing they were "already in effect as defaults" — but
    the global file does not layer here, so the effective values had been GSD's built-ins
    (`skip_discuss: false`, `research_before_questions: false`). `use_worktrees` was reverted to
    `false` in `dc66867`; `skip_discuss` was reset to `false` (discuss runs) on 2026-09-07, and
    the global default corrected to match. This project deliberately **runs** the discuss phase.
- [ ] **[GLOBAL]** MCP servers registered via `claude mcp list` (Google Drive/Gmail/Calendar,
  GitHub, plus two currently broken — `gsd-workflow`, `gsd-browser` — worth fixing or dropping if
  replicating cleanly rather than copying the breakage). A Linear server may still be registered;
  it is **not** part of this project's workflow any more (see §7) and does not need replicating.
- [ ] **[GLOBAL, currently empty]** Auto-memory directory convention:
  `~/.claude/projects/<project-path>/memory/` — per-project persistent memory, keyed by encoded
  filesystem path, so it naturally travels with wherever the project lives on disk.
- [ ] **[PROJECT, enabled 2026-08-04, curation widened 2026-08-07]** MemPalace —
  `.planning/config.json`'s `mempalace` block: `enabled: true`, `capture_artifacts: true`,
  `wing: "devflow"`, `memory_mode: "augment"`, `recall_on_plan: true`, plus as of 2026-08-07
  `mirror_kg: true`, `diary_journal: true`, `cross_project_tunnels: true` — the three `ship:post`
  curation tasks the `gsd-mempalace-curator` agent independently gates on (diary entry per phase,
  extract-learnings → temporal-KG mirror, cross-project tunnel proposals; a fourth,
  wing-scoped-prune, is unconditional). Requires the `mempalace` CLI on `PATH` (this machine:
  v3.6.0, installed via `~/.local/bin/mempalace`) — no MCP server registered yet, so transport
  falls back to CLI-only, which the GSD skills support as a first-class path, not a degraded one.
  **The palace itself starts empty** (`mempalace status` reported no palace at
  `~/.mempalace/palace` as of enabling) — capture accrues from new phases going forward; nothing
  was backfilled from this repo's existing `.planning/` history.
- [ ] **[PROJECT, enabled 2026-08-07]** Broken-windows ship gate — `.planning/config.json`'s
  `workflow.windows_enforce: true`. Blocks `/gsd-ship` while `.planning/WINDOWS.md`'s
  `open_count > 0`, and fails closed (blocks) if the ledger's frontmatter counts don't match its
  own entries rather than trusting an unreadable/inconsistent count — caught and fixed once
  already (frontmatter claimed 1 open when the entries showed 0, stale since a Phase 28 fix landed
  without a recount). Resolve items with `gsd-tools windows fixed <id>` or
  `gsd-tools windows waive <id> "<reason>"` (reason required); no automatic recompute verb exists,
  so a frontmatter/entries mismatch needs a manual counter fix.
- [ ] **[PROJECT, enabled 2026-08-05]** TDD capability — `.planning/config.json`'s
  `workflow.tdd_mode: true`. The `tdd` capability ships installed/enabled/active by default, but
  **both** its hooks gate on this key, so it is inert until the key is set: a `plan:pre`
  *contribution* (injects test-first guidance into plan authoring) and an `execute:post` *gate*
  (the end-of-phase TDD review). Enabled from Phase 34 onward; Phases ≤33 predate it and carry no
  `gate_status:` commit trailers, which is why `/gsd-ship`'s TDD Audit section self-suppressed on
  PR #90. **Advisory, not blocking, on its own** — the `execute:post` gate is declared
  `blocking: false`, so a violation prints a table and execution continues. It escalates to
  genuinely blocking only under **MVP+TDD** (`workflow.mvp_mode: true` as well), which additionally
  arms a per-task RED-commit gate: every behavior-adding task must be preceded by a
  `test(NN-PP):` commit touching a test path, or execution halts. `mvp_mode` is **not** set on
  this project, so today's posture is guidance + advisory review.

- [ ] **[PROJECT, 2026-09-13]** Graphify output is ignored by **allowlist**, not denylist.
  `.gitignore` ignores `graphify-out/*` and re-includes only `graph.json`, `manifest.json` and
  `.graphify_analysis.json` — the snapshot CLAUDE.md's graphify rule commits once per phase on
  `workspace/denniyahh`. The earlier denylist missed each new output as graphify grew:
  `.graphify_labels.json`, `.graphify_python` (an absolute host path) and 16 MB dated
  `YYYY-MM-DD/` dumps. Keep the `graphify-out/*` form — a directory-level `graphify-out/` ignore
  cannot be negated and would silently ignore `graph.json` too. Why the snapshot is tracked at all,
  measured 2026-09-13 in scratch worktrees: a checkout *with* `graph.json` regenerates in ~40s and
  keeps its LLM-derived (`_origin: semantic`) nodes; *without* it, `graphify update .` rebuilds
  code-only and every semantic node is gone until a paid LLM pass. `develop` and `main` had neither
  tracked nor ignored `graphify-out/`; PR #211 adds `graphify-out/*` to `develop`, placed under
  "Build artifacts" so syncing `develop` into this branch merges cleanly and still lands before
  the allowlist's `!` re-includes (appending it conflicted in simulation). `main` gets it with
  the next release.

- [ ] **[GLOBAL / PROJECT, operator decision 2026-09-13]** Graphify hooks and environment are
  configured globally (`~/.claude/settings.json` and `~/.codex/hooks.json`), not in tracked repo files
  (per Phase 47 Retrospective D1, eliminating project `.claude/` and `.codex/` configs).
  `GRAPHIFY_NO_BACKUP=1` is set in the global `.claude/settings.json` `env` block to prevent
  `backup_if_protected` from creating dated `graphify-out/YYYY-MM-DD/` folders (~15 MB each), since
  `graph.json` is already tracked in git. Archived phases stay in the graph (`.planning/milestones/`
  retained) to preserve semantic LLM nodes.

## 7. GSD planning structure (`.planning/`)

- [ ] **[PROJECT]** `PROJECT.md`, `ROADMAP.md`, `STATE.md`, `REQUIREMENTS.md` (recreated fresh
  per milestone), `phases/`, `milestones/` (archives), `debug/` (+ `debug/resolved/`),
  `superseded/`, `codebase/` — the standard GSD document set; content is project-specific but the
  *shape* is entirely reusable via `/gsd-new-project`.
- [ ] **[PROJECT]** **Upstream GSD-core defects are filed as GitHub issues against
  `@opengsd/gsd-core`**, in that project's own tracker — not held in a local document. This is
  already the rule CLAUDE.md states for bypassing a known-broken GSD command: the bypass is
  legitimate only when the defect is filed upstream. File it there, then reference the upstream
  issue number from the ROADMAP entry or DevFlow issue that hit it.

  **Retired 2026-09-03:** `.planning/UPSTREAM-GSD-ISSUES.md` — a gitignored symlink into a sibling
  `gsd-core-personal-workspace/scratch/` checkout. Nothing replicating this setup should recreate
  it. Two notes for anyone reading older commits that reference it: the symlink was already absent
  from `.planning/` when this entry was retired, and the claim elsewhere in this checklist that
  `scripts/hooks/post-commit` self-healed it was **never true of the shipped hook** — verified
  2026-09-03, zero occurrences of `upstream` or `symlink` in that file, against a control showing
  the behaviours the hook *does* have (`checklist_path`, `SUMMARY`) present 6 times each. So the
  document had no automated upkeep and drifted unnoticed; that is a large part of why it is being
  replaced by a tracker that other people can see.

  Numbering tells the two trackers apart at a glance: DevFlow issues are low (≤ #206 as of
  2026-09-03); gsd-core issue numbers are in the thousands and turn up inside warning strings
  emitted by the installed package (e.g. the `#3532` shadowed-global-defaults diagnostic). A
  four-digit number in GSD output is never one of yours.
- [ ] **[PROJECT]** `.planning/config.json` sets **`workflow.use_worktrees: false`**, deliberately
  (2026-09-05). This is not a preference — on Claude Code, GSD executor worktrees are forked from
  `origin/HEAD` and the harness ignores the project's `worktree.baseRef` (#48, upstream
  claude-code#44965). A phase branch is by definition ahead of `origin/HEAD` for its whole life,
  so `worktree.base-check` auto-degrades to sequential on **every** phase — parallel executor
  worktrees are structurally unavailable here, not merely unavailable today.

  Declaring the degrade in config rather than discovering it per-dispatch is what makes it
  survivable. The isolation sentinel that records a shell-computed degrade carries a **10-minute
  TTL** (`hooks/lib/isolation-sentinel.js`), and `execute-phase.md` writes it once at `initialize`
  and never refreshes it — so any executor running longer than 10 minutes stales it and the *next*
  plan's dispatch is denied (filed upstream as gsd-core#4317). `workflow.use_worktrees: false` is
  the one degrade the guard re-derives from config on a stale or absent sentinel, so it is immune
  to both that TTL and the re-query clobber of gsd-core#4222. Verified: with the sentinel deleted,
  `gsd-tools query dispatch-isolation --raw` returned `harness-worktree` before the change and
  `none` after.

  Consequence to know about: sequential dispatch has no hard-pin to the orchestrator's worktree
  root (gsd-core#4254), so an executor subagent can spawn with cwd on the *primary checkout* and
  commit to the wrong branch silently. Until that lands upstream, every executor dispatch must
  carry the orchestrator's absolute worktree path and a branch assertion in its prompt — see
  CLAUDE.md.
- [ ] **[PROJECT]** Issue tracking is **GitHub Issues only** (`denniyahh/devflow`). ROADMAP.md
  `999.x` backlog entries are the primary record; mirror one to a GitHub issue when it needs to be
  visible outside the repo. **Linear is no longer used** (retired 2026-09-02). Historical
  `**Linear:** [DEN-nnn]` links in ROADMAP.md and STATE.md are left in place deliberately — they
  record where an item was tracked at the time, and rewriting them would falsify the history.
  Migrated items already read `**GitHub:** [#nnn] (migrated from Linear DEN-nnn)`; follow that
  form if you migrate more.

- [x] **[PROJECT, workspace-only]** `scripts/close-phase.sh pr|finish <N>` runs the mechanical phase close-out
  (cut, push, PR, required checks, Graphify review (optional, not waited for), merge-back, sync, reinstall). Needs `gh`, `cargo`, `devflow`
  on PATH and `core.hooksPath` set; state and logs live in `${XDG_STATE_HOME:-~/.local/state}/devflow-close-out/`.
  It never merges the PR or deletes branches/worktrees. Listed as `only` in `.workspace-divergence` with its test
  `crates/devflow-cli/tests/close_phase_script.rs`.

## 8. Language/build tooling — [PROJECT], Rust-specific

- [ ] Cargo workspace: `devflow-core` (lib) + `devflow-cli` (bin). Zero network-dependency
  policy for `devflow-core`'s **runtime** graph — no network crate among its `[dependencies]`
  (serde, serde_json, toml, clap, thiserror, tracing, tracing-subscriber, semver,
  git-conventional, libc). Since Phase 54 (54-01, D-21) the `devflow` CLI crate, and only it,
  depends on `ureq` 3 (`default-features = false`, feature `rustls`) for the blocking POST to
  TypeSafe's Jev endpoint; `cargo tree -p devflow-core -e normal` must list no `ureq`, `rustls`
  or `ring`. Its TLS stack passes `cargo deny check licenses` only through per-crate
  `[licenses] exceptions` in `deny.toml`, the global `allow` list unchanged: `ring`,
  `rustls-webpki` and `untrusted` (ISC), `subtle` (BSD-3-Clause), `webpki-roots`
  (CDLA-Permissive-2.0). A new crate needing one of those licenses gets its own entry. The
  policy does **not** cover `[dev-dependencies]`: `tempfile` and, since Phase 47, `insta`
  (the prompt-text snapshot drift guard, 47-CONTEXT.md D-14/D-15) are test-only. `cargo deny`
  with this `deny.toml` does not traverse dev-dependencies, and `cargo machete` 0.9.2 does not
  analyze them, so neither tool polices that half.
- [ ] **Snapshot baselines (`insta`).** `cargo-insta` is NOT installed, and `scripts/check.sh test`
  runs cargo nextest under `env -u INSTA_FORCE_UPDATE INSTA_UPDATE=no`, so a missing or mismatched
  `.snap` fails there and nothing in the dev loop writes one. The only way to create (or
  deliberately re-bless) a baseline is this recipe, run once, on purpose:
  `INSTA_UPDATE=always cargo test -p <crate> <testname>` — then READ the generated
  `src/snapshots/*.snap` before committing it. `*.snap` is tracked (it is the reviewable
  artifact); `*.snap.new` is gitignored. Never export `INSTA_UPDATE` or `INSTA_FORCE_UPDATE` from
  a shell profile or CI image: `check.sh` neutralises both, but a bare `cargo test` or
  `cargo nextest run` does not.
- [ ] `~/.cargo/credentials.toml` exists (crates.io publish auth) — contents not inspected here;
  needed to reproduce the publish step, not the dev-loop itself.
- [ ] Publish order matters: `devflow-core` before `devflow`. `scripts/cut-release.sh publish`
  runs them in that order, and the release preflight states the order it derives from the
  workspace.
- [ ] **[TRACKED]** Release preflight tool: `tools/release-preflight` (package `release-preflight`,
  `publish = false`, so it is a workspace member that is never published and is left out of the
  publish order). `scripts/cut-release.sh check` runs `cargo run -q -p release-preflight -- check`
  and `scripts/cut-release.sh verify` runs `cargo run -q -p release-preflight -- verify`, so the
  release cut needs only a Rust toolchain, not an installed `devflow`. It replaces
  `devflow release --check`/`--verify` in Phase 52. Its tests run in `scripts/check.sh all`
  (workspace-wide), and cargo-deny checks its license because `deny.toml` does not ignore
  unpublished members.
- [ ] **[GLOBAL / PROJECT]** Rust AI harness tooling: `cargo-deny` (`deny.toml`), `cargo-machete`,
  `cargo-semver-checks`, `cargo-mutants`, `cargo-llvm-cov`, `cargo-nextest`, and `miri` (via nightly).
  `cargo-deny` and `cargo-machete` are the two a gate runs: `scripts/check.sh deps`, with the versions
  pinned in `scripts/install-dep-tools.sh` (§4). `deny.toml` is tracked on `develop` since #214; from
  `22d9ff3` until then it existed only on `workspace/denniyahh`. Without it `cargo deny check` falls
  back to an empty license allowlist and fails the licenses check.


## 9. Token/usage tracking (from earlier conversation, for completeness)

- [ ] **[GLOBAL]** `/usage` slash command — current-session token/cost, live in Claude Code.
- [ ] **[GLOBAL]** `npx ccusage@latest claude session` — historical per-session token/cost
  across all projects, reading Claude Code's own JSONL transcripts
  (`~/.claude/projects/<project>/*.jsonl`). Verified working on this machine.

---

## The actual gap, restated plainly

§1's `.gitconfig` + `include.path` is the template: a small tracked file, pulled in with one
setup command, deliberately scrubbed of anything person- or machine-specific. That pattern isn't
generalized yet.

Everything tagged **[GLOBAL]** above already applies to every project on this machine — but
**none of it is version-controlled**. `~/.claude/`, `~/.config/agents/`, and
`~/.config/git/hooks/` are not git repos. If this machine were lost or a new one set up, none of
this would come back automatically. That's the concrete first task for the "capture and
replicate" mini-project discussed earlier: a dotfiles-style repo covering the GLOBAL-tagged items
above, plus a small `gh api`-based script for the GitHub branch-protection settings in §2, which
have no file representation to version-control in the first place — `.gitconfig` can't help there
since GitHub's branch protection lives in the platform's settings, not in anything git tracks.
