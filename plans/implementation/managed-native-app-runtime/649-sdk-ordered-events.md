# Plan 649 — Ordered bounded SDK events

Status: active. Baseline `af080b183bfe0b6d37d092a9b896ba7d0373ddee`.
Classification: application infrastructure and lifecycle invariant, not a
new router capability. Depends on closed Plans 408 and 409. Preserve
ADR 0032, GUARDRAILS.md and the managed native application v1.1 contract.

## Defect and ownership

The SDK separates control and data queues; a kind-specific receive may wait
while the other queue accumulates, and the caller cannot recover original
cross-kind order. Its read_exact frame buffers disappear on cancellation.
A cancelled mutation awaiting a reply can leave ambiguous host state.
The SDK alone owns application-side channel framing; the router, manager,
apphost, grants and sandbox remain unchanged.

## Implementation and limits

- Add a typed, one-event-at-a-time dispatch API on the existing caller-owned
  adapter, no runtime/threads or socket. Keep legacy APIs and the default
  feature set; no protocol or dependency edit.
- Retain wire arrival order among pending unconsumed events; correlated
  replies remain consumed by their operations. Enforce the existing 128
  control and 128 data queue caps, protocol frame cap and stream cap.
- Apply host stream lifecycle once; queued data before close/reset is
  delivered in event order. Unknown data and malformed/broken input fail
  closed; no extra grants or owner authority.
- Preserve inbound offset and frame bytes across cancellation; outbound
  staged frame/flush resumption must not replay. Cancelled correlated
  mutations leave the SDK terminal: the owner drops that session/channels,
  without assuming host rollback. No deadline is added.
- Exercise public SDK on the actual private apphost fixture with two SAM
  logical streams and no direct network access. Retain ordinary and secured
  fixture variants and existing guard contracts.

## Verification and stop conditions

Deterministic unit tests must cover idle control, data/control arrival order
across streams, incoming-local-service before data, data before close/reset,
partial header and payload cancellation, partial send and flush cancellation,
cancelled mutation, queue exact capacity and capacity+1, oversized/truncated
frames and unknown data. The private apphost fixture must use the same public
API and prove both SAM HELLOs. No public I2P or privilege escalation.
Run the full AGENTS.md routine floor on the pinned toolchain and MSRV,
including managed app guards, docs and ordinary CI. Record exact head and
actual jobs/results, not skipped or inferred evidence. Closure requires
working tests, all ordinary CI and the SDK/fixture review; no package release,
new support claim, platform sandbox expansion or publication.
