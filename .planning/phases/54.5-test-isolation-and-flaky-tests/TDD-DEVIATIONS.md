---
deviations:
  - plan: "54.5-05"
    violation: "missing:RED"
    reason: "RED was shown by the nextest leak-timeout result=fail gate config (f8e156d) failing the container gate on the leaking tests, not by a test(...) commit; the fix(54.5-05) commits reaped them. Accepted via devflow_ask 18eaa5d756d363c9, answered_by auto:jev."
    accepted_by: "Dennis Kim"
    accepted_at: "2026-12-06T11:14:17Z"
  - plan: "54.5-12"
    violation: "missing:RED,GREEN"
    reason: "Verdict-only plan: #354, #310 and #265 did not reproduce in the before-fix campaign, so under D-17 no code changed and there was no behaviour to drive with a test. Accepted via devflow_ask 18eaa5d756d363c9, answered_by auto:jev."
    accepted_by: "Dennis Kim"
    accepted_at: "2026-12-06T11:14:17Z"
---

# Phase 54.5 — TDD gate deviations

Recorded through the execute-phase --force-mvp-gate path after the operator-channel decision above.
