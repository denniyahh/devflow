---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# Codebase Structure

**Analysis Date:** 2026-11-23

## Directory Layout

```
devflow/
├── Cargo.toml, Cargo.lock      # workspace 4.0.0-alpha.2, edition 2024
├── crates/
│   ├── devflow-core/           # published lib: domain + mechanics
│   │   ├── src/                # modules listed in lib.rs; agents/ subdir
│   │   └── tests/              # 4 integration tests
│   └── devflow-cli/            # binary `devflow` (package name `devflow`)
│       ├── src/                # main, commands, pipeline_*, preflight, service...
│       ├── tests/              # e2e + repo-policy guard tests, common/, fixtures/
│       └── build.rs            # embeds commit + dirty flag
├── tools/release-preflight/    # release check crate
├── scripts/                    # check.sh, phase-worktree.sh, cut-pr-branch.sh, hooks/, lib/
├── docs/                       # mkdocs: architecture/, guides/, diagrams/
├── site/                       # built/served docs assets
├── .github/workflows/          # ci.yml, devcontainer.yml, scheduled-deps.yml
├── .devcontainer/              # pinned image definition
├── .planning/                  # GSD artifacts (phases, codebase, ROADMAP, STATE)
├── .worktrees/                 # phase worktrees (git-ignored, runtime)
├── .devflow/                   # per-run runtime state (git-ignored, runtime)
├── devflow.toml                # project knobs
├── doc-check-allowlist.toml, deny.toml, clippy.toml, rust-toolchain.toml
└── README.md, ARCHITECTURE.md, OPERATIONS.md, CONTRIBUTING.md, CHANGELOG.md, AGENTS.md (CLAUDE.md symlink)
```

## Directory Purposes

**`crates/devflow-core/src/`:** one file per concern, all `pub mod` in `lib.rs` (`test_support` behind `test-support` feature, `doc_check` test-only). Large files carry inline `#[cfg(test)]` modules.
**`crates/devflow-core/src/agents/`:** `mod.rs` (trait, `driver_for`, conformance), one driver per agent.
**`crates/devflow-cli/src/`:** `main.rs` (clap), `commands.rs` (all handlers, flat by design), `pipeline_launch.rs`, `pipeline_outcomes.rs`, `pipeline_gate.rs`, `preflight.rs`, `staleness.rs`, `service.rs`, `ask_server.rs`, `phase_worktree.rs`, `config_parse.rs`, `test_support.rs` (cfg(test)).
**`crates/devflow-cli/tests/`:** `*_e2e.rs` drive the built binary; guards such as `ci_parity_guards.rs`, `removed_surface_scan.rs`, `help_snapshot.rs`, `architecture_wording.rs`; shared helpers in `tests/common/mod.rs`, `tests/common/ask_client.rs`; data in `tests/fixtures/`.
**`scripts/hooks/`:** git hooks (`pre-commit`, `pre-push`, `commit-msg`, `post-commit`, `pre-commit.d/10-no-backlog.sh`).
**`docs/`:** `architecture/{overview,state-machine,agent-model}.md`, `guides/*.md`, `diagrams/{system,module-map,agent-lifecycle}.md`.
**`.devflow/`:** runtime only: `state-NN.json`, `gates/`, `events.jsonl`, `.runner-NN` locks, stage capture files.

## Key File Locations

**Entry Points:** `crates/devflow-cli/src/main.rs`, `tools/release-preflight/src/main.rs`
**Configuration:** `devflow.toml`, `crates/devflow-core/src/config.rs`, `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`
**Core Logic:** `crates/devflow-core/src/{stage,state,workflow,monitor,agent_result,gates,stop}.rs`; `crates/devflow-cli/src/pipeline_*.rs`
**Testing:** inline `#[cfg(test)]` modules; `crates/devflow-cli/tests/`; `crates/devflow-core/tests/`; `scripts/check.sh`

## Naming Conventions

**Files:** snake_case `.rs`; e2e tests `<topic>_e2e.rs`; pipeline modules prefixed `pipeline_`.
**Directories:** lowercase, kebab-case for tools (`release-preflight`).
**Types/functions:** CamelCase types, snake_case fns; CLI internals `pub(crate)`; hidden subcommands prefixed `__`.
**Branches:** `feature/phase-NN` for phase worktrees at `.worktrees/phase-NN`.

## Where to Add New Code

**New CLI subcommand:** variant in `Command` (`crates/devflow-cli/src/main.rs`), handler in `crates/devflow-cli/src/commands.rs`, e2e test in `crates/devflow-cli/tests/`, and name it in README/ARCHITECTURE/OPERATIONS.md or `doc-check-allowlist.toml`.
**New agent:** `crates/devflow-core/src/agents/<name>.rs`, add `AgentKind` variant in `state.rs`, wire in `driver_for` (`agents/mod.rs`); see `docs/guides/adding-agent.md`.
**New gate kind:** `GateKind` in `crates/devflow-core/src/gates.rs`; resolve it in `crates/devflow-cli/src/pipeline_gate.rs`.
**New outcome:** `AgentStatus` in `agent_result.rs` plus an arm in `outcome_policy.rs`.
**Core mechanics (no CLI types):** a module in `crates/devflow-core/src/`, declared in `lib.rs`; `pub` additions are semver-additive.
**Utilities/test fixtures:** `crates/devflow-core/src/test_support.rs`, `crates/devflow-cli/src/test_support.rs`.

## Special Directories

**`target/`:** build output; generated, not committed.
**`.worktrees/`, `.devflow/`:** runtime; not committed.
**`graphify-out/`:** local knowledge graph; ignored, never committed.
**`.planning/`:** GSD-owned artifacts; `.planning/codebase/` is mapper-owned.

---

*Structure analysis: 2026-11-23*
