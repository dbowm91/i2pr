# Plan 595 — an unsolicited transit tunnel after a store-independent integration gate

**Status:** blocked — `blocked-integration-not-established`. Closure: `plans/closure/network-participation/595-status.md`. Successor: Plan 602.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-13.
**Depends on:** Plan 584 passed, so an inbound NTCP2 accept exists and it is not transit. Plan 589 passed, but its growth gate is superseded by this plan's gate and is not reused. Plan 590 passed, and its letter is deliberately not a requirement here. Plan 591 passed and is not a dependency. Plan 592 is blocked, and its closure is authoritative for the gate and for the classless record. Plan 593 and Plan 594 passed. Plan 588 stays blocked and its window is not repeated. Plan 435 stays blocked.
**Posture:** Public I2P. The creator is a router already on the network. We do not build this tunnel, and we do not run the creator.

## 1. Objective

After this router has integrated — measured by evidence this process produced,
not by floodfills its store had already absorbed — a peer we did not dial sends
a tunnel build on an inbound NTCP2 session, this router accepts it, and this
router forwards one TunnelData cell on that tunnel.

## 2. Why ready

Plan 592's closure measured integration in every sense its gate did not count:
198 exploratory lookups, 8 exploratory tunnel installs, 13 inbound NTCP2 links
with the first at 19:17:31Z, at least 157 new RouterInfos, and a routing table
that grew from 59 to 70. It also measured 1 new floodfill. An offline scan of
the persisted cache finds 580 of its 1,201 records advertising floodfill, so the
set the gate counts was already in the store. Plan 593's replay measured 22 new
floodfills on a 1,018-record load; Plan 592 measured 1 on 1,043. The gate
measured the store's novelty, not the router's integration, and Plan 589 section
4.4 turns under three at thirty minutes into a blocked close with no hour.

The admit path is live, not hypothetical: Plan 592 accepted seven builds it did
not create, one on SSU2 and six on NTCP2, every one after the budget had already
closed the run, and none forwarded a cell. The window this plan runs is the first
one whose gate a warm store can satisfy.

The causal delta is the gate and nothing else — the same data directory,
identity, cache reload, exploration posture, participation posture, and admit
path. An identical replay with the old gate would not be a method, which is what
Plan 592's closure refuses; this plan changes the predicate.

Plan 592 section 4.2 is not inherited. Its dual-transport install was refused
with `InvalidIdentity`, a reason six checks in
`install_public_ntcp2_dual_record` collapse into, so the record the publication
tick published stayed classless. The letter's live install is a separate
corrective with its own scope, and this plan claims no letter.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/transit_owner.rs` admits a build when participation is
on and logs `tier="ntcp2-transit"`, `direction="inbound"`,
`transport="ntcp2"`, `build_accepted=1`, and the peer prefix; the forwarded
cell is a separate line with `tunnel_data_forwarded=1`.

The gate's facts are ordinary lines the daemon already writes: `router identity
loaded router_prefix=…`, `netdb baseline captured after cache reload and reseed
post_load_cache_count=…`, `exploratory tunnel installed`, `exploratory
DatabaseLookup sent`, `netdb participation tick routing_table_len=…`, and
`NTCP2 authenticated inbound link promoted direction="inbound"`.

`tests/integration/network-participation/run-transit-window.sh` already reads the
identity, the baseline, the tunnel install and the lookups, and it bounds every
counted accept and forward to the gate-to-shutdown interval. Its gate is the
growth predicate this plan replaces with a selectable policy.

`scripts/check-public-join-transit-ntcp2-evidence.sh` recomputes the letter from
the recorded rates and, since Plan 592's closure, requires an observed classed
install before it accepts a letter.

## 4. Invariants

1. **The gate is store-independent.** It holds only when all six facts are true,
   each read after the `netdb baseline captured` line, inside a 30-minute budget
   from that line:
   1. `router identity loaded` appears before the baseline, and the data
      directory's `router.identity` file has the same modification time at the
      gate as at the start, so the identity was loaded rather than minted.
   2. `netdb baseline captured` records `post_load_cache_count` of at least 500.
   3. `exploratory tunnel installed` appears at least 3 times.
   4. `exploratory DatabaseLookup sent` appears at least 60 times.
   5. `netdb participation tick` records a `routing_table_len` at least 5 above
      the first tick after the baseline, and that first tick is at least 40, so
      the fact is the table growing rather than the reload that filled it.
   6. `NTCP2 authenticated inbound link promoted direction="inbound"` appears
      at least 5 times.
   Plan 592 measured 198 lookups, 8 tunnel installs, 13 inbound promotions, and
   a table that grew from 59 to 70, so every threshold was exceeded by a
   process the old gate still refused. An
   absent gate at the budget is `integration-not-established` and a blocked
   close; the budget is not extended. If no `exploratory DatabaseLookup sent`
   line appears for 10 consecutive minutes after the baseline, the process stops
   as `exploration-idle`.
2. **No letter requirement.** The published caps are not this plan's evidence.
   `bandwidth_letter` is recorded only beside `public_ntcp2_class_install=1`,
   and the install's failure stays with its own corrective. `caps=f` stays
   refused and `router.version` stays `0.9.62`; the record the router publishes
   is whatever the tree publishes.
3. **The build is unsolicited and inbound.** The NTCP2 session's direction is
   inbound, and this router did not create the build. Exploration stays on, so
   the router stays integrated. The checker still rejects a creator-side build
   and an SSU2 build.
4. **One hour after the gate, then stop.** The observation is 60 minutes from
   the moment section 4.1 holds. No inbound NTCP2 accept in that hour is
   `no-unsolicited-build`. Do not extend the hour, and do not accumulate it
   before the gate.
5. **The posture stays bounded.** Share, participating-tunnel cap, and peer cap
   stay the values the config already accepts. `ssu2.advertise` and both
   `publish_bound_address` keys stay false, so neither the NAT bind nor a bound
   address is published. No second router runs.
6. **Admission after the signal does not count.** The driver sends SIGTERM only
   after the hour, and an accept or a forward after the first `during graceful
   shutdown` line is excluded. Whether the transit owner should stop admitting
   at the signal is a separate decision this plan does not take, and Plan 592's
   finding stands.

## 5. Scope

### 5.1 In scope

- The overlay sets exploration, the routing table, bandwidth, and participation
  on; the committed trial file stays unchanged.
- A gate policy in the existing driver, selected by `--integration-gate
  store-independent`, with the growth policy as the default so Plan 592's lane
  stays reproducible.
- A sanitized evidence file that records `integration_gate_kind=store-independent`,
  `gate_facts=6`, and the four counted facts as numbers.
- The checker's kind-aware rules.

### 5.2 Out of scope

- The classed dual-transport install and the bandwidth letter on the published
  record.
- The indexer fetch, which is Plan 587.
- Plan 588's 30-minute window.
- A production change to admission on the shutdown signal.

### 5.3 Explicitly refused

- Counting floodfill growth as integration again.
- Presenting Plan 592's log or its evidence shape as this plan's.
- Counting a build this router created, or a build that arrived on SSU2.
- Leaving the process up past the hour or past the gate budget.
- Turning exploration off to make attribution easier.
- Claiming a bandwidth letter this run did not install.
- Answering a quiet hour by launching i2pd or Java I2P.

## 6. Required production changes

None. The transit owner already admits and forwards; the gate is a driver
predicate over lines the daemon already writes; the checker already recomputes
the letter. The install's diagnostics and the admission decision are separate
correctives with their own scope, and this plan does not change production
behavior.

## 7. Work packages

1. **WP1 — the gate policy.** `run-transit-window.sh` gains
   `--integration-gate floodfill-growth|store-independent`; the default is
   `floodfill-growth`, which keeps Plan 592's predicate unchanged. The
   store-independent branch reads the six facts, applies the 30-minute budget,
   and the 10-minute exploration-idle stop.
2. **WP2 — the checker.** It reads `integration_gate_kind`; a missing field is
   `floodfill-growth`, so Plan 592's file shape stays valid and still requires
   the letter with `public_ntcp2_class_install=1`. A `store-independent` file
   requires the six gate facts, rejects a letter without the observed classed
   install, and rejects a growth-gate file presented as this plan's.
3. **WP3 — one run.** The gate first, then 60 minutes, then SIGTERM. Ports free
   afterwards. The committed trial file never keeps participation on.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An absent gate at its budget is `integration-not-established`. An
idle exploration inside the budget is `exploration-idle`. A full hour after the
gate with no inbound NTCP2 accept is `no-unsolicited-build`. A refusal by our
posture is `participation-refused`. An accept with no forwarded cell is
`no-tunnel-data`. `exploration-slow` belongs to the growth gate and is not a stop
this plan can produce.

**Cancellation.** Shutdown stops the counting. A forward after SIGTERM does not
count, and a build admitted after the signal is not this plan's event.

**Restart.** One process for the hour, on the data directory the previous plan
used. The identity file is not replaced. A second start after a stop is a new run
and needs its own gate.

**Contention.** The transit owner is the only admitter. Exploratory builds this
process creates are never handed to it as unsolicited accepts.

## 9. Compatibility and migration

No tunnel wire change, no config schema change, and no new field on the wire.
The gate is a driver predicate, and its default policy is the old one, so nothing
that ran before this plan changes behavior. The published record is unchanged: a
peer that saw a classless record still sees one.

## 10. Required tests

- The driver's self-test passes a log whose six facts hold, and that log carries
  no floodfill growth at all; fails a log with floodfill growth but no sixth
  fact at the budget as `integration-not-established`; fails a log whose routing
  table never grows above its first tick; stops a log with no exploratory lookup
  for 10 minutes as `exploration-idle`; fails a log whose facts hold only after
  the budget as `integration-not-established`; fails a log whose identity file
  changed under the run; and blocks a store window that accepts a build and
  forwards nothing as `no-tunnel-data`, with the six facts still recorded.
- The checker's self-test passes a store-independent fixture; reads a missing
  `integration_gate_kind` as growth; keeps rejecting a growth fixture with no
  letter and with no observed classed install; rejects a store-independent
  fixture that claims a letter without the classed install; rejects a growth
  fixture presented as this plan's; and rejects a store fixture whose recorded
  count falls under a threshold, whose `gate_seconds` is outside the budget, or
  whose `gate_identity` is minted.

## 11. Verification commands

```text
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
```

The live command is the trial file plus an uncommitted overlay (exploration,
routing table, bandwidth, participation) and `--integration-gate
store-independent`, on the same data directory.

## 12. Documentation

The tooling row names the gate policy and the `integration_gate_kind` field. The
trial README states that this window's gate is store-independent, that a warm
store is the point, and that a quiet hour is a blocked result.

## 13. Acceptance criteria

`direction=inbound`, `transport=ntcp2`, `build_accepted=1`,
`tunnel_data_forwarded=1`, `creator_prefix` an 8-character prefix,
`peer_scope=public`, `integration_gate=1`,
`integration_gate_kind=store-independent`, `gate_facts=6`,
`gate_identity=stable`, the recorded facts `gate_cache`, `gate_tunnels`,
`gate_lookups`, `gate_inbound`, `gate_table_first`, `gate_table_max`, and
`gate_seconds` (0 through 1800), `participation_default=0`,
`local_caps_f=0`, `second_router=0`, `published_lan_host=0`, `shutdown=1`. A
`bandwidth_letter` appears only with `public_ntcp2_class_install=1`.

## 14. Stop conditions

- An input outside the overlay changes, or the identity file is replaced.
- Exploration is turned off, or `caps=f` is set.
- The gate is redefined after the run starts, or widened past the six facts.
- A second router is started to send the build.
- The process is kept up past the hour or past the gate budget.
- A production behavior change is added under this plan.

## 15. Closure evidence required

A sanitized file with the fields in section 13, or a blocked closure that records
the six facts with the times they held or failed and names the stop. Plan 592's
closure is not edited, and neither the letter's install nor the admission
decision is closed here.

## 16. Handoff notes

The gate belongs to the driver, not the router; do not add a second admit path in
the daemon. The transit owner is
`crates/i2pr-daemon/src/transit_owner.rs`. The letter's install is
`install_public_ntcp2_dual_record` in `crates/i2pr-daemon/src/router_i2np.rs` and
is a separate corrective. A gate that holds while no cell is forwarded is
`no-tunnel-data`, not a gate failure.
