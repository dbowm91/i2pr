# Plan 586 — a destination LeaseSet returns over NTCP2

**Status:** registered.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** Plan 585 passed. The destination coordinator is the closed local owner in `crates/i2pr-daemon/src/destination_tunnels.rs`. Plan 577 is not a dependency. SAM stays loopback and disabled by default.
**Posture:** Public I2P. The floodfill that stores and returns the LeaseSet is already operating. This plan creates one in-process destination. It does not create the floodfill.

## 1. Objective

This router publishes one local destination's LeaseSet2 through an exploratory tunnel whose first hop is NTCP2, then retrieves that same LeaseSet2 by a lookup sent through a tunnel to a different floodfill.

## 2. Why ready

LeaseSet2 publication and lookup already exist in the destination coordinator: a bounded publish path, a bounded lookup path, and the authoritative store. They have not been asked to run on the public trial, and they have not been required to leave via NTCP2. Plan 585 supplies the tunnel. This plan does not start until that tunnel has been installed on a public run.

## 3. Current implementation evidence

`destination_tunnels.rs` documents the path: local LeaseSet2 publication reuses the outbound tunnel, and a lookup consults the authoritative store. The public trial config enables no destination. SAM remains off, which is correct: this destination is in-process and is not a public SAM listener.

## 4. Invariants

1. **The store and the fetch use tunnels, and the store's first hop is NTCP2.** A direct DatabaseStore to a floodfill session, skipping the tunnel, does not pass.
2. **The fetch is a different floodfill from the one that accepted the store.** Two prefixes. One floodfill echoing the record it just accepted is not the check.
3. **The destination is ours and in-process.** No public SAM, I2CP, or service-tunnel listener is opened. Those stay loopback and default-off.
4. **The floodfills are already on the network.** This plan does not enable `[floodfill]` and does not set `caps=f`.
5. **Nothing is advertised.** `router.version` stays `0.9.62`. The NAT bind is not published. Plan 435 stays open.

## 5. Scope

### 5.1 In scope

- One local destination for the run.
- A LeaseSet2 store through the Plan 585 tunnel.
- A lookup of that destination hash through a second floodfill, and a returned LeaseSet2 whose hash matches.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- Streaming bytes to a remote destination. Plan 587.
- A remote client connecting to our destination. That would be a peer choosing to use us, and it is not required here.
- ELS2 and encrypted leases.
- Enabling SAM on a non-loopback bind.

### 5.3 Explicitly refused

- Counting a store that never comes back on a second floodfill.
- Running our own floodfill so the lookup has somewhere to land.
- Publishing the destination's RouterInfo with `caps=f`.

## 6. Required production changes

The coordinator is the owner. Wire one in-process destination into the public-trial process when a trial-only switch is set, default off, so an ordinary trial run does not create a destination. The publication and the lookup must record the first-hop transport and the floodfill prefix. The lookup target is the local destination hash. No new LeaseSet type.

## 7. Work packages

1. **WP1 — wait for Plan 585.**
2. **WP2 — one destination, default off.** The trial file for this run sets the switch. The compiled default does not.
3. **WP3 — store, then fetch from a second floodfill.** Log both prefixes and `transport=ntcp2` on the store's first hop.
4. **WP4 — the checker and one run.** SIGTERM. Ports free. SAM still bound to nothing public.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Store without a matching fetch is `leaseset-not-returned`. Same floodfill for both is `same-floodfill`. A first hop that is not NTCP2 is `wrong-transport`.

**Cancellation.** Shutdown stops publication. A fetch after SIGTERM does not count.

**Restart.** The destination key stays in the data directory. A new process is a new measurement.

**Contention.** Publication uses the existing bounded pending-publication table. It does not grow that table.

## 9. Compatibility and migration

No LeaseSet2 wire change. Floodfills see an ordinary store and an ordinary lookup. The destination switch defaults off, so earlier trial configs keep their behavior.

## 10. Required tests

- The trial switch defaults off and parses on.
- The plan predicate requires two distinct floodfill prefixes.
- The plan predicate requires the store's first-hop family to be NTCP2.
- SAM's bind is unchanged and still rejects a non-loopback address.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1
bash scripts/check-public-join-leaseset-ntcp2-evidence.sh --self-test
```

The checker is created in WP4. The live command is the public trial config with the destination switch and exploration enabled.

## 12. Documentation

The trial README names the switch and says the destination is in-process. SAM stays described as loopback and off. No inventory change.

## 13. Acceptance criteria

`leaseset_stored=1`, `leaseset_returned=1`, `store_floodfill_prefix` and `fetch_floodfill_prefix` distinct 8-character prefixes, `store_transport=ntcp2`, `destination_hash_prefix` 8 characters, `same_hash=1`, `sam_public=0`, `local_caps_f=0`, `second_router=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 585 has not passed.
- `[floodfill] enabled = true` is set to manufacture a store target.
- SAM or I2CP is bound off loopback.
- A second router is started to publish or fetch the LeaseSet.

## 15. Closure evidence required

Sanitized file with prefixes only. The destination key is not copied into the evidence file. Plan 587 stays unstarted until a pass.

## 16. Handoff notes

The owner is `crates/i2pr-daemon/src/destination_tunnels.rs`. Do not route the store through `RouterDelivery` as a direct floodfill send and call it a tunnel.
