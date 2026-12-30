# Plan 655 — Private SAM datagram child profile

Status: active. Stacked on Plan 653 exact
`73e02e82d9544e262194dc506ecda01f18c11e6d`.
Classification: runtime-neutral infrastructure and invariant; no new
application capability, guest service, host networking, or SAM advertisement.

Ordinary SAM 3.3 requires a host UDP PORT for datagram and RAW children.
The private managed datagram service must instead attach I2P children to
the same PRIMARY with typed records and no host address or host UDP port.
This pass introduces a distinct sealed parsed child and registry adapter:
I2P FROM_PORT/TO_PORT/LISTEN_PORT and protocol/style rules remain canonical,
HOST/PORT/HEADER, UDP binding, destination override, duplicate and unknown
fields are refused. Ordinary SAM parser semantics are unchanged.

The new parser is dormant: no dispatcher or daemon path selects it.
The typed registry adapter retains existing PRIMARY identity, listener
collision and count checks and cannot record a host endpoint. Tests prove
ordinary host grammar parity, private no-host datagram17/19/20 and RAW18
styles, explicit forbidden option and duplicate negatives, shared PRIMARY,
port/protocol collision and missing primary. No network, runtime, socket,
dependency, manifest or sandbox changes. Run exact ordinary native CI and
MSRV, existing guards. No capability or protocol minor changes.

Future v1.2 implementation must select this exact parser only under sealed
signed version and separately granted SamDatagram capability, preserve
ordinary STREAM and deny guest host endpoint publication; qualify actual
signed secured apphost with same-generation STREAM + signed17/raw18 data,
raw unauthenticated, cross-owner/grant negatives, and bounded cancellation
before making the service available. No partial route in this pass.
