# Configuration

DevFlow requires no initialization step. Workflow options are supplied as
flags to `devflow start`; an optional minimal `devflow.toml` controls only
reliability knobs.

```toml
capture_retention = 5
external_verify_enabled = true
fallback_agent = "antigravity"   # optional: the rate-limit fallback for the Code stage
```

`fallback_agent` is armed by `devflow start` only, as the run's one-hop
Code-stage fallback when `--fallback-agent` is not given; the flag overrides
its value, `devflow resume` does not read it, and no environment variable sets
it. A key that names no agent, or a `devflow.toml` that does not
parse, still refuses `devflow start` even when `--fallback-agent` is given. See
OPERATIONS.md's rate-limit failover section for what the fallback does.

## Auto-answer (`[auto_answer]`)

Auto-answer (Jev) asks TypeSafe's Jev model whether a question an agent asks
can be answered the way you answered earlier ones, and answers it when both
scores reach their thresholds; every other question waits for you as before.
It is off unless `devflow.toml` turns it on:

```toml
[auto_answer]
enabled = true
threshold = 0.9            # least probability of the chosen option that decides
pre_check_threshold = 0.7  # least probability that you would take an offered option at all
model = "jev-1.14.0"
timeout_secs = 10
exclude_label_phases = [51, "52.1"]
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Whether auto-answer runs. No `[auto_answer]` table, or no `enabled` key, means off |
| `threshold` | 0.92 | A question is decided only when the chosen option's probability is at least this value |
| `pre_check_threshold` | 0.37 | ...and the probability that you would accept an offered option as offered is at least this value |
| `model` | `jev-1.14.0` | The versioned model id sent; a response from any other model is not used |
| `timeout_secs` | 10 | How long one auto-answer request may take |
| `exclude_label_phases` | empty | Phases whose recorded answers are not used as examples of how you answer |
| `audit_rate` | 0.1 | The share of questions auto-answer would decide that it sends to you anyway, so its accuracy keeps being measured on exactly those questions; `0` turns auditing off |

Both comparisons are "at least": a score equal to its threshold decides. The
defaults are the values the Phase 54 measurement on the operator's own answers
chose (`.planning/phases/54-decision-triage/54-BAKEOFF.md`).
A `blocking-human` question always goes to you, whatever the thresholds.
`devflow start --no-auto-answer` (or `devflow resume --no-auto-answer`) turns
it off for one run.

Changing `model` starts a new calibration, and a model other than the one the
defaults were measured for has no default thresholds: it sends every question
to you, while Jev scores each, until a calibration is approved or thresholds
are set (see [Calibration](../../OPERATIONS.md#calibration)).

Setting `threshold` or `pre_check_threshold` fixes that value: an approved
calibration no longer changes it. Leaving them unset lets approved calibrations
change them (see [Calibration](../../OPERATIONS.md#calibration)).

Auto-answer fails safe. A threshold that is not a number in [0, 1], a `model`
that is not a non-empty string, or an `exclude_label_phases` entry that is not a
phase id makes auto-answer escalate every question; an `enabled` that is not
`true` or `false`, or a `devflow.toml` that does not parse, turns auto-answer
off; a bad `timeout_secs` uses the default; an `audit_rate` that is not a
number in [0, 1] audits every question auto-answer would decide. Each case writes a `warning:` line
naming the key. An unknown key in `[auto_answer]` is ignored with a warning.

Renamed in 4.0: a `devflow.toml` still holding the old `[triage]` table gets a
warning (and `status` says `auto-answer: off (devflow.toml [triage] was renamed
to [auto_answer])` when it is the only table), and the old table is never read;
rename it to `[auto_answer]`. Event logs written before the rename are still
read.

Example answers are read only from this file's exclusions. In the edit that
sets `enabled = true`, also list in `exclude_label_phases` every phase whose
recorded answers were not yours (answered by an agent or a default), so they
are never used as evidence of how you answer.

## Standing answers (`[[standing_answer]]`)

A standing answer is a rule you write once: when an agent asks a question that
starts with a given text, DevFlow gives your answer for you, with no gate and
no Jev call. It is recorded as answered by `rule:<name>`, so the ledger shows
which rule answered. Write one `[[standing_answer]]` table per rule:

```toml
# GSD's plan-phase asks "Research before planning Phase N: ...?"; take its
# recommendation when it is research.
[[standing_answer]]
name = "research-first"
question_prefix = "Research before planning"
recommended = "research"
```

| Key | Meaning |
|---|---|
| `name` | The rule's name, recorded as `rule:<name>`: 1-32 of lowercase letters, digits, `-` and `_`, starting with a letter or digit, unique among the rules |
| `question_prefix` | The start of the question text, matched exactly and case-sensitively; not empty |
| `recommended` | An option id: answer with it when the agent recommends that option |
| `option` | An option id: answer with it whenever the question offers it |

A rule has exactly one of `recommended` and `option`.

How rules apply:

- Rules run before auto-answer, whether auto-answer is on or off;
  `--no-auto-answer` does not turn them off.
- A `blocking-human` question always reaches you; no rule answers it.
- A question whose text matches a `recommended` rule but whose recommendation
  is another option, or none, reaches you at a gate and is never auto-answered
  (#379): the rule says what you answer only when the agent recommends its
  option.
- When matching rules disagree, or a rule's option is not offered, the
  question goes on as if no rule matched (to auto-answer, then to you), and a
  `standing_answer_skipped` event records why.
- A rule that is invalid (a bad or duplicated `name`, an empty
  `question_prefix`, both or neither of `recommended` and `option`, an unknown
  key) is ignored with a `warning:` line, which `devflow status` prints. A
  `name` another entry also uses, valid or not, is a duplicate: every entry
  with it is ignored.

Deleting a table turns its rule off. A rule answer can be replaced with
`devflow ledger override`, and rule answers never count as your answers when
auto-answer learns how you answer.

## `devflow start` flags

| Flag | Description |
|---|---|
| `--phase N` | Phase number to execute |
| `--agent claude\|codex\|opencode\|pi` | Agent to launch |
| `--mode auto\|supervise` | `auto` runs unattended and finishes on a passing Validate (gating only on repeated Validate failure, plus never-silent failure gates); `supervise` also gates every Validate for human review |
| `--no-worktree` | Run directly in the primary checkout instead of an isolated worktree (worktree is the default) |
| `--dry-run` | Check, read-only, what a real start would refuse, then print the pipeline that would run; launches and writes nothing and names the start checks it skips |

`start` removes nothing: over a leftover phase worktree, branch or run state it
refuses, naming `devflow discard --phase N`, which lists what it removes first and
refuses a branch with commits not merged into the base unless you name it; the
refusal over an incomplete run also names `devflow resume --phase N`.

```bash
devflow start --phase 3 --agent claude --mode auto
```

## Environment variables

Runtime behavior — gate notifications, timeouts, and logging — is tuned via
environment variables, not config file fields:

| Variable | Default | Purpose |
|---|---|---|
| `DEVFLOW_GATE_NOTIFY_CMD` | unset | Shell command fired once at every stop point `devflow wait` reports: a gate or question, a run's end, a stop, a failure stop or an abort (e.g. an `ntfy.sh`/desktop-notification call). Read only from the environment of the runner that `start`/`resume` launch, never from a file: a resume without it runs without notification, and a state file's `gate_notify_cmd` is ignored; empty turns it off (see OPERATIONS.md) |
| `DEVFLOW_GATE_TIMEOUT_SECS` | 259200 (3 days) | How long a supervisor waits at a gate, registered as its waiter and holding no lock. Not a deadline for answering — the gate file never expires. Past the timeout the run ends at that gate, and `devflow resume` reruns the stage and asks again, setting any unused answer aside |
| `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS` | 259200 (3 days) | Age threshold `devflow gate sweep` uses to call a gate abandoned. Held equal to `DEVFLOW_GATE_TIMEOUT_SECS`, never shorter |
| `DEVFLOW_CAPTURE_RETENTION` | 5 | Override capture generations retained per phase |
| `DEVFLOW_EXTERNAL_VERIFY_ENABLED` | true | Enable or disable PLAN-declared external probes |
| `DEVFLOW_TRUST_EXTERNAL_VERIFY` | unset | Exact reviewed PLAN probe commands as a JSON string array; required in addition to enabling probes |
| `RUST_LOG` | `off` | Tracing verbosity (stderr). Unset or empty prints no tracing lines; set a level such as `info` or `debug` to see them |
| `DEVFLOW_LOG_FORMAT` | plain text | Set to `json` for machine-readable log lines |

Gate metadata (`DEVFLOW_GATE_PHASE`/`DEVFLOW_GATE_STAGE`/`DEVFLOW_GATE_CONTEXT`)
is passed as environment variables to the `DEVFLOW_GATE_NOTIFY_CMD` command,
never interpolated into the command string — the notify command itself is
still `sh -c`-evaluated, so treat it like any other shell command you control.

PLAN files can be written by an agent. DevFlow therefore never executes an
`external_verify` command unless the parent DevFlow process receives the exact
reviewed commands, for example
`DEVFLOW_TRUST_EXTERNAL_VERIFY='["test -f shipped.txt"]'`. If PLAN command
bytes change after review, evaluation fails closed without executing them.

## Git-flow branch names

Branch naming (`main`, `develop`, `feature/` prefix) is hardcoded, not
configurable — DevFlow assumes a standard git-flow layout rather than
reading it from a config field.

## The full operator reference

This page only covers the "what can I configure" surface. For the complete
picture — the gate protocol, the notify hook, the `.devflow/` file
inventory, and a worked dogfood session — see
[operator reference](https://github.com/denniyahh/devflow/blob/develop/OPERATIONS.md).
