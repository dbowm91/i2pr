# Plan 648 — current Java NTCP2 contained qualification

## Frozen source and reason

Independent historical Plan639 run 52637441384 at 991dfdf83899d16b7583e1808418988393ad2e66
remains failed (all four complete profiles). Java 2.13.0 classical and hybrid
controlled lookup submission/correlation each reached 1/1 after Plan645;
classical phase2 reused an inbound link and hybrid phase1 failed before
authenticated request-body completion. Both i2pd profiles lacked outbound
completion; the hybrid profile recorded two authenticated ML-KEM-768 inbound
links and one classical inbound link, failing its strict expected-only gate.

Java 2.13.0 pinned commit 9134f808337b401e8e53c73734c81fab04280c9d,
`router/java/src/net/i2p/router/transport/ntcp/OutboundNTCP2State.java`
lines 55–60, 130–134, 268, 294–302 and 319–331: hybrid Noise and buffer
chosen, but fixed 64-byte classical message sizes used for options,
padding and transmission/read. The stock sends 64–127 bytes; I2PR
requires 1264 bytes before padding (32 + 1184 + 16 + 32; see
`crates/i2pr-transport-ntcp2/src/constants.rs`,
`MIN_HYBRID_SESSION_REQUEST_LENGTH`, state-machine AwaitHybridRequestBody).
That explains the observed EOF as a source-supported reference-side
defect inference. No responder framing/authentication relaxation.

Official Java 2.14.1, released 2026-11-04, annotated tag
1e85daffd1d5ab4add91a0fc7af30525dcca2808 -> commit
a1c317c73c9cbd0b25c210dd5bd7b6baa71197c7. The exact release history
lists [GH #180](https://github.com/i2p/i2p.i2p/pull/180),
the outbound PQ correction. The exact tagged source diff uses
version-specific lengths, correct option/padding offsets, and version-specific
SessionCreated read length (1168 bytes for hybrid). This is source evidence,
not a runtime interoperability result.

## Lane and acceptance

New named-branch push-only workflow, independent of historical #68.
Both ancestors must be present; product/build files must byte-match exact
Plan645 head 6921f0e9c5eee7342ba530d38ec62f8a360dd1da. Only listed
test/plan/tooling paths may differ from historical #68. Official annotated
tag and clean source checkout verified; build and jar-version checks
before protected execution. The existing pinned Debian base/signed
snapshot, Rust checksums and stock build procedure remain. Use only existing
native Docker network-none confinement, nonroot UID/GID, all capabilities
dropped, no-new-privileges, no mounts or host namespaces, actual same-container
route and loopback preflight, no reseed or public contact. No fallback.

Current-reference phase1 retains stock StoreJob, signed peer admission,
inbound negotiated group and product store/probe correlation. Phase2
uses separate fresh signed stock and candidate identities, independent private
directories and distinct loopback ports. Never seed the phase2 stock peer
with the new candidate; seed only its independently signed RI into the
candidate's regular cache. Await normal stock lookup admission; require
signed fresh candidate floodfill and explicit PQ profile. Require a real
route miss, outbound promoted exact group, controlled lookup submit and
correlation on that same outbound generation. No reuse of an inbound
session, remote count, generic lookup, or synthetic receipt accepted. Both
gates retain original product requirements and strict expected-only
negotiated key agreement. Separate phase counters cannot credit prior phase.
Historical default and reference pins remain intact; no stock sources patched.

Static tests cover explicit reference selection, isolated phase config and
actual matching outbound generation receipts with negative controls. One
current-reference contained run, both classical and hybrid. No claim of
success until exact remote evidence; no unchanged rerun. No product code,
support, config defaults, wire, dependency, advertisement, merge,
publication, or live-network authority change.
