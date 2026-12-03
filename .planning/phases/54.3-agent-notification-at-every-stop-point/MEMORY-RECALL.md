# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp · Relevance: hits 0.55–0.65 similarity vs 0.19 for a nonsense-query control_

## Prior decisions
- The notify hook has a fixed 30 s bound (`NOTIFY_HOOK_TIMEOUT`) and a cancel closure; a hook that never exits must not delay a question's gate file or its answer. Tests `gates::tests::the_notify_hook_bound_is_thirty_seconds`, `ask_e2e::a_hook_that_never_exits_does_not_delay_the_question`. — drawer_devflow_planning_85318fc6a0dcc5e8b69f6dd0 (53-07-PLAN, 2026-11-19)
- A stopped run sends no notify: with the stop token engaged, `run_gate_with_timeout` returns the safe-point error and the notify command does not run (test `pipeline_gate::tests::a_stopped_yes_ship_run_sends_no_ship_notify`, which plants `gate_notify_cmd` in state — #321 will change how that test sets the hook). — drawer_devflow_planning_b9f5e752c40d561c75c6b495 (50.1-22-PLAN)
- Stop semantics (D-05 carried): a stop at a pending gate closes the gate and keeps the state resumable, never Abort; a permitted finish wins over a late stop; after each advance `run_runner` reads, in order: finished (exit 0), stop on the token (`STOPPED_EXIT_CODE`), Err (failed_advance), then `runner_exit_code`. `wait`'s exit-code map must agree with this order. — drawer_devflow_planning_631fc4e07e01a5e9ab398203 (52.2-05-PLAN)

## Patterns
- Stop token is a thread-local RAII guard (`StopTokenGuard::engage`) scoped to the advance, not a process-global static; gate waits use `Gates::poll_response_cancellable` with the stop token as cancel. — drawer_devflow_planning_f29a2fb8d60ab931dc339cd9 (50-13-PLAN)

## Surprises / gotchas
- Existing tests set `gate_notify_cmd` through the state file; removing that path (#321) breaks them and they must move to the env-supplied hook in the same change. — derived from drawer_devflow_planning_b9f5e752c40d561c75c6b495
