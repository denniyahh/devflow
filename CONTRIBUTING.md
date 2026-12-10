# Contributing to DevFlow

Thanks for your interest! DevFlow is an opinionated AI-driven development workflow automation CLI written in Rust — it bakes in one developer's specific take on branching, gating, and verification rather than trying to be a universal platform.

## Setup

```bash
git clone https://github.com/denniyahh/devflow.git
cd devflow
cargo build
scripts/install-nextest.sh   # the pinned, checksum-verified cargo-nextest the gate runs
scripts/check.sh test        # the gate: cargo nextest run --workspace, then the doctests
```

The gate runs every test in its own process under cargo-nextest. Plain `cargo test` is still a
valid local runner, but it is not the gate: it shares one process per test binary.

Flaky tests are measured with `scripts/flake-loop.sh`, which repeats one named test a counted number of times under a
pinned load and a wall-time cap and writes a one-line result, and `scripts/flake-campaign.sh`, which runs a queue of
such loops detached, one at a time, each capped from its start, and gates on their results. A loop that must run in
the pinned image goes through `scripts/check-in-container.sh exec <command> [args...]`: the gate's image, mounts, CPU
pin, lock and nextest install, run in a container named by `FLAKE_CONTAINER_NAME` (`devflow-flake-…`), with every
`FLAKE_*` variable forwarded and the `FLAKE_SCRATCH` directory mounted at its own path.

### Pre-push hook (optional, recommended)

A tracked hook at [`scripts/hooks/pre-push`](scripts/hooks/pre-push) runs the
same fmt/clippy/test checks CI requires, before the push leaves your machine:

```bash
git config core.hooksPath scripts/hooks
```

Two things this hook does that are load-bearing:

- It clears git's repository-local `GIT_*` variables before running the
  tests. Git exports `GIT_DIR` into hooks when you push **from a linked
  worktree**, and `GIT_DIR` outranks a process's working directory when git
  decides which repository to act on — so without the scrub, every test
  fixture that shells out to git in a tempdir retargets *your real checkout*
  instead. This is not hypothetical: it once flipped this repository to
  `core.bare=true`, moved a worktree's HEAD onto a fixture branch and
  rewrote the committer identity.
- [`scripts/hooks/pre-commit`](scripts/hooks/pre-commit) delegates to
  whatever pre-commit hook you already had. `core.hooksPath` replaces the
  hooks directory wholesale, so without that shim the command above would
  silently switch off a global secret scanner. It is a no-op if you have no
  such hook.
- `pre-commit` runs its own secret scan, `gitleaks git --pre-commit --staged
  --redact`, on every commit, so **install
  [gitleaks](https://github.com/gitleaks/gitleaks#installing)** before
  setting `core.hooksPath`: without it on `PATH` the hook refuses the commit
  rather than skip the scan. A finding refuses the commit with the secret
  redacted; a false positive goes in `.gitleaksignore` by fingerprint.
- [`scripts/hooks/commit-msg`](scripts/hooks/commit-msg) enforces Conventional
  Commit formats (`feat:`, `fix:`, `chore:`, etc.) on every commit subject and
  warns if the subject exceeds 72 characters, keeping git history and automated
  changelog generation clean. It also rejects a subject ending in a period.
- `pre-commit` also refuses a `crates/**` commit made outside the active
  phase's worktree (`scripts/lint-phase-worktree.sh`; set
  `DEVFLOW_ALLOW_OFF_WORKTREE=1` when that is intended). It does nothing
  without a `.planning/STATE.md`. `scripts/phase-worktree.sh <N>` creates the
  worktree from your workspace branch.
- `pre-push` also runs `scripts/check-workspace-divergence.sh` for each pushed
  commit that carries a `.workspace-divergence` file (Workflow B), against that
  commit and not against the checkout the push comes from: every difference
  from `develop` must be declared there, and every hook and top-level script
  must be committed executable. A delete and a commit with no such file are
  skipped. The hook runs the copy of the script beside itself, so a
  `core.hooksPath` shared by several worktrees runs one version of both.
- `pre-commit` and `pre-push` each run any executables in
  `scripts/hooks/pre-commit.d/` and `scripts/hooks/pre-push.d/`, in name order,
  with the hook's arguments; the first failure fails the hook. `develop` ships
  none. A personal workspace branch adds its own checks there as new files
  instead of editing the shared hooks (see Workflow B). A `pre-push` drop-in
  gets no stdin, because the hook has already read the ref list.

### Repository git policy

Git cannot version `.git/config`, so settings that must survive a fresh clone
live in the tracked [`.gitconfig`](.gitconfig) and are pulled in once:

```bash
git config --local include.path ../.gitconfig
```

(the path is relative to `.git/config`). This turns on SSH-format signing for
both commits and tags, and configures the git-flow branch model. It
deliberately does **not** set `user.signingkey` — that is per-contributor and
this repository is public.

Because the model is supplied by that include, **do not run `git flow init -d`**:
its default production branch is `master` and this repository's is `main`, so
the defaults would misconfigure git-flow against a branch that does not exist,
surfacing only later at release or hotfix time. With the include in place,
`git flow feature start <name>` works directly.

### Release signing

Releases and `main` are restricted to the maintainer's key, enforced by
`scripts/hooks/pre-push`.

This matters here more than in most repositories because DevFlow is developed
with an AI agent that commits under **its own** signing key. Two keys are
therefore in play, and they are not interchangeable:

| Config | Signs | Whose key |
|---|---|---|
| `user.signingkey` | ordinary commits | the agent's, on a machine where it works |
| `devflow.releaseSigningKey` | release tags, `main` | the maintainer's — the only key permitted |

Both are configured with the same `user.email`, so a tag signed with the wrong
key looks correct everywhere a human checks: `git log`, `git tag -v`'s signer
line, and GitHub's "Verified" badge all show the maintainer. Only the key
fingerprint differs, which is why the hook compares fingerprints.

If you cut releases, set your key once:

```bash
git config --local devflow.releaseSigningKey ~/.ssh/<your-key>.pub
```

Then tag with it explicitly, since `user.signingkey` may point elsewhere:

```bash
git -c user.signingkey="$(git config --get devflow.releaseSigningKey)" \
    tag -s vX.Y.Z -m "vX.Y.Z"
```

Leaving `devflow.releaseSigningKey` unset disables the check entirely, so a
contributor who never cuts a release needs no configuration. Once set there is
no override flag — an override is what a mistaken release would reach for. To
push a rejected tag, re-sign it with the right key.

### Distrobox (optional)

If you use [distrobox](https://github.com/89luca89/distrobox), you can create an isolated environment:

```bash
distrobox create --name devflow-dev --image fedora:41
distrobox enter devflow-dev
# install Rust, build, test as above
```

### Dev Container (optional)

The repo includes a [`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json)
with the `rust-toolchain.toml`-pinned stable toolchain (`clippy` + `rustfmt`) preinstalled and
cargo registry/`target` caches persisted across rebuilds. Open the repo in VS Code and choose
"Reopen in Container", or run `devcontainer up --workspace-folder .` (via the
[Dev Containers CLI](https://github.com/devcontainers/cli)) to get a reproducible build/test
environment without installing Rust locally.

## Development

```bash
# Build
cargo build

# Run all tests the way the gate does (cargo nextest run --workspace + doctests)
scripts/check.sh test

# Quick local run (needs scripts/install-nextest.sh once; plain `cargo test` also works)
cargo nextest run --workspace

# Lint (must include --all-targets, or test code goes unlinted)
cargo clippy --workspace --all-targets -- -D warnings

# Format check
cargo fmt --check

# Run a specific command
cargo run -- status
```

### Testing notes

The git-flow tests create throwaway fixture repositories. If you sign commits
or tags globally, disable signing for these fixtures so the tests don't block
on a GPG prompt. The test harness sets this per-fixture, but if you run any
manual git steps against a fixture, use:

```bash
git config commit.gpgsign false
git config tag.gpgsign false
```

See [§ AI Change Acceptance](#ai-change-acceptance) for what a test must
demonstrate to be accepted, and which test shapes are rejected outright.

## Workspace Architecture & Branching Strategy

DevFlow uses a **Dual-Tier Workspace Architecture** to keep shared branches clean, contributor-friendly, and reproducible, while allowing maintainers and AI agent operators to version-control their personal workflows, prompts, and planning databases.

```mermaid
gitGraph
   commit id: "v2.9.0"
   branch develop
   checkout develop
   commit id: "feature-code"
   branch "workspace/contributor"
   checkout "workspace/contributor"
   commit id: "agent-prompts-and-gsd"
   checkout develop
   commit id: "upstream-fix"
   checkout "workspace/contributor"
   merge develop id: "sync-code"
```

### 1. Shared Clean Base (`main`, `develop`, `feature/*`)
The default shared branches contain **only** source code, tests, documentation, and the baseline development container. They are kept strictly free of personal AI agent configs, prompts, local SQLite planning databases, and machine-specific MCP tool definitions.

- **Pre-commit & Pre-push guards (enforced)**: `scripts/hooks/pre-commit` and `scripts/hooks/pre-push` actively refuse commits and pushes that contain personal artifacts (`.agents/`, `.codex/`, `.claude/`, `.planning/`, `.gsd/`, `.mcp.json`, `CLAUDE.md`, `skills/`) on any non-workspace branch.

### 2. Personal Workspace Branches (`workspace/<handle>`)
If you use AI agent harnesses (Claude Code, Codex, Antigravity, Hermes), custom MCP servers, or local workflow planners (GSD), keep them versioned on a personal workspace branch:

- Name your branch after your GitHub handle (e.g. `workspace/<handle>` or `personal/<handle>`).
- You can commit your agent definitions, custom prompts, skills, and planning dossiers to your workspace branch and push it to GitHub so your environment is accessible anywhere.

### Contributor Workflows

#### Workflow A: Standard Code Contributions (No AI tooling required)
1. Fork and clone the repository.
2. Cut a feature branch from `develop`:
   ```bash
   git checkout -b feature/my-feature develop
   # or with tracked alias: git feature-start my-feature
   ```
3. Implement changes, add regression tests, and run `scripts/check.sh test` (or `cargo nextest run --workspace` for a quick local run).
4. Submit a PR against `develop`.

#### Workflow B: AI-Driven & Agent Workspace Contributions
1. Keep your primary orchestrator/agent checkout on your personal workspace branch (`workspace/<handle>`). Ensure it is up to date:
   ```bash
   git checkout workspace/<handle>
   ./scripts/sync-workspace.sh
   ```
2. Fork your feature worktree directly from `workspace/<handle>` using `workspace/<feature>` (e.g. `workspace/my-feature` or `workspace/<handle>-my-feature`) so agent harnesses, `.planning/`, and skills remain available without triggering hook rejections (avoid nested slashes like `workspace/<handle>/<feature>` due to Git ref D/F conflicts with the base branch):
   ```bash
   git worktree add .worktrees/my-feature -b workspace/my-feature workspace/<handle>
   cd .worktrees/my-feature
   ```
3. Implement changes, run agent planning and verification, and commit code and planning artifacts freely.
4. When ready to submit upstream, extract a clean, review-ready PR branch:
   ```bash
   ./scripts/cut-pr-branch.sh
   # Cuts a pristine feature/my-feature branch off origin/develop,
   # cherry-picks code commits, and strips personal/planning artifacts.
   ```
   On a DevFlow phase branch (`feature/phase-N`) it runs in phase mode: it replays the commits scoped to that phase (`feat(N-07): ...`), wherever they were committed, onto `feature/phase-N-pr`. Before replaying, it lists on stderr every commit outside the phase's scope that touches a file which would reach `develop` (`skipped <short-sha> <subject>`); read that listing, and replay a commit that belongs in the PR with `--include <sha>` (repeatable). It ends with a fidelity report; review any path it lists as differing from your branch.
5. Test, push, and submit the clean PR:
   ```bash
   git checkout feature/my-feature
   ./scripts/check-in-container.sh
   git push -u origin feature/my-feature
   gh pr create --base develop --head feature/my-feature
   ```
6. After your PR is merged upstream:
   ```bash
   # In your base checkout:
   git checkout workspace/<handle>
   # 1. Archive planning notes and verification records from the feature
   git merge workspace/my-feature -m "chore: archive my-feature planning records"
   # 2. Sync latest code from develop
   ./scripts/sync-workspace.sh
   # 3. Clean up the feature worktree and branch
   git worktree remove .worktrees/my-feature
   git branch -d workspace/my-feature
   git push origin workspace/<handle>
   ```

   **Keeping the two tiers apart.** The workspace branch adds files; it does not edit files that `develop` also carries, except the ones it declares. Declare workspace-only paths and deliberately modified shared files in a committed, workspace-only `.workspace-divergence` file, one per line (`only <path>` or `modified <path>`). `cut-pr-branch.sh` never replays an `only` path. Put workspace-only hook checks in `scripts/hooks/pre-commit.d/` or `scripts/hooks/pre-push.d/` rather than editing the shared hooks. A per-checkout `devflow.toml` (for example `base_branch`) is ignored on `develop`; a workspace branch that tracks `.planning/` may track its own.

## Project Structure

```
crates/
├── devflow-core/     ← Library crate: state machine, config, git, versioning, agents
└── devflow-cli/      ← Binary crate: clap CLI wrapper
```

## Code Style

- Rust edition 2024
- All public items must be documented
- Error handling via `thiserror`
- No `unwrap()` in library code — use `Result`
- Structured output from core, formatting in CLI

## PR Process

1. Fork the repo
2. Create a feature branch: `git checkout -b feature/my-feature develop`
3. Write code, add tests
4. Ensure `scripts/check.sh test` passes and `cargo clippy --workspace --all-targets -- -D warnings` is clean
5. `cargo fmt`
6. Submit a PR against `develop`
7. CI runs tests + clippy + format check

**Required checks** — a PR must pass all five CI jobs before it can merge
(mirrors [`.github/workflows/ci.yml`](.github/workflows/ci.yml) and [`.github/workflows/devcontainer.yml`](.github/workflows/devcontainer.yml)):

- `scripts/check.sh test` (`cargo nextest run --workspace` with `--retries 0`, then `cargo test --workspace --doc`)
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo fmt --check`
- `Build + test in devcontainer`
- `scripts/check.sh service` (`Service tests (host user manager)`: the systemd user-unit tests on a host user manager)

`scripts/check.sh all` runs the first three locally, and
[`scripts/hooks/pre-push`](scripts/hooks/pre-push) runs them in the pinned
container and then `scripts/check.sh service` on the host before a push.
The `--all-targets` scope is load-bearing: the narrower `cargo clippy -- -D
warnings` does not compile test targets, so lints inside `#[cfg(test)]`
modules pass it and then fail CI. Regression guards for this live in
`crates/devflow-cli/tests/devcontainer_ci_failfast.rs`.

`scripts/check.sh service` runs the host-only tests that start real systemd
user units (`crates/devflow-cli/tests/service_e2e.rs`, which are `#[ignore]`
so the container suite skips them). It is not part of `all`, because the
pinned container has no user manager. It needs a running systemd user manager
and `cargo-nextest`, and fails, naming what is missing, when either is absent:
it never skips. The pre-push hook runs it on the host after the container
gate, and CI's advisory `service` job runs it on a hosted VM.

Ordinary code contributions need no agent credentials or API keys — the build
and the full test suite run offline. Agent CLIs (Claude, Codex, OpenCode) are
only needed to exercise `devflow start` against a live agent, not to build,
test, or pass CI.

## AI Change Acceptance

Effectively every change to this repository is authored or substantially
modified by an AI agent — that is the default, not a special case — so the
acceptance bar for a change is written down here rather than assumed.

A change is accepted only when it demonstrates all five of the following:

1. A regression test that fails before the change.
2. At least one assertion at a public or otherwise stable boundary, not only
   a private helper.
3. Evidence the test fails for the intended reason — not a setup error, a
   compile failure, or an unrelated panic.
4. Full affected-package tests, `cargo clippy --workspace --all-targets -- -D
   warnings`, and `cargo fmt --check`, all clean.
5. Independent review of both the implementation and the test signal — a
   correct-looking implementation reviewed alone is exactly how a test that
   cannot fail gets through.

A test is rejected outright, regardless of whether it currently passes, if it
does any of the following:

1. Asserts only constants, never an implementation's actual output.
2. Reproduces the production algorithm inside the test body, so the test and
   the code fail together and pass together.
3. Compares a function call with itself.
4. Greps implementation text as a substitute for a runtime contract that
   could have been asserted directly.

Enforcement lives at code review: `/gsd-code-review` applies this contract to
each change, so it is applied, not aspirational.

The single source of truth for this contract is
[`.claude/skills/ai-change-acceptance/`](.claude/skills/ai-change-acceptance/),
which spells out the check a reviewer performs and the failure signature for
each requirement and rejection pattern above, plus worked examples drawn from
this repository's own history. If this section and the skill ever disagree,
**the skill wins** — this section is prose for a human contributor, not a
second copy of the contract.

## Cutting a Release

**Both `develop` and `main` are protected branches** — direct pushes are
rejected ("Changes must be made through a pull request", plus required status
checks) even for the maintainer. Every step below that changes a branch goes
through a PR.

> **Commit guard (enforced, not just documented):** `scripts/hooks/pre-commit`
> refuses to commit directly on `develop` or `main` — both are PR-protected, so
> such a commit would be rejected at push time anyway. There is no override;
> the fix is `git switch -c <branch>` first. This makes step 2's "put the work
> on a branch" mandatory at the commit level rather than a convention an
> inattentive release cut can skip.

`scripts/cut-release.sh` runs the steps below in order. Its read-only checks
come from the unpublished workspace tool in `tools/release-preflight`:
`scripts/cut-release.sh check` (self-pin, `develop`/`main` divergence,
crates.io publish order, changelog version) before the cut, and
`scripts/cut-release.sh verify` (the tag is on `main`, the `main`→`develop`
sync ran) after it. Both read already-fetched refs; the script fetches first.

1. Bump the version in **two** places in the root `Cargo.toml`: `version`
   under `[workspace.package]`, **and** `devflow-core`'s `version` under
   `[workspace.dependencies]`. Bumping only the first is the easy miss;
   `crates/devflow-cli/tests/workspace_version_pin.rs` guards the pair, but
   only after the fact. Then `cargo build` to sync `Cargo.lock`, and add a new
   top `## X.Y.Z` section to `CHANGELOG.md`.
2. Since `develop` is protected, put step 1 (and any work being released) on a
   branch and open a PR into `develop`. Merge it once CI is green.
3. Open a PR from `develop` into `main` titled
   `release: vX.Y.Z — <short description>`.
4. Once CI is green, squash-merge it (this repo's branch settings only
   allow squash merges into `main` — real merge commits are disabled).
5. Tag the resulting commit on `main` with the maintainer key, using the same
   explicit key-selection form documented in [§ Release
   signing](#release-signing) — never a bare `git tag -s`, which signs with
   whatever `user.signingkey` happens to be on the machine running it (the
   agent's, on a machine where the agent works):

   ```bash
   git -c user.signingkey="$(git config --get devflow.releaseSigningKey)" \
       tag -s vX.Y.Z <commit> -m "vX.Y.Z"
   git push origin vX.Y.Z
   ```

   Use `-s` with the explicit key selection, not `-a`: signing is already on
   by repository policy (`.gitconfig`'s `[tag] gpgsign = true`), so the risk
   here is not an unsigned tag but a tag signed with the *wrong* key — one
   that looks correct in `git log`, `git tag -v`'s signer line, and GitHub's
   "Verified" badge, because both keys share the same `user.email`. Only the
   key fingerprint differs, which is why `scripts/hooks/pre-push` compares
   fingerprints rather than trusting the signer string. Verify with
   `git tag -v vX.Y.Z`.
6. **Immediately run `scripts/sync-main-to-develop.sh`** from a clean
   `develop` checkout. It produces a merge commit locally; because `develop`
   is protected you cannot push it directly — put it on a `sync/` branch and
   open a PR into `develop`.

   > **The sync PR must be merged with a merge commit, NOT squashed.**
   > Squashing collapses the two parents into one and discards the ancestry
   > link, which is the entire point of the step.
   >
   > **Do not use auto-merge on this PR.** It defaults to squash, which is
   > exactly how the v2.0.0 sync failed on 2026-07-27 — the PR merged, the
   > link was destroyed, and a second PR was needed to repair it. Use the
   > **"Create a merge commit"** button explicitly. This is not a repository
   > restriction to work around: `allow_merge_commit` is `true` and the
   > `develop` ruleset permits `["merge","squash"]`; auto-merge simply does
   > not pick the one this step requires.

   Confirm the step actually worked — a squashed sync looks successful:

   ```bash
   git merge-base --is-ancestor origin/main origin/develop && echo OK
   ```

   If that prints nothing, the link was not created and the sync must be redone.

7. Create a GitHub Release for the tag (convention since v1.7.0, and how the
   CHANGELOG section reaches users who don't read the repo): run
   `scripts/cut-release.sh github-release`.

Step 6 is not optional. Because `main` only accepts squash merges, its new
release commit has no parent relationship back to `develop` — skip this
step and the *next* release PR will conflict against a stale merge-base
(this happened going into v1.5.0: main and develop had silently diverged
since v1.4.0, producing conflicts across 11 files including core Rust
source). The script performs a content-preserving `-X ours` merge — it
verifies the resulting tree is byte-identical to develop's before allowing
itself to proceed — so it only ever links history, never changes content.
Confirm it worked with `git merge-base --is-ancestor origin/main
origin/develop`.

To publish to crates.io after tagging: `cargo publish -p devflow-core`
**first**, then `cargo publish -p devflow`. This ordering is a hard
requirement, not a convention — `devflow`'s manifest depends on
`devflow-core` by version rather than by path once packaged, and as of
v1.8.1 `devflow-cli` also carries a dev-dependency on it for the
`test-support` feature. Publishing out of order fails to build. `cargo
publish` waits for the registry to make the crate available before
returning, so the second command can follow immediately.

To deploy updated documentation to GitHub Pages after release: run
`scripts/cut-release.sh docs` (which runs [`scripts/deploy-docs.sh`](scripts/deploy-docs.sh)
to build the autwicky-scaffolded MkDocs wiki and push to `gh-pages`).

## Commit Conventions

DevFlow strictly enforces [Conventional Commits](https://www.conventionalcommits.org/):
`type(scope): description`, imperative mood, lowercase description, no period at the end.

- **Allowed types:** `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`, `release`, `merge`, `sync`.
- **Breaking changes:** Add `!` before the colon, e.g. `feat(api)!: change default timeout`.
- **Enforcement (enforced locally via hook):** [`scripts/hooks/commit-msg`](scripts/hooks/commit-msg) automatically validates every commit message on commit creation when `git config core.hooksPath scripts/hooks` is configured.
- **Automated SemVer & Changelog:** Commits authored with Conventional Commits allow [`scripts/cut-release.sh`](scripts/cut-release.sh) and DevFlow's version engine to automatically calculate the next SemVer bump and draft release notes.


## Logging Conventions

DevFlow uses the [`tracing`](https://docs.rs/tracing) crate for structured
diagnostic logging. All log output goes to **stderr**; stdout is reserved for
agent/system output.

### Writing log events

```rust
use tracing::{info, debug, warn, error};

// State transitions and milestones
info!(before = %old_step, after = %new_step, phase = phase, "step_entered");

// I/O and detail operations
debug!(path = %path, "saved state to disk");

// Recoverable anomalies
warn!("force-pushing branch {branch}");

// Fatal conditions
error!("failed to load config: {err}");
```

### Structured events for state transitions

State transitions in `workflow.rs` should emit paired `step_entered` /
`step_exited` events at `INFO` level with `(before, after, phase)` fields:

```rust
info!(before = %current, after = %next, phase = state.phase, "step_entered");
```

### Controlling log output

| Variable | Purpose |
|---|---|
| `RUST_LOG` | Controls verbosity. Unset or empty means `off`: no tracing lines. Set to `error`, `warn`, `info`, `debug`, or `trace`. Use targeted directives like `devflow_core=debug,devflow=info` to filter by crate. |
| `DEVFLOW_LOG_FORMAT` | Set to `json` for machine-readable JSON output (one JSON object per line on stderr). |

### Do's and Don'ts

- **Do** use `tracing` macros (`info!`, `debug!`, `warn!`, `error!`) — never
  `println!` or `eprintln!` for diagnostic output.
- **Do** log to stderr; reserve stdout for structured results and agent output.
- **Do** use structured fields (`field = value`) instead of string interpolation
  for machine-parseable log entries.
- **Do** add `#[tracing::instrument]` to key state-machine functions so call
  chains appear in log output.
- **Don't** log secrets, tokens, or API keys.

## Architecture

See [ARCHITECTURE.md](ARCHITECTURE.md) for design documentation.

### Adding a New Agent

DevFlow supports four agents today (Claude Code, Codex, OpenCode, Pi) through the
modular `AgentDriver` contract; agent-specific code lives only under
`crates/devflow-core/src/agents/`. Adding a backend today is
a short checklist — keep these in sync or tests/builds fail:

1. Add a driver file in `crates/devflow-core/src/agents/` implementing the `AgentDriver` trait
2. Add a variant to the `AgentKind` enum in `state.rs`
3. Update the `FromStr` parser, `Display`, and `AgentParseError` text in `state.rs`
4. Add a match arm in `agents::driver_for()`
5. Add the `pub mod` / `pub use` exports in `agents/mod.rs`
6. Extend tests (driver name, parser aliases, prompt-sharing)
7. Update docs (README, this file, ARCHITECTURE.md, DEPENDENCIES.md)

See [ARCHITECTURE.md](ARCHITECTURE.md#extension-points--adding-an-agent) for the
authoritative version of this checklist.

## Questions?

Open an issue or start a discussion.
