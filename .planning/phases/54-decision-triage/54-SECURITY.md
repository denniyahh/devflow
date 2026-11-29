---
phase: "54"
slug: "decision-triage"
status: verified
# threats_open = count of OPEN threats at or above workflow.security_block_on severity (the blocking gate)
threats_open: 0
asvs_level: 1
created: "2026-11-27"
---

# Phase 54 — Security

> Per-phase security contract: threat register, accepted risks, and audit trail.

---

## Trust Boundaries

| Boundary | Description | Data Crossing |
|----------|-------------|---------------|
| devflow → TypeSafe Jev endpoint | scoring request over HTTPS to an allowlisted host (or loopback), no proxy, no redirects | API key, question text, operator precedents |
| Jev response → triage decision | the reply decides an answer only when it is well formed and above both thresholds | untrusted model output |
| agent → `devflow_ask` / `DEVFLOW_ANSWERED_BY` | agent-supplied question, options and provenance marker | untrusted agent text |
| operator corpus → precedents / measurement | only operator answers and overrides become labels; one project root at run time | operator answers |
| ledger / status / fallback detail → operator terminal | text is printed through a control-character filter; details carry no response values | untrusted text |
| override → next launch prompt | the operator's override is fenced with markers the text does not contain | operator text |
| devflow.toml `[triage]` → triage enablement | malformed values disable auto-decision | operator config |
| scratch spikes (54-12, 54-13, 54-14) → operator's live install | separate install roots, deleted by recorded path | install root |
| test process → real TypeSafe | tests scrub `TYPESAFE_*` and proxy variables from every child | dev key |

---

## Threat Register

| Threat ID | Category | Component | Severity | Disposition | Mitigation | Status |
|-----------|----------|-----------|----------|-------------|------------|--------|
| T-54-01 | Information disclosure | `TransportFailure` / `JevEndpoint` Debug | high | mitigate | `triage_client.rs:42-67`, `:178-195` key redacted, fixed failure text, bodies dropped | closed |
| T-54-02 | Information disclosure | `TYPESAFE_BASE_URL` host/scheme | high | mitigate | `triage_client.rs:127-143` parsed-URI allowlist, `@` refused; rustls | closed |
| T-54-03 | Denial of service | slow endpoint | low | mitigate | `triage_client.rs:161` global timeout, one attempt | closed |
| T-54-SC (54-01) | Tampering | ureq/rustls/ring/webpki-roots/subtle/untrusted | high | mitigate | legitimacy approval before `cargo add`; `deny.toml:108-112`; deny negative control; `Cargo.lock` tracked | closed |
| T-54-04 | Tampering | question text steering Jev | medium | mitigate | `triage.rs:452-457`, `:488-519`, `:567-587`, `:600-602`; WR-04 recommendation stripped `:267-275`, `:347-363` | closed |
| T-54-05 | Elevation of privilege | malformed `[triage]` value | high | mitigate | `config.rs:598-608`, `:654-657`, `:667-690` invalid value → escalate-all | closed |
| T-54-06 | Tampering | `recommended` reaching Jev | low | mitigate | `triage.rs:267-292`, `:303-306`, `:426-428` | closed |
| T-54-31 | Tampering | malformed or partial Jev success | high | mitigate | `triage.rs:472-528` type, exact ids, sum and range checks | closed |
| T-54-32 | Repudiation | outcome acknowledged after its log line was lost | high | mitigate | `events.rs:43-50` `try_emit` | closed |
| T-54-07 | Spoofing | `DEVFLOW_ANSWERED_BY=triage:*` | high | mitigate | `commands.rs:4024-4029` refused before any write | closed |
| T-54-08 | Repudiation | agent omits the marker | medium | accept | see Accepted Risks Log | closed |
| T-54-09 | Information disclosure | other projects' answers sent at run time | high | mitigate | `corpus.rs:860-867` one root | closed |
| T-54-10 | Tampering | agent or triage answers poisoning precedents | high | mitigate | `corpus.rs:167-198`, `:227`, `:260-263`; WR-05 first resolution kept, closed-first unanswered `:224-238` | closed |
| T-54-11 | Tampering | control characters in ledger text | low | mitigate | `history.rs:260-267` via `gates.rs:1997-2008`; option ids refused `question.rs:257` (question text, labels and descriptions are filtered at print, not refused at intake) | closed |
| T-54-12 | Elevation of privilege | triage answering blocking-human | high | mitigate | `ask_server.rs:1353`; `triage.rs:600-602` | closed |
| T-54-13 | Information disclosure | test reaching real TypeSafe with dev key | high | mitigate | `tests/common/mod.rs:579-583`, `:700-707` | closed |
| T-54-14 | Repudiation | transcript crediting the operator | medium | mitigate | `ask_server.rs:926-933`, `:1325`, `:1337` | closed |
| T-54-33 | Elevation of privilege | late Jev answer deciding an ended question | high | mitigate | `ask_server.rs:776-782`, `:1358-1371` | closed |
| T-54-34 | Repudiation | decision returned without a record | high | mitigate | `ask_server.rs:785-797`, `:1307-1341` | closed |
| T-54-15 | Tampering | override of unknown/open/closed/discarded question | medium | mitigate | `commands.rs:5409-5421`, `:5509-5520` before `record` | closed |
| T-54-16 | Repudiation | agent override used as a label | medium | mitigate | `commands.rs:5401-5407`; `corpus.rs:227` | closed |
| T-54-35 | Repudiation | override or discard without a record | high | mitigate | `commands.rs:5368`, `:5442-5448`, `:2255-2291` | closed |
| T-54-17 | Tampering | text closing its prompt block | medium | mitigate | `prompt.rs:296-345`; `pipeline_launch.rs:196` | closed |
| T-54-18 | Information disclosure | key or precedent in fallback detail or status | high | mitigate | `triage_client.rs:84-95`; `ask_server.rs:1386-1391` | closed |
| T-54-19 | Repudiation | silent escalate-all | medium | mitigate | `ask_server.rs:1262-1275`; `commands.rs:3506-3530` | closed |
| T-54-20 | Tampering | `--no-triage` silently doing nothing | low | mitigate | `commands.rs:404`, `:794-801` | closed |
| T-54-21 | Information disclosure | raw corpus world-readable or inside a repo | high | mitigate | `triage_score.rs:42-45`, `:197-233` 0700/0600, default outside repos (an explicit `DEVFLOW_DATA_DIR` inside a repo is not refused) | closed |
| T-54-22 | Tampering | leave-one-out leakage | medium | mitigate | `triage_score.rs:305-306`; `corpus.rs:257-259` | closed |
| T-54-36 | Elevation of privilege | threshold below every measured score | high | mitigate | `corpus.rs:991`, `:1046-1055`, `:1111-1118` | closed |
| T-54-23 | Information disclosure | corpus text in 54-BAKEOFF.md | high | mitigate | `54-BAKEOFF.md` holds counts, scores and project names only | closed |
| T-54-24 | Tampering | unmeasured shipped default | medium | mitigate | `triage.rs:28-40` match `54-BAKEOFF.md:83-86`, pinned by test | closed |
| T-54-25 | Information disclosure | key in codex argv or config | high | mitigate | `agents/codex.rs:126-128` names only | closed |
| T-54-26 | Tampering | 54-13 spike touching the live run or installed devflow | high | mitigate | `54-13-SUMMARY.md:58-59`, `:81-82` separate root, deleted | closed |
| T-54-27 | Repudiation | spike passing without the channel working | medium | mitigate | `54-13-SUMMARY.md:63-72` marker and control | closed |
| T-54-28 | Tampering | `--settings` persisting into mcp_config.json | medium | mitigate | `54-14-SUMMARY.md:42` sha256 unchanged | closed |
| T-54-29 | Tampering | 54-14 spike touching the live run or installed devflow | high | mitigate | `54-14-SUMMARY.md:41`, `:47` | closed |
| T-54-30 | Information disclosure | `--settings` JSON on argv | low | accept | see Accepted Risks Log | closed |
| T-54-37 | Information disclosure | environment proxy carrying the Jev call | high | mitigate | `triage_client.rs:163` `.proxy(None)` | closed |
| T-54-38 | Spoofing | 3xx `Location` host supplying the reply | medium | mitigate | `triage_client.rs:164` `.max_redirects(0)` | closed |
| T-54-39 | Denial of service | proxy-only network fails every call | low | accept | see Accepted Risks Log | closed |
| T-54-40 | Information disclosure | response values echoed into parse details | high | mitigate | `triage.rs:436-563` path plus fixed problem only | closed |
| T-54-41 | Tampering | terminal escape via `status` `triage_line` | medium | mitigate | T-54-40; `commands.rs:3518-3521` | closed |
| T-54-42 | Tampering | config model id or option id in a detail | low | accept | see Accepted Risks Log | closed |
| T-54-SC (54-02…16) | Tampering | package installs | low | accept | see Accepted Risks Log | closed |

*Status: open · closed · open — below high threshold (non-blocking)*
*Severity: critical > high > medium > low — only open threats at or above workflow.security_block_on count toward threats_open*
*Disposition: mitigate (implementation required) · accept (documented risk) · transfer (third-party)*

---

## Accepted Risks Log

| Risk ID | Threat Ref | Rationale | Accepted By | Date |
|---------|------------|-----------|-------------|------|
| AR-54-01 | T-54-08 | The marker is cooperative and documented as such in OPERATIONS.md; D-23 excludes the historical runs where this happened; no trust boundary separates an agent shell from the operator's. | plan 54-03 threat model | recorded 2026-11-27 |
| AR-54-02 | T-54-30 | The JSON holds the exe path and `__ask` arguments only, the same values codex's `-c` overrides already carry; no secret. | plan 54-14 threat model | recorded 2026-11-27 |
| AR-54-03 | T-54-39 | Accepted by the operator (`devflow_ask` option `all`); fails closed: each question falls back as `unreachable` to the operator, counted in `status` (D-19); documented in OPERATIONS.md. | operator (devflow_ask, per plan 54-15 threat model) | recorded 2026-11-27 |
| AR-54-04 | T-54-42 | The operator writes devflow.toml; option ids are bounded to 64 characters and refuse control characters in question.rs. | plan 54-16 threat model | recorded 2026-11-27 |
| AR-54-05 | T-54-SC (54-02…16) | No registry package installed or added by these plans; plan 12 installs into a scratch root, never over the installed devflow. | plan threat models | recorded 2026-11-27 |

*Accepted risks do not resurface in future audit runs.*

---

## Security Audit Trail

| Audit Date | Threats Total | Closed | Open | Run By |
|------------|---------------|--------|------|--------|
| 2026-11-27 | 44 | 44 | 0 | gsd-security-auditor (ASVS L1 presence check; named tests located, not run by the auditor) |

---

## Sign-Off

- [x] All threats have a disposition (mitigate / accept / transfer)
- [x] Accepted risks documented in Accepted Risks Log
- [x] `threats_open: 0` confirmed
- [x] `status: verified` set in frontmatter

**Approval:** verified 2026-11-27
