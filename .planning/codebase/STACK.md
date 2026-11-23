---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# Technology Stack

**Analysis Date:** 2026-11-23

## Languages

**Primary:**
- Rust, edition 2024, toolchain pinned to exactly 1.97.1 (components clippy, rustfmt, rust-analyzer) in `rust-toolchain.toml` - all crates.

**Secondary:**
- Bash - repo tooling in `scripts/*.sh`, `scripts/hooks/` (git hooks), `scripts/lib/`.
- TOML - config (`devflow.toml`, `deny.toml`, `doc-check-allowlist.toml`); YAML - `.github/workflows/*.yml`; Markdown - `docs/` (mkdocs, `docs/mkdocs.yml`).

## Runtime

**Environment:**
- Native Rust binary `devflow`; no async runtime (threads, `std::process`, `libc` signals). Linux with a systemd user manager is required to launch a phase runner (`crates/devflow-cli/src/service.rs`: `systemd-run`, `systemctl`, `loginctl`, `NOTIFY_SOCKET` readiness).

**Package Manager:**
- Cargo (resolver 2). Lockfile: `Cargo.lock` present.

## Workspace (version 4.0.0-alpha.2, `MIT OR Apache-2.0`)

- `crates/devflow-core` (lib, published on crates.io; `test-support` feature exposes `test_support`): state, stages, gates, agents, monitor, worktree, git, config.
- `crates/devflow-cli` (package `devflow`, bin `devflow`, binary-only): clap CLI, runner, ask MCP server, service wrapper. `build.rs` embeds commit and dirty flag (`DEVFLOW_BUILD_COMMIT`, `DEVFLOW_BUILD_DIRTY`).
- `tools/release-preflight` (`publish = false`): read-only release preflight/verify used by `scripts/cut-release.sh`.

## Frameworks

**Core:**
- clap 4 (derive) - CLI (`crates/devflow-cli/src/main.rs`, `enum Command`).
- tracing 0.1 + tracing-subscriber 0.3 (`json`, `env-filter`) - logging; format via `DEVFLOW_LOG_FORMAT`, filter via `RUST_LOG`.

**Testing:**
- Built-in `cargo test` / cargo-nextest; insta 1 (prompt snapshot drift guard, `crates/devflow-core/src/snapshots`, `crates/devflow-cli/tests/snapshots`); proptest 1.12 (cli dev-dep); tempfile 3.

**Build/Dev:**
- `scripts/check.sh` (all|fmt|clippy|test|build|deps|service) is the single definition of green; `scripts/check-in-container.sh` runs it in the pinned image.
- Workspace clippy lints: `dbg_macro`, `todo`, `unimplemented` = warn; CI runs `-D warnings`.

## Key Dependencies

**Critical:**
- serde 1 + serde_json 1 with `preserve_order` (load-bearing: `devflow_core::gsd_config` round-trips `.planning/config.json` without reordering keys).
- toml 1 - `devflow.toml` parsing. thiserror 2 - error types. libc 0.2 - `getuid`, process-group signals.

**Infrastructure (dev tools, pinned):**
- cargo-deny 0.20.2, cargo-machete 0.9.2 (`scripts/install-dep-tools.sh`); `deny.toml` allows MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, Unicode-3.0; `multiple-versions = "warn"`.

## Configuration

**Environment (read in code):**
- `DEVFLOW_BASE_BRANCH`, `DEVFLOW_CACHE_DIR` (falls back to `XDG_CACHE_HOME`), `DEVFLOW_GATE_TIMEOUT_SECS`, `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS`, `DEVFLOW_GATE_NOTIFY_CMD`, `DEVFLOW_CLAUDE_IDLE_TIMEOUT_SECS`, `DEVFLOW_ANTIGRAVITY_IDLE_TIMEOUT_SECS`, `DEVFLOW_CAPTURE_RETENTION`, `DEVFLOW_EXTERNAL_VERIFY_ENABLED`, `DEVFLOW_TRUST_EXTERNAL_VERIFY`, `DEVFLOW_LOG_FORMAT`, `RUST_LOG`. Test-only: `DEVFLOW_TEST_*`, `DEVFLOW_CHILD_TEST`. Every literal `DEVFLOW_*` read must be documented or allowlisted (`doc-check-allowlist.toml`, `crates/devflow-core/src/doc_check.rs`).
- Per-project `devflow.toml` (`crates/devflow-core/src/config.rs`: `base_branch`, `fallback_agent`, capture retention, external verify). Env overrides TOML.
- Run state: `.devflow/state-NN.json`, runner lock `.devflow/.runner-NN`, per-launch `.devflow/ask-NN.mcp.json`.
- GSD config `.planning/config.json` is read and one key set via `crates/devflow-core/src/gsd_config.rs`; `.env` files are never read.

**Build:**
- `Cargo.toml` (workspace), `rust-toolchain.toml`, `deny.toml`, `crates/devflow-cli/build.rs`.

## Platform Requirements

**Development:**
- Pinned devcontainer image `mcr.microsoft.com/devcontainers/rust:2.0.13-1-bookworm` (`.devcontainer/devcontainer.json`), repeated in `.github/workflows/ci.yml` and `scheduled-deps.yml`; `crates/devflow-cli/tests/ci_parity_guards.rs` requires them to match. Git flow: `main`, `develop`, `feature/phase-N`; worktrees under `.worktrees/phase-N` via `scripts/phase-worktree.sh`.

**Production:**
- Distributed via `cargo install` / crates.io (`devflow-core` published; semver-checked) and `scripts/install.sh`; docs deployed with `scripts/deploy-docs.sh` (mkdocs).

---

*Stack analysis: 2026-11-23*
