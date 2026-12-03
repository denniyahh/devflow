# Phase 54.3 deferred items

Out-of-scope failures found while executing a plan, left for the phase to fix.

## Found during 54.3-12 (devflow-core lib suite, run at 096fd20 and 5023135; Plan 12 changes neither the docs, the scans nor wait_e2e.rs, so not run at its base)

- `doc_check::docs_describe_the_runner_not_the_shell_monitor` fails: "docs/guides/unattended-mode.md still describes a shell monitor or shell script". The line Plan 01 added in 9b31632 ("before 50-11 the capture launch was a detached shell script ...") trips `mentions_shell_monitor`. Not touched by Plan 12.
- `test_support::tests::no_test_writes_an_executable_stub_outside_write_executable` fails on `crates/devflow-cli/tests/wait_e2e.rs: std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755))`, the fake systemctl Plan 03 added. Fix: use `test_support::write_executable`, or keep the site with its reason. Not touched by Plan 12.

Both make `cargo nextest run -p devflow-core --lib` exit non-zero, so `scripts/check.sh all` fails until they are fixed.

Resolved by the orchestrator after 54.3-12: the guide line now says the capture launch "ran outside the runner", and `wait_e2e.rs` writes its fake `systemctl` through `test_support::write_executable`. `cargo nextest run -p devflow-core --lib`: 1186 passed; `--test wait_e2e`: 7 passed, 1 skipped.
