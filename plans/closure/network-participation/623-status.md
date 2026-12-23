# Plan 623 closure — audit the i2p-projekt NTCP2 address and lease gateways

**Status: closed — `passed-pinned-source-ntcp2-address-and-lease-gateway-audit`.** Infrastructure (read-only audit; no production change). Plan 622's open `i2p-projekt.i2p` SYN timeout named this audit. The `passed` token names the completed audit deliverable only; it does not claim the window 626 SYN timeout is diagnosed or that all three lease gateways were auditable. The audit found no published-address gate or lease-selection defect in the local evidence: two of the three window-626 lease gateways (`4b75275b` and `c464facd`) have stored RouterInfos whose NTCP2 address fields carry what the Java I2P 2.13.0, i2pd 2.61.0, and local address gates require (source-level comparison; the local Rust parser was not separately executed on these bytes); the third (`ea1bba75`) has no stored RouterInfo and cannot be audited; no LeaseSet2 was persisted (`netdb/leasesets` absent), so exact lease end dates cannot be reconstructed. All three leases were selected and attempted (nine in-budget `i2p-projekt` SYNs, 0 refused). `transport="ntcp2"` on those sends is the outer `TunnelData` delivery to the trial outbound first hop `0c0068bf`, not a direct NTCP2 session to a lease gateway. The unresolved boundary is the remote OBEP-to-gateway leg and the gateway inbound/return. No production code, live dial, new window, or advertisement; frozen pins unchanged.

- Plan: `plans/implementation/network-participation/623-audit-i2p-projekt-ntcp2-address-and-lease-gateways.md`
- Predecessor: Plan 622 (closed passed at `passed-public-ntcp2-first-hop-indexer-page`; closure `plans/closure/network-participation/622-status.md` is authoritative and is not rewritten; its `i2p-projekt.i2p` SYN timeout remains an open observation)
- Companion: Plan 621 (verification-only legacy LeaseSet2 signatures; window 626 is shared evidence; closure `plans/closure/network-participation/621-status.md` is not rewritten)
- Preserved: Plan 620, Plan 619, Plan 589, Plan 591, Plan 597, ADR 0049, ADR 0050, ADR 0052, ADR 0054, `router.version=0.9.62`, zero advertised `specs/support.toml` entries, and `caps=f` refusal.
- Reference pins: Java I2P `2.13.0` at `9134f808337b401e8e53c73734c81fab04280c9d`; i2pd `2.61.0` at `635b013a612ff47278ef02acf8580a28e10e26c5`. Both checkouts were clean at those commits.
- Data: `/home/sugarwookie/.local/share/i2pr-public-trial` has 3,705 RouterInfo files under `netdb/routers`; `netdb/leasesets` is absent; no `ea1bba75` file exists anywhere under the base; one RouterInfo matches `4b75275b` and one matches `c464facd`.
- Window: `run-indexer-626/window.clean.log` (2,691 lines, outside git); accepted evidence `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`; no new evidence file.
- Commit: the commit that adds this record, Plan 623, and the registry/roadmap updates. No production code or test change.

## Method and scope

The audit is read-only. It opened no socket, started no router, and used no new public dial or window. It read the two frozen reference trees at their exact commits, the local Rust sources, the accepted window 626 evidence, the sanitized window 626 clean log, and the stored RouterInfo bytes. A temporary Python parser read the two RouterInfo files and printed only booleans, counts, field names, and key lengths; it was not committed. The Java/i2pd/local gate conclusions below are source-level comparisons. The local Rust `Ntcp2RouterAddress` parser was not separately executed on these bytes; the two stored records were checked against the exact fields that parser requires.

No production code, test, manifest, protocol, configuration, dependency, task, timer, socket, or `unsafe` change is part of this plan. No advertisement or support entry was added.

## Pinned-source audit

### Lease2 layout

- **Java I2P 2.13.0** — `core/java/src/net/i2p/data/Lease2.java:18-25`: `LENGTH = 40`; a 32-byte gateway hash, a 4-byte tunnel ID, and a 4-byte big-endian end date multiplied by 1000. `core/java/src/net/i2p/data/LeaseSet2.java:510-525` reads the encryption keys and then the lease entries.
- **i2pd 2.61.0** — `libi2pd/LeaseSet.cpp:479-494`: 40 bytes per lease, 32-byte gateway, big-endian 4-byte tunnel ID, big-endian 4-byte end date multiplied by 1000. `libi2pd/LeaseSet.cpp:484-488` rejects a lease end date beyond `LEASESET_EXPIRATION_TIME_THRESHOLD`.
- Both reference wire shapes agree. The local LeaseSet2 decoder is not changed by this audit.

### Lease expiry and selection

- **Java I2P 2.13.0** — `core/java/src/net/i2p/data/Lease.java:126-133` defines `isExpired(fudge)` as `_end < now - fudge`; `router/java/src/net/i2p/router/Router.java:125` sets `CLOCK_FUDGE_FACTOR = 60_000` ms. `router/java/src/net/i2p/router/message/OutboundClientMessageOneShotJob.java:426-575` first accepts leases not expired at `CLOCK_FUDGE_FACTOR / 4` (15 s), retries with the full 60 s fudge if none remain, shuffles the lease list, and treats a gateway with no local RouterInfo as reachable: `ri == null || ri.getCapabilities().indexOf(Router.CAPABILITY_UNREACHABLE) < 0`. Its lease selection does not gate on NTCP2 addresses.
- **i2pd 2.61.0** — `libi2pd/LeaseSet.h:35` sets `LEASE_ENDDATE_THRESHOLD = 51000` ms. `libi2pd/LeaseSet.cpp:215-233` implements `GetNonExpiredLeasesExcluding`: `withThreshold == false` subtracts 51 s from the end date, so the first pass requires more than 51 s remaining; `withThreshold == true` adds 51 s, so the retry tolerates up to 51 s of expiry. `libi2pd/Streaming.cpp:1968,1978` calls the strict pass first and the threshold pass if it is empty; `:1995-2004` picks randomly and tries to avoid the current tunnel ID.
- **Local i2pr** — `crates/i2pr-client/src/routing.rs:350-367` makes `DestinationRoutingConfig::balanced()` `try_new(64, 32, 60, 64)`, so the balanced lease safety margin is 60 s. `crates/i2pr-client/src/lease_selection.rs:236-252` rejects a zero tunnel ID, a lease with `expiration <= now`, and a lease with `expiration.saturating_sub(60) <= now`. `crates/i2pr-client/src/routing.rs:688-696` builds the policy from the configured margin and maps failure to `SendError::NoUsableLease`; it does not consult a gateway RouterInfo.
- **Window 626** — all three gateway prefixes were selected and attempted (nine in-budget `trial streaming send admitted` lines with `send_kind=Syn`, 0 `trial streaming send refused`, 0 `NoUsableLease`). A local lease-expiry or margin refusal is therefore not the observed blocker. The exact lease end dates cannot be reconstructed because no LeaseSet2 was persisted (`netdb/leasesets` absent); the audit cannot compare the exact Java 15/60 s or i2pd 51 s thresholds, but it can exclude a local selection failure on these sends.

### NTCP2 address gate

- **Java I2P 2.13.0** — `router/java/src/net/i2p/router/transport/ntcp/NTCPTransport.java:1379-1415`: `getNTCPVersion` requires style `NTCP2`, non-null `s` and `i`, and `v` equal to `2` or starting with `2,`; it does not decode the `s`/`i` base64 at this stage. `:615-655` `getTargetAddress` requires a valid port, a literal IP, and a public address through `TransportUtil.isPubliclyRoutable` (`:206-269`).
- **i2pd 2.61.0** — `libi2pd/RouterInfo.cpp:283-315`: `s` must decode to 32 bytes with the high bit clear to mark an X25519 static key; `i` must decode to 16 bytes to mark a published NTCP2 address; `v` must equal `2` exactly. `:369-393` requires the static key and host+port (or address caps) for NTCP2 publication; `:985-1000` and `libi2pd/RouterInfo.h:180` require `IsPublishedNTCP2` for `GetPublishedNTCP2V4Address`; `libi2pd/Transports.cpp:595-650,1464-1466` dials the published address and rejects reserved ranges.
- **Local i2pr** — `crates/i2pr-transport-ntcp2/src/address.rs:457-520` requires exact `v == "2"`, paired `host`/`port` or neither, `i` whenever an endpoint exists, and strict key/IV decoding; `crates/i2pr-runtime/src/ntcp2_runtime.rs:1388-1437` uses `is_globally_routable_unicast` for the public scope, which is stricter than Java for documentation, benchmarking, and reserved ranges.
- **Parser differences are non-causal for the two stored records.** Java accepts `v="2,"` where local requires exact `v="2"`; local routability is stricter than Java in reserved ranges. Both stored records use `v=2` and a literal public IPv4 host, so they carry the fields each gate requires. No parser difference explains their send attempts or the timeout.

### Missing RouterInfo and the remote boundary

- **Java** lease selection treats `ri == null` as reachable (`OutboundClientMessageOneShotJob.java:560-564`), so the absent `ea1bba75` RouterInfo would not have skipped that lease.
- **Local** lease selection does not consult a gateway RouterInfo at all; all three leases were selected. The absent record is an audit gap for `ea1bba75`'s published NTCP2 address, not a local selection skip.
- **i2pd** `Transports::ConnectToPeer` needs a RouterInfo to pick a published address (`libi2pd/Transports.cpp:595-650`); if `peer->router` is null after the NetDB lookup, no priority address exists. That gate belongs to a remote router's outbound path, not to the local router's admitted-send log. The local trial path does not directly dial a lease gateway.

## Gateway audit

The three gateway prefixes are the `gateway_prefix` values on the window 626 `trial streaming send admitted` lines. The two RouterInfo files' names match the first eight hex characters of SHA-256 over their RouterIdentity: `true` for both. Each stored record has two addresses (one NTCP2 and one SSU2).

| Gateway prefix | Stored RouterInfo | Published version / caps | NTCP2 address fields | Window 626 attempts | Verdict |
| --- | --- | --- | --- | --- | --- |
| `4b75275b` | present | published `2026-12-17T11:42:41.273Z`; `router.version=0.9.65`; `caps=XR` | NTCP2, cost 3, expiration 0, `v=2`, 32-byte `s` with high bit clear, 16-byte `i`, literal public IPv4 host, nonzero port; option keys `host,i,port,s,v`, no `caps` or `pq` | 4 admitted `send_kind=Syn` lines | carries the fields all three gates require |
| `ea1bba75` | absent (0 files under the trial base) | not available | cannot be audited | 3 admitted `send_kind=Syn` lines | audit limit, not a selection skip |
| `c464facd` | present | published `2026-12-14T17:58:44.196Z`; `router.version=0.9.68`; `caps=XfR` | NTCP2, cost 3, expiration 0, `v=2`, 32-byte `s` with high bit clear, 16-byte `i`, literal public IPv4 host, nonzero port; option keys `host,i,port,s,v`, no `caps` or `pq` | 2 admitted `send_kind=Syn` lines | carries the fields all three gates require |

The `ea1bba75` absence was checked across all 3,705 RouterInfo files and the whole trial base. The audit does not claim its address is valid, invalid, or unpublished; it claims only that no stored record is available to inspect.

## Window 626 observations

| Observation | Evidence |
| --- | --- |
| Trial outbound first hop | `NTCP2 authenticated outbound link promoted` at `06:33:40.048146Z`, `direction="outbound" link_generation=1`; local LeaseSet store at `06:33:44.943482Z` with `tier="ntcp2-leaseset" first_hop_transport="ntcp2" first_hop_prefix=0c0068bf` |
| Plan 589 gate | opened `06:34:11.184397Z` (accepted evidence) |
| Admitted trial sends | 52 in-budget `trial streaming send admitted`, all 52 `transport="ntcp2"`, 0 `trial streaming send refused`, 0 `NoUsableLease` |
| `i2p-projekt` SYNs | nine in-budget admitted lines with `send_kind=Syn`, from `06:34:11.718910Z` to `06:34:56.708201Z`; `4b75275b` x4, `ea1bba75` x3, `c464facd` x2 |
| `i2p-projekt` deadline | `indexer page fetch ended` `06:37:11.200767Z`: `syn_sent=true syn_ack_seen=false request_sent=false response_bytes=0 reason="deadline"` |
| Trial inbound garlic | 0 `trial inbound garlic dispatched` before `06:37:15.333101Z`; 150 total, first at `06:37:15.333101Z` for `notbob` with `synack_observed=1 synack_accepted=1` |
| `notbob` success | SYN `06:37:11.579869Z`; request 91 bytes `06:37:15.333527Z`; page retrieved `06:37:20.421451Z` with HTTP 200, 261,936 bytes, 486 entries, `first_hop_transport="ntcp2"` |
| Exploratory refusals | 591 `exploratory tunnel data refused` records for inbound tunnel ID `1482702854`; this is the exploratory handler's registry, not the trial handler's |
| Other trial refusals | 0 `trial streaming send refused` and 0 `NoUsableLease` in the window |

The later `notbob` page proves the trial path works once later in the same window. It does not prove the `i2p-projekt` gateways were reachable earlier, and it does not turn the exploratory-handler refusals into trial-handler loss.

## Delivery path proof

- `crates/i2pr-daemon/src/trial_destination.rs:1650-1662` logs `gateway_prefix` from `plan.selected_lease.gateway_router_hash` and `transport` from `deliver_dispatch_with_ticket_checked`. The `gateway_prefix` is the selected lease gateway; the `transport` is the transport of the dispatched cell to its outer target.
- `crates/i2pr-daemon/src/outbound_lookup.rs:283-307` wraps each cell into a `DeliveryRequest` addressed to `cell.target_router`; the target is the outer tunnel first hop, not the lease gateway.
- `crates/i2pr-client/src/routing.rs:1196-1205` puts the selected lease gateway in the inner `DeliveryInstruction::Tunnel { tunnel_id, gateway }` inside the garlic.
- The trial outbound first hop is `0c0068bf`: the outbound link promotion and the local LeaseSet store name it, and the `transport="ntcp2"` admitted sends are delivered to it. The lease gateways `4b75275b`, `ea1bba75`, and `c464facd` are inner `DeliveryInstruction` gateways.
- Therefore `transport="ntcp2"` on `trial streaming send admitted` does not prove a direct NTCP2 session to any lease gateway. It proves the outer `TunnelData` delivery to `0c0068bf`.

The remote OBEP at or after `0c0068bf` is the component that would select and dial the lease gateway (or otherwise deliver to its inbound tunnel). The local logs contain no remote OBEP link outcome, gateway rejection, or gateway inbound/return outcome. Current local counters cannot distinguish (a) no NTCP2 link from the remote OBEP to the lease gateway, (b) the gateway rejecting the outbound link, or (c) the gateway's inbound tunnel not returning a SYN-ACK.

## Decision

The audit does not support a production change or a repeated dial. In the available evidence:

- No stored NTCP2 address defect is shown for `4b75275b` or `c464facd`; both carry the fields the Java, i2pd, and local gates require.
- `ea1bba75`'s published address cannot be audited because no RouterInfo is stored; its absence is not a local selection skip.
- No lease-selection or local expiry refusal is shown: all three leases were selected and attempted, nine `i2p-projekt` SYNs were admitted, 0 were refused, and no `NoUsableLease` appeared.
- The Java/local `v` parser difference and the stricter local routability scope do not explain these records; both stored records have `v=2` and a literal public IPv4 host.
- `transport="ntcp2"` is the outer delivery to `0c0068bf`, not a direct NTCP2 session to a lease gateway.
- The 591 exploratory-handler refusals are not trial-handler loss; the trial handler logged no inbound garlic before the `notbob` SYN-ACK.
- A stored RouterInfo proves published address shape, not live reachability. The two stored gateways could have been unreachable during window 626, and the later `notbob` page does not establish their earlier reachability.
- The exact lease end dates are unavailable because no LeaseSet2 was persisted; the audit can exclude a local selection failure on these sends but cannot reconstruct the exact Java/i2pd expiry-threshold comparison.

**Remaining boundary.** The unresolved facts are at the remote OBEP-to-gateway leg and the gateway inbound/return: whether the OBEP had or made a usable link to the lease gateway, whether the gateway rejected the outbound link, and whether its inbound tunnel returned a SYN-ACK. The current local evidence does not localize among those cases.

**Named successor.** A separate successor plan must define a remote-observable measurement or new typed counters at the OBEP/gateway boundary, with an oracle that distinguishes (a), (b), and (c), before another bounded observation. It must not repeat window 626 unchanged and must not add production changes under this plan. If no such measurement can be defined from the available evidence, the observation remains a documented limitation, not a defect claim.

## Findings

| Severity | Finding |
| --- | --- |
| Critical | None. |
| High | None. |
| Medium | No production address-gate or lease-selection defect is proven in the audited scope. |
| Low / evidence limit | `ea1bba75` has no stored RouterInfo, so its published NTCP2 address cannot be audited. |
| Low / evidence limit | No LeaseSet2 was persisted (`netdb/leasesets` absent), so exact lease end dates cannot be reconstructed for the Java/i2pd expiry-threshold comparison. |
| Open observation | The remote OBEP-to-gateway link and gateway inbound/return remain unobservable with the current local counters. |

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Pinned references verified and unmodified | Java `9134f808337b401e8e53c73734c81fab04280c9d` and i2pd `635b013a612ff47278ef02acf8580a28e10e26c5`; both checkouts clean; exact source anchors listed above | passed |
| All three window-626 gateways accounted for | `4b75275b` and `c464facd` stored and parsed; `ea1bba75` absent across 3,705 RouterInfo files and the whole trial base | passed with recorded limit |
| Stored NTCP2 address fields checked | Both present records: NTCP2, cost 3, expiration 0, `v=2`, 32-byte `s` high bit clear, 16-byte `i`, literal public IPv4 host, nonzero port, option keys `host,i,port,s,v`, no `caps`/`pq` | passed; source-level comparison |
| Lease selection and expiry accounted for | Local 60 s margin; all three leases selected and attempted; nine in-budget `i2p-projekt` SYNs; 0 refused; 0 `NoUsableLease`; no persisted LeaseSet2 | passed; exact end dates unavailable |
| Outer path and inner gateway distinguished | `0c0068bf` first-hop link and local LeaseSet store; `outbound_lookup.rs:283-307`; `routing.rs:1196-1205`; `trial_destination.rs:1650-1662` | passed |
| Window 626 stages recorded | 52 admitted, 52 `transport="ntcp2"`, 0 refused; deadline with `syn_ack_seen=false`; no trial inbound garlic before `06:37:15.333101Z`; 591 exploratory refusals separated | passed |
| Decision and next owner recorded | No local address/selection defect shown; remote OBEP/gateway boundary remains; successor requires a new measurement, not a repeated window | passed as audit; open observation remains |
| No production change, advertisement, or raw data | Only planning records changed; `router.version=0.9.62`, zero advertised support, `caps=f` refused; sanitized prefixes and counts | passed |

## Compatibility and migration

No wire, configuration, dependency, runtime behavior, or migration change. The frozen reference pins and the committed trial file and identity are unchanged. This plan adds an audit plan, a closure, a registry row, and a roadmap note only.

## Verification

Local, this working tree, 2026-12-22. No CI claim. No Rust or live suite was run because the change is documentation-only; the planning checks and accepted-evidence checker were run before the commit.

| Command | Result |
| --- | --- |
| `python3 scripts/check-global-plan-number-uniqueness.py` | passed: `Global plan-number ownership check passed.` |
| `python3 scripts/check-plan-registry-drift.py` | passed: 455 plan rows; 144 support surfaces (0 advertised, 135 not advertised, 9 unmarked) |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | 64 tests, OK |
| `python3 scripts/check-doc-paths.py` | passed: every documented repository path exists |
| `python3 scripts/check-comment-hygiene.py` | passed: clean |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-indexer-page-evidence.sh docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt` | exit 0 |
| `git diff --check` and `git diff --cached --check` | exit 0; no whitespace errors; the staged check covers the new plan and closure |
| Sanitizer scan over added lines and the two new files | 0 IPv4 literals, 0 URLs, 0 64-hex network hashes, 0 PEM key blocks; only pinned 40-hex reference commits, 8-hex network prefixes, field names, and counts appear |

## What this plan does not claim

No full timeout diagnosis. No claim that all three gateway addresses were audited. No claim that `ea1bba75` advertised a valid, invalid, or unpublished address. No claim that either stored RouterInfo was live-reachable during window 626. No claim that the later `notbob` page validates the `i2p-projekt` gateways. No claim that `transport="ntcp2"` is a direct session to a lease gateway. No page, interoperability, support, capability, or advertisement claim. No production code, configuration, support-inventory, or operator-trial change. No new window or dial.

## Roadmap disposition

Closed passed as a read-only audit; the Plan 622 closure and its open `i2p-projekt.i2p` observation remain authoritative and are not rewritten. The registry row and roadmap §4/§7/§8 record the same audit result and the remote OBEP/gateway successor boundary.
