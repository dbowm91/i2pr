# Plan 623 — audit the i2p-projekt NTCP2 address and lease gateways

**Status:** closed — `passed-pinned-source-ntcp2-address-and-lease-gateway-audit`. Closure: `plans/closure/network-participation/623-status.md`. The `passed` token names the completed audit deliverable only; it does not claim the window 626 SYN timeout is diagnosed or that all three lease gateways were auditable. **Predecessor:** Plan 622 (closed passed at `passed-public-ntcp2-first-hop-indexer-page`; closure `plans/closure/network-participation/622-status.md` is authoritative and is not rewritten). **Companion:** Plan 621 (verification-only legacy LeaseSet2 signatures; window 626 is shared evidence; closure `plans/closure/network-participation/621-status.md` is not rewritten). **Subsystem:** network-participation. **Classification:** infrastructure (read-only audit; no production change).
**Registered:** 2026-12-22.
**Depends on:** Plan 622's closed passed closure and its named next bounded step; Plan 621's closed passed closure and accepted window 626 evidence; Plan 620's closed passed closure; Plans 589/591/597; ADR 0049/0050/0052/0054 remain unchanged. Plan 619's blocked closure remains unchanged.
**Posture:** Read-only audit of the exact-pinned Java I2P 2.13.0 and i2pd 2.61.0 sources, the local tree, and the sanitized window 626 observations. No new public dial, no new window, no second router, no hosted indexer, no local fixture, no clearnet fetch, no production change, and no advertisement.

## 1. Objective

Determine from the frozen pinned sources, the local source, and the sanitized window 626 observations whether `i2p-projekt.i2p`'s published NTCP2 address or its lease gateways explain the window 626 SYN timeout, and record the remaining boundary and the next bounded owner.

1. Audit the pinned Java I2P 2.13.0 and i2pd 2.61.0 lease-selection, lease-expiry, and NTCP2 address gates, and compare them with the local `i2pr` gates.
2. Account for all three lease gateway prefixes visible in window 626: `4b75275b`, `ea1bba75`, and `c464facd`. Record each stored RouterInfo's presence or absence and its NTCP2 address shape without raw addresses, hashes, or keys.
3. Reconstruct the local delivery path from the trial outbound tunnel first hop `0c0068bf` and the inner `DeliveryInstruction::Tunnel` lease gateway. Establish whether `transport="ntcp2"` on the admitted sends is a direct session to a lease gateway or the outer `TunnelData` delivery to the first hop.
4. Record the window 626 stages and separate trial-handler evidence from exploratory-handler refusals. State whether the audit localizes the timeout, and if not, name the unobservable remote boundary.
5. Make the audit durable in this plan, the closure, the registry, and the roadmap. Change no production code, wire format, configuration, dependency, task, timer, socket, support entry, or advertisement, and do not repeat window 626.

## 2. Why ready

Plan 622's closure names this audit and the open `i2p-projekt.i2p` observation; its accepted sanitized evidence already records the gate, the 52 admitted trial sends, both page SYNs, the deadline, and the `notbob` page. The exact-pinned reference sources were available and clean, and the local tree already exposes the lease-selection, RouterInfo address, outbound first-hop, and inner gateway code. No new protocol experiment is needed for an address-and-selection audit: the question is decidable from the frozen sources and the stored artifacts, with the remaining remote boundary stated explicitly.

The audit is not a production fix and does not need a new live dial. An address or selection defect would be visible in the stored RouterInfo fields, the lease-selection code, or the admitted-send counters. None is present in the available evidence. The one missing gateway RouterInfo and the absent persisted LeaseSet2 are evidence limits, not a licence to invent a defect or repeat the window.

## 3. Current implementation evidence

- Pins: Java I2P `2.13.0` at `9134f808337b401e8e53c73734c81fab04280c9d`; i2pd `2.61.0` at `635b013a612ff47278ef02acf8580a28e10e26c5`. Both checkouts were clean at those commits.
- Java lease and selection anchors: `core/java/src/net/i2p/data/Lease2.java:18-25`; `core/java/src/net/i2p/data/Lease.java:126-133`; `router/java/src/net/i2p/router/Router.java:125`; `router/java/src/net/i2p/router/message/OutboundClientMessageOneShotJob.java:426-575`; `router/java/src/net/i2p/router/transport/ntcp/NTCPTransport.java:615-655,1379-1415`; `router/java/src/net/i2p/router/transport/TransportUtil.java:196-269`.
- i2pd lease and selection anchors: `libi2pd/LeaseSet.cpp:215-233,479-494`; `libi2pd/LeaseSet.h:35`; `libi2pd/Streaming.cpp:1968-2004`; `libi2pd/RouterInfo.cpp:283-315,369-393,985-1000`; `libi2pd/RouterInfo.h:180`; `libi2pd/Transports.cpp:595-650,1464-1466`.
- Local selection and address anchors: `crates/i2pr-client/src/routing.rs:350-367,688-696`; `crates/i2pr-client/src/lease_selection.rs:236-252`; `crates/i2pr-transport-ntcp2/src/address.rs:321-335,457-520`; `crates/i2pr-runtime/src/ntcp2_runtime.rs:1388-1437`.
- Local delivery-path anchors: `crates/i2pr-daemon/src/trial_destination.rs:1650-1662`; `crates/i2pr-daemon/src/outbound_lookup.rs:283-307`; `crates/i2pr-client/src/routing.rs:1196-1205`; `crates/i2pr-daemon/src/ssu2_supervision.rs:720-742`.
- Trial data: `/home/sugarwookie/.local/share/i2pr-public-trial` has 3,705 files under `netdb/routers`; `netdb/leasesets` is absent; no `ea1bba75` file exists anywhere under the base; one RouterInfo matches `4b75275b` and one matches `c464facd`, and both filenames match the SHA-256 of their RouterIdentity prefix.
- Window 626: `run-indexer-626/window.clean.log` (2,691 lines, outside git); accepted evidence `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`. The log records the `0c0068bf` first-hop promotion, the local LeaseSet store, 52 admitted trial sends (52 `transport="ntcp2"`, 0 refused), 9 in-budget `i2p-projekt` SYNs across the three gateway prefixes, the deadline, no trial inbound garlic before the `notbob` SYN-ACK, and the `notbob` page.
- No production code, test, protocol, configuration, or dependency change is in this plan.

## 4. Invariants

1. **Frozen references.** Java I2P `2.13.0` and i2pd `2.61.0` stay at their exact commits; neither checkout is patched or vendored. The pins are research authority only.
2. **No production change.** No production code, wire, configuration, dependency, crypto primitive, task, timer, socket, or `unsafe` code changes. `router.version` stays `0.9.62`; advertised `specs/support.toml` entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit/floodfill stay off.
3. **No new live run.** Do not repeat window 626, start a second router, host an indexer, use a local fixture, or fetch over clearnet. A bounded dial or observation needs a separate plan and new measurement, not this audit.
4. **Sanitized evidence only.** Commit no IP addresses, URLs, full RouterInfo or destination hashes, body bytes, keys, seeds, or payloads. Use eight-character prefixes, counts, field names, option names, and pinned-source line references.
5. **Truthful causal separation.** `transport="ntcp2"` on a trial send is the outer `TunnelData` delivery to the trial outbound first hop, not a direct NTCP2 session to a lease gateway. Exploratory-handler refusals are not evidence that the trial handler dropped a reply. A stored RouterInfo proves published address shape, not live reachability. The later `notbob` page does not prove the earlier `i2p-projekt` gateways were reachable.
6. **No rewriting authority.** Plan 619, Plan 620, Plan 621, and Plan 622 closures remain as written. This plan adds a forward audit record and does not relabel any earlier result.

## 5. Scope

### 5.1 In scope

- Read-only audit of the exact-pinned Java I2P and i2pd lease layout, lease-expiry thresholds, lease selection, and NTCP2 address validation.
- Read-only comparison with local lease selection, local NTCP2 address parsing, local route selection, first-hop delivery, and inner gateway encoding.
- Sanitized parsing of the three window-626 gateway prefixes and the two stored RouterInfos; absence checks for `ea1bba75` and `netdb/leasesets`.
- Re-reading the window 626 clean log for admitted/refused counts, page stages, the deadline, trial inbound dispatches, and exploratory refusals.
- A written decision, the remaining remote-boundary statement, the named successor measurement, registry/roadmap updates, planning checks, and one focused commit.

### 5.2 Out of scope

- Production changes, new counters, new logs, new tests, new configuration keys, new wire behavior, or any acceptance change.
- A new public dial, a new window, a new router, a hosted indexer, a local fixture, or a clearnet fetch.
- Patching or vendoring the reference routers, changing the frozen pins, or modifying Plan 619/620/621/622 closures.
- Claiming a full timeout diagnosis, a support entry, an advertisement, or an interoperability result.

### 5.3 Explicitly refused

- Treating `transport="ntcp2"` on `trial streaming send admitted` as a direct NTCP2 session to `4b75275b`, `ea1bba75`, or `c464facd`.
- Treating the missing `ea1bba75` RouterInfo as a lease-selection skip, or treating `ri == null` as unreachable.
- Treating the 591 exploratory-handler refusals as trial-handler loss.
- Claiming that `ea1bba75` advertised a valid or invalid NTCP2 address when no stored RouterInfo exists.
- Claiming that the two stored gateways were reachable during window 626, or that `notbob`'s later page proves it.
- Launching a new dial or repeating window 626 as if this audit authorized one.
- Committing raw logs, IP literals, URLs, full hashes, keys, seeds, or payloads.

## 6. Required production changes

None. This is a read-only audit and documentation record. No crate, test, manifest, protocol, configuration, dependency, or checker change is authorized.

## 7. Work packages

1. **WP1 — freeze and verify the reference and trial baseline.** Verify the exact pinned commits and clean checkouts; verify the trial NetDB counts, the absence of `ea1bba75` and `netdb/leasesets`; confirm the accepted window 626 evidence and the shared Plan 621/622 status remain unchanged.
2. **WP2 — pinned-source audit.** Read the Java I2P 2.13.0 and i2pd 2.61.0 lease layout, expiry thresholds, selection order, and NTCP2 address gates; record each exact file and line, including the difference between Java's `v="2"`/`v="2,"` acceptance and the local exact `v="2"` rule, and the different expiry margins.
3. **WP3 — local-path audit and gateway accounting.** Read the local lease selector, `Ntcp2RouterAddress` parser, outbound first-hop dispatch, and inner `DeliveryInstruction::Tunnel` gateway. Compare the three window-626 gateway prefixes with the stored RouterInfos; record two present and one absent; record the first-hop `0c0068bf` and the admitted/refused counts. Establish that `transport="ntcp2"` is outer first-hop delivery.
4. **WP4 — decision, documentation, and closure.** Record the decision in `plans/closure/network-participation/623-status.md`; update `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md` (§4, §7, §8); run the planning checks and a diff sanitization scan; commit the plan, closure, registry, and roadmap together.

## 8. Failure, cancellation, restart, and contention semantics

The audit is offline and opens no socket, starts no router, and holds no runtime state. If a reference checkout is not at its exact pin, or a source line does not support the claimed gate, the plan closes blocked at that exact source gap; it does not patch the reference or invent a citation. If a gateway RouterInfo is absent, the closure records the absence and the audit limit instead of manufacturing a record or claiming a validation result. If a planning check fails, fix the record; do not weaken the checker. There is no retry of window 626 and no contention with a live process. Cancellation leaves the tree unchanged except for the audit record, and no production state is produced.

## 9. Compatibility and migration

No compatibility or migration change. The frozen reference pins remain byte-identical, the committed trial file and identity are unchanged, and the local tree's runtime behavior is unchanged. The planning records add one audit entry and one registry/roadmap row. No wire, configuration, dependency, or support-inventory surface changes.

## 10. Required tests

This plan changes no code, so no crate test or live test is required. Run the planning guards and the existing accepted-evidence checker:

- `python3 scripts/check-global-plan-number-uniqueness.py`
- `python3 scripts/check-plan-registry-drift.py`
- `python3 -m unittest discover -s tests/planning -p 'test_*.py'`
- `python3 scripts/check-doc-paths.py`
- `python3 scripts/check-comment-hygiene.py`
- `bash scripts/check-public-join-indexer-page-evidence.sh --self-test`
- `bash scripts/check-public-join-indexer-page-evidence.sh docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`
- `git diff --check`
- A sanitized diff scan proving no IPv4 literals, URLs, 64-hex network hashes, or key/payload blocks appear in the added lines.

## 11. Exact verification commands

```text
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
python3 scripts/check-doc-paths.py
python3 scripts/check-comment-hygiene.py
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
bash scripts/check-public-join-indexer-page-evidence.sh docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt
git diff --check
```

No `cargo` suite is required because this plan adds no Rust or manifest change.

## 12. Documentation

- `plans/implementation/network-participation/623-audit-i2p-projekt-ntcp2-address-and-lease-gateways.md` (this plan).
- `plans/closure/network-participation/623-status.md` (the authoritative audit record).
- `plans/registry.md`: add the Plan 623 row after Plan 622 in the NTCP2-first live participation table.
- `plans/subsystems/network-participation-roadmap.md`: add Plan 623 to §4, §7, and the §8 sequence; do not rewrite Plan 621 or 622 rows.
- No advertisement, support-inventory, README support, operator-trial config, or accepted-evidence file change.

## 13. Acceptance criteria

1. Both reference checkouts are verified at the exact pins and clean; the frozen pins are unchanged; no reference is patched or vendored.
2. All three window-626 gateway prefixes are accounted for: two stored RouterInfos parsed, one absent; the two present records have NTCP2 style, `v=2`, 32-byte X25519 `s` with the high bit clear, 16-byte `i`, paired literal public IPv4 host and nonzero port; no raw IP, full hash, or key is committed.
3. The local path is recorded correctly: `0c0068bf` is the trial outbound tunnel first hop; the local LeaseSet store carries `first_hop_transport="ntcp2" first_hop_prefix=0c0068bf`; the lease gateway is inner; `transport="ntcp2"` does not claim a direct NTCP2 session to a gateway.
4. Window 626 is recorded truthfully: 52 admitted trial sends, 52 `transport="ntcp2"`, 0 refused; 9 in-budget `i2p-projekt` SYNs across all three leases; deadline with `syn_ack_seen=false`; no trial inbound garlic before the `notbob` SYN-ACK; 591 exploratory refusals separated from trial-handler evidence; later `notbob` success is not generalized.
5. The closure records the exact evidence limits: `ea1bba75` has no stored RouterInfo; `netdb/leasesets` is absent, so exact lease end dates cannot be reconstructed; stored RouterInfo is not live reachability; current local counters cannot distinguish remote OBEP link failure, gateway rejection, or gateway inbound/tunnel return failure.
6. The closure names the next bounded owner: a separate successor plan with a remote-observable measurement or new typed counters at the OBEP/gateway boundary, not an identical window 626 replay, and no production change under this plan.
7. Planning checks and the accepted-evidence checker pass; the diff is sanitized; no production code, checker, or gate is weakened; Plan 619/620/621/622 closures are not rewritten.

## 14. Stop conditions

Stop if a reference pin differs, a source anchor cannot be confirmed, a raw IP/URL/full hash/key/payload enters the diff, a production or checker change is proposed, a live dial/window is attempted, `transport="ntcp2"` is presented as a direct gateway session, the missing `ea1bba75` record is treated as a selection skip, the exploratory-handler refusals are treated as trial-handler loss, or the closure overclaims a timeout diagnosis. Do not weaken a planning checker or rewrite an earlier closure to pass.

## 15. Closure evidence required

`plans/closure/network-participation/623-status.md` with the exact pins, source-anchor table, gateway-presence table, window-626 observation table, outer/inner path proof, decision and limits, requirement-to-evidence matrix, exact commands and outcomes, registry/roadmap updates, the named next bounded owner, and an explicit statement that no production change or advertisement was made.

## 16. Handoff notes

This plan ends the local address-and-selection audit and does not authorize a new dial. The next owner must define a remote-observable measurement or typed counter at the OBEP/gateway boundary before another observation; do not repeat window 626, treat stored RouterInfos as reachability, or infer `ea1bba75`'s address. Preserve the frozen pins, the accepted window 626 evidence, Plan 621/622 closures, `router.version=0.9.62`, zero advertised support entries, and `caps=f` refusal.
