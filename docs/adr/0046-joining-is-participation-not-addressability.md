# ADR 0046 — Joining the network is participation, not addressability

**Status:** Accepted (2026-12-08). **Supersedes:** the reading of ADR 0043 R1 and
R2 as the definition of having joined the public I2P network. ADR 0043's tier
table is unchanged. **Narrows:** ADR 0045 item 5, so the 10-second wait governs
publishing a direct host and does not govern holding sessions or sending other
I2NP. **Depends on:** ADR 0043 (the reach ladder), ADR 0045 (the direct host is
the confirmed observation), ADR 0042 (compiled defaults stay off).

## Context

Plans 571 and 572, and the assessment of the 2026-12-08 public trial, treated
four facts as the join:

- a confirmed globally routable address;
- a DatabaseStore of this router's own record;
- a DatabaseLookup correlated to this router's own RouterInfo;
- a peer `DeliveryStatus` for that record.

A missing peer-test verdict, and an empty session table after graceful
shutdown, were treated the same way.

That is the addressability ladder, not membership. Pinned i2pd 2.61.0
(`635b013a612ff47278ef02acf8580a28e10e26c5`) establishes sessions and runs its
netdb before `RouterInfo::IsReachableBy` is true. `Publish` waits on that
predicate, on a 10-second timer. `eRouterStatusOK` and `eRouterStatusFirewalled`
are both statuses of a router that is already up; the peer test chooses which
one, and Firewalled clears the published direct host. Java I2P's operator
status uses the same split: OK and Firewalled are connected, Testing is the
reachability check, and Disconnected is the state that is not on the network.

A firewalled router is a participant. It holds sessions, looks up other
routers, and builds tunnels. It does not need a confirmed public address, a
store of its own record, or a `DeliveryStatus` before those are true.

## Decision

**Membership and reachability are different facts. The goal is to demonstrate
that this router has joined the public network. None of the addressability
proofs below is a condition of that demonstration.**

A router has **joined** when, on an authorized public run, and before shutdown
is requested, all three hold:

1. It holds a netdb of public routers, from reseed or from disk, at or above
   the existing sparsity floor.
2. It holds a live SSU2 session to a router taken from that netdb.
3. It sends ordinary participant I2NP on that session: a DatabaseLookup of
   some other router's record, a DatabaseStore, or a tunnel-build message.
   The message is not required to name this router.

The following do **not** decide membership, and a demonstration that lacks
every one of them still passes:

- no confirmed globally routable address;
- no DatabaseStore of this router's own record;
- no DatabaseLookup correlated to this router's own RouterInfo;
- no peer `DeliveryStatus`;
- no peer-test verdict;
- no sessions left after graceful shutdown.

ADR 0043 R1 remains "a real session to a public peer." Plan 571's correlated
self-lookup stays that plan's measurement. It is not the join. ADR 0043 R2
remains addressability, evidenced by a peer `DeliveryStatus`. Plan 572 stays
that measurement. It is not the join, and it does not block the demonstration.
R3 and `caps=f` stay where they are.

ADR 0045 still refuses to publish the RFC1918 bind, and still publishes a
direct host only after a peer test confirms it. That wait must not stop (2)
or (3). A router that is still Testing, or that has been classified
Firewalled, continues to hold sessions and to send the I2NP in (3).

Compiled defaults stay off. `router.version` stays `0.9.62`. Nothing in this
decision advertises a capability.

## Consequences

- Plan 574 owns the demonstration. Plans 571 and 572 keep their blocked
  closures. Those records are not rewritten, and their oracles are not
  relaxed into a join.
- The 2026-12-08 corrected trial showed (1) and four SSU2 establishments. It
  did not show (3). It is not a pass of this decision.
- Shutdown is still required to drain sessions. An empty table at
  `router shutdown cleanly` is the shutdown contract, not a failed join.

## What would falsify this decision

Calling a router joined when it has no session to a router from its netdb, or
when that session never carries participant I2NP, while the process is still
up. Treating OK versus Firewalled as the membership test. Publishing the
RFC1918 bind so that a store can be sent before a direct host exists.
