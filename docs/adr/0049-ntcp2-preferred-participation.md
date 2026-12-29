# ADR 0049 — NTCP2 is the preferred participant transport

**Status:** Accepted (2026-12-09). **Depends on:** ADR 0048 (an operator
may enable NTCP2 beside SSU2; the compiled default stays NTCP2-off).
**Does not supersede:** ADR 0046 (joining is participation), ADR 0047
(an SSU2 handshake names the external host or no host), or Plan 553's
closure. **Does not wait on:** Plan 577. A confirming SSU2 peer test is
not a precondition for preferring NTCP2.

## Context

Plans 578–582 let one process dial public peers on NTCP2 and on SSU2.
The delivery owner still does the opposite of what the peers we want
to be selected by do. `RouterDelivery::deliver_inner` sends on an
established SSU2 session and uses NTCP2 only when SSU2 reports that it
has no session. The SSU2 peer pool still counts a router with no
qualified SSU2 address as `skipped_no_ssu2`, so an NTCP2-only peer is
never a session that later tunnel builds can use.

Pinned i2pd 2.61.0 and Java I2P 2.13.0 both dial NTCP2 when a
RouterInfo publishes it, and use SSU2 when it does not. A router that
offers only SSU2 is the one those peers try last, fail to reach when
UDP is unusable, and then leave out of tunnel builds. Publishing both
addresses, then sending our own traffic over SSU2 whenever that session
exists, teaches the same peers that the path to us is the one they
already treat as the fallback.

Exploratory tunnels, destination LeaseSet publication, Streaming, and
transit already have local owners (the exploratory build driver, the
destination coordinator, the streaming owner, and the transit owner
behind `[transit] participation`). None of them runs on the public
trial. The trial leaves `netdb.exploration_enabled` unset and transit
participation off. Their live proof has to be a router that is already
operating on the public network. Standing up a second router to force
the exchange is a way to generate traffic the network did not ask for,
and it is not a proof that an ordinary peer will select us.

## Decision

**On the public path, a peer that publishes a qualified NTCP2 address
is reached on NTCP2 first. SSU2 stays the path for a peer with no such
address, and the fallback after NTCP2 has failed. Live interoperability
is traffic with a router that is already on the public network.
Operating another router is not the method.**

1. **NTCP2 first, SSU2 still required.** When the peer has an
   established NTCP2 session, I2NP goes there, including a tunnel build.
   When the peer publishes a qualified public NTCP2 address and no
   NTCP2 session exists yet, the router dials NTCP2 and does not send
   that message on SSU2 for that attempt. SSU2 carries the message when
   the peer has no qualified NTCP2 address, and on a later attempt after
   the NTCP2 dial has failed and the peer also has qualified SSU2.
2. **The SSU2 pool's counter stays the SSU2 pool's counter.**
   `skipped_no_ssu2` is unchanged. The NTCP2 dial loop is what reaches
   the peer that counter skipped.
3. **Both addresses stay published when the operator opted into both.**
   An SSU2-only record is how a peer that prefers NTCP2 decides not to
   use us. The published NTCP2 host remains `ssu2.external_ipv4` and
   `transport.ntcp2.listen_port`. The NAT bind is not that host.
4. **The other router is already operating.** A pass is a public peer
   from the reseeded netdb, or a destination that peer (or some other
   already-operating router) publishes. Loopback, `192.168.182.0/24`,
   and any other non-routable peer do not pass. Launching a second
   i2pr, i2pd, or Java I2P process to play the other side is a stop
   condition for Plans 583–588, not a fallback.
5. **Plan 577 does not gate this.** The SSU2 peer test remains Plan
   577. These plans run while that test is unconfirmed.
6. **Plan 435 is not this decision.** A live exchange with whatever
   router the network already contains is participant evidence. It is
   not the pinned two-family qualification, and it does not set
   `advertised = true` or `caps=f`. `router.version` stays `0.9.62`.
   The compiled default stays NTCP2-off.
7. **Routine CI does not dial the public network.** The live run is
   manual and operator-authorized. A missing trial file fails the run.

## Consequences

- Plan 583 changes the delivery order and is the first plan to execute.
  Plan 584 proves a peer we did not dial can complete NTCP2 and send
  I2NP. Plans 585–587 then run exploratory tunnels, a destination
  LeaseSet, and Streaming over that NTCP2 path. Plan 588 admits one
  unsolicited transit build on NTCP2. Plans 585–588 do not start their
  live runs until the plan they depend on has passed.
- Plan 574 stays the SSU2 join demonstration. This decision does not
  close it.
- Plan 553's closure is not rewritten.

## What would falsify this decision

Making NTCP2 the compiled default; dropping SSU2; setting
`advertised = true` or `caps=f` so a peer will select us; publishing
the NAT bind; hardcoding the operator's public address; treating a
router we started as the other party; or holding Plans 583–588 until
Plan 577 confirms a peer test.
