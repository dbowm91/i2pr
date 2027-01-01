# Plan 668 — Managed-app signature V2 framing foundation

Status: active. Baseline `483d598126bab163eb6aa4833e2ac2e3ff4270fd`.
Operator authorized the locally owned PQC migration campaign.

Classification: infrastructure and invariant (format/policy foundation only).
Authority: GUARDRAILS.md §3–5, FIPS 204 and
docs/architecture/managed-app-signature-v2.md.

Scope: standalone candidate V2 envelope, domain-separated publisher fingerprint
and transcript, caller-required exact ML-DSA-65 or -87 profile/pin. Bounded
framing, no cryptographic provider, no product verifier/admission integration,
no new Cargo dependency. No V1 trust change, public I2P signature change,
router clock or network policy, sandbox grant, key generation/rotation,
automatic legacy fallback or production migration. Signature bytes remain
explicitly unverified. Document all durable V1 identity consumers and later
migration/rollback requirements; shared eggnet-sign provider qualification is
a separate prerequisite.

Acceptance: independent golden framing/fingerprint/transcript for both final
FIPS 204 sizes; reject wrong profile/pin/version, truncated, oversized, altered
lengths and trailing bytes. Metadata and key mutation change transcript, bounds
enforced. Actual V1 archive/store path rejects mixed V1/V2 and V2-only package
fixtures without allocating installed artifacts, and valid V1 still verifies
and installs. Ordinary native CI covers package tests, existing invariant
guards and secured apphost. No live/public network, no compliance claim.
Record actual CI and scope before closure; provider KAT, versioned manifest,
durable admission trust and rollback are later lanes.
