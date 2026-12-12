# ADR 0048 — Either transport may carry participant traffic

**Status:** Accepted (2026-12-08). **Supersedes:** the reading of Plan 553
under which an operator config is forbidden from enabling NTCP2 on the
production network. Plan 553's closure record is not rewritten. The
compiled default remains SSU2-only and NTCP2-disabled. **Narrows:** ADR
0047 item 6, which kept NTCP2 out of the SSU2 SessionConfirmed decision.
That item still holds for the SSU2 handshake record. It does not forbid a
separate NTCP2 listener. **Depends on:** ADR 0042 (compiled defaults stay
off; nothing is advertised), ADR 0045 (a peer-reported host stays a
candidate until a peer test), ADR 0047 (a public SSU2 session names the
external host or no host), Plan 496 (the private-LAN NTCP2 profile names
its RFC1918 bind), Plan 558 (NTCP2 publication machinery exists and the
live composition withholds it).

## Context

Plan 576 showed one public SSU2 session on which a floodfill answered a
RouterInfo lookup. The router that placed that call still publishes no
address of its own until a peer test confirms one, and it still skips
every floodfill whose RouterInfo has NTCP2 and no qualified SSU2
(`skipped_no_ssu2`).

NTCP2 already completes authenticated I2NP on controlled loopback against
pinned i2pd and pinned Java I2P (Plans 456, 459, 461, 467, 469, 475).
Plan 553 recorded that those passes are not a production transport. Plan
558 added the publication builder and left it unwired: the publication
task calls `refresh` with no NTCP2 payload and counts
`withheld_no_bound_socket`. `published_ntcp2_address` copies the socket
it was given. On this host that socket is `192.168.182.143`. ADR 0047
records why a public peer drops a record that names that bind.

The public-trial host forwards TCP `17654` as well as UDP `17654`. The
trial file leaves NTCP2 unset. There is no `transport.ntcp2.external_ipv4`.
The address peers see is the one SSU2 already names: `ssu2.external_ipv4`.

Plan 435 remains the owner of a full two-family qualification against
both pinned routers, in both initiating roles. This ADR does not close
that plan and does not set `advertised = true`.

## Decision

**An explicit operator config may use SSU2 and NTCP2 as ordinary
participant transports. The default stays NTCP2-off and publishes no
NTCP2 address. A published NTCP2 address on a public path names the same
external IPv4 the operator declared for SSU2, or it is withheld.**

1. **The default is unchanged.** A config that does not enable NTCP2
   binds no NTCP2 socket and puts no NTCP2 address in a RouterInfo.
   `router.version` stays `0.9.62`. `specs/support.toml` stays
   unadvertised. `caps` gains no `f`.
2. **The opt-in is the existing NTCP2 block.** `transport.ntcp2.enabled`,
   `qualification_profile = "controlled_loopback"`, `public_dial`, and a
   `listen_port` of at least 1024. That block may sit beside the public
   SSU2 trial keys. It authorizes an outbound dial to a peer whose
   RouterInfo carries a qualified public NTCP2 address. It does not
   authorize publishing the bind.
3. **One external host, two ports.** The host peers see is
   `ssu2.external_ipv4`. NTCP2 does not grow a second address key. The
   NTCP2 port is `transport.ntcp2.listen_port`. When the external host
   is absent, a public-path NTCP2 address is withheld. The private-LAN
   profile still names its RFC1918 bind, because those peers receive
   packets from that address.
4. **`publish_bound_address` stays the only permission to publish a
   bind.** On a public path whose bind is not globally routable, that
   key stays false. Setting it does not put `192.168.182.143` in an
   NTCP2 address.
5. **Each family keeps its own admission.** The SSU2 pool's
   `skipped_no_ssu2` count remains the SSU2 pool's count. An NTCP2 dial
   uses an NTCP2 admission gated on `transport.ntcp2.public_dial`.
6. **Plan 435 is not this decision.** One live exchange on each transport
   is participant evidence. It is not the two-family qualification, and
   it does not promote a support surface.
7. **The peer is on the public I2P network.** Plans 577 and 582 pass
   only when the other router has a globally routable address and the
   packets cross this host's public forward. A loopback peer, a peer on
   `192.168.182.0/24`, and any other RFC1918 peer do not pass. The
   socket stays bound to the address that has the default route. That
   bind is the NAT path. It is not the network under test. The config
   token `qualification_profile = "controlled_loopback"` is the existing
   parse gate that allows `public_dial`. It does not name a loopback
   test. Plan 496's private-LAN profile stays that plan's scope and is
   not evidence for these plans.

## Consequences

- Plans 578–582 implement this decision. Plan 577 remains the SSU2
  publication measurement and does not depend on NTCP2.
- A live NTCP2 proof is manual and operator-authorized. Routine CI does
  not dial the public network.
- Plan 553's closure, Plan 435's blockers, and Plan 496's private-LAN
  profile stay as recorded.

## What would falsify this decision

Enabling NTCP2 in the compiled default; setting `advertised = true` or
`caps=f` so a peer will answer; publishing `192.168.182.143` on the
public path; hardcoding `96.236.59.180`; treating a loopback NTCP2
session, or a private-LAN session, as public-network evidence; or rewriting Plan 553's closure
instead of citing this ADR.
