# ADR 0050 — Peer-test-confirmed public reachability may carry R

**Status:** Accepted (2026-12-16). **Amends:** ADR 0030's prohibition on a public `R` and ADR 0043 D3's R3 evidence ladder for the reachability letter `R` only. **Does not supersede:** the rest of ADR 0030 (the loopback `fR` lane), the `caps=f` permit, the bandwidth-class gate, or ADR 0043's other rules; they stand. **Related:** ADR 0026, ADR 0027, ADR 0043, ADR 0045, ADR 0049, Plans 550, 559, 590, 594, 596, 603, 604, `specs/QUALIFICATION-GATES.md:203-216`.

## Context

Plan 603 closed blocked at `blocked-integration-not-established`: on identity `2ec1012d` the fresh cache, exploratory tunnels, lookups and routing table held, but inbound NTCP2 promotions were 0 against floor 5. The classed dual record installed (`branch=classed class_letter=N`) and publication was accepted and acknowledged; the wire record has `caps=N` and no `R`. The peer-test driver also never started: the runtime rejects the declared external endpoint, and Bob selects a Charlie different from the one Alice pre-selected.

ADR 0030 says a public `R` requires a new accepted ADR. ADR 0043 D2 puts `caps` under the `advertise` permission, and D3 R3 requires R2-public plus a stock peer that selected this router across two independent families before a capability may be advertised. Java's `ProfileManagerImpl.shouldCreate` requires `R` before it creates a profile, and `TunnelPeerSelector.shouldExclude` excludes `caps=R` alone while accepting `caps=RN` beside the derived bandwidth class (`specs/QUALIFICATION-GATES.md:203-216`). Requiring a stock peer to select the router before the letter that selection requires is circular for the `R` letter. The tree's ordinary dual builders never consult reachability, and `validate_options` rejects caller-supplied `R`, so a confirmed peer test has no path to the wire.

## Decision

**D1 — The reachability letter `R` may appear in the ordinary public dual-transport RouterInfo only when a fresh three-party SSU2 peer test confirms the exact published external endpoint, and it never appears alone.**

All of these must hold at the publication decision:

1. the transport reachability snapshot, after `poll_expiry`, is fresh and is `ReachabilityState::Reachable`;
2. its supporting classes include class 3 (`peer-test-result`) and the class count is above the corroboration floor (floor 2, so at least three distinct classes);
3. `confirmed_external` is installed and equals the exact endpoint the record names: the configured `ssu2.external_ipv4` on `ssu2.port`, globally routable, with the NTCP2 host the same external IPv4 and the same port;
4. the derived bandwidth class from the existing governor eligibility is present (the Plan 590/594 path), and the caps is the class letter plus `R` (for example `RN`); no class means no `R`;
5. `ssu2.peer_test` is enabled and shutdown is not cancelled.

The claim is limited to the router-level `caps` of the ordinary dual-transport record. Address-level SSU2 caps, the floodfill builders, and the pinned references' wire formats are unchanged.

**D2 — One mint site and one builder.** `PeerTestReachabilityProof` is a sealed `i2pr-netdb` token with `attest_public_peer_test()`; `build_with_published_dual_transport_reachable_bandwidth_class` requires it and the bandwidth class; `validate_options` still rejects caller-supplied `R`; no configuration key, `ssu2.advertise` flag, or support surface grants `R`. The only mint site is `crates/i2pr-daemon/src/router_info_publication_task.rs`, after the runtime's `public_peer_test_reachability()` returns evidence; `scripts/check-m12-floodfill-boundaries.sh` confines it.

**D3 — Withdrawal.** On evidence expiry, contradiction, loss of `Reachable`, loss of class 3, loss of the matching `confirmed_external`, shutdown, or peer-test disable, the next publication tick builds the record without `R` (with the class if still available) and counts the withdrawal. No stale `R` remains.

**D4 — R3 is replaced for the `R` letter only.** For `R`, the peer-test-confirmed public reachability tier takes the place of R3's stock-peer selection evidence. R3 remains for `f` and every other capability claim; the bandwidth-class gate and every other letter's gate are unchanged. This resolves the circularity only for `R` and does not claim stock-peer selection until a stock peer actually selects the router.

**D5 — No broader advertisement.** `router.version` stays `0.9.62`; no `f`, no `O`, no new bandwidth tier, no support inventory `advertised = true`, and no addressbook listing. The advertised support count stays zero. A later plan may claim stock-peer selection once it is observed.

## Consequences

- Plan 604 implements this decision. ADR 0030 and ADR 0043 are not rewritten; their public-`R` prohibition and R3 rule are narrowed for `R` only by this forward record.
- A public record carries `R` only while the evidence gate holds; the default remains no `R`.
- Java can create a profile only while `R` is present, and its exclusion predicate accepts `RN` per the pinned gate table. This is a source-derived expectation, not an observed stock selection.
- If the peer test confirms a different endpoint, or the evidence lapses, the record drops `R` and counts the withdrawal.

## What would falsify this decision

A stock reference rejects `RN`; a confirmed peer test names an endpoint other than the published endpoint; `R` is published from configuration, a loopback/private-LAN fixture, or without a class; `validate_options` accepts caller `R`; `caps=f` appears; the evidence outlives its TTL; or the exchange is not a real three-party peer test.

## Review trail

Written with Plan 604 on 2026-12-16. Decision owner: repository maintainer. Implementation status today: unbuilt; the tree publishes `caps=N` and no `R` until Plan 604 lands.
