# ADR 0051 — Stock-compatible three-party SSU2 peer test

**Status:** Accepted (2026-12-18). **Implementation status:** Plan 613 landed the stock codec, message order, helper eligibility and conservative result table, but its bounded live gate held only three of the six facts and closed blocked at `blocked-integration-not-established` (`plans/closure/network-participation/613-status.md`): identity, exploratory tunnels and exploratory lookups held, while the cache floor, first routing-table tick, inbound NTCP2 promotions and the `R` transition did not. A stock-confirmed outcome and `confirmed_external_installed` were observed, but no `R` class was earned. Plan 614 therefore remains blocked at `blocked-plan613`; `B` stays unpublished and no support-surface advertisement is raised. **Authorizes:** Plan 613, and Plan 614 only after Plan 613 closes passed. **Related:** ADR 0048, ADR 0049, ADR 0050, Plans 550, 577, 604, 611, 612, 613, 614, 616, 617, `specs/CONFORMANCE.md`.

## Context

Plan 612 closed blocked at `blocked-integration-not-established`: the 2026-12-18 gate on identity `2ec1012d` held five of six facts and produced three accepted out-of-session Msg 6 sends but zero peer-test outcomes. The peer-test driver and transport were written as an i2pr-only variant:

- the out-of-session parser requires exactly one `PeerTest` block and a copy of the Msg 1–4 syslog, and rejects `DateTime`, `Address` and `Padding`;
- the state machine requires a signed Msg 7 and expected strict per-state order (Msg 4 then Msg 5 then Msg 7), so a Msg 5 before Msg 4, a Msg 6 before Msg 5 and a Msg 7 without Msg 5 are refused;
- the helper selector asks only for an established peer with a same-family SSU2 address; it does not check the stock `B` capability, the `0.9.62` peer-test version floor or not-too-close;
- Charlie sends Msg 5 and Msg 7 together only after Msg 6, and Alice sends Msg 6 immediately after Msg 4.

The pinned references agree on a different stock protocol. Java 2.13.0 `PacketBuilder2.encryptPeerTest` always writes `DateTime`, `Address`, `PeerTest` and `Padding` (to 1280); `PeerTestManager` sends a fresh unsigned Msg 6/7 body, sends Msg 5 on an accepted Msg 2, accepts Msg 5 before Msg 4, sends Msg 6 after a delay with or without Msg 5 and compares the Msg 4 and Msg 7 endpoints. i2pd 2.61.0 and Emissary add `Address` only for Msg 6/7, reuse the signed Msg 1–4 block as the Msg 5–7 block and omit the 1280-byte floor; Emissary accepts copied signed Msg 5/6/7 and does not verify the Msg 5/6/7 signature. The SSU2 specification makes DateTime required, Address optional for Msg 5 and required for Msg 6/7, and the PeerTest body signature optional for Msg 5–7.

Accepting an unsigned or copied-signed Msg 7 would widen the confirmation gate that ADR 0050's `R` transition relies on, so the decision is recorded here before any code changes.

## Decision

**D1 — Stock datagram shape, exactly consumed.** An out-of-session Msg 5/6/7 datagram carries `DateTime` first, `Address` next (optional for Msg 5, required for Msg 6/7), `PeerTest` next and optional `Padding` last. The payload minimum is 8 bytes; there is no 1280-byte floor. Java's 1280-padded form and i2pd/Emissary's smaller form are both accepted. Unknown, duplicate, extra or out-of-order blocks are typed refusals, and the blocks present must be consumed exactly.

**D2 — Stock Msg 5/6/7 bodies, signed or unsigned.** The PeerTest body is the stock `version, nonce, timestamp, address size, port and IP` shape. It may be a fresh unsigned body (Java Msg 6/7) or a copied block reused from a signed Msg 1–4 (specification-permitted; i2pd/Emissary); the signature is optional and either form is accepted for Msg 5–7. Msg 1–4 signatures and the signed Msg 5 data remain verified. No reachability claim is made from an unsigned datagram alone: confirmation requires the correlated three-party exchange below.

**D3 — Endpoint authority.** The endpoint under test is Alice's declared external endpoint (the unchanged trial file's claim, carried as the Msg 1–4 body endpoint and signed in Msg 4); the Msg 4 body endpoint is that claim. The Msg 6 outer `Address` block names Charlie's destination endpoint and its body names Alice's claimed endpoint. The Msg 7 outer `Address` block is Alice's actual source endpoint as Charlie received Msg 6 and is the authoritative observation compared with the claimed Msg 4 endpoint; the Msg 7 body carries that observed endpoint for a fresh body or the copied signed Msg 3/4 data's claimed endpoint when the block is copied. The Msg 5 `Address` block is optional and not required, and its body carries Charlie's signed Msg 3 data. The outer block is never required to equal the body when the body is copied signed data. A mismatched, private, loopback, not-too-close or unvalidated endpoint is a typed refusal, never an inferred dial target.

**D4 — Stock order, bounded pending state.** Charlie sends Msg 5 on an accepted Msg 2 and Msg 7 on an accepted Msg 6. Alice accepts Msg 5 before Msg 4 in one bounded pending entry, sends Msg 6 after the stock delay once Msg 4 exists even when Msg 5 has not arrived, discards Msg 5 after sending Msg 6, ignores duplicate Msg 5/7, and requires an accepted Msg 6 before Msg 7. One central scheduler and one live map remain authoritative; the existing global/per-peer limits, 10-second timeout, 60-second retry and 128-signer cache stay in force.

**D5 — Conservative stock result table.** The stock `4/5/7` table maps to the existing `PeerTestOutcome`. The row `4 y, 5 n, 7 y` is the stock FIREWALLED-or-SYMNAT row and maps conservatively to `Inconclusive` on the unchanged endpoint; it never grants `R`. `DirectReachabilityConfirmed` and `AddressMismatch` record only through the existing class-3/class-1 seams of ADR 0050, and `Inconclusive`/`Rejected` record nothing. No forwarded cell is required.

**D6 — Stock helper eligibility without a claimed routability test.** Java's `pickTestPeer` requires a known validated `RouterInfo`, the published `B` capability, a router version at or above `0.9.62`, the tested address family and not-too-close; Java has no public-routability test. i2pd's `IsSSU2PeerTesting` additionally requires `IsReachableSSU`. i2pr accepts either stock-eligible helper and may keep its strictly local reachability gate as explicit local policy; it must not describe that gate as stock. An ineligible helper or a Bob-named Charlie with no validated record is a typed, counted refusal. This ADR does not authorize publishing `B` in i2pr's own record; Plan 614 owns that after this plan closes passed.

**D7 — Preserved authorities.** Plan 612's checked out-of-session send, Plan 604's classed install and ADR 0050 `R` gate, Plan 597's shutdown admission, Plan 589's six-fact gate and 30-minute budget, Plan 591's retry and ADR 0049's NTCP2-first participation are unchanged. No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code; `router.version` stays `0.9.62`, `caps=f` stays refused and support-surface advertisement stays zero.

## Consequences

- Plan 613 implements this decision in the transport codec/state machine, the runtime out-of-session paths and the daemon driver, and updates the boundary guard's pins to the stock rule without weakening its enforcement.
- Stock peers can complete the exchange with i2pr; an i2pr-only signed Msg 5–7 shape is no longer required. Existing tests that assert the i2pr-only shape are updated to the stock rule.
- A Msg 7 alone never grants reachability; the `R` letter still requires Plan 604's fresh class-3 confirmation of the exact endpoint under ADR 0050.
- The live gate remains Plan 613's: one bounded process on the unchanged trial file and identity. It may close blocked naming the first missing fact; this ADR does not lower that gate.

## Alternatives considered

- **Keep the signed i2pr-only Msg 7 gate.** Rejected: stock Java never signs Msg 6/7, so the three-party test can never complete against a stock peer.
- **Accept any Msg 7 without correlation.** Rejected: it would weaken the confirmation gate and let a mismatched or replayed endpoint claim reachability.
- **Require the Java 1280-byte padding.** Rejected: i2pd and Emissary omit it; the specification sets no minimum datagram size beyond the blocks present.

## What would falsify this decision

A pinned reference requires a signed Msg 5–7 or a 1280-byte floor; a stock Msg 7 without Msg 5 grants reachability; a mismatched or unvalidated endpoint is accepted; `B` is published by Plan 613; or the `R` gate is bypassed.

## Review trail

Written with Plan 613 on 2026-12-18. Decision owner: repository maintainer; accepted as part of the user-authorized implementation of Plans 613–617. Implementation status: Plan 613 landed the stock codec, message order, helper eligibility and conservative result table and closed blocked at `blocked-integration-not-established` after its 2026-12-19 live gate held only three of the six facts; Plan 614 remains blocked at `blocked-plan613` and no `B` is published.
