# Plan 587 closure — a shipped indexer page, retrieved from inside I2P

**Status: blocked — `blocked-not-integrating`.** Capability. ADR 0049.
One valid 2026-12-14 attempt on identity `2ec1012d` stopped at the Plan 589 §4.4 five-minute early stop with `not-integrating`: the identity loaded, the 802-record cache reloaded, NTCP2 and SSU2 sessions were authenticated, and one outbound exploratory tunnel installed at 22:46:36Z, but no inbound exploratory tunnel installed before the stop. Every exploratory DatabaseLookup was refused `no-reply-path` (86 times, zero sent), the integration gate never opened (`integration_gate` absent, `gate_open=0`), and no indexer lookup or page fetch was attempted (`page_retrieved=0`). The first full exploratory pair installed only at 22:52:36Z/22:52:51Z during drain after the stop and SIGTERM; those post-signal tunnels and the 46 post-signal lookups are excluded, and the store still gained zero new floodfills. The run shut down cleanly at 23:01:08Z with the store at 802, identity mtime unchanged, and TCP and UDP 17654 free. The acceptance fact `integration_gate=1` was missing; this is an early integration stop, not `page-not-retrieved`. No source defect was proven in the local gate, driver, or build path; the missing prerequisite is public-peer build responsiveness inside the Plan 589 window. No successor is registered and no identical replay is authorized without a causal delta. Nothing is advertised.

- Plan: `plans/implementation/network-participation/587-a-stream-to-a-destination-already-on-the-network.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file would require `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `entries` at least 1, `body_bytes` at least 1, `first_hop_transport=ntcp2`, an indexer token of `notbob` or `i2p-projekt`, an 8-character destination prefix, and the posture bits. The gate never opened and no indexer page was requested.
- Checker: `scripts/check-public-join-indexer-page-evidence.sh` (self-test passed; not run against a pass file because none exists)
- Identity: `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 802 records and 353 floodfill advertisers at the post-load baseline, 802 records at clean shutdown
- Run: `run-indexer-587c` under `/home/sugarwookie/.local/share/i2pr-public-trial/` (raw log 2,956 lines; clean log 2,956 lines)
- Commit: the commit that adds this record. The run used the working tree's checker, driver, and binary before that commit.

## What the run showed

Attempts `run-indexer-587` and `run-indexer-587b` are discarded as observer/driver faults: the first matched ANSI-coloured log fields, and the second's `sed | grep -q` under `set -o pipefail` produced a SIGPIPE false stop even though its clean log contained tunnel, session, and lookup lines. `run-indexer-587c` was the first valid post-observer-fix attempt and enforces the Plan 589 §4.4 early stop from the process start time.

Startup loaded identity `2ec1012d` at 2026-12-14T22:46:03.283735Z, the cache at 802 at 22:46:15.263363Z, and the post-load baseline at 802 at 22:46:15.273569Z. Bootstrap completed with `record_count=802 floodfill_advertisers=353 anchors_configured=16 anchors_verified=16`. The trial overlay enabled the address book with the two shipped subscription URLs, the seed file outside git, the trial destination, routing table, and exploration; it left floodfill off, both `publish_bound_address` keys false, `ssu2.advertise` false, and transit off. The committed trial file stayed unchanged.

NTCP2 and SSU2 sessions authenticated between 22:46:17Z and 22:46:23Z. The outbound exploratory attempt emitted at 22:46:31.331532Z to peer `1a7bafa5` and installed at 22:46:36.164002Z:

```text
2026-12-14T22:46:36.163454Z  INFO i2pr_daemon::exploratory_build: destination build attempt build_attempt_id=4 direction="outbound" transition="authenticated_reply_matched"
2026-12-14T22:46:36.164002Z  INFO i2pr_daemon::exploratory_build: exploratory tunnel installed tier="ntcp2-exploratory" transport="ntcp2" tunnel_installed=1 exploratory_tunnel_count=1 peer_hash_prefix=1a7bafa5
```

The inbound half toward the same peer was admitted at 22:46:39.469345Z over link `[2]` and never installed. The next three build first-hop emissions were new outbound attempts to peers `042b49f0` at 22:47:40.675501Z, `047218d5` at 22:48:41.581823Z, and `052021cc` at 22:49:42.175016Z; none installed. The coordinator logged `exploratory builds paused after consecutive rejections pause_ms=30000` at 22:50:44.827822Z, and the pause would not lift until 22:51:18.265151Z. Every exploratory DatabaseLookup before the stop was refused:

```text
2026-12-14T22:46:15.370078Z  INFO i2pr_daemon: exploratory DatabaseLookup refused reason="no-reply-path" routing_table_len=55
```

At the five-minute early stop the driver wrote `stop-requested.txt` at 22:51:04.838488499Z with `reason=not-integrating tunnel=1 session=1 lookup=0`, requested SIGTERM, and recorded `gate_open=0 page_retrieved=0`. The daemon's graceful shutdown marker is at 22:51:07.686567Z:

```text
2026-12-14T22:51:07.686567Z  INFO i2pr_daemon: graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=4
```

After that marker, during drain, a build to peer `0ec79a82` was refused at 22:52:28.720212Z, a new outbound to peer `0f142f58` installed at 22:52:36.763962Z, and its inbound half installed at 22:52:51.255988Z. The first exploratory DatabaseLookup send was at 22:52:51.256505Z. Those lines follow the stop request and graceful shutdown marker, so Plan 587 §8 cancellation excludes them; no `indexer integration gate open` line exists and the store gained zero new floodfills in the whole run.

The retirement allowance elapsed at 2026-12-14T23:01:08.153999Z (`transport_sessions=3 elapsed_secs=600`). The daemon recorded `integration_store_count=802` at 23:01:08.158000Z and logged `router shutdown cleanly`. TCP and UDP 17654 were free afterwards and the identity file mtime was unchanged. The driver status file is:

```text
reason=not-integrating tunnel=1 session=1 lookup=0
elapsed_seconds=906
shutdown_clean=1
page_retrieved=0
gate_open=0
```

## Missing acceptance fact and source attribution

- **Missing acceptance fact:** `integration_gate=1` is absent, `gate_open=0`, and `page_retrieved=0`. Under Plan 587 §8 and invariant 6, the five-minute early stop is `not-integrating`, not `page-not-retrieved`. It also does not authorize a local indexer or a clearnet fetch.
- **Source owner and stage:** the gate predicate is `indexer_integration_ready` in `crates/i2pr-daemon/src/ssu2_supervision.rs:93` (inbound and outbound exploratory pool installed, baseline captured, `integration_growth() >= 3`). The exploratory pair and retry path is `crates/i2pr-daemon/src/exploratory_driver.rs` and `crates/i2pr-daemon/src/exploratory_build.rs`; discovery needs an inbound exploratory reply path (`publish_discovery_reply_path` / `no-reply-path`). The missing event is an inbound exploratory tunnel installed and three post-baseline floodfills stored before the Plan 589 five-minute stop.
- **Expected:** an inbound exploratory tunnel plus exploratory DatabaseLookup sends and at least three new floodfill RouterInfos before the first indexer lookup, inside the Plan 589 §4.4 window.
- **Observed:** one outbound exploratory tunnel installed at 22:46:36Z; zero inbound tunnels before the stop; 86 `no-reply-path` refusals and zero lookup sends; zero new floodfills; `not-integrating` at 22:51:04Z. A full pair installed only at 22:52:51Z, 1 minute 47 seconds after the stop request during drain, and the first lookup sent then did not open the gate.
- **Source-fix status:** no source defect was proven in the local gate, exploratory driver, or build path. After unanswered builds the driver marked peers and selected another live NTCP2 peer as designed; the remote public peers did not complete an inbound build inside the five-minute window. The gate predicate and Plan 589 thresholds were not lowered. `run-indexer-587c` is one valid attempt; unchanged topology and source are not retried indefinitely.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Plan 586, 589, and 591 passed and remain unchanged | historical closures untouched; Plan 587's gate code still requires both exploratory directions, reloaded baseline, and growth at least 3 |
| Invariant 1 — shipped subscription list and seed | overlay enabled the address book with the two shipped URLs and the outside-git seed; the book stayed bounded and was not exercised because the gate never opened |
| Invariant 2 — seed is not the page | no page retrieved; seed stayed outside git; committed trial file unchanged |
| Invariant 3 — page through our tunnel | no indexer request was sent; no clearnet socket or proxy used |
| Invariant 4 — one page is enough | not reached |
| Invariant 5 — bounded book | not reached; the indexer page parser tests pass deterministically |
| Invariant 6 — window starts after integration; Plan 589 early stops apply | identity loaded, cache reloaded, baseline captured; outbound exploratory tunnel only; gate never open; five-minute early stop fired with `reason=not-integrating tunnel=1 session=1 lookup=0`; first lookup sent only after the shutdown marker and excluded; no indexer lookup before the gate |
| Invariant 7 — attributable lookup and LeaseSet types | live lookup not reached; WP4 unit tests pass |
| Invariant 8 — dropped tunnel retries | `indexer_page_survives_first_outbound_tunnel_drop` passes; no live stream ran |
| Invariant 9 — finished walk is an answer | not reached; not `page-not-retrieved` |
| Invariant 10 — nothing advertised | committed trial file byte-identical; floodfill off, `ssu2.advertise=false`, `publish_bound_address=false`, no `caps=f`, `router.version` stays `0.9.62`, transit off, no second router, SAM/I2CP/console/service tunnels off |
| Stop conditions | no first lookup before the gate; no local indexer started; no destination hash committed; no hosts file vendored; service-tunnel loopback check untouched; no transit or `caps=f`; no clearnet seed written as a page |
| WP4 tests and checker self-test | `indexer_page` 6 passed, `indexer_seed` 1 passed, `addressbook_subscriptions_require` 1 passed; indexer checker `--self-test` exit 0 |
| Blocked closure names missing fact without local-indexer remedy | `blocked-not-integrating`; missing `integration_gate=1`; no evidence file; no local indexer or clearnet page |

## Verification

Local, this working tree, 2026-12-14. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan. The valid live attempt was one process
using the committed trial file plus the uncommitted overlay at
`/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-587c/i2pr-overlay.toml`;
its driver refused to continue past the Plan 589 early stop.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1` | exit 0, 6 passed |
| `cargo test --locked -p i2pr-daemon --lib indexer_seed -- --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --lib addressbook_subscriptions_require -- --test-threads=1` | exit 0, 1 passed |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| Live driver run `run-indexer-587c` | `reason=not-integrating tunnel=1 session=1 lookup=0`, `gate_open=0`, `page_retrieved=0`, exit 0 with clean shutdown |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0, `Global plan-number ownership check passed.` |
| `python3 scripts/check-adr-number-uniqueness.py` | exit 0, `ADR-number ownership check passed.` |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, `check-plan-registry-drift: ok (435 plan rows; support surfaces 144: 0 advertised, 135 not advertised, 9 unmarked)` |
| `python3 scripts/check-doc-paths.py` | exit 0, `check-doc-paths: every documented repository path exists` |
| `python3 scripts/check-comment-hygiene.py` | exit 0, `comment-hygiene: clean` |

## Unblock audit

Plan 587 closes blocked at `blocked-not-integrating`; it is not a pass and
claims no indexer page, no LeaseSet lookup, no first-hop NTCP2 stream, no
integration gate opening, and no advertisement. Plan 589, Plan 586, and Plan
591 closures are not edited. Plan 574 passed separately as the SSU2 join
record and is not measured here. Plan 592 stays blocked at `exploration-slow`;
Plan 595 and Plan 602 stay blocked at `integration-not-established`; Plan 603
remains the registered fresh transit gate. Plan 577 stays blocked at
`peer-test-not-confirmed`; Plans 598–601 await their external prerequisites;
Plans 571 and 572 stay blocked at their measurements.

No successor plan is registered for Plan 587. The missing prerequisite is
external public-peer completion of the exploratory pair inside the Plan 589
early-stop window and no local source fix is proven. A future successor must
name a source-grounded causal delta in exploratory pair building or reply-path
setup, or a changed external condition, rather than repeat the unchanged run.
The next executable step for this line is the separate Plan 603 fresh
store-independent gate; Plan 587 does not fold into it.

## What this plan does not claim

No retrieved indexer page, no HTTP 200, no hosts entries or body bytes, no
NTCP2-indexer stream, no resolved indexer destination prefix, no classic
LeaseSet completion, no search-reply walk, no `page-not-retrieved` attribution,
no transit, no `caps=f`, and no advertisement. The post-signal pair and lookup
lines are recorded only to explain the retry path and do not count.
