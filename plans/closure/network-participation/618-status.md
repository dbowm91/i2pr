# Plan 618 closure — correct the integration gate and fresh peer-test precedence

**Status: closed — `passed-public-integration-gate-and-fresh-peer-test-precedence`.** Capability, corrective successor to blocked Plan 613. ADR 0053 (accepted 2026-12-20). One bounded public-trial gate-only window on identity `2ec1012d` and the unchanged committed trial file held all six corrected integration-gate facts, observed a fresh stock-confirmed peer test and `confirmed_external_installed`, and installed the classed dual-transport record with `class_letter=N reachable=true` (the ADR 0050 `R` transition). The run ended with a clean shutdown, 565 stored records, unchanged identity and free TCP/UDP 17654. Plan 613's blocked closure is historical and is not rewritten; Plan 614's prerequisite is now satisfied by this passed closure. Plan 619 is independent and was not claimed here.

- Plan: `plans/implementation/network-participation/618-corrective-integration-gate-and-fresh-peer-test-precedence.md`
- ADR: `docs/adr/0053-fresh-peer-test-confirmation-supersedes-older-contradictions.md`
- Predecessor: `plans/closure/network-participation/613-status.md` (blocked at `blocked-integration-not-established`; unchanged)
- Corrected owners: `tests/integration/network-participation/run-transit-window.sh`, `scripts/check-public-join-transit-ntcp2-evidence.sh`, `crates/i2pr-transport/src/reachability.rs`
- Preserved: Plan 589/595 six-fact thresholds, Plan 591 retry, Plan 597 shutdown admission, Plan 604 classed install/ADR 0050 `R` gate, Plan 612 checked out-of-session send, Plan 615 direct exploratory lookup, Plan 526 live-only `C`
- Evidence: `run-gate-618/evidence.txt` accepted by `bash scripts/check-public-join-transit-ntcp2-evidence.sh` (exit 0, `public-join-transit-ntcp2 evidence: ok`); raw log, overlay and run directory remain uncommitted outside git
- Driver: `tests/integration/network-participation/run-transit-window.sh --integration-gate store-independent --gate-only --creator-public --seconds 2400 --gate-deadline 1800 --startup-deadline 300` on an uncommitted overlay under the public-trial data directory
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after
- Trial file: `docs/operations/public-trial/i2pr.toml` byte-identical before and after; gate overlay kept floodfill, `ssu2.advertise`, both `publish_bound_address` keys, SAM, I2CP, console and service tunnels off
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=565`
- Run directories: `run-warmup-618a` (uncounted warming process) and `run-gate-618` (counted gate-only window) under the public-trial data directory; both uncommitted
- Commit: the commit that adds this record and the Plan 618 code, test, driver/checker and documentation changes. The live run used the built binary from that working tree before the commit.

## What the run showed

### Warming process (uncounted)

One prior process on the same identity and committed config warmed the public-trial store through the ordinary exploration path; its run directory `run-warmup-618a` is not evidence. It reached its target, drained cleanly and left 565 records for the next process. The gate process reloaded those 565 records with no online reseed attempt.

### Counted gate-only window

The gate process loaded identity `2ec1012d` at 2026-12-20T16:49:35.256Z, captured its post-load baseline at 16:49:54.635Z (`post_load_cache_count=565`), and bootstrap completed with `record_count=565 floodfill_advertisers=395 reseed_attempts=0`. The driver printed `gate reached after 789 seconds; the hour starts now` at the held gate; the sanitized evidence records `gate_seconds=785`.

| Gate fact (unchanged Plan 589/595 floors; corrected baseline and sixth fact) | Evidence value | Result |
| --- | --- | --- |
| identity loaded before baseline and file not replaced | `router_prefix=2ec1012d`, mtime unchanged at shutdown | held |
| post-load cache at least 500 | `gate_cache=565` | held |
| exploratory tunnel installs at least 3 | `gate_tunnels=6` | held |
| exploratory DatabaseLookups sent at least 60 | `gate_lookups=150` | held |
| authenticated remote NTCP2 links promoted in either direction at least 5 | `gate_ntcp2_links=67` | held |
| routing table first post-baseline tick at least 40 and maximum at least first+5 | `gate_table_first=48`, `gate_table_max=57` | held |
| six facts inside 1800-second budget | `gate_seconds=785` | held |

The gate-only evidence tier is `tier=ntcp2-integration` with `integration_gate_kind=store-independent`, `integration_gate=1`, `gate_facts=6`, `gate_identity=stable` and `peer_scope=public`. It does not claim a transit build or forwarded cell; the separate Plan 595 transit tier remains unchanged.

### Peer test, reachability and classed `R` install

| Event | Time | Detail |
| --- | --- | --- |
| `three_party_peer_test_started` | 16:50:56.290Z | first attempt, no outcome |
| `three_party_peer_test_started`, `charlie_lookup` deferred, `charlie_record` resolved | 17:00:56.428Z–17:00:57.946Z | stock peer-test exchange |
| `confirmed_external_installed` and `three_party_peer_test_outcome outcome="direct_reachability_confirmed"` | 17:00:58.178Z | fresh stock-confirmed result |
| `reachability_state_changed` to `Reachable` | 17:00:58.426Z | supporting classes `local-configured-bind,validated-path,peer-test-result` |
| second stock confirmation | 17:10:58.178Z | fresh same-family confirmation; path revalidation continued |
| third peer-test attempt deferred then `charlie_lookup_timeout` | 17:20:56.428Z–17:21:06.677Z | neutral refusal; no contradicting outcome and no cutoff move |
| `public_ntcp2_address_installed` | 17:29:00.504Z | `branch="classed"`, `class_letter=N`, `reachable=true` |

The install followed both the stock confirmation and `confirmed_external_installed`, and the gate-only proof predicate matched. The evidence records `peer_test_outcome=direct_reachability_confirmed`, `confirmed_external_installed=1`, `public_ntcp2_install_branch=classed`, `public_ntcp2_install_class=N`, `public_ntcp2_class_install=1`, `public_ntcp2_reachable=1`, `bandwidth_letter=N`, `bandwidth_bottleneck_kib=128`, `bandwidth_share_percent=100`, `participation_default=0`, `local_caps_f=0`, `second_router=0`, `published_lan_host=0` and `shutdown=1`.

The driver observed the proof at 17:29:03Z and requested graceful shutdown. The graceful allowance elapsed at 17:39:02.095Z (`transport_sessions=5 elapsed_secs=600`); the router logged `integration_store_count=565` and `router shutdown cleanly`, the identity mtime was unchanged, TCP and UDP 17654 were free, and no i2pr process remained.

## Causal delta from Plan 613

Plan 613's historical closure records a two-pass bootstrap whose first baseline was 0 before the single bounded reseed (77 after reload), a first routing-table tick of 17, zero inbound NTCP2 promotions and no `R`; its stock-confirmed outcome was followed by an older address-mismatch contradiction that kept reachability `Unreachable`. This run changed three executable facts, not any floor:

1. The driver uses the last post-load baseline before bootstrap completion, so the warm 565-record reload is measured directly against the unchanged 500 floor.
2. The sixth fact counts authenticated remote NTCP2 link promotions in either direction (`gate_ntcp2_links`, 67), removing the circular dependence on inbound dial demand while retaining the separate transit-window inbound build/forward requirement.
3. ADR 0053 makes a fresh same-family `Confirmed` peer-test result supersede only strictly older contradictions and lets the class-3 proof carry `Reachable`; equal or newer contradictions still win conservatively.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| ADR 0053 precedence and conservative rules | `crates/i2pr-transport/src/reachability.rs` implements latest-family confirmation-time supersession; `cargo test --locked -p i2pr-transport --lib reachability` passes 26 tests covering older confirmation superseding older mismatch/firewalled/relay, newer/equal contradiction winning, neutral outcomes not moving the cutoff, cross-family isolation, corroboration floor and expiry | passed |
| Last post-load baseline and either-direction authenticated links | `run-transit-window.sh` parses the last baseline before bootstrap completion, counts `gate_ntcp2_links` from authenticated inbound/outbound NTCP2 promotions, preserves all floors and adds `--gate-only`; self-test passes and the live evidence records `gate_cache=565`, `gate_ntcp2_links=67`, `gate_seconds=785` | passed |
| Checker agrees and rejects missing/false facts | `scripts/check-public-join-transit-ntcp2-evidence.sh` checks the renamed field, six-fact tiers and gate-only proof ordering; self-test passes and the live `evidence.txt` is accepted (`public-join-transit-ntcp2 evidence: ok`, exit 0) | passed |
| Public live gate, stock confirmation and `R` class | One process with one identity on the unchanged trial config: `integration_gate=1`, `gate_facts=6`, `peer_test_outcome=direct_reachability_confirmed`, `confirmed_external_installed=1`, `public_ntcp2_install_branch=classed`, `public_ntcp2_install_class=N`, `public_ntcp2_reachable=1`, `peer_scope=public` | passed |
| Shutdown, identity, ports and sanitized evidence | Clean shutdown at 17:39:02Z with 565 records; identity mtime unchanged; committed trial file unchanged; TCP/UDP 17654 free; no second router; evidence contains only counts, typed reasons, booleans, timestamps and the 8-character prefix | passed |
| Preserved gates and authorities | Plan 604 classed install/`R` gate, Plan 526 `C` live-role rule, Plan 612 checked send, Plan 589/595 thresholds, Plan 591 retry and Plan 597 shutdown admission are unchanged; no wire/codec/result-table change, no new task/timer/socket/dependency/config key/crypto primitive/`unsafe`; `router.version` stays `0.9.62`, `caps=f` absent and `specs/support.toml` advertised count zero | passed |
| Documentation and registry | `docs/operations/public-trial/README.md`, `docs/architecture/tooling.md` and `docs/architecture/i2pr-transport.md` describe the corrected baseline, link fact, gate-only tier and ADR 0053 precedence; registry and roadmap updated; Plan 613 closure untouched | passed |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The live run used the built `target/debug/i2pr` binary from this tree; the run logs, overlay and driver output are uncommitted. The working tree also contained uncommitted Plan 619 trial-destination code that is inert in the gate overlay (no trial destination or addressbook subscriptions enabled).

| Command | Result |
| --- | --- |
| `cargo fmt --all` | exit 0 |
| `cargo test --locked -p i2pr-transport --lib reachability` | exit 0, 26 passed, 0 failed |
| `cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1` | exit 0, 15 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` | exit 0, 13 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib exploratory_build -- --test-threads=1` | exit 0, 29 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0, 45 passed, 0 failed, 1 ignored |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh run-gate-618/evidence.txt` | exit 0, `public-join-transit-ntcp2 evidence: ok` |
| `target/debug/i2pr run --config run-gate-618/i2pr-overlay.toml` under the bounded gate-only driver | gate held with all six facts, fresh stock confirmation and classed `reachable=true` install; clean shutdown, 565 records, identity unchanged, ports free |

## Risks and limitations

- This is one bounded public gate window with a supported external peer set at that time; the gate-only evidence does not claim a transit build, forwarded cell or indexer page retrieval.
- The 17:20:56Z peer-test attempt hit a neutral `charlie_lookup_timeout`; the fresh confirmation at 17:10:58Z remained within the unchanged observation TTL, and no newer contradiction arose before the 17:29:00Z install.
- The first 17:00:58Z confirmation required ADR 0053 to supersede the older warm-run contradiction; a newer contradiction would still select `Unreachable` conservatively.
- ADR 0053 and the gate driver/checker changes do not alter protocol codecs, the peer-test result table, the `R` gate or the public support inventory.

## Plan 614 unblock audit

Plan 618 closed passed with ADR 0053, a fresh stock-confirmed peer test and a classed `reachable=true` install on the public network. This satisfies the corrective prerequisite for Plan 614's truthful `B` publication (Plan 613's historical closure remains blocked and is not rewritten). Plan 614 may now be implemented forward with runtime-authored `B` eligibility and Plan 526's live-only `C`; no `B` was published in this run.
