# Plan 561 — a lab-scoped store exchange must be explicit and both-sided

**Status:** registered-ready (2026-12-06). **Subsystem:** floodfill.
**Registered:** 2026-12-06. **Authority:** ADR 0044, ADR 0043 D3 (R2-LAN).
**Depends on:** nothing hard. Consumes Plan 546 (publication authority) and Plan 560
(the capability gate) without changing either.

## 1. Objective

Let the authorized private LAN measure **ADR 0043 R2-LAN** — a peer's `DeliveryStatus`
for a record naming this router's non-loopback address — without putting a capability
letter on a private interface.

The lab fails this measurement today for a reason that is structural rather than
missing: publication selects only peers that advertise the floodfill capability
(`crates/i2pr-netdb/src/lookup_policy.rs:420`), no lab node advertises it because `f` is
a capability letter gated on stock-peer evidence (Plan 560), and the receiving side
refuses a store when its own role is `Disabled`
(`crates/i2pr-netdb/src/floodfill_service.rs` — `handle` takes the role and
`handle_lookup` returns `LookupFailure::Disabled` for anything but `Serving`). So a
lab publication has no target, and a lab store has no acceptor.

This plan adds **one key and two narrow admissions**, both scoped to a named peer set
and to the lab qualification profile, and it adds no capability.

## 2. Why ready

**Both halves are named in the tree and each is a single predicate.** The sender half is
one selection call (`publication_targets_excluding`, `router_info_publication.rs:553`);
the receiver half is one role comparison in front of one effect. Neither needs a new
owner, a new task, a new timer, a socket, or a wire change.

**The measurement it unblocks is already specified.** ADR 0043 D3 names R2-LAN's
evidence authority exactly, and Plan 559's ladder already exposes the class that is
missing (`validated-path`). This plan moves that rung from unreachable to measurable; it
does not define what counts as evidence.

**The prohibited repair is written down.** Lowering `is_publicly_routable_host`
(`floodfill.rs:977`) would make a private address floodfill-eligible for every peer — a
capability claim by another name — and the repository's standing rule forbids adding a
`caps=f` claim to satisfy an admission gate. ADR 0044 records the rejection so it is
not re-proposed.

**Offline-testable.** Every rule is a pure function of a configuration, a hash set, an
ingress classification, and a role. The lab run is the acceptance measurement, not the
only evidence.

## 3. Current implementation evidence

```text
config        crates/i2pr-daemon/src/config.rs      [floodfill] block, deny_unknown_fields
selection     crates/i2pr-netdb/src/lookup_policy.rs:414  select_version_gated_floodfills
              crates/i2pr-netdb/src/lookup_policy.rs:420  nearest_floodfill_candidates (caps=f)
batch         crates/i2pr-daemon/src/router_info_publication.rs:553 publication_targets_excluding
              crates/i2pr-daemon/src/router_info_publication.rs:821 cycle_batch
refusal       crates/i2pr-daemon/src/router_info_publication.rs:164 RefusedNoTarget
receiver      crates/i2pr-netdb/src/floodfill_service.rs:505 handle(db, message, role, ingress, ..)
              crates/i2pr-netdb/src/floodfill_service.rs:62  FloodfillIngress::DirectPeer(Hash)
ack           crates/i2pr-daemon/src/floodfill.rs:272 FloodfillDaemonEffect::StoreAck -> DeliveryStatus
capability    crates/i2pr-daemon/src/advertisement.rs:432 verify_advertisement_evidence
eligibility   crates/i2pr-daemon/src/floodfill.rs:977 is_publicly_routable_host (UNCHANGED)
```

## 4. Invariants

1. **The key is refused outside the lab profile.** `[floodfill] lab_peers` is a typed
   configuration error unless the SSU2 qualification profile is
   `private_lan_qualification`; the error names the key and the profile, and it is raised
   before any bind.
2. **The set is bounded and exact.** At most `MAX_LAB_PEERS = 4`, each entry exactly 64
   lower-case hex characters, duplicates refused rather than coalesced. The self hash is
   ignored at selection time, never trusted from the operator.
3. **One list, both directions.** The same set names publication targets and admitted
   store senders. There is no second key, because a half-configured exchange is a silent
   one-way publication.
4. **The receiver admission is narrower than the role.** Only `DirectPeer` ingress whose
   hash is in the set, only a `RouterInfo` store. A `DatabaseLookup`, a `RouterTunnel`
   ingress, and every LeaseSet type stay refused exactly as they are today.
5. **The sender half is a fallback.** A non-empty version-gated selection is used
   unchanged; the lab set is consulted **only** when the network supplied no target.
6. **Nothing is advertised.** No `caps` letter, no `router.version` change, no
   `specs/support.toml` advertised count. `is_publicly_routable_host` and
   `is_normal_qualified_address` are byte-identical to Plan 560's tree.
7. **Lab confirmations cannot become evidence.** The advertisement rule is unchanged and
   its rows must name a reference family; a lab peer is not one. A guard asserts the
   advertisement module never reads a lab confirmation.

## 5. Scope

**In scope:** the configuration key and its normalizer; a netdb selection entry point
that reuses the existing version gate over an explicit candidate set; the daemon
publication fallback; the receiver admission and its separate counters; a lane; a
boundary guard; ADR 0044; this register entry; the closure record.

**Out of scope:** widening `is_publicly_routable_host`; any `caps` or bandwidth letter;
the floodfill role itself; `DatabaseLookup` service; LeaseSet storage; any change to
Plan 546's, 557's, 558's, 559's or 560's keys; public-network participation.

## 6. Production changes

| File | Change |
|---|---|
| `crates/i2pr-daemon/src/config.rs` | `[floodfill] lab_peers`, bounded and profile-refused |
| `crates/i2pr-netdb/src/lookup_policy.rs` | `select_version_gated_lab_targets`, same gate |
| `crates/i2pr-daemon/src/router_info_publication.rs` | fallback selection, counted |
| `crates/i2pr-netdb/src/floodfill_service.rs` | scoped admission for a listed `DirectPeer` |
| `crates/i2pr-daemon/src/floodfill.rs` | pass the set; separate counters; no stats mixing |
| `crates/i2pr-daemon/src/lib.rs` | compose the set into the publication owner and service |

## 7. Work packages

- **WP1** — configuration: the key, the bound, the profile refusal, the duplicate
  refusal, defaults byte-identical when absent.
- **WP2** — selection: `select_version_gated_lab_targets(store, routing_key, excluded,
  policy, allowed)`; candidates restricted to `allowed`, ordered by distance, truncated by
  the same policy ceiling, gated by the same `gate_candidates`, so
  `examined == accepted + refused` still holds.
- **WP3** — sender composition: fallback only when the floodfill selection is empty;
  `publications_lab_scoped` counter; a log line naming the count, never a hash.
- **WP4** — receiver admission: `FloodfillStoreEffect::LabScoped` arm; requires
  `DirectPeer` in the set and a `RouterInfo` store; every other combination keeps today's
  refusal. Counted separately from served stores.
- **WP5** — lane `crates/i2pr-daemon/tests/lab_store_exchange.rs`: config matrix;
  fallback versus displacement; receiver admission and each of its four refusals; a
  lookup under a lab set still answering `Disabled`.
- **WP6** — guard `crates/i2pr-daemon/tests/lab_store_exchange_boundary.rs`: rules 1-7
  above, each with an inverted probe that fails when the rule is broken.
- **WP7** — measurement on the three-node lab: a listed peer receives the store and
  acknowledges with a `DeliveryStatus`, and R2-LAN is recorded with sanitized counts.
  **Corrected at closure:** the acknowledgement is *not* a reachability class.
  `validated-path` is a separate SSU2 path-revalidation signal and legitimately stayed
  missing; the acknowledgement is logged as
  `router RouterInfo publication acknowledged by the network`. See
  `plans/closure/floodfill/561-status.md` §7 — the measurement is recorded there as it
  actually behaved, including the two open findings.

## 8. Failure, cancellation, restart, contention

A refused store stays refused and leaves no partial insert (the service's existing
`Invalid`/`Unsupported`/`CapacityExceeded` paths are unchanged). A lab peer that is not
in the store yields no target, which is `RefusedNoTarget` as today, not an error. The set
is read at composition; a configuration change needs a restart, like every other lab
key. No new task, channel, timer or lock is introduced, so cancellation semantics are
unchanged.

## 9. Compatibility and migration

Absent key: byte-identical behaviour, and a guard asserts it. Present key: refused on
every profile but the lab's. No existing configuration becomes invalid, no record
changes, and a router with the key set remains invisible as a floodfill to any peer that
has not listed it.

## 10. Tests

Config matrix (absent, one, four, five, malformed, duplicate, wrong profile), selection
identity (`examined == accepted + refused`), fallback versus displacement, receiver
admission matrix, and the guard's seven rules with their probes.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-daemon --test lab_store_exchange -- --test-threads=1
cargo test --locked -p i2pr-daemon --test lab_store_exchange_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib config -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib floodfill -- --test-threads=1
cargo test --locked -p i2pr-daemon --test inventory_evidence -- --test-threads=1
bash scripts/check-m12-floodfill-boundaries.sh
python3 scripts/check-plan-registry-drift.py
```

## 12. Docs

ADR 0044 (written), `specs/QUALIFICATION-GATES.md` (the lab exchange gate),
`docs/operations/private-lan-lab.md` (the key and the measurement),
`docs/architecture/i2pr-daemon.md` (the fallback and the admission), closure record.

## 13. Acceptance and stop conditions

Accepted when the lane and guard pass, the config matrix holds, WP7's measurement is
recorded with sanitized counts, and no advertised count moved.
**Stop** if the receiver admission cannot be confined to `DirectPeer` + `RouterInfo`, if
the fallback can displace a real floodfill, or if any lab confirmation can be written
into an advertisement evidence record. Each stop condition is a hard boundary, not a
preference: widening any of them would turn this rule into the capability claim ADR 0044
rejects.

## 14. Closure evidence required

Commands and outcomes for §11, the WP7 counts, the guard's probe results, a
requirement-to-evidence matrix, and an explicit statement that R2-public and R3 remain
unevidenceable on this lab.

## 15. Handoff notes

The receiver half is the half likely to be missed: a sender-only rule publishes into a
router that refuses the store, and the failure looks like packet loss rather than a
policy refusal. Both halves are asserted independently in WP5 for that reason.
