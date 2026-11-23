---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# Coding Conventions

**Analysis Date:** 2026-11-23

## Naming Patterns

**Files:**
- snake_case Rust modules, one concept per file: `crates/devflow-core/src/gates.rs`, `phase_id.rs`, `agent_result.rs`.
- Agent drivers live one per file under `crates/devflow-core/src/agents/` (`claude.rs`, `codex.rs`, `pi.rs`, `hermes.rs`, `opencode.rs`, `antigravity.rs`), wired in `agents/mod.rs`.
- CLI modules are split by cluster: `crates/devflow-cli/src/commands.rs`, `pipeline_launch.rs`, `pipeline_gate.rs`, `pipeline_outcomes.rs`, `preflight.rs`.
- Integration tests are named for the behaviour or surface: `start_refusals_e2e.rs`, `gate_wedge_e2e.rs`, `help_snapshot.rs`.

**Functions / variables:** snake_case; constants SCREAMING_SNAKE with a doc comment (`EXEC_VISIBILITY_WAIT` in `crates/devflow-core/src/test_support.rs`, `SERVICE_TOOLS` in `crates/devflow-cli/tests/common/mod.rs`). Magic numbers become named consts, including inside tests (`GATE_OPENS_WITHIN`, `POLL` in `crates/devflow-cli/src/test_support.rs`).

**Types:** PascalCase; newtypes for identifiers (`PhaseId` with `new`/`with_minor`, `FromStr` rejecting non-phase input, `crates/devflow-core/src/phase_id.rs`; `GateId`, `Stage`, `AgentKind`). Prefer a typed enum over strings.

## Code Style

**Formatting:**
- `cargo fmt --check` with default rustfmt (no `rustfmt.toml`). Edition 2024 (`Cargo.toml`). Toolchain pinned exactly in `rust-toolchain.toml` (1.97.1, clippy + rustfmt).

**Linting:**
- `cargo clippy --workspace --all-targets -- -D warnings` (`scripts/check.sh clippy`). Workspace lints in `Cargo.toml` `[workspace.lints.clippy]`: `dbg_macro`, `todo`, `unimplemented` = warn (so errors under `-D warnings`).
- `clippy.toml` bans `std::env::set_var` / `remove_var` via `disallowed-methods`. Scope env to the child: `Command::env`, `env_remove`, `env_clear`. A remaining test-only mutation takes `#[expect(clippy::disallowed_methods, reason = "test-only; ENV_MUTEX-guarded")]` (see `crates/devflow-core/src/config.rs`). Use `expect`, not `allow`, so stale exceptions warn.
- `#![allow(dead_code, reason = "...")]` is used only with a reason (`crates/devflow-cli/tests/common/mod.rs`).
- Dependency hygiene: `scripts/check.sh deps` (cargo-deny + cargo-machete).

## Import Organization

**Order:** (no tool-enforced groups; observed in `crates/devflow-core/src/gates.rs`)
1. `crate::` imports (`use crate::phase_id::PhaseId;`)
2. Third-party (`serde`)
3. `std::`
4. `tracing::{debug, info, warn}`

CLI code imports the library as `devflow_core::...`. No path aliases. Use named imports over globs outside `use super::*;` in test modules.

## Error Handling

- Library errors: `thiserror` enums with `#[from]` for `std::io::Error` / `serde_json::Error`; each variant documented with what was or was not published (`GateError` in `crates/devflow-core/src/gates.rs`). Functions return `Result<_, XError>`.
- No `.unwrap()` in non-test code; `.unwrap()`/`.expect("...")` are fine in tests.
- Never fail silently: a refusal or skip prints what was expected and what blocked it (stderr or `tracing`).
- Refusals are restrictive: one verb, one job, refuse other states.

## Logging

**Framework:** `tracing` 0.1 + `tracing-subscriber`; output to stderr only, stdout reserved for results. Level via `RUST_LOG` (default info); `DEVFLOW_LOG_FORMAT=json` for JSON lines (documented in `crates/devflow-core/src/lib.rs`). Use `info!`/`warn!`/`debug!` with named fields (`phase`, step). Do not use `println!` for diagnostics.

## Comments

- Heavy rationale comments are the house style: say WHY and name the hazard (see `scripts/check.sh`, `crates/devflow-core/src/test_support.rs`). Keep existing comments.
- `///` on public items; `//!` module docs state purpose and invariants (`crates/devflow-core/src/lib.rs`).
- Test names and comments describe behaviour, never review rounds or finding numbers.
- No TODO without an issue reference (`todo!` macro is linted).

## Function Design

**Size:** about 40 lines, one job. **Parameters:** typed (`PhaseId`, `Stage`, `&Path`), not strings. **Returns:** structured types from core; the CLI formats for humans/JSON.

## Module Design

**Exports:** `crates/devflow-core/src/lib.rs` declares `pub mod` for the public surface and `pub(crate)` for internals (`durable`). `devflow-core` is published on crates.io: a `pub` change is semver; prefer additive and run `cargo semver-checks` (see `CLAUDE.md`).
- Test-only helpers sit behind `#[cfg(any(test, feature = "test-support"))]`.
- No barrel files beyond `agents/mod.rs`.

## Docs Gate

Every `std::env::var("DEVFLOW_...")` literal and every `Command` variant must appear in README/ARCHITECTURE/CONTRIBUTING/OPERATIONS.md or `docs/guides/`, or in `doc-check-allowlist.toml`, in the same change (`crates/devflow-core/src/doc_check.rs`).

Commits: Conventional Commits, branches `feat/`, `fix/`, `chore/`.

---

*Convention analysis: 2026-11-23*
