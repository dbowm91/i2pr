# ADR 0045 — A public-dial router publishes the address peers observe

**Status:** Accepted (2026-12-08). **Supersedes:** nothing. **Depends on:** ADR 0043
(four permissions; publish is the bound address and does not follow from dial), ADR 0042
(compiled defaults stay off).

## Context

ADR 0043 D2 defines **publish** as permission for the *bound* address to appear in a
RouterInfo this router installs. On this workstation the socket is bound to an RFC1918
address and the operator has set `publish_bound_address = false`, which is the correct
reading of that permission: `192.168.182.143` must not be announced.

Pinned i2pd 2.61.0 (`635b013a612ff47278ef02acf8580a28e10e26c5`) does not publish its
bind address either. `RouterContext::UpdateAddress` copies the address a peer reported
into the RouterInfo host. A later peer test sets status OK (`SetReachable`, direct
address published) or Firewalled (`SetUnreachable`, `published = false`, introducers
cleared, unreachable capability). The first DatabaseStore waits until
`RouterInfo::IsReachableBy` is true, on a 10-second initial timer
(`ROUTER_INFO_INITIAL_PUBLISH_INTERVAL`). Once it is, `Publish` sends the store to the
closest floodfill over an existing session, or opens one when the peer is reachable and
connectivity is not limited, or uses an exploratory tunnel.

The 2026-12-08 public trial did the opposite on two points. The handshake Address block
was compared with the LAN bind, the addresses differed, and the router recorded
`Firewalled` before any peer test. The publication task then dialed its floodfills with
the public-dial grant forced off, so all fifteen targets returned `DeliveryRefused` and
the cycle stopped until the 39-minute interval. The peer pool held the first two
sessions and kept redialing the same later failures.

## Decision

**The address a public peer reports is a candidate external address. It is published
only after a peer test confirms it. It is never the RFC1918 bind, and a mismatch with
that bind is not a firewalled verdict.**

1. **Dial and publish stay separate.** `ssu2.public_dial` authorizes a session to a
   non-loopback peer, including the session that carries a DatabaseStore. It does not
   authorize `publish_bound_address`. The publication task uses the operator's dial
   grant. It does not gain a new permission by doing so.
2. **The bound address is still the only address `publish_bound_address` may install.**
   An RFC1918 or loopback bind stays out of the published record while that key is
   false. ADR 0043 D2 is unchanged for that key.
3. **A globally routable observation against a non-globally-routable bind is a
   candidate, not a contradiction.** The router remembers it and peer-tests it. State
   becomes Firewalled only from the peer-test result that already means firewalled
   (the specification's result table, and i2pd's `eRouterStatusFirewalled`). Two
   addresses in the same scope that disagree remain a contradiction.
4. **A confirmed candidate may appear as the direct SSU2 host.** The record then names
   that observed address and port, with the peer-test and introducer letters i2pd
   writes on a published direct address. `caps` gains no `f`. `router.version` does
   not move. `ssu2.peer_test` stays default-off; a router that has not enabled it
   publishes no observed address.
5. **An unconfirmed router does not burn the 39-minute publish cycle.** While the
   installed record has no publishable direct SSU2 address, the publisher retries on
   the 10-second initial interval and does not walk fifteen floodfills. When the
   record is publishable, the existing cycle applies: closest floodfills, an existing
   session preferred, a dial under the operator's grant otherwise, 1600 ms between
   unanswered batches, fifteen targets, then 39 minutes.
6. **Exploratory tunnels are not invented here.** i2pd's tunnel fallback stays on its
   existing owner. A floodfill this router cannot dial is skipped and the next one is
   asked.
7. **Floodfill stays deferred.** Nothing in this decision advertises `f` or enables
   the floodfill role.

## Consequences

- A NAT host that forwarded its UDP port can publish the address peers actually see,
  which is the address i2pd would publish. A host whose peer test says the port is
  closed publishes no direct host. Introducer acquisition for that firewalled case
  stays on the existing introducer work; this decision does not synthesize introducers.
- Loopback and private-LAN publication of an address the socket actually bound is
  unchanged, and still requires the keys that already gate it.
- Compiled defaults stay off (ADR 0042). Routine CI still opens no public socket.

## What would falsify this decision

Publishing the RFC1918 bind because a peer reported some other address; treating every
NAT mismatch as Firewalled; sending a DatabaseStore with the public-dial grant forced
off while the operator turned that grant on; or adding `f` so a floodfill will accept
the store.
