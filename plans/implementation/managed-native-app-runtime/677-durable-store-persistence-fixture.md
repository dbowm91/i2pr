# Plan 677 — Offline DurableStore persistence worker fixture

Status: active. Baseline `f995bf1e97be3f924b429755969566f908463c26`.

Classification: infrastructure and invariant (synthetic test-only persistence).
Authority: GUARDRAILS.md, ADR 0032, ADR 0038, Plan 674,
docs/architecture/durable-store-candidate.md.

Scope: extend the existing test-only HostModel with a Linux/macOS private
directory owner, bounded single blocking worker queue, typed internal
commands, exact candidate grant scope and fence, logical quotas and bounded
canonical snapshots. Place the OS-dependent fixture under the crate's
`tests/fixtures`, attached only to the private cfg(test) model through an
explicit test-and-platform gate. Preserve the runtime-neutral source boundary
and the exact existing test-only dependency edge. Keep terminal receipts and committed revisions across
explicit reopen; record only the staged operation ID for restart rollback.
Queued cancellation prevents mutation; interrupted or lost started replies
are Unknown, never automatic replay. Fail closed on invalid/unsafe state,
exclusive-lock conflict, leftover temporary files or write/rename/sync
failure; no automatic recovery. A deterministic post-rename interruption
tests the uncertainty boundary. Add only an existing pinned libc test edge
for platform no-follow/nonblocking flags. No live guest capability, daemon
service, SDK, sandbox, network, production storage, encryption, real data,
credentials or Windows durable support.

Acceptance: exact pinned native tests for distinct publisher scopes with
same AppId, CAS and receipts, restart and newer epoch, stale/revoked grant
denial, bounded queue and cancellation, interrupted atomic snapshot and
post-rename receipt reconciliation, malformed/oversized/path/permissions
refusal. Existing Plan 674 candidate gates and old protocol unchanged.
Actual host adapter confidentiality, AppHost lifecycle, independent SAM pump,
crash durability under real failure and platform-specific production
ownership are later gates.
