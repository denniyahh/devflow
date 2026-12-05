# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Hits scored at cosine distance 0.31–0.47 against a nonsense-query control at 0.81. Self-hits on 54.5-CONTEXT.md are omitted (the planner reads it directly).

## Prior decisions
- `clippy.toml` disallows `std::env::set_var`/`remove_var`; each remaining mutation carries a reasoned, test-only `expect(clippy::disallowed_methods)` on the smallest enclosing item (21 at the time: 16 cli, 5 core) because the reader is the test process itself — drawer_devflow_milestones_b703df522019080b2a689399 (48-09-SUMMARY, 2026-09-23)
- The gate notify command is read only from `DEVFLOW_GATE_NOTIFY_CMD`, never from the state file; tests deliver the sentinel command by setting the variable on a child `Command`, never process-globally, and add no new `DEVFLOW_` read (doc_check) — drawer_devflow_planning_ce5ac937cc8c7c149d69382b (54.3-07-PLAN), drawer_devflow_milestones_2d7282968864c01cd14d3689 (54.3-07-SUMMARY, 2026-12-03)
- The `__ask` server runs no notify command and records no `notify_fired` (D-12, #321) — drawer_devflow_planning_c1e60af63f39f14e58e0d5db (54.3-11-PLAN)

## Patterns
- Child-marker helper `notify_lines_from_a_child` lives in `crates/devflow-cli/src/test_support.rs`, shared by pipeline_gate, pipeline_launch and pipeline_outcomes tests — the existing shape for D-05's re-exec regression test — drawer_devflow_milestones_bce694c572c6859403b3d1ce (54.3-08-SUMMARY)
- Flaky-test closure records a three-part section per test (reproduction, loop count, conditions) — drawer_devflow_planning_c34741077dced114749177d2 (52.1-13-PLAN)

## Surprises / gotchas
- nextest's per-process isolation **cannot reproduce cross-test races** (999.221/222/232); only an in-process `cargo test` loop count is evidence for those. Closing such a flake "did not reproduce under nextest" proves nothing about it — the re-measure must name which runner each flake's mechanism needs — drawer_devflow_planning_c34741077dced114749177d2 (52.1-13-PLAN, 2026-11-14)
- Per-run time of the in-process loops was never measured in 52.1; record it — same drawer
- Known flaky since 48-09: `agent::tests::discover_stray_devflow_processes_rejects_the_999_47_false_positive_shape`, `commands::tests::stray_process_finding::doctor_finds_a_real_stray_and_never_signals_it_across_two_runs` — drawer_devflow_milestones_0d2e6a7eb67d4d4e20e94345 (48-09-SUMMARY)
- Flakes #354 and #383 were first logged during the 54.2 Code stage — drawer_devflow_milestones_aab9c0735b18e530fb80c101 (54.2-05-SUMMARY)
