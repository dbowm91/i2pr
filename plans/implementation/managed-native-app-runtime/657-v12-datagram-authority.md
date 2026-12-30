# Plan 657 — Managed app v1.2 datagram authority

Status: active, stacked on qualified Plan 655 exact
`54ae0fcba4d19dff29412e0b2a8588e42a9460c0`.
Capability + authorization invariant; guarded contained qualification only.

Explicit signed Sam+SamDatagram requests and sealed v1.2 range, both offline
administrator grants, exact session version selection. Legacy SDK default
v1.1, no silent upgrade. Appd filters capability and selects a distinct
private manager SAM control service only when minor2 and both grants hold.
The daemon independently checks both for private datagram control and data.
Only that control profile uses the sealed no-host-endpoint child parser;
ordinary SAM/old guest profiles remain unchanged. No direct guest sockets,
network/process grants, public I2P, admin vocabulary or sandbox change.

Fixture: signed actual apphost processes through production catalog, static
Secured on Linux, both v1.0 and v1.1 retained. Two v1.2 granted apps with
same child/PRIMARY IDs independently register STREAM and signed17/raw18
children sharing their own Destination. A third v1.2 signed app has only Sam
grant and must fail typed open and private child creation. A compile-time
test-only contained echo seam verifies outbound canonical datagram
envelopes, processes a separately generated signed/raw response into the
same isolated destination, and returns through actual private apphost
pipes. No peer transport or live-reachability claim; STREAM child ownership,
not simultaneous STREAM payload delivery, is asserted in this fixture.
Wrong primary rejected, distinct payload per app, exact ports/protocol,
signed sender authenticated, RAW sender zero/unverified, bounded decoder and
oversize rejection, repeat after fresh instance generation. Direct manager
and raw v1.1/v1.2 appd denial tests preserve grant boundaries. Further
cross-owner handle and resource-pressure qualification may be required;
do not merge until exact ordinary and review gates hold.

No merge or publication, no public network; no support inventory promotion.
