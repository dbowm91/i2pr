# Plan 577 closure — a confirmed peer test publishes the external host

**Status: blocked — `blocked-peer-test-not-confirmed`.** Capability. Public I2P only. The offline address and publication gates are in the tree. The authorized runs did not install `confirmed_external` for `ssu2.external_ipv4`, so the plan does not pass.

- Plan: `plans/implementation/network-participation/577-a-confirmed-peer-test-publishes-the-external-host.md`
- Commits: none. The work is uncommitted in the working tree.

## Stage

`peer-test-not-confirmed`.

The plan requires a confirming SSU2 peer test on the public network to install the trial's declared external host before a DatabaseStore names that host. Offline tests and checker fixtures exercise the gates; they are not the authorized public run. The operator-authorized trials on 2026-12-09 never logged `confirmed_external_installed`. Without that install, the publication path does not satisfy Plan 577, and no sanitized publish evidence file was written (`peer_test_confirmed=1` is mandatory). Another router trial is not authorized by this closure.

## Implementation behavior (from source)

`address_under_test` in `crates/i2pr-daemon/src/peer_test_three_party.rs` chooses what Alice names in the three-party request. When `ssu2.external_ipv4` is set, the request uses `declared_external_peer_test_endpoint()` — that host on `ssu2.port`, not the bound socket. When the key is absent, the request names the bound IPv4 or IPv6 endpoint instead (private-LAN and loopback profiles).

`note_confirmed_external_locked` in `crates/i2pr-runtime/src/ssu2_runtime.rs` is gated on `ssu2.peer_test`. For a `DirectReachabilityConfirmed` outcome with `external_ipv4` configured, it installs `confirmed_external` only when the observed socket equals the declared IPv4 and configured port and the IP is globally routable; it then logs `confirmed_external_installed`. A confirming observation of a different global address logs `confirmed_external_withheld` with reason `observed_address_differs` and does not install. A non-globally-routable (for example LAN) observation does not install. `publish_bound_address` is not consulted on this path. SessionConfirmed's declared-external form is separate and is not this confirmation.

## What landed

- `address_under_test` and three-party driver wiring when `external_ipv4` is set.
- `note_confirmed_external_locked` install, withhold, and firewalled-clear paths for the declared external host.
- `crates/i2pr-daemon/tests/peer_test_address_under_test.rs`: bind vs declared external naming.
- `crates/i2pr-daemon/tests/router_info_publication.rs`: confirmed external host leaves the direct-address wait; LAN host stays behind it.
- `i2pr-runtime` unit tests for matching, differing global, and LAN observations plus firewalled clear.
- `scripts/check-public-join-publish-evidence.sh` with `--self-test`.
- `docs/architecture/tooling.md` already carries a row for `scripts/check-public-join-publish-evidence.sh`: sanitized public-join publish evidence (Plan 577) requiring `peer_scope=public`, `peer_test_confirmed=1`, `published_host_is_external=1`, `published_lan_host=0`, `store_attempted=1`, and an 8-character lowercase `floodfill_prefix`, with rejections for loopback or private-LAN scope, a published LAN host, SessionConfirmed-only fixtures, Plan 576 lookup-reply fixtures without confirmation and store, and related hygiene rules.

## Authorized runs (2026-12-09) — why blocked

These facts are the blocker, not a pass.

- `docs/operations/public-trial/i2pr.toml` sets `external_ipv4` to `96.236.59.180`, `publish_bound_address` to false, and uses the NAT bind path (not publishing the LAN socket as the stored host).
- On the process that started at 00:43:13Z and shut down cleanly at 00:57:32Z, three-party peer test logged `three_party_peer_test_refused` with reason `no_third_peer` at 00:43:13Z and again at 00:44:13Z.
- One `peer_test_probe_started` appeared at 00:43:43Z. That process logged no `confirmed_external_installed` line.
- An earlier process the same night published RouterInfo stores to floodfill prefixes including `20ba3fe7` without `confirmed_external_installed`. SessionConfirmed / `form=declared-external` is not peer-test confirmation. Those stores do not pass Plan 577.
- The operator stopped waiting. No further trial is authorized here.
- No sanitized publish evidence file was created: acceptance requires `peer_test_confirmed=1`, which would be zero for these runs.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Offline request names the declared external host | test: `peer_test_address_under_test` — 2 passed |
| Bind is used when `external_ipv4` is absent | test: same — 2 passed |
| Confirmed external host leaves the publication wait | test: `a_confirmed_external_ssu2_host_leaves_the_direct_address_wait` — ok |
| LAN observation does not leave the publication wait | test: `a_lan_ssu2_host_stays_behind_the_direct_address_wait` — ok |
| Declared-external confirmation install / withhold (runtime) | test: `declared_external_confirmation` — 3 passed; firewalled clear — 1 passed |
| Checker self-test | `bash scripts/check-public-join-publish-evidence.sh --self-test` — `public-join-publish evidence: self-test ok` |
| Live peer test confirms `96.236.59.180` and store names that host | not measured — no `confirmed_external_installed`; plan blocked |
| R1 (Plan 571) | not measured |
| R2-public (Plan 572) | not measured |

Plans 571, 572, and 574 were not closed by this record. Nothing is advertised.

## Verification

Local, this working tree. Not CI. No `i2pr run` was started for this closure.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --test peer_test_address_under_test -- --test-threads=1` | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --test router_info_publication a_confirmed_external_ssu2_host_leaves_the_direct_address_wait -- --test-threads=1` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out` |
| `cargo test --locked -p i2pr-daemon --test router_info_publication a_lan_ssu2_host_stays_behind_the_direct_address_wait -- --test-threads=1` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out` |
| `cargo test --locked -p i2pr-runtime --lib declared_external_confirmation -- --test-threads=1` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 142 filtered out` |
| `cargo test --locked -p i2pr-runtime --lib declared_external_firewalled_clears_a_confirmed_host -- --test-threads=1` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 144 filtered out` |
| `bash scripts/check-public-join-publish-evidence.sh --self-test` | exit 0; `public-join-publish evidence: self-test ok` |

## Unblock audit

No registered plan has Plan 577 as a hard dependency that would become ready if this record were a pass. Plan 574 stays registered. No other plan becomes ready.

## What this plan does not claim

No confirming peer test installed the declared external host on the authorized runs. No publish evidence file satisfies `peer_test_confirmed=1`. DatabaseStore attempts without confirmation do not count. Plan 571's R1 session, Plan 572's DeliveryStatus, and Plan 574's join evidence were not measured. `router.version` stays `0.9.62`. This record does not advertise NTCP2 and does not change the opt-in closed by Plans 578–582. `caps=f` was not set.

## Findings

The missing live confirmation is the blocker, not an isolated source defect in the offline gates. No critical, high, or medium defect was found in the tests run for this closure. The public trial lacked a confirming third peer (`no_third_peer`) and never produced `confirmed_external_installed`.