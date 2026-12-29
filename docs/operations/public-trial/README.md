# Public trial on this workstation

This directory is the operator configuration for one trial from node B
(`192.168.182.143`), using the default route that machine already has
(`192.168.182.1` on `eno2`). It is not the compiled default. A build that is
started without this file still has reseed and SSU2 off, and it does not
contact these servers.

The trial is not started by adding this file. UDP `17654` and TCP `17654`
are forwarded to this host. The `[transport.ntcp2]` block is the explicit
public-network opt-in beside SSU2: the listener binds the same NAT path as
`ssu2.bind_ipv4` (`192.168.182.143`), not loopback, and `publish_bound_address`
stays false, so the LAN bind is not the published host. With the listener
up, the stored RouterInfo names `ssu2.external_ipv4` on NTCP2 at the listen
port.
`ssu2.external_ipv4` is unchanged. The host is not firewalled. Hole punching,
which Java I2P and i2pd both do, is a later parity item and is not required
for this trial.

## What is enabled

| Switch | Value | Why |
| --- | --- | --- |
| `[netdb] enabled` | `true` | Already the compiled default. Written here so the trial file states it. |
| `[reseed] enabled` | `true` | Fetch a SU3 bundle when the store is below the existing thresholds. |
| `[ssu2] enabled` | `true` | The production transport for the trial. |
| `public_bind` | `true` | The socket occupies `192.168.182.143`, which is the address with the default route. Loopback cannot send to a public peer. |
| `public_dial` | `true` | Dial a floodfill whose RouterInfo names a globally routable address. |
| `peer_pool` | `true` | Hold the outbound session instead of dialing only for one publication. |
| `[floodfill] enabled` | `false` | No floodfill role and no `caps=f`. |
| `publish_bound_address` | `false` | Do not publish `192.168.182.143` as this router's address. |
| `external_ipv4` | `96.236.59.180` | The IPv4 address public peers see on this NAT path (read from this host 2026-12-08). UDP still binds `192.168.182.143`; SessionConfirmed names this external address on port `17654`, not the LAN bind. |
| `advertise` | `false` | No capability advertisement. |
| `[netdb] exploration_enabled` | unset, so `false` | Exploration stays off. |
| `[addressbook] enabled` | unset, so `false` | This file fetches no subscription. A separate overlay may name the two hosts Java I2P 2.13.0 writes as its default list, `notbob.i2p` and `i2p-projekt.i2p`, plus a seed file outside this tree. The seed is not a retrieved page. |
| `[transport.ntcp2] enabled` | `true` | NTCP2 beside SSU2 on the public path. `publish_bound_address = false`. |
| `transport.ntcp2.public_bind` | `true` | TCP binds `192.168.182.143` (NAT path), not loopback. |
| `transport.ntcp2.public_dial` | `true` | Dial a public NTCP2 peer from the reseeded netdb. `qualification_profile = "controlled_loopback"` is only the parse gate that allows this key. With `public_dial` set, the outbound loop dials admitted public peers instead of waiting for a loopback qualification request. |
| `transport.ntcp2.publish_bound_address` | `false` | Do not publish the LAN bind as an NTCP2 host. |

## Reseed servers

The sixteen sources are the uncommented HTTPS hosts in Java I2P
`router/java/src/net/i2p/router/networkdb/reseed/Reseeder.java` on `master`,
read 2026-12-08. Each URL is that host plus `/i2pseeds.su3?netid=2`. The DER
in `anchors/` is the matching file from
`installer/resources/certificates/reseed/` on the same tree. `signer_id` is
that certificate's single subject CN. `anchors/SHA256SUMS` is the SHA-256 of
each DER.

Two hosts in that Java list share a signer with a host already included, and
this router refuses a repeated signer id, so they are not separate sources:

- `sto01.i2p-reseed.hosted-by.skhron.eu` uses `freedompeer@skhron.eu`, same as `waw01`
- `reseed-fr.i2pd.xyz` uses `r4sas-reseed@mail.i2p`, same as `reseed-pl.i2pd.xyz`

Hosts commented out in `Reseeder.java` are not included. TLS uses the
platform certificate store. The SU3 signer certificate is the anchor; it is
not a TLS root.

`anchors/` at the repository root is unchanged and still ships no third-party
certificate. These pins belong to this trial.

## Before the first run

From the repository root, with no network call and no router process:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- reseed-anchors verify --config docs/operations/public-trial/i2pr.toml
cargo run --locked -p i2pr-daemon --bin i2pr -- check-config --config docs/operations/public-trial/i2pr.toml
```

Both must succeed before `i2pr run --config docs/operations/public-trial/i2pr.toml`.

Ctrl-C or SIGTERM is a graceful shutdown. The router stops opening new SSU2
sessions and waits for the ones already open to close, up to 10 minutes.
With none open it leaves on the next check. A second signal stops immediately.

Nodes A (`192.168.182.20`) and C (`192.168.182.8`) are not part of this trial.
Do not copy this config onto them, and do not give them a public route.

## Before an indexer or transit window

An indexer fetch or a transit window uses a data directory that has already
shown the same router identity on two starts, a reloaded RouterInfo cache,
an installed exploratory tunnel, and at least three floodfills stored after
the post-load baseline. The baseline is the store after the cache reload and
the reseed. Reseeded floodfills are not growth. Exploration stays off in
this committed file; an uncommitted overlay turns it on for that run.

Stop when the machinery is idle. At 5 minutes, no installed exploratory
tunnel, no authenticated session to a public peer, or exploration enabled
with no exploratory lookup sent, is a stop. At 15 minutes, tunnels up and
zero new floodfills is a stop. A count that is still increasing and still
under three may continue until three floodfills or 30 minutes, whichever
comes first. Do not leave the process up after an idle exploration.

## The transit window

`tests/integration/network-participation/run-transit-window.sh` is the
one-process window Plan 592 ran and Plan 595 re-gates. Its default gate is
still Plan 589's growth predicate — three floodfills stored after the
post-load baseline — because Plan 592 closed with that set measuring the
store's novelty rather than this process's integration. `--integration-gate
store-independent` replaces the predicate with six facts the process
produces: an identity logged before the baseline whose `router.identity`
file is unchanged, a
post-load cache of at least 500 records, three installed exploratory
tunnels, sixty exploratory lookups, five authenticated remote NTCP2 link
promotions in either direction (inbound or outbound), and a routing table
that grows five above its first tick after the last post-load baseline
line before bootstrap completes, all inside a 30-minute budget from that
baseline line. A warm store is the point of that gate: the six facts are
this process integrating, not what its cache already held.

Ten lookup-free minutes inside the budget stop the run as
`exploration-idle`, and an absent gate at the budget is
`integration-not-established`. An hour after the gate with no inbound
NTCP2 build is `no-unsolicited-build` — a blocked result, not a driver
defect, and not a reason to rehearse the window. The evidence file
records `integration_gate_kind=store-independent` with `gate_facts=6`.
`--gate-only` stops after the six facts and the stock-confirmed peer-test
and `R` transition, without claiming an inbound transit build or forwarded
cell; its summary is `tier=ntcp2-integration`, accepted by the same checker,
while the separate transit window still requires both with
`tier=ntcp2-transit`. ADR 0053 lets a fresh stock peer-test confirmation
supersede only strictly older contradictions for the latest family; a newer
or same-timestamp contradiction still wins.
`public_ntcp2_install_branch` is `classed`, `classless`, or `absent` from
the `public_ntcp2_address_installed` line logged before shutdown;
`public_ntcp2_class_install=1` and `public_ntcp2_install_class=<letter>`
appear only for an observed classed install whose letter matches the derived
bandwidth eligibility, and a `bandwidth_letter` appears only beside
`public_ntcp2_class_install=1`. A refusal names the failing install check
and branch instead of collapsing to `InvalidIdentity`.

The cache loader validates every persisted RouterInfo against the 24-hour
`DEFAULT_MAX_AGE`; records older than that are counted invalid and are not
part of `post_load_cache_count`. On 2026-12-14 the store-independent window
loaded 0 from 1,455 persisted files left by earlier days and reseeded 77, so
the 500-record floor failed; its run persisted 311 fresh records, which the
next start loaded. A bounded preceding warm-up start on the same identity may
refresh and persist fresh records before a separate fresh gate start, with one
process at a time, ports free, and the identity file unchanged; the warm-up is
never the gate and its counts are precondition only. A clean preflight records
the publication outcome, reachability state, classed dual-transport install,
and inbound NTCP2 path readiness.

## The integration replay

`tests/integration/network-participation/run-integration-replay.sh` is the
two-process window Plan 589 ran and Plan 593 replays. It derives its
overlay from this committed file by adding `routing_table_enabled` and
`exploration_enabled` under `[netdb]` inside a run directory; this file
stays unedited, and exploration stays off here. Its `--self-test` runs the
field extraction over synthetic logs and exercises each rejection.

The replay prints the sanitized fields only: `router_prefix`,
`first_shutdown_records` (the first process's `integration_store_count` on
the `netdb store count at shutdown` line), `second_cache_loaded_records`,
`post_load_first`, `post_load_second`, one `floodfill_prefix` row per
stored floodfill from the `new floodfill RouterInfo stored after post-load
baseline` line, `new_floodfills` equal to the distinct row count, and a
`publication_target` recorded separately from a `router RouterInfo
publication` line. The publication target is not exploration growth.

`ntcp2-integration-2026-12-11.txt` is historical. It predates the shutdown
comparator and lists the publication target as a `floodfill_prefix` row, so
it no longer satisfies `scripts/check-public-join-integration-evidence.sh`.
The replay's own file is the current authority for the reload proof.

## Bandwidth letter

When bandwidth enforcement is on for a public run, the published RouterInfo
carries the capacity letter that governor derives, on `ssu2.external_ipv4`.
That record does not set `caps=f`, and `router.version` stays `0.9.62`.
This committed file does not enable bandwidth enforcement, so a run of this
file alone still publishes the classless record. Loopback builders stay
loopback-only.

## Measured on 2026-12-08

One run with `external_ipv4` set handed a RouterInfo lookup to a peer from
the reseeded netdb. That peer returned a DatabaseStore and ACKed the lookup.
The sanitized record is `peer-answer-2026-12-08.txt`. It is one peer on one
run. It is not an advertisement, and it is not an R1 or R2-public measurement.

## Measured on 2026-12-09

One process, with `[transport.ntcp2] public_dial` set and
`publish_bound_address` false on both families, handed a RouterInfo lookup
over NTCP2 to peer `0012fc6e` and one over SSU2 to peer `7b5e95d6`. The NTCP2
peer returned a DatabaseStore. The SSU2 peer ACKed lookup `1244270`. Both
peers came from the reseeded netdb and publish globally routable hosts. The
sanitized record is `either-transport-2026-12-09.txt`. The process then
exited and TCP and UDP `17654` were free. This run does not advertise NTCP2,
and it does not close Plan 435 or Plan 574. No confirming peer test installed
`confirmed_external` on this run.

Participant I2NP now prefers NTCP2. A peer that publishes a qualified NTCP2
address is sent that message on NTCP2, including when an SSU2 session to the
same peer is already up. A peer with no such address still receives it on
SSU2, and a later message may use SSU2 after the NTCP2 dial has failed. The
other router is one already on the public network. This trial does not start
a second router to be that peer. Inbound NTCP2 sessions, exploratory tunnels,
a local destination LeaseSet, a stream probe, and transit participation are
logged when a run turns them on. Their compiled defaults stay off.

A later run the same day, 04:51Z to 05:03Z, handed the same lookup id
`4195516143` to peer `0012fc6e` on NTCP2 again and received `DatabaseStore`
about 283 ms later. That peer publishes SSU2 as well. SSU2 acknowledgements
in the window were peers `0a2fbb22` and `18dab25d`, not the lookup peer. The
admitted NTCP2 set was 76 records, all of which also had a direct SSU2
address, so `ntcp2_only_routers` stayed 0; one further record had no
dialable host and was not attempted. The sanitized record is
`ntcp2-first-2026-12-09.txt`. A peer that publishes both transports is a
normal pass. An NTCP2-only peer is not required.

The next process, 05:27Z to 05:33Z, was dialed on NTCP2 by peer
`258303d4`. The handshake was inbound, reached noise authentication at
05:28:27Z, and that peer sent a short tunnel build on the same link
before shutdown was requested at 05:33:38Z. This process did not place
that dial, and no second router was started to open it. The window is
shorter than 30 minutes because the message was already logged. The
sanitized record is `ntcp2-inbound-2026-12-09.txt`. Transit
participation stayed off, so the build is not an accepted transit
tunnel. The run does not advertise NTCP2.

A later run the same day, 05:47Z, stored an in-process destination
LeaseSet through an NTCP2 tunnel whose first hop was peer `a525c37a` and
fetched it from floodfill `b95aca60`. The destination prefix was
`a2133502`. Floodfill participation stayed off, and SAM and I2CP were
not public listeners. The sanitized record is
`ntcp2-leaseset-2026-12-09.txt`. The destination is created inside this
process. The run does not advertise NTCP2.

A later process, 05:58Z to 06:29Z, turned transit participation on for
that process only. The committed trial file still leaves participation
off. The published NTCP2 address was the declared external host, and
floodfill `20ba3fe7` accepted the record. No inbound NTCP2 session
arrived, so no unsolicited build was accepted and no tunnel cell was
forwarded. The creator would have to be a router already on the
network. A quiet window is a blocked result. No second router was
started to send the build. The run does not advertise NTCP2.

## Classed install observation on 2026-12-14

`tests/integration/network-participation/run-classed-install-observation.sh`
ran one bounded process on the trial data directory with an uncommitted
overlay adding `[bandwidth]` at 131072 B/s each way with
`share_percent = 100`. The committed trial file stayed unchanged, both
`publish_bound_address` keys and `ssu2.advertise` stayed false, and the
compiled defaults stayed off. The publication tick at 18:48:47Z installed the
classed dual-transport record and logged
`transition="public_ntcp2_address_installed" branch="classed" class_letter=N`.
The process was stopped cleanly after the observation, identity `2ec1012d`
stayed unchanged, and TCP and UDP 17654 were free afterwards. The sanitized
record is `ntcp2-classed-install-2026-12-14.txt`, accepted by
`scripts/check-public-join-classed-install-evidence.sh`. The record carries no
`caps=f`, `router.version` stays `0.9.62`, and this is not an
advertisement, not a transit window, and not a bandwidth-letter claim for a
transit run.

## Indexer page observation on 2026-12-22

One bounded public-trial window (`run-indexer-626`, identity `2ec1012d`,
unchanged committed trial file with an uncommitted overlay and the
outside-git seed) retrieved the `notbob.i2p` hosts page over a Streaming
connection whose first hop was NTCP2. The Plan 589 gate opened at
06:34:11Z; both shipped indexer lookups were sent, both page SYNs left over
NTCP2 on the trial destination's outbound/inbound pair, and the clean log
recorded `indexer page retrieved tier="ntcp2-indexer" indexer=notbob
page_retrieved=1 http_status=200 body_bytes=261936 entries=486
destination_prefix=6e27989e first_hop_transport="ntcp2"` at 06:37:20Z.
All 52 in-budget trial Streaming sends were on `ntcp2`. The
`i2p-projekt.i2p` SYN was also sent over NTCP2 but received no SYN-ACK
before its 180-second deadline; that remains an open observation, not a
page claim. Shutdown was clean at 06:47:26Z with 711 records, the identity
mtime was unchanged, and TCP/UDP 17654 was free. The sanitized record is
`ntcp2-indexer-page-2026-12-22.txt`, accepted by
`scripts/check-public-join-indexer-page-evidence.sh`. It carries no URL,
full hash, host body, seed, address, or key; it is not an advertisement
and not a support-inventory entry.

## Gateway-boundary observation on 2026-12-23

One bounded public-trial window (`run-indexer-627`, identity `2ec1012d`,
unchanged committed trial file with an uncommitted overlay and the
outside-git seed) opened the Plan 589 gate at 16:37:09Z with TCP/UDP 17654
forwarded. Across the window's trial sends, the bounded
gateway-boundary probe recorded 8 attempts on 8 lease gateway prefixes:
six had no validated gateway RouterInfo in the local store
(`gateway_router_info_missing`), and two (`f0beb2e9`, `f82a0981`) requested
one bounded dial, established an NTCP2 link, had the canonical
`TunnelGateway` envelope accepted locally and reached the 60-second
reply deadline with no inbound SYN-ACK. Six prefixes classify (a), the
aggregate snapshot classifies (c) `no_inbound_syn_ack`, and no prefix
recorded (b) or the positive `remote_obep_leg` row. All 25 in-budget
trial Streaming sends were on `ntcp2` (1 refused with `NoActiveSession`)
and `page_retrieved=0`: the `i2p-projekt.i2p` page SYN on `ntcp2` at
16:37:10Z received no SYN-ACK before its deadline, and the `notbob.i2p`
page SYN at 16:40:10Z received its SYN-ACK at 16:40:40Z but the fetch
was cancelled at shutdown. Shutdown was clean at 16:55:18Z with
`integration_store_count=303`, the identity mtime was unchanged, and
TCP/UDP 17654 was free. The sanitized record is
`ntcp2-gateway-boundary-2026-12-23.txt`, accepted by
`scripts/check-public-join-gateway-boundary-evidence.sh`. It carries no
URL, full hash, host body, seed, address, or key; it is not an
advertisement and not a support-inventory entry.

## Return-path boundary observation on 2026-12-24

One bounded public-trial window (`run-indexer-628`, identity `2ec1012d`,
unchanged committed trial file with the same uncommitted overlay as window 627
and the outside-git seed) opened the Plan 589 gate at 08:08:25Z with TCP/UDP
17654 forwarded. The return-path boundary counters recorded 689 inbound
messages considered (116 accepted `TunnelData` outcomes, 117 recovered garlic
messages, 390 unknown-tunnel errors), 91 authenticated
streaming packets and one accepted SYN-ACK on the `notbob` destination prefix
(`6e27989e`), and no SYN-ACK on `i2p-projekt` (`a0ce38ce`, which reached its
fetch deadline with 0 inbound arrivals). The one bounded own-inbound-tunnel
echo attempt used an established NTCP2 link (`echo_dial_requested=0`,
`echo_link_established=1`) and its delivery was accepted
(`echo_delivery_accepted=1`), but the echoed message did not arrive before
the 180-second reply deadline (`echo_inbound_received=0`,
`echo_reply_deadline_elapsed=1`). All 8 gateway probe attempts ended
`gateway_router_info_missing` (`gateway_delivery_accepted=0`), so the
return-path oracle records `no_ntcp2_link_router_info_missing` with
`oracle_positive=0`: the window did not separate gateway forwarding from
i2pr's return path and is recorded as inconclusive, not as a full-capability
result. All 44 admitted trial Streaming sends were on `ntcp2` (0 refused, 0
`ssu2`) and `page_retrieved=0`. Shutdown was clean at 08:28:34Z with
`integration_store_count=438`, the identity mtime was unchanged, and TCP/UDP
17654 was free. The sanitized record is
`ntcp2-return-path-boundary-2026-12-24.txt`, accepted by
`scripts/check-public-join-return-path-boundary-evidence.sh`. It carries no
URL, full hash, host body, seed, address, or key; it is not an advertisement
and not a support-inventory entry.

## Page-retrieval and echo observation on 2026-12-25

One bounded public-trial window (`run-indexer-629`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as window 628 and
the outside-git seed) opened the Plan 589 gate at 06:19:54Z with TCP/UDP 17654
forwarded. It recorded 0 panic lines after the inbound ECIES ratchet key-trim
fix, 150 authenticated and 150 accepted inbound streaming packets, 60 of 60
admitted trial Streaming sends on `ntcp2` (0 refused, 0 `ssu2`), and the
`notbob` page retrieved at 06:23:21Z (`http_status=200`, `body_bytes=261936`,
`entries=486`, first hop `ntcp2`). The one bounded own-inbound-tunnel echo
attempt returned (`echo_inbound_received=1`, terminal class
`inbound_received`). The `i2p-projekt` page fetch still reached its deadline
with `syn_ack_seen=false` and 0 inbound arrivals; 8 gateway probe attempts
included 6 `gateway_router_info_missing`, one accepted delivery
(`5a1e4c1b`) that reached its reply deadline, and one dial (`29e18529`) that
reached its dial deadline. The return-path oracle records
`no-inbound-with-own-return-path-proven` with `oracle_positive=false`.
Shutdown was clean at 06:37:29Z with `integration_store_count=222`, the
identity mtime unchanged, the committed trial md5 unchanged, and TCP/UDP 17654
free. This is one bounded observation, not full router capability and not an
advertisement; no separate evidence file or new checker was added (the
sanitized facts are recorded in `plans/closure/network-participation/626-status.md`).

## Lease-gateway observation and reply-wait window on 2026-12-25

One bounded public-trial window (`run-indexer-630`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows 628
and 629 and the outside-git seed) opened the Plan 589 gate at 16:20:03Z with
TCP/UDP 17654 forwarded. Three recovered LeaseSet2 stores produced three
gateway summaries and nine per-lease rows: the own trial lease gateway
`de8e5689` was present in the local bootstrap validated RouterInfo store,
while all eight remote lease gateways used by the two trial destinations
(`42795e81`, `56d13a8d`, `aa6bff28` for `a0ce38ce`; `ee851d91`, `00d0affd`,
`68a8024e`, `eea26dd4`, `0bb9f2f1` for `6e27989e`) had
`router_info_present=false`. All 57 admitted trial Streaming sends and all
eight gateway-probe samples carried logged destination prefixes, all 57 sends
were on `ntcp2` (0 refused), and all eight gateway probes ended
`gateway_router_info_missing`. The `notbob` page was retrieved at 16:23:26Z
(`http_status=200`, `body_bytes=173744`, `entries=322`, first hop `ntcp2`)
through gateways whose local RouterInfo was absent, so local-store absence is
not a reachability claim. The `i2p-projekt` page fetch reached its deadline
with `syn_ack_seen=false` and 0 inbound arrivals. The one bounded
own-inbound-tunnel echo attempt linked and had delivery accepted but ended
`echo_reply_deadline_elapsed=1` (`echo_inbound_received=0`), unlike window
629's returned echo. The window recorded 0 panic lines, 163 authenticated
and accepted inbound streaming packets, 61 `ecies_authentication` garlic
rejections, and the return-path oracle `no_ntcp2_link_router_info_missing`
with `oracle_positive=false`. Shutdown was clean at 16:33:34Z with
`integration_store_count=317`, identity mtime unchanged, committed trial md5
unchanged and TCP/UDP 17654 free. This is one bounded observation, not full
router capability and not an advertisement; no separate evidence file or new
checker was added (the sanitized facts are recorded in
`plans/closure/network-participation/627-status.md`).

## Lease-gateway RouterInfo resolution window on 2026-12-26

One bounded public-trial window (`run-indexer-631`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows 628
and 629 and the outside-git seed) opened the Plan 589 gate at 22:26:33Z with
TCP/UDP 17654 forwarded. Six gateway-probe samples used six distinct gateway
prefixes (the prefixes used by the 19 admitted trial Streaming sends). Each
requested one bounded targeted RouterInfo lookup: 6 requested, 0 refused, 6
resolved (attempt 1 each, 499–3891 ms), 0 wait-expired, with no
`gateway_router_info_missing` terminal. Five of six probes established an
NTCP2 link and had canonical `TunnelGateway` delivery accepted; one
(`a50b9427`) reached its 30-second dial deadline without a link. All five
accepted deliveries reached the 180-second probe reply wait with no
same-destination inbound SYN-ACK (`probe_reply_proven=0`,
`probe_reply_unproven_deadline=5`, `gateway_inbound_ack_seen=0`); two
other-destination and three pre-delivery SYN-ACKs were ignored as designed.
The gateway-boundary oracle records `no_inbound_syn_ack`. The `notbob` page
was retrieved at 22:29:38Z (`http_status=200`, `body_bytes=24223`,
`entries=45`, first hop `ntcp2`), and `i2p-projekt` reached its deadline with
`syn_ack_seen=false` and 0 inbound arrivals. The own-inbound-tunnel echo
returned (`echo_inbound_received=1`). The return-path oracle records
`no-inbound-with-own-return-path-proven` with `oracle_positive=false`.
Nineteen of 19 admitted trial Streaming sends were attributed and on
`ntcp2` (0 refused); 3 gateway summaries and 11 per-lease rows recorded the
own lease gateway present and all ten remote lease rows (nine unique remote
gateway prefixes) `router_info_present=false` at ingest. The window recorded
0 panic lines, 0 validation rejections, 27 authenticated and accepted inbound
streaming packets and 0 garlic rejections. Shutdown was clean at 22:43:17Z
with `integration_store_count=344`, identity mtime unchanged, committed trial
md5 unchanged and TCP/UDP 17654 free. This is one bounded observation, not
full router capability and not an advertisement; no separate evidence file or
new checker was added (the sanitized facts are recorded in
`plans/closure/network-participation/628-status.md`).

## SYN-only gateway-probe window on 2026-12-27

One bounded public-trial window (`run-indexer-632`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows 628,
629 and 631 and the outside-git seed) opened the Plan 589 gate at 01:43:41Z
with TCP/UDP 17654 forwarded. Five gateway-probe samples were captured, all
`send_kind=Syn` (the window admitted 10 `Syn`, 29 `Ack` and 1 `Data` trial
Streaming send; the non-SYN sends produced no sample, and 40/40 admitted sends
were attributed and on `ntcp2`). Three sampled gateways lacked a local
RouterInfo and each requested one bounded targeted lookup: 3 requested, 0
refused, 3 resolved (attempt 1 each, 1086–1643 ms), 0 wait-expired; the other
two sampled gateways already had a local validated record. All five probes
requested dial, established an NTCP2 link and had canonical `TunnelGateway`
delivery accepted; all five reached the 180-second probe reply wait with no
new same-destination SYN-ACK (`probe_reply_proven=0`,
`probe_reply_unproven_deadline=5`, `gateway_inbound_ack_seen=0`), while four
other-destination and one pre-delivery SYN-ACKs were ignored as designed; the
window's one accepted streaming SYN-ACK was the `notbob` page SYN-ACK at
01:46:46Z, recorded pre-delivery. The gateway-boundary oracle records
`no_inbound_syn_ack`. The `notbob` page was retrieved at 01:46:54Z
(`http_status=200`, `body_bytes=180055`, `entries=334`, first hop `ntcp2`),
and `i2p-projekt` reached its deadline with `syn_ack_seen=false` and 0
inbound arrivals. The own-inbound-tunnel echo reached its reply deadline
without returning (`echo_inbound_received=0`, `echo_reply_deadline_elapsed=1`).
The return-path oracle records `inbound-rejected-ecies_authentication` with
`oracle_positive=false`; the window recorded 90 `ecies_authentication` inbound
garlic rejections (`garlic_authenticated=123`, `streaming_packets_accepted=123`).
Three gateway summaries and twelve per-lease rows were recorded, and five
remote lease-gateway prefixes were unsampled because no admitted SYN send
used them (three carried only Data/Ack). The window recorded 0 panic lines, 0
validation rejections, 0 `ERROR` lines and 3 `WARN` lines. Shutdown was clean
at 02:00:03Z with `integration_store_count=551`, identity mtime unchanged,
committed trial md5 unchanged and TCP/UDP 17654 free. This is one bounded
observation, not full router capability and not an advertisement; no separate
evidence file or new checker was added (the sanitized facts are recorded in
`plans/closure/network-participation/629-status.md`).

## Exact probe attribution and fresh SYN probe window on 2026-12-27

One bounded public-trial window (`run-indexer-633`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows
628–632 and the outside-git seed) opened the Plan 589 gate at 09:46:29Z with
TCP/UDP 17654 forwarded. Seven gateway-probe samples were captured, all
`send_kind=Syn`. Four probes composed a fresh payload at delivery time
(three `form="new-session"`, one `form="existing-session"`, all
`fresh=true`); two (`97104141`, `0bad1ad2`) refused composition with
`pending-handshake headroom exhausted (NoSessionHeadroom)` and ended
`ProbeUnresolved` without delivery; one (`eaeb7a84`) ended
`gateway_router_info_missing` after its RouterInfo wait expired (4 requested,
0 refused, 3 resolved, 1 wait-expired). All four composed probes were
delivered and writer-accepted (`probe_reply_writer_accepted=4`,
`probe_reply_writer_refused=0`, `probe_reply_writer_unobserved=0`), and all
four 180-second reply waits ended unproven (`probe_reply_proven=0`,
`probe_reply_unproven_deadline=4`): the exact partition was 0 matched,
0 other-stream and 0 unidentified, with two other-destination and two
pre-delivery SYN-ACK events ignored and nine same-destination inbound arrivals
during the waits all rejected `ecies_authentication`. The gateway-boundary
oracle records `no_inbound_syn_ack`. The `notbob` page was retrieved at
09:49:53Z (`http_status=200`, `body_bytes=74084`, `entries=137`, first hop
`ntcp2`), and `i2p-projekt` reached its deadline with `syn_ack_seen=false`
and 0 inbound arrivals. The own-inbound-tunnel echo reached its reply deadline
without returning (`echo_inbound_received=0`, `echo_reply_deadline_elapsed=1`).
The return-path oracle records `inbound-rejected-ecies_authentication` with
`oracle_positive=false`; the window recorded 10 garlic `ecies_authentication`
rejections (all for `6e27989e`) while still retrieving the page. Four gateway
summaries and fifteen per-lease rows were recorded. The window recorded
0 panic lines, 0 validation rejections, 0 `ERROR` lines and 1 `WARN` line.
Shutdown was clean at 10:03:03Z with `integration_store_count=727`, identity
mtime unchanged, committed trial md5 unchanged and TCP/UDP 17654 free. This is
one bounded observation, not full router capability and not an advertisement;
no separate evidence file or new checker was added (the sanitized facts are
recorded in `plans/closure/network-participation/630-status.md`).

## Inbound ECIES rejection form, probe headroom expiry and shutdown garlic accounting window on 2026-12-27

One bounded public-trial window (`run-indexer-634`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows
628–633 and the outside-git seed) opened the Plan 589 gate at 16:41:46Z with
TCP/UDP 17654 forwarded. Four gateway-probe samples were captured, all
`send_kind=Syn` (`9b91aebd`, `053879c2`, `319dca4a`, `b8abbda1`); all four
RouterInfo lookups resolved on attempt 1 (0 refused, 0 wait-expired). Three
probes (`9b91aebd`, `053879c2`, `319dca4a`, destination `a0ce38ce`) composed a
fresh payload at delivery time (all `form="new-session"`, `fresh=true`), with
0 composition refusals and 0 `NoSessionHeadroom` refusals; all three were
delivered and writer-accepted (`probe_reply_writer_accepted=3`,
`probe_reply_writer_refused=0`, `probe_reply_writer_unobserved=0`) and all
three 180-second reply waits ended unproven (`probe_reply_proven=0`,
`probe_reply_unproven_deadline=3`, partition 0 matched / 0 other-stream /
0 unidentified; two other-destination SYN-ACKs ignored; 0 same-destination
inbound arrivals during the waits). The fourth probe (`b8abbda1`,
destination `6e27989e`) ended `gateway_dial_deadline_elapsed=1`. The
gateway-boundary oracle records `no_inbound_syn_ack`. The `notbob` page was
retrieved at 16:44:55Z (`http_status=200`, `body_bytes=156499`, `entries=290`,
first hop `ntcp2`), and `i2p-projekt` reached its deadline at 16:44:45Z with
`syn_ack_seen=false`, `response_bytes=0` and 0 inbound arrivals. The
own-inbound-tunnel echo reached its reply deadline without returning
(`echo_inbound_received=0`, `echo_reply_deadline_elapsed=1`).

Inbound garlic accounting: 96 dispatch reports (88 authenticated, 8 rejected)
plus 14 queue-full plus 8 discarded before dispatch at shutdown equals the
118 recovered messages (`garlic_recovered=118`,
`garlic_dispatch_unavailable=0`, `garlic_dispatch_refused=0`). All 8
`ecies_authentication` rejections were classified `new-session-candidate`
form (`garlic_rejected_form_candidate_new_session=8`, the other two forms 0,
`garlic_rejected_ecies_authentication=8`, the other 18 rejection classes 0);
0 rejection occurred during the three `a0ce38ce` probe reply waits
(`probe_reply_rejected_ecies_authentication=0`). The return-path oracle
records `own-gateway-control-unproven-with-trial-return` with
`oracle_positive=false`. Three lease-gateway summaries and nine per-lease rows
were recorded. The window recorded 0 panic lines, 0 validation rejections,
0 `ERROR` lines and 1 `WARN` line. Shutdown was clean at 16:55:28Z with
`integration_store_count=761`, identity mtime unchanged, committed trial md5
unchanged and TCP/UDP 17654 free. This is one bounded observation, not full
router capability and not an advertisement; no separate evidence file or new
checker was added (the sanitized facts are recorded in
`plans/closure/network-participation/631-status.md`).


## Inbound ECIES rejection tag provenance window on 2026-12-28

One bounded public-trial window (`run-indexer-635`, identity `2ec1012d`,
unchanged committed trial file, the same uncommitted overlay as windows
628–634 and the outside-git seed) opened the Plan 589 gate at 23:16:41Z with
TCP/UDP 17654 forwarded. Five gateway-probe samples were captured, all
`send_kind=Syn` (`679d246f`, `7f76b940`, `f82a6361`, `5a1e4c1b` on destination
`a0ce38ce`; `19a3b528` on destination `6e27989e`). Four RouterInfo lookups
were requested (0 refused, 3 resolved, 1 wait-expired on `5a1e4c1b`), and one
probe ended `gateway_router_info_missing=1`. Four fresh payloads were composed
at delivery time (all `form="new-session"`, `fresh=true`), with 0 composition
refusals and 0 `NoSessionHeadroom` refusals; all four were delivered and
writer-accepted (`probe_reply_writer_accepted=4`, `probe_reply_writer_refused=0`,
`probe_reply_writer_unobserved=0`) and all four 180-second reply waits ended
unproven (`probe_reply_proven=0`, `probe_reply_unproven_deadline=4`, 0 matched,
1 same-destination SYN-ACK from another stream, 0 unidentified; 0
other-destination and 0 pre-delivery SYN-ACKs ignored). The gateway oracle
records `no_inbound_syn_ack`. The `notbob` page was retrieved at 23:19:48Z
(`http_status=200`, `body_bytes=251660`, `entries=467`, first hop `ntcp2`),
and `i2p-projekt` reached its deadline at 23:19:41Z with `syn_ack_seen=false`,
`response_bytes=0` and 0 inbound arrivals. The own-inbound echo returned
(`echo_inbound_received=1`, `echo_terminal_total=1`), after not returning in
windows 632–634.

Inbound garlic: 227 dispatch reports (179 authenticated, 48 rejected) plus 17
queue-full plus 8 discarded before dispatch plus 0 unavailable plus 0 refused
equals 252 dispatch dispositions; the remaining 1 of `garlic_recovered=253`
is the own-inbound echo reply absorbed before the dispatch queue
(`echo_inbound_received=1`). All 48 `ecies_authentication` rejections were
classified `new-session-candidate` on destination `6e27989e` (other two forms
0; other 18 classes 0); local leading 8-byte tag provenance was 1
`pending-reply-accepted` and 47 `unmatched` (the other seven labels 0), and
the aggregate garlic and probe-reply provenance counts (1 + 47 = 48) match the
form and class totals. The probe-reply snapshot recorded 227 same-destination
inbound arrivals and 48 rejections against the active wait. The return-path
oracle records `inbound-rejected-ecies_authentication` with
`oracle_positive=false`. Three lease-gateway summaries and twelve per-lease
rows were recorded. The window recorded 0 panic lines, 0 validation
rejections, 0 `ERROR` lines and 2 `WARN` lines. Shutdown was clean at
23:32:55Z with `integration_store_count=431`, identity mtime unchanged,
committed trial md5 unchanged, overlay md5 unchanged and TCP/UDP 17654 free.
This is one bounded observation, not full router capability and not an
advertisement; no separate evidence file or new checker was added (the
sanitized facts are recorded in `plans/closure/network-participation/632-status.md`).
