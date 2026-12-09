# DevFlow

**An opinionated take on AI-driven development — not a universal agent platform, just the workflow that actually holds up under real, unattended use.**

[![CI](https://github.com/denniyahh/devflow/actions/workflows/ci.yml/badge.svg)](https://github.com/denniyahh/devflow/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org)

DevFlow bakes in the specific methods and guardrails one developer converged on after running coding agents against real work: worktree isolation, gated human checkpoints, never-silent failure handling, and durable state that survives a crash or a `kill -9`. It isn't trying to be a lowest-common-denominator platform for every agent and every workflow — it's the system that solved the pain points that kept recurring with looser, more "flexible" tooling.

## The Problem

You use AI coding agents (Claude Code, Codex, OpenCode) to build features. But every phase requires the same tedious mechanical work:

1. Create a feature branch
2. Launch the agent with the right command
3. Wait for it to finish
4. Run tests and lints
5. Update docs
6. Bump the version
7. Create a release branch and PR
8. Merge to main/develop
9. Clean up merged branches

DevFlow handles all of this. You say `devflow start --phase 3 --agent claude --mode auto` and walk away.

> **Where the automation stops.** Steps 1–6 and 9 are automated end to end. The
> release cut itself — opening the `develop` → `main` PR, tagging, and publishing
> — is deliberately still manual; `scripts/cut-release.sh check` runs the preflight
> but does not execute the release.
>
> **If you squash-merge `develop` → `main`,** be aware that the squash commit has
> no parent link back to `develop`, so `develop` never learns `main` moved and your
> *next* release will conflict against a stale merge-base. `scripts/cut-release.sh check`
> detects this (`origin/main is NOT an ancestor of HEAD`), but DevFlow does not yet
> ship the repair. Until it does, merge `main` back into `develop` after each
> release with a real merge commit:
>
> ```bash
> git checkout develop
> git merge -X ours origin/main      # -X ours: develop's content wins; history-link only
> # verify this changed nothing:
> git diff --stat origin/main..HEAD  # inspect before pushing
> ```
>
> Confirm it worked with `git merge-base --is-ancestor origin/main origin/develop`.
> A real merge is required — squashing this step collapses the two parents and
> discards the link, which is the whole point.

## Quick Start

```bash
# Install
curl -fsSL https://raw.githubusercontent.com/denniyahh/devflow/main/scripts/install.sh | bash

# Or build from source
cargo install devflow

# Start working on Phase 3 with Claude Code in auto mode — no init step required
cd your-project
devflow start --phase 3 --agent claude --mode auto

# Check status and watch the agent, from any shell
devflow status
devflow logs --phase 3 -f

# Answer a gate, or stop the run
devflow gate approve 3 --note "lgtm"
devflow stop --phase 3
```

Each run is a systemd user unit named from the project and the phase: `start` and `resume` launch it, then wait up to 8 s for the run's next stop (the bound covers that wait, not the launch) and exit 0, 1 or 75 like `devflow wait`, printing that one line; the run keeps going after the shell exits. With lingering off (`loginctl enable-linger` turns it on) the run ends at logout, and on a host without a systemd user manager `start` refuses to launch. See [OPERATIONS.md](OPERATIONS.md#run-shape).

## Pipeline

```
Plan → Code → Validate
```

The 3-stage pipeline is driven by GSD-native execution. State is persisted per-phase to `.devflow/state-NN.json` and survives restarts. A passing Validate ends the run and keeps the worktree and branch; DevFlow does not merge, tag or open a pull request. `--mode auto` runs unattended (gating only on repeated Validate failure or an unexpected stage crash); `--mode supervise` also gates at Validate for human review.

## Architecture

```
crates/
├── devflow-core/     ← Library: state machine, config, git, versioning, agent adapters
└── devflow-cli/      ← Binary: thin CLI wrapper around core
```

**Key design decisions:**

- **Opinionated, not universal** — Claude Code, Codex, OpenCode, and Pi are supported today through the modular `AgentDriver` contract, but DevFlow is built around specific workflow decisions, not a lowest-common-denominator abstraction over every agent. Adding a supported agent follows a small checklist — see [ARCHITECTURE.md](ARCHITECTURE.md#extension-points--adding-an-agent).
- **Worktree isolation by default** — agents run in isolated git worktrees (`.worktrees/phase-NN/`) unless `--no-worktree` is passed, preventing cross-phase contamination.
- **One user unit per run** — a runner under the systemd user manager runs the stages, waits at gates and auto-advances the state machine; `devflow stop` stops the unit. No cron, no polling, no tmux.
- **Four-layer evaluation** — operator-declared external post-conditions can fail a stage before agent-controlled signals; ordinary work then uses `DEVFLOW_RESULT`, exit code + commit count, and the final commit heuristic.
- **Per-stage prompts** — a `StageIntent` carries each stage's data (phase, fix kind) with no agent-specific syntax; each driver's `render_prompt` turns it into its own instruction (Claude/OpenCode render the legacy slash-command text; Codex/Pi render a workflow-file reference).

## Agent Protocol

Agents communicate completion through the `DEVFLOW_RESULT` marker in stdout:

```
DEVFLOW_RESULT: {"status": "success", "commits": 3, "summary": "added tests"}
```

The Validate stage additionally requires a `verdict` field (`"pass"` or `"gaps"`) — a bare `status: success` is not enough to finish the run; only `verdict: "pass"` is.

DevFlow evaluates agent output in four layers:

| Layer | Method | Authority |
|---|---|---|
| 0. External verification | Run PLAN-frontmatter `external_verify` commands only when they exactly match the operator-approved JSON command array | Authoritative failure |
| 1. Marker | Parse `DEVFLOW_RESULT` JSON from stdout | Authoritative for ordinary plans |
| 2. Exit code + commits | Exit 0 **and** commits on the feature branch = success; otherwise failed | Fallback |
| 3. Commit heuristic | Exit code unknown: commits exist = probable success (with warning) | Last resort |

In Claude's stream, DevFlow checks the final turn's latest top-level `rate_limit_event` for `rate_limit_info.status` set to `rejected` and its final top-level result for subtype `error_rate_limit`. For a single Claude JSON document, it checks for subtype `error_rate_limit` or a numeric 429 in `api_error_status`, `status`, or `status_code`. If the Code stage was rate-limited and an unused fallback agent is configured (`--fallback-agent`, or `fallback_agent` in `devflow.toml`), that agent takes over the run and relaunches Code in the same worktree on the same branch; a fallback that fails to relaunch stops at a gate, or aborts the run when it is at the infra-failure ceiling. Otherwise (a rate limit at any other stage, no fallback, a fallback refused before the handoff, or a spent fallback) the run waits at the stage's gate, which names `devflow resume --phase N` and the reset time when the denial carried one. See [OPERATIONS.md](OPERATIONS.md#rate-limit-failover).

## Commands

### Core Workflow

| Command | Description |
|---|---|
| `devflow start --phase N --agent X [--mode auto\|supervise] [--no-worktree]` | Begin a phase: branch/worktree → launch the run as a user unit → wait up to 8 s for its next stop (the bound covers the wait, not the launch) and exit 0, 1 or 75 like `devflow wait`, printing that one line |
| `devflow status` | Show current stage, phase, agent, PID, age |
| `devflow gate list` | List gates awaiting a response |
| `devflow gate approve\|reject <phase> [--stage STAGE] [--note "..."] [--gate-id ID]` | Answer a human gate — the pause points where the workflow waits for approval |
| `devflow logs [--phase N] [--follow] [--stderr]` | Print or follow (`-f`) an agent's captured output for a phase; a `devflow_ask` call waiting for an answer prints one waiting line and one closing line on stderr instead of a heartbeat every 30 s |
| `devflow wait --phase N [--for <seconds>] [PROJECT]` | Wait up to 8 s, or `--for` 1-600 s (0 or more than 600 is refused), for the run's next stop point and print it in one line: exit 0 at a stop that expects an answer or a resume, 1 at a failure, 75 while it is still running (call it again); it only reads, so an agent can loop on it. The wait inside `start`, `resume` and the gate answers stays 8 s |
| `devflow resume --phase N` | Continue a stopped or paused run from its saved stage, as a new unit |
| `devflow stop --phase N [PROJECT]` | Stop the phase's run by stopping its user unit; `resume` continues it |
| `devflow history [N]` | Correlate a phase's events with retained capture and review evidence |
| `devflow cleanup` | Remove phase worktrees and their feature branches |

### Setup & Recovery

| Command | Description |
|---|---|
| `devflow discard --phase N` | Remove a phase's worktree, run state, branch, and the gate files and hold temps a killed run left, after listing them; refuses a live run |
| `devflow doctor` | Check that required tools and agents are installed |

## Configuration

DevFlow stores runtime state per-phase in `.devflow/state-NN.json` (git-ignored). No init step is required. Workflow choices remain CLI flags; an optional minimal `devflow.toml` configures reliability knobs only.

```toml
capture_retention = 5
external_verify_enabled = true
```

PLAN-declared verification shell is agent-writable and requires explicit
operator authorization bound to the reviewed bytes, for example
`DEVFLOW_TRUST_EXTERNAL_VERIFY='["test -f shipped.txt"]'`. Changed commands
fail closed without execution.

Key flags:

| Flag | Description |
|---|---|
| `--phase N` | Phase number to execute |
| `--agent claude\|codex\|opencode\|pi` | Agent to launch |
| `--mode auto\|supervise` | `auto` runs unattended and finishes on a passing Validate; `supervise` also gates at Validate for human review |
| `--no-worktree` | Run directly in the primary checkout instead of an isolated worktree (worktree is the default) |

Gate responses and unattended-run notifications are file-based: a fired gate writes `.devflow/gates/NN-{stage}.json`, which names the gate's `gate_id`, and (if `DEVFLOW_GATE_NOTIFY_CMD` is set) runs that command with `DEVFLOW_GATE_PHASE`/`DEVFLOW_GATE_STAGE`/`DEVFLOW_GATE_CONTEXT` in its environment. `devflow gate approve|reject` fill the answer in for you (`--gate-id <ID>` binds it to the gate `gate list` or `gate show` displayed), first moving aside an answer in that gate's own slot that does not bind to it. To answer by hand, copy `gate_id` from the gate file and publish `.devflow/gates/NN-{stage}.{gate_id}.response.json` with `{"gate_id": "...", "approved": true, "note": "..."}` (`approved` is `true` or `false`, `note` is optional), writing it under another name and renaming it into place, because a partly written file is set aside. An answer with a missing or other id is never consumed or deleted: it is set aside as `NN-{stage}.{gate_id|noid}.{secs}.{pid}.{seq}.quarantined.json`, listed by `devflow status` and `devflow doctor`, and stays until you remove it by hand.

The poll timeout defaults to 3 days and is configurable via `DEVFLOW_GATE_TIMEOUT_SECS`; it bounds how long a run waits at the gate, not how long you have to answer, and the run holds no lock while it waits. The gate file never expires, but past the timeout the run has ended at that gate: `devflow resume` reruns the stage and asks again, setting any unused answer aside and reporting it. See [OPERATIONS.md](OPERATIONS.md#answering-gates).

`DEVFLOW_CAPTURE_RETENTION` and `DEVFLOW_EXTERNAL_VERIFY_ENABLED` override the
corresponding TOML values.

## Supported Agents

| Agent | CLI | Flag |
|---|---|---|
| Claude Code | `claude` | `--agent claude` |
| OpenAI Codex | `codex` | `--agent codex` |
| OpenCode | `opencode` | `--agent opencode` |

Agents must be installed separately. Run `devflow doctor` to verify availability.

## Requirements

- **Rust** stable, edition 2024 (build from source) — see `rust-toolchain.toml`
- **git** 2.30+
- **gh CLI** 2.0+ (`devflow doctor` checks for it; no DevFlow command runs it since the Ship stage was removed)
- **A POSIX shell** (sh/bash)
- **A systemd user manager** (`systemctl --user`), systemd 254 or later, to launch runs; lingering keeps a run alive past logout

Agents (Claude Code, Codex, OpenCode) must be installed separately. See [DEPENDENCIES.md](DEPENDENCIES.md) for the full matrix.

## Installation

```bash
# Option 1: One-command install (recommended)
curl -fsSL https://raw.githubusercontent.com/denniyahh/devflow/main/scripts/install.sh | bash

# Option 2: Cargo install
cargo install devflow

# Option 3: Build from source
git clone https://github.com/denniyahh/devflow.git
cd devflow
cargo build --release
cp target/release/devflow ~/.local/bin/
```

Verify your setup:

```bash
devflow doctor
```

## Documentation

- [DEPENDENCIES.md](DEPENDENCIES.md) — full dependency matrix
- [ARCHITECTURE.md](ARCHITECTURE.md) — design documentation
- [OPERATIONS.md](OPERATIONS.md) — operator reference (gate protocol, env vars, `.devflow/` file inventory)
- [CONTRIBUTING.md](CONTRIBUTING.md) — how to contribute
- [CHANGELOG.md](CHANGELOG.md) — version history

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). PRs welcome.

## License

MIT OR Apache-2.0 — see [LICENSE](LICENSE).
