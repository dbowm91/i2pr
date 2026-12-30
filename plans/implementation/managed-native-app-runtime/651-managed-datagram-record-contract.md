# Plan 651 — Shared managed datagram record contract

Status: active; stacked on qualified Plan 649 source
`c3f8c485940db45907d8f4e392443e71bd9e5c2a`.
Classification: infrastructure and bounded wire invariant, not application
capability qualification. Preserve GUARDRAILS.md, ADR 0032 and ADR 0035.

The private manager's SamDatagram service currently requires the Sam grant;
the guest protocol and offline grant allowlist have no SamDatagram variant.
Changing a guest enum alone cannot establish authority. This pass makes the
existing versioned IDG1/IDR1 record contract available through the
runtime-neutral app protocol and SDK, without granting or opening a service.
Existing manager public types and error mapping remain compatible; the
manager uses the canonical codec rather than a second implementation.

The decoder owns at most one record (64 KiB ceiling), consumes at most one
reply per call, and returns the consumed count. Retain the remainder in the
caller; EOF mid-record and malformed/oversize input fail closed. Exact
request/payload/option/identity limits and signed/raw authentication evidence
remain in the existing contract. Test split/coalesced records, invalid
authentication flag, frame ceiling, and exact frozen private wire bytes.
The existing actual private manager bridge test consumes the shared public
contract and proves rejected missing-primary/child operation; it is not
guest capability, same-destination interoperability, or public I2P evidence.

No host protocol minor bump, new service enum, policy grant, CLI, socket,
thread, dependency, sandbox, manager authority, or support advertisement in
this pass. The next authority increment must negotiate v1.2 explicitly
while retaining existing v1.0/v1.1 behavior; require a separately signed
requested and offline-granted SamDatagram capability (in addition to Sam
when creating PRIMARY sessions); enforce it at appd and daemon gateway,
address manifest range and handshake checks, and exercise actual signed
apphost private same-destination STREAM + signed17/raw18, owner/generation
isolation, negative grants and backpressure. Do not expose the new service
until those gates pass. No public network traffic or publication.

Verify exact ordinary CI and MSRV; all existing guards and private manager
fixtures remain required. Closure requires actual command/job evidence.
