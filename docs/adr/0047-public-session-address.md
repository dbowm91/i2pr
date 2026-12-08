# ADR 0047 — A public session names the address peers see, or no host

**Status:** Accepted (2026-12-08). **Supersedes:** nothing. **Narrows:** the
reading of ADR 0045 under which the only RouterInfo this router may install,
before a peer test, is the record that names the bound socket. That reading
is what SessionConfirmed sends today. **Depends on:** ADR 0045 (a
peer-reported address stays a candidate until a peer test), ADR 0046 (the
10-second wait governs a DatabaseStore of a direct host, not the session),
ADR 0042 (compiled defaults stay off), ADR 0043 D2 (`publish_bound_address`
is the only permission that publishes the bind).

## Context

The public-trial socket binds `192.168.182.143:17654`. UDP `17654` is
forwarded. This host's current public IPv4, read 2026-12-08 from the host
itself, is `96.236.59.180`. Public peers see that source, not the LAN bind.

The RouterInfo in SessionConfirmed is the operator-bind identity. It sets
`host` to the bind address, with `port`, `v=2`, the static key, and the
intro key. The install gate accepts a direct host when it equals the bound
socket, or when it equals a peer-test-confirmed global address. No peer test
has confirmed one, so the record stays `192.168.182.143`. Nothing in the
tree writes `96.236.59.180`.

Pinned i2pd 2.61.0 (`635b013a612ff47278ef02acf8580a28e10e26c5`) rejects that
record before the data phase. `192.168.0.0/16` is a reserved range, reserved
checking defaults on, and a reserved host is not stored as an SSU2 address.
`ProcessSessionConfirmed` then returns false ("Address not found") before
`Established()` and before `SendQuickAck()`. The caller drops the session.
If the host were treated as published anyway, the next check returns false
on "Host mismatch" because the published host is not the packet source.

Pinned Java I2P 2.13.0 (`9134f808337b401e8e53c73734c81fab04280c9d`) does the
same comparison in `InboundEstablishState2.gotRI`. A host equal to the
packet source is accepted. A missing host is accepted when the address
caps name the IP family. A different host is an IP mismatch: the router is
banlisted, the source is blocklisted, and a session destroy is sent. No
`PeerState` is created, so no DatabaseLookup is answered.

i2pd's own record does not name a LAN bind. With a configured external host
and `ssu2.published`, `AddSSU2Address(static, intro, host, port)` publishes
that host, which is the address the peer will see. With no configured host,
`AddSSU2Address(static, intro, port, caps)` publishes no host (`published`
stays false) and still carries the intro key, the port, and the family
caps. Java accepts that missing host. A later peer test may
`SetUnreachable` and clear the direct host.

The 2026-12-08 Plan 574 trial handed a RouterInfo DatabaseLookup to the
first session and retransmitted the same I2NP id at 0, +1, +2, +4, and +8
seconds. No peer answered. The lookup body matches i2pd's direct lookup.
The session never entered the peer's data phase, because SessionConfirmed
named `192.168.182.143`. Our log line `ssu2_outbound_dial_established` is
written when we send SessionConfirmed. It is not the peer's acceptance.

ADR 0045 still holds for an address a peer reports: that address is a
candidate until a peer test confirms it, and a mismatch with the bind is
not Firewalled. It does not say the handshake may name the bind while the
peer test is waiting. On a public path that wait never ends, because the
peer drops the session that would run the test.

## Decision

**On a public-internet socket whose bind is not globally routable, the
RouterInfo in SessionConfirmed names the operator's external IPv4, or it
names no host. It does not name the bind.**

1. **The bind and the address peers see are different facts.** The socket
   stays on the address that has the default route. `publish_bound_address`
   remains the only key that may put that bind in a RouterInfo, and it
   stays false for this trial. Private-LAN qualification still names its
   RFC1918 bind, because those peers receive packets from that address.
   The public-internet path does not reuse that record.
2. **An operator-declared external IPv4 may appear before a peer test.**
   The key is `ssu2.external_ipv4`, default absent, and it is not a
   compiled default flip. The value must be a globally routable IPv4.
   The port is the existing `ssu2.port`, which is the forwarded port. This
   is i2pd's configured `address4` / `host` with `ssu2.published`. For
   this host the trial file will name `96.236.59.180`. The router does
   not hardcode that address. A library test uses a routable literal such
   as `8.8.8.8`, never a documentation range and never this host's
   address.
3. **That declared address is the direct host peers compare to the packet
   source.** It is in the record SessionConfirmed carries, from the first
   handshake. Caps are `B`, plus `C` only while the introducer role is
   live. Unconditional `BC` is refused: the install gate already rejects
   a relay claim the router is not making. A firewalled peer-test result
   removes this direct host. The next SessionConfirmed then uses the
   unpublished form in item 4. A peer-reported address that is not this
   declaration stays a candidate under ADR 0045 and does not replace the
   declared host without a confirming test.
4. **With no declared address, SessionConfirmed carries i2pd's unpublished
   SSU2 address.** That is `AddSSU2Address(static, intro, port, caps)`:
   static key, intro key, port, IPv4 caps, no host, and `published` false.
   Java accepts a missing host when the caps name IPv4, and it requires
   the intro key. The transport parser today rejects a port without a
   host and an intro key without a host. That parser is wrong for this
   form and is changed only far enough to accept it. The existing
   static-and-version-only snapshot is not this form: Java and i2pd both
   drop an SSU2 address that has no intro key.
5. **A DatabaseStore of the declared host is the configured-address
   publish, not a peer-test shortcut.** i2pd publishes a configured host
   before the test and clears it if the test says firewalled. ADR 0045
   item 4 still gates a host that was only reported by a peer. The
   10-second wait still governs a record that has no publishable direct
   host, which is the unpublished form. The RFC1918 bind is still not
   publishable while `publish_bound_address` is false.
6. **Floodfill, NTCP2, and hole punching stay out.** `caps` gains no `f`.
   `router.version` stays `0.9.62`. This host is not firewalled, so hole
   punching is not how this session is established.

## Consequences

- A public peer can accept SessionConfirmed, ACK data, and answer a
  DatabaseLookup. The Plan 574 trial could not, because the record named
  the LAN bind.
- Setting `external_ipv4` to an address the forward does not present is a
  host mismatch and the peer still drops the session. The trial's evidence
  is that mismatch, not a reason to fall back to `192.168.182.143`.
- Loopback publication is unchanged. Compiled defaults stay off.

## What would falsify this decision

Putting `192.168.182.143` in SessionConfirmed on a public dial so a lookup
can be sent; hardcoding `96.236.59.180` in a library; treating a
peer-reported address as published without the peer test ADR 0045
requires; publishing unconditional `BC` or `caps=f` so a peer will stay;
or calling `ssu2_outbound_dial_established` proof that the peer accepted
the RouterInfo.
