---
phase: 54
phase_name: "Decision Triage"
project: "DevFlow"
generated: "2026-11-28"
counts:
  decisions: 9
  lessons: 8
  patterns: 8
  surprises: 8
missing_artifacts:
  - "54-UAT.md"
---

# Phase 54 Learnings: Decision Triage

## Decisions

### Jev endpoint limited to TypeSafe or loopback
TYPESAFE_BASE_URL is accepted only as https://api.typesafe.ai or http/https to 127.0.0.1, localhost or [::1], decided on parsed URI parts; any userinfo is refused. Every ureq error other than a timeout maps to Unreachable with its text dropped, and a non-2xx body is read and dropped.

**Rationale:** The bearer key and the operator's precedents must go only to TypeSafe or this host (D-01, D-03); a ureq error can name the URL.
**Source:** 54-01-SUMMARY.md, 54-REVIEWS.md

---

### Proxy off and redirects off for every Jev call
post_systemone connects straight (`.proxy(None)`) and returns a 3xx as HttpStatus (`.max_redirects(0)`), for TypeSafe as well as loopback. The operator answered `all` through devflow_ask.

**Rationale:** With HTTP_PROXY set, ureq 3.5.2 sent the key and precedents to the proxy, and a redirect let another host supply the reply `decide` acts on (CR-01, WR-01). A proxy-only network falls back as unreachable (D-19).
**Source:** 54-15-SUMMARY.md, 54-VERIFICATION.md

---

### Fallback detail carries no response text
Every parse_jev_response failure names only the field path and a fixed problem. The fix is at the source, so events.rs, ask_server.rs and status's triage_line stay unchanged. 54-02's earlier behaviour (detail names the unoffered choice) was reversed on purpose.

**Rationale:** A Jev reply could otherwise put an echoed key or a terminal escape into events.jsonl and `devflow status` (WR-02).
**Source:** 54-16-SUMMARY.md

---

### Thresholds use >= and measured defaults ship
decide applies D-24's two >= thresholds. The fixed rule picked pre-check 0.37 and option 0.92 on jev-1.14.0 from 338 operator answers across seven projects. Agreement was 99/104 (95.2%) against a recommendation baseline of 8/9 (88.9%), so the D-10 operator decision was not triggered. Triage stays off by default (D-09).

**Rationale:** Defaults are a measurement, not a preference; the rule was written and tested in 54-11 before scoring.
**Source:** 54-BAKEOFF.md, 54-12-SUMMARY.md, 54-02-SUMMARY.md

---

### Failures never auto-decide; a failed ledger write escalates
Each fallback appends triage_fallback beside question_asked and the question goes down the unchanged gate path. A ledger write that fails escalates the question (ledger_unwritable) instead of returning a decision. try_emit reports a lost record. status prints a triage line only for projects with a [triage] table.

**Rationale:** D-14 makes events.jsonl the sole ledger, so a decision or override without a record is not allowed. emit returned () and only warned on failure.
**Source:** 54-09-SUMMARY.md, 54-02-SUMMARY.md, 54-RUN-NOTES.md, 54-REVIEWS.md

---

### Answer provenance as a prefix on existing fields
A gate answer is recorded as the operator ($USER) or `agent:<name>` via DEVFLOW_ANSWERED_BY, classified by question::answerer_kind. The shell cannot claim a `triage:*` answer. The corpus counts only operator-kind labels.

**Rationale:** The triage corpus needs to tell operator answers from relayed or automated ones (#343). gate show sanitizes the name because the answer slot is a file any process can write.
**Source:** 54-03-SUMMARY.md, 54-RUN-NOTES.md

---

### Override recorded by id, delivered after the agent ran
`ledger override` writes one question_overridden event through try_emit and refuses any DEVFLOW_ANSWERED_BY marker. pending_overrides is scoped by run_started_at, and overrides_delivered is emitted by override_id only when monitor::run_stage returned Ok. discard writes run_discarded before removing anything and keeps the event log.

**Rationale:** A discarded run's overrides must not reach a fresh run of the same phase (D-16, D-17), and delivery must not be inferred from stage_launched.
**Source:** 54-07-SUMMARY.md, 54-08-SUMMARY.md, 54-REVIEWS.md

---

### Codex takes the in-Plan discuss route; antigravity keeps its refusal
Codex Plan runs discuss through devflow_ask (#330), proved live, and forwards the triage key by name via mcp_servers.devflow.env_vars. Antigravity cannot register devflow_ask: `agy --settings` rejects mcpServers. Its refusal stays and the ACP route is filed as #353.

**Rationale:** Criterion 5 needs each agent either on the route or with a stated reason. RequiresExistingArtifact stays as a pub variant with no production driver.
**Source:** 54-13-SUMMARY.md, 54-14-SUMMARY.md

---

### Review tier B and DevFlow-run replan
Tier B: reversible, triage off by default, not on the release path; one external review round on codex and agy (pi skipped for DeepSeek peak hours). Discuss ran inside DevFlow's Plan stage rather than `--auto`, because the corpus needs answers the operator gave. The replan ran through `devflow resume --phase 54 --reviews`.

**Rationale:** `--auto` would have answered every question itself.
**Source:** 54-RUN-NOTES.md

---

## Lessons

### A review finding can be real while the verifier still passes
Verification passed 133/133 while 54-REVIEW.md still listed WR-01 (inline, bulleted or quoted recommendation reaches Jev), WR-02 (precedent question text not stripped) and WR-03 (a question re-asked after ledger_unwritable counts twice in the corpus) as open warnings. The disposition record shows 5 of 7 findings open.

**Context:** D-10 is implemented for the structured `recommended` field and option markers; free-prose stripping is best-effort. The operator chose to ship and file the open findings as issues (#355 to #359).
**Source:** 54-VERIFICATION.md, 54-REVIEW-DISPOSITION.md

---

### Proxy and redirect behaviour of the HTTP client is a data-flow boundary
ureq's defaults (proxy variables from the environment, following redirects) broke the 54-01 truth that the key goes only to the allowed host. The first verification found it and 54-15 closed it.

**Context:** Check client defaults against the stated destination allowlist, not only the URL check. A dedicated control test configures its own proxy.
**Source:** 54-15-SUMMARY.md, 54-VERIFICATION.md

---

### Echoing response text into events or status leaks
The first fallback detail copied parts of the Jev reply (choice, extra key, model, cut to 64 characters). That still let a hostile reply reach events.jsonl and status, so 54-16 removed every response value from the detail.

**Context:** Truncating foreign text is not sanitising it; keep it out at the source.
**Source:** 54-02-SUMMARY.md, 54-16-SUMMARY.md

---

### Live-proof markers must not contradict the fixture
The first codex no-context run followed the plan's example marker (LIVEPROOF54CODEX.txt), which contradicted the fixture roadmap (`hello.txt`). Codex asked 2 discuss questions, ended Plan without CONTEXT.md, and the advance failed. The rerun, approved by the operator, put the marker in the file's content.

**Context:** A live proof's scripted answers must agree with the fixture it runs on.
**Source:** 54-13-SUMMARY.md

---

### A dry run can hide a refusal
The CLI test written with `start --dry-run` passed with codex's Plan refusal still in place, because the dry run skips the CONTEXT.md check. It was rewritten as a real `start --phase 42 --agent codex --mode supervise --until plan`, which failed RED with the expected message.

**Context:** A test must fail for the intended reason before its fix.
**Source:** 54-13-SUMMARY.md

---

### Test seams beat process-env mutation
The *_report_by variants take the resolver's Result (54-03), and ledger_override_report_by takes the append as a closure (54-07). This made refusal and append-failure paths testable without setting env or racing the log file. The plan's own test, which replaced the log with a directory before the call, would have been refused as an unknown id instead.

**Context:** The global rule forbids env mutation in tests.
**Source:** 54-03-SUMMARY.md, 54-07-SUMMARY.md

---

### Mining coverage was narrower than the plan assumed
Four tracked logs (11r, 21, 36, 39 under .planning/milestones/) use prose formats the 54-04 grammar does not read, so they contribute no entries. The agy review had flagged that the original miner skipped most DISCUSSION-LOG files and led to a replan.

**Context:** Whether to mine them is a scope choice left to 54-11; the bake-off shows unparsed 2 of 232 (devflow) and 1 of 12 (wsx).
**Source:** 54-04-SUMMARY.md, 54-REVIEWS.md, 54-BAKEOFF.md

---

### Hook and close-out friction
The bash guard hook refused `cargo test -p <pkg> --lib` and a subshell closing paren as name filters, so gates ran under `cargo nextest run --no-tests=fail`. cut-pr-branch.sh skipped six Validate-stage quick-fix commits because their scopes do not name the phase; the recut used --include for six SHAs and was filed as #360. #349 (a stale-build refusal followed by a leftover worktree) was bypassed with `devflow discard --phase 54`.

**Context:** Recorded bypasses and exceptions for the phase.
**Source:** 54-05-SUMMARY.md, 54-09-SUMMARY.md, 54-RUN-NOTES.md

---

## Patterns

### Std-only loopback fake for every network test
FakeJev in devflow_core::test_support serves one queued reply per connection and returns a 500 `fake jev: no content-length` for a request without that header. No test calls TypeSafe.

**When to use:** When a feature talks to a paid or external service; reuse the same fake in unit, e2e and fallback tests.
**Source:** 54-01-SUMMARY.md

---

### Pure decision core with a thin CLI
triage.rs holds request building, response parsing, pre_decide and decide; corpus.rs holds mining and precedent selection; the CLI only moves bytes. The run-time call and the measurement tool share the same jev_request and the same `>=` rule (triage::reaches).

**When to use:** So the measured thresholds are the ones that run in production.
**Source:** 54-02-SUMMARY.md, 54-04-SUMMARY.md, 54-11-SUMMARY.md

---

### Fail-safe config read as a table
[triage] is read as a toml::Table and each key resolves alone. Any invalid value escalates or turns triage off with a warning line.

**When to use:** For any config where a bad value must never widen behaviour.
**Source:** 54-02-SUMMARY.md

---

### Write-ahead event before a destructive step
`devflow discard` appends run_discarded before removing anything; a failed append removes nothing.

**When to use:** Any command that deletes state the ledger still needs to explain.
**Source:** 54-07-SUMMARY.md

---

### Pair every control with a mutation or a planted value
Examples: cargo deny rerun with the `subtle` exception removed exits 4 and names subtle; clippy rerun without the dead_code expect exits 101; removing the ran.is_ok() guard fails a_failed_spawn_delivers_nothing; a single-option test first asserts the same scores alone would give Decided.

**When to use:** To show a guard fails for the intended reason.
**Source:** 54-01-SUMMARY.md, 54-07-SUMMARY.md, 54-08-SUMMARY.md, 54-VERIFICATION.md

---

### Gate with one named test per command
Chain `cargo nextest run --no-tests=fail -E 'test(=path::name)'` with &&; a bogus name must exit 4 with `no tests to run`.

**When to use:** In place of filtered `cargo test`, which exits 0 on no match.
**Source:** 54-VERIFICATION.md, 54-01-SUMMARY.md

---

### Sealed, one-line-per-item prompt additions
override_block appends one line per question inside note_block's numbered markers, with answers rendered in Rust debug quoting so an embedded newline cannot fake another line. A launch without overrides renders exactly as before.

**When to use:** When injecting operator-supplied text into an agent prompt.
**Source:** 54-08-SUMMARY.md

---

### Counts-only measurement record
`__triage-score` writes raw data to the user data dir (0700, files 0600), refuses without TYPESAFE_API_KEY before writing or sending, and report.md holds counts and scores only.

**When to use:** When a measurement uses private text that must not enter the repository.
**Source:** 54-11-SUMMARY.md, 54-BAKEOFF.md

---

## Surprises

### Both reviewers' criticals were real and mostly structural
The review found 7 criticals across the two lanes (codex 2, agy 5), including that the miner skipped 34 of 41 DISCUSSION-LOG files, that gate show was unreachable through list_open, and that resume wiring was in the wrong file. The orchestrator checked each critical fix against the replanned 5867bab.

**Impact:** Tier B's single round still forced a substantial replan.
**Source:** 54-REVIEWS.md, 54-RUN-NOTES.md

---

### The first start was refused as a stale build, then blocked by its own worktree
The retry was refused by the phase worktree the failed start left behind. The bypass was `devflow discard --phase 54`, the step the refusal names (#349).

**Impact:** Cost one extra start in the dogfood run.
**Source:** 54-RUN-NOTES.md

---

### The pre-check threshold is low, the option threshold high
The chosen pre-check is 0.37, and 338 of 338 sent questions pass it. The option threshold 0.92 answers 104 questions, 99 in agreement.

**Impact:** The pre-check alone filters almost nothing; the option score does the work. The measured baseline on that answered set rests on only 9 questions.
**Source:** 54-BAKEOFF.md

---

### The corpus is almost all discuss questions from one source type
Of 339 entries, 5 are decision and 333 discuss; 317 come from DISCUSSION-LOG files across seven projects, and the 22 event-log entries all come from devflow.

**Impact:** Event-log precedent exists for only one project.
**Source:** 54-BAKEOFF.md

---

### Antigravity cannot register the MCP tool per launch
`agy --settings` accepts settings.json keys only and rejects mcpServers. Tasks 2-3 of 54-14 were skipped under the plan's not-registered branch, and the orchestrator wrote the SUMMARY.

**Impact:** Criterion 5 for antigravity closes on the refusal branch with follow-up #353.
**Source:** 54-14-SUMMARY.md

---

### A hand-written executor deviation record was lost
54-06's SUMMARY says its deviations are unknown beyond the commits, because the executor's record was lost with a run that did not reach that step.

**Impact:** The deviation list for the plan that wires triage into __ask is incomplete.
**Source:** 54-06-SUMMARY.md

---

### Hook false positives on valid gates
The bash guard misread `cargo test -p devflow-core --lib` and a trailing `)` as name filters in plans 04, 05, 08 and 09, so the plan-level verification commands never ran as written.

**Impact:** Executors substituted nextest each time.
**Source:** 54-04-SUMMARY.md, 54-05-SUMMARY.md, 54-08-SUMMARY.md, 54-09-SUMMARY.md

---

### Container check hit its time bound while passing
The first pinned-container run printed `check.sh: all OK` but the plan's 600 s bound fired first (exit 124). The rerun with 900 s exited 0 in 521 s.

**Impact:** The ring C build makes a cold container run slow; the plan's bound was too tight.
**Source:** 54-01-SUMMARY.md

---
