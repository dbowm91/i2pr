# Production-readiness gap review — 2026-12-05

**Status:** prose diagnostic, lowest authority. It changes no claim, no gate and
no advertisement. It supersedes the parts of
`plans/diagnostics/2026-11-14-path-to-live-network.md` that the tree has since
outgrown, and it is written against commit `e6b3698b`.

## 1. Method

Every statement below is either a source fact located by path and symbol in this
tree, or a measurement quoted from a closure record and marked as such. No
live-network run was made for this review; the Plan 550 LAN measurement is cited,
not repeated. Where the tree and an older document disagree, the tree wins and
the disagreement is recorded.

Counts at `e6b3698b`: **59** closed plans, **3** registered (546, 548, 549),
**16** blocked, **137** support surfaces of which **0** are `advertised = true`.

## 2. The default posture is "everything off"

This is deliberate and it is the first thing a production decision has to
change, because a default-config router is not a network participant at all.

| Setting | Default | Source |
| --- | --- | --- |
| `[ssu2]` enabled | `false` | `crates/i2pr-daemon/src/config.rs:1425` |
| `[ntcp2]` enabled | `false` | `config.rs:1086` |
| `[reseed]` enabled | `false` | `config.rs:1195` |
| `[reseed]` sources | empty | `config.rs:309` |
| `[netdb]` exploration_enabled | `false` | `config.rs:1174` |
| `[sam]` / `[i2cp]` / `[i2pcontrol]` | `false` | `config.rs:1278`, `:1328`, `:1386` |
| `[service_tunnels]` | `false` | `config.rs:1554` |
| `[console]` | `false` | `config.rs:1223` |

`ssu2.peer_test` is likewise default-off; Plan 550 put the three-party test
behind it rather than turning it on.

## 3. What has changed since the 2026-11-14 diagnostic

That document's headline gap was **G1, "the router cannot look anything up"**,
based on `LookupKind::RouterInfo` appearing nowhere in
`crates/i2pr-daemon/src/lib.rs`. The narrow observation was true; the conclusion
is no longer. The lookup machinery lives in other modules and the daemon drives
it:

- `crates/i2pr-daemon/src/lib.rs:965` constructs `NetDbParticipation` and
  registers it as a runtime service.
- `lib.rs:2136-2192` is a live drive loop: it resolves a pending peer through a
  known floodfill (`begin_peer_resolution`) and, when
  `netdb.exploration_enabled` is set, starts an exploratory
  `DatabaseLookup` (`begin_exploration`).
- `crates/i2pr-daemon/src/netdb_seam.rs:407` performs `LookupKind::LeaseSet2`
  lookups, `:714` `RouterInfo`, `:841` `Exploratory`.

So the router **can** resolve peers, explore, and fetch a LeaseSet2. What it
still cannot do is the third, narrow thing: a targeted RouterInfo lookup
(`RoutingTableConsumer::begin_lookup`,
`crates/i2pr-daemon/src/netdb_participation.rs:2797`) has **only test
callers**. That is a gap in a consumer, not in the machinery.

The other change is Plan 550, now closed: corroboration class 1
(`AuthenticatedPeerObservedExternalAddress`) has a production producer. On the
three-host LAN, 12 of 13 exchanges completed `DirectReachabilityConfirmed` and
the supporting class count reached four
(`plans/closure/network-participation/550-status.md`).

## 4. Remaining blockers

Ordered by dependency, not by severity. Each names what is missing and who owns
it; an item is a blocker, not polish.

### B1 — no bootstrap

**Missing:** a router with the shipped defaults has no peers and no source of
peers. Reseed is off, its source list is empty, and no trust anchor ships.
**Evidence:** `config.rs:1195`, `:309`; `docs/architecture/overview.md` §6
records the reseed pipeline and SU3 trust set as existing machinery.
**Consequence:** measured directly in Plan 550's lab: `examined=0` and no
session formed until peer records were copied into `netdb/routers/` out of band
(`550-status.md`, Limitations). A production build must ship anchors and enable
reseed, or document an operator bootstrap as mandatory.
**Owner:** unregistered. This is the largest single gap for joining a live
network.

### B2 — publication has no dependable target

**Missing:** on a network that holds no floodfill advertisement, every cycle
refuses. Measured on the LAN: 3 cycles per host, 0 published
(`plans/diagnostics/2026-11-14-path-to-live-network.md`, G2).
**Evidence:** Plan 548 is **registered, not implemented**
(`plans/registry.md`); `publication_targets_excluding` →
`select_version_gated_floodfills` reads only the publisher's own NetDB, and the
out-of-band export is written at startup, before the floodfill gate runs.
**Consequence:** the first end-to-end proof that "the network holds our record"
is still absent. With B1 closed this becomes measurable on a live network; on an
isolated network it stays Plan 548's problem.
**Owner:** Plan 548.

### B3 — reachability is produced but not yet durable or diagnosable

**Missing:** (a) a role that holds across observation TTLs; (b) a reachability
snapshot that names *which* corroboration class lapsed.
**Evidence:** after Plan 550, the floodfill host still withdrew **19 times in 95
minutes**, every time with `[AddressUnqualified, ReachabilityUnconfirmed]` —
the pair `evaluate_normal_eligibility` emits when
`readiness.material` is `None` on the evaluating tick
(`crates/i2pr-daemon/src/floodfill.rs:1040`; `550-status.md`, Acceptance).
The tracker exposes no class composition, so the class is not nameable from the
tree — Plan 547's Medium finding, still open.
**Consequence:** the floodfill role is not stable, and the next person to debug
it starts without the data that would settle it.
**Owner:** Plan 549 is still `registered` with no closure record; the
observability half sits on the ssu2 roadmap's reachability-observability item.

### B4 — NTCP2 is not interoperable

**Missing:** router-to-router NTCP2 against a stock peer.
**Evidence:** `config.rs:1086` (default off); `specs/CONFORMANCE.md:3113-3114`
scores NTCP2 initiator and responder interop as **pending** with
"family duplicate"; `CONFORMANCE.md:1031-1041` records that Plan 101 refused
every NTCP2 activation outside the explicit private-LAN qualification profile.
The historical development result is `protocol-defect-localized` at
`noise_authenticated` (Plans 099/100).
**Consequence:** the router is SSU2-only in practice. Every peer that is
TCP-only, or whose UDP path is blocked, is unreachable, and no RouterInfo
address for NTCP2 can be published without advertising an unqualified surface.
**Owner:** `plans/subsystems/ntcp2-transport-roadmap.md`; the defect needs its
own plan-of-record to close or an explicit decision to ship SSU2-only.

### B5 — NAT: the relay requester side is missing

**Missing:** the SSU2 relay **requester** in the live path. The introducer side
and the `note_relay_firewalled` recorder exist; the producer that would drive
them does not.
**Evidence:** `2026-11-14-path-to-live-network.md`, G7.
**Consequence:** a host behind NAT can be contradicted by a peer test — which is
what makes `publish_bound_address` safe — but it cannot *learn* its external
address and use introducers. Most real deployments are behind NAT, so this is a
production blocker for the deployment class that matters most.
**Owner:** unregistered.

### B6 — transit and the local OBEP consumer

**Missing:** proven delivery to a peer for M11 transit; a LOCAL OBEP consumer.
**Evidence:** `docs/architecture/overview.md` §6 — public transit remains
disabled, non-advertised and unclaimed, "the build's *delivery* to a peer is
still unproven, and the LOCAL OBEP consumer does not exist".
**Consequence:** an opted-in router can relay and account, but the router cannot
terminate its own clients' outbound tunnels locally. That caps what a
"production server" can actually serve.
**Owner:** `plans/subsystems/transit-tunnels-roadmap.md`.

### B7 — client services are loopback-only, off by default, non-advertised

**Missing:** a non-loopback SAM/I2CP posture with an authentication design.
**Evidence:** the defaults in §2; `AGENTS.md` requires explicit configuration
*and* an auth design before any non-loopback bind.
**Consequence:** the router is a participant, not a server for applications. A
production claim needs at least one documented, authenticated remote client
surface — and the console stays read-only by design (`LocalConsolePrincipal`
allow-set), which is correct but does not substitute for it.
**Owner:** `plans/subsystems/sam-roadmap.md`, `i2cp-roadmap.md`.

### B8 — no stock-peer or hostile-load qualification

**Missing:** any measurement against a stock peer, and any adversarial-load run.
**Evidence:** 16 plans are `blocked`, most on an authorized host pair or a
public-network presence (455, 457-458, 462-466, 470-474, 476, 493-494). The
diagnostic's G9 records that bounded queues and drop categories exist and are
counted, but were never measured under attack; `QUALIFICATION-GATES.md` §3 (ban
surface) has never been exercised against a real network.
**Consequence:** the cooperative three-host LAN is the only environment this
router has been measured in.
**Owner:** Plan 493 and the blocked external lanes; environment-blocked.

### B9 — release engineering and supply chain

**Missing:** packaging, an advisory-clean dependency graph, a security policy,
metrics.
**Evidence:** there is no `packaging/`, `deploy/` or `contrib/`, no
`SECURITY.md` and no `CHANGELOG.md`; there is no Prometheus/metrics endpoint
(`docs/operations/` holds three qualification guides and a bandwidth governor
note). `cargo deny check advisories` **fails** on the final Plan 550 floor with
RUSTSEC-2026-0620, -0583, -0621 and -0622 against `ring`/`rsa` paths, with
`Cargo.toml`/`Cargo.lock` byte-identical (`550-status.md`).
**Consequence:** nothing installs or upgrades this router unattended, and a
shipping decision cannot be made on a failing advisory gate. A `fuzz/` workspace
with 26 targets exists, which is a real asset — but nothing states that it runs
continuously.
**Owner:** unregistered.

### B10 — documentation drift

**Missing:** a current single source of truth. Found during this review:

1. `docs/architecture/overview.md` §6 warns in-line that its M12 floodfill and
   `support.toml` rows "still describe the Plan 280/281 stopped/deferred state";
   it also still reports the floodfill role lifecycle as unimplemented, which
   Plans 546-550 superseded.
2. Plan 549 is `registered` in the registry and roadmap with **no closure
   record**, although the diagnostic (C3) recorded that its mechanism measures as
   working and its sustained-role criterion as not met.
3. `plans/closure/network-participation/550-status.md` cited a
   `549-status.md` that does not exist; corrected in the same commit as this file.

**Consequence:** the authority order ranks closure records above prose, but a
reader who starts from the overview is given stale debt and a missing closure.
**Owner:** each row's subsystem roadmap; this is cheap and should not wait.

## 5. Dependency-ordered path

The order is about **measurability**: an earlier step makes a later one
observable. Severity does not track this list.

| Phase | Work | Done means |
| --- | --- | --- |
| 1 | B1 bootstrap: ship trust anchors, enable reseed, document the operator precondition | a default build finds peers without hand-seeded records |
| 2 | B2 + T4: Plan 548, then publish to a real floodfill | a cycle ends `Published` and a peer holds the record |
| 3 | B3 durability: close Plan 549, add class composition to the reachability snapshot | the role holds two observation TTLs, and a withdrawal names the class |
| 4 | B4 transport parity: close or explicitly defer the NTCP2 defect | both transports either interoperate or are formally out of scope |
| 5 | B5 NAT requester, then B6 transit delivery + LOCAL OBEP | a NAT'd host learns its address and uses introducers; a client terminates locally |
| 6 | B7 authenticated remote client surface | one non-loopback SAM/I2CP profile with an auth design and evidence |
| 7 | B8 hostile load and stock peers; B9 advisories, packaging, metrics | ban surface exercised; advisory gate green; an installable artifact |

Phases 1-3 are the substance: without them the router cannot join a network,
cannot be found on it, and cannot be depended on to stay found.

## 6. What this review did not verify

- No live-network run, and no fresh lab measurement: host `192.168.182.8` was
  unreachable at the end of the Plan 550 work (sshd moved off port 22222 and its
  port-22 key was rejected), so the LAN numbers quoted here are from closure
  records.
- The SAM → LeaseSet2 lookup → tunnel → Streaming path was not executed
  end-to-end; §3 establishes that the lookup kinds and seam exist, not that a
  given client flow reaches them.
- The blocked-plan count is registry rows, not a re-audit of whether each
  blocker still holds.

## 7. Bottom line

The transport and evidence machinery is real: SSU2 sessions, a measured
production peer test, NetDB discovery, LeaseSet2 lookup, bounded parsers and 26
fuzz targets. What is missing is everything between "a machine that can speak the
protocol" and "a server the network can find, reach at a stable address, and rely
on": bootstrap, publication, a durable reachability role, a second transport, a
NAT path, and the release engineering that would make an advisory-clean artifact.

None of that is a re-litigation of Plan 550 — class 1's producer is closed and
measured. It is the list that starts where Plan 550 stopped.

## Amendment — 2026-12-05 (same day, before any plan was executed)

Registering plans required checking each blocker against the tree, and two of them did not
survive that check. The body above is kept as written; this amendment governs.

**B5 is withdrawn.** The SSU2 relay roles are closed: Plan 531 (the requester), Plan 532
(the target), Plan 533 (the establishment) and Plan 534 (building toward the relayed peer),
with Plans 536/537 removing the NetDB-lock coupling around the target and requester. The
2026-11-14 diagnostic's G7 predates that chain. What remains is the honest limit those
records state: delivery is confined to the controlled loopback profile, and the stock-peer
half stays blocked on Plan 493.

**B7 is reclassified, not fixed.** `plans/subsystems/sam-roadmap.md:50` states "No
non-loopback SAM exposure; ordinary SAM stays disabled by default". That is a deliberate
boundary of this project, not an unowned gap, and treating it as debt would contradict the
roadmap. Whether it should change is a posture decision — now Plan 556 — not an
implementation plan.

**The §3 lookup remainder is narrower than stated.** `begin_lookup` is indeed test-only, but
the *network* operation it would serve — asking a known floodfill for a named peer's
RouterInfo — is live as `begin_peer_resolution`, driven from
`crates/i2pr-daemon/src/lib.rs:2136-2192`. A separate `begin_lookup` consumer is therefore
not required for the production path, and no plan was minted for it.

**Plans registered from this review** (`plans/registry.md`, "Dependency-ready and active
plans"):

| Plan | Blocker | Outcome |
| --- | --- | --- |
| 551 | B1 | first peers without hand-seeded records; default flip left to 556 |
| 552 | B3 | the snapshot names the class that lapsed; does not fix the flap |
| 553 | B4 | NTCP2 interoperates, or SSU2-only is the recorded posture |
| 554 | B6 | the LOCAL transit action gets its production consumer |
| 555 | B9 | green advisory gate, installable artifact, operator health surface |
| 556 | B7 + B10 | posture ADR, snapshot re-baseline, registry drift guard |

The phase table in §5 is superseded where it names B5 or B7. The order it still supports is
551 → 548 → 552 → 553 → 554 → 556 → 555; 556 may move earlier, because its posture decision
constrains whether 551's default ever changes.
