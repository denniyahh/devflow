---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# External Integrations

**Analysis Date:** 2026-11-23

## APIs & External Services

DevFlow has no HTTP client, SDK or network dependency in `Cargo.toml`; every integration is a spawned local process.

**AI agent CLIs (drivers in `crates/devflow-core/src/agents/`):**
- Claude Code - `claude.rs`; launched with `--output-format`, `--input-format`, `--verbose`, `--dangerously-skip-permissions`, plus `--mcp-config`.
- Codex (`codex.rs`), Antigravity `agy` (`antigravity.rs`), OpenCode (`opencode.rs`), Pi (`pi.rs`), Hermes (`hermes.rs`); registry/selection in `agents/mod.rs`, `crates/devflow-core/src/agent.rs` (`AgentKind`). Adding one: `docs/guides/adding-agent.md`.
  - Auth: each CLI's own credentials (not handled by DevFlow); health checks via `doctor`.
  - Completion contract: the agent prints `DEVFLOW_RESULT: {"status": "success"}` (`crates/devflow-core/src/prompt.rs`, parsed in `agent_result.rs`).
- Rate-limit failover to `--fallback_agent` happens only at Code (`devflow.toml` key `fallback_agent` or `--fallback-agent`).

**GSD (get-shit-done) workflow:**
- Stages run GSD slash commands (`Stage::gsd_command`, `crates/devflow-core/src/stage.rs`); GSD artifacts under `.planning/` are read by `crates/devflow-core/src/gsd_reader.rs` and config by `gsd_config.rs`.

**MCP server (outbound to agent):**
- `devflow __ask` (`crates/devflow-cli/src/ask_server.rs`): stdio newline-delimited JSON-RPC MCP server exposing one tool, `devflow_ask`; registered for Claude through a per-launch `.devflow/ask-NN.mcp.json`. Questions become gates of kind `question` (`crates/devflow-core/src/question.rs`, `gates.rs`).

**Git / GitHub:**
- `git` subprocess (`crates/devflow-core/src/git.rs`, `worktree.rs`); `gh` CLI used by release/PR scripts (`scripts/cut-pr-branch.sh`, `scripts/cut-release.sh`, `scripts/sync-main-to-develop.sh`).

**systemd:**
- `systemd-run`, `systemctl`, `loginctl` for the per-phase user unit running `devflow __runner` (`crates/devflow-cli/src/service.rs`); `sd_notify` via `NOTIFY_SOCKET`.

## Data Storage

**Databases:** None.

**File Storage:** Local filesystem only: `.devflow/` (state, locks, events, captures; gitignored, see `crates/devflow-core/tests/devflow_dir_gitignore.rs`), `.planning/`, user cache dir (`DEVFLOW_CACHE_DIR` or XDG cache) for the registry (`crates/devflow-core/src/registry.rs`) and history (`history.rs`).

**Caching:** None.

## Authentication & Identity

**Auth Provider:** None in DevFlow. Operator signing/identity is enforced by git hooks (`scripts/hooks/pre-push`, test `pre_push_signing_policy.rs`).

## Monitoring & Observability

**Error Tracking:** None.

**Logs:** `tracing` to stderr, text or JSON (`DEVFLOW_LOG_FORMAT`, `RUST_LOG`); run events in `crates/devflow-core/src/events.rs`; `devflow logs`/`status` read them.

## CI/CD & Deployment

**Hosting:** crates.io (`devflow-core`), GitHub (`denniyahh/devflow`), docs via mkdocs (`docs/mkdocs.yml`).

**CI Pipeline:** GitHub Actions (`.github/workflows/`):
- `ci.yml` - jobs Test, Clippy, Format, Sequential 2-CPU check, Dependency checks (all in the pinned rust devcontainer image), Service tests (hosted runner with systemd user manager).
- `devcontainer.yml` - builds the devcontainer via `devcontainers/ci@v0.3` and runs CI-parity checks.
- `scheduled-deps.yml` - weekly cron (`17 6 * * 1`) cargo-deny/machete.
- Actions use `actions/checkout@v7`; Dependabot (`.github/dependabot.yml`) updates GitHub Actions only, weekly, target `develop`.
- Local gates: `scripts/hooks/` (pre-commit, commit-msg, pre-push container gate, post-commit), `scripts/check.sh`.

## Environment Configuration

**Required env vars:** none mandatory; optional ones listed in `STACK.md`. Gate notification: `DEVFLOW_GATE_NOTIFY_CMD` (operator-supplied shell command run when a gate opens; silent no-op if unset, `crates/devflow-core/src/gates.rs`).

**Secrets location:** Not handled by DevFlow; agent CLIs hold their own credentials. `.env` files are not read.

## Webhooks & Callbacks

**Incoming:** None (the ask server is stdio, not network).

**Outgoing:** None over the network; only the `DEVFLOW_GATE_NOTIFY_CMD` local command hook.

---

*Integration audit: 2026-11-23*
