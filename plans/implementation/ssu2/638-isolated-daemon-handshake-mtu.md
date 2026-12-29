# Plan 638: isolated daemon handshake MTU

Status: in progress, experimental and non-advertised. Depends on Plan 635's
sealed-packet and staging bounds. The operator's public MTU remains 1280.

## Scope

Make the existing controlled loopback MTU qualification reachable through the
daemon's normal configuration parser and bind composition. The optional
`ssu2.qualification_mtu` is an IP packet ceiling for the handshake only,
1280–1500 inclusive, requiring SSU2 hybrid opt-in and exactly one loopback
family. Refuse public bind/dial, private-LAN, advertisement, publication grants,
peer test/relay/introducer roles, external IPv4, NTCP2 composition and floodfill.
The runtime retains the shared bandwidth governor and rejects nonloopback
binds, dials, ingress and staged egress, including when the explicitly selected
ceiling is 1280. Record the true bound family and ceiling in the signed local
handshake RouterInfo with its corresponding KEM list. The existing signature,
address and key checks remain mandatory; no publication or role is earned.
The default configuration remains unchanged and the data, Confirmed and path
validation ceilings remain at the Plan 635 conservative values.

## Qualification

* Parse the omission/default and both range endpoints; refuse out-of-range,
  conflicting profile, bind, role and publication configurations.
* Run the real daemon bind owner on loopback, verify signed records and actual
  endpoints, then establish authenticated version 4/ML-KEM-768 and version
  3/ML-KEM-512 fallback from signed peer hints for IPv4 and IPv6. Require both
  endpoints' negotiated version evidence.
* Refuse synthesized nonloopback ingress and egress addresses without
  contacting the network. Keep existing ordinary configuration, wire and
  publication guards and standard CI intact.

## Deferred public operator MTU

An explicit ceiling, a signed peer's advertised MTU and a successful local
`send_to` do not prove the intervening path admits larger datagrams. The UDP
owner currently does not request OS non-fragmentation or acquire validated
path MTU evidence. A larger public datagram could fragment in IPv4, exceed
IPv6 path capacity, or blackhole a handshake even after local staging passes.
A future plan must implement and qualify a verified family-specific route
MTU policy, non-fragmenting UDP transmission on supported OSes, typed
oversize/send-error lifecycle handling (including retransmits and already
promoted outbound Confirmed), and conservative fallback before commitment.
Unknown routes stay at 1280; no higher value or capability is inferred from
local interface size or peer claims alone. Signed public material must be
derived from the effective verified family policy through every publication
and refresh path, including observed, introducer-only and dual-transport
records. Existing reachability, public-role and advertisement authorities
remain separate. No stock-peer, live-network, supported or production claim.
