---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
# Testing Patterns

**Analysis Date:** 2026-11-23

## Test Framework

**Runner:**
- Built-in `cargo test` (libtest) for the gate; `cargo-nextest` for single named tests and the host-only service suite.
- Snapshots: `insta` 1 (workspace dep). Property tests: `proptest` 1.12 (`crates/devflow-cli` dev-dep; also used in `crates/devflow-core/src/prompt.rs`).
- Fixtures: `tempfile` 3.

**Run Commands:**
```bash
cargo test -p devflow-core --lib          # core unit tests
cargo test -p devflow --bin devflow       # CLI unit tests (binary-only: --lib verifies nothing)
scripts/check.sh all                      # fmt + clippy + test
scripts/check.sh test                     # cargo test --workspace --no-fail-fast, INSTA_UPDATE=no
scripts/check.sh service                  # host-only systemd tests (nextest, --run-ignored only)
scripts/check.sh deps                     # cargo deny + machete
scripts/check-in-container.sh             # pinned-image CI parity
cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=module::path::name)'
```
A filtered `cargo test` exits 0 on no match: gate on one named test with `--no-tests=fail`, never on shell pipelines.

## Test File Organization

**Location:**
- Unit tests co-located: `#[cfg(test)] mod tests { use super::*; ... }` at the bottom of each source file (largest: `crates/devflow-cli/src/commands.rs`, `crates/devflow-core/src/agent_result.rs`, `gates.rs`).
- Integration tests under `crates/devflow-cli/tests/*.rs` (about 50 targets, mostly `*_e2e.rs`) and `crates/devflow-core/tests/` (`monitor_e2e.rs`, `agent_kind_antigravity.rs`, `decimal_phase_paths.rs`, `devflow_dir_gitignore.rs`).
- Shared helpers: `crates/devflow-cli/tests/common/mod.rs` (+ `ask_client.rs`), `crates/devflow-cli/src/test_support.rs` (declared `#[cfg(test)] mod test_support;` in `main.rs`), `crates/devflow-core/src/test_support.rs` (feature `test-support`).
- Fixtures: `crates/devflow-core/tests/fixtures/opencode`, `crates/devflow-cli/tests/fixtures`. Snapshots: `crates/devflow-core/src/snapshots/*.snap` (per-agent prompts), `crates/devflow-cli/tests/snapshots/devflow-help.txt`.

## Test Structure

```rust
#[test]
fn parses_a_decimal_phase() {
    assert_eq!("35.1".parse::<PhaseId>().unwrap(), PhaseId::with_minor(35, 1));
}
```
- Names are behaviour sentences; one scenario per test.
- Every guard has a negative control (`rejects_what_is_not_a_phase_number` in `phase_id.rs`); assert on the intended failure text, not exit status.
- Polling waits use bounded named consts and assert with a message (`state_on_disk_at_gate` in `crates/devflow-cli/src/test_support.rs`).
- Regression proofs must fail with a real assertion, not a hang.

## Mocking

No mocking framework. Fakes are real executables written to a tempdir and put on a controlled `PATH`:
```rust
let home = common::HermeticHome::new();
let output = common::hermetic_devflow(&home).arg("--help").output().expect("run devflow --help");
```
- `HermeticHome` (`crates/devflow-cli/tests/common/mod.rs`) gives tempdir `HOME`, `XDG_*`, `DEVFLOW_CACHE_DIR`, strips `GIT_*`, and fakes `systemctl`, `systemd-run`, `loginctl` (`SERVICE_TOOLS`). Spawn `devflow` only via `hermetic_devflow`; `test_home_isolation.rs` and `hermetic_spawn_sites.rs` scan for raw spawns.
- `write_executable` (`crates/devflow-core/src/test_support.rs`) creates fake agent binaries; `agent_programs()` lists the agents to fake.
- Git fixtures go through `test_support::git_command` (clears `GIT_DIR` etc.); `git_env_hermeticity.rs` fails if the suite starts with them set.

**What to mock:** agent CLIs, service manager, notify listener. **Not:** git (use real throwaway repos in `TempDir`) and the filesystem.

## Environment Isolation

- No process-global env mutation. Set env on the spawned `Command` (`clippy.toml` bans `set_var`/`remove_var`). Rare exceptions hold `ENV_MUTEX` and carry `#[expect(clippy::disallowed_methods, reason = ...)]` (`config.rs`, `gates.rs`, `monitor.rs`, `agent_result.rs`, CLI `preflight.rs`, `staleness.rs`, `pipeline_*.rs`).
- Before asserting on a `/proc` cmdline census of a freshly spawned child, cross `wait_for_exec_visibility` (`crates/devflow-core/src/test_support.rs`); a liveness poll is not a barrier.

## Fixtures and Factories

Tempdir roots (`tempfile::TempDir`), builders in the `test_support` modules (`GateFile`, `State` constructors), and captured live payloads (`live_payload_fixture.rs`).

## Coverage

No coverage threshold enforced. Strong suites: gates (`gates.rs`, `gate_*_e2e.rs`), agent results (`agent_result.rs`), start/stop/ask flows (`start_*_e2e.rs`, `stop_e2e.rs`, `ask_*_e2e.rs`).

## Test Types

- **Unit:** inline `mod tests`.
- **Integration/e2e:** real `devflow` binary in a hermetic home (`runner_e2e.rs`, `failover_e2e.rs`, `supervisor_e2e.rs`).
- **Snapshot:** `insta` for prompts; `help_snapshot.rs` compares `--help` to `snapshots/devflow-help.txt` (regenerate: `cargo run -q -p devflow -- --help > crates/devflow-cli/tests/snapshots/devflow-help.txt`). `check.sh` sets `INSTA_UPDATE=no` and unsets `INSTA_FORCE_UPDATE` so a drift cannot re-bless silently.
- **Property:** `proptest` for stage routing and prompts.
- **Meta/repo guards:** `doc_check.rs` (docs and env-var coverage), `removed_surface_scan.rs`, `architecture_wording.rs`, `ci_parity_guards.rs`, `gitignore_coverage.rs`, `workspace_version_pin.rs`, `plan_bashism_scanner.rs`, hook and script tests (`pre_commit_*`, `pre_push_*`, `script_modes.rs`).
- **Host-only:** `service_e2e.rs` is `#[ignore]`, run by `scripts/check.sh service`.
- **Test-removal ledger:** `scripts/test-ledger-check.sh LEDGER_MD FILE...` compares test names removed against ledger rows.

## Common Patterns

**Subprocess + assert text:**
```rust
assert!(output.status.success());
assert_eq!(actual, expected, "\n`devflow --help` drifted ...");
```
**Gated flows:** run the handler on a thread scope, poll for the gate file with a timeout, answer it, join.

CI: `.github/workflows/ci.yml` runs `scripts/check.sh test|clippy|fmt` in the pinned container image; `scheduled-deps.yml` scans dependencies weekly.

---

*Testing analysis: 2026-11-23*
