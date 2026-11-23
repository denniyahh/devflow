---
last_mapped_commit: 8f55dbca82228e2d8e43ddc721c49e445c9f11f9
last_mapped_at: 2026-11-23
---
<!-- refreshed: 2026-11-23 -->
# Architecture

**Analysis Date:** 2026-11-23

## System Overview

```text
┌─────────────────────────────────────────────────────────────────┐
│ Operator CLI  `crates/devflow-cli/src/main.rs` (clap Command)    │
│ start | resume | stop | status | logs | history | gate * |      │
│ cleanup | discard | doctor   (hidden: __runner, __ask)          │
└───────┬───────────────────────────────┬─────────────────────────┘
        │ commands.rs handlers          │ service.rs: systemd-run
        ▼                               ▼   user unit per phase
┌──────────────────────┐   ┌────────────────────────────────────┐
│ Pre-launch checks    │   │ Foreground runner  `__runner`       │
│ preflight.rs         │   │ pipeline_launch.rs::run_runner      │
│ staleness.rs         │   │  loop: launch_stage -> run_stage ->  │
│ phase_worktree.rs    │   │  pipeline_outcomes.rs -> pipeline_  │
└──────────────────────┘   │  gate.rs (transition/gate/finish)   │
                           └───────┬─────────────────┬───────────┘
                                   ▼                 ▼
┌──────────────────────────────────────┐  ┌──────────────────────┐
│ devflow-core (lib)                   │  │ Coding agent process │
│ stage/state/workflow, agents/*,      │  │ (claude, codex, ...) │
│ monitor, agent_result, gates, stop,  │  │ may spawn `devflow   │
│ liveness, gsd_reader, git, worktree  │  │ __ask` MCP server    │
└───────────────┬──────────────────────┘  └──────────┬───────────┘
                ▼                                     ▼
   `.devflow/` (state-NN.json, gates/, events.jsonl, locks)   GSD (`.planning/`)
```

## Component Responsibilities

| Component | Responsibility | File |
|-----------|----------------|------|
| Stage chain | `Plan -> Code -> Validate`, GSD slash command per stage | `crates/devflow-core/src/stage.rs` |
| Mode | `Auto` / `Supervise`, mode-driven gate decision | `crates/devflow-core/src/mode.rs` |
| State | Per-phase run state (`State`, `AgentKind`) | `crates/devflow-core/src/state.rs` |
| Persistence | Read/write `.devflow/state-NN.json` | `crates/devflow-core/src/workflow.rs` |
| Durable IO | fsync + atomic rename primitives for state and gates | `crates/devflow-core/src/durable.rs` |
| Agent drivers | `AgentDriver` trait, `driver_for(kind)`, one driver per agent | `crates/devflow-core/src/agents/mod.rs`, `agents/{claude,codex,opencode,pi,antigravity,hermes}.rs` |
| Stage monitor | `run_stage`: launches agent in own process group, captures output, idle timeout | `crates/devflow-core/src/monitor.rs` |
| Result detection | Layered verdict (`DEVFLOW_RESULT` marker, exit code, commit gate) to `AgentStatus` | `crates/devflow-core/src/agent_result.rs` |
| Outcome policy | Pure `decide_action(Stage, AgentStatus) -> Action` | `crates/devflow-core/src/outcome_policy.rs` |
| Gates | File-based human pause protocol, `GateKind`, answers, claims | `crates/devflow-core/src/gates.rs` |
| Questions | Agent-to-operator question carried by a `GateKind::Question` gate | `crates/devflow-core/src/question.rs` |
| Stop | `StopToken` single terminal-state owner; stop is never completion | `crates/devflow-core/src/stop.rs` |
| Liveness | flock-based phase holder, runner lock, ask lock | `crates/devflow-core/src/liveness.rs` |
| GSD seam | Reads VERIFICATION status, runs `phase.complete`, GSD commit | `crates/devflow-core/src/gsd_reader.rs` |
| GSD config writer | Sole writer of `workflow._auto_chain_active` in `.planning/config.json` | `crates/devflow-core/src/gsd_config.rs` |
| Config | `devflow.toml` knobs, fixed git-flow branch model | `crates/devflow-core/src/config.rs` |
| Events | Append-only `.devflow/events.jsonl` | `crates/devflow-core/src/events.rs` |
| Registry | Machine-global registry of active project roots | `crates/devflow-core/src/registry.rs` |
| Canary | Detects loss of Claude Code task-notification delivery | `crates/devflow-core/src/canary.rs` |
| Verify | Operator-approved external post-condition probes from PLAN.md | `crates/devflow-core/src/verify.rs` |
| Git / worktrees | Plain-`git` operations | `crates/devflow-core/src/git.rs`, `crates/devflow-core/src/worktree.rs` |
| Ask server | stdio MCP server exposing `devflow_ask` | `crates/devflow-cli/src/ask_server.rs` |
| Service | systemd user unit for the runner | `crates/devflow-cli/src/service.rs` |
| Release preflight | Release tooling crate | `tools/release-preflight/src/main.rs` |

## Pattern Overview

**Overall:** Two-crate workspace, library plus thin CLI. A single foreground runner (one per phase, in a systemd user unit) drives a linear stage chain; GSD owns planning/verification truth, DevFlow owns process control and gates.

**Key Characteristics:**
- Core returns structured types; CLI formats output (`crates/devflow-core/src/lib.rs`).
- All state is files under `.devflow/`, written durably (`durable.rs`); no daemon, no supervisor or detached monitor.
- DevFlow does not re-judge GSD: the verdict comes through `gsd_reader.rs`.
- Outcome-to-action is an exhaustive match with no wildcard arm (`outcome_policy.rs`).
- Gates are the only human channel, including agent questions (`GateKind::Question`).

## Layers

**CLI surface:** `crates/devflow-cli/src/main.rs` (clap `Cli`/`Command`/`GateCmd`, `CliError`), `commands.rs` (handlers, rendering, `doctor`).
**Pipeline seams (all in devflow-cli):** A `pipeline_launch.rs` (resolve launch, `run_runner`, `launch_stage`); B `pipeline_outcomes.rs` (`handle_*_outcome`); C `pipeline_gate.rs` (transitions, gate firing/resolution, loop-backs, finish, abort).
**Guards:** `preflight.rs` (agent readiness), `staleness.rs` (binary vs tree provenance), `config_parse.rs` (env timeouts).
**Core domain:** `stage.rs`, `mode.rs`, `state.rs`, `workflow.rs`, `phase_id.rs` (`35` or `35.1`).
**Core execution:** `agents/`, `agent.rs`, `monitor.rs`, `agent_result.rs`, `prompt.rs`, `reset_time.rs`.
**Core coordination:** `gates.rs`, `stop.rs`, `liveness.rs`, `registry.rs`, `events.rs`, `history.rs`.
Depends: CLI -> core only; core has no dependency on the CLI.

## Data Flow

### Primary Run Path

1. `devflow start --phase N --agent A --mode M` runs `commands::start` (`crates/devflow-cli/src/commands.rs`): start checks, phase worktree (`phase_worktree.rs`), state persisted.
2. `service.rs` starts `devflow __runner` via `systemd-run` in a user unit; the runner takes `.devflow/.runner-NN` lock and reports ready.
3. `pipeline_launch::run_runner` loops: `launch_stage` (preflight, driver prompt/command) then `monitor::run_stage` under a `StopToken`.
4. `agent_result` yields `AgentStatus`; `outcome_policy::decide_action` yields `Action` (`Advance`, `AutoResume`, `GateInfra`, `GateReview`).
5. `pipeline_outcomes`/`pipeline_gate` advance the stage, open a gate, loop Code<->Validate, or finish (`gsd_reader::phase_complete`).

### Gate / Question Flow

1. A gate file is written to `.devflow/gates/` (`Gates::gate_path`); the runner waits.
2. The operator answers with `devflow gate approve|reject|abort|answer|show|list|sweep`, which writes an answer file; the runner claims it.
3. An agent question: agent calls `devflow_ask` on the `devflow __ask` MCP server, which opens a `Question` gate and returns the chosen answer.

**State Management:** per-phase `.devflow/state-NN.json` (`workflow.rs`), events in `.devflow/events.jsonl`, flock locks in `liveness.rs`; registry of roots under the user cache dir (`registry::cache_dir`).

## Key Abstractions

**`AgentDriver`:** per-agent prompt, command, completion parsing, health. Examples: `crates/devflow-core/src/agents/claude.rs`. Add agents through `driver_for`.
**`Gate` / `GateKind`:** typed pause points (CleanPass, GapsFound, HumanNeeded, RateLimit, Preflight, Question, ...). `crates/devflow-core/src/gates.rs`.
**`StopToken`:** one owner for stop vs natural exit. `crates/devflow-core/src/stop.rs`.
**`Hold`:** liveness flock. `crates/devflow-core/src/liveness.rs`.

## Entry Points

- `crates/devflow-cli/src/main.rs` `fn main`: configures tracing (`DEVFLOW_LOG_FORMAT=json`, `RUST_LOG`), dispatches `Command`.
- `__runner` (hidden): per-phase runner, `pipeline_launch::run_runner`.
- `__ask` (hidden): MCP server, `ask_server.rs`.
- `tools/release-preflight/src/main.rs`: release check binary.

## Architectural Constraints

- **Threading:** synchronous Rust; the runner is one process per phase; `ask_server.rs` uses one worker thread for `tools/call`.
- **Global state:** none in core beyond file locks; `registry.rs` writes machine-global entries.
- **Single file size:** `commands.rs`, `pipeline_launch.rs`, `pipeline_outcomes.rs` are deliberately large flat files with inline tests.
- **Semver:** `devflow-core` is published; changing a `pub` item is a semver change (see `CLAUDE.md`).
- **Doc gate:** every `DEVFLOW_*` env read and `Command` variant must be documented or allowlisted (`crates/devflow-core/src/doc_check.rs`, `doc-check-allowlist.toml`).
- **GSD config:** only `workflow._auto_chain_active` may be written (`gsd_config.rs`).

## Anti-Patterns

### Judging GSD's verdict in DevFlow
**What happens:** re-deriving pass/fail from plan files. **Why it's wrong:** GSD owns the verdict. **Do this instead:** read through `gsd_reader::verification_status`.

### Non-durable state writes
**What happens:** plain `fs::write` on state or gate files. **Why it's wrong:** crash leaves torn files; a source scan in `durable.rs` tests rejects it. **Do this instead:** `durable::replace_durably`.

### Wildcard in outcome policy
**What happens:** `_ =>` arm in `decide_action`. **Why it's wrong:** hides new `AgentStatus` variants. **Do this instead:** list every variant (`outcome_policy.rs`).

## Error Handling

**Strategy:** `thiserror` enums (`CliError` in `main.rs` wraps `WorkflowError`, `GitError`, `WorktreeError`, `GateError`); never fail closed silently, print what blocked; event emission is fail-soft (`events.rs`).

## Cross-Cutting Concerns

**Logging:** `tracing` to stderr; `step_entered`/`step_exited` events.
**Validation:** preflight and start refusals before launch (`preflight.rs`, `commands.rs`).
**Authentication:** none; external verify commands need `TRUST_EXTERNAL_VERIFY_ENV` (`verify.rs`).

---

*Architecture analysis: 2026-11-23*
