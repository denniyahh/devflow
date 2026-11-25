# Phase 54: TypeSafe Jev API coverage

Every Jev API capability DevFlow's triage could use, and whether it does. Source: 54-RESEARCH.md "Jev HTTP contract" (docs.typesafe.ai, OpenAPI 0.2.0, read 2026-11-24). The transport is `crates/devflow-cli/src/triage_client.rs` (54-01).

| capability | decision | reason |
|------------|----------|--------|
| `POST /v1/systemone` choice question | INTEGRATE | picks which offered option the operator would choose (D-11, D-24) |
| `POST /v1/systemone` noul question | INTEGRATE | the pre-check: would the operator accept an offered option at all (D-24) |
| several questions in one request | INTEGRATE | D-24: the pre-check and the option score go in one request, sharing one ingestion of `state` |
| `usage` token counts | INTEGRATE | the measurement report adds them up (54-11) |
| versioned model ids | INTEGRATE | the configured model is pinned and compared with the response's `model` (54-02) |
| `POST /v1/systemone` score question | OPT-OUT | triage chooses among offered options (D-11, D-24); a free score has no decision to make |
| `GET /v1/models` | OPT-OUT | the model id is pinned in config and checked against each response's `model` field |
| long-context request header | OPT-OUT | precedents are bounded to fit the default context (54-04); the docs say long context is slower and less accurate |
| `retry-after` on 429/529 | OPT-OUT | one attempt per question, then the operator answers (D-19); a held call does not wait to retry |
