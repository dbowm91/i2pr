# Plan 554 closure — a LOCAL OBEP action reaches a counted consumer

**Status: closed (production consumer installed; destination-addressed delivery
stopped at §14).** Closure token:
`passed-local-obep-actions-reach-a-counted-consumer-destination-delivery-stopped`.

- Plan: `plans/implementation/transit-tunnels/554-the-router-must-terminate-its-own-outbound-tunnel.md`
- Consumer: `crates/i2pr-daemon/src/transit_local.rs` (new)
- Install point: `crates/i2pr-daemon/src/lib.rs:5104`
- Counter seam: `crates/i2pr-daemon/src/i2pcontrol_inspection.rs` (`publish_transit_local_counters`)
- Lane: `crates/i2pr-daemon/tests/transit_local_consumer.rs`

## What changed, and what did not

Before this plan the daemon installed **no** LOCAL sink, so every LOCAL OBEP
delivery action fell through to `TransitLiveError::NoLocalConsumer`
(`crates/i2pr-daemon/src/transit_owner.rs:1413-1416`): one opaque refusal, no
counter, and no statement about *why* there was no consumer. Plan 502 recorded
that gap in its own words.

The consumer now installed is real, and it is bounded by what this composition
actually owns. A `DatabaseStore` carrying a `RouterInfo` is decoded with the
**same** fail-closed netdb rule the reseed and floodfill paths use and inserted
into the router's own validated store. Everything else is refused with a
distinct counted reason. The refusal is not removed: an owner that never had a
consumer installed still says `NoLocalConsumer`, and the lane pins that.

No listener, socket, task, timer, dependency, configuration key or wire change
was added. `router.version` is unchanged and nothing is advertised: M11 stays
default-off and non-advertised.

## WP1 — the call path (why the action fell through)

```text
i2pr_tunnel::RouterRoleDataPlane            reconstructs the OBEP message
  -> RouterDeliveryAction { kind: Local, tunnel_id: None, message }
     crates/i2pr-tunnel/src/roles.rs:73, :790
  -> TransitLiveOwner::deliver_obep_action  crates/i2pr-daemon/src/transit_owner.rs:1409
       RouterDeliveryKind::Local            :1412
         local_sink.is_none() -> TransitLiveError::NoLocalConsumer   :1413-1415
         sink(action)        -> .. -> TransitLiveError::LocalDeliveryFailed  :1416
         otherwise           -> ObepDeliveryOutcome::LocalOk          :1417
```

Three candidate production seams were traced and each was rejected for a
stated reason, which is why the plan's destination half stopped at §14:

| Candidate | Why it cannot carry a LOCAL action |
| --- | --- |
| `dispatch_router_i2np_parts(peer, link_id, bytes, now_ms)` (`router_i2np.rs:452`) | Requires authenticated peer and link metadata. A LOCAL action has neither, and fabricating a `PeerId` is the synthetic-peer defect Plan 262 removed. |
| `handle_database_store` (`lookup_engine.rs:784`) | Returns `Ignored` and stores nothing when `lookup.active` is `None`. It is a lookup-session seam, not an unsolicited-store seam. |
| `DestinationDispatcher` (`crates/i2pr-daemon/src/sam/streams.rs:558`, `:572`) | Constructed **per SAM session**, never by the router composition. Reaching it from transit would mean the router owning a client dispatcher: a new owner. |
| `route_ibgw_gateway` (`transit_owner.rs`, Plan 262 arm) | Peer-less, but it needs a receive tunnel id, which a `kind == Local` action does not carry (`roles.rs:78-80`: `tunnel_id` is "ignored otherwise"). |

## WP2 — the consumer

`TransitLocalConsumer` (`transit_local.rs:144`) holds the router's own
`Bootstrap` handle, so the store it writes is the store every other
participation claim reads. `deliver` (`:167`) does one thing:

1. `decode_local_router_info` (`:219`) — `I2npMessage::decode_standard` with
   `MAX_I2NP_PAYLOAD_SIZE`, a `DatabaseStore` body, a
   `DatabaseStoreData::RouterInfoCompressed` payload, bounded
   `decompress_router_info`, a bounded `RouterInfo::decode`, then
   `ValidatedRouterInfo::from_router_info` (length → key → algorithm →
   signature → publication policy). **No second validator exists.**
2. `Bootstrap::store_mut().insert(record)` under one lock, released before the
   counters are touched. There is no `await` to hold it across: the type has no
   async surface.

The store's own decision is reported **separately** from the delivery:
`Inserted` / `Replaced` / `Idempotent` bump a per-outcome counter, and
`Conflict` / `StaleReplacement` / `CapacityExceeded` bump `store_refused`. A
delivery is never reported as a success the store did not make.

## WP3 — the refusal vocabulary

| Reason | Label | Meaning |
| --- | --- | --- |
| `MalformedMessage` | `malformed-message` | The envelope, its compressed payload, or its RouterInfo failed a bounded decode, or the netdb validation rejected the record. |
| `UnsupportedBody` | `unsupported-body` | The body decodes and is well formed, but has no local owner in this composition. |
| `StoreUnavailable` | `store-unavailable` | The router's own store could not be reached (a poisoned lock). |

Refusals are **counted, never logged per delivery**. A LOCAL action can be
produced by any peer that reaches this router's OBEP, so a per-delivery log
line would be an amplification surface. The counters are the observation seam
and they carry counts and stable labels only: no peer, no record, no payload,
no path.

## Requirement-to-evidence matrix

| Plan item | Evidence | Status |
| --- | --- | --- |
| §6 LOCAL action dispatch to the local consumer | `lib.rs:5104`, `transit_owner.rs:1413-1417` | met |
| §6 Counters: delivered / refused-by-reason, inspection seam | `transit_local.rs` `LocalConsumerCounters`; `publish_transit_local_counters`; lane rows 1–6 | met |
| §6 Lane rows, deterministic, loopback | `tests/transit_local_consumer.rs`, 7/7 | met |
| §10 Lane: LOCAL delivery observed end to end | lane row `plan554_the_owner_pump_reaches_the_consumer` (real `TransitLiveOwner`, real sink, record present in `bootstrap.store()`) | met at router-store scope |
| §10 Lane: refusal counters for the unsupported case | `..._a_valid_body_with_no_local_owner_is_a_counted_unsupported_refusal` | met |
| §10 Unit: queue ceiling refusal; no unbounded allocation | no queue is added; every decode is bounded (`MAX_I2NP_PAYLOAD_SIZE`, `MAX_DECOMPRESSED_ROUTER_INFO_BYTES`, `DeferredPayload` cap, store quotas) | met by construction; no new queue to test |
| §10 Guard: no new listener/socket | `bash scripts/check-m11-transit-boundaries.sh`; `check-runtime-boundaries.sh`; no socket type is named in `transit_local.rs` | met |
| §10 Regression: M11 lanes stay green | `m11_transit_live_owner` 41/41 | met |
| §12 `docs/architecture/i2pr-daemon.md` | LOCAL-consumer section added | met |
| §12 transit roadmap §7 row | row added | met |
| §12 `specs/support.toml` only if a surface is added | **no surface added**; no row changed | n/a |
| §13.1 "the data arrives at the destination" | **not met** — see §14 stop below | stopped |
| §13.2 remaining unsupported cases refuse with distinct counted reasons | 3 labels, 3 counters, lane rows 3–4 | met |
| §13.3 no new listener, socket, task, dependency or configuration key | no `spawn`, no socket, no `Cargo.toml` change, no config key | met |
| §13.4 public transit remains disabled and unadvertised | defaults unchanged; `check-m11-transit-boundaries.sh` | met |

## §14 stop — destination-addressed delivery

§13.1 asks that "the data arrives at the destination". **That half is not
delivered, and it is a stop condition, not an unfinished task.** The only
destination-delivery owner in this tree is `DestinationDispatcher`, and it is
constructed per SAM session (`crates/i2pr-daemon/src/sam/streams.rs:558`,
`:572`) — never by the router composition. Handing a Garlic message from the
transit pump to it would require the router to own a client destination
dispatcher with its own lifecycle, its own bounded queue and its own
cancellation. §14 says: "Stop if the consumer would require a new listener, a
new owner, or a change to the tunnel protocol; that is a different plan with a
different boundary."

So the plan was executed to the boundary it drew: the actions whose delivery
this composition **can** complete are delivered into a real locally owned store,
and the destination-addressed class is a counted `unsupported-body` refusal with
a name. A reader now learns which case they are in. What a reader does *not*
learn is destination delivery, and no counter pretends otherwise.

## WP5 — guard

`transit_local.rs` names no socket, no `std::net`, no `tokio`, no
`spawn`/`JoinHandle`, and adds no `Cargo.toml` line. The consumer rides the
existing service ownership: it is installed on the owner that Plan 502 already
constructed, and its deliveries run on the pump that produced the action.
`scripts/check-m11-transit-boundaries.sh` and
`scripts/check-runtime-boundaries.sh` are the machine checks; neither was
weakened.

## Recorded findings

1. **`NoLocalConsumer` is now reachable only for an owner with no sink.** That
   is the correct residual meaning, and lane row 7 pins it so the variant does
   not become dead code that a later reader deletes.
2. **A stale RouterInfo is delivered and refused by the store, not by the
   consumer.** The netdb policy is 24 h maximum age, so a record older than
   that is `malformed-message`; a record inside the age window but older than
   the held copy is `store_refused`. Both are counted, and the lane pins both.
3. **A recognised later LeaseSet-family store cannot be reached as
   `UnsupportedBody` through the wire today.** `DatabaseStoreType::from_code`
   (`crates/i2pr-proto/src/i2np/netdb.rs:21`) rejects every unknown code, so the
   `DatabaseStoreData::Deferred` variant is not producible from a decode. The
   lane therefore uses a *decodable* body with no local owner
   (`DatabaseSearchReply`) to prove the `unsupported-body` distinction, rather
   than a variant that the decoder cannot currently yield.

## What this closure does not claim

- It does not claim remote-peer or stock-peer transit delivery: none was
  attempted, and `m11_transit_i2pd_external.rs` remains the only external lane
  and is environment-gated.
- It does not claim destination delivery (§14 stop).
- It does not make transit public, advertised, or enabled by default.
- It does not touch the receipt family or the tunnel protocol.
