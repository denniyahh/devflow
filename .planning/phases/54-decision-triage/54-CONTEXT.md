# Phase 54: Decision Triage - Context

**Gathered:** 2026-11-24
**Status:** Ready for planning

<domain>
## Phase Boundary

DevFlow answers the `devflow_ask` questions a calibrated model can answer and escalates the rest to the operator
policy (TRIAGE-01). Every triaged decision, decided or escalated, is in a ledger the operator can list and override
(TRIAGE-02, TRIAGE-03). A missing or failing model never auto-decides (TRIAGE-04). Codex (#330) and antigravity (#331)
take the in-Plan discuss route Phase 53.2 built for claude and pi, or keep a named refusal. Every gate answer records
who answered it (#343). Remote operator replies (REMOTE-01/02) and failover (Phase 55) are out of scope.

This discussion ran interactively. Every question went to the operator through `devflow_ask` (kind `discuss`) during
the Plan stage of `devflow start --phase 54`. The operator answered all of them (answered_by `denniyahh`), so they
are part of the corpus D-02 mines.

</domain>

<decisions>
## Implementation Decisions

### Model (gray area B, settled by the operator up front)
- **D-01:** The model is **TypeSafe's Jev, through its hosted API**. Laya is dropped ("not realistic on this
  hardware"), so there is no Jev-vs-Laya bake-off. The roadmap's "bake-off" becomes a measurement of Jev alone
  (D-02..D-05), and its record still names the model, the corpus and the scores (criterion 1). The `typesafe-ai`
  skill and the live TypeSafe docs (https://docs.typesafe.ai/llms.txt) are the API reference. Do not use training
  data for the API's shape. — **Reversibility:** costly — a second model would mean a model-agnostic client
  boundary and a new measurement.

### Corpus and measurement (gray area A)
- **D-02:** **The corpus is mined from the operator's own past answers**: answered gates in `.devflow/events.jsonl`
  whose answerer is the operator, and the answers in `*-DISCUSSION-LOG.md` files. Picks marked `[auto]` are excluded,
  and so are answers given by an agent or session (#343: only operator answers are reference labels). Each entry is
  labelled: question, options, context, the operator's answer (option id or free text), project, and source.
- **D-03:** **"Training" means precedent, not fine-tuning.** Jev has no training endpoint. Each question goes to Jev
  with relevant past answers from the corpus as precedent. The operator approved sending past answers to TypeSafe's
  API.
- **D-04:** **Every GSD project on the host is mined for scoring** (DevFlow, wsx, universal-dev-env, and any other
  project under the operator's GitHub directory with `.planning/`). **At run time, precedents come only from the
  project being run.**
- **D-05:** **The raw corpus stays local** under the user data dir (for example `~/.local/share/devflow/`) and is
  never committed: the denniyahh/devflow repo is public. The committed phase record holds only counts and scores
  (corpus size per project and per kind, agreement, calibration, the threshold chosen, the recommendation baseline,
  the free-text miss count). Tests use synthetic fixtures. — **Reversibility:** reversible.
- **D-06 (Claude's call, stated to the operator):** Scoring is **leave-one-out**: a question's own answer is never
  among its precedents, or the agreement figure would be inflated.
- **D-07:** **The threshold rule, fixed before scoring:** the default threshold is the lowest one at which Jev
  matched the operator on at least 95% of the questions it would have answered, with at least 20 such questions
  (leave-one-out). If no threshold qualifies, **the shipped default escalates everything**. A configured threshold
  overrides the default. An unparsable or out-of-range value falls back to escalate-all, never to "decide
  everything" (the fail-safe pattern from Phase 23's threshold knobs).

### What triage may decide (gray area C)
- **D-08:** Triage may answer **`discuss` and `decision`** questions. **`blocking-human` always goes to the operator**,
  whatever the score.
- **D-09:** **Off by default; switched on per project** by a project config key. A `devflow start` / `resume` flag
  turns it off for one run. Config and flag names are left to the planner (each `DEVFLOW_*` env read and any new
  `Command` variant must be in the docs or `doc-check-allowlist.toml`, per the repo traps).
- **D-10:** **Jev never sees the agent's `recommended` option.** The record also reports a baseline: how often the
  operator picked the agent's recommendation. Jev has to beat it for the measurement to mean anything.
- **D-11:** **A free-text answer in the corpus counts as a miss** for Jev, whatever it picked. **At run time a yes/no
  (`noul`) pre-check comes first**: "would the operator accept one of these options as offered?" A low score
  escalates before any option is scored. That costs one extra Jev call per question; the operator accepted it. The
  pre-check's threshold is measured on the same corpus (text answers are its positives), by the same rule written
  down before scoring.
- **D-12 (Claude's call):** An auto-answer records `answered_by` as `triage:jev`, and its policy as triage (not
  `operator_via_gate`). An escalated question opens a gate exactly as Phase 53 does, and the notify hook fires.

### Provenance (#343, Claude's call within the roadmap criterion)
- **D-13:** `answered_by` takes one of three values: the operator, `agent:<name>` (a delegated agent or session), or
  `triage:jev`. It shows in the events, `history` and `gate show`. An answer with no agent marker records the
  operator (criterion 6 control). Only operator answers count as corpus labels.

### Ledger and override (gray area D)
- **D-14:** **The ledger is a view over `.devflow/events.jsonl`**, with no second file. Triage adds its fields to the
  question events (the yes/no pre-check score, the top option's probability, the threshold in force, the policy,
  answered_by) and adds a `question_overridden` event. A model failure adds a fallback event (D-19).
- **D-15:** Verbs: **`devflow ledger <phase>`** lists decided and escalated entries in separate sections. An
  escalated entry has **no chosen answer, the field absent rather than an empty string**, until the operator answers
  (criterion 2 control). **`devflow ledger override <phase> --question-id <id> (--option <id> | --text <t>)`**
  records the override. An id not in the ledger is refused and changes nothing (criterion 3 control). Both are new
  `Command` surface: docs or allowlist in the same change.
- **D-16:** **The ledger survives `devflow discard`**, and a discard test proves it. Overriding a question from a
  discarded run is refused with a message naming discard.
- **D-17:** **An override is carried into the next launch's prompt.** The next stage DevFlow launches for the phase
  (any stage, including a resume) gets a prompt section: the operator overrode question X, the answer is now Y (was
  Z), revisit work that depended on it. DevFlow reruns nothing itself and does not interrupt a live stage. The ledger
  shows both the original decision and the override (criterion 3).
- **D-18 (Claude's call):** Overriding an **escalated question that is still open is refused**, naming `gate answer`
  (one verb, one job). Any answered question can be overridden, whether triage or the operator answered it. An
  override is an operator answer: it becomes that question's corpus and precedent label, replacing the earlier
  answer.

### Fallback (TRIAGE-04, Claude's call within the roadmap criterion)
- **D-19:** These all escalate every question to the operator policy: no TypeSafe API key, an unreachable endpoint, a
  call error, a timeout, or a response that will not parse. The run says so on the event log and in `status`, and
  nothing is auto-decided. **Control:** the same fixture with a fake Jev that answers decides the above-threshold
  questions, so the fallback comes from the model's absence and not from triage being off. Tests use a fake Jev
  endpoint; no test calls TypeSafe.

### Codex and antigravity discuss route (#330, #331)
- **D-20:** Run as the roadmap's criterion 5 states: a spike per agent. The agent either takes the in-Plan discuss
  route (a real discuss question reaches the operator as a `discuss` gate, and its scripted answer appears in the
  written CONTEXT.md) or the spike record says why it cannot and the named refusal stays. **Control:** with a
  CONTEXT.md present, no discuss gate opens. Lesson from 53.2-16: put the proof marker in content the agent must keep,
  not in a prefix it can strip.

### Decisions taken during plan-phase, after research (operator answers through `devflow_ask`, 2026-11-24)
- **D-21:** HTTP client: **`ureq`, in the CLI crate (`devflow`) only, with per-crate license exceptions in
  `deny.toml`** for the crates that need ISC, BSD-3-Clause or CDLA-Permissive-2.0, not a global allow-list widening.
  devflow-core gets no HTTP dependency.
- **D-22:** **Criterion 1's `route: auto` is replaced by a threshold-0.0 control.** With the threshold at 0.0 (and the
  pre-check threshold at 0.0) and a fake Jev that answers, a discuss or decision question is answered without a gate;
  a blocking-human question still reaches the operator. Reword the ROADMAP criterion 1 and TRIAGE-01 text: Jev has
  no `route` field.
- **D-23:** **Historical event-log labels:** exclude the devflow 53.1 and 53.2 events and the wsx phase 7 events (all
  stamped `denniyahh`, but not reliably operator-answered). Include the devflow Phase 54 events (this discuss and
  plan run). From #343 on, classify by answerer.
- **D-24 (Claude's call, stated to the operator):** "You decide" / delegation picks in DISCUSSION-LOG files are not
  labels, so they are excluded. The yes/no pre-check (D-11) and the option scoring go in **one Jev request**: same
  decision, lower cost. The thresholds are fixed before scoring, in order: first the pre-check threshold (the lowest
  `t_pre` at which at least 95% of questions with `accept ≥ t_pre` were option-answered, n ≥ 20), then the option
  threshold on the questions that pass it, by D-07's rule; if neither qualifies, escalate-all.

### Claude's Discretion
- Config key and flag names, the corpus file format and its location under the user data dir, the event field names,
  the `ledger` output layout, the precedent selection method (how many, and how "relevant" is judged), the HTTP client
  crate (the workspace has no async runtime, so a blocking client), and the shape of the scoring tool (a hidden
  subcommand or a dev-only binary).

</decisions>

<canonical_refs>
## Canonical References

**Downstream agents MUST read these before planning or implementing.**

### Phase scope
- `.planning/ROADMAP.md` § "Phase 54: Decision Triage": goal, the six success criteria and their controls
- `.planning/REQUIREMENTS.md` § "Decision triage (TRIAGE)": TRIAGE-01..04
- GitHub issues denniyahh/devflow #330 (codex discuss route), #331 (antigravity discuss route), #343 (answerer provenance)

### The channel triage sits behind
- `.planning/phases/53-the-question-channel/53-CONTEXT.md`: D-05..D-11 (server does gate work, payload, `GateKind::Question`, `gate answer`), D-15/D-16 (question events and history; the corpus source)
- `.planning/phases/53-the-question-channel/53-PROOF-RUN.md`: the recorded questions so far, and their answerers
- `.planning/phases/53.2-wsx-ude-first-use-and-dogfood-remediation/53.2-16-SUMMARY.md`: the in-Plan discuss route proof for claude, and the marker-stripping lesson
- `.planning/phases/53.2-wsx-ude-first-use-and-dogfood-remediation/53.2-CONTEXT.md`: the discuss-route decisions #330/#331 extend

### Model
- `~/.agents/skills/typesafe-ai/SKILL.md`: Jev and its System One primitives (`choice`, `score`, `noul`); points to the live docs
- https://docs.typesafe.ai/llms.txt: live TypeSafe docs index (HTTP API, confidence, primitives); the source of truth for the API

</canonical_refs>

<code_context>
## Existing Code Insights

### Reusable Assets
- `crates/devflow-core/src/question.rs`: `QuestionSpec` (validated payload), `QuestionOption`, `AskAnswer`, `render_question_context`. The triage call takes a `QuestionSpec` and returns an `AskAnswer` or an escalation.
- `crates/devflow-core/src/gates.rs`: `open_question_registered`, `answer_question`, `register_waiter`. The escalation path is unchanged; triage runs before a gate opens.
- `crates/devflow-cli/src/ask_server.rs`: the stdio MCP server; where triage plugs in between payload validation and gate opening.
- `crates/devflow-core/src/events.rs` (`events_path`, the append-only log) and `crates/devflow-core/src/history.rs`: the ledger view reads these.
- `crates/devflow-core/src/prompt.rs`: where the D-17 override section joins the next launch's prompt.

### Established Patterns
- Fail-safe knobs: an unparsable or zero value resolves to the safe default (Phase 23), here escalate-all.
- One verb, one job: refuse every other state, naming the right verb.
- Named Rust tests through `cargo nextest run --no-tests=fail -E 'test(=path)'`; each control fails for the intended reason, asserted on its message text.

### Integration Points
- `ask_server.rs` tool-call handler → triage → (answer | gate). Project config → triage on/off and threshold. `status` → fallback notice. `discard` → must leave the event log in place (D-16 test).

</code_context>

<specifics>
## Specific Ideas

- The phase record (committed) reports: corpus size per project and per kind, operator-answered only; leave-one-out
  agreement and calibration curves for the option score and the yes/no pre-check; the threshold D-07's rule picked, or
  "escalate-all"; the recommendation baseline (D-10); and the number of free-text answers.
- The live DevFlow-driven discuss that produced this file is itself corpus: 16 operator-answered `discuss`
  questions, 3 of them answered in free text (counted from this session's `devflow_ask` results).

</specifics>

<deferred>
## Deferred Ideas

- Laya as a local alternative: dropped for this hardware. It could return with a model-agnostic client if the
  hardware changes.
- Remote operator replies (REMOTE-01/02): a later milestone, unchanged.

</deferred>

---

*Phase: 54-decision-triage*
*Context gathered: 2026-11-24*
