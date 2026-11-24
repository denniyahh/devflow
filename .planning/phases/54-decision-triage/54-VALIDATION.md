---
phase: "54"
slug: "decision-triage"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: draft
nyquist_compliant: false
wave_0_complete: false
created: "2026-11-24"
---

# Phase 54 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.
> The named tests and controls per roadmap criterion are in `54-RESEARCH.md` § "Validation Architecture"; the planner fills the map below from it.

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | cargo test / cargo-nextest (Rust) |
| **Config file** | `.config/nextest.toml` if present; `Cargo.toml` workspace |
| **Quick run command** | `cargo nextest run -p <pkg> --lib --no-tests=fail -E 'test(=module::path::name)'` (`--bin devflow` for the CLI) |
| **Full suite command** | `scripts/check.sh all` |
| **Estimated runtime** | ~600 seconds (full suite) |

---

## Sampling Rate

- **After every task commit:** Run the task's named nextest command(s)
- **After every plan wave:** Run `scripts/check.sh all`
- **Before `/gsd-verify-work`:** Full suite must be green
- **Max feedback latency:** 120 seconds per named test

---

## Per-Task Verification Map

| Task ID | Plan | Wave | Requirement | Threat Ref | Secure Behavior | Test Type | Automated Command | File Exists | Status |
|---------|------|------|-------------|------------|-----------------|-----------|-------------------|-------------|--------|
| (filled by the planner) | | | | | | | | | ⬜ pending |

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

- [ ] Fake Jev HTTP endpoint fixture (no test calls TypeSafe)
- [ ] Synthetic corpus fixtures (no real corpus content is committed; D-05)

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| Scoring Jev on the real local corpus | TRIAGE-01 | Paid API calls on the operator's private corpus | Run the scoring tool and commit only counts and scores |
| codex / antigravity live discuss-route spike | #330, #331 | Paid live agent launches | One launch per agent, plus the CONTEXT.md-present control |

---

## Validation Sign-Off

- [ ] All tasks have `<automated>` verify or Wave 0 dependencies
- [ ] Sampling continuity: no 3 consecutive tasks without automated verify
- [ ] Wave 0 covers all MISSING references
- [ ] No watch-mode flags
- [ ] Feedback latency < 120s
- [ ] `nyquist_compliant: true` set in frontmatter

**Approval:** pending
