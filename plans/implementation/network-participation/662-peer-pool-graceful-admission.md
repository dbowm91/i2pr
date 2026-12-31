# Plan 662 — graceful peer-pool batch admission

Status: active, pending deterministic tests and ordinary exact-head CI.

## Defect and scope

The lifecycle controller clears its new-session admission flag before
the graceful drain begins. The outbound peer pool checked the flag only
at its periodic tick. Two peers may be planned before the first async
dial completes; a graceful signal during that wait left the next dial
and post-success participant lookup eligible. The runtime's cancellation
check applies to its own shutdown, not the preceding daemon grace phase.

## Correction and negative control

At the existing sequential batch boundary, check admission and
cancellation before starting each planned dial. Recheck after resolving
the record and after the awaited dial before issuing a new lookup.
Settle each skipped plan as cancelled under the existing planned-dial
counter contract. Preserve already-in-flight success and session
accounting; do not tear down existing sessions, change route selection,
peer history, admission defaults, timer cadence or public-role policy.

Unit fixtures invoke the same batch driver with a deterministic graceful
signal while the first dial is pending, asserting just one dial, zero
post-signal lookup handoffs, exact established/cancelled/admitted counts
and released planned state. The open-gate control asserts both dials and
lookups occur. This is a local scheduling proof, not a synchronized
transport-owner admission guarantee or public I2P qualification.

## Gates

Run the peer-pool unit fixtures and ordinary full CI (Linux/macOS quality,
MSRV, dependency policy and ARM64 compile). No new dependency, lockfile,
socket, task, traffic or support claim is required. Preserve historical
closure records.
