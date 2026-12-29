# Plan 641 — controlled dual NTCP2 hybrid RouterInfo

## Outcome
Carry the already opted-in local NTCP2 responder's hybrid ML-KEM-768 policy
into the signed dual-loopback RouterInfo used by controlled floodfill and
handshake composition. No new public advertisement, authority, default,
scope or support claim. The public/private-LAN publication paths remain
unchanged.

## Evidence and exact baseline
Plan634 exact #63 head `71bfed77ca51f68d0c41173b2c8a6e091efc3a1a`.
Plan639 corrected independent run
[52625965330](https://github.com/dbowm91/i2pr/actions/runs/52625965330)
proved stock signed peer-cache bootstrap and verified no-network containment
for all four profiles. Both hybrid profiles stopped because the I2PR-signed
NTCP2 address omitted `pq=4` even with `pq_hybrid_enabled=true`.
Source: runtime configuration receives the flag, but
`register_ntcp2_service` called the dual-loopback signer with only
endpoint/key/network tuples. The scoped signer emitted only host, port, v,
s, i. Floodfill activation faithfully re-signed the same addresses, so the
missing hint survived into the candidate record. This is an actual
advertisement mismatch; not yet evidence about hybrid stock handshakes.

Both classical rows made authentic product progress but remain incomplete:
Java had completed classical inbound/outbound agreement, accepted
DatabaseStore and correlated reply token; the dedicated initiator lookup
did not submit/correlate. i2pd had classical inbound and four product
stores/responses with four reply-token confirmations, but no outbound
promotion or dedicated lookup correlation. Those issues are separate
from this signer correction.

## Change and guardrails
- Pass the live configured runtime hybrid policy to a controlled-only
  signer. The existing public helper signatures still default to the
  classical record shape; no implicit enablement.
- Emit `pq=4` only on the NTCP2 mapping, not the SSU2 mapping. The
  signer rejects hybrid policy outside the explicit loopback scope;
  existing port, family, identity-binding, signature and address checks
  remain. No `f`, `R`, bandwidth, or public reachability capability
  arises from this flag. The separate opaque controlled role permit
  remains mandatory for adding `caps=f`.
- Existing role, publication, dial, routing and qualification gates are
  unchanged. No lookup-owner arbitration or containment change here.

## Acceptance
Pinned Rust1.95.0 plus the repository's daemon fixture floor. Run the
focused `controlled_dual_transport_router_info_binds_both_live_loopback_keys`
daemon unit test and `ntcp2_posture_boundary` integration guard. The first
uses real local identity/key stores and signature verification for explicit
false/true policy and the actual controlled dual address/opaque permit
re-sign path, proves both addresses unchanged and only the opt-in NTCP2
record carries `pq=4`; requires wildcard and outside-loopback hybrid
requests to fail. The guard's original endpoint/role/posture checks and
inverted probes are retained, with added probes for policy propagation and
scope. Run formatting, exact planning/tooling checks and ordinary native CI.
Independent scope remains blocked until a subsequent distinct contained
stock run exercises actual authenticated hybrid/classical key agreement and
required product effects in both directions. No public network use.

## Local verification
Verified official Rust 1.95.0 compiler/std/Cargo/rustfmt component
checksums; completed the required app fixture/host/manager build,
static fixture copy and ordinary fixture rebuild. Linux focused daemon
unit regression 1/1 and NTCP2 posture boundary 28/28 passed. Whole
workspace rustfmt check passed. Global plan-number uniqueness, tooling
inventory and whitespace checks passed; no historical digest pin names
the original blobs of the changed daemon files. Ordinary remote CI and
fresh isolated stock interoperation remain pending.
