# Plan 561 — lab-scoped store exchange: closure record

**Status:** `passed-lab-scoped-store-exchange-r2-lan-measured-on-two-of-three-nodes`
**Closed:** 2026-12-06. **Authority:** `docs/adr/0044-lab-scoped-store-exchange.md`,
ADR 0043 D3 (R2-LAN). **Implementation:** `33077841`.
**Guard/lane:** `crates/i2pr-daemon/tests/lab_store_exchange_boundary.rs` (9),
`crates/i2pr-daemon/tests/lab_store_exchange.rs` (13).

## 1. What closed

The rule exists, is both-sided, and grants no capability.

```text
[floodfill] lab_peers = ["<peer>", "<peer>"]      at most 4, lower-case hex
  refused unless:  [ssu2] qualification_profile = "private_lan_qualification"
                   [floodfill] enabled = true
sender half:    a listed peer is a target FALLBACK -- consulted only when the
                version-gated floodfill selection is empty; every candidate
                still passes Plan 503's gate (lookup_policy.rs)
receiver half:  a listed DIRECT peer's RouterInfo store while the role is
                Disabled, counted as lab_scoped_stores; lookups never pass
                through it (floodfill.rs: admits_lab_store)
```

## 2. The measurement

Tree: `33077841` (`crates/` byte-identical to the artifact's `75b8e6af`).
aarch64 release artifact `864dfaaaff93c119818d7fa571faa0504289fd5404bec36f1a4ebbe82d997e28`
(CI run `47694283707`, workflow trigger `75b8e6af`); workstation B x86_64 debug
`6df9fd9e05b06117088a4afb2adc420cd2862d02ec4f4dfec6be838709f6c6ee`.
Window 19:58:14Z — 20:44:35Z. Each node listed the **other two** (symmetric).

| Node | Hash (prefix) | Role | `lab_peers` | Own record names | Publication | Peer `DeliveryStatus` |
| --- | --- | --- | --- | --- | --- | --- |
| A `192.168.182.20` | `6031cf31` | `Disabled` → `Active` 20:02:14 | B, C | `192.168.182.20` (export, 812 bytes) | `DeliveryRefused { targets: 2 }` 19:58:23; `Published { targets: 2, accepted: 1 }` 20:39:35 | **none** (see F2) |
| B `192.168.182.143` | `d14d4e7f` | `Disabled` | A, C | `192.168.182.143` (export, 814 bytes) | `Published { targets: 2, accepted: 2 }` 20:04:08 | **2** (`request_id=1`, `=2`) |
| C `192.168.182.8` | `163bcfc5` | `Disabled` | A, B | `192.168.182.8` (export, 810 bytes) | `Published { targets: 2, accepted: 1 }` 20:01:20 | **1** (`request_id=1`) |

**R2-LAN is measured.** ADR 0043 D3 defines it as an RFC1918 address *published and
confirmed between authorized hosts*. Three such confirmations happened on this
window (`acknowledged by the network` on B ×2 and C ×1), for records whose exported
bytes contain the publishing node's own RFC1918 address. Before this plan every
lab publication ended `RefusedNoTarget` with **zero** targets.

**The receiver admission is measured live.** At 20:01:20.783 A admitted C's
RouterInfo store while A's role was still `Disabled` (A activated at 20:02:14),
and answered it (`response submitted delivered=true`). At 20:04:08.424 C admitted
B's store while its own role stayed `Disabled` for the whole window. Neither node
selected a capability letter: on A,
`capability letter withheld: no verified advertisement evidence reason="no-record"`
(20:02:14.087), and B and C never activated the role at all.

## 3. Requirement to evidence

| Requirement (plan §4) | Evidence |
| --- | --- |
| 1. refused outside the lab profile | lane `the_set_is_refused_outside_the_lab_profile`; guard rule 1 + probe; on the node, the **pre-561** binary refused the same config at parse time (exit 11, TOML error at the `lab_peers` line) |
| 2. bounded, exact, unduplicated | lane `the_set_is_bounded_exact_and_unduplicated`; guard rule 2 + probe |
| 3. one list, both directions | guard rule 3 + probe; composition feeds one binding to `set_lab_peers` and `with_lab_targets` |
| 4. receiver narrower than the role | lane `a_listed_peers_router_info_store_is_admitted_while_the_role_is_disabled`, `a_listed_peers_lease_set_store_stays_ignored`, `a_lookup_from_a_listed_peer_is_still_refused`, `an_unlisted_peers_store_stays_ignored`; guard rule 4 + probe; live: A 20:01:20, C 20:04:08 |
| 5. sender is a fallback | guard rule 5 + probe; lane `the_owner_carries_the_fallback_set_without_using_it_on_an_empty_store`; live: `{ targets: 2 }` where the pre-561 tree selected 0 |
| 6. nothing advertised | guard rule 6 (advertisement module names no lab state; `specs/support.toml`, `Cargo.toml`, `Cargo.lock` hashes pinned); live: `capability letter withheld`, `router.version` unchanged |
| 7. a lab confirmation cannot become evidence | guard rule 7 + probe; ADR 0043's evidence rows still require a reference family, and no row was added |

## 4. Findings

**F1 — the publication tick can skip its own period.** `publication_tick` is
`tokio::time::interval(PUBLICATION_INTERVAL_MS)` (`lib.rs:3942`) while `is_due`
requires `now - last_attempt >= period` (`router_info_publication.rs:407`). The
first attempt lands a few seconds **after** the first tick, so the second tick is a
few seconds short and is skipped; A's next publication therefore came 41 minutes
later, and the effective cadence can approach two periods. Not introduced by this
plan (the offset predates it) and not fixed here. **Open; needs its own plan.**

**F2 — after A restarted, its first publication was emitted but never confirmed.**
At 20:39:35.955 A published to both listed peers over SSU2, one delivery was
accepted by the transport, and the message (`i2np_message_ids=[1566368926]`) was
re-emitted at 20:39:36.958 and 20:39:38.958. No receiver logged an inbound store and
no `DeliveryStatus` arrived, so the 1600 ms confirmation deadline expired and the
cycle ended `RefusedNoTarget` at 20:39:37.638. A's pre-restart cycle
(19:58:23) had no established session at all. The next scheduled cycle was after the
window. **This is a transport/session observation, not a policy refusal**: the
receiver admits the store when it arrives (proved twice above), and the sender
selected the targets. Open; the honest reading is "A's own acknowledgement was not
observed in this window", not "A cannot be confirmed".

**F3 — `lab_scoped_stores` is counter-only.** The counter is exposed through
`FloodfillCoordinator::stats()` and asserted by the lane, but nothing logs it, so a
live run cannot read it. The live evidence for the same fact is the
`authenticated floodfill DatabaseStore accepted with response owed` line, which is
only emitted from the stored-with-acknowledgement arm. Recording the counter in a
log line would be a new observability surface; not added here.

## 5. What remains unmeasured

- **ADR 0043 R2-public.** Needs a globally routable address; unchanged.
- **ADR 0043 R3.** Needs a stock peer that selected this router across two
  independent families. A lab confirmation is not evidence: the advertisement
  rule's rows must name a reference family.
- **A's own confirmation** (F2), and a steady-state window longer than one cycle
  (F1).

## 6. Commands run

```text
cargo check --locked --workspace --all-targets                     # exit 0
cargo test --locked --workspace --all-targets -- --test-threads=1  # 0 failures
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
cargo test --locked -p i2pr-netdb --all-targets                    # 315 passed
cargo test --locked -p i2pr-daemon --test lab_store_exchange       # 13 passed
cargo test --locked -p i2pr-daemon --test lab_store_exchange_boundary  # 9 passed
cargo test --locked -p i2pr-daemon --test peer_pool_fallback_boundary  # 12 passed
bash scripts/check-m12-floodfill-boundaries.sh                     # passed
python3 scripts/check-plan-registry-drift.py                       # ok
python3 scripts/check-tooling-inventory.py                         # ok
```

## 7. Deviation from the plan text

Plan §7 (WP7) predicted that the peer's acknowledgement would make
`validated-path` the fourth supporting class. **That prediction was wrong.**
`validated-path` is a separate SSU2 path-revalidation signal
(`crates/i2pr-transport-ssu2/src/path.rs`, recorded by the runtime's path tracker);
the publication acknowledgement is its own fact and is logged as
`router RouterInfo publication acknowledged by the network`. The requirement that
mattered — a peer's `DeliveryStatus` for a record naming this router's non-loopback
address — is exactly what was measured, and `validated-path` legitimately stayed
missing on all three nodes.

Plan §6 also named `crates/i2pr-netdb/src/floodfill_service.rs` as the receiver
site. The live gate is the daemon's
`FloodfillCoordinator::handle_authenticated_decoded` plus `handle_store`
(`crates/i2pr-daemon/src/floodfill.rs`), because the runtime-neutral service is
called with `FloodfillRole::Serving` *after* the daemon decides. The admission
would otherwise have been dead code: the pre-dispatch role gate returned
`Ignored` before `handle_store` ever ran.

Plan §6 named a new netdb builder. The lab selection instead passes
`Some(&allowed)` to the **existing** peer builder
(`nearest_peer_candidates`), so the crate keeps exactly two candidate builders and
Plan 545's guard rules 2 and 3 hold unchanged; Plan 561's guard asserts the count
of two so a third cannot reappear.

## 8. Files

Production: `crates/i2pr-daemon/src/config.rs`,
`crates/i2pr-daemon/src/floodfill.rs`, `crates/i2pr-daemon/src/lib.rs`,
`crates/i2pr-daemon/src/router_info_publication.rs`,
`crates/i2pr-netdb/src/lookup_policy.rs`, `crates/i2pr-netdb/src/lib.rs`,
`crates/i2pr-daemon/tests/netdb_integration.rs` (fixture literal).
Evidence: the two test files above. Authority: `docs/adr/0044-…`,
`specs/QUALIFICATION-GATES.md`, `docs/operations/private-lan-lab.md`,
`docs/architecture/i2pr-daemon.md`, `docs/architecture/i2pr-netdb.md`.
