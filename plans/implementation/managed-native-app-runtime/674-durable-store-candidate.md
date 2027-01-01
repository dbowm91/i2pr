# Plan 674 — Scoped DurableStore offline contract

Status: active. Baseline `866094d5d2f5a2018acd2e48a230b1b9d794e41c`.
Operator selected a scoped router-owned DurableStore as the next foundation
for the bundled IRC and Mail applications.

Classification: infrastructure and invariant (offline capability/ownership model).
Authority: GUARDRAILS.md, ADR 0032, ADR 0038, and
docs/architecture/durable-store-candidate.md.

Scope: standalone candidate versioned request/response vocabulary in
i2pr-app-proto and test-only in-memory host model. Verified publisher and AppId
scope, explicit policy generation/instance/owner epoch, candidate new minor
gate, bounded logical records, staged bytes/quota, operation receipt and
deadline/uncertainty model. No live capability enum or service admission,
SDK/runtime/manager wire change, data directory access, credential/key
management, dependency, sandbox grant, public network, or activation.

Acceptance: exact codec roundtrip and malformed/oversized/unknown denial;
old capabilities/minors unchanged; two distinct synthetic principals and
same AppId/different publisher cannot share slots or receipts. Verify exact
session fence, revocation, deadline/abort and committed/lost-reply status,
capacity and non-evicting history. Native tests exercise the candidate codec
and host-only model, not real disk/router/Secured application execution.
Actual scoped storage service, durable storage, encryption, signed dual-app
tests and bundled host adapters require subsequent independent gates.
