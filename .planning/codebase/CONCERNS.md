---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# Codebase Concerns

**Analysis Date:** 2026-11-23

Scope: workspace `4.0.0-alpha.2` (`Cargo.toml`), two crates, ~138k Rust lines. Findings come from size, grep and structural scans at HEAD; none were confirmed by running the code.

## Tech Debt

**Oversized modules (inline tests included):**
- Issue: A few files hold most of the logic and are very long.
- Files: `crates/devflow-cli/src/commands.rs` (16.4k lines), `crates/devflow-cli/src/pipeline_outcomes.rs` (11.2k), `crates/devflow-cli/src/pipeline_launch.rs` (11.1k), `crates/devflow-core/src/agent_result.rs` (9.5k), `crates/devflow-core/src/gates.rs` (7.1k), `crates/devflow-core/src/monitor.rs` (5.6k)
- Impact: Slow review, high merge-conflict rate, hard navigation. Much of each file is `#[cfg(test)]` code (the unwrap/expect count in `commands.rs` is ~611, mostly in tests).
- Fix approach: Split by concern into submodules (e.g. `commands/` per verb, tests into sibling `tests.rs`). The `devflow` CLI is binary-only (no `lib.rs`), so nothing outside the crate can call it; splitting is safe for the public API.

**Residual "supervisor" / "monitor" naming after the v4 pare-down:**
- Issue: `crates/devflow-core/src/monitor.rs` still exists (5.6k lines) and "supervisor" appears in 16 source files, while the integration test `crates/devflow-cli/tests/supervisor_e2e.rs` actually drives the runner unit (its header says "on the runner unit since 52.2-06"). The removed surface is guarded by `crates/devflow-cli/tests/removed_surface_scan.rs`.
- Impact: Names mislead a planner about what is live. Whether each `monitor.rs` item is still reachable was not checked.
- Fix approach: Rename the test file and prune dead code in `monitor.rs` with a reachability check (`cargo clippy` dead-code plus `graphify explain`).

**Deprecated public fn kept in a published crate:**
- Issue: `looks_like_devflow_process` is `#[deprecated]` at `crates/devflow-core/src/agent.rs:507` (unsound alone, 999.47) and retained only for semver and regression coverage (`allow(deprecated)` at `agent.rs:1091`, `agent.rs:1127`).
- Impact: A caller can still use it to authorise a signal; the doc says never to. Removal is a semver break because `devflow-core` is on crates.io.
- Fix approach: Remove in the next major bump; `scripts/semver-planned-removals.sh` tracks planned removals.

**Environment-mutating test locks:**
- Issue: Several test modules guard process-global env with a `Mutex`: `crates/devflow-cli/src/test_support.rs:126` (`ENV_MUTEX`), `crates/devflow-core/src/config.rs:542`, `crates/devflow-core/src/gates.rs:2642`.
- Impact: Contradicts the repo rule "no process-global env mutation in tests"; serialises tests and can poison on panic.
- Fix approach: Set env on the spawned subprocess (as the e2e tests do via `common::hermetic_devflow`).

## Known Bugs

Not determined from static scan. Open defects live only in GitHub Issues (`denniyahh/devflow`); CI/pre-push failures are logged in `.planning/user/CI-FAILURES.md`. Query those rather than this file.

## Security Considerations

**Process signalling by PID:**
- Risk: Signalling a recycled or forked PID kills an unrelated process.
- Files: `crates/devflow-core/src/stop.rs`, `crates/devflow-core/src/agent.rs`, `crates/devflow-core/src/liveness.rs`, `crates/devflow-core/src/workflow.rs` (`libc` calls).
- Current mitigation: `is_same_process` with a recorded start time; `liveness.rs` holds. Guard tests in `crates/devflow-cli/tests/stop_e2e.rs`.
- Recommendations: Keep every new signal path behind `is_same_process`; never use the deprecated cmdline check.

**Agent subprocess execution:**
- Risk: Agents (claude, codex, opencode, pi, hermes, antigravity under `crates/devflow-core/src/agents/`) run with the operator's privileges and are launched through `systemd-run --user` (`crates/devflow-cli/src/service.rs`).
- Current mitigation: Mode/gate system (`crates/devflow-core/src/gates.rs`, `mode.rs`); registry directories are mode `0o700` (`crates/devflow-core/src/registry.rs:216`).
- Recommendations: Treat agent output and answer-slot files as untrusted; the ask server validates binding (`check_run_binding` in `crates/devflow-cli/src/ask_server.rs:837`).

**Secrets:**
- Current mitigation: Pre-commit secret scan (`crates/devflow-cli/tests/pre_commit_secret_scan.rs`), `deny.toml` for dependencies, `SECURITY.md`. No network listener was found: the MCP ask server is stdio only.

## Performance Bottlenecks

**Polling and sleeps:**
- Problem: ~91 `thread::sleep` / `tokio::time::sleep` sites in `crates/*/src` (gate waiters, liveness, `monitor.rs`, `gates.rs`).
- Cause: File-based gate slots and lock files are polled instead of event-driven.
- Improvement path: Not urgent; measure before changing. Unreadable-slot warnings are already rate-limited (`gates.rs:437`).

**Container-gated pushes:**
- Problem: The pre-push hook runs the pinned CI image (`scripts/check-in-container.sh`); cold runs take minutes and exceed default timeouts.
- Improvement path: Background the push and write output to a file.

## Fragile Areas

**Gate state machine and answer slots:**
- Files: `crates/devflow-core/src/gates.rs`, `crates/devflow-core/src/question.rs`, `crates/devflow-cli/src/ask_server.rs`, `crates/devflow-cli/src/pipeline_gate.rs`
- Why fragile: Multi-threaded waiter/worker with condvars, lock liveness, and "never close a gate that replaced yours" invariants; many error paths.
- Safe modification: Change with the e2e suites `gate_wedge_e2e.rs`, `gate_sweep_e2e.rs`, `ask_e2e.rs`, `ask_checkpoint_e2e.rs`. This is irreversible-class work: review rounds, not just tests.

**Agent result parsing:**
- Files: `crates/devflow-core/src/agent_result.rs`, `crates/devflow-core/src/agents/opencode.rs` (1.6k lines), `crates/devflow-core/src/agents/codex.rs`
- Why fragile: Parses third-party CLI output formats that drift (see `crates/devflow-cli/tests/live_payload_fixture.rs`, `fixtures/`).
- Safe modification: Add a captured payload fixture first.

**Hermetic test environment:**
- Files: `crates/devflow-cli/tests/common/mod.rs`, `hermetic_spawn_sites.rs`, `git_env_hermeticity.rs`, `test_home_isolation.rs`
- Why fragile: Fake `systemd-run` shell shim; any new spawn site that skips `hermetic_devflow` can touch the real `~/.cache/devflow`. Guard tests exist for this.

**Docs coupling:**
- Files: `crates/devflow-core/src/doc_check.rs`, `doc-check-allowlist.toml`
- Why fragile: Every `DEVFLOW_*` env read and every `Command` variant must be documented or allowlisted in the same change, or `scripts/check.sh all` fails.

## Scaling Limits

Single-operator, single-host design: one runner unit per phase, state under `.devflow/` and `~/.cache/devflow`. No multi-host support; Linux-only (`/proc`, systemd user units).

## Dependencies at Risk

**Platform dependency on systemd user manager:**
- Risk: `crates/devflow-cli/src/service.rs` needs a minimum systemd version and a user manager; hosts without it cannot launch runs.
- Impact: Not usable on macOS or non-systemd Linux.

**Published-crate semver surface:**
- `devflow-core` is public on crates.io; any `pub` change needs `cargo semver-checks` against `origin/develop` (see `CLAUDE.md`).

## Missing Critical Features

Not applicable beyond the roadmap (`.planning/ROADMAP.md`); `devflow ship` is planned to be replaced by wsx.

## Test Coverage Gaps

**Unsafe/libc test helpers:** `unsafe` appears only in tests (`crates/devflow-core/src/workflow.rs`, `crates/devflow-cli/tests/service_e2e.rs`, `runner_e2e.rs`); no production `unsafe` was found by `rg 'unsafe '`. Priority: Low.

**Ignored tests:** 24 `#[ignore]` sites in `crates`; whether each runs in CI was not checked. Priority: Medium.

**Real-agent paths:** Agent CLIs are faked in e2e; real-binary behaviour is only exercised by manual dogfooding (`scripts/scratch-dogfood-repo.sh`). Priority: Medium.

---

*Concerns audit: 2026-11-23*
