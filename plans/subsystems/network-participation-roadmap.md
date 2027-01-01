# Network Participation Roadmap

Status: active (registered 2026-10-20)

**What this roadmap is.** `i2pr` is currently a *client-side* router: it builds
its own tunnels, publishes a signed RouterInfo, and serves SAM/I2CP/Streaming
locally — but it is not a participant in the I2P network. It has no DHT
routing table, no exploration job, no SSU2 introducer role, no floodfill role,
and its transit (tunnel-participation) machinery is implemented but closed to
ordinary profiles. This roadmap owns the phased work that turns `i2pr` into a
**network participant**, in dependency order, with every role gated on
evidence rather than on intent.

**What this roadmap is not.** It does not reopen the closed
[core-router-recovery](core-router-recovery-roadmap.md) line, does not re-run
the client-product work that Plan 487 closed, and does not own the
public-network *topology* gate (Plan 431/472/476/480) or the transport
activation line (Plan 434/435). It references them as hard dependencies.

Long-term references:

- `GUARDRAILS.md` (non-negotiable security/architecture constraints)
- `specs/CONFORMANCE.md` (what counts as protocol-support evidence)
- `specs/support.toml` (machine-readable support inventory)
- `specs/protocols/` (protocol dossiers; the DHT, ELS2 and transport dossiers)

Related ADRs:

- `docs/adr/0041-network-participation-phasing-and-role-gating.md` — the
  sequencing and role-gating policy this roadmap implements.
- `docs/adr/0046-joining-is-participation-not-addressability.md` — joining
  is a live session that carries participant I2NP. ADR 0043 R1's correlated
  lookup and R2's `DeliveryStatus` stay reach-tier measurements and are not
  the join.
- `docs/adr/0047-public-session-address.md` — on a public bind that is not
  globally routable, SessionConfirmed names the operator's external IPv4 or
  i2pd's unpublished address. It does not name the LAN bind. A peer-reported
  address stays a candidate under ADR 0045.
- `docs/adr/0048-either-transport-participation.md` — an operator may enable
  NTCP2 beside SSU2. The compiled default stays NTCP2-off.
- `docs/adr/0049-ntcp2-preferred-participation.md` — on that opt-in, NTCP2
  is the preferred transport. The other party is a router already on the
  public network. Operating a second router is not the proof. Plan 577
  does not gate this.
- `docs/adr/0050-peer-test-confirmed-public-reachability.md` — a fresh
  three-party SSU2 peer test that confirms the exact published external
  endpoint may carry router-level `R` beside the derived bandwidth class
  (`caps=RN`, never `R` alone). ADR 0030's public-`R` ban and ADR 0043
  D3 R3 are amended for `R` only; the `f` permit and the class gate stand.
- `docs/adr/0028-emissary-implementation-neutrality.md` — Emissary source is
  excluded from reuse on this branch and is a post-freeze behavioral oracle
  only.
- `docs/adr/0030-...` (reachability caps) and `docs/adr/0040-...` (stream
  recovery) — the advertisement and recovery authorities that the later phases
  must not contradict.

Research inputs (point-in-time, not planning authority):

- The I2P specification: [I2NP](https://i2p.net/en/docs/specs/i2np/)
  (message catalogue and the `router.version` obligation table, accurate for
  API 0.9.69), [RouterInfo](https://i2p.net/en/docs/specs/routerinfo/),
  [tunnel implementation](https://i2p.net/en/docs/specs/tunnel-implementation/),
  [ECIES tunnel creation](https://i2p.net/en/docs/specs/tunnel-creation-ecies/),
  [ELS2](https://i2p.net/en/docs/specs/els2/), [NTCP2](https://i2p.net/en/docs/specs/ntcp2/),
  [SSU2](https://i2p.net/en/docs/specs/ssu2/).
- Reference routers: [i2pd](https://github.com/PurpleI2P/i2pd) (pinned
  2.61.0) and [Java I2P](https://github.com/i2p/i2p.i2p) (pinned 2.13.0).
- [Emissary](https://github.com/altonen/emissary) — the closest production Rust
  I2P router, used here as a sequencing and design reference only (ADR 0028
  §7 excludes its source from reuse on this branch).

### What the reference sequence says (why the phases are in this order)

The closest Rust precedent reached its DHT only *after* it had a peer store
with capacity tiers, capabilities parsing and tunnel-hop selection rules:
its history shows the Kademlia table, the exploration job, the profile
store and the selection rules arriving in that order, with a
**floodfill-only** table and an **optimized** (never recursive) lookup.
Two things follow for this roadmap, and both are already reflected above:

1. the **profile store precedes the routing table** (Plan 488 before
   Plan 489), because a table of peers the router should not build through
   is worse than no table;
2. the **Kademlia keyspace is indexed by floodfills**, and the lookup is
   optimized and iterative on top of the repository's *existing* iterative
   engine — the closed `RouterInfoLookup` state machine is extended, never
   replaced, and no recursive lookup is introduced.

The same reference also shows what is genuinely hard and still open
elsewhere: real **bandwidth metering** is unresolved, which is why Plan
494's tier derivation is allowed to end in an honest "unknown class"; and
its **ELS2** support is absent, where `i2pr` is ahead. Where `i2pr`
diverges deliberately — the default-off participation posture, the
no-ML-KEM transport posture, the exhaustive-`unsafe` discipline, and the
role gating — the divergence is recorded rather than "corrected".

## 1. Purpose and ownership boundary

This roadmap owns the **router-role axis**: the parts of a router that exist
for the *network's* benefit rather than for the operator's applications.

Owned here:

- the **peer profile store** — a tiered, bounded set of known peers with
  honest failure detection and a score, and the selection policy that
  draws diverse candidate sets from it;
- the **DHT spine** — a Kademlia routing table indexed by *floodfills*, the
  date-keyed search key, the exploration job, and the optimized iterative
  `DatabaseLookup` path that uses them;
- the **SSU2 introducer (relay) role** — running the introducer side of the
  SSU2 relay sub-protocol, so that a firewalled peer can be reached through
  this router, and publishing the validated introducer set in the
  RouterInfo address;
- **peer eligibility by published API version** — honoring the minimum-peer
  floors the specification attaches to the `router.version` this router
  declares, and the per-peer version evidence those floors need;
- **transit participation** — turning the existing M11 machinery on for an
  operator-opted profile, with an explicit participation posture, share
  policy, and withdrawal semantics;
- the **two-family public qualification** that a role claim requires;
- the **floodfill role** and the `caps=f` advertisement, last.

Not owned here (referenced as dependencies, never duplicated):

- the public-network *topology* gate — Plan 431 (stopped), Plan 472/476/480
  (the authorized two-host runner), Plan 449 (the portable LAN lane);
- transport activation — Plans 434/435 (NTCP2/SSU2 public activation);
- the client-product surface — Plan 487 closed it (2026-10-20);
- ELS2 live cross-router evidence — the red25519/Proposal-170 lines
  (Plans 374/375/377/406/412/413);
- IPv6 interop — the SSU2 line's `ssu2_ipv6_interop` debt;
- managed-app runtime, console, service tunnels, outproxy — parallel
  subsystems with their own owners.

Ownership boundary in crates: `i2pr-netdb` and `i2pr-netdb-persist` own the
routing/exploration state; `i2pr-proto` owns the wire codecs; `i2pr-daemon`
owns the role owners and the runtime wiring; `i2pr-runtime` owns sockets and
timers. No phase may introduce a socket, a timer, or an unbounded queue into
a protocol crate.

## 2. Work classification

- **Capability** — the router can do something a network depends on: find a
  peer, answer a Relay Request as the introducer, participate in a tunnel, answer as a
  floodfill.
- **Infrastructure** — the routing table, the profile store, the eligibility
  evaluator, the participation governor: runtime-neutral, bounded, tested
  offline.
- **Invariant** — bounded queues, exact-consumption decodes, no unbounded
  retention, fail-closed role gates, no advertisement without evidence.
- **Polish** — documentation alignment, tooling inventory, lane hygiene.

Every phase in §7 is a **capability** phase resting on **infrastructure**
delivered inside the same phase (the repo's "vertical slice over horizontal
refactor" rule).

## 3. Non-goals

- **No anonymity or privacy claim.** `i2pr` remains experimental; a
  participating router is a *more* visible network position, not a safer one.
- **No `caps=f` before the two-family evidence exists.** The advertisement is
  the last phase, not the first, and `caps=f` stays refused by the builder
  until its gate passes (the invariant Plan 285 pinned).
- **No version declaration edited to satisfy a peer's admission gate.** The
  `router.version` constant is pinned to the implemented I2NP surface by a
  test; a peer that will not admit it is a finding, not a licence to edit.
- **No public bind, no non-loopback listener, no public-I2P use, no
  root/sudo/namespaces/containers/VM** in routine acceptance.
- **No Emissary source reuse** on this branch (ADR 0028 §7); it is a
  post-freeze behavioral oracle only.
- **No clearnet path.** The outproxy boundary (Proposal 170) is unchanged;
  no phase may add a direct socket, resolver, TLS client, plugin load, or
  process spawn.
- **No SSU1**, and **no ML-KEM in this roadmap's transport posture**.
  SSU2 on this line stays classical X25519. Hybrid ML-KEM is not a
  correction of Plans 574–592; Plans 605–607 own it and do not run inside
  a public-join window. On the public opt-in, NTCP2 is the preferred
  transport under ADR 0049: a peer that publishes it is delivered there
  first. Full two-family NTCP2 qualification stays Plan 435. Opt-in
  either-transport participation is ADR 0048 and Plans 578–582.
  NTCP2-first live participation is Plans 583–592 with corrective Plan 593
  passed: it makes the closed records and the 589 evidence agree; Plan 594
  passed, taking the line's tree to a green workspace clippy floor without
  widening a contract. Plan 595, the blocked transit window's successor, counts
  six facts the process produced rather than floodfills the store already
  holds; its 2026-12-14 run failed the loaded-cache baseline, the first
  routing-table tick floor, and inbound NTCP2 promotions, so it closed blocked
  at `integration-not-established`. Plan 602 then fixed the publication-start
  race that could skip the classed dual-transport NTCP2 install and held five
  of six facts on 2026-12-14 (fresh cache 692, 8 exploratory tunnels, 423
  lookups, routing table 54→76), but the inbound NTCP2 promotion count was 1
  below 5, so it closed blocked at `integration-not-established` with 795
  records at shutdown. Plan 603 ran its fresh gate on the 802-record store and
  held five of six facts on 2026-12-14/15 (cache 802, 6 exploratory tunnels,
  387 lookups, routing table 55→75), but inbound NTCP2 promotions were 0 below
  5, so it closed blocked at `integration-not-established` with 908 records at
  shutdown. Plan 604 ran its fresh gate on 2026-12-17 and held all six facts
  on the 529-record store (6 exploratory tunnels, 524 lookups, routing table
  47→74, 5 inbound NTCP2 promotions), with the classed dual install
  `class_letter=N reachable=false`, but the peer test never confirmed: Bob's
  Msg 4 named a Charlie with no validated record and there was no bounded
  lookup path, giving 0 outcomes, 18 `no_charlie_record` refusals and 0
  forwarded cells in the post-gate hour. It closed blocked at
  `peer-test-not-confirmed`. Plan 611 ran its successor gate on 2026-12-17:
  on the fresh 662-record store it held five of six facts (6 exploratory
  tunnels, 294 lookups, routing table 47→66), with the classed install
  `class_letter=N reachable=false`, but inbound promotions were 0 below 5,
  so it closed blocked at `integration-not-established`. Its deferred path
  ran 3 in-budget starts, 3 `charlie_lookup` deferrals and 3 `charlie_record`
  resolutions, with 0 outcomes; Plan 612 ran its 2026-12-18 gate on the
  fresh 774-record store and held five of six facts (6 exploratory tunnels,
  479 lookups, routing table 51→79), with the classed install
  `class_letter=N reachable=false`, but inbound NTCP2 promotions were 0
  below 5; its send fix is observable (3 in-budget deferrals and
  resolutions, 0 `charlie_send` refusals, 0 send failures) yet 0 outcomes
  and no `R` followed, so it closed blocked at `integration-not-established`
  with 887 records at shutdown. Plan 613 ran on 2026-12-19 on the unchanged
  identity and trial file: the stock-compatible codec, message order,
  helper eligibility and conservative result table landed, and the exchange
  produced `DirectReachabilityConfirmed` and `confirmed_external_installed`,
  but the six-fact gate held only three facts (identity, 6 exploratory
  tunnels, 369 lookups), failing the cache floor (0/77 below 500), the
  first routing-table tick (17 below 40) and inbound NTCP2 promotions
  (0 below 5); it closed blocked at `blocked-integration-not-established`
  with no `R` (`plans/closure/network-participation/613-status.md`).
  Plan 618 is its corrective successor and closed passed on 2026-12-20
  (`plans/closure/network-participation/618-status.md`; ADR 0053): the
  gate driver now reads the last post-load baseline and counts
  authenticated remote NTCP2 link promotions in either direction, and one
  bounded public gate-only window on identity `2ec1012d` held all six
  facts (`gate_cache=565`, `gate_tunnels=6`, `gate_lookups=150`,
  `gate_ntcp2_links=67`, table 48→57, `gate_seconds=785`), observed the
  fresh stock `direct_reachability_confirmed` and
  `confirmed_external_installed`, and installed the classed
  dual-transport record with `class_letter=N reachable=true`; clean
  shutdown with 565 records, identity unchanged and ports free. Plan 614
  closed passed at
  `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records`
  (`plans/closure/network-participation/614-status.md`) after Plan 618's
  passed closure: truthful SSU2 capability publication composes `B` from
  the runtime-authored live eligible peer-test seam and `C` from Plan
  526's live introducer role, refuses stale `B`/`C`, accepts stock
  `B`/`C`/`BC`/`B4`/`B6` shapes locally, and opens no new live window.
  Plan 615 passed deterministic/loopback direct exploratory
  `DatabaseLookup` and bounded rotation at
  `passed-direct-exploratory-database-lookup-and-peer-rotation` (ADR 0052;
  `plans/closure/network-participation/615-status.md`). Plan 616 passed
  deterministic/loopback bounded on-demand transit delivery and terminal
  telemetry at
  `passed-bounded-on-demand-transit-delivery-and-terminal-telemetry`
  (`plans/closure/network-participation/616-status.md`). Plan 617 ran after
  Plan 615's closure and closed blocked at `blocked-page-not-retrieved`
  (`plans/closure/network-participation/617-status.md`): the Plan 589 gate
  opened at 05:41:56Z with 4 in-budget exploratory tunnel installs, 31
  in-budget exploratory lookups (22 after the gate) and 10 new floodfills,
  but 366 in-budget trial-destination build attempts were
  `delivery_rejected` unobserved with empty links, so no destination tunnel
  or indexer fetch opened and `page_retrieved=0`; the source owner is
  `trial_destination.rs` build selection/delivery. Plan 619 is its
  corrective successor and closed blocked at `blocked-page-not-retrieved`
  (`plans/closure/network-participation/619-status.md`): the corrected
  build peer built the destination tunnel pair and emitted its signed
  LeaseSet2 store over an NTCP2-first hop, the Plan 589 gate opened at
  17:41:50Z on the 552-record baseline, both indexer page fetches opened
  and both destination lookups were sent, and 8 `leaseset2` DatabaseStore
  responses were recovered from the public network, but none was accepted
  as a validated streamable LeaseSet2 (0 classic matches, 0 Streaming probe
  lookups completed, 0 SYN, `page_retrieved=0`); the source-identified owner
  is the `ValidatedLeaseSet2::from_lease_set2` / Ed25519-only
  `verify_signature` path against the two legacy-signing/ElGamal shipped
  destinations, with validation errors silently mapped to `Continue` and no
  logged failing stage; clean shutdown at 17:59:57Z with 490 records,
  identity unchanged and ports free. Plans 613/614/616 remain independent
  of Plan 617/619. Plan 620 closed passed at
  `passed-observable-leaseset2-validation-rejection-and-key-types`
  (`plans/closure/network-participation/620-status.md`): its one bounded
  public window opened the gate at 09:37:31Z and recorded five in-budget
  typed rejections (four DSA-SHA1 `signing_type=0`, one ECDSA-P256
  `signing_type=1`), all `stage="unsupported-signing-algorithm"` with two
  encryption keys and mask 80 (X25519 + ML-KEM-768); 0 pages, clean
  shutdown at 09:50:44Z with 471 records, and the named successor is
  verification-only legacy signature verification. ADR 0050's
  `R` gate and the six-fact gate remain unchanged, and the live gate still
  waits on external peers. Plan 621 closed passed at
  `passed-verify-legacy-leaseset2-signatures`: DSA-SHA1 (type 0) and
  ECDSA-SHA256-P256 (type 1) verification with the reviewed `dsa` 0.7,
  `p256` 0.14 and `sha1` 0.11 dependencies (ADR 0054), keeping the
  Ed25519 default and every later validation stage; windows 621-626 recorded
  zero typed rejections, and window 626 sent both page SYNs over NTCP2 and
  retrieved the notbob page while i2p-projekt's SYN timed out (open
  observation). Plan 622 closed passed at
  `passed-public-ntcp2-first-hop-indexer-page`: the trial destination now
  selects live NTCP2 build peers only, requires an NTCP2 link before
  building, sends trial builds and deliveries NTCP2-only, carries the
  application clove in the hybrid bound New Session, expires pending
  handshakes at 15 s, and logs sanitized page stages; window 626 admitted
  all 52 in-budget trial sends over NTCP2 and passed the accepted tier.
  Plan 623 closed passed at
  `passed-pinned-source-ntcp2-address-and-lease-gateway-audit`: the
  read-only pinned-source audit found two of the three window 626 lease
  gateways (`4b75275b`, `c464facd`) have stored RouterInfos carrying the
  NTCP2 address fields the Java, i2pd and local gates require; `ea1bba75`
  has no stored RouterInfo and is unauditable, and no LeaseSet2 was
  persisted. All three leases were selected and attempted (nine
  in-budget `i2p-projekt` SYNs, 0 refused, 0 `NoUsableLease`);
  `transport="ntcp2"` is the outer delivery to first hop `0c0068bf`, not
  a direct session to a lease gateway. No local address or selection
  defect is proven; the remote OBEP/gateway boundary remains open and
  needs a new measurement, not a repeated window. No production change.
  Plan 624 closed passed at
  `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle`:
  it adds bounded typed counters and a pure oracle at the only
  OBEP/gateway boundary this router can own (a bounded trial
  gateway-boundary probe whose own OBEP step resolves the lease gateway's
  RouterInfo, requires a usable public NTCP2 address, requests one bounded
  dial, sends the canonical `TunnelGateway` envelope from the composed
  `garlic_i2np_bytes`, records the typed `RouterDeliveryOutcome` and waits
  for the trial SYN-ACK), mapping the snapshot to (a), (b), (c),
  `remote-obep-leg` or `unresolved`, plus a bounded explicit-request dial
  resolution that reads one validated record outside the 256-record
  snapshot. Window 627 on unchanged identity `2ec1012d` and the unchanged
  committed trial file recorded 8 probe attempts across 8 gateway prefixes:
  six `gateway_router_info_missing` ((a)), two (`f0beb2e9`, `f82a0981`)
  dialed and linked with an accepted `TunnelGateway` delivery and an
  elapsed 60 s reply deadline ((c)), no (b) and no positive
  `remote-obep-leg` row; the aggregate oracle is (c)
  `no_inbound_syn_ack`, the 16:40:40Z SYN-ACK is the trial connection's,
  and `page_retrieved=0`. The gateway inbound/return path and the missing
  RouterInfo records are the named next owners. It does not instrument the
  remote OBEP and does not use the localhost zero-hop path.
  Plan 625 is registered at
  `registered-typed-return-path-boundary-and-own-inbound-tunnel-echo`
  (Plan 624's first named next owner, the `f0beb2e9`/`f82a0981` gateway
  inbound/return path): it adds a bounded typed return-path boundary at
  i2pr's own inbound endpoint, exact per-probe reply attribution with a
  destination/lease baseline and the trial page deadline, and a bounded
  once-per-window own-inbound-tunnel echo control over the trial
  destination's published lease and canonical `TunnelGateway` envelope, so
  the next window separates an own-OBEP/gateway-forwarding/return-path
  failure from destination-specific silence; no advertisement, no trial
  change, no new dependency or config. The six missing-RouterInfo prefixes
  and the (b) peer-termination seam remain separate owners.
  Plan 626 is closed passed at
  `passed-fix-inbound-ecies-ratchet-key-trim-panic`: it replaces the
  unchecked symmetric-key index subtraction in `EciesTagSet::symm_key`
  with the typed `TagSetIndexTrimmed` error, moves symmetric-key retention
  to the manager's bounded `InboundTagWindow` with an 800-index trim-behind
  watermark matching pinned i2pd 2.61.0, and proves out-of-order decrypt,
  replay rejection and 900-message skipped-tag expiry deterministically.
  Window 629 on unchanged identity `2ec1012d` and the unchanged committed
  trial file recorded 0 panic lines, 150 authenticated and accepted inbound
  streaming packets, the `notbob` page retrieved (`http_status=200`,
  `body_bytes=261936`, `entries=486`, first hop `ntcp2`), 60/60 admitted
  trial sends over `ntcp2`, the own-inbound echo returned
  (`echo_inbound_received=1`), `i2p-projekt` still at its fetch deadline
  with `syn_ack_seen=false` and 0 inbound arrivals, six of eight gateway
  probes `gateway_router_info_missing` with one accepted delivery
  (`5a1e4c1b`) and one dial (`29e18529`) reaching their deadlines, and the
  return-path oracle `no-inbound-with-own-return-path-proven` with
  `oracle_positive=false`; clean shutdown with `integration_store_count=222`,
  identity unchanged, ports free. It does not claim full router capability;
  next owners remain the `i2p-projekt` SYN-timeout measurement, RouterInfo
  acquisition/validation for sampled gateway prefixes, the
  accepted-delivery/gateway return-path separation, and the separate (b)
  termination seam. No advertisement, dependency, config or wire change;
  Plan 625 closure/evidence/checker unchanged.
  Plan 627 is closed passed at
  `passed-observe-lease-gateways-and-trial-reply-attribution`: it adds
  per-LeaseSet2 lease-gateway observation at ingest (destination prefix,
  per-lease gateway prefix, local bootstrap validated RouterInfo presence,
  expiry and remaining seconds), destination-prefix attribution on admitted
  trial sends and gateway-probe samples, and the reply-wait corrective that
  counts a dispatched SYN-ACK report as a new same-destination
  post-acceptance SYN-ACK without double-counting the page-task stage path.
  Window 630 on unchanged identity `2ec1012d` and the unchanged committed
  trial file recorded three LeaseSet2 gateway summaries and nine per-lease
  rows (own lease gateway `de8e5689` locally present; all eight remote
  lease gateways `router_info_present=false`), 57/57 destination-attributed
  trial sends over `ntcp2`, eight destination-attributed probe samples, all
  eight gateway probes `gateway_router_info_missing`, the `notbob` page
  retrieved (`http_status=200`, `body_bytes=173744`, `entries=322`, first
  hop `ntcp2`), `i2p-projekt` at its deadline with `syn_ack_seen=false` and
  zero inbound arrivals, the own-inbound echo not returned
  (`echo_reply_deadline_elapsed=1`), 61 `ecies_authentication` rejections,
  and the return-path oracle `no_ntcp2_link_router_info_missing` with
  `oracle_positive=false`; clean shutdown with `integration_store_count=317`,
  identity unchanged, ports free. It does not claim full router capability;
  next owners are RouterInfo acquisition/validation for the eight sampled
  gateway prefixes, the `i2p-projekt` SYN-timeout measurement, the
  own-inbound echo observation, and the separate (b) peer-termination seam.
  No advertisement, trial change, new dependency or config; Plan 625
  closure/evidence/checker and Plan 626 closure unchanged.
  Plan 628 closed passed at
  `passed-resolve-lease-gateway-routerinfos` (Plan 627's named next owner):
  it wired the existing shared `NetDbDiscoverySpine` into the trial runner
  and, when a sampled gateway's validated RouterInfo was absent at probe
  start, requested one bounded targeted resolution through
  `request_resolution` (one trial target outstanding at a time, refusal
  retries capped at three total calls within a fixed 12 s wait) and held the
  begun attempt in a bounded wait instead of an immediate `RouterInfoMissing`;
  record arrival continued through the existing admission/dial path, wait
  expiry kept `RouterInfoMissing`, shutdown kept `ProbeUnresolved`,
  `discovery: None` preserved existing behavior, and lease expiry stayed at
  delivery. `GatewayBoundaryCounts`, the oracle, the shared spine limits and
  Plan 625's closure/evidence/checker and Plans 626/627 closures remain
  unchanged. Window 631 on unchanged identity `2ec1012d` and the unchanged
  committed trial file recorded 6/6 sampled gateways requested and resolved
  (0 refused, 0 wait-expired), zero `gateway_router_info_missing` terminals,
  five NTCP2 links with accepted gateway-boundary delivery, one dial deadline
  (`a50b9427`), five probe reply waits unproven at their 180 s deadline
  (`probe_reply_proven=0`, two other-destination and three pre-delivery
  SYN-ACKs ignored), gateway oracle `no_inbound_syn_ack`, the `notbob` page
  retrieved (`http_status=200`, `body_bytes=24223`, `entries=45`),
  `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals,
  the own-inbound echo returned (`echo_inbound_received=1`), and return-path
  oracle `no-inbound-with-own-return-path-proven` with
  `oracle_positive=false`; clean shutdown with `integration_store_count=344`,
  identity unchanged and ports free. Next owners: gateway-boundary
  accepted-delivery return-path separation, the `i2p-projekt` SYN-timeout
  measurement, the own-inbound echo observation and the (b) peer-termination
  seam. No advertisement, trial change, new dependency or config.
  Plan 629 closed passed at `passed-probe-gateway-boundary-from-syn-samples`
  (forward corrective for window 631's payload-kind confound): the gateway
  probe sampled the first admitted trial send per gateway while its reply wait
  proves only on a new same-destination post-acceptance SYN-ACK; window 631's
  first send kinds were `7e193d67` Syn, `25be7167` Syn, `a50b9427` Syn,
  `b95aca60` Data, `785bd762` Ack and `108e0092` Ack, so 3 of 5 accepted
  deliveries carried Data/Ack. It made `capture_gateway_probe_sample` accept
  only `OutboundPacketKind::Syn` sends (non-SYN sends return before slot,
  bound and duplicate bookkeeping), added `send_kind` to `GatewayProbeSample`
  and logged `send_kind=Syn`; `GatewayBoundaryCounts`, the oracle, bounds,
  first-per-gateway dedup, RouterInfo wait, reply waits and echo are
  unchanged. Window 632 on unchanged identity and the unchanged committed
  trial file recorded five `send_kind=Syn` samples (29 `Ack` and 1 `Data`
  sends produced none), three requested and resolved RouterInfo lookups (0
  refused, 0 wait-expired), five NTCP2 links with accepted gateway-boundary
  delivery, five unproven 180-second probe reply waits (`probe_reply_proven=0`,
  four other-destination and one pre-delivery SYN-ACKs ignored), gateway
  oracle `no_inbound_syn_ack`, return-path oracle
  `inbound-rejected-ecies_authentication` with `oracle_positive=false` and 90
  `ecies_authentication` rejections, the `notbob` page retrieved
  (`http_status=200`, `body_bytes=180055`, `entries=334`), `i2p-projekt` at
  its deadline with `syn_ack_seen=false` and zero inbound arrivals, an
  own-inbound echo reply-deadline elapsed, and clean shutdown with
  `integration_store_count=551`, identity unchanged and ports free. Five
  remote lease-gateway prefixes were unsampled because no admitted SYN send
  used them; no cause is forced. Next owners: gateway-boundary probe reply
  attribution after SYN-only sampling, the `i2p-projekt` SYN-timeout
  measurement, inbound `ecies_authentication` rejections, the own-inbound
  echo observation and the (b) peer-termination seam. No advertisement, trial
  change, new dependency or config.
  Plan 630 closed at
  `passed-exact-probe-reply-attribution-and-fresh-syn-probe`: forward
  corrective for two window 632 confounds. The cumulative `ReplyWaitBaseline`
  counted one notbob SYN-ACK once per concurrent wait (four other-destination;
  corrected forward-only in the Plan 630 closure to one event) and again as
  pre-delivery; all five probes replayed sampled `garlic_i2np_bytes` whose
  ECIES tag or new-session ephemeral could already be consumed. It replaced
  cumulative deltas with an event-time bounded wait registry (at most one wait
  per SYN-ACK event, matched/other_stream/unidentified partition summing to
  `same_destination_synack_seen`, stage/report pairing once in either order,
  pre-delivery drained once, other-destination and arrivals/rejections counted
  once per event, active-wait cap refusal, oracle positive requiring matched),
  added `StreamingManager::build_probe_syn_request` with a bounded
  observed-SYN-ACK originator-id ring, routing pin accessors, delivery-time
  `compose_router_probe_syn` (current session form, one-slot pending-handshake
  headroom, pin restore, selected-lease verification, typed refusal as
  `ProbeUnresolved` without replay fallback) and exclusive delivery-writer
  accepted/refused/unobserved counters; `GatewayBoundaryCounts` (27 fields),
  the gateway oracle, terminal invariant and bounds are unchanged. Window 633
  on unchanged identity and trial recorded seven SYN samples, four fresh
  compositions (three new-session, one existing-session), two
  `NoSessionHeadroom` refusals, one RouterInfo wait expiry, four accepted
  deliveries with four writer-accepted unproven reply waits (partition 0/0/0,
  two other-destination and two pre-delivery ignored), nine same-destination
  inbound arrivals all rejected `ecies_authentication`, 10 total garlic
  `ecies_authentication` rejections, gateway oracle `no_inbound_syn_ack`,
  return-path oracle `inbound-rejected-ecies_authentication` with
  `oracle_positive=false`, the notbob page retrieved over `ntcp2` (HTTP 200,
  74084 bytes, 137 entries), i2p-projekt at its deadline, echo
  reply-deadline elapsed, and clean shutdown with 727 records, identity
  unchanged and ports free. Next owners: fresh-probe reachability and reply
  separation after delivery, i2p-projekt SYN timeout, inbound
  `ecies_authentication` rejections, echo observation and (b) termination
  seam; no advertisement, trial change, new dependency or config.
  Plan 631 passed at
  `passed-inbound-ecies-rejection-form-and-probe-headroom-expiry`: Plan
  630's named next owner for the window 633 inbound `ecies_authentication`
  rejections and `NoSessionHeadroom` probe refusals. It added
  structure-driven inbound ECIES authentication-failure form counters on
  `DestinationDispatcher` (`new-session-reply`, `existing-session`,
  `new-session-candidate`, only on `AuthenticationFailed`) and
  `garlic_rejection_form` on the daemon dispatch report without changing
  `InboundDispatchError`, per-form garlic and probe-reply counters, per-wait
  accumulation and six sanitized snapshot/`counts_by_field` entries in the
  return-path boundary with the 19 rejection classes, oracle, bounds and
  `GatewayBoundaryCounts` (27 fields) unchanged; exposed
  `EciesSessionManager::expire_pending_handshakes` and called it in
  `compose_router_probe_syn` before the one-slot headroom check (15 s window
  unchanged); drained queued `probe_garlic` in
  `finalize_gateway_probe_on_shutdown` into `garlic_discarded_before_dispatch`.
  Window 634 on unchanged identity and trial recorded four SYN samples,
  four requested/resolved RouterInfo lookups on attempt 1, three fresh
  `form="new-session"` compositions and 0 refusals, three accepted
  deliveries with writer-accepted unproven 180 s waits (partition 0/0/0,
  two other-destination ignored, zero same-destination arrivals), 96 reports
  plus 14 queue-full plus 8 shutdown-discarded closing exactly at 118
  recovered, all 8 `ecies_authentication` rejections classified
  `new-session-candidate` (other 18 classes 0, 0 during probe waits),
  gateway oracle `no_inbound_syn_ack`, return-path oracle
  `own-gateway-control-unproven-with-trial-return` with
  `oracle_positive=false`, the notbob page retrieved over `ntcp2` (HTTP 200,
  156499 bytes, 290 entries), i2p-projekt deadline with zero inbound
  arrivals, echo reply-deadline elapsed, and clean shutdown with 761
  records, identity unchanged and ports free. Next owners: inbound
  `new-session-candidate` `ecies_authentication` rejections, fresh-probe
  reachability and reply separation after delivery, i2p-projekt SYN timeout,
  echo observation and (b) termination seam; no advertisement, trial change,
  new dependency or config.
  Plan 632 passed at
  `passed-inbound-ecies-rejection-tag-provenance`: the forward diagnostic
  step for the window 634 fact that all 8 garlic `ecies_authentication`
  rejections were `new-session-candidate`, with the leading 8-byte tag
  provenance not observable. It added a bounded in-memory 512-entry tag-removal
  history and read-only `InboundTagProvenance` query on `EciesSessionManager`
  with nine fixed labels (live pending-reply and paired-inbound state,
  specific removal origins, and `unmatched`), captured provenance before
  mutation on the candidate/unknown branch,
  `InboundAuthenticationFailureProvenanceCounts` on `DestinationDispatcher`
  incremented only on `AuthenticationFailed`, `garlic_rejection_provenance`
  on `RouterInboundDispatchReport`, destination prefix plus provenance label
  on the trial dispatch log, and garlic and probe-reply provenance counters
  with 18 sanitized snapshot/`counts_by_field` fields in the return-path
  boundary; classification, acceptance, tag consumption, the 15 s pending
  timeout, headroom, retry, resynchronization, crypto, wire, config, the 19
  rejection classes, form counters, `GatewayBoundaryCounts` (27 fields),
  oracles, bounds and echo remain unchanged, and no label is a remote-cause
  or authenticity claim. Deterministic tests cover every label, history bounds,
  the read-only query and propagation. Window 635 on unchanged identity and
  trial recorded 227 garlic dispatch reports (179 authenticated, 48 rejected)
  with all 48 `ecies_authentication` rejections `new-session-candidate` on
  destination `6e27989e` and provenance 1 `pending-reply-accepted` plus 47
  `unmatched` (other seven labels 0; garlic and probe-reply provenance totals
  equal form and class totals), 17 queue-full plus 8 discarded before dispatch
  (plus the one echo-absorbed recovered reply giving 253 recovered,
  `echo_inbound_received=1`), four fresh `form="new-session"` probes
  delivered and writer-accepted with all four 180 s reply waits unproven
  (0 matched, 1 same-destination other-stream SYN-ACK; gateway oracle
  `no_inbound_syn_ack`), the `notbob` page retrieved over `ntcp2` (HTTP 200,
  251660 bytes, 467 entries), `i2p-projekt` deadline with zero inbound
  arrivals, the return-path oracle `inbound-rejected-ecies_authentication`
  with `oracle_positive=false`, clean shutdown with 431 records,
  identity/trial/overlay unchanged and ports free; next owners inbound
  candidate-form rejection origin including the single `pending-reply-accepted`
  case, fresh-probe reachability and reply separation, i2p-projekt SYN timeout,
  echo observation and (b) termination seam; no advertisement, trial change,
  new dependency or config.
  Plans 596 and 597 passed as correctives to Plan 592: Plan 596 installs the
  classed dual-transport record with a named failing check and branch (live
  class `N`), and Plan 597 ends transit build admission at graceful shutdown
  and labels the ingress tier. Four parity plans are registered: Plan 598
  public NAT hole-punching, Plan 599 IPv6 SSU2 independent interoperability,
  Plan 600 a public NTCP2-only peer, and Plan 601 classic long and variable
  tunnel-build records.
  A live indexer or transit window waits until the router has integrated,
  and an idle exploration stops the process. Operating a second
  router is not how those plans prove interoperability.
- **No rewriting of closed records.** Historical closure records are
  immutable; corrections are made forward.

## 4. Current state

**Authority plan:** Plan 525 `passed` — the router publishes the introducer
set it learned — with Plan 524 (the router asks a peer for a relay tag, and
records the introducer), Plan 523 (the SSU2 introducer set is the
specification's form), Plan 522 (the router's bounded outbound peer-session
pool), Plan 521 (the router's own peer test), Plan 520 (the router's own
qualified SSU2 address), Plan 519 (the publication's own task) and Plans 518,
517, 516 and 515 closed before it.
The router's own published RouterInfo now carries a **qualified** SSU2
address — one the netdb's own `is_qualified_ssu2_address` accepts — and it
does so only behind an explicit, default-off opt-in and only while the
router's own reachability evidence admits it. Plan 521 closed the gap Plan
520 recorded: the ordinary router now has a **bounded production peer
test**, so the third corroboration class — a **confirmed** peer test — can
be earned in production rather than only inside the controlled floodfill
activation. The **stock-peer** half stays blocked on Plan 493's authorized
two-host topology, and it is now blocked on a second ground as well: no
stock router implements a router-level I2NP 231 responder.

**Plan 522 is closed**: the router now holds a **bounded outbound
peer-session pool** to the peers it already knows, and the transport holds a
pooled session open with an **outbound-only** keepalive. The pool's
population is the router's **own** version-gated floodfill selection, its
ceilings **refuse** rather than evict, and its dial goes through the **one**
existing narrow seam, so the publication's delivery path is **unchanged**.
The switch is **off** by default, so a router that has not asked for the pool
sends nothing it did not already send. Its **stock-peer** half stays blocked
on Plan 493's authorized two-host topology, and its **dial scope** stays
bounded by the transport's own loopback/RFC1918 profile.

**Plan 523 is closed**: the SSU2 **introducer set** — the peers that will
introduce this router to others — is now the **specification's own form**, and
the tree had implemented the **SSU 1** form. The SSU2 tuple is `ih[N]` (the
introducer's router hash) + `iexp[N]` (its expiry) + `itag[N]` (its relay tag),
and the specification says of `ihost`/`iport`/`ikey` that those options "are
for SSU only and are not used for SSU2". Two defects followed, and the first
was **production-reachable**: the parser refused `ih`/`iexp` as unknown
options, so a peer's SSU2 address carrying introducers was refused by the
daemon's dial path, the daemon's identity path, the floodfill service and
three runtime sites; and the publication builder emitted the SSU 1 options, so
the router's own introducer-only address, were it published, would have been
unreadable by the pinned i2pd. The transport's introducer value now carries
the specification's tuple and exposes **no** endpoint, because an SSU2
introducer is resolved by hash through the network database; the parser
**refuses** the SSU 1 options rather than ignoring them and refuses an
address carrying both a direct endpoint and introducers; and the netdb gains a
**second** qualification rule and a **second** builder, beside the untouched
direct rule. The **composition** — asking a peer for a relay tag, recording an
introducer, publishing the set, advertising `C` — is explicitly **out of
scope** and is a successor's subject (Plan 524), so the completion definition's
**publishing** half is **not** discharged. Nothing is advertised.

**Plan 524 is closed**: the router can now tell that a peer is an
**introducer**, ask such a peer for a **relay tag** while it is firewalled, and
record the answer as an **authenticated introducer**. The condition is the
reference's own — the router is **firewalled** and the peer **advertises** the
introducer capability (`libi2pd/SSU2Session.cpp:753`) — and the capability is
read from the peer's **validated** RouterInfo in the authoritative store and
parsed with the transport's own strict parser, so a peer whose record is
absent, whose address does not parse, or whose address advertises no
introducer letter is **not** an introducer, and each is a distinct counted
refusal. The request rides a session the router **already holds**: the peer is
drawn from the peers with a live session, no new connection is made, and **at
most one** request leaves per cadence window over a **bounded**, **rotating**
candidate window. The runtime records a tag **only** in answer to a request
this router made, because a peer may send the block unsolicited and recording
an introducer nobody asked for would put an unauthenticated peer into the
router's introducer set. The **publication** — building the introducer-only
address, choosing it over the direct form, and signing it — and the `C`
advertisement are **successors'** subjects, so the completion definition's
**publishing** half is **not** discharged. Nothing is advertised.

**Plan 525 is closed**: the router now **publishes** the validated introducer
set it learned, in the specification's introducer-only address form — no
`host`, no `port`, and the `ih[N]`/`iexp[N]`/`itag[N]` groups. That is the
reference's unpublished SSU2 shape, option for option
(`libi2pd/RouterInfo.cpp:1350`-`:1466`), and the netdb's own second
qualification rule accepts it. The **runtime** owns the decision: the
**direct** form is tried first and the introducer-only form is the fallback
for a reachability refusal **only**, because a closed, unbound or poisoned
router is **broken**, not firewalled. The daemon matches on a **typed** form,
so it holds no copy of the publication rule, and the netdb's second builder
gets its first production caller. Two latent defects were fixed on the way,
both invisible until now because the path had no production caller: the
runtime's introducer-only builder could **never succeed** — it passed the
build time as the snapshot's evidence expiry, so the transport's own tested
gate withdrew every snapshot — and the runtime's install gate could not
admit the form at all, because it required every SSU2 address to name the
router's own bound **endpoint** and the introducer-only form has none. The
gate now binds the router's own identity and contact material **by the
address's form**. The snapshot's evidence expiry is the **earliest** expiry
among the published introducers, the family capability is derived from the
router's **bound** socket rather than hardcoded, and the counters
**distinguish** the two published forms and the withdrawal — the
empty-introducer-set reason, whose counter was permanently zero, is now
reachable. The **withdrawal** is unchanged: a firewalled router with no
introducer still publishes the netdb's ordinary zero-address record, where
the reference publishes an unpublished `s`+`i`+`v` form. The `C`
advertisement — this router advertising its **own** introducer role — is a
**third**, separate matter, not a fourth half of the composition. Nothing
is advertised.

The support inventory states the position precisely: of **118 surface
entries, 0 are advertised** — 113 `experimental`, 4 `deferred`, 1 `ready`
(`specs/support.toml`). The four deferred entries are
`i2np.tunnel-framing`, `i2np.garlic-data-framing`, `i2np.initial-bodies`, and
`tunnel.live-build`.

What exists today, and what is missing from it:

| Layer | Present | Missing |
|---|---|---|
| RouterInfo | signed build, periodic publication to floodfills with a fresh date and a correlated acknowledgement (`plans/closure/network-participation/515-status.md`–`519-status.md`), `router.version` 0.9.62 pinned to the implemented I2NP surface (`crates/i2pr-netdb/src/local.rs`), the version comparator and the minimum-peer floors with their **live** enforcement points (`503-status.md`) | **the published address is unqualified by default** — the opt-in is off, so the record carries the ordinary builder's address without the `caps` and `mtu` options the form carries; the **qualified** form exists behind the opt-in (**Plan 520**) and its **production** evidence route now exists too (**Plan 521** -- the router's own bounded peer test, so the third corroboration class can be earned outside the controlled activation); the **stock-peer** half is Plan 493's |
| I2NP | the specification's 14 messages plus `TunnelTest` (231) (`crates/i2pr-proto/src/i2np/header.rs`) | nothing on the wire; the gaps are role-level, not codec-level |
| Peers | the tiered peer-profile store with its failure detection, score and bounded selection policy (`488-status.md`), the knowledge reconcile into the two stores the router builds with (`506-status.md`), and the retention window with its prune (`507-status.md`) | the store's only **reader** remains Plan 433's never-constructed `NetDbTunnelCoordinator`, so the table's routing consumer is still Plan 433's blocked scope (`505-status.md`) |
| NetDb | the iterative lookup state machine with its deadline, peer budget, duplicate coalescing and suggestion merging (`crates/i2pr-netdb/src/lookup_engine.rs`), the floodfill-indexed routing table and its exploration job (`489-status.md`, `514-status.md`), and the live discovery spine with its routing-table consumer (`513-status.md`) | the **composition** that would make the lookup the router's ordinary path — Plan 433's blocked scope; the lookup surface itself is no longer deferred |
| Transports | SSU2 v2 with i2pd 2.61.0 direct interop; NTCP2 experimental and non-advertised; the SSU2 introducer role owner in the live inbound loop (`490-status.md`, `498-status.md`, `499-status.md`) | NTCP2 public activation (Plan 435); IPv6 interop debt; the **outbound peer-session pool is delivered** (`522-status.md`) — a bounded pool of outbound sessions to the peers the router already knows, behind the default-off `ssu2.peer_pool` opt-in, held open by an **outbound-only** keepalive; the **introducer acquisition is delivered** (`524-status.md`) — the router learns a peer's advertised introducer capability, asks such a peer for a relay tag over a session it already holds while it is firewalled, and records the answer as an authenticated introducer, behind the default-off `ssu2.introducer_request` opt-in; what remains is the pool's **dial scope** (the transport's own loopback/RFC1918 profile), the **publication** of the introducer set the router learns is **delivered** (`525-status.md`) -- the router publishes the validated introducer set in the specification's introducer-only address form, behind the same default-off `ssu2.advertise` opt-in; what remains is the pool's **dial scope** and the **stock-peer** half, which is Plan 493's |
| Roles | the router's **own** peer test (231) behind `ssu2.peer_test` (default off), with the responder on the live inbound path and a confirmed exchange recording the router's **own** reachability (`521-status.md`); reachability caps, the controlled floodfill service, the transit ingress owner (`crates/i2pr-daemon/src/{peer_test,transit_owner,floodfill}.rs`), the **introducer (Bob) role** behind `ssu2.introducer_service` (available, default off), and **transit participation** behind `[transit] participation` (default off) (`492-status.md`, `502-status.md`) | the **`caps=f` advertisement** — the floodfill role's advertisement is Plan 494, blocked on Plan 493's two-family evidence; nothing is advertised today |
| Clients | SAM 3.1/3.3, I2CP, Streaming, I2PControl — all loopback-only and default-off | non-loopback/remote I2CP, TLS/auth (deferred, not owned here) |

The consequence: `i2pr` can be *in* the network as a client of it, and it can
be *tested* against the network in a controlled mesh, but it cannot yet be
*relied upon* by the network. It cannot yet be **found** by a peer: the
**qualified** address exists (**Plan 520**) and the ordinary router can now
**earn** its own evidence in production (**Plan 521** -- the third
corroboration class is a **confirmed** peer test, and the router's own
bounded peer test supplies it), but the **stock-peer** half -- that a stock
peer qualifies the published record -- is Plan 493's, and no stock router
speaks the router-level 231 mechanism at all; and it now **holds peer sessions
between needs** — the publication's ordinary path is no longer the handshake path (**Plan 522** delivers a bounded outbound peer-session pool and the outbound keepalive it needs, behind a default-off opt-in); the router cannot carry another
router's
traffic on an ordinary profile, because transit participation is real but
default-off; and it cannot claim the floodfill role, because the advertisement
is Plan 494's and Plan 493's evidence is external. The reseed is no longer the
only way in — the discovery spine gives the router a live, bounded entry path —
but the two-family evidence that would make the router *dependable* is still
blocked externally.

## 5. Target architecture

The participant state, in the order a router must acquire it:

```text
reseed / cache            -> a seed set of RouterInfos
peer profile store        -> tiers, failure state, score; the selection inputs
routing table (bucket set)-> floodfills, indexed by distance to a date-keyed search key
exploration job           -> fills the bucket set with the closest known routers
lookup                    -> a DatabaseLookup over the table, answered by a peer
introducer (relay) role   -> answers a Relay Request so a firewalled peer is reachable
peer eligibility          -> the published API version decides who may be used
transit participation     -> the router relays TunnelData for others, under a policy
floodfill role            -> the router stores and serves the NetDb, last
```

Layering rules that each phase must respect:

- the **routing table is a protocol-layer object**: bounded buckets, bounded
  per-bucket size, bounded total, deterministic eviction, no runtime, no
  sockets, no timers;
- **exploration is a bounded job** with a deadline and a peer budget, driven
  by the daemon, and it may never grow the table without bound;
- **role owners are daemon-side** and each one is separately gated, separately
  observable, and separately revocable — a floodfill that loses health must
  drop `caps=f` and stop serving, and a transit participant that loses its
  share policy must stop relaying;
- **advertisement follows evidence**: a role may be *implemented* before it is
  *advertised*, and the advertisement is the last step of the last phase.

## 6. Dependency graph

```text
487 (passed) -> 488 peer profile store (passed)
                   -> 489 floodfill-indexed routing table + exploration (passed)
                        -> 490 SSU2 introducer (relay) role (passed)
                             -> 491 API-version floors + peer eligibility (passed)
                                  -> 492 transit participation posture (passed)
                                       -> 493 two-family public qualification
                                            -> 494 floodfill role + caps=f

503 is a corrective on 491 and consumes 497's routing-table consumer; it
   does not change the substrate order below.

493 additionally depends on the core-router-recovery chain:
   431/472/476/480 (authorized two-host topology) -> 433 (live composition)
   435 (NTCP2/SSU2 public activation) -> 436/437/438 (selection + role classes)
492 consumes M11's passed one-family qualification (Plan 268) and the
   transit posture in Proposal 170/322.
490 consumes the SSU2 session owner (Plans 161/162) and the RouterInfo
   publication path (Plan 285's controlled record).
489 consumes the NetDb foundation (Plans 102–106) and Plan 488's store.
488 consumes the NetDb foundation (Plans 102–106) and the bounded
   validated-RouterInfo store.
```

488–492 are **offline-testable** in a private mesh: they need no external
topology and no public bind. 493 is **environment-blocked** on the authorized
two-host topology that Plan 431 requires; 494 is blocked on 493's evidence.

**ADR 0043 ownership clarification (2026-12-06).** Plans 557, 559 and 560 are owned by this
roadmap because they are about **reach**: which addresses the transport may occupy, how a
reachability claim is corroborated, and what an advertisement must prove. They are **not** the
transport activation line. Plans 433/435 keep ownership of the NTCP2 transport's composition,
key lifecycle, selection and two-family fallback; Plan 558 (NTCP2's publication path) is filed
under `ntcp2-transport` for the same reason. The rule in this roadmap's preamble — that it
"does not own ... the transport activation line (Plan 434/435)" and "references them as hard
dependencies" — remains true and is **narrowed, not overturned**. None of the three plans flips
a default or advertises anything; ADR 0043 D5 makes advertisement a permit that refuses.

**Public join (2026-12-08).** Joining is Plan 574 under ADR 0046: while the process is up, a netdb of public routers, an SSU2 session to one of them, and ordinary participant I2NP on that session. A missing confirmed address, a missing store of this router's own record, a missing correlated self-lookup, a missing `DeliveryStatus`, a missing peer-test verdict, and an empty session table after graceful shutdown are not blockers. The sequence sits beside Plans 493 and 494 and does not replace them:

```text
432 + 551 + 557 → 570 (passed: reseeded floodfills are dial candidates; no socket)
                      → 571 (blocked: ADR 0043 R1 measurement, session-not-measured;
                             not the join, and not a blocker of 574)
549 + 571       → 572 (blocked: R2-public, delivery-status-not-measured;
                             addressability, not the join; does not block 574)
570 + 550       → 573 (passed: direct-host publication waits for a peer-test
                             confirmation; ADR 0045; that wait does not gate
                             sessions or other I2NP)
570 + 573       → 574 (passed: the 2026-12-14 join run; ADR 0046;
                             802 routers, 353 floodfill advertisers, SSU2 session to
                             peer 34c158da, participant DatabaseLookup before
                             graceful shutdown)
573             → 575 (passed: SessionConfirmed names the public address
                             or no host; ADR 0047)
575             → 576 (passed: a public peer answered the lookup)
550 + 573 + 575 → 577 (blocked: peer-test-not-confirmed; the
                       request names the external host, and the 2026-12-09
                       runs never installed it; not R2-public and not the join)

NTCP2-first (ADR 0049). Priority over 577. The other party is a router
already on the public network. Operating a second router does not pass.
583 (passed) and 584 (passed; inbound ShortTunnelBuild, transit stayed off)
583 → 585 (passed; exploratory tunnel, first hop NTCP2, peer that also publishes SSU2)
585 → 586 (passed; destination LeaseSet stored and fetched on NTCP2)
586 → 587 (blocked at not-integrating; Plan 589 passed and Plan 591 passed,
               so a tunnel drop retries; the 2026-12-14 valid attempt hit the
               five-minute early stop with one outbound tunnel and zero lookups)
584 → 588 (blocked; 30 minutes, exploration off, classless record,
              no inbound NTCP2 build; that window is not repeated)
589 (passed; persistent identity, reloaded netdb, exploratory
              growth of at least 3 floodfills; idle exploration stops)
590 (passed; the public record carries the bandwidth letter; no caps=f)
591 (passed; a stream resends on a replacement lease, at most 3 times)
589 + 591 → 587 (blocked at not-integrating; no source defect proven; successor:
              617, closed blocked at blocked-page-not-retrieved after its
              2026-12-20 window; Plan 589 gate opened with 31 in-budget
              lookups, but no destination tunnel or indexer fetch opened)
584 + 589 + 590 → 592 (blocked at exploration-slow; the 589 gate did not hold)
592 (blocked) → 595 (blocked at integration-not-established; three of six gate
               facts failed at the 30-minute budget)
595 (blocked) → 602 (blocked at integration-not-established; publication race
               fixed, five facts held, inbound 1 below 5)
602 (blocked) → 603 (blocked at integration-not-established; fresh gate on
               the grown 802-record classed store held cache 802, 6 tunnels,
               387 lookups, table 55→75, but inbound promotions 0 below 5;
               908 records at shutdown)
603 (blocked) → 604 (blocked at peer-test-not-confirmed; the 2026-12-17
               gate held all six facts, but Bob's Msg 4 named a Charlie
               with no validated record and no lookup path; 0 outcomes,
               0 forwarded cells) → 611 (blocked at integration-not-established;
               the 2026-12-17 gate held five of six facts, inbound promotions
               0 below 5, and 3 deferred/resolved produced 0 outcomes;
               774 records at shutdown) → 612 (blocked at integration-not-established;
               family-matched, observable out-of-session send; 3 accepted
               Msg 6 sends but 0 outcomes; inbound promotions 0 below 5;
               887 records at shutdown)
589 + 590 + 591 → 593 (passed; corrective: the records and the evidence agree)
583–592         → 594 (passed; corrective: the handoff floor, no widened contract)
590 + 592 + 594 → 596 (passed; corrective: the public record installs its classed
               dual-transport NTCP2 address and names the failing check)
592 (blocked)   → 597 (passed; corrective: graceful shutdown stops transit build
               admission; the log tier names the ingress transport)
574 + 523–537 + 550 → 598 (registered; public NAT hole-punching parity; awaits a
               firewalled public host)
161 (IPv6 debt) + pinned i2pd 2.61.0 → 599 (registered; IPv6 SSU2 independent
               interoperability; no public IPv6 claim)
570 + 580 + 582 + 583 + 585 → 600 (registered; a public NTCP2-only peer;
               the SSU2 pool keeps skipped_no_ssu2)
107/108/115/188 + pinned-source audit → 601 (registered; classic long and variable
               tunnel-build records; no crypto invention)
612 (blocked)     → 613 (closed blocked at blocked-integration-not-established;
                  stock-compatible three-party peer test landed and produced
                  a stock-confirmed outcome, but the six-fact gate failed
                  at cache 0/77, first routing-table tick 17 and inbound
                  0; no R) → 618 (passed; ADR 0053 fresh-confirmation
                  precedence, last post-load baseline and either-direction
                  NTCP2 links; public gate-only held all six facts, fresh
                  stock confirmation and classed N reachable=true; clean
                  shutdown, 565 records, identity unchanged, ports free)
613 (blocked)     → 614 (passed; Plan 618 passed closure satisfies the
                  corrective prerequisite; truthful SSU2 capability
                  publication with runtime-authored B and live-only C,
                  stock alphabet, stale B/C refusal, no new live window)
587 (blocked)     → 617 (closed blocked at blocked-page-not-retrieved;
                  public indexer-page successor ran after 615's accepted
                  ADR/closure; Plan 589 gate opened with 31 in-budget
                  lookups, but no destination tunnel or indexer fetch
                  opened; 613/614/616 independent) → 619 (blocked at
                  blocked-page-not-retrieved; corrected build peer built
                  destination pair and emitted signed store over NTCP2
                  first hop, gate opened, both indexer lookups sent, 8
                  leaseset2 stores recovered, 0 accepted streamable LS2;
                  owner is validated-LS2/Ed25519-only signature path on
                  legacy seeds; clean shutdown, 490 records, ports free)
615 (passed)      → 617 (the blocked trial-destination build gap is
                  source-owned by trial_destination.rs; no new production
                  code, local indexer or clearnet replay) → 619 (corrective
                  to the trial-destination build peer/delivery path; closed
                  blocked on legacy LeaseSet2 validation, not build/delivery)
616 (passed)      → independent of 613, 614, 617 and 619 (bounded on-demand
                  transit delivery and terminal telemetry;
                  deterministic/loopback only)
620 (passed)      → 621 (passed; verification-only DSA-SHA1 and
                  ECDSA-SHA256-P256 LeaseSet2 signatures with reviewed
                  dsa/p256/sha1 dependencies (ADR 0054); Ed25519 default
                  and validation order unchanged; windows 621-626 recorded 0
                  typed rejections; window 626 sent both page SYNs over
                  NTCP2 and retrieved the notbob page; i2p-projekt SYN
                  timeout open; no advertisement)
621 (passed)      → 622 (passed; trial-destination NTCP2-only build peer and
                  delivery, hybrid bound New Session application clove, 15 s
                  pending handshake expiry, sanitized page stages; shares
                  window 626 accepted evidence; i2p-projekt SYN timeout
                  open; no advertisement)
623 (passed)      → pinned-source audit of i2p-projekt's NTCP2 address and
                  lease gateways; two of three stored RouterInfos carry the
                  required fields, ea1bba75 absent, no LeaseSet2 persisted;
                  all three leases attempted; outer ntcp2 targets first hop
                  0c0068bf; remote OBEP/gateway boundary open; no
                  production change or new window)
624 (passed)      → typed OBEP/gateway boundary counters and the
                  SYN-timeout oracle: bounded i2pr-owned gateway boundary
                  probe (RouterInfo, NTCP2 address, bounded dial,
                  authenticated link, canonical TunnelGateway delivery
                  outcome, reply deadline) mapping to (a), (b), (c),
                  remote-obep-leg or unresolved, plus a bounded
                  explicit-request dial resolution outside the 256-record
                  snapshot; window 627 recorded 8 attempts across 8
                  prefixes (6 gateway_router_info_missing, 2 linked with
                  accepted delivery and elapsed reply deadline, 0
                  terminated, 0 refused, 0 unresolved), aggregate oracle
                  (c) no_inbound_syn_ack, no positive remote-obep-leg,
                  page_retrieved=0; the gateway inbound/return path and
                  the missing RouterInfo records are the next owners; no
                  advertisement)
625 (passed) → type the return-path boundary and the own-inbound-tunnel
                  echo: typed inbound dispatch/garlic/streaming/SYN-ACK
                  counters per destination, exact per-probe reply
                  attribution (destination prefix and lease expiration
                  baseline, new post-acceptance same-destination SYN-ACK
                  within the 180 s trial page deadline), and a bounded
                  own-inbound-tunnel echo control over the published own
                  lease; window 628 on unchanged identity 2ec1012d recorded
                  689 inbound messages considered (116 accepted TunnelData
                  outcomes, 117 garlic messages recovered, 390 unknown-tunnel
                  errors), 91 authenticated streaming packets and 1 accepted
                  SYN-ACK on notbob (6e27989e), none on i2p-projekt
                  (a0ce38ce, deadline), one echo attempt with an established
                  NTCP2 link and accepted delivery but no echo received before
                  its 180 s reply deadline, all 8 gateway probes
                  gateway_router_info_missing, oracle
                  no_ntcp2_link_router_info_missing with oracle_positive=0,
                  page_retrieved=0; inconclusive for the own-OBEP
                  return-path separation; sanitized evidence
                  ntcp2-return-path-boundary-2026-12-24.txt accepted by
                  check-public-join-return-path-boundary-evidence.sh;
                  own-inbound gateway/echo path, RouterInfo acquisition for
                  sampled gateway prefixes, and (b) termination seam remain
                  separate owners; no advertisement)
626 (passed) → fix the inbound ECIES ratchet key-trim panic: typed
                  TagSetIndexTrimmed below the retained key base,
                  manager-owned bounded out-of-order tag window with an
                  800-index trim-behind watermark matching pinned i2pd
                  2.61.0, deterministic before/after tests; window 629 on
                  unchanged identity 2ec1012d retrieved the notbob page
                  (http_status=200, body_bytes=261936, entries=486, first
                  hop ntcp2), returned the own-inbound echo
                  (echo_inbound_received=1), recorded 0 panics and 150
                  authenticated/accepted streaming packets, 60/60 trial
                  sends over ntcp2; i2p-projekt still deadline with
                  syn_ack_seen=false, 6/8 gateway probes
                  gateway_router_info_missing (5a1e4c1b accepted delivery
                  and reply deadline, 29e18529 dial deadline), oracle
                  no-inbound-with-own-return-path-proven with
                  oracle_positive=false; clean shutdown with
                  integration_store_count=222, identity unchanged, ports
                  free; next owners: i2p-projekt SYN timeout, RouterInfo
                  acquisition, accepted-delivery/gateway return path, and
                  (b) termination seam; no advertisement)
627 (passed)      → observe LeaseSet2 lease gateways and attribute trial
                  replies: per-LeaseSet2 lease-gateway summary and
                  per-lease gateway prefix, local RouterInfo presence,
                  expiry and remaining seconds at ingest; destination
                  prefix on admitted trial sends and gateway-probe
                  samples; reply-wait counts dispatched SYN-ACK reports
                  without double-counting page-task stage observations;
                  window 630 recorded 3 summaries and 9 per-lease rows
                  (own de8e5689 present, all 8 remote gateways
                  router_info_present=false), 57/57 destination-attributed
                  sends, 8 destination-attributed probe samples, all 8
                  probes gateway_router_info_missing, notbob page
                  retrieved (200, 173744 bytes, 322 entries, ntcp2),
                  i2p-projekt deadline with syn_ack_seen=false and 0
                  inbound arrivals, echo_reply_deadline_elapsed=1, 61
                  ecies_authentication rejections, oracle
                  no_ntcp2_link_router_info_missing with
                  oracle_positive=false; clean shutdown 317 records,
                  identity unchanged, ports free; next owners RouterInfo
                  acquisition/validation for the 8 sampled gateways,
                  i2p-projekt SYN timeout, own-inbound echo observation
                  and (b) termination seam; no advertisement)
628 (passed) → resolve lease-gateway RouterInfos before gateway probing:
                  wire the existing shared discovery spine into the trial
                  runner; for a sampled gateway missing from the local
                  validated store, request one bounded targeted
                  resolution at probe start (one outstanding at a time,
                  refusal retries capped at three calls in a fixed 12 s
                  wait) and hold the begun attempt instead of immediate
                  RouterInfoMissing; record arrival uses the existing
                  admission/dial path, wait expiry keeps RouterInfoMissing,
                  shutdown keeps ProbeUnresolved, discovery: None preserves
                  existing behavior, lease expiry stays at delivery;
                  GatewayBoundaryCounts, oracle, shared spine limits and
                  Plan 625 checker/evidence and Plans 626/627 closures
                  unchanged; window 631 recorded 6/6 requested and resolved
                  (0 refused, 0 wait-expired), zero router-info-missing
                  terminals, five links with accepted delivery, one dial
                  deadline, five unproven probe reply waits, gateway oracle
                  no_inbound_syn_ack, notbob page retrieved, own-inbound echo
                  returned, i2p-projekt deadline, return-path oracle
                  no-inbound-with-own-return-path-proven with
                  oracle_positive=false, clean shutdown 344 records,
                  identity unchanged, ports free; next owners accepted-
                  delivery return path, i2p-projekt SYN timeout, echo
                  observation and (b) termination seam; no advertisement)
629 (passed) → probe gateway-boundary samples from SYN sends only:
                  forward corrective for window 631's payload-kind confound:
                  the probe sampled the first admitted send per gateway while
                  the reply wait proves only on a new same-destination
                  post-acceptance SYN-ACK; capture only OutboundPacketKind::Syn
                  sends (non-SYN sends return before slot/bound/dedup
                  bookkeeping), add send_kind to GatewayProbeSample and log
                  send_kind=Syn; GatewayBoundaryCounts (27 fields), oracle,
                  terminal invariant, bounds, first-per-gateway dedup,
                  RouterInfo wait, reply waits and echo unchanged; window 632
                  recorded five send_kind=Syn samples (29 Ack and 1 Data
                  produced none), three requested/resolved lookups, five
                  links with accepted delivery, five unproven 180 s reply
                  waits, four other-destination and one pre-delivery SYN-ACK
                  ignored, gateway oracle no_inbound_syn_ack, return-path
                  oracle inbound-rejected-ecies_authentication with 90
                  ecies_authentication rejections and oracle_positive=false,
                  notbob page retrieved (HTTP 200, 180055 bytes, 334 entries),
                  i2p-projekt deadline, echo reply-deadline elapsed, clean
                  shutdown 551 records, identity unchanged, ports free; five
                  remote lease-gateway prefixes unsampled (three Data/Ack
                  only); next owners probe reply attribution after SYN-only
                  sampling, i2p-projekt SYN timeout, inbound
                  ecies_authentication rejections, echo and (b) termination
                  seam; no advertisement)
630 (passed) → exact probe reply attribution and fresh SYN probe:
                  forward corrective for window 632's cumulative-baseline
                  over-count (one notbob SYN-ACK counted by four concurrent
                  waits and again pre-delivery; correction forward-only) and
                  replay confound (all five probes reused sampled garlic bytes
                  whose ECIES tag or new-session ephemeral could be consumed);
                  event-time bounded wait registry (at most one wait per
                  SYN-ACK event, matched/other_stream/unidentified partition
                  summing to seen, stage/report pairing once, pre-delivery
                  drained once, other-destination and arrivals/rejections
                  counted once, active-wait cap refusal, oracle positive
                  requires matched); fresh probe SYN built at delivery time via
                  StreamingManager::build_probe_syn_request with bounded
                  observed-SYN-ACK originator-id ring, routing pin accessors
                  and compose_router_probe_syn (current session form, headroom
                  refusal, pin restore, selected-lease verification, typed
                  refusal terminal without replay fallback); exclusive
                  delivery-writer accepted/refused/unobserved ticket counters;
                  GatewayBoundaryCounts (27 fields), gateway oracle, terminal
                  invariant and bounds unchanged; window 633 on unchanged
                  identity/trial recorded seven SYN samples, four fresh
                  compositions (three new-session, one existing-session), two
                  NoSessionHeadroom refusals, one RouterInfo wait expiry, four
                  accepted deliveries and writer-accepted unproven 180 s waits
                  (partition 0/0/0, two other-destination and two pre-delivery
                  ignored), nine same-destination inbound arrivals all rejected
                  ecies_authentication, gateway oracle no_inbound_syn_ack,
                  return-path oracle inbound-rejected-ecies_authentication with
                  10 total garlic ecies_authentication rejections and
                  oracle_positive=false, notbob page retrieved (HTTP 200, 74084
                  bytes, 137 entries), i2p-projekt deadline, echo
                  reply-deadline elapsed, clean shutdown 727 records, identity
                  unchanged, ports free; next owners fresh-probe reply
                  separation, i2p-projekt SYN timeout, inbound
                  ecies_authentication rejections, echo and (b) termination
                  seam; no advertisement)
631 (passed) → inbound ECIES rejection form, pre-headroom pending expiry
                  and shutdown garlic accounting:
                  forward observability and bounded correction for window 633's
                  first open facts: add InboundEciesForm
                  (new-session-reply/existing-session/new-session-candidate)
                  and InboundAuthenticationFailureCounts on
                  DestinationDispatcher incremented only on
                  AuthenticationFailed, carry garlic_rejection_form on
                  RouterInboundDispatchReport without changing
                  InboundDispatchError, add per-form garlic/probe-reply
                  counters, per-wait accumulation and sanitized snapshot fields
                  in the return-path boundary; keep the 19 rejection classes,
                  oracle, bounds and GatewayBoundaryCounts (27 fields)
                  unchanged; expose expire_pending_handshakes and call it in
                  compose_router_probe_syn before planned_outbound_form and the
                  pending + 1 >= max headroom check (15 s window unchanged);
                  drain queued probe_garlic in
                  finalize_gateway_probe_on_shutdown into
                  garlic_discarded_before_dispatch; deterministic tests include
                  pre-fix failing headroom-expiry and shutdown-discard tests;
                  window 634 on unchanged identity/trial recorded four SYN
                  samples, 4/4 RouterInfo lookups resolved on attempt 1, three
                  fresh new-session compositions and 0 refusals, three accepted
                  deliveries with writer-accepted unproven 180 s waits
                  (partition 0/0/0, two other-destination ignored, zero
                  same-destination arrivals), 96 reports + 14 queue-full + 8
                  shutdown-discarded = 118 recovered, 8 ecies_authentication
                  rejections all new-session-candidate (other 18 classes 0, 0
                  during probe waits), gateway oracle no_inbound_syn_ack,
                  return-path oracle own-gateway-control-unproven-with-trial-return
                  with oracle_positive=false, notbob page retrieved over ntcp2
                  (HTTP 200, 156499 bytes, 290 entries), i2p-projekt deadline
                  with zero inbound arrivals, echo reply-deadline elapsed,
                  clean shutdown with 761 records, identity unchanged, ports
                  free; next owners inbound new-session-candidate rejections,
                  fresh-probe reply separation, i2p-projekt SYN timeout, echo
                  and (b) termination seam; no advertisement)
632 (passed) → inbound ECIES rejection tag provenance:
                  forward diagnostic for window 634's first open fact (all 8
                  garlic ecies_authentication rejections were
                  new-session-candidate with unknown tag provenance): added a
                  bounded in-memory 512-entry tag-removal history and read-only
                  InboundTagProvenance query on EciesSessionManager with nine
                  fixed labels (live pending-reply and paired-inbound state,
                  specific removal origins, unmatched), captured provenance
                  before mutation, added
                  InboundAuthenticationFailureProvenanceCounts incremented only
                  on AuthenticationFailed, carried garlic_rejection_provenance
                  on RouterInboundDispatchReport, logged destination prefix and
                  label, and added garlic/probe-reply provenance counters and
                  18 sanitized snapshot fields in the return-path boundary;
                  kept classification, acceptance, tag consumption, 15 s
                  timeout, headroom, retry, resync, crypto, wire, config, 19
                  rejection classes, form counters, GatewayBoundaryCounts
                  (27 fields), oracles, bounds and echo unchanged; labels are
                  local tag-state facts only; window run-indexer-635 recorded
                  227 dispatches (179 authenticated, 48 rejected) with all 48
                  ecies_authentication rejections new-session-candidate on
                  destination 6e27989e and provenance 1 pending-reply-accepted
                  plus 47 unmatched, aggregate garlic and probe-reply
                  provenance matching form and class totals, 253 recovered
                  including the one echo-absorbed reply, four fresh new-session
                  probes delivered with unproven waits, page retrieved, echo
                  received, clean shutdown with 431 records, identity/trial/
                  overlay unchanged, ports free; next owners candidate-form
                  rejection origin including the single pending-reply-accepted
                  case, fresh-probe reply separation, i2p-projekt SYN timeout,
                  echo and (b) termination seam; no advertisement)
```

Plans 433, 435, 493, and 494 keep their recorded blockers. Plan 548 stays the isolated-lab deadlock. Plan 549 stays the path-sustain dependency of 572 and is not a dependency of 574, 575, 576, or 577. Plan 573 does not unblock 571, 572, 493, or 494. Plan 574 passed on 2026-12-14 (802 routers and 353 floodfill advertisers at baseline, SSU2 session peer `34c158da`, participant DatabaseLookup handed before graceful shutdown) and does not measure R1 or R2-public and does not unblock 493 or 494. Plan 575 is closed: this host's public IPv4 is `96.236.59.180`, and SessionConfirmed names that address or the unpublished form, not `192.168.182.143`. Plan 576 passed: one public peer answered the participant lookup. Plan 577 is blocked at `peer-test-not-confirmed`: the request names the external host, and the 2026-12-09 runs never installed it. Neither 575, 576, nor 577 unblocks 493 or 494. Plan 577 does not block Plans 583–594. ADR 0042 D1 has no plan. Either-transport participation is ADR 0048 and Plans 578–582, closed on the NTCP2 roadmap. NTCP2-first participation is ADR 0049 and Plans 583–594. Plan 589 passed: it is the integration gate. Plan 590 passed: the public record carries the bandwidth letter. Plan 591 passed: a stream retries a dropped tunnel. Plan 587 is blocked at not-integrating after its 2026-12-14 valid attempt stopped at the Plan 589 five-minute early stop (one outbound exploratory tunnel, zero exploratory lookups sent, gate never opened, page not retrieved; the first full pair installed only during drain at 22:52:51Z and is excluded; clean shutdown at 23:01:08Z, identity `2ec1012d` unchanged, 802 records, ports free; no source defect proven; successor: Plan 617, closed blocked at `blocked-page-not-retrieved` after its 2026-12-20 window (Plan 589 gate opened with 31 in-budget lookups, but no destination tunnel or indexer fetch opened), no unchanged replay). Plan 592 is blocked at exploration-slow, does not repeat Plan 588, and left the record classless because its classed install was refused with a lossy reason. Plan 595 is the blocked store-independent successor: its 2026-12-14 run measured six facts with three failures at the 30-minute budget (loaded cache 77 below 500, first routing-table tick 25 below 40, inbound NTCP2 promotions 0 below 5), so no hour ran; Plan 602 fixed the publication-start race that could skip the classed NTCP2 install and held five of six facts on 2026-12-14 (cache 692, 8 exploratory tunnels, 423 lookups, routing table 54→76) but closed blocked at `integration-not-established` with 1 inbound promotion below 5 and 795 records at shutdown; Plan 603 ran its fresh gate on the 802-record store and held five of six gate facts (cache 802, 6 exploratory tunnels, 387 lookups, routing table 55→75) but inbound NTCP2 promotions were 0 below floor 5, so it closed blocked at `integration-not-established` with 908 records at shutdown; Plan 604 ran its fresh gate on 2026-12-17 and held all six facts (fresh baseline 529, 6 exploratory tunnels, 524 lookups, routing table 47→74, 5 inbound promotions) with classed install `class_letter=N reachable=false`, but closed blocked at `peer-test-not-confirmed` with 0 outcomes, 18 `no_charlie_record` refusals and 0 forwarded cells; Plan 611 ran its 2026-12-17 gate on the fresh 662-record store and held five of six facts (6 exploratory tunnels, 294 lookups, routing table 47→66) with classed install `class_letter=N reachable=false`, but inbound promotions were 0 below 5 and the deferred path produced 3 deferrals, 3 resolutions and 0 outcomes, so it closed blocked at `integration-not-established` (774 records at shutdown); Plan 612 ran its 2026-12-18 gate on the fresh 774-record store and held five of six facts (6 exploratory tunnels, 479 lookups, routing table 51→79) with classed install `class_letter=N reachable=false`, but inbound NTCP2 promotions were 0 below 5; its send fix is observable (3 in-budget deferrals and resolutions, 0 `charlie_send` refusals, 0 send failures) yet 0 outcomes and no `R` followed, so it closed blocked at `integration-not-established` with 887 records at shutdown; successor: Plan 613, closed blocked at `blocked-integration-not-established` (stock-compatible three-party peer test landed, a stock-confirmed outcome was observed, the six-fact gate failed and no `R` was earned). Plan 614 closed passed at `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records` after Plan 618's passed closure (ADR 0053; truthful SSU2 capability publication with runtime-authored live eligible `B`, live-only `C`, stock-aware local qualifiers and typed stale `B`/`C` refusal; no new live window); Plan 615 passed deterministic/loopback direct exploratory DatabaseLookup and peer rotation (ADR 0052); Plan 616 passed deterministic/loopback bounded on-demand transit delivery and terminal telemetry; Plan 617 ran after Plan 615's closure and closed blocked at `blocked-page-not-retrieved` (Plans 613, 614 and 616 are independent); Plan 618 closed passed on 2026-12-20 (ADR 0053; public gate-only held all six facts, fresh stock confirmation and classed `N` `reachable=true`, 565 records at shutdown); and Plan 619 closed blocked at `blocked-page-not-retrieved` (corrected destination build/delivery emitted its signed store over NTCP2 and both indexer lookups sent, 8 recovered `leaseset2` stores, 0 accepted streamable LeaseSet2; source-identified legacy-LeaseSet2/Ed25519-only validation owner, exact failing stage unlogged; plans 613/614/616 independent of 617/619). The 2026-12-12 audit of `197f59e4` registered two correctives: Plan 593 passed, making the 588–591 records and the 589 evidence agree, with a committed two-process driver, the §4.2 shutdown comparator, and `new_floodfills` equal to the distinct stored prefixes, and the shutdown count already existed as `integration_store_count`, so no production field was added; Plan 594 passed, taking the line's tree to a green workspace clippy floor and closing the `O` hole in the published `caps` authority without widening a builder contract. Neither replaces 587 or 592, and neither changes a status token. The follow-up registration of 2026-12-14 adds two correctives to Plan 592's findings and four parity plans. Plan 596 passed: the classed dual-transport NTCP2 install derives a qualified SSU2 published address and names the failing check and branch, with a bounded live observation installing class `N` on 2026-12-14. Plan 597 passed: graceful shutdown clears the shared admission flag and the transit owner refuses new builds with a typed shutdown reason while keeping established transit forwarding until cancellation, and the log tier names the ingress transport. Plan 598 owns public NAT hole-punching from an operator-authorized firewalled host; Plan 599 owns IPv6 SSU2 independent interoperability against pinned i2pd 2.61.0 without a public IPv6 claim; Plan 600 owns a public NTCP2-only peer; Plan 601 owns classic long and variable tunnel-build records after a pinned-source audit. Plans 596 and 597 passed; Plan 602 is blocked at integration-not-established; Plans 598–601 are registered; Plan 611 ran and closed blocked at integration-not-established, and Plan 612 ran its 2026-12-18 gate and closed blocked at integration-not-established (send fix observable, 3 accepted Msg 6 sends, 0 outcomes, inbound promotions 0 below 5, 887 records at shutdown); Plan 613 ran and closed blocked at `blocked-integration-not-established` (stock-confirmed outcome and `confirmed_external_installed` observed, six-fact gate failed at cache 0/77, first table tick 17 and inbound 0, no `R`); Plan 614 closed passed at `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records` after Plan 618's passed closure (ADR 0053; truthful SSU2 capability publication with runtime-authored live eligible `B`, live-only `C`, stock-aware local qualifiers and typed stale `B`/`C` refusal; no new live window); Plan 615 passed deterministic/loopback direct exploratory DatabaseLookup and peer rotation (ADR 0052); Plan 616 passed deterministic/loopback bounded on-demand transit delivery and terminal telemetry; Plan 617 ran after Plan 615's closure and closed blocked at `blocked-page-not-retrieved` (Plans 613, 614 and 616 are independent); Plan 618 closed passed on 2026-12-20 (ADR 0053; public gate-only held all six facts, fresh stock confirmation and classed `N` `reachable=true`, 565 records at shutdown); and Plan 619 closed blocked at `blocked-page-not-retrieved` (corrected destination build/delivery emitted its signed store over NTCP2 and both indexer lookups sent, 8 recovered `leaseset2` stores, 0 accepted streamable LeaseSet2; source-identified legacy-LeaseSet2/Ed25519-only validation owner, exact failing stage unlogged; plans 613/614/616 independent of 617/619); Plan 621 closed passed at `passed-verify-legacy-leaseset2-signatures` (DSA-SHA1 and ECDSA-P256 verification with reviewed dsa/p256/sha1 dependencies (ADR 0054); RFC 6979 P-256 and independently generated DSA vectors; 0 typed rejections in windows 621-626; window 626 sent both page SYNs over NTCP2 and retrieved the notbob page over NTCP2; i2p-projekt SYN timeout open); and Plan 622 closed passed at `passed-public-ntcp2-first-hop-indexer-page` (corrective to blocked Plan 619; NTCP2-only trial build peer and delivery, hybrid bound New Session application clove, 15 s pending handshake expiry, sanitized page stages; window 626 gate open, 52/52 trial sends over NTCP2, notbob page HTTP 200 with 261936 bytes and 486 entries; sanitized evidence accepted; i2p-projekt SYN timeout open); none changes an existing status token or claims advertisement.


## 7. Milestones

One row per plan. `i2pr token` is the authoritative classification (newest
status wins on conflict); `state` is the codegg-registry projection.
Filenames keep global i2pr numbers.

| Plan | State | i2pr token | Implementation | Closure |
|---|---|---|---|---|
| 488 | closed | passed-peer-profile-store | `plans/implementation/network-participation/488-peer-profile-store.md` | `plans/closure/network-participation/488-status.md` (implementation `c796bb0f`) |
| 489 | closed | passed-floodfill-indexed-routing-table | `plans/implementation/network-participation/489-floodfill-indexed-routing-table-and-exploration.md` | `plans/closure/network-participation/489-status.md` (implementation `40a15a87`) |
| 490 | closed | passed-ssu2-introducer-relay-role | `plans/implementation/network-participation/490-ssu2-introducer-relay-role.md` | `plans/closure/network-participation/490-status.md` (implementation `8a170ae4`; floor-caught fixes `0f5ba473` and `431ece6e` committed separately) |
| 491 | closed | passed-api-version-floors-and-peer-eligibility | `plans/implementation/network-participation/491-api-version-floors-and-peer-eligibility.md` | `plans/closure/network-participation/491-status.md` (implementation `dc36e2d7`; floor-caught fixes `c195f363` and `27c20b9c` committed separately) |
| 492 | closed | passed-transit-participation-posture | `plans/implementation/network-participation/492-transit-participation-posture.md` | `plans/closure/network-participation/492-status.md` (implementation `d287635e`; floor-caught fixes `279f6ae4` and `f0e44798` committed separately) |
| 493 | blocked | registered-two-family-public-participation-qualification | `plans/implementation/network-participation/493-two-family-public-participation-qualification.md` | `plans/closure/core-router-recovery/495-status.md` (`passed-peer-eligibility-gate-and-first-failure-owner`) — the peer-eligibility gate and the first-failure-owner outcome taxonomy; the gate dependency is discharged and Plan 493 remains blocked on the authorized two-host topology and Plan 435 |
| 494 | blocked | registered-floodfill-role-and-caps-f-advertisement | `plans/implementation/network-participation/494-floodfill-role-and-caps-f-advertisement.md` | — |
| 497 | closed | passed-netdb-participation-consumer-phase | `plans/implementation/network-participation/497-netdb-participation-consumer-phase.md` | `plans/closure/network-participation/497-status.md` (implementation `7183f0fb`; the coordinator-level consumer is proven by the discriminator, and the production composition of the coordinator into the daemon's service graph stays Plan 433's blocked scope. **Plan 513 discharges M2 and limitation 1's read half:** the shared routing-table consumer now has a production reader — the live RouterInfo-kind lookup consults the table as a **preference**, never narrowing it, with every fallback counted by reason. The **stock-peer** half stays Plan 493's. **Plan 497's closure record is not rewritten.**) |
| 498 | closed | passed-ssu2-introducer-role-owner-in-the-live-inbound-loop | `plans/implementation/network-participation/498-ssu2-introducer-role-owner-in-the-live-inbound-loop.md` | `plans/closure/network-participation/498-status.md` (implementation `b362108c`; Plan 490 Medium #1 discharged, and Plan 490's prescription corrected — the live drain in `lib.rs` is the mandatory half; Plan 490 Medium #2 stays open) |
| 499 | closed | passed-introducer-live-tag-request-and-carriage | `plans/implementation/network-participation/499-ssu2-introducer-live-tag-request-and-relay-block-carriage.md` | `plans/closure/network-participation/499-status.md` (implementation `99bc4603`; **Plan 490 Medium #2 discharged** — the relay tag is now issued to the **handshake-authenticated** session peer and the produced block is carried onto a live session; the **live three-party UDP mesh** shows the introduction completing end to end) |
| 500 | closed | passed-lookup-peer-budget-enforcement | `plans/implementation/network-participation/500-lookup-peer-budget-enforcement.md` | `plans/closure/network-participation/500-status.md` (implementation `6b7fe052`; **Plan 497 L2 discharged** — the declared per-lookup peer ceiling is now enforced in the engine's single attempt site, narrowing **attempts, never candidates**) |
| 501 | closed | passed-transport-runtime-boundary-section | `plans/implementation/network-participation/501-transport-runtime-boundary-section.md` | `plans/closure/network-participation/501-status.md` (implementation `ac7c7897`; **Plan 490 Low #4 and Plan 497 L1 discharged** — the transport crates get a **normalised**, socket-keyed boundary section with an explicit address-value allow-set; the raw grep was fail-open for a grouped `use` and over-broad for an ungrouped one) |
| 502 | closed | passed-transit-owner-in-the-product-composition | `plans/implementation/network-participation/502-transit-owner-in-the-product-composition.md` | `plans/closure/network-participation/502-status.md` (implementation `de796b73`; **Plan 492 F2 discharged** — the daemon's existing transit data-plane owner is installed in the production composition behind the existing default-off `[transit] participation` opt-in, so an opted-in router admits and accounts for transit traffic instead of relaying nothing; advances **Plan 436 WP3** source-side only, and Plan 436 stays blocked on Plan 433. The M11 boundary rule is **strengthened** to guard the installed owner rather than a module name plus a no-op probe, and the script's own production scan is **unfail-opened**: 58 158 production lines across the daemon had been invisible to all seven pre-existing rules) |
| 503 | closed | passed-live-dsm-version-gate-and-peer-eligibility-receipt | `plans/implementation/network-participation/503-live-dsm-version-gate-and-peer-eligibility-receipt.md` | `plans/closure/network-participation/503-status.md` — **Plan 491 F1 discharged**. Plan 491's *second* obligation (*minimum floodfill peers will send DSM to*) is enforced **nowhere in production**: the router's two live `DatabaseStore` sends select floodfills by XOR distance alone (`crates/i2pr-daemon/src/service_product.rs:6513-6528` and `destination_tunnels.rs:912` → `i2pr-netdb/src/lookup_policy.rs:257`) and never consult `dsm_target_eligibility`, because the coordinator that enforces it (`NetDbTunnelCoordinator`) is never constructed — Plan 433 owns that composition and is blocked. The plan delivers one shared, runtime-neutral version-gated floodfill selection, gates both live DSM paths on it, and makes the live build gate and the live DSM gate each produce Plan 491's `VersionEligibilityReceipt` in a bounded live-owned log published through `InspectionHandles`. Advertises nothing |
| 504 | closed | passed-live-tunnel-liveness-in-the-product-composition | `plans/implementation/network-participation/504-live-tunnel-liveness-in-the-product-composition.md` | `plans/closure/network-participation/504-status.md` — **closed**. Plan 185's tunnel liveness scheduler had **never been constructed by the production daemon**: it was the only public module in the daemon crate with zero production consumers, so the router did not notice that a tunnel pair it depended on was dead and did not rebuild it. Plan 504 installs the scheduler in the product composition, drives it on the existing tick, routes the live inbound path through the existing liveness seam, and recovers a failed pair. The correlation is **authenticated** — the dispatcher carries the acknowledged-message id and the scheduler credits exactly the probe that carried it — and the **proven-pair gate** means a pair that has never answered is never torn down. Plan 185's closure record's claim that the daemon pump already calls that seam was false of the tree it described; Plan 185's record is **not** rewritten and the correction lives here and in the registry's row. The daemon installs **no exploratory tunnels** yet, so the scheduler tracks zero pairs today: installed and inert, not broken. Advertises nothing |
| 505 | closed | passed-exploratory-build-driver-in-the-product-composition | `plans/implementation/network-participation/505-exploratory-build-driver-in-the-product-composition.md` | `plans/closure/network-participation/505-status.md` — **closed**. Plan 504 installed the tunnel-liveness scheduler in the live product, but the **population it watches did not exist**: `ExploratoryBuildCoordinator::submit` had **zero production callers**, so the daemon installed no exploratory tunnels and the scheduler tracked zero pairs — installed and inert. The mechanism was complete; only its inputs were missing: `rebuild_exploratory` was already a complete first-build driver with the peer-selection step removed. Plan 505 installs the driver that names a peer through Plan 491's version-gated selection, builds through the single existing build path, installs the result, and records the outcome into the peer-profile store — which is the write side Plan 497 limitation 5 recorded as open, and which also makes the store non-empty for the first time in a live router. The outcome map is total over all fourteen coordinator variants and separates a **peer fault** from a **local condition**: the router's own faults are counted and produce no peer-profile write. It runs on the **existing** tick behind an operator opt-in that is **off by default** — because the transport cannot dial a public deployment's peers — and it does not widen the transport's loopback / private-LAN dial scope. Plan 497 limitation 5 is **partially** discharged: the store is fed, written and read, but the routing table's only reader remains Plan 433's blocked coordinator. Advertises nothing |
| 506 | closed | passed-peer-knowledge-reconcile | `plans/implementation/network-participation/506-peer-knowledge-reconcile.md` | `plans/closure/network-participation/506-status.md` -- **closed**. A peer the router accepts on a **live** session is known **only to the bootstrap NetDB**: the destination coordinator's authoritative store and the peer-profile store are seeded once at startup and never again, so the population Plan 505's driver draws from does not grow. The router does **not** learn peers from a NetDB lookup (a `DatabaseSearchReply` carries hashes only, and the router runs no RouterInfo-kind lookup) -- the live-learned RouterInfos are exactly the unsolicited `DatabaseStore`s. Plan 506 installs one bounded reconcile **owned by the product**, on the **existing** tick, that snapshots the bootstrap under its lock, releases it, then writes through the canonical `insert_validated_router_info` and `learn_all` -- counting every outcome by reason, with a capacity refusal counted and never fatal, and with the three locks taken in one order and never nested. It also removes the **duplicate ingest** (the unsolicited store was written twice per accepted message), and records the **selection-set change** as a finding: the destination projection is a hash-ordered 256-prefix, so a refresh can change *which* peers the build path sees. The cadence reuses the **existing** NetDB participation maintenance period, so there is one source of truth and no second configuration knob. Advertises nothing
| 507 | closed | passed-netdb-retention-policy | `plans/implementation/network-participation/507-netdb-retention-policy.md` | `plans/closure/network-participation/507-status.md` -- **closed** — the router's peer records must not outlive the router's own acceptance window, and the NetDB must turn over instead of freezing. `RouterInfoStore::prune` — the tree's own *explicit prune over silent eviction* operation — has **zero production callers**: its only caller is its own unit test. Both live stores grow without bound and freeze at their quota: the bootstrap NetDB is fed by every accepted unsolicited store and the destination coordinator's store by Plan 506's reconcile, and `RouterInfoStore::insert` refuses at the quota and never evicts — so once a store is full the router refuses every new peer **permanently**. The retention rule also **disagrees** with the acceptance rule: the router refuses a RouterInfo older than `DEFAULT_MAX_AGE` (24 h) yet retains one indefinitely. Plan 507 installs one bounded, product-owned prune on the **existing** participation cadence, reusing the tree's own acceptance window — **no new configuration key** — with the ordering *prune the bootstrap and snapshot under one lock, prune the destination store, then reconcile*, every prune counted by reason. It closes Plan 506's recorded *the destination store refuses at capacity and never evicts* limitation. **The plan's own ordering wording was corrected against what landed:** the plan of record said *prune the bootstrap and snapshot under one lock*; what shipped is *prune the bootstrap, prune the destination store, snapshot, insert, learn*, because Plan 506's reconcile takes its three locks one at a time and never nested. The window is the tree's **own** acceptance window, derived through a `const fn` so it cannot drift from the policy; there is **no new configuration key**; the prune **rides** the reconcile's existing cadence rather than adding a second step; the destination store's lock is **tried, never waited for**, and a prune that cannot run is **counted** under the stable reason label `prune-unavailable`; the peer-profile store is **not** pruned; and the router's **own RouterInfo** is never a victim. `i2pr-netdb` is **not** changed -- the plan adds a caller, not a mechanism. **The controls are not vacuous, and that is measured:** four mutations of the real tree, each applied, run against the real lanes, and reverted, failing nine, seven, seven and five tests; the tree was restored byte-for-byte after each. Advertises nothing |
| 508 | closed | passed-transit-creator-correlation-retention | `plans/implementation/network-participation/508-transit-creator-correlation-retention.md` | `plans/closure/network-participation/508-status.md` -- **closed** -- the transit owner's creator-correlation facts never expire: the three sets are `BTreeSet`s with only `insert`, and the production wiring installs them on **every** pump tick, so each build the router performs leaves one entry behind for ever. Plan 502 recorded this as Finding M1 and deferred the fix as *a protocol decision*. Plan 508 makes that decision on the record and implements it: the window is `BUILD_DEADLINE_MS + BUILD_TUNNEL_ID_RETENTION_MS` -- derived from the tree's own constants, so there is one source of truth -- and the expiry is checked at use time and reclaimed by a sweep on the existing tick. The router's own traffic is never claimed as transit work: that invariant is the reason the facts exist, and the window is exactly the bound that preserves it. The expiry is checked **at use time** and the memory is reclaimed by a **sweep** on the pump tick that already installs the facts, so the owner gains no second timer and no second task; the window is stored in seconds and every comparison rounds in the safe direction, because two of the four use sites carry seconds and two carry milliseconds. The coordinator's own fact set is **untouched** -- it was already bounded, and only the owner's copy was unbounded. **The controls are not vacuous, and that is measured:** four mutations of the real tree, each applied, run against the real lanes, and reverted, failing six, eleven, eleven and eight tests; the tree was restored byte-for-byte after each. Advertises nothing | **The closing floor failed, and the fix was made in the design, not in another plan's guard.** The creator-correlation check was first written as a raw map lookup, which removed the literal `creator_builds.contains` that Plan 492's dispatch-order guard anchors on, and the floor caught it on that plan's guard. The facts are now held by a `CreatorFacts<K>` wrapper whose membership test is clock-aware **and** is spelled `contains`, so Plan 492's guard is left **byte-identical** and green, and the expiry semantics live in one place instead of being re-implemented at four use sites; Plan 508's guard was rewritten against the wrapper and gained a **rule 11** that asserts the Plan 492 anchor, so a change that would break that guard is reported here first. The plan of record's production-change table describes the facts as `BTreeMap`s; what landed is the wrapper over a `BTreeMap` of expiries -- the correction lives in the closure record and here, and the plan of record is not rewritten.
| 509 | closed | passed-lookup-target-api-version-decision | `plans/implementation/network-participation/509-lookup-target-api-version-decision.md` | `plans/closure/network-participation/509-status.md` -- Plan 503 recorded as a Medium finding that *the router still asks a below-floor floodfill for a lookup*, and left it open because extending the floor to the lookup path would change which floodfills the router can ask at all. Plan 509 **decides** it: the lookup target is **not** version-gated. No floor is derivable -- the specification's table attaches exactly two duties to the `0.9.62` row, a lookup is neither, and a floor that cannot be derived may not be invented; the two existing floors encode peer-side duties that do not transfer to a lookup; the lookup's answer is a `DatabaseStore` the router **validates itself**, so the responder's version buys no safety; the lookup's rotation skips an unhelpful candidate at the cost of one round trip; and the two reference implementations **disagree** about a version rule for floodfills and neither gates a lookup. The plan delivers the decision on the record, a feasibility artefact that proves the three load-bearing claims against the real lookup path, and a static guard that enforces the decision and checks its premise (the lookup path stays ungated; the obligation table still carries no lookup row; `VersionGate` still has exactly two variants). **No production behaviour changes**, nothing is advertised, and Plan 503's closure record is not rewritten -- the finding is discharged in Plan 509's closure record and in this row. The decision is **the lookup target is not version-gated**, and the plan delivers it three ways: the decision on the record with six reasons traced to the tree; a feasibility artefact that drives the real lease-set2 lookup path and establishes that the responder's version decides nothing; and a static guard that makes the decision structural and checks its premise. **No production behaviour changed** and nothing is advertised. Plan 503's recorded finding is **discharged**, and Plan 503's closure record is not rewritten -- the discharge lives in Plan 509's closure record and here. |
| 513 | closed | passed-live-netdb-discovery-spine | `plans/implementation/network-participation/513-live-netdb-discovery-spine.md` |
| 514 | closed | passed-live-exploratory-request | `plans/implementation/network-participation/514-live-exploratory-request.md` | `plans/closure/network-participation/514-status.md` (implementation `ccc0a029`; **the exploratory request asks the closest floodfill, and the operator's switch over it is real** -- the peer the request is addressed to is the routing table's **closest** verified floodfill for the search key's daily routing key, not the flat store's first floodfill advertiser, which was the **lowest-hash** one and the same peer for every exploration; a table that names no floodfill **refuses** the request and counts it under its own reason, and the request is never redirected to an arbitrary peer. `netdb.exploration_enabled` is now **read** -- it was parsed, defaulted and cross-validated and read by nothing, so the exploration ran whenever the routing table was on. The switch gates the **exploratory request** only, so the RouterInfo-kind resolution stays above it and the routing table keeps its production reader; the switch's default does **not** move, because the key's own documentation already said the exploration is off by default. Plan 509's lookup-target decision is extended to the two live lookup paths Plan 513 added and to this plan's own selection, so it is enforced and not merely recorded. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. Plan 497's closure record is not rewritten and Plan 497's **M2** is not reopened) | |
| 515 | closed | passed-router-info-publication | `plans/implementation/network-participation/515-router-info-publication-refresh.md` | `plans/closure/network-participation/515-status.md` | The router publishes its own RouterInfo **once**, from the service-tunnel provisioning path, and never again; a router with no service tunnels never publishes at all, so its record goes stale and no peer can find it. The reference republishes on a timer (`ROUTER_INFO_PUBLISH_INTERVAL = 39 * 60` seconds, `libi2pd/RouterContext.h:34`), to the closest floodfill not yet asked (`libi2pd/RouterContext.cpp:1502`), with a `1600` ms resend burst (`libi2pd/RouterContext.h:37`). The plan adds a runtime-neutral publication schedule and a periodic owner, shares the existing version-gated selection with the one-shot publication, and counts every outcome by reason. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. Plan 514's closure record is not rewritten and Plan 514's **F1** is not reopened |
| 516 | closed | passed-router-info-publication-confirmation | `plans/implementation/network-participation/516-router-info-publication-confirmation.md` | `plans/closure/network-participation/516-status.md` | | The publication's **correlation token never reaches the wire**: the correlator mints it (`crates/i2pr-netdb/src/publication.rs:253`), records it (`:294`), documents that the peer can correlate the acknowledgement with it (`:228-232`), and writes `reply_token: 0` into the message (`:276`). The acknowledgement itself already exists -- the floodfill service answers a direct-peer store that carries a nonzero token (`crates/i2pr-netdb/src/floodfill_service.rs:559`, `:611`) -- so this router's own floodfill service answers an acknowledgement this router's publication never asks for. The plan puts the token on the wire in the reference's direct-reply form, joins the live inbound path to the correlator, and counts a **delivery admission** and a **network acknowledgement** separately. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. Plan 515's closure record is not rewritten and Plan 515's **F1** stays open |
| 518 | closed | passed-router-info-publication-freshness | `plans/implementation/network-participation/518-router-info-publication-freshness.md` | `plans/closure/network-participation/518-status.md` | | The publication is periodic, confirmable and retrying, but it re-sent the **same bytes**, and those bytes carried the publication date the router signed at **startup**. The netdb's acceptance window is 24 hours (`crates/i2pr-netdb/src/router_info.rs:20`), so after a day of uptime the router kept republishing a record the network would not accept, every 39 minutes, with no counter and no diagnostic. The reference re-dates and re-signs its record before each publish (`libi2pd/RouterInfo.cpp:1218`, `libi2pd/RouterContext.cpp:1474`, `libi2pd/RouterContext.h:33`). **Closed.** The router's own record now carries a **fresh** publication date: it is re-dated and re-signed **once per cycle**, at the cycle's start, and the fresh record is **installed** as well as published, so the RouterInfo handed out in `SessionConfirmed` carries the fresh date too. The re-encode is the **proto's own** and the crypto layer **verifies its own re-sign**; the publication's **staleness rule** uses the netdb's **own** window, so a record the network would refuse is refused and counted rather than published; and the cycle publishes **one record**, because the cycle's record lives in the owner. The router's **hash** does not change. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. Plan 517's closure record is not rewritten, and the **M1** it carried -- the publication's delivery sharing the SSU2 service's loop -- is **closed by Plan 519** |
| 519 | closed | passed-router-info-publication-off-loop | `plans/implementation/network-participation/519-router-info-publication-off-the-transport-loop.md` | `plans/closure/network-participation/519-status.md` | | The publication is periodic, confirmable, retrying and current -- but it runs **inside the SSU2 service's `select!` loop**, and its delivery **awaits a session establishment**, so a slow dial stalls the loop's relay drain and its inbound acknowledgement owner. **Neither pinned reference blocks its transport's loop on a handshake**: i2pd 2.61.0 posts the send and ignores the returned future (`libi2pd/Transports.cpp:483-496`), and Java I2P 2.13.0 runs the publication as a **job on its own pool** with the store handed to a `FloodfillStoreJob` and delivered by `commSystem().processMessage(m)` -- the transport owns the dial. The I2P documentation states the rule (<https://i2p.net/en/docs/overview/network-database/>). **Closed.** The publication now runs on its **own task**, with explicit ownership, explicit cancellation and its own bounded delivery timeout; the SSU2 service's loop never awaits it, the acknowledgement crosses a **bounded** channel, and the selection **prefers a peer with an established session**. **Exploratory tunnels are out of scope** -- i2pr installs none in production, so the direct route is the only one, and the batch falls back to it when no target holds a session. The publication's period stays `39 * 60` seconds; the floodfill's RouterInfo timeout is 60 minutes, so no cadence change is needed. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. This closes the **Medium** finding **M1** that Plans 517 and 518 both carried open: the publication's delivery no longer shares the transport's service loop |
| 520 | closed | passed-router-own-ssu2-address | `plans/implementation/network-participation/520-router-publishes-its-own-ssu2-address.md` | `plans/closure/network-participation/520-status.md` | The router's published RouterInfo carried an SSU2 address, but an **unqualified** one: it omitted the `caps` and `mtu` options the form carries and the netdb's own `is_qualified_ssu2_address` demands, so the record named an endpoint no peer could qualify. The plan delivers the netdb's **non-floodfill addressed builder** (the netdb's own rule, **no** floodfill permit), the daemon's **bounded owner** (it asks the runtime for the transport's material and hands the address to that builder; it builds no snapshot and records no signal of its own), the real `ssu2.advertise` opt-in (**off** by default, refused outside the controlled loopback profile), and the runtime's relaxed install gate, so the transport's own policy decides whether an endpoint may be published. The direct form appears only while the evidence admits it; when it lapses the published record returns to the netdb's ordinary **zero-address** form. The **stock-peer** half and the direct form's **production** evidence route stay open (the closure's finding `M1`). **Advertises nothing** |
| 521 | closed | passed-router-own-peer-test | `plans/implementation/network-participation/521-the-router-runs-its-own-peer-test.md` | `plans/closure/network-participation/521-status.md` | Plan 520's open **Medium** finding **M1** is **discharged**. The ordinary router now has a **bounded production peer test**: the daemon owns the outstanding-probe table (keyed by the probed identifier **and** timestamp), the responder sits on the live inbound path and reads the dispatcher's **classified** outcome so the inbound message is decoded **once**, and a matched echo hands the runtime a **sealed** proof -- a type with no constructor that takes a boolean or a claim. The runtime derives the address family from the session the exchange travelled on, so the daemon can neither assert a family nor record an unmatched exchange. One probe at a time per peer; the probe is recorded before the send; both the probe table and the answered-key table are ceilings that refuse rather than evict; failure is neutral. `ssu2.peer_test` is an explicit, default-off opt-in, refused without the SSU2 service, and the owner is driven by the product's **existing** tick -- no task, no timer, no listener. The transport's corroboration policy and the controlled floodfill path are untouched. **Advertises nothing**. The **stock-peer** half stays blocked on Plan 493's authorized two-host topology, and it is now blocked on a second ground: no stock router implements a router-level I2NP 231 responder (i2pd uses 231 only for a garlic-carried tunnel test; Java I2P has no `TunnelTestMessage` at all) |
| 522 | closed | passed-router-holds-a-bounded-peer-session-pool | `plans/implementation/network-participation/522-the-router-holds-a-bounded-peer-session-pool.md` | `plans/closure/network-participation/522-status.md` | The roadmap's **Transports** row named the **outbound peer-session pool** as the one local gap it still carried, and it is now **discharged**. The router holds a **bounded pool** of outbound sessions to the peers it already knows: the population is the router's **own** version-gated floodfill selection under the **default** policy the publication's owner already holds, so there is no second policy and no second source of truth. The ceilings **refuse** rather than evict -- one publication cycle's worth of peers (`15`) and two dials per period -- and every refusal is counted by reason. The pool dials through the **one** existing narrow seam, so the publication's delivery path is **unchanged**: its existing session check already reuses a session, and the pool's only job is to make the session exist. The pool writes **no** peer profile, and the dial is awaited on the pool's **own** task, for the same reason the publication has one, so the daemon's `select!` loop never blocks on a handshake. The transport gains an **outbound-only** keepalive to hold a pooled session open -- a padding-only twenty-byte packet with the immediate-ACK flag set, the shape the pinned reference already sends (`libi2pd/SSU2Session.cpp:269`), carrying **no** I2NP message -- with its **own** unanswered deadline, because the idle timeout reads the **maximum** of the send and receive timestamps and could therefore never detect a dead peer. `ssu2.peer_pool` is an explicit, **default-off** opt-in, refused without the SSU2 service and refused when the session's idle timeout cannot hold the keepalive's unanswered deadline, so the default router's wire behaviour is unchanged. **Advertises nothing**: `router.version` stays `0.9.62`, the record's `caps` string is unchanged, and the inventory's advertised count stays zero. The **stock-peer** half stays blocked on Plan 493's authorized two-host topology, and the pool's **dial scope** stays bounded by the transport's own loopback/RFC1918 profile -- a transport boundary with its own plan-of-record |
| 523 | closed | passed-ssu2-introducer-set-is-the-specifications-form | `plans/implementation/network-participation/523-the-ssu2-introducer-set-is-the-specifications-form.md` | `plans/closure/network-participation/523-status.md` | The roadmap's **completion definition** requires that the router "publishes the validated introducer set in its RouterInfo address", and the transport's SSU2 introducer set was the **SSU 1** form: the specification says of `ihost`/`iport`/`ikey` that those options "are for SSU only and are not used for SSU2", and the SSU2 tuple is `ih[N]` (the introducer's router hash) + `iexp[N]` (its expiry) + `itag[N]` (its relay tag). Two defects followed, and the first was **production-reachable**: the parser refused `ih`/`iexp` as unknown options, so a peer's SSU2 address carrying introducers was refused by the daemon's dial path, the daemon's identity path, the floodfill service and three runtime sites; and the publication builder emitted the SSU 1 options, so the router's own introducer-only address, were it published, would have been unreadable by the pinned i2pd. Plan 523 corrects the **form** everywhere this tree expresses one -- the transport's value type, its parser, its publication builder, the table's mapping -- and gives the netdb the second qualification rule and the second builder the introducer-only form needs, beside the untouched direct rule. The **composition** (asking a peer for a relay tag, recording an introducer, publishing the set, advertising `C`) is explicitly **out of scope** and is a successor's subject (Plan 524), so the completion definition's **publishing** half is **not** discharged. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 524 | closed | passed-router-asks-a-peer-for-a-relay-tag | `plans/implementation/network-participation/524-the-router-asks-a-peer-for-a-relay-tag.md` | `plans/closure/network-participation/524-status.md` | The roadmap's **completion definition** requires that the router "publishes the validated introducer set in its RouterInfo address". Plan 523 corrected the **form** of that set; this plan is the composition's **acquisition** half -- the router learns a peer's advertised introducer capability from its **validated** RouterInfo, asks such a peer for a relay tag over a session it **already holds** while it is firewalled, and records the answer as an **authenticated introducer** bound to the peer that issued it. The condition is the reference's own (`libi2pd/SSU2Session.cpp:753`: firewalled **and** the peer advertises `C`), the read is from the validated store, every refusal is counted under its own reason, and the request is bounded to one peer per window over a rotating candidate window. The **publication** half and the `C` advertisement stay out of scope, so the completion definition's **publishing** half is **not** discharged. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |The roadmap's **completion definition** requires that the router "publishes the validated introducer set in its RouterInfo address". Plan 523 corrected the **form** of that set; this plan is the **acquisition** half of the composition -- the router learns a peer's advertised introducer capability, asks such a peer for a relay tag when it is firewalled, and records the tag that arrives as an **authenticated introducer**. The tree holds every fact it needs, and each has exactly one missing production caller: the runtime can queue a RelayTagRequest and nothing queues it; the runtime receives the answer and drops it; the peer-relay service owns the insertion path and nothing inserts; and the router cannot tell that a peer is an introducer, because `supports_relay` has no production caller. The pinned i2pd 2.61.0 answers that question from the peer's **advertised** capability (`libi2pd/RouterInfo.h:184`) and asks for a tag only when it is firewalled and the peer advertises it (`libi2pd/SSU2Session.cpp:753`). The plan reads the capability from the transport's **validated** peer record, makes the daemon ask exactly one eligible peer per cadence window, and makes the runtime record the tag as an authenticated introducer. The **publication** half and the `C` advertisement stay out of scope. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 525 | closed | passed-router-publishes-the-introducer-set-it-learned | `plans/implementation/network-participation/525-the-router-publishes-the-introducer-set-it-learned.md` | `plans/closure/network-participation/525-status.md` (implementation `28881c1c`; the lane and the guard `4b035ec1`, the documentation and the inventory `09376776`) | The roadmap's **completion definition** requires that the router "publishes the validated introducer set in its RouterInfo address", Plan 523 corrected the **form** of that set, Plan 524 delivered the **acquisition**, and this plan delivers the **publication**. The router now publishes the introducer set it learned, in the specification's introducer-only address form -- no `host`, no `port`, and the `ih[N]`/`iexp[N]`/`itag[N]` groups -- which is the reference's unpublished SSU2 shape, option for option (`libi2pd/RouterInfo.cpp:1350`-`:1466`). The **runtime** owns the decision: the direct form is tried first and the introducer-only form is the fallback for a reachability refusal only, because a closed, unbound or poisoned router is **broken**, not firewalled. The daemon matches on a **typed** form, so it holds no copy of the publication rule, and the netdb's **second** rule and **second** builder get their first production caller. Two latent defects were fixed: the runtime's introducer-only builder could **never succeed** (it passed the build time as the snapshot's evidence expiry, so the transport's own tested gate withdrew every snapshot), and the runtime's install gate could not admit the form at all (it required every SSU2 address to name the router's own bound **endpoint**, and the introducer-only form has none) -- the gate now binds the router's own identity and contact material **by the address's form**. The counters **distinguish** the two published forms and the withdrawal, the empty-introducer-set reason becomes **reachable**, and the counters reach the inspection seam. No configuration key is added. The **withdrawal** is unchanged, and the **`C` advertisement** remains a **third**, separate matter. **Advertises nothing** -- `router.version` stays `0.9.62`, the published RouterInfo and `caps` are unchanged, and the inventory's advertised count stays **zero**; the **stock-peer** half stays blocked on Plan 493's authorized two-host topology |
| 526 | closed | passed-router-advertises-its-own-introducer-role | `plans/implementation/network-participation/526-the-router-advertises-its-own-introducer-role.md` | `plans/closure/network-participation/526-status.md` (implementation `7501f8c1`; the lane and the guard `40744fe1`, the documentation and the inventory `93a3d3ef`) | The roadmap's **completion definition** requires that the router "publishes the validated introducer set in its RouterInfo address", Plan 523 corrected the **form** of that set, Plan 524 delivered the **acquisition** and Plan 525 the **publication**; this plan delivers the **advertisement** -- the specification's Relay capability, the `"C"` letter, in the `caps` option of the router's **own** address. The tree held every fact the plan needed and each fact had exactly one missing production caller: the transport already modelled the `C` letter and already parsed a family-and-role combination, and the runtime already knew whether the role was live -- but the netdb's direct rule demands the capability string be exactly the address's own family, so a role-bearing address could never be qualified or signed. The netdb gains a **third** rule and a **third** builder beside the untouched first two; the third rule is **exact**, so `"BC"`, `"4CB"` and `"46C"` are refused, and the third builder carries no floodfill permit. The **runtime** composes the letter in one place, so it rides the **direct** form only and is published **only** while the role is live; a stale letter is **refused** by the install gate rather than silently omitted. The daemon matches on a **typed** published form and counts the three published forms separately. The registration also recorded a latent defect in Plan 499's live path -- the composition refused the role outright, so the role owner was **unreachable in every configuration** -- and the blanket refusal is replaced by the role's own explicit, default-off opt-in. The readiness contract's control is **repinned**, not dropped, and Plan 520's and Plan 525's guards are **extended**, not weakened. The **`B` advertisement**, the **`caps=f` advertisement** and the **stock-peer** half stay out of scope. **Advertises nothing** -- `router.version` stays `0.9.62`, the published RouterInfo and `caps` are unchanged, and the inventory's advertised count stays **zero**; the **stock-peer** half stays blocked on Plan 493's authorized two-host topology |
| 527 | closed | passed-the-router-s-reachability-has-one-owner-and-one-reader | `plans/implementation/network-participation/527-the-routers-reachability-has-one-owner-and-one-reader.md` | `plans/closure/network-participation/527-status.md` (implementation `a93426c3`; the lane and the guard `ca1245f5`, the documentation and the inventory `b22785b2`) | The router's reachability had **two** trackers: the runtime owned one and the product read it, and the peer-relay service owned another that **nothing** read. Every **contradicting** signal went only into the second, so `contradicting_classes()` was permanently 0 and `Firewalled` and `Unreachable` were unreachable states in the running router -- the daemon's firewalled gate was therefore **permanently false**, the router never asked a peer for a relay tag, and the introducer set it publishes stayed empty. The peer-relay service's tracker is **removed**, not reconciled: the service returns the typed facts it computes and the **runtime** records them, every typed outcome rather than only the confirming one, and the runtime owns the relay-success recorder, which is the **second** contradicting class the transport's own state machine requires. The transport already **decoded** the Address block's validated endpoint and discarded it; it now keeps it (**no codec, block or option changes**), and the runtime compares the observation with the router's **own bound socket**, so an agreement corroborates and a disagreement contradicts. Plan 521's peer-test guard is **extended**, not weakened. The **requester** side stays unwired and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 528 | closed | passed-the-routers-peer-test-verdict-is-a-fact-not-an-error | `plans/implementation/network-participation/528-the-routers-peer-test-verdict-must-not-be-thrown-away.md` | `plans/closure/network-participation/528-status.md` (implementation `418a4b95`; the lane and the guard `50189f5e`, the documentation and the inventory `fbeec627`) | The tree ran a **complete** three-party SSU2 peer test and threw every verdict away except "confirmed": a **disagreement** became an **error**, not a **fact**, and the transport applied its **corroboration** floor of 2 to **contradictions**, so one contradicting fact never took the router off `ObservedUnconfirmed` and `Firewalled` and `Unreachable` were unreachable states -- the daemon's firewalled gate was therefore **permanently false**, and the router never asked a peer for a relay tag. The transport's **contradiction** floor is now **separate** from its corroboration floor: one contradicting fact counts, the reference's own single-test rule, while the corroboration floor stays 2 and `Reachable` still needs three distinct supporting classes, so the positive claim is not weakened. The **firewalled verdict** is first class, and the runtime's comparison against the router's **own bound socket** records a disagreement as that verdict, because a peer seeing the router at an address it does not own **is** the router's firewalled fact. The controlled driver's outcome enum grew the verdicts it used to throw away, so a mismatch is returned as a **fact** and its error arm keeps only the genuinely **failed** cases. The specification's peer-test result table is transcribed into the tree as data and pinned. Plan 527's lane and guard and Plan 160's pinned model test were **corrected**, not weakened, and none of the closed records is rewritten. The **production** peer-test driver stays unbuilt, the **requester** side stays unwired and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 529 | closed | passed-the-router-must-learn-the-address-at-which-a-peer-sees-it | `plans/implementation/network-participation/529-the-router-must-learn-the-address-at-which-a-peer-sees-it.md` | `plans/closure/network-participation/529-status.md` (implementation `103ea515`; the lane and the guard `862c121d`, the documentation and the inventory `756ce1f2`) | The SSU2 specification's Address block carries **the address at which the recipient sees the sender**, and the tree both sent it with the wrong value and threw the answer away: the responder put its **own** bound address in the Session Created's Address block, where the specification says the **initiator's** observed address belongs and where the pinned i2pd 2.61.0 puts `m_RemoteEndpoint` (`libi2pd/SSU2Session.cpp:999`); and the initiator decrypted the Session Created's payload and took only the establishment token from it, never reading the Address block, while the reference processes the very same payload (`libi2pd/SSU2Session.cpp:1110`) and derives **"Our external address is "** from it (`:2072`). The **receiver's** seam already existed -- Plan 527 made the runtime compare an observed address with the router's own bound socket -- but the handshake never reached it, so `AuthenticatedPeerObservedExternalAddress`, corroboration **class 1**, had **no field producer** and `Reachable` could not be earned: Plan 526's recorded open limitation, still open after Plans 527 and 528. The responder's Address block now carries the **observed source address** of the request it answers, taken from the datagram's own header, and `ResponderConfig::local_address` is gone. The initiator **reads** the block, the responder reads the Session Request's block in the transition that decrypts the request and carries it across to the transition that establishes the session, and the direction is symmetric -- the tree also gains Alice's view of Bob in the Session Request, which it never sent. The runtime routes the observation into Plan 527's comparison, so an agreement corroborates and a disagreement is the router's own firewalled verdict under Plan 528's model, and the comparison is recorded only once a session was really established. A missing or malformed Address block leaves the session **established** and records nothing. **No wire format changes** -- the same block, the same type, the same length; only the value changes, to what the specification and the reference already use. The lane drives a **real** handshake between two real runtime routers over real loopback UDP, and puts a **real UDP relay** between them for the disagreement row, because a peer always sees the router's bound socket without an address rewrite. Plan 161's closure record named this defect and deferred it; Plan 282's closure record rejected recording handshake Address blocks as observations against the tree's wrong value. Neither closed record is rewritten. The **production** peer-test driver stays unbuilt, the **requester** side stays unwired and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 530 | closed | passed-the-router-must-record-its-own-bound-address | `plans/implementation/network-participation/530-the-router-must-record-its-own-bound-address.md` | `plans/closure/network-participation/530-status.md` (implementation `f318b5ae`; the lane and the guard `f1b395ce`, the documentation and the inventory `2d6e6b33`) | The transport's reachability model says `Reachable` needs **three distinct supporting classes**, and the third -- the router's own configured bind -- had exactly **one** recorder, which only the controlled floodfill activation called. The daemon already opted in and the transport already counted the class, so the class was **counted** but never **earned** in ordinary operation: a router held at most two classes, its state stalled at `CandidateReachable`, and it published the firewalled form for ever -- Plan 526's recorded open limitation, still open after Plans 527, 528 and 529. The plan adds a **private** bind-time recorder in the runtime, which owns the tracker and the sockets: it records `LocalConfiguredBind` for every family the runtime can name its own bound endpoint for, gated on the **existing** opt-in, so no configuration key is added and no default moves. The daemon records no reachability signal of its own, and the controlled activation's narrow recorder and its call site stay byte-identical. The transport's reachability **model**, the corroboration floor (2) and the contradiction floor (1) are untouched, and `Reachable` still needs three distinct classes. **The triple is now earnable**: the lane drives two real daemon-owned routers over real loopback UDP, a real handshake supplies the observation and a real confirmed peer test supplies the third class, and the **direct** publication material is produced. The lane proves the corroboration **structure** and the guard is the authority for the **class**, because the runtime's public reachability view carries a count and never a class list. **Plan 520's finding M1 is discharged** for the explicit bind and **Plan 526's finding 3** is discharged. The **production** peer-test driver stays unbuilt, the **requester** side stays unwired and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 531 | closed | passed-the-router-must-reach-a-peer-through-its-introducer | `plans/implementation/network-participation/531-the-router-must-reach-a-peer-through-its-introducer.md` | `plans/closure/network-participation/531-status.md` (implementation `a38d7b38`; the lane and the guard `4b2ab69e`, the documentation and the inventory `fe4267de`) | The SSU2 relay protocol has two halves. The **introducer** half was already in the tree (Plans 490, 499, 524, 525, 526); the **requester** half was machinery with **no producer** -- the transport's `RelayRequester` state machine had no production caller, the runtime's `start_relay_request` seam had no caller, and the transport's `RelayFirewalledSignal` -- class 4, contradicting -- had **no producer at all**, so a firewalled peer was unreachable and the tree had no way to record that fact either. The plan gives that machinery a caller. The **policy** is the daemon's (`crates/i2pr-daemon/src/relay_requester.rs`): it selects a target from the **validated** RouterInfo store, resolves the introducer by hash, draws a fresh nonzero nonce from the router's own randomness, signs the request with the router's own identity, and starts it through the runtime's existing `start_relay_request` seam; the **mechanics** stay in the runtime, which owns the sockets, the session, the bounded tables and the transport's verification. The transport's relay state machines are **used, not edited** -- the only transport change is a `pub use RequesterState` re-export. A hole punch travels **out of session** -- sealed under the *receiver's* introduction key, naming neither a session nor a peer hash -- so it has its own route and its own bounded handoff, and a Relay Response reaches the requester's handoff **iff** it correlates with one of the router's own live request nonces; the existing `drain_relay_events` is byte-identical. The daemon records **no** reachability signal of its own: it calls the **runtime's** recorder, so the transport's class-4 contradiction is recorded through its own owner and no corroborating class is ever claimed for a relayed peer. One opt-in only -- `ssu2.relay_requester`, default off, refused at parse time without `ssu2.enabled` -- and every refusal is a typed, counted reason that writes **nothing** into a peer's record. **The exchange completes**: the lane drives three real routers over real loopback UDP, the response is correlated, the hole punch is routed, the relay-firewalled signal is recorded, and the router's corroboration count is **unchanged**. **Plan 527's Low finding 1 is discharged**, and Plan 528's, Plan 529's and Plan 530's repetitions of it are discharged with it; the corrections live in Plan 531's closure record and in the registry row, and **none of those closed records is rewritten**. The honest limit is recorded, not hidden: the **target** side's response emission has no product wiring in this tree. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 532 | closed | passed-the-router-must-answer-a-relay-introduction | `plans/implementation/network-participation/532-the-router-must-answer-a-relay-introduction.md` | `plans/closure/network-participation/532-status.md` (implementation `65c0baca`; the lane and the guard `5e63b83d`, the documentation and the inventory `efe9fe74`) | The SSU2 relay protocol has three roles: the **introducer** (Plans 490, 499, 524), the **requester** (Plan 531), and the **target** -- the peer that is reached, which receives the introduction, verifies it, and **answers** it. The **target** was the last role with no producer. The transport's target state machine was **complete**, and the runtime already held the table and exposed the seam that drives it, but that seam had **zero production callers**: its only caller was Plan 531's own lane. The introduction was delivered to the **wrong** role and refused -- the session loop routed a Relay Intro to the introducer's handoff unconditionally, and the introducer owner refused it as `NotOurRole`, so the target's transport table was never fed. The target's **outbound** half had no producer either: nothing emitted the accept and nothing emitted the hole punch outside Plan 531's lane. The plan composes what the tree already owns -- a **daemon-owned** target owner behind an explicit **default-off** opt-in, holding no task, no timer, no listener and no socket; the runtime routing the introduction to the target's own **fourth** bounded handoff, **iff** the opt-in is on; the target verifying it through the transport's own state machine; the accept signed with the router's **own** identity key over the introducer-bound preimage and sent to the **introducer**; and the hole punch to the requester **out of session**, sealed under the requester's introduction key and staged through the runtime's existing bounded queue, with its destination checked against the **union** of the two dial profiles so the target role cannot widen the router's reach. The requester's signing and introduction keys come from its **validated** RouterInfo, read through the transport's strict parser. The transport's relay state machines are **used, not edited** -- the plan changes **no transport file** -- and the reachability model is untouched: a target that answers gains **no** corroborating class, because a router reachable only through a relay is reachable *through the relay*, not directly. One opt-in only -- `ssu2.relay_target`, default off, refused at parse time without `ssu2.enabled` -- and every refusal is a typed, counted reason that writes **nothing** into a peer's record: a requester this router does not hold is a **local** condition, never a peer's profile. **The target answers**: the lane drives three real routers over real loopback UDP, the target verifies the introduction, the accept reaches the introducer which verifies it and forwards it, the requester correlates it, and the hole punch arrives out-of-session with the relay-firewalled fact recorded and the corroboration count **unchanged**. The lane proves the exchange **completes** and the guard is the authority for the **shape**: no second target table in the daemon, no transport model change, no daemon-side reachability write, the introduction routed to the target's own handoff, the hole punch staged rather than sessioned, exactly one configuration key. **Plan 531's recorded limitation -- the target side's response emission had no product wiring -- is discharged**, and with it Plan 527's Low finding 1 and its repetitions in Plans 528, 529 and 530; the corrections live in Plan 532's closure record and in the registry row, and **none of those closed records is rewritten**. Two honest limits are recorded, not hidden: the **requester's establishment dial** that would consume the accept's token is not in this tree, and the requester owner has no deferred-punch buffer, so the transport's own requester table refuses a hole punch that arrives before the accept -- the lane holds one punch aside until the accept is correlated. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 533 | closed | passed-the-router-must-establish-a-session-with-the-peer-it-reached-through-the-relay | `plans/implementation/network-participation/533-the-router-must-establish-a-session-with-the-peer-it-reached-through-the-relay.md` | `plans/closure/network-participation/533-status.md` (implementation `4f87a040`; the floor's caught defect `19abb0e0`; the lane and the guard `45ce73ae`, the documentation and the inventory `4fc969d3`) | The SSU2 relay exchange no longer ends at a hole punch. Plan 531 gave the requester its role and Plan 532 gave the target's, and the exchange completed in **shape**; this plan makes the requester **establish an authenticated session** with the peer it reached, which is the clause the roadmap's completion definition names -- "so that a firewalled peer is reachable through it". Three gaps stood in the way. The accept's token was **inert**: the target drew it from the daemon's own randomness, while the only possible consumer is the target's responder, whose authority is the runtime's `TokenStore` -- a table the token was never issued into, so the responder would have refused its own token as unknown; the daemon's own draw is now **removed**, and the token is issued by the runtime's responder table, bound to the requester's **exact** source address, so it is one-use and source-bound by the transport's own table. An early hole punch was **refused and lost**: the transport's requester table requires the accept first, the punch travels one hop and the accept two, so on loopback the punch arrives first; the transport's wrong-role rule is **untouched** and is now the **deferral signal**, and the requester owner **holds** the punch in a bounded table and presents it again through the transport's own seam once the accept is correlated. And there was **no establishment**: the requester now **dials the target through the runtime's ordinary establishment path**, presenting the accept's token, with the target's static and introduction keys read from its **validated** RouterInfo through the transport's strict parser. The establishment is a **bounded, owned task** under the service's child scope, so the daemon's `select!` loop never blocks on a handshake, and the dial target obeys the qualification profile, so the relay establishment cannot widen the router's reach. The transport's relay state machines and token table are **used, not edited** -- the plan changes no transport file at all -- and the reachability model is untouched: a peer reached through a relay is reachable **through the relay**, not directly, so no corroborating class is claimed, the corroboration count is unchanged, and the recorded state stays `Firewalled`. **No configuration key is added** -- the establishment rides `ssu2.relay_requester` and the token issuance rides `ssu2.relay_target`. Every refusal is a typed, counted reason, and no refusal writes into a peer's record. Plan 532's **Medium** finding (the missing deferred-punch buffer) and its **Low** finding 1 (the token's absent consumer) are **discharged**; its **Low** finding 2 (the target role's store dependency) is **unchanged**. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 534 | closed | passed-the-router-must-build-a-tunnel-toward-the-peer-it-reached-through-the-relay | `plans/implementation/network-participation/534-the-router-must-build-a-tunnel-toward-the-peer-it-reached-through-the-relay.md` | `plans/closure/network-participation/534-status.md` (implementation `ba845e36`; the lane and the guard `ceccdc6f`; the documentation and the inventory `fa0b7bf4`) | The router now builds a tunnel toward the peer it reached through a relay. Plan 531 gave the requester its role, Plan 532 gave the target its role, and Plan 533 gave the requester the **establishment**, so the requester holds an authenticated session with the peer it reached; what the router still could not do was **use** that peer, because the tunnel-build route drew its peer from the peer-profile store's policy selection and the deliberate reach was one candidate among every peer the router knew. This plan makes the deliberate reach **count**: the relayed peer becomes the route's **named** build target. A bounded, expiring **local observation table** (`crates/i2pr-daemon/src/relay_session_peer.rs`) records that this router reached a peer through a relay, the establishment's own task records into it when the handshake succeeds, and the exploratory driver **takes** the observation and names that peer on the **existing** build path. The named target passes the **same** API-version floor every drawn candidate passes, with the gate's verdict carried faithfully, and a named target whose **validated** record the router does not hold is a **local** condition counted as `peer_material_absent` and never as the peer's missing version. The observation is a **local** fact about **this router's** session: no peer profile is written, no corroborating class is claimed, and the peer's reachability is not asserted. It is **consumed** by the route that used it and it **expires**. The build goes through the **existing** `ExploratoryBuildCoordinator::rebuild_exploratory`, so there is exactly one build path and Plan 504's liveness scheduler and Plan 505's pairing apply unchanged. **No configuration key is added** -- the table rides the existing `ssu2.relay_requester` opt-in and the existing `[exploratory]` posture. The transport's relay state machines are **used, not edited**, and the reachability model is untouched. Plan 533's two recorded limitations are **discharged**. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 535 | closed | passed-the-router-must-keep-its-own-bound-address-counted-as-reachability-evidence | `plans/implementation/network-participation/535-the-router-must-keep-its-own-bound-address-counted-as-reachability-evidence.md` | `plans/closure/network-participation/535-status.md` (implementation `cb2565a5`; the lane and the guard `5ebb0ff6`; the documentation and the inventory `df992cbd`) | The router's own class **stays** counted for as long as the router runs. The transport's reachability model needs **three distinct** supporting classes before it will say `Reachable`, and the explicit bind -- Plan 530's class 0 -- is the only one of the three that is a fact about **this router** rather than about a peer. The two peer-sourced classes are refreshed by their peers; the third was refreshed by **nobody**, and so it lapsed with the observation TTL and was gone for ever. The router now **re-asserts** its own standing fact on the runtime's **existing** maintenance pass, so **no new timer** is introduced, and the rule is due at **half** the observation lifetime -- strictly before the record can lapse, so a read between an expiry and the next pass can never find the class already gone. The lifetime is read from the **tracker's own policy**, so the expiry rule keeps its **one** owner. The re-assertion is gated on the **same** existing opt-in the recorder is, touches the router's **own** tracker and nothing else, and every re-assertion is counted under a counter that carries counts only. The transport's reachability **model** is untouched and the tracker gains no method. **No configuration key is added**: the daemon's configuration surface is unchanged and its mapping names the runtime's own default policy. Plan 530's recorded limitation -- the class lapsing with the observation TTL -- is **discharged**; the correction lives in this row and in Plan 535's closure record, and **Plan 530's closed record is not rewritten**. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 536 | closed | passed-the-relay-target-role-must-answer-without-holding-the-routers-netdb-lock | `plans/implementation/network-participation/536-the-relay-target-role-must-answer-without-holding-the-routers-netdb-lock.md` | `plans/closure/network-participation/536-status.md` (implementation `b2f045c4`; the lane and the guard `4de3ac96`; the documentation and the inventory `ea490cac`) | The relay target role answers **outside** the router's NetDB lock, and its drain is **never skipped silently**. The composition root drained the target's handoff inside the bootstrap's mutex -- the router's NetDB lock -- for the whole pass, and the pass is bounded at sixteen answers, each of which signs an accept; and the drain was gated on the daemon holding a `Bootstrap` at all, so a router that did not hold one did not drain, did not refuse and did not count. The requester's material is now a **short, bounded read** taken under the router's NetDB lock and **released before the read returns**, so the accept is signed and staged with **no lock held** -- the pattern Plan 533's establishment task already follows for the same store. The drain runs whenever the target role exists, and a missing store -- or a poisoned lock -- is a **typed, counted refusal** (`StoreUnavailable`, counted under `refusals_store_unavailable`) instead of a silent skip; the refusal is a fact about **this router**, never about the requester, and it is never written into the requester's profile. The read stays **read-only**. The target role's **semantics** are untouched -- the accept's signature preimage, the hole punch, the dial profile and the transport's target table are exactly what the tree already had -- and Plan 532's lane and guard stay **byte-identical**, so the predecessor's evidence remains exactly as it was. The plan adds **no** store, **no** lock, **no** owner, **no** configuration key, **no** task, **no** timer, **no** listener and **no** socket, and it changes **no** transport file. Plan 532's recorded **Low** finding 2 is **discharged in its recorded terms**; the correction lives in this row and in Plan 536's closure record, and **Plan 532's closed record is not rewritten**. The delivery stays confined to the **controlled loopback profile**, the **production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the **stock-peer** half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 537 | closed | passed-the-relay-requester-must-ask-without-holding-the-routers-netdb-lock | `plans/implementation/network-participation/537-the-relay-requester-must-ask-without-holding-the-routers-netdb-lock.md` | `plans/closure/network-participation/537-status.md` (implementation `e50b5799`; the lane and the guard `e5c38d44`; the documentation and the inventory `1d6ad935`; the guard's preimage binding `c4710932`; the plan's citation correction `896e3562`; the plan's amendment-log row `f2a4a173`) | The relay requester must ask **outside** the router's NetDB lock. The composition root drove the requester's outbound step with the bootstrap's mutex -- the router's NetDB lock -- held for the whole step: an O(population) scan of the validated store, up to sixteen strict address parses, a private-key signature, the transport's requester-table mutex and the runtime's state mutex. The last two ran **inside** the NetDB lock, so the router's NetDB lock **wrapped** the runtime's state lock, where the runtime's own order is sockets -> state and the composition root's own tick takes the state lock, and releases it, before it takes the NetDB lock. The step was also gated on the daemon holding a `Bootstrap`, so a router that holds none did not ask, did not refuse and did not count, and the request that could have been made left no trace. Each read is now a short, self-contained read whose guard is released before it returns, so the signature and the transport's writes happen with no NetDB lock held and the router's NetDB lock never nests inside the transport's locks; the absence of a store -- or a poisoned lock -- is now a typed, counted refusal instead of a silent skip, and the refusal is a fact about **this router**, never about a peer. The requester's need for the router's peer population is unchanged -- asking a peer for a relay genuinely needs it -- so only the **lock scope** and the **silent skip** change. The reads stay read-only, the requester's semantics are untouched, and Plan 531's and Plan 536's lanes and guards stay byte-identical. The plan adds no store, lock, owner, configuration key, task, timer, listener or socket, and it changes no transport file and no runtime file. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 538 | closed | passed-the-netdb-floodfill-statistic-must-be-accounted-not-scanned | `plans/implementation/network-participation/538-the-netdb-floodfill-statistic-must-be-accounted-not-scanned.md` | `plans/closure/network-participation/538-status.md` (implementation `0ec88980`; the lane and the guard `ae5920b5`; the documentation and the inventory `74302efe`; the declared extension of Plan 507's retention boundary guard `7b3b60c3`; the declared transitive security update `c7b55ac3`) | The NetDB's floodfill advertiser count must be **accounted**, not derived by a scan of every record, and the daemon's bootstrap must never hold the router's NetDB lock across a population scan to obtain it. The store already accounted its **encoded byte total** incrementally, on exactly the paths that insert and remove a record; the floodfill advertiser count -- the second number the same struct reports about the same set -- was derived by walking every record on every call to `stats()`. The bootstrap read that statistic under the router's NetDB lock and read it **twice** per state computation, because `compute_state` refreshed the snapshot, which reads the statistics, and then read them again. The prune is on the router's live maintenance path, so the NetDB lock was held across the population walk on every reconcile pass that prunes, and the authenticated ingest refreshed the snapshot under the same lock. The store now maintains the count the way it already maintains its byte total, `stats()` becomes **O(1)**, and the bootstrap computes the statistics **once** per operation because the refresh takes the statistics it refreshes. The count stays **exact** -- no sample, no cap, no estimate -- so the bootstrap's `BootstrapState` decision is unchanged. The store's **selection** paths stay scans, because a selection over the floodfill advertisers is a walk by its nature, and the store's **prune** stays a population walk, because a prune must examine every record; the prune's owner is named and unchanged. The plan **extends** exactly one other plan's guard -- Plan 507's retention boundary guard -- and the extension is declared in the plan's section 5.4 and pinned by the plan's own guard; the rule and its coverage do not change. The plan adds no store, lock, owner, configuration key, task, timer, listener or socket, it changes no transport file and no runtime file, and `Cargo.toml` stays byte-identical. The lock differs from the pre-plan lock by **exactly** one declared transitive security update -- `rustix 1.1.5` to `rustix 1.1.6` -- which the floor's `cargo deny` step required; no dependency is added and the check is not narrowed. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 539 | closed | passed-the-routing-tables-population-must-not-hold-the-routers-netdb-lock | `plans/implementation/network-participation/539-the-routing-tables-population-must-not-hold-the-routers-netdb-lock.md` | `plans/closure/network-participation/539-status.md` (implementation `fcdd090c`; the lane and the guard `23ab23aa`; the guard's rule 5 and the plan's section 6.2 correction `b38239ae`; the lane's fail-fast repair `d3070f83`; the documentation, the inventory and the plan's amendment log `5ef0e09d`) | The routing table's population must not hold the router's NetDB lock, and the population's absence must never be skipped silently. The composition root populated the router's **routing table** by walking **every** floodfill advertiser the NetDB holds -- an O(population) walk -- and it did that walk **under the router's NetDB lock**. Worse, the walk's body called the routing table's own `index`, which takes the routing table's own mutex, so the router's NetDB lock **wrapped** the routing table's mutex for the whole population, on the router's **live** maintenance cadence: the population ran at startup and again on every tick of the participation maintenance owner, and the NetDB discovery tick, the publication tick, the peer reconcile, the peer pool and the relay roles all queued behind it. The population is now a **short, bounded read** whose guard is released before the read returns, so the indexing happens with **no** NetDB lock held and the router's NetDB lock never nests inside the routing table's. The source yields the **records**, never a peer's word about another peer, so the table's own signed-evidence rule stays the table's rule and the store's selection surface is unchanged. The population's absence is never skipped silently: a missing store or a poisoned lock is a **typed, counted refusal**, counted under its own reason and never written into a peer's profile. The plan adds no store, lock, owner, configuration key, task, timer, listener or socket, it changes no transport file and no runtime file, and `Cargo.toml` and `Cargo.lock` stay byte-identical. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero
| 540 | closed | passed-the-netdbs-prune-must-not-walk-the-population | `plans/implementation/network-participation/540-the-netdbs-prune-must-not-walk-the-population.md` | `plans/closure/network-participation/540-status.md` (implementation `360b59dd`; the lane and the guard `9a1c515a`; the documentation, the inventory and the amendment log `a12e6199`) | The NetDB's prune must not walk the population. The validated store's prune found the stale records by walking **every** retained record, and the daemon's peer reconcile called it **under the router's NetDB lock** -- the bootstrap's mutex, which *is* the router's NetDB lock. The prune was on the router's **live** maintenance cadence, so the router's NetDB lock was held across an O(population) walk and every other NetDB reader queued behind it. The store now maintains an **age index** -- the retained records' publication times, ordered -- on exactly the paths that insert and remove a record, so the prune walks only the **stale** records and its cost is proportional to what it **removes**, not to the population. The index is **exact** and is never rebuilt by a scan, so a stale record the index missed would be a silent retention failure the lane catches. The prune's **signature** and its **semantics** are unchanged: it still removes every record past the window, in one call, and Plan 507's pinned call site and signature stay exactly as they are, so no predecessor's guard is extended. The store's **selection** paths and its **statistics** are untouched, the byte accounting and Plan 538's floodfill advertiser count are still released with the record, and the router's own RouterInfo is still never a prune victim. The plan **extends** no other plan's guard -- Plan 507's, Plan 538's and Plan 539's lanes and guards stay byte-identical, and the plan's own guard pins all six digests. The plan's production change moved the lines in `crates/i2pr-netdb/src/store.rs` that Plan 538's and Plan 539's closed closure records cite; those records are **not** rewritten, and the plan's amendment log carries an **additive pointer table** naming each construct's line before and after the change. The plan adds no store, lock, owner, configuration key, task, timer, listener or socket, it changes no transport file and no runtime file, it adds no dependency, and `Cargo.toml` and `Cargo.lock` stay byte-identical. The router's validated store is still the bootstrap's store and the composition root's shape is still proven statically; both keep their named owner, and the plan **reduces** what that successor must do. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 541 | closed | passed-the-routers-floodfill-selection-must-not-be-narrowed-by-the-group-providers-bound | `plans/implementation/network-participation/541-the-routers-floodfill-selection-must-not-be-narrowed-by-the-group-providers-bound.md` | `plans/closure/network-participation/541-status.md` (the implementation, the lane and the guard `e0b9d853`; the documentation, the inventory and the amendment log `36b16161`) | The router's **authoritative** floodfill selection store -- the `DestinationTunnelCoordinator`'s store, which `candidate_hashes` and `version_gated_candidate_hashes` read -- was fed `Bootstrap::validated_router_info_snapshot()`, and that snapshot is the **first 256 records in ascending `RouterHash` order**. The bound existed for the **group provider**'s RouterInfo supply, but the snapshot had **five** consumers and two of them wanted the router's **floodfill advertisers**: the Destination-groups seed and the reconcile's feed into that same store. The floodfill advertisers are distributed across the hash space, so the selection store held an arbitrary subset -- typically **no** advertiser at all -- and the router then refused its own LeaseSet2 publication and its destination build hops, even though its NetDB held thousands of floodfill advertisers. The live discovery spine's learned records never reached the selection store either: the reconcile re-inserted the prefix, and the prefix does not change when the NetDB grows. The store now maintains an **advertiser index** -- the retained floodfill advertisers' hashes -- on exactly the paths that maintain the record map and Plan 538's advertiser count, so the selection walks the index instead of scanning the record map, and it makes the selection store's feed carry the **advertisers**. The index is **exact** and is never rebuilt by a scan, and the selection **still filters** on `advertises_floodfill()`, so the index's word never replaces the record's own evidence and Plan 538's guard needs no extension. The group provider's bound and the three other consumers -- the NTCP2 lookup's candidate pool, the peer-profile learn cadence and the controlled NTCP2 dial -- keep the bounded prefix. The plan **extends** no other plan's guard: Plan 506's, Plan 507's, Plan 538's, Plan 539's and Plan 540's lanes and guards stay byte-identical, and the plan's own guard pins all ten digests. The plan's production change moved the lines in `crates/i2pr-netdb/src/store.rs`, `crates/i2pr-daemon/src/peer_reconcile.rs`, `crates/i2pr-daemon/src/bootstrap.rs` and `crates/i2pr-daemon/src/lib.rs` that Plans 534's, 538's, 539's and 540's closed closure records cite; those records are **not** rewritten, and the plan's amendment log carries **additive pointer tables** naming each construct's line before and after the change. The plan adds no store, lock, owner, configuration key, task, timer, listener or socket, it changes no transport file and no runtime file, it adds no dependency, and `Cargo.toml` and `Cargo.lock` stay byte-identical. The router's validated store is still the bootstrap's store, the advertiser snapshot is still a copy taken under the router's NetDB lock, and the peer-profile store's feed is still the bounded prefix; all three keep their named owner. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 542 | closed | passed-the-netdbs-retention-must-not-depend-on-the-service-tunnel-posture | `plans/implementation/network-participation/542-the-netdbs-retention-must-not-depend-on-the-service-tunnel-posture.md` | `plans/closure/network-participation/542-status.md` (the production change `05bef9ed`, repaired in `f5c458ba`; the lane and the guard `00366ce4`; the documentation, the inventory and the amendment log `ccaa870c`) | `RouterInfoStore::insert` **refuses** at the quota and **never evicts**, and the tree's own documentation of the prune states the consequence in as many words: a NetDB that filled up would refuse every new peer, permanently, and would keep a record the router's own validation policy would refuse to accept today. The operation that prevents that -- `Bootstrap::prune` -- had exactly **one** production caller, `PeerReconcile::prune_bootstrap`, and `PeerReconcile` is constructed **only** inside `ServiceProduct`, whose only `ServiceProductSpec` was built inside `if has_enabled_groups`. That gate was `service_tunnels_active(config)` -- I2PControl, router-network SAM, or an enabled service tunnel -- and every one of those is **false** by default. So in the posture where the router ran SSU2 and nothing else, the NetDB was **write-only**: the reseed, the NetDB cache and the authenticated unsolicited `DatabaseStore` kept feeding it, it reached `netdb.max_records` (4 096) or `netdb.max_encoded_bytes` (4 MiB), and then it refused **every** subsequent peer for as long as the router ran. The retention prune was not narrowed; it was **unreachable**. The plan gave the retention prune an owner that runs whenever the NetDB is enabled, so the router's peer knowledge turns over in every posture. It **shares** the retention window rather than restating it -- Plan 507's closed guard pins its derivation, so the new caller **imports** it -- and it reuses the reconcile's own `PruneOutcome`, which became `pub`, so the two callers cannot disagree about what a prune outcome is. The step rides the **participation maintenance period** the router already configures, so **no** new task, timer, listener, socket or configuration key is added, and the routing table's population, the exploration job, the profile feed and the discovery spine keep their existing gates: the router's ability to *use* its NetDB is no longer the condition of its ability to *forget*. The plan **extends** no other plan's guard -- Plan 506's, Plan 507's, Plan 538's, Plan 539's, Plan 540's and Plan 541's lanes and guards stay byte-identical, and the plan's own guard pins all twelve digests. The defect was **reachability**, not mechanism, and the plan did not 'fix' it by widening the store's quota or making the prune faster. The plan's own negative controls found two defects before it closed: the lane was testing `Bootstrap::prune` rather than the production step, and the guard's first rule could not tell a started cadence from a dead one; both were corrected in the evidence. The router's validated store is still the bootstrap's store, and the step's reachability is proven statically rather than behaviourally; both keep their named owner. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 543 | closed | passed-the-participation-ledger-must-not-exhaust-the-exploratory-pool | `plans/implementation/network-participation/543-the-participation-ledger-must-not-exhaust-the-exploratory-pool.md` | `plans/closure/network-participation/543-status.md` (the production change, the lane and the guard `a42569c3`; the documentation, the inventory and the amendment log `8ee4f385`) | The exploratory build driver's peer pool was **permanently exhaustible**. `ParticipationLedger` records how often each peer has been selected, and the selection skips any peer whose counter has reached the cap. The counter **saturates** at the cap, and the ledger's only other release is eviction of the **oldest** entry when it is **full** -- but the ledger tracks 4 096 peers while the profile store's population is the bounded 256-record prefix the reconcile feeds it. The population is a few hundred and does not churn, so eviction never fired and no counter was ever released: after at most 256 x 8 = 2 048 selections the exploratory build driver's selection -- its only live peer source -- was **permanently empty**, and the router stopped building exploratory tunnels for as long as it ran. A participation fact is now a fact about a **window**: the ledger's entry carries a per-peer instant, `reclaim(now_ms)` releases every entry whose last selection is outside the window together with its eviction-order slot, and `PARTICIPATION_WINDOW_MS` is a `const` derived through a `const fn`, so it cannot be configured and cannot be restated. The release rides the clock the driver **already advances**, so no task, timer, listener, socket or configuration key is added. The selection's skip rule and the public `counts()` view are **unchanged**: a released entry leaves the map, so a released peer reads zero exactly as a peer that has never been selected. The counter's cap and the ledger's entry bound are unchanged too -- a peer used recently is still skipped, and the plan changes only how long an over-used peer stays over-used. The plan **extends** no other plan's guard: Plan 505's, Plan 506's, Plan 507's, Plan 538's, Plan 539's, Plan 540's, Plan 541's and Plan 542's lanes and guards stay byte-identical, and the plan's own guard pins all sixteen digests. The defect was **permanent exhaustion**, not slowness: raising the cap only moves the exhaustion later, and shrinking the ledger would evict peers the policy never intended to release. Two candidates from the same survey were rejected as not defects -- the version gate's ordering against the distance truncation is the DHT's placement rule, and the destination build-hop prefix narrows rather than starves. The peer-profile store's feed is still the bounded prefix, the exploratory posture is still not dialable against a public deployment, and the router's validated store is still the bootstrap's store; all three keep their named owner. The delivery stays confined to the controlled loopback profile, the production SSU2 peer-test driver stays unbuilt, the `B` advertisement and `caps=f` stay with their owners, and the stock-peer half stays blocked on Plan 493's authorized two-host topology. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 544 | closed | passed-the-routers-own-routerinfo-must-reach-a-private-lan-peer-out-of-band | `plans/implementation/network-participation/544-the-routers-own-routerinfo-must-reach-a-private-lan-peer-out-of-band.md` | `plans/closure/network-participation/544-status.md` (the plan, the registry's row and the roadmap's row with the export helper `eeedb7b6`; the lane, the guard and the inventory row `e1ed8520`; the documentation, the gates and the amendment log `228a8ef6`) | the router's own RouterInfo must reach a private-LAN peer out of band. An isolated private-LAN run has no floodfill to publish the router's RouterInfo to, and the SSU2 publication path is loopback-clamped by design (`crates/i2pr-runtime/src/ssu2_runtime.rs:3671`) -- observed in production on the arm64 lab node as `InvalidPublication`, not inferred. The only remaining route is the lab handoff every I2P test topology has used: the operator copies the record across. That requires the router to **produce** the record in the form the peer's cache loader accepts, and it does not: after a run the arm64 data dir held only `router.identity` and the two transport identities. The peer's loader derives its expected key from the **filename** (`crates/i2pr-netdb-persist/src/cache_loader.rs:272`), so the file must be named with the lowercase hexadecimal router hash, and any other name is a silent `KeyMismatch`. The plan makes the router write its own signed record to `<data_dir>/export/<router-hash>` at `0600` in a `0700` directory, beside the existing inspection publication, logging the hash and the path. It deliberately does **not** write to `netdb/routers/`, which is the cache the router loads into its own store at startup -- a router that found itself there would hold its own record as a peer. The path was proven by hand before registration: two instances, one exporting and the other seeded from that file, produced `record_count=1` on the peer and then `authenticated RouterInfo store applied to bootstrap peer store transport_family="ssu2" inserted=true` -- an authenticated SSU2 session carrying I2NP between two i2pr routers. The plan claims **no** T4/T5 and nothing about stock routers. It records three findings with their owners instead of fixing them: `ssu2.advertise` is inert in every posture because the clamp also requires `Reachable`, `publish_router_hash` exists with **zero** production callers, and the two-transport record is gated on `[floodfill].qualification_profile` so a lab operator must set the **floodfill** key to get an SSU2 endpoint into the record at all. It adds no configuration key, no dependency, no listener and no socket, and `Cargo.toml` and `Cargo.lock` stay byte-identical. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 545 | closed | passed-the-ssu2-pool-must-not-be-floodfill-only | `plans/implementation/network-participation/545-the-ssu2-pool-must-not-be-floodfill-only.md` | `plans/closure/network-participation/545-status.md` (the fallback `6e807e88`; the observability `6ba8ba98`; the plan, the registry's row and the roadmap's row `421f6aba`; the lane, the guard and the inventory row `e1ed8520`; the guard's ceiling rule `26c53a51`; the inventory id `ea7e221b`; the documentation and the amendment log `b626866f`; the two fixes the floor demanded `6af68a8b`; the amendment correction `e92019b1`) | the SSU2 pool must not be floodfill-only. The outbound SSU2 session pool's only candidate source was `select_version_gated_floodfills`, so it could dial floodfills and nothing else. On a private LAN that population is **empty by construction**: floodfill eligibility requires a publicly routable address (`crates/i2pr-daemon/src/floodfill.rs:965`, `is_publicly_routable_host`), and `controlled_loopback` floodfill requires loopback binds, so no private-LAN record can advertise `f`. Measured on the two-host lab: `normal floodfill opted in; evaluating eligibility requested=true role="Disabled"`, `floodfill_advertisers=0`, and the pool planned nothing. The gap is not LAN-specific: on the public network the pool dials the floodfill subset and never the peers the router actually learned, so an ordinary peer and this router never hold an SSU2 session. The plan makes the pool **prefer floodfills and fall back** to any version-eligible peer -- the operator's chosen posture -- by adding `select_version_gated_peers`, the floodfill selector's sibling over the whole store: same XOR-distance ordering, same exclusion set, same `max_candidates_considered` ceiling, and the same gate reached through a shared `gate_candidates`, so the refusal reasons and the `examined == accepted + refused` identity are unchanged. The pool's ceilings (`MAX_POOLED_PEERS`, `MAX_DIALS_PER_PERIOD`) are **not** weakened: the fallback adds candidates, not capacity, and a refused candidate is still counted rather than evicting a peer the pool already holds. The companion commit `6ba8ba98` makes the pool observable -- its tick counters and every dial outcome are logged, and the three consecutive `.ok()?` failures in the SSU2 address parse are each named -- because the pool's silence had already cost a diagnosis: it *was* planning a dial and the dial did succeed, and both facts were invisible. With the fallback in place the two-host lab reported `planned=1 dials_started=1` then `outcome=Established` in 49 ms, the first SSU2 session between two i2pr routers on separate machines. The plan adds no configuration key, no dependency, no listener and no socket, and `Cargo.toml` and `Cargo.lock` stay byte-identical. **Advertises nothing** -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero |
| 546 | registered | registered-the-loopback-interlock-on-publication-must-become-an-operator-precondition | `plans/implementation/network-participation/546-the-loopback-interlock-on-publication-must-become-an-operator-precondition.md` | — | the loopback interlock on publication must become an operator precondition. The router can publish an SSU2 address only when it is bound to **loopback**, so the address it publishes is `127.0.0.1`. Everything built on publication therefore works only in a loopback lab: `ssu2.advertise` is inert, the floodfill role evaluates to `Disabled` in every posture, and no router can be a floodfill for another machine. Plans 544 and 545 made two hosts find each other and hold sessions; they did not make either host *addressable*. Measured on the three-host LAN: every node logs `role="Disabled"` beside `floodfill_advertisers=0`, and the router's own publication reports `outcome=RefusedNoTarget`, so the correlated two-way reply has no target to correlate with. Three predicates produce that, each one line: `publication_material` refuses every non-loopback bound socket; `note_explicit_bind_for_controlled_qualification` refuses the same binds, and it is the **only** production source of a `LocalConfiguredBind` corroboration -- `note_observed_external_address` has no production caller and `note_peer_test_outcome` is reached only from the controlled peer test, so that predicate is the switch that decides whether the runtime makes a reachability claim at all; and `floodfill::is_normal_qualified_address` re-checks public routability, which rejects `is_private()`. **The loopback predicate was never an architectural invariant.** It exists to stop the router publishing an address it cannot serve, because a router that advertises a reachability it does not have gets blocked by the peers it wastes, and a widely blocked address makes live-network testing much harder. That reasoning is retained and the judgement moves to the operator: a default build still publishes nothing but loopback, and an operator who knows the host is directly reachable at its bound address may say so through `[ssu2] publish_bound_address`, off by default. **The precondition is the point, not a caveat**: `Reachable` from a configured bind means the socket is bound to that address, which is true on a lab LAN or a directly-connected public host and false behind NAT, where the bound address is not the address peers see -- so a NAT'd host must not set the key, and live testing from behind NAT stays blocked on the **production SSU2 peer test**, which the tree has never built and which this plan names as its successor rather than attempting. The change is one config field, two relaxed predicates and one qualification arm; it adds no listener, no socket, no dependency and no task, keeps the reachability and expiry tests unchanged, and leaves `Cargo.toml` and `Cargo.lock` byte-identical. The floodfill's routability re-check becomes "the runtime produced the material", because two authorities for one question either agree and are dead code or disagree and are a bug. **Advertises nothing new** beyond the `f` an operator's own role switch already asks for -- `router.version` stays `0.9.62` and the inventory's advertised count stays zero. **Measured after implementation**: with the key set on a LAN host the role still evaluates to `Disabled`, because the normal path never records a configured-bind corroboration and the re-dating path cannot install a dual-transport record. Both are recorded in the plan's §17.3 and the plan stays **registered** rather than closing -- its acceptance criterion is not met. |
| 547 | closed | blocked-t4-publication-target-bootstrap | `plans/implementation/network-participation/547-an-ssu2-only-router-must-be-able-to-prove-its-own-reachability.md` | `plans/closure/network-participation/547-status.md` (the owner and the re-dating path `0d7fc09c`; the lane, the guard and the inventory `a558d37f`; the docs `a17efbd1`; the guard's exact-call pin `736739fb`; the seam rename `f430b453`; the reporting `4139fc7d`; the arm64 artifacts `2c6f8bdb` and `d4647de1`) | an SSU2-only router must be able to prove its own reachability, and a re-dated record must be installable. Two gates stand between Plan 546's relaxation and a router that can advertise a reachable address, and neither is a predicate. **The first**: a router that runs only SSU2 cannot corroborate its own reachability, because the peer-test owner lives inside `ServiceProduct`, which the daemon builds only when `service_runtime_active` holds -- so on the posture this tree supports best there is no corroboration at all and `publication_material` refuses before any address predicate is consulted. The recorder itself works: `ServiceProduct::handle_inbound_peer_test` already calls `note_confirmed_peer_test`, which records `ReachabilitySignal::PeerTestResult`. The defect is **ownership**, and it is the same shape Plan 542 found for the NetDB's retention prune: a capability that belongs to the SSU2 service is owned by the destination-group product, and is therefore absent exactly when the router is an SSU2-only router. **The second**: a re-dated dual-transport record cannot be installed, because `refresh_local_router_info_record` installs through `install_local_router_info`, which passes no NTCP2 endpoint, and the install gate then requires the record to carry no NTCP2 address -- so a record naming both transports has never been installable after a re-date. The scoped installer exists and is already used on the record-change path; the re-dating path simply never reaches it. The plan moves the owner to where an SSU2-only router can reach it and supplies the endpoint to the install, while keeping every safety property: `ssu2.peer_test` stays off by default, the daemon never writes reachability itself, the install gate's NTCP2 test is supplied rather than skipped, and there is **one** owner -- two consumers would answer the same probe twice. The property that makes the operator's key in Plan 546 safe is explicit: a peer test that **contradicts** the address must be able to veto publication, so a NAT'd host that wrongly sets the key is refused rather than silently advertising. No new configuration key, no new listener, no new socket, no new dependency; `Cargo.toml` and `Cargo.lock` stay byte-identical and `router.version` stays `0.9.62`. **What is not claimed**: the floodfill's serving behaviour against stock peers, live-network admission, or any NAT traversal -- Plan 493 owns the stock-peer question. |
| 548 | registered | registered-a-publication-must-reach-a-floodfill-in-a-network-that-holds-no-floodfill-advertisement | `plans/implementation/network-participation/548-a-publication-must-reach-a-floodfill-in-a-network-that-holds-no-floodfill-advertisement.md` | — | The publication's target selection reads the **publisher's** NetDB for a record that advertises floodfill (`publication_targets_excluding` -> `select_version_gated_floodfills`), and on an isolated network no host holds one: Plan 547 measured all three hosts of a three-node private LAN advertising `caps="4"`, so every publication cycle on every host ended `RefusedNoTarget` -- 3 attempts per host over 3 h, 0 published -- even though the floodfill qualification gate had reached `role="Active"` on the real LAN host. Three source facts make it a deadlock rather than an operator mistake: the floodfill's own publication is refused for the same reason; the production router runs no RouterInfo-kind lookup, so a peer cannot fetch the record it does not hold; and the out-of-band export (`export_local_router_info`, reached only from the NTCP2 shared-record path at startup) is written **before** activation and never rewritten, so the record an operator can hand to a peer can never carry `caps=f`. The plan makes a publication reach a floodfill on such a network -- by handing out the record the gate actually installed, or by an explicitly configured target in the operator-precondition shape Plan 546 established -- without relaxing the floodfill predicate, without minting `caps=f` outside the process that owns the signing key, without writing a secret, and without implementing a RouterInfo-kind lookup (which is a successor plan, not a work package). The peer test is **not** the blocker here: it ran 39/39 on the floodfill host. **What is not claimed**: that a public network needs this at all, the sustained floodfill role (a separate finding, owned by the ssu2 roadmap's reachability observability), or stock-peer qualification -- Plan 493 owns the stock-peer question. |
| 549 | registered | registered-a-validated-path-must-stay-validated-while-the-session-lives | `plans/implementation/network-participation/549-a-validated-path-must-stay-validated-while-the-session-lives.md` | — | `Reachable` requires **three** distinct corroboration classes inside the 30-minute observation TTL, and only two of them are refreshed by traffic a healthy long-lived session produces: class 0 `LocalConfiguredBind` is re-asserted on the runtime's maintenance pass (Plan 535) and class 3 `PeerTestResult{Confirmed}` completes every 5 minutes, while class 1 refreshes only when a peer sends an SSU2 Address block and class 2 `ValidatedPath` only while a *candidate* path is being migrated to. A stable session produces neither, so the state sits at exactly the corroboration floor, `CandidateReachable`, and `publication_material` refuses: only a path that keeps re-handshaking or migrating can hold `Reachable`, which is backwards. Plan 547 measured it -- the floodfill host reached `role="Active"` and withdrew 29 m 30 s later when the last handshake observation crossed the TTL. The gap is documented and was never given an owner: `specs/protocols/09-ssu2.md` says "the re-record is a follow-up" and Plan 530's row calls it "a named follow-up". WP1 was executed at registration against the pinned i2pd `2.61.0` (`635b013a`) and it rejected the obvious fix: the reference does **not** send Address blocks on ordinary data packets (its Data sender emits DateTime + Ack + Padding; every `CreateAddressBlock` site is a handshake, termination, hole punch, path challenge/response, or peer-test msgs 6/7), so adopting that would make this router invent wire behaviour to satisfy its own model. The chosen fix is a **bounded re-validation of the path in use**: the reference answers every PathChallenge unconditionally and ignores a PathResponse it did not request, so the peer is unaffected beyond one small datagram, and the matching response is an authenticated round trip on the path the router actually publishes. The current path cannot be challenged today -- `note_authenticated_packet` returns `Ok(None)` for the validated endpoint and the challenge budget is per-session -- so the path module gains a re-validation entry point whose outcome is structurally **distinct** from the migration's `Validated`, and the runtime drives it from the **existing** maintenance pass with one outstanding probe per session. The model is untouched: the signal kinds, the classes, the corroboration floor of two, the contradiction floor of one and the TTL are all unchanged, `Reachable` still needs three classes, the daemon still records no signal of its own, and one observation still records exactly one class. No configuration key, no codec or block change, no new task, timer, listener or socket; `router.version` stays `0.9.62`, the inventory stays unadvertised with its advertised count at zero, and `Cargo.toml`/`Cargo.lock` stay byte-identical. **What is not claimed**: class 1's producer, which only the SSU2 in-band peer test (block type 13, msgs 4-7, Address block in 6/7) supplies the way the reference does -- that is a named successor, not a work package here; nor Plan 548's publication-target bootstrap, a public-network claim, or stock-peer qualification. |
| 551 | closed | passed-the-router-finds-its-first-peers-without-hand-seeded-records | `plans/implementation/network-participation/551-the-router-must-find-its-first-peers-without-hand-seeded-records.md` | `plans/closure/network-participation/551-status.md` (implementation `b24a3ce4`; one admission rule shared by the pre-flight and start-up, one derived participation posture, and `anchors/` shipping the layout and rule rather than unverifiable third-party trust material) | A router cannot reach a first peer set without hand-copied records: `[reseed] enabled` defaults false (`config.rs:1195`) and `sources` defaults empty (`:309`), and Plan 550's LAN lab measured `examined=0` until records were copied into `netdb/routers/`. The reseed pipeline itself is closed (Plan 432), so the gap is composition, not protocol. This plan ships a pinned anchor representation, a typed `NoPeerSet` participation refusal, counters and an operator procedure — and deliberately does **not** flip the default, which Plan 556 decides. |
| 560 | closed | `passed-evidence-gated-advertisement-with-no-advertisement-issued` | `plans/implementation/network-participation/560-advertisement-must-be-evidence-gated.md` | `plans/closure/network-participation/560-status.md`: one verification rule with two callers (in-process capability seam and the offline `i2pr advertisement verify`), a typed refusal per unmet predicate and a permit constructible only by the rule. **No advertisement issued** — R3 needs a stock peer across two independent families, which a private LAN cannot produce. `router.version` stays `0.9.62`; the advertised count stays zero. Open findings F2–F5 are recorded, not widened |

| 570 | closed | `passed-reseeded-public-floodfills-are-dial-candidates` | `plans/implementation/network-participation/570-reseeded-floodfills-are-the-joins-first-peers.md` | `plans/closure/network-participation/570-status.md` | Infrastructure. A verified reseed fixture's floodfill RouterInfo with qualified public SSU2 is the dial and publication candidate when `ssu2.public_dial` is set. The sparsity gate uses the existing thresholds (50 routers, 5 floodfills). An NTCP2-only floodfill is `skipped_no_ssu2`. No public socket. **Advertises nothing** — `router.version` stays `0.9.62` and the inventory's advertised count stays zero. |
| 571 | blocked | `blocked-session-not-measured` | `plans/implementation/network-participation/571-one-ssu2-session-to-a-public-floodfill.md` | `plans/closure/network-participation/571-status.md` | Capability. ADR 0043 R1 is not measured. Plan 570 is closed. The ignored lane fails closed without `I2PR_PUBLIC_JOIN_R1_CONFIG` and `I2PR_PUBLIC_JOIN_R1_EVIDENCE`. No session and no correlated lookup. This blocked close does not unblock Plan 572. Routine CI does not send the traffic. |
| 572 | blocked | `blocked-delivery-status-not-measured` | `plans/implementation/network-participation/572-publish-a-globally-routable-address.md` | `plans/closure/network-participation/572-status.md` | Capability. ADR 0043 R2-public is not measured. Plan 549 is still registered and Plan 571 did not pass. The ignored lane fails closed without its environment, and `scripts/check-public-join-r2-evidence.sh` rejects an R2-LAN file. A pass would not unblock Plans 493 or 494. |
| 573 | closed | `passed-public-path-waits-for-a-confirmed-address` | `plans/implementation/network-participation/573-the-public-path-publishes-and-grows-sessions-like-i2pd.md` | `plans/closure/network-participation/573-status.md` | Infrastructure. ADR 0045. A globally routable handshake address against a non-routable bind is a candidate. A confirming peer test installs it. The publisher uses the operator's dial grant and waits 10 seconds while the record has no publishable direct host. A failed dial is deferred. Floodfill stays deferred. The corrected trial sent no store and did not enter `Firewalled`. Does not measure R1 or R2 and does not unblock Plans 493 or 494. The wait governs the direct host. It is not the join. |
| 574 | closed | `passed-demonstrate-the-router-joined-the-public-network` | `plans/implementation/network-participation/574-demonstrate-the-router-joined-the-public-network.md` | `plans/closure/network-participation/574-status.md` | Capability. ADR 0046. One authorized 2026-12-14 run on the public-trial data directory: 802 routers and 353 floodfill advertisers at baseline, SSU2 session to peer `34c158da` established, participant DatabaseLookup handed before shutdown (the peer answered DatabaseStore, counted but not required), clean shutdown at 23:12:17Z, identity `2ec1012d` unchanged, ports free. A confirmed address, a self-store, a correlated self-lookup, a `DeliveryStatus`, a peer-test verdict, and sessions remaining after shutdown are not blockers. Plans 571 and 572 stay their own measurements and do not block this plan. Evidence `docs/operations/public-trial/public-join-membership-2026-12-14.txt`. **Advertises nothing.** |
| 575 | passed | `passed-sessionconfirmed-names-the-address-peers-see` | `plans/implementation/network-participation/575-sessionconfirmed-names-the-address-peers-see.md` | `plans/closure/network-participation/575-status.md` | Infrastructure. ADR 0047. A public bind that is not globally routable is not the SSU2 host. `ssu2.external_ipv4` is the forwarded IPv4; this host's reading on 2026-12-08 is `96.236.59.180`, and the port stays `17654`. With the key absent, the record is i2pd's unpublished address. A firewalled peer test clears a declared host. No live peer. **Advertises nothing.** |
| 576 | passed | `passed-a-public-peer-accepts-the-session-and-answers` | `plans/implementation/network-participation/576-a-public-peer-accepts-the-session-and-answers.md` | `plans/closure/network-participation/576-status.md` | Capability. One authorized run on 2026-12-08. Peer prefix `7b5e95d6` answered lookup id `1244270` with DatabaseStore and ACKed that id. The local SessionConfirmed line is not acceptance. Does not measure R1 or R2-public and does not close Plan 574. **Advertises nothing.** |
| 577 | blocked | `blocked-peer-test-not-confirmed` | `plans/implementation/network-participation/577-a-confirmed-peer-test-publishes-the-external-host.md` | `plans/closure/network-participation/577-status.md` | Capability. The peer-test request names `ssu2.external_ipv4` when that key is set, and a matching global observation installs it. The 2026-12-09 runs never logged `confirmed_external_installed`. No publish evidence file. Does not close Plan 572 or Plan 574. Does not block Plans 583–588. **Advertises nothing.** |
| 585 | passed | `passed-exploratory-tunnel-first-hop-on-ntcp2` | `plans/implementation/network-participation/585-an-exploratory-tunnel-goes-out-on-ntcp2.md` | `plans/closure/network-participation/585-status.md` | Capability. ADR 0049. One 2026-12-09 run. Peer `9ecf3154` accepted the first hop on NTCP2 and the tunnel installed. The peer also publishes SSU2. `exploration_enabled` stays default-off. **Advertises nothing.** |
| 586 | passed | `passed-destination-leaseset-returns-over-ntcp2` | `plans/implementation/network-participation/586-a-destination-leaseset-returns-over-ntcp2.md` | `plans/closure/network-participation/586-status.md` | Capability, closed. One manual run on 2026-12-09. Store first hop `a525c37a` on NTCP2. Fetch floodfill `b95aca60`. Destination prefix `a2133502`. Floodfill participation stayed off. **Advertises nothing.** |
| 587 | blocked | `blocked-not-integrating` | `plans/implementation/network-participation/587-a-stream-to-a-destination-already-on-the-network.md` | `plans/closure/network-participation/587-status.md` | Capability. Blocked at the Plan 589 §4.4 five-minute early stop on the 2026-12-14 valid attempt (`run-indexer-587c`): identity `2ec1012d`, 802-record baseline, one outbound exploratory tunnel, zero exploratory lookups sent (86 `no-reply-path` refusals), zero inbound tunnels and zero new floodfills before stop; gate never opened, `gate_open=0`, `page_retrieved=0`; first full pair installed only during drain at 22:52:51Z and is excluded. Clean shutdown at 23:01:08Z, 802 records, identity unchanged, ports free. Missing prerequisite is public-peer build responsiveness inside the Plan 589 window; no source defect proven; successor: Plan 617, closed blocked at `blocked-page-not-retrieved` after its 2026-12-20 window (Plan 589 gate opened with 31 in-budget lookups, but no destination tunnel or indexer fetch opened). Plan 589 and Plan 591 passed; transit stays off. **Advertises nothing.** |
| 588 | blocked | `blocked-no-unsolicited-build` | `plans/implementation/network-participation/588-an-unsolicited-transit-tunnel-arrives-on-ntcp2.md` | `plans/closure/network-participation/588-status.md` | Capability. One 30-minute run on 2026-12-09 with participation on, exploration off, and no bandwidth letter on the public record. No inbound NTCP2 session. The 05:28Z ShortTunnelBuild is Plan 584. This window is not repeated. Plan 592 is the next one. Starting a router to send the build is a stop. **Advertises nothing.** |
| 589 | closed | `passed-the-router-integrates-before-a-live-window` | `plans/implementation/network-participation/589-the-router-integrates-before-a-live-window.md` | `plans/closure/network-participation/589-status.md` | Capability, closed. One passing run on 2026-12-11, after two windows that stopped `exploration-not-growing`; the passing run is the third window on that data directory. The reload proof is the 2026-12-12 replay: identity `2ec1012d`, store 1018 at the first clean shutdown and 1018 at the second cache load, 22 new floodfills, exploratory tunnel up. Exploration stays default-off in the committed trial file. **Advertises nothing.** |
| 590 | closed | `passed-public-record-carries-the-bandwidth-letter` | `plans/implementation/network-participation/590-the-public-record-carries-the-bandwidth-letter.md` | `plans/closure/network-participation/590-status.md` | Infrastructure, closed. No socket. The publication tick installs the derived bandwidth letter on `ssu2.external_ipv4`. No `caps=f`. Loopback builders stay loopback-only. `router.version` stays `0.9.62`. **Advertises nothing.** |
| 591 | closed | `passed-stream-retries-when-its-tunnel-drops` | `plans/implementation/network-participation/591-a-stream-retries-when-its-tunnel-drops.md` | `plans/closure/network-participation/591-status.md` | Infrastructure, closed. No socket. A lost tunnel resends the unacknowledged range on another lease of the same LeaseSet, at most 3 times. **Advertises nothing.** |
| 592 | blocked | `blocked-exploration-slow` | `plans/implementation/network-participation/592-an-unsolicited-transit-tunnel-after-the-router-has-integrated.md` | `plans/closure/network-participation/592-status.md` | Capability. Blocked at the Plan 589 integration gate: 1 new floodfill at the thirty-minute budget, clean shutdown, no hour. Seven transit accepts, six after SIGTERM, none forwarded. The dual-transport NTCP2 install was refused with a lossy `InvalidIdentity`, so the published record stayed classless and the letter is a derivation from the enforced rates, not an observation. The tooling lands in the working tree, and the checker now refuses a letter with no observed classed install; an identical replay is not a method. **Advertises nothing.** |
| 593 | closed | `passed-closure-records-and-evidence-agree` | `plans/implementation/network-participation/593-the-closure-records-and-their-evidence-must-agree.md` | `plans/closure/network-participation/593-status.md` | Infrastructure, closed. Corrective to 588–591: the 589 evidence proves the reload against the first process's count at clean shutdown (`first_shutdown_records=1018`, `second_cache_loaded_records=1018`, `post_load_second=1018`), `new_floodfills=22` equals 22 distinct stored prefixes, the publication target is recorded separately, the two-process driver lands at `tests/integration/network-participation/run-integration-replay.sh` with this closure, and the records state what the closing commit established. The shutdown count already existed as `integration_store_count`; no production field was added. No status token changed. **Advertises nothing.** |
| 594 | closed | `passed-handoff-floor-without-widening-a-contract` | `plans/implementation/network-participation/594-the-line-meets-the-handoff-floor-without-widening-a-contract.md` | `plans/closure/network-participation/594-status.md` | Infrastructure, closed. Workspace `clippy -D warnings` exits 0 with no crate-level allow and four item-scoped ones, `caps=O` is refused on both builders with the floodfill `caps="fN"` composition unchanged, and the routing pin is documented as sticky with a test that fails against a one-shot pin. One production behavior change, and it narrows. **Advertises nothing.** |

| 595 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/595-an-unsolicited-transit-tunnel-after-a-store-independent-integration-gate.md` | `plans/closure/network-participation/595-status.md` | Capability, blocked. One 30-minute store-independent gate run on 2026-12-14 with identity `2ec1012d`: identity unchanged, 6 exploratory tunnels and 159 lookups inside the budget, but loaded cache 0 then 77 (floor 500), first routing-table tick 25 (floor 40), and inbound NTCP2 promotions 0 (floor 5). No hour started, no transit window ran; clean shutdown at 18:23:43Z and ports free. Successor: Plan 602. **Advertises nothing.** |
| 596 | closed | `passed-the-public-record-installs-its-classed-dual-transport-ntcp2-address` | `plans/implementation/network-participation/596-the-public-record-installs-its-classed-dual-transport-ntcp2-address.md` | `plans/closure/network-participation/596-status.md` | Infrastructure, closed. Corrective to Plan 592 High. Derives a qualified SSU2 published address from the declared-external operator-bind base and names the failing check and branch instead of `InvalidIdentity`. The bounded 2026-12-14 live observation logged `transition="public_ntcp2_address_installed" branch="classed" class_letter=N`, shut down cleanly, kept identity `2ec1012d` unchanged, and freed ports; evidence `docs/operations/public-trial/ntcp2-classed-install-2026-12-14.txt`. Qualification rules, global-host checks, `caps=f` refusal, and `router.version` unchanged. **Advertises nothing.** |
| 597 | closed | `passed-shutdown-stops-admitting-transit-builds` | `plans/implementation/network-participation/597-shutdown-stops-admitting-transit-builds.md` | `plans/closure/network-participation/597-status.md` | Infrastructure, closed. Corrective to Plan 592 Medium/Low. Graceful shutdown clears the shared admission flag and the transit owner refuses new builds with `refusal_reason=shutting-down`, counted, while established transit tunnels keep retirement and forwarding until cancellation; each transit-owner log line names its ingress transport tier (`ssu2-transit`/`ntcp2-transit`, neutral when unspecified). Deterministic tests and self-tests pass; no live run claimed. **Advertises nothing.** |
| 598 | registered | `registered-public-nat-hole-punching-parity` | `plans/implementation/network-participation/598-public-nat-hole-punching-parity.md` | | Capability. Awaits an operator-authorized firewalled public host; Plan 574's join record passed on 2026-12-14. Proves an introduced SSU2 session via RelayIntro/hole-punch without publishing a direct host, reusing Plans 523–537 and 550; a direct session or the port-forwarded trial host is not evidence. **Advertises nothing.** |
| 599 | registered | `registered-ipv6-ssu2-independent-interoperability` | `plans/implementation/network-participation/599-ipv6-ssu2-independent-interoperability.md` | | Capability. Awaits an IPv6-capable lab lane host. One independent SSU2 session over IPv6 against exact-pinned i2pd 2.61.0 with no IPv4 fallback, closing `ssu2_ipv6_interop` at the independent-interop level without a public IPv6 addressability claim. **Advertises nothing.** |
| 600 | registered | `registered-a-public-ntcp2-only-peer` | `plans/implementation/network-participation/600-a-public-ntcp2-only-peer.md` | | Capability. Awaits a live public router that publishes only NTCP2 (or a recorded blocked scan). Shows or repairs NTCP2-only peer selection, authentication, and one participant exchange while the SSU2 pool keeps counting it `skipped_no_ssu2`; no second router or fabricated peer. **Advertises nothing.** |
| 601 | registered | `registered-classic-long-and-variable-tunnel-build-records` | `plans/implementation/network-participation/601-classic-long-and-variable-tunnel-build-records.md` | | Capability. Awaits the pinned-source audit of 528-byte classic build-record cryptography. Removes the opaque `DeferredBuildRecords` treatment of I2NP types 21–24 at parity with `ShortTunnelBuild`, or records a typed counted refusal and registers the crypto successor; no crypto invention. **Advertises nothing.** |
| 602 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/602-loaded-cache-and-inbound-ntcp2-links-before-the-transit-window.md` | `plans/closure/network-participation/602-status.md` | Capability. Successor to blocked Plan 595. WP1 attributed the zero load to the 24-hour `DEFAULT_MAX_AGE` freshness rule with a deterministic loader test; WP2 found and fixed the publication-start race with a bounded composed-NTCP2 wait and preserved base record; the 2026-12-14 602c gate run loaded 692 fresh records, installed 8 exploratory tunnels, sent 423 lookups, grew the routing table 54→76, and logged the classed install, but inbound NTCP2 promotions were 1 below floor 5 (the second arrived after graceful shutdown and is excluded). Clean shutdown at 21:57:28Z with 795 records, identity `2ec1012d` unchanged, ports free. Successor: Plan 603. **Advertises nothing.** |
| 603 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/603-a-fresh-gate-on-the-grown-classed-store.md` | `plans/closure/network-participation/603-status.md` | Capability. Successor to blocked Plan 602. One fresh 30-minute store-independent gate run on identity `2ec1012d` (fresh baseline 802, classed dual-transport install and publication accepted and acknowledged) held cache, 6 exploratory tunnels, 387 lookups, routing table 55→75 and identity, but inbound NTCP2 promotions were 0 against floor 5. No hour started or transit window ran; clean shutdown at 2026-12-15T00:00:39Z with 908 records, identity unchanged, ports free. Missing prerequisite for that gate is external public-peer inbound NTCP2 dial demand; no local source defect proven, no identical replay registered. Successor: Plan 604, now blocked at `peer-test-not-confirmed`; Plan 611 ran and closed blocked at `integration-not-established`, and Plan 612 ran its 2026-12-18 gate and closed blocked at `integration-not-established` (send fix observable, 3 accepted Msg 6 sends, 0 outcomes, inbound promotions 0 below 5, 887 records at shutdown). **Advertises nothing.** |
| 604 | blocked | `blocked-peer-test-not-confirmed` | `plans/implementation/network-participation/604-peer-test-confirmation-and-reachable-capability.md` | `plans/closure/network-participation/604-status.md` | Capability, blocked. One 30-minute store-independent gate run on 2026-12-17 on identity `2ec1012d` (fresh baseline 529) held all six facts at 13:06:43.787852Z (6 exploratory tunnels, 524 lookups, routing table 47→74, 5 inbound NTCP2 promotions), with classed install `class_letter=N reachable=false`; the peer test started `address=declared_external` but Bob's Msg 4 named a Charlie with no validated record (`no_charlie_record`), giving 0 outcomes and no `R`. Six accepted inbound builds produced 0 forwarded cells; the manual post-gate hour added 3 promotions, 2 builds, 0 forwards, 6 starts and 8 `no_charlie_record` refusals. The driver crashed after the gate on a fixture bug fixed in `d182de24`; clean shutdown at 14:16:54Z with 662 records, identity unchanged, ports free. Successor: Plan 611 ran and closed blocked at `integration-not-established` with 0 outcomes; Plan 612 ran its 2026-12-18 gate and closed blocked at `integration-not-established` (send fix observable, 3 accepted Msg 6 sends, 0 outcomes, inbound promotions 0 below 5, 887 records at shutdown). **Advertises nothing.** |
| 611 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/611-resolve-the-charlie-bob-selects-and-defer-msg4.md` | `plans/closure/network-participation/611-status.md` | Capability. Successor to blocked Plan 604. One 30-minute store-independent gate run on 2026-12-17 on identity `2ec1012d` (fresh baseline 662) held five of six facts (6 exploratory tunnels, 294 in-budget lookups, routing table 47→66, classed install `class_letter=N reachable=false`) but inbound NTCP2 promotions were 0 below 5 (one post-budget promotion excluded). The deferred path ran 3 starts, 3 `charlie_lookup` deferrals and 3 `charlie_record` resolutions, with 0 outcomes and 0 Charlie-path refusals; 1 inbound SSU2 build accepted produced 0 forwarded cells. The driver ended `FAILED: integration-not-established`; clean shutdown at 19:15:21Z with 774 records, identity unchanged, ports free. First missing gate fact is inbound promotions; the resolved path has an unresolved send-observability defect (ignored send result, family-unmatched target selection, message-id-gated pump failure). Successor: Plan 612, now blocked at `integration-not-established`. **Advertises nothing.** |
| 612 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/612-make-the-peer-tests-out-of-session-send-observable.md` | `plans/closure/network-participation/612-status.md` | Capability, blocked. Successor to blocked Plan 611. One 30-minute store-independent gate run on 2026-12-18 on identity `2ec1012d` (fresh baseline 774) held five of six facts (6 exploratory tunnels, 479 lookups, routing table 51→79, classed install `class_letter=N reachable=false`) but inbound NTCP2 promotions were 0 below 5. The deferred path ran 3 in-budget starts, 3 `charlie_lookup` deferrals and 3 `charlie_record` resolutions; the checked send is observable (resolved lines fire only after an accepted out-of-session Msg 6 send, 0 `charlie_send` refusals, 0 send failures) but 0 outcomes, 0 `confirmed_external_installed` and 0 forwarded cells across two accepted inbound builds followed. A post-shutdown start/deferral and `charlie_lookup_timeout` refusal (01:40:09Z) are excluded. Clean shutdown at 01:49:08Z with 887 records, identity unchanged, ports free. First missing gate fact is inbound NTCP2 promotions (external public-peer inbound dial demand); the unobserved outcome has no proven source defect; successor: Plan 613, closed blocked at `blocked-integration-not-established` (stock-compatible three-party peer test landed, a stock-confirmed outcome was observed, the six-fact gate failed and no `R` was earned). **Advertises nothing.** |
| 613 | blocked | `blocked-integration-not-established` | `plans/implementation/network-participation/613-stock-compatible-three-party-peer-test.md` | `plans/closure/network-participation/613-status.md` | Capability, blocked. One 30-minute store-independent gate run on 2026-12-19 on identity `2ec1012d` and the unchanged committed trial file implemented the stock-compatible three-party codec, message order, helper eligibility and conservative result table (ADR 0051), and the exchange produced `DirectReachabilityConfirmed` and `confirmed_external_installed`, but the six-fact gate held only three facts (identity, 6 exploratory tunnels, 369 lookups) and failed the cache floor (0/77 below 500), the first routing-table tick (17 below 40) and inbound NTCP2 promotions (0 below 5). Driver exit 1 `FAILED: integration-not-established`, clean shutdown with 397 records, identity unchanged and ports free; no `R` and no forwarded-cell requirement. First missing fact is the cache floor; owner is external public-trial NetDB/cache population and public-peer inbound NTCP2 dial demand; no `B`, no unchanged replay. **Advertises nothing.** |
| 614 | passed | `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records` | `plans/implementation/network-participation/614-publish-truthful-ssu2-capabilities-in-dual-transport-records.md` | `plans/closure/network-participation/614-status.md` | Capability, passed. Plan 618 closed passed and satisfies the corrective prerequisite formerly blocked on Plan 613 (whose historical closure remains blocked and untouched); Plan 526's closure remains the live-only `C` authority. Runtime-authored `B` requires the enabled live peer test plus a usable bound family socket, `C` requires the live introducer role, and the install gate refuses stale `B`/`C` with typed counters. Direct composition emits `4`/`4B`/`4C`/`4BC` and `6`/`6B`/`6C`/`6BC`; observed material emits optional `B`/`C`/`BC` or none; introducer-only never carries `C`; the operator-bind base never manufactures `B` or `C`. Remote `Ssu2Capabilities::parse` stays stock-permissive; local qualifiers accept stock `B`/`C`/`BC`/`B4`/`B6` and family-optional/any-unique-order shapes with exclusive direct/role/introducer rules; Plan 495 self-tests cover the stock combinations without changing the `0.9.62` floor or selection verdict. Deterministic tests only, no new live window; no `caps=f`, new task, timer, socket, dependency, configuration key, crypto primitive or advertisement. **Advertises nothing.** |
| 615 | passed | `passed-direct-exploratory-database-lookup-and-peer-rotation` | `plans/implementation/network-participation/615-direct-exploratory-database-lookups-and-peer-rotation.md` | `plans/closure/network-participation/615-status.md` | Capability, passed. ADR 0052 reconciles the forward policy with Plan 102's closed amendment and Plan 513's closure without rewriting either. Direct `from=self` (`delivery_flag=false`, no reply tunnel or reply encryption) for `RouterInfo`/`Exploratory` only when no inbound reply path exists and the selected peer has a live established session; reply-tunnel use remains the default; `LeaseSet2`/client stay reply-tunnel-only; i2pd's type-2 downgrade is refused; excluded peers are deduplicated and bounded at 256; direct replies are correlated and validated through the existing engine and grant no reachability. Deterministic/loopback proof only, no public live gate; no new task, timer, socket, dependency, configuration key or advertisement. **Advertises nothing.** |
| 616 | passed | `passed-bounded-on-demand-transit-delivery-and-terminal-telemetry` | `plans/implementation/network-participation/616-bounded-on-demand-transit-delivery-and-terminal-telemetry.md` | `plans/closure/network-participation/616-status.md` | Capability, passed. Holds both no-live-session cases in the existing `TransitAdmissionPolicy` pending ceilings with no new configuration key; adds only the two WP0 seams (bounded read-only validated-target resolver from `Bootstrap`'s store/snapshot and narrow `RouterDeliveryService` seam to the existing private `Ntcp2RouterDeliveryRegistry::request_outbound_dial`); reuses `deliver_inner`'s existing dial request without a second one; flushes on the existing pump tick/session hook; defers build rollback to a terminal non-`Accepted` outcome (forward-amending Plan 253/254) and rolls back immediately on queue/validation/dial refusal; releases on deadline/cancel/shutdown/session close; records no build-registration rollback for `TunnelData`; keeps `TransitBuildEvidence.delivery` terminal-only and corrects the honest snapshot. Deterministic/loopback proof only; preserves Plan 597; no new task, timer, socket, dependency, configuration key or outcome variant. **Advertises nothing.** |
| 617 | blocked | `blocked-page-not-retrieved` | `plans/implementation/network-participation/617-retrieve-a-shipped-indexer-page-after-stock-compatible-integration.md` | `plans/closure/network-participation/617-status.md` | Capability, blocked. Successor to blocked Plan 587; ran on 2026-12-20 after Plan 615's accepted ADR 0052 and passed closure (Plans 613, 614 and 616 independent). One bounded public-trial window on unchanged identity `2ec1012d` and the unchanged committed trial file, with an uncommitted overlay, outside-git seed and two shipped subscriptions; the Plan 589 gate opened at 05:41:56Z (reloaded 397-record cache, both exploratory directions, 3 post-baseline floodfills), and in budget there were 4 exploratory tunnel installs, 31 exploratory lookups (22 post-gate) and 10 new floodfills, but all 366 in-budget trial-destination build attempts were `delivery_rejected` with `delivery_family="unobserved"` and empty `delivery_links`, so the destination never reached `Publishing`/`LookingUp`, no indexer lookup or page fetch opened and `page_retrieved=0`; driver reason `page-not-retrieved` at 05:49:59Z; clean shutdown at 06:00:04Z with 453 records, identity unchanged and ports free. First missing fact is the destination tunnel pair; source owner is `trial_destination.rs` build selection/delivery; no source change, local indexer or clearnet replay; Plan 614 later closed passed after Plan 618's passed closure (truthful SSU2 capability publication). **Advertises nothing.** |
| 618 | passed | `passed-public-integration-gate-and-fresh-peer-test-precedence` | `plans/implementation/network-participation/618-corrective-integration-gate-and-fresh-peer-test-precedence.md` | `plans/closure/network-participation/618-status.md` | Capability, passed. ADR 0053 makes a fresh same-family stock-confirmed peer test supersede only strictly older contradictions. The gate driver reads the last post-load baseline before bootstrap completion and counts authenticated remote NTCP2 link promotions in either direction (`gate_ntcp2_links`), preserving the Plan 589/595 cache/tunnel/lookup/table/budget floors. One bounded public gate-only window on identity `2ec1012d` and the unchanged trial file held all six facts (`gate_cache=565`, `gate_tunnels=6`, `gate_lookups=150`, `gate_ntcp2_links=67`, `gate_table_first=48`, `gate_table_max=57`, `gate_seconds=785`), observed stock `direct_reachability_confirmed` and `confirmed_external_installed`, and installed the classed dual-transport record with `class_letter=N reachable=true`; clean shutdown with 565 records, identity unchanged and ports free. Gate-only tier `ntcp2-integration`; no transit-forward claim. Plan 613 closure unchanged; Plan 614 prerequisite satisfied. **Advertises nothing.** |
| 619 | blocked | `blocked-page-not-retrieved` | `plans/implementation/network-participation/619-corrective-trial-destination-build-peer-delivery.md` | `plans/closure/network-participation/619-status.md` | Capability, blocked. Corrective to blocked Plan 617; chose the trial destination build peer from authenticated live sessions/validated records (NTCP2 first) with bounded dial/wait/rotation and fresh wire IDs, decoupled from the distinct store/fetch floodfill pair. One bounded public-trial window on unchanged identity `2ec1012d` and the unchanged committed trial file: the destination built its tunnel pair and emitted its signed LeaseSet2 store through NTCP2 first hop, the Plan 589 gate opened at 17:41:50Z (552-record reload baseline, 3 new floodfills), both indexer page fetches opened and both destination lookups were sent, and 8 `leaseset2` DatabaseStore responses were recovered from the public network; but none was accepted as a validated streamable LeaseSet2, so 0 classic matches, 0 Streaming probe lookups completed, 0 SYN sent and `page_retrieved=0`; driver reason `page-not-retrieved` at 17:49:52Z, clean shutdown at 17:59:57Z with 490 records, identity unchanged and ports free. First missing fact is a validated streamable LeaseSet2; source-identified owner is `ValidatedLeaseSet2::from_lease_set2`/`verify_signature` (Ed25519-only; both shipped seeds carry legacy DSA-SHA1 or ECDSA-P256 signing with ElGamal crypto) with validation errors mapped to silent `Continue` and the exact failing stage not logged; no legacy crypto added, no local indexer or replay. **Advertises nothing.** |
| 620 | passed | `passed-observable-leaseset2-validation-rejection-and-key-types` | `plans/implementation/network-participation/620-observe-leaseset2-validation-rejection-and-key-types.md` | `plans/closure/network-participation/620-status.md` | Infrastructure (observability), passed. Corrective successor to blocked Plan 619; adds a privacy-safe LeaseSet2 validation-rejection summary (stage, numeric algorithm, signing type, encryption-key count and type mask), an additive observed ingest outcome, bounded daemon counters and one sanitized log line without changing validation acceptance or adding crypto. One bounded public-trial window on unchanged identity `2ec1012d` and the unchanged committed trial file opened the Plan 589 gate at 09:37:31Z and recorded five in-budget `indexer leaseset2 validation rejected` lines (four DSA-SHA1 `signing_type=0`, one ECDSA-P256 `signing_type=1`), all `stage="unsupported-signing-algorithm"` with `encryption_key_count=2`, `encryption_key_type_mask=80` (X25519 + ML-KEM-768), `has_other_encryption_key_types=false`, `has_x25519=true`, `has_mlkem768=true`; `page_retrieved=0`, driver reason `typed-rejection-observed` at 09:40:36Z, clean shutdown at 09:50:44Z with 471 records, identity unchanged and ports free. Both LS2s satisfy the X25519 policy; the named successor is verification-only legacy signature verification with reviewed crypto dependencies. **Advertises nothing.** |
| 621 | passed | `passed-verify-legacy-leaseset2-signatures` | `plans/implementation/network-participation/621-verify-legacy-leaseset2-signatures.md` | `plans/closure/network-participation/621-status.md` | Capability (verification-only), passed. DSA-SHA1 (type 0) and ECDSA-SHA256-P256 (type 1) verification with reviewed `dsa` 0.7, `p256` 0.14 and `sha1` 0.11 dependencies (ADR 0054); fixed I2P DSA parameters, big-endian keys/signatures, typed failures; Ed25519 default and validation order unchanged; types 2-6 stay `UnsupportedAlgorithm`; RFC 6979 P-256 vector and independently generated DSA-SHA1 vector; `cargo deny` green. Window 626: 0 typed rejections, both indexer lookups sent, both page SYNs over NTCP2, `notbob` page retrieved (HTTP 200, 261936 bytes, 486 entries); `i2p-projekt` SYN timeout open observation; clean shutdown 711 records, identity unchanged, ports free. **Advertises nothing.** |
| 622 | passed | `passed-public-ntcp2-first-hop-indexer-page` | `plans/implementation/network-participation/622-corrective-trial-destination-first-hop-and-hybrid-ecies-delivery.md` | `plans/closure/network-participation/622-status.md` | Capability, passed. Corrective to blocked Plan 619: trial build peers are live NTCP2 peers only, dial candidates pass `admit_ntcp2_dial_target`, builds wait for an NTCP2 link and use `submit_ntcp2_only`, trial delivery uses `deliver_ntcp2_only_with_ticket` and refuses non-NTCP2; hybrid bound New Session carries the application clove; pending handshakes expire at 15 s with tag rollback; sanitized page stages. Window 626: gate open 06:34:11Z, 52/52 in-budget trial sends over NTCP2, both page SYNs over NTCP2, `notbob` page retrieved at 06:37:20Z (tier `ntcp2-indexer`, HTTP 200, 261936 bytes, 486 entries), sanitized evidence accepted; `i2p-projekt` SYN timeout open observation; clean shutdown 711 records, identity unchanged, ports free. **Advertises nothing.** |
| 623 | passed | `passed-pinned-source-ntcp2-address-and-lease-gateway-audit` | `plans/implementation/network-participation/623-audit-i2p-projekt-ntcp2-address-and-lease-gateways.md` | `plans/closure/network-participation/623-status.md` | Infrastructure (read-only audit), passed. Plan 622's named successor; token names the audit deliverable only, not a timeout diagnosis. Exact-pinned Java I2P 2.13.0 and i2pd 2.61.0 sources checked clean; lease-expiry, selection, and NTCP2 address gates audited. Of three window 626 lease gateways, `4b75275b` and `c464facd` have stored RouterInfos carrying the fields the Java/i2pd/local gates require (NTCP2, `v=2`, 32-byte X25519 `s`, 16-byte `i`, literal public IPv4 host and nonzero port); `ea1bba75` has no stored RouterInfo and is unauditable. No LeaseSet2 persisted (`netdb/leasesets` absent), so exact lease end dates cannot be reconstructed; all three leases selected and attempted (nine in-budget `i2p-projekt` SYNs, 0 refused, 0 `NoUsableLease`). `transport="ntcp2"` is outer `TunnelData` delivery to first hop `0c0068bf`, not a direct session to a lease gateway; 591 exploratory-handler refusals are not trial-handler loss. No local address/selection defect proven; remote OBEP/gateway boundary remains open and needs a new measurement, not a repeated window 626. No production change, new window, or advertisement. **Advertises nothing.** |
| 624 | passed | `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle` | `plans/implementation/network-participation/624-type-the-obep-gateway-boundary-and-the-syn-timeout-causes.md` | `plans/closure/network-participation/624-status.md` | Infrastructure (observability) plus one bounded public measurement, passed. Plan 623's named next owner: bounded typed counters and a pure oracle at the OBEP/gateway boundary this router can own — a bounded trial gateway-boundary probe (RouterInfo present, usable public NTCP2 address, one bounded dial, canonical `TunnelGateway` envelope from the composed `garlic_i2np_bytes`, typed `RouterDeliveryOutcome`, bounded SYN-ACK reply wait), mapping the snapshot to (a), (b), (c), `remote-obep-leg` or `unresolved`, plus a bounded explicit-request dial resolution outside the 256-record snapshot. Window 627: gate open 16:37:09Z on unchanged identity `2ec1012d` and the unchanged committed trial file, 8 probe attempts across 8 gateway prefixes — 6 `gateway_router_info_missing`, 2 (`f0beb2e9`, `f82a0981`) with a live NTCP2 link, accepted `TunnelGateway` delivery and elapsed 60 s reply deadline, 0 terminations, 0 delivery refusals, 0 `unresolved`; aggregate oracle (c) `no_inbound_syn_ack`; 25 admitted trial sends over `ntcp2` and 1 refused (`NoActiveSession`); `page_retrieved=0`; clean shutdown 16:55:18Z with `integration_store_count=303`, identity unchanged and ports free; sanitized evidence accepted by `scripts/check-public-join-gateway-boundary-evidence.sh`. The positive `remote_obep_leg` row was not observed. **Advertises nothing.** |
| 625 | passed | `passed-typed-return-path-boundary-and-own-inbound-tunnel-echo` | `plans/implementation/network-participation/625-type-the-return-path-boundary-and-the-own-inbound-tunnel-echo.md` | `plans/closure/network-participation/625-status.md` | Infrastructure (observability) plus one bounded public measurement, passed. Plan 624's first named next owner: typed return-path boundary at i2pr's own inbound endpoint (inbound dispatch outcome/error classes, 19 garlic rejection classes, streaming packets, per-destination SYN-ACK stages), exact per-probe reply attribution (destination prefix and lease expiration at acceptance; new same-destination post-acceptance SYN-ACK within the 180 s trial page deadline required; pre-delivery cumulative check corrected), and a bounded once-per-window own-inbound-tunnel echo control over the published own lease and canonical `TunnelGateway` envelope; pure oracle with no forced cause. Window 628 on unchanged identity `2ec1012d` and unchanged committed trial file: gate open 08:08:25Z, 689 inbound messages considered (116 accepted `TunnelData` outcomes, 117 garlic messages recovered, 390 unknown-tunnel errors), 91 authenticated streaming packets and 1 accepted SYN-ACK on `notbob` (`6e27989e`), none on `i2p-projekt` (`a0ce38ce`, deadline); one echo attempt with an established NTCP2 link and accepted delivery but no echo received before its 180 s reply deadline (`echo_reply_deadline_elapsed=1`); all 8 gateway probes `gateway_router_info_missing`, oracle `no_ntcp2_link_router_info_missing`, `oracle_positive=0`; 44 admitted `ntcp2` trial sends, `page_retrieved=0`; clean shutdown 08:28:34Z with `integration_store_count=438`, identity unchanged and ports free; sanitized evidence `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` accepted by `scripts/check-public-join-return-path-boundary-evidence.sh`. Inconclusive for the own-OBEP return-path separation; next owners: own-inbound gateway/echo path, RouterInfo acquisition/validation for sampled gateway prefixes, and the (b) peer-termination seam. **Advertises nothing.** |
| 626 | passed | `passed-fix-inbound-ecies-ratchet-key-trim-panic` | `plans/implementation/network-participation/626-fix-inbound-ecies-ratchet-key-trim-panic.md` | `plans/closure/network-participation/626-status.md` | Correctness fix (crypto/session layer) plus one bounded public observation, passed. Plan 625 §8's required new plan-of-record. Typed `EciesError::TagSetIndexTrimmed` below the retained symmetric-key base, caller-owned key retention in `open_existing_session`, manager-owned bounded out-of-order tag window with an 800-index trim-behind watermark matching pinned i2pd 2.61.0; deterministic before/after tests (pre-fix panic at `ecies.rs:909:24`, post-fix out-of-order decrypt, replay rejection and 900-message skipped-tag expiry). Window 629 on unchanged identity `2ec1012d` and unchanged committed trial file: gate open 06:19:54Z, 0 panic lines, 150 authenticated and accepted inbound streaming packets, `notbob` page retrieved at 06:23:21Z (`http_status=200`, `body_bytes=261936`, `entries=486`, first hop `ntcp2`), 60/60 admitted trial sends over `ntcp2`, own-inbound echo returned (`echo_inbound_received=1`), `i2p-projekt` fetch deadline with `syn_ack_seen=false` and 0 inbound arrivals, 8 gateway probes (6 `gateway_router_info_missing`, `5a1e4c1b` link plus accepted delivery plus reply deadline, `29e18529` dial deadline), oracle `no-inbound-with-own-return-path-proven` with `oracle_positive=false`; clean shutdown 06:37:29Z with `integration_store_count=222`, identity unchanged and ports free. Not full router capability; next owners: `i2p-projekt` SYN-timeout measurement, RouterInfo acquisition/validation, accepted-delivery/gateway return-path separation, and (b) termination seam. Plan 625 closure/evidence/checker unchanged. **Advertises nothing.** |
| 627 | passed | `passed-observe-lease-gateways-and-trial-reply-attribution` | `plans/implementation/network-participation/627-observe-lease-gateways-and-trial-reply-attribution.md` | `plans/closure/network-participation/627-status.md` | Infrastructure (observability) plus one bounded public measurement, passed. Plan 626's required new plan-of-record for window 630: per-LeaseSet2 lease-gateway observation at ingest (destination prefix, per-lease gateway prefix, local bootstrap validated RouterInfo presence, expiry and remaining seconds, aggregate counts), destination-prefix attribution on admitted trial sends and gateway-probe samples, and the reply-wait corrective that counts a dispatched SYN-ACK report as a new same-destination post-acceptance SYN-ACK without double-counting the page-task stage path. Window 630 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded three LeaseSet2 gateway summaries and nine per-lease rows (own lease gateway `de8e5689` locally present; all eight remote lease gateways `router_info_present=false`), 57/57 destination-attributed trial sends over `ntcp2`, eight destination-attributed probe samples, all eight gateway probes `gateway_router_info_missing`, the `notbob` page retrieved (`http_status=200`, `body_bytes=173744`, `entries=322`), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, `echo_reply_deadline_elapsed=1`, 61 `ecies_authentication` rejections, and oracle `no_ntcp2_link_router_info_missing` with `oracle_positive=false`; clean shutdown with `integration_store_count=317`, identity unchanged and ports free. Test-only floor alignment: the dependency-posture name allowlist and Cargo manifest/lock digest guards (with predecessor digest pins) were aligned to the already-locked ADR 0054 dependencies, with no dependency change. RouterInfo acquisition/validation for the eight sampled gateway prefixes, the `i2p-projekt` SYN-timeout measurement, the own-inbound echo observation and the (b) peer-termination seam remain separate owners. No advertisement, dependency, crypto, config or wire change. **Advertises nothing.** |
| 628 | passed | `passed-resolve-lease-gateway-routerinfos` | `plans/implementation/network-participation/628-resolve-lease-gateway-routerinfos-before-gateway-probing.md` | `plans/closure/network-participation/628-status.md` | Capability (bounded on-demand lease-gateway RouterInfo acquisition and probe progression) plus one bounded public measurement, passed. Plan 627's named next owner: wires the existing shared `NetDbDiscoverySpine` into the trial destination runner; at probe start for a missing sampled gateway, requests one bounded targeted resolution through `request_resolution` (one trial target outstanding at a time, refusal retries capped at three total calls in a fixed 12 s wait), holds the begun attempt in a bounded wait instead of immediate `RouterInfoMissing`; record arrival uses the existing admission/dial path, wait expiry keeps `RouterInfoMissing`, shutdown keeps `ProbeUnresolved`, `discovery: None` preserves existing behavior, lease expiry stays at delivery; `GatewayBoundaryCounts`, oracle, shared spine limits and Plan 625 checker/evidence and Plans 626/627 closures unchanged. Window 631 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded 6/6 sampled gateways requested and resolved (0 refused, 0 wait-expired), zero `gateway_router_info_missing` terminals, five NTCP2 links with accepted gateway-boundary delivery, one dial deadline (`a50b9427`), five probe reply waits unproven at their 180 s deadline (`probe_reply_proven=0`, two other-destination and three pre-delivery SYN-ACKs ignored), gateway oracle `no_inbound_syn_ack`, the `notbob` page retrieved (`http_status=200`, `body_bytes=24223`, `entries=45`), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, the own-inbound echo returned (`echo_inbound_received=1`), and return-path oracle `no-inbound-with-own-return-path-proven` with `oracle_positive=false`; clean shutdown with `integration_store_count=344`, identity unchanged and ports free. Next owners: gateway-boundary accepted-delivery return-path separation, the `i2p-projekt` SYN-timeout measurement, the own-inbound echo observation and the (b) peer-termination seam. No advertisement, dependency, crypto, config or wire change. **Advertises nothing.** |
| 629 | passed | `passed-probe-gateway-boundary-from-syn-samples` | `plans/implementation/network-participation/629-probe-gateway-boundary-from-syn-samples.md` | `plans/closure/network-participation/629-status.md` | Capability (typed gateway-probe sample selection and evidence) plus one bounded public measurement, passed. Forward corrective for window 631's payload-kind confound: the probe sampled the first admitted trial send per gateway, but the reply wait proves only on a new same-destination post-acceptance SYN-ACK. Window 631's verified first send kinds per sampled gateway were `7e193d67` Syn, `25be7167` Syn, `a50b9427` Syn, `b95aca60` Data, `785bd762` Ack and `108e0092` Ack; 3 of 5 accepted deliveries carried Data/Ack. Captured only `OutboundPacketKind::Syn` samples (non-SYN sends return before slot, bound and duplicate bookkeeping), added `send_kind` to `GatewayProbeSample` and logged `send_kind=Syn`; kept `GatewayBoundaryCounts` (27 fields), the oracle, terminal-total invariant, bounds, first-per-gateway dedup, RouterInfo wait, reply waits and echo unchanged. Deterministic tests include a pre-fix failing test for non-SYN capture. Window 632 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded five `send_kind=Syn` samples (29 Ack and 1 Data produced none), three requested/resolved lookups (0 refused, 0 wait-expired), five links with accepted delivery, five unproven 180 s reply waits (four other-destination and one pre-delivery SYN-ACKs ignored), gateway oracle `no_inbound_syn_ack`, return-path oracle `inbound-rejected-ecies_authentication` with `oracle_positive=false` and 90 `ecies_authentication` rejections, the `notbob` page retrieved (HTTP 200, 180055 bytes, 334 entries), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, echo reply-deadline elapsed, and clean shutdown with `integration_store_count=551`, identity unchanged and ports free. Five remote lease-gateway prefixes were unsampled (three carried only Data/Ack). Next owners: probe reply attribution after SYN-only sampling, `i2p-projekt` SYN timeout, inbound `ecies_authentication` rejections, own-inbound echo observation and (b) termination seam. No advertisement, dependency, crypto, config or wire change; Plans 625-628 closures/evidence/checkers unchanged. **Advertises nothing.** |
| 630 | passed | `passed-exact-probe-reply-attribution-and-fresh-syn-probe` | `plans/implementation/network-participation/630-exact-probe-reply-attribution-and-fresh-syn-probe.md` | `plans/closure/network-participation/630-status.md` | Capability (exact event-time probe reply attribution, fresh current SYN probe composition and local delivery-writer outcomes) plus one bounded public measurement, passed. Forward corrective for two window 632 confounds: the cumulative reply-wait baseline counted one notbob SYN-ACK once per concurrent wait (`probe_reply_other_destination_synack_ignored=4`, corrected forward-only in the closure to one event) and again pre-delivery, while all five probes replayed sampled `garlic_i2np_bytes` whose ECIES tag or new-session ephemeral could be consumed. Replaced cumulative baselines with an event-time bounded wait registry (at most one wait per event, matched/other_stream/unidentified partition summing to seen, stage/report pairing once, pre-delivery drained once, other-destination and arrivals/rejections counted once, active-wait cap refusal, oracle positive requires matched); added `StreamingManager::build_probe_syn_request` and a bounded SYN-ACK originator-id ring, routing pin accessors, delivery-time `compose_router_probe_syn` (current session form, headroom refusal, pin restore, selected-lease verification, typed refusal terminal without replay fallback) and exclusive delivery-writer accepted/refused/unobserved counters; kept `GatewayBoundaryCounts` (27 fields), gateway oracle, terminal invariant and bounds unchanged. Deterministic tests include four pre-fix failing attribution tests (28 passed/4 failed then 36/36). Window 633 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded seven SYN samples, four fresh compositions (three new-session, one existing-session), two `NoSessionHeadroom` refusals, one RouterInfo wait expiry, four accepted deliveries and writer-accepted unproven 180 s waits (partition 0/0/0, two other-destination and two pre-delivery ignored), nine same-destination inbound arrivals all rejected `ecies_authentication`, gateway oracle `no_inbound_syn_ack`, return-path oracle `inbound-rejected-ecies_authentication` with `oracle_positive=false` and 10 total garlic `ecies_authentication` rejections, the `notbob` page retrieved over `ntcp2` (HTTP 200, 74084 bytes, 137 entries), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, echo reply-deadline elapsed, and clean shutdown with `integration_store_count=727`, identity unchanged and ports free. Next owners: fresh-probe reachability and reply separation after delivery, `i2p-projekt` SYN timeout, inbound `ecies_authentication` rejections, echo observation and (b) termination seam. No advertisement, dependency, crypto, config or wire change; Plans 625–629 closures/evidence/checkers unchanged. **Advertises nothing.** |
| 631 | passed | `passed-inbound-ecies-rejection-form-and-probe-headroom-expiry` | `plans/implementation/network-participation/631-inbound-ecies-rejection-form-and-probe-headroom-expiry.md` | `plans/closure/network-participation/631-status.md` | Capability (inbound ECIES authentication-failure form observability, stale pending-handshake expiry before probe headroom and shutdown garlic-discard accounting) plus one bounded public measurement, passed. Plan 630's named next owner for window 633's inbound `ecies_authentication` rejections and `NoSessionHeadroom` probe refusals: added structure-driven inbound ECIES authentication-failure form counters on `DestinationDispatcher` (`new-session-reply`, `existing-session`, `new-session-candidate`, incremented only on `AuthenticationFailed`) and `garlic_rejection_form` on the daemon dispatch report without changing `InboundDispatchError`, per-form garlic and probe-reply counters, per-wait accumulation and six sanitized snapshot/`counts_by_field` entries with the 19 rejection classes, oracle, bounds and `GatewayBoundaryCounts` (27 fields) unchanged; exposed `expire_pending_handshakes` and called it in `compose_router_probe_syn` before the one-slot headroom check (15 s window unchanged); drained shutdown-queued `probe_garlic` into `garlic_discarded_before_dispatch` once; fixed the outside-git driver's quoted form-label regexes. Deterministic tests include pre-fix failing headroom-expiry (`NoSessionHeadroom` at `T+16`) and shutdown-discard (0 then 2, idempotent) tests; post-fix focused suites 7/1/37/15/50, full daemon library 1245 passed/0 failed/3 ignored, workspace 324/324 test-result lines ok. Window 634 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded four SYN samples, four requested/resolved RouterInfo lookups on attempt 1 (0 refused, 0 wait-expired), three fresh `form="new-session"` compositions and 0 composition refusals/0 `NoSessionHeadroom`, three accepted deliveries with writer-accepted unproven 180 s reply waits (partition 0/0/0, two other-destination SYN-ACKs ignored, zero same-destination arrivals during the waits), 96 garlic dispatch reports (88 authenticated, 8 rejected) plus 14 queue-full plus 8 shutdown-discarded closing exactly at 118 recovered, all 8 `ecies_authentication` rejections classified `new-session-candidate` (other 18 classes 0, 0 during probe waits), gateway oracle `no_inbound_syn_ack`, return-path oracle `own-gateway-control-unproven-with-trial-return` with `oracle_positive=false`, the `notbob` page retrieved over `ntcp2` (HTTP 200, 156499 bytes, 290 entries), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, echo reply-deadline elapsed, and clean shutdown with `integration_store_count=761`, identity unchanged and ports free. Next owners: inbound `new-session-candidate` `ecies_authentication` rejections, fresh-probe reachability and reply separation after delivery, `i2p-projekt` SYN timeout, echo observation and (b) termination seam. No advertisement, dependency, crypto, config or wire change; Plans 625–630 closures/evidence/checkers unchanged. **Advertises nothing.** |
| 632 | passed | `passed-inbound-ecies-rejection-tag-provenance` | `plans/implementation/network-participation/632-inbound-ecies-rejection-tag-provenance.md` | `plans/closure/network-participation/632-status.md` | Diagnostic observability and bounded tag-provenance history plus one bounded public measurement, passed. Plan 631's forward diagnostic step for window 634's first open fact: added a bounded in-memory 512-entry tag-removal history and read-only `InboundTagProvenance` query on `EciesSessionManager` with nine fixed local-state labels, provenance capture before mutation, `InboundAuthenticationFailureProvenanceCounts` on `DestinationDispatcher` incremented only on `AuthenticationFailed`, `garlic_rejection_provenance` on `RouterInboundDispatchReport`, trial dispatch destination prefix plus label, and garlic/probe-reply provenance counters with 18 sanitized snapshot/`counts_by_field` entries; classification, acceptance, tag consumption, 15 s timeout, headroom, retry, resync, crypto, wire, config, 19 rejection classes, form counters, `GatewayBoundaryCounts` (27 fields), oracles, bounds and echo unchanged. Deterministic tests cover every label, history capacity 1/exact/max+1, read-only query, non-auth isolation, candidate discriminator, report propagation and return-path accumulation; focused suites 9/3/38/16/50, full daemon library 1247 passed/0 failed/3 ignored, workspace exit 0. Window 635 on unchanged identity `2ec1012d` and the unchanged committed trial file recorded five SYN-only probe samples, four RouterInfo lookups requested (0 refused, 3 resolved, 1 wait-expired), four fresh `form="new-session"` compositions (0 refusals/0 `NoSessionHeadroom`), four accepted deliveries with writer-accepted unproven 180 s reply waits (0 matched, 1 same-destination other-stream SYN-ACK, 0 unidentified; gateway oracle `no_inbound_syn_ack`), 227 garlic dispatch reports (179 authenticated, 48 rejected) with all 48 `ecies_authentication` rejections `new-session-candidate` on destination `6e27989e` and provenance 1 `pending-reply-accepted` plus 47 `unmatched` (other seven labels 0; garlic and probe-reply provenance totals equal form and class totals), 17 queue-full plus 8 discarded before dispatch plus the one echo-absorbed recovered reply giving 253 recovered (`echo_inbound_received=1`), return-path oracle `inbound-rejected-ecies_authentication` with `oracle_positive=false`, the `notbob` page retrieved over `ntcp2` (HTTP 200, 251660 bytes, 467 entries), `i2p-projekt` deadline with `syn_ack_seen=false` and zero inbound arrivals, clean shutdown with `integration_store_count=431`, identity/trial/overlay unchanged and ports free. Next owners: inbound candidate-form authentication failure origin including the single `pending-reply-accepted` case, fresh-probe reachability and reply separation, `i2p-projekt` SYN timeout, echo observation and (b) termination seam. No advertisement, dependency, crypto, config or wire change; Plans 625–631 closures/evidence/checkers unchanged. **Advertises nothing.** |
| 642 | active | `in-progress-reseed-merged-thresholds` | `plans/implementation/network-participation/642-reseed-merged-thresholds.md` | `plans/diagnostics/2026-12-29-plan642-reseed-merged-thresholds-status.md` (controlled signed HTTPS merged-threshold tests passed, ordinary CI pending; no public qualification) |
| 643 | active | `in-progress-central-pump-fair-ingress` | `plans/implementation/network-participation/643-central-pump-fair-ingress.md` | Pending exact local/CI result | Bound central-pump scheduling turns with two ready transports and due maintenance, preserving existing owner and authority; no public claim. |
| 646 | active | `in-progress-transport-eligible-peer-pool-fallback` | `plans/implementation/network-participation/646-transport-eligible-peer-pool-fallback.md` | `plans/diagnostics/2026-12-29-plan646-transport-eligible-fallback-status.md` (operator-selected successor; controlled tests passed, ordinary CI and inherited dependency-posture gate pending) |
| 647 | active | `in-progress-trial-retained-garlic-queue-progress` | `plans/implementation/network-participation/647-trial-retained-garlic-queue-progress.md` | Pending exact ordinary CI | Local queue retention correction; no public trial measurement or capability promotion. |
| 662 | active | `in-progress-peer-pool-graceful-admission` | `plans/implementation/network-participation/662-peer-pool-graceful-admission.md` | Pending exact ordinary CI | Stop not-yet-started planned dials and suppress new lookup handoff after admission closes; preserve in-flight result and counters. |

### Predecessor and dependency plans owned elsewhere

These are **not** owned by this roadmap; they are the hard dependencies its
phases consume, and their records remain authoritative where they live.

| Plan | Owner | Relationship to this roadmap |
|---|---|---|
| 102–106 (NetDb) | `netdb` | the store, lookup state machine and routing primitives Plans 488 and 489 extend |
| 161, 162 (SSU2) | `ssu2` | the session owner Plan 489's introducer role runs on |
| 268, 269 (M11 transit) | `transit-tunnels` | the passed one-family qualification Plan 491 turns into an opt-in posture |
| 270–285 (M12 floodfill) | `floodfill` | the controlled floodfill service Plan 493 promotes to a role |
| 431, 472, 476, 480, 449 | `core-router-recovery` | the authorized two-host topology Plan 493 needs; Plan 431 remains stopped |
| 433, 435, 436, 437, 438, 439 | `core-router-recovery` | live composition, transport activation, selection and role classes Plan 493/494 consume |
| 454 | `core-router-recovery` | the enforced bandwidth governor Plan 491's share policy and Plan 493's tier derivation use |
| 444 | `core-router-recovery` | the Java candidate-selection and store/lookup controls Plan 493's class matrix needs |
| 161–166 (ELS2 / red25519) | `red25519-encrypted-leaseset` | the encrypted-publication path Plan 489 and 493 serve |
| 487, 478 | `core-router-recovery` | passed 2026-10-20; the client-product and §6 recovery authority this roadmap does not reopen |

## 8. Cross-cutting requirements

- Storage, protocol, security, concurrency, observability and docs constraints
  per `GUARDRAILS.md`; the evidence model per `specs/CONFORMANCE.md`.
- Service/transport/API crates stay runtime-neutral; `i2pr-runtime` owns
  Tokio, sockets and timers; protocol crates gain no `tokio::*`, no
  `std::net`, no `std::fs`.
- Every queue, table and cache introduced by a phase is **bounded** in both
  size and age, with a named release path on every drop path.
- Every secret-bearing type keeps its no-`Debug`/no-`Display` discipline; no
  key material, token, tunnel id or payload enters a receipt or an evidence
  file.
- Listeners stay loopback by default; a non-loopback bind requires explicit
  configuration **and** an authorization design, which is Plan 431's gate, not
  a phase's decision.
- No capability, version, RouterInfo, I2NP, SAM, I2CP or transport
  advertisement beyond the tested subset; `specs/support.toml` is updated
  only by the phase that earns the entry.
- Reference pins are frozen: i2pd `635b013a612ff47278ef02acf8580a28e10e26c5`,
  Java I2P `9134f808337b401e8e53c73734c81fab04280c9d`, i2psam
  `b80ecd487f7b8d1a743a1f40337b2eb0caaae6ac`, i2plib
  `6edf51cd5d21cc745aa7e23cb98c582144884fa8`.

## 9. Verification strategy

Every phase carries its own evidence lane, and the lanes are the same shape
the closed lines use: a **private controlled mesh** first, then an
**exact-pinned single-family** lane, then the **two-family matrix** last.

- **Offline controls** (every phase): unit and property tests for the
  bounded structures — capacity 1, exact load, max+1, and lease/release on
  every drop path; deterministic golden vectors; malformed, truncated,
  oversized and semantically invalid input tests; fail-closed assertions with
  inverted probes.
- **Private mesh lane** (488–492): a controlled multi-router loopback mesh
  where `i2pr` is a full participant alongside a stock peer, asserting
  *source-originated* receipts (not aggregate counters) for: table growth
  under exploration, a lookup answered by a peer, a Relay Request answered as the introducer, an eligibility decision taken from a peer's published version, and
  a relayed tunnel's traffic.
- **Exact-pinned single-family lane** (488–491): the pinned i2pd 2.61.0 as
  the peer, with a deterministic selection (no randomized peer choice), and
  only sanitized counts and hashes in evidence.
- **Two-family matrix** (493–494): Java I2P 2.13.0 *and* i2pd 2.61.0, as
  `specs/CONFORMANCE.md` item 7 requires for a router-to-router claim.
  Missing environment must **fail**, never silently pass.
- **Routine floor** on the closing tree of every phase, exactly as
  `AGENTS.md` specifies, with the step table recorded in the closure record.
- No `|| true`, no `continue-on-error`, no filename filtering, no fake peer
  environment, no broad exclusions, no early-return-success, and no
  production wire change made to go green.

## 10. Risks and decision points

- **The topology gate may never open.** Plan 493 depends on an authorized,
  independently addressed two-host topology that Plan 431 stopped awaiting.
  If it does not open, 493 and 494 stay blocked and the honest position is
  "a participating router in a controlled mesh", not "a router on the public
  network". The roadmap must not degrade that claim to keep the sequence
  moving.
- **Two-family evidence is the true gate, not the code.** A complete
  implementation with one family is still a conformance claim the repository
  forbids; expect the last phases to be slower than the first.
- **A participating router is a more exposed position.** Role work increases
  what an observer can see (a floodfill is queried by everyone; a transit
  participant's peers are visible). The anonymity roadmap's ADR 0030
  constraints continue to bind, and no phase may weaken them for the sake of
  a capability claim.
- **A peer that refuses our RouterInfo is a finding, not a version edit.**
  The `router.version` constant stays pinned to the implemented surface.
- **Bucket-set and exploration tuning is a load-bearing risk**: a table that
  grows unbounded, an exploration job that never stops, or an eligibility
  rule that is too strict (excluding legitimate peers) all produce a router
  that looks alive and is not reachable. Each is a named invariant in the
  phase that owns it.
- **Emissary's designs are a reference, not a source.** Its sequencing is
  evidence about *order*; its code is out of bounds on this branch.

## 11. Completion definition

This roadmap is closed when all of the following hold:

- the router keeps a bounded, tiered peer store with honest failure
  detection, and draws diverse candidate sets from it;
- the router maintains a bounded, date-keyed, floodfill-indexed routing table
  and an exploration job, and a peer can find `i2pr` through the DHT and
  `i2pr` can find a peer;
- the router answers a peer’s SSU2 Relay Request as the introducer, so that a
  firewalled peer is reachable through it, and publishes the validated
  introducer set in its RouterInfo address;
- the router honors the minimum-peer floors its published `router.version`
  attaches, with per-peer version evidence;
- the router relays tunnels for other routers under an operator-opted,
  bounded, revocable participation policy, with a measured share;
- two independent router families interoperate with `i2pr` in its
  participant roles, as `specs/CONFORMANCE.md` item 7 requires;
- the floodfill role serves the NetDb correctly under churn, and `caps=f` is
  advertised only after that evidence exists, and is withdrawn on health loss;
- `specs/support.toml` and `specs/CONFORMANCE.md` state the achieved
  position truthfully, and no advertisement exceeds the tested subset.

A roadmap that reaches a *controlled-mesh* participant — with 488–492 passed
and 493 blocked on the topology gate — is a legitimate intermediate closure
under the same rules the rest of the repository uses, provided it is called
exactly that.

A passed Plan 574 is the intermediate fact that the router joined under
ADR 0046. It does not close this roadmap, does not measure R2-public, and
does not advertise. Plan 576 passed (`passed-a-public-peer-accepts-the-session-and-answers`):
one public peer accepted the session and answered the participant lookup.
It does not close this roadmap, and it does not close Plan 574.

## 12. Milestone status summary

Full row history is §7. Current authority: Plan 488 is closed
(`passed-peer-profile-store`), Plan 489 is closed
(`passed-floodfill-indexed-routing-table`), Plan 490 is closed
(`passed-ssu2-introducer-relay-role`), Plan 491 is closed
(`passed-api-version-floors-and-peer-eligibility`), Plan 492 is closed
(`passed-transit-participation-posture`), and **Plan 502 is closed**
(`passed-transit-owner-in-the-product-composition` — the transit data-plane
owner is installed in the product composition behind the operator's
default-off `[transit] participation` opt-in, which discharges Plan 492's
F2; the build's *delivery* to a peer and the stock-peer evidence remain
unproven, so nothing is advertised); **Plan 503 is closed**
(`passed-live-dsm-version-gate-and-peer-eligibility-receipt` — it
discharges **Plan 491 F1** and closes the live half of Plan 491's *second*
API-version obligation: the two live `DatabaseStore` sends used to publish to
floodfills that publish no version, an uncomparable version, or a version
below the floor, because the coordinator that enforces the DSM floor is never
composed; Plan 503 puts the floor on both live paths and makes the
peer-eligibility receipt a live product); **Plan 504 is closed** (`passed-live-tunnel-liveness-in-the-product-composition` — Plan 185's tunnel-liveness scheduler is now **constructed by the production daemon**, driven on the existing tick and wired to the existing inbound seam, so a failed exploratory tunnel pair is detected and rebuilt instead of lingering until the lease expires; the correlation is **authenticated** on the acknowledged-message id, and the **proven-pair gate** means a pair that has never answered is never torn down). Plan 185's closure record claimed the daemon pump already called the liveness seam; that was false of the tree it described and Plan 185's record is **not** rewritten — the correction lives in Plan 504's closure record and in the registry's row. The daemon still installs **no exploratory tunnels**, so the scheduler tracks zero pairs today: installed and inert, not broken. Plan 487 F3 is **advanced, not closed** — the destination-inbound half needs tunnel rekeying, which the tree does not implement at all. **Plan 505 is closed** (`passed-exploratory-build-driver-in-the-product-composition` — the router now names a peer through Plan 491's version-gated selection, builds and installs a one-hop exploratory tunnel toward it through the **existing** build path, and records the outcome in the peer-profile store, which is **fed** for the first time in a live router and so gives Plan 504's liveness scheduler a population to watch). The outcome map is total over all fourteen coordinator variants and separates a **peer fault** from a **local condition**: the router's own faults are counted and produce **no** peer-profile write. The posture is **off by default** — the SSU2 dial target is loopback-only and the private-LAN variant accepts only RFC1918 IPv4, so a public deployment's peer population is not dialable at all. Plan 497 limitation 5 is **partially** discharged: the store is fed, written and read, but the routing table's only reader remains Plan 433's blocked coordinator. Plan 487 F3 stays open — its destination-inbound half needs tunnel rekeying, which the tree does not implement at all. **Plan 508 is closed** (`passed-transit-creator-correlation-retention` — Plan 502's Finding M1: the transit owner's creator-correlation facts were insert-only sets that grew with every build the router performed, for ever. The protocol decision Plan 502 deferred is **made on the record**: the window is the coordinator's own bound, `BUILD_DEADLINE_MS + BUILD_TUNNEL_ID_RETENTION_MS`, so the router's own traffic is never claimed as transit work while a reply could still arrive, and the facts are bounded over the router's lifetime with **no new configuration key** and **no second timer**). **Plan 509 is closed** (`passed-lookup-target-api-version-decision` — it discharges **Plan 503's recorded lookup-target finding**. The decision is that the lookup target is **not** version-gated: no floor is derivable, because the specification's API-version table attaches exactly two duties to the `0.9.62` row and a `DatabaseLookup` is neither; the two existing floors encode duties *on the peer* that do not transfer to a lookup; the router **validates the answer itself**, so the responder's version buys no safety; the rotation absorbs an unhelpful candidate at the cost of one round trip; and the two reference implementations **disagree** about a version rule for floodfills and neither gates a lookup. The decision is proved over the tree's own surfaces and enforced by a static guard that checks its own premise, and it changes **no production behaviour**) **Plan 507 is closed** (`passed-netdb-retention-policy` — the router's peer records no longer outlive the router's **own** acceptance window, and the NetDB turns over instead of freezing: `RouterInfoStore::prune`, the tree's own *explicit prune over silent eviction* operation, had **zero production callers** -- only its own unit test -- while `insert` refuses at the quota and never evicts, so a full store refused every new peer **permanently**. The prune **rides** Plan 506's reconcile on the existing cadence, uses the tree's own acceptance window through a `const fn`, adds **no configuration key**, and changes `i2pr-netdb` **not at all**; every prune is counted by reason and a prune that cannot run is counted too). **Plan 493 (the two-family public
participation qualification) remains registered blocked** on the authorized
two-host topology, and Plan 494 is blocked on 493. The prior axis — Plans 477–480 and
485–487 — is closed and is not reopened here.

The 2026-12-12 audit of `197f59e4` registered two correctives on this line.
Plan 593 passed: it makes the closed 588–591 records and the 589 evidence agree
with the tree and the commands that produced them, with the tracked two-process
driver, the §4.2 shutdown comparator, and `new_floodfills` equal to the distinct
stored prefixes; the shutdown count already existed as `integration_store_count`,
so no production field was added. Plan 594 passed, and it took the line's tree
to a green workspace clippy floor and closed the `O` hole in the published
`caps` authority, with one production behavior change that narrowed rather
than widened. Plan 587 is blocked at not-integrating after its 2026-12-14 early integration stop (one outbound exploratory tunnel, zero lookups sent, gate never opened) and Plan 592 is blocked at exploration-slow, Plan 588
remains blocked at `no-unsolicited-build`, and neither corrective changes a
token outside its own row. The 2026-12-14 follow-up registration adds two
correctives to Plan 592: Plan 596 installs the classed dual-transport NTCP2
record with a named failing check and branch, and Plan 597 ends new transit
build admission at graceful shutdown and labels the ingress tier; both passed.
Plan 595 ran its one store-independent window and closed blocked at
`integration-not-established` (loaded cache 77 below 500, first routing-table
tick 25 below 40, inbound promotions 0 below 5); Plan 602 ran the next bounded
gate, fixed the classed-publication start race, held cache 692, 8 tunnels, 423
lookups, and table 54→76 but closed blocked at `integration-not-established`
with 1 inbound promotion below 5 and 795 records at shutdown; Plan 603 held
five of six facts on the now-802-record fresh store (6 tunnels, 387 lookups,
table 55→75) but closed blocked at `integration-not-established` with 0
inbound promotions below 5 and 908 records at shutdown. Plan 604 ran its
fresh gate on 2026-12-17 and held all six facts (fresh baseline 529, 6
exploratory tunnels, 524 lookups, routing table 47→74, 5 inbound NTCP2
promotions), with classed install `class_letter=N reachable=false`, but the
peer test never confirmed: Bob's Msg 4 named a Charlie absent from the
validated store and there was no bounded lookup path, giving 0 outcomes, 18
`no_charlie_record` refusals, 0 `R` installs and 0 forwarded cells; it closed
blocked at `peer-test-not-confirmed`. Plan 611 ran its 2026-12-17 gate on
the fresh 662-record store and held five of six facts (6 exploratory tunnels,
294 lookups, routing table 47→66) with classed install `class_letter=N
reachable=false`, but inbound promotions were 0 below 5 and its three deferred
resolutions produced 0 outcomes, so it closed blocked at
`integration-not-established` with 774 records at shutdown; Plan 612 ran its
2026-12-18 gate on the fresh 774-record store and held five of six facts
(6 exploratory tunnels, 479 lookups, routing table 51→79) with classed
install `class_letter=N reachable=false`, and its send fix is observable
(3 accepted Msg 6 sends, 0 `charlie_send` refusals, 0 send failures), but
inbound NTCP2 promotions were 0 below 5 and still 0 outcomes and no `R`
followed, so it closed blocked at `integration-not-established` with 887
records at shutdown. Plan 613 ran on 2026-12-19 and closed blocked at
`blocked-integration-not-established`: the stock-compatible three-party
peer test landed and the exchange produced `DirectReachabilityConfirmed`
and `confirmed_external_installed`, but the six-fact gate held only three
facts (identity, 6 exploratory tunnels, 369 lookups) and failed the cache
floor (0/77), the first routing-table tick (17) and inbound NTCP2
promotions (0), so no `R` was earned. Plan 614 closed passed at
`passed-publish-truthful-ssu2-capabilities-in-dual-transport-records` after
Plan 618's passed closure (ADR 0053; truthful SSU2 capability publication
with runtime-authored live `B`, live-only `C` and stock local qualifiers;
no new live window). Plan 615
passed deterministic/loopback direct exploratory DatabaseLookup and peer
rotation (ADR 0052); Plan 616 passed deterministic/loopback bounded
on-demand transit delivery and terminal telemetry; Plan 617 ran after
Plan 615's closure and closed blocked at `blocked-page-not-retrieved`
(the Plan 589 gate opened with 31 in-budget exploratory lookups, but no
destination tunnel or indexer fetch opened; Plans 613, 614 and 616 are
independent); Plan 618 closed passed on 2026-12-20 (public gate-only held
all six facts, fresh stock confirmation and classed `N` `reachable=true`,
565 records at shutdown); and Plan 619 closed blocked at
`blocked-page-not-retrieved` (corrected destination build/delivery emitted
its signed store over NTCP2 and both indexer lookups sent, 8 recovered
`leaseset2` stores, 0 accepted streamable LeaseSet2; source-identified
legacy-LeaseSet2/Ed25519-only validation owner, exact failing stage
unlogged; Plans 613/614/616 independent of 617/619). Plan 620 closed
passed at `passed-observable-leaseset2-validation-rejection-and-key-types`
(one bounded public window opened the gate at 09:37:31Z and recorded five
in-budget typed rejections — four DSA-SHA1 and one ECDSA-P256, all
`stage="unsupported-signing-algorithm"` with two encryption keys and mask
80 (X25519 + ML-KEM-768); 0 pages, clean shutdown at 09:50:44Z with 471
records; the X25519 policy is satisfiable and the named successor is
verification-only legacy signature verification).
ADR 0050's `R` gate, the six-fact gate and the 30-minute budget are
unchanged, and the live gate still waits on external peers. Plans 598–601 are
registered parity work: public NAT
hole-punching, IPv6 SSU2 independent interoperability, a public NTCP2-only
peer, and classic long and variable tunnel-build records. None changes a status
token or advertises anything.

**The qualification gate is itself a plan-of-record.** Plan 495
(`plans/closure/core-router-recovery/495-status.md`, `passed-peer-eligibility-gate-and-first-failure-owner`;
core-router recovery owner) repairs the external lanes before they run: the
stock peer's admission and selection become **preconditions checked offline
before any process launch**, every outcome names its **failure owner**, and a
family that declines to select us is `peer-selection-refused` — a result about
that family's selection state, not an `i2pr` defect and not a pass. Plan 493
binds to it; the model is
`docs/operations/ssu2-private-lan-qualification.md` and it is bound from
`specs/CONFORMANCE.md`. Plan 513 is **registered** (`registered-live-netdb-discovery-spine`): it discharges Plan 497's **M2** and **limitation 1** -- the shared routing-table consumer has no production reader, and the table is populated in a live daemon while no live lookup consults it. The router runs **only** a `LeaseSet2` lookup today; the exploratory and RouterInfo kinds have no production caller. The plan lands the RouterInfo-kind resolution first, because the exploration's answers are peer *hashes* and a peer the router cannot resolve is only a name, and then the exploratory lookup, with Plan 102's exploratory-tunnel authority honoured.

Plan 664 registers bounded peer-pool tracking and explicit admission-history saturation. The existing transport-qualified selector, per-period budget and transport ownership remain unchanged; native signed local fixture evidence is required.

Plan 665 registers nearest-second NTCP2/SSU2 handshake wire timestamp conformance and controlled out-of-session PeerTest DateTime sampling. Expiry, replay and monotonic clocks remain unchanged; HolePunch and periodic data-phase timestamps are separate follow-ups. Native qualification pending.

Plan 673 registers production out-of-session PeerTest Msg 5–7 carrier DateTime rounding, separate from the signed body, existing codec compatibility and receive-side freshness; native qualification pending.

Plan 675 registers the independent receive-side PeerTest carrier freshness correction using the existing skew helper before production and controlled handoff; test-only baseline failed on both native platforms, corrective qualification pending.
