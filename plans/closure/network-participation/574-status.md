# Plan 574 closure — demonstrate that the router joined the public network

**Status: passed — `passed-demonstrate-the-router-joined-the-public-network`.** Capability. ADR 0046. One authorized public-trial process on 2026-12-14 held all three join facts together before graceful shutdown: a netdb of 802 public routers with 353 floodfill advertisers, a live SSU2 session to peer `34c158da` taken from that netdb, and one participant DatabaseLookup handed to that session before shutdown. The peer answered with DatabaseStore; that reply is counted and is not a pass condition. The checker accepts the sanitized evidence file and rejects every ADR 0046 non-blocker as a required field. Identity `2ec1012d` stayed unchanged, the committed trial file stayed unchanged, the process shut down cleanly, and TCP and UDP 17654 were freed. Nothing is advertised.

- Plan: `plans/implementation/network-participation/574-demonstrate-that-the-router-joined-the-public-network.md`
- ADR: `docs/adr/0046-joining-is-participation-not-addressability.md`
- Evidence: `docs/operations/public-trial/public-join-membership-2026-12-14.txt`
- Checker: `scripts/check-public-join-membership-evidence.sh`
- Test: `crates/i2pr-daemon/tests/public_join_lane.rs` (`public_join_membership_three_facts`, ignored, environment-gated)
- Identity: `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 802 records and 353 floodfill advertisers at the post-load baseline, 802 records at clean shutdown
- Config: the committed trial file plus an uncommitted overlay that removed only `[transport.ntcp2]`; the committed file is unchanged
- Commit: the commit that adds this record. The run used the working tree's WP1 production fix, overlay, and binary before that commit.

## What the run showed

The run window was 2026-12-14T23:01:25.010883Z to 2026-12-14T23:12:17.293675Z. The
overlay kept SSU2 enabled on the controlled-loopback profile with public bind and
public dial, left both `publish_bound_address` keys false, left `ssu2.advertise`
false, left the floodfill role off, enabled the peer pool and peer test, enabled
the 16 configured reseed anchors, and removed NTCP2 entirely. It changed no other
key and did not edit `docs/operations/public-trial/i2pr.toml`.

```text
2026-12-14T23:01:25.010883Z  INFO i2pr_daemon: router identity loaded router_prefix=2ec1012d
2026-12-14T23:01:37.438592Z  INFO i2pr_daemon::bootstrap: netdb cache loaded from disk cache_loaded_count=802
2026-12-14T23:01:37.447916Z  INFO i2pr_daemon::bootstrap: netdb baseline captured after cache reload and reseed post_load_cache_count=802
2026-12-14T23:01:37.452638Z  INFO i2pr_daemon: bootstrap pipeline completed state=ready-for-network-integration record_count=802 floodfill_advertisers=353 reseed_attempts=0 anchors_configured=16 anchors_verified=16
```

Four outbound SSU2 sessions established at 23:01:37.781844Z, 23:01:48.564665Z,
23:01:49.095398Z, and 23:01:49.212975Z. The peer-pool tick at 23:02:07.478670Z
planned two dials; one failed and the other established at 23:02:16.734077Z. The
same session carried the participant lookup and its reply:

```text
2026-12-14T23:02:16.734077Z  INFO i2pr_runtime::ssu2_runtime: SSU2 outbound dial established a session transition="ssu2_outbound_dial_established"
2026-12-14T23:02:16.734260Z  INFO i2pr_daemon::router_i2np: participant lookup handed to session transport="ssu2" peer_prefix=34c158da message_id=69945840
2026-12-14T23:02:16.734291Z  INFO i2pr_daemon::peer_pool_task: ssu2 peer pool dial outcome outcome=Established
2026-12-14T23:02:16.861193Z  INFO i2pr_runtime::ssu2_runtime: outbound i2np acked transport="ssu2" peer_prefix=34c158da message_id=69945840
2026-12-14T23:02:16.862919Z  INFO i2pr_daemon::router_i2np: participant lookup reply transport="ssu2" peer_prefix=34c158da reply="DatabaseStore"
2026-12-14T23:02:16.869308Z  INFO i2pr_daemon::ssu2_pump: authenticated RouterInfo store applied to bootstrap peer store transport_family="ssu2" inserted=true
```

The driver observed the handoff before requesting shutdown. The sender wrote
`stop-requested.txt` at 23:02:17.289615631Z and sent SIGTERM; the daemon logged:

```text
2026-12-14T23:02:17.291289Z  INFO i2pr_daemon: graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=5
```

The retirement allowance elapsed at 23:12:17.292634Z
(`transport_sessions=4 elapsed_secs=600`). The daemon recorded
`integration_store_count=802` at 23:12:17.293675Z and logged
`router shutdown cleanly`. TCP and UDP 17654 were free afterwards, and the
identity mtime was unchanged. The source of the lookup session was the netdb
peer pool; no floodfill address was hardcoded. The driver status file is:

```text
reason=joined
elapsed_seconds=653
shutdown_clean=1
handoff_count=1
reply_count=1
dial_count=5
```

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| ADR 0046 fact 1 — netdb at or above the sparsity floor | `netdb_routers=802` (floor 50), `netdb_floodfills=353` (floor 5), from the post-load baseline and bootstrap completion at 23:01:37.447916Z and 23:01:37.452638Z |
| ADR 0046 fact 2 — live SSU2 session to a router from that netdb | `session_established=1`; peer-pool `outcome=Established` at 23:02:16.734077Z and 23:02:16.734291Z; peer prefix `34c158da`; SSU2 session selected from the admitted peer pool |
| ADR 0046 fact 3 — ordinary participant I2NP on that session before shutdown | `participant_i2np=DatabaseLookup`, `participant_i2np_before_shutdown=1`; handed to session at 23:02:16.734260Z, 0.557029 s before the graceful shutdown marker at 23:02:17.291289Z |
| Reply is counted and is not a pass condition | `lookup_reply=DatabaseStore` observed at 23:02:16.862919Z; the send alone satisfies fact 3 and the checker accepts `none`, `DatabaseStore`, or `DatabaseSearchReply` |
| Non-blocker — confirmed globally routable address | `confirmed_address_required=0`; not required; `publish_bound_address` stayed false |
| Non-blocker — DatabaseStore of this router's own record | `self_store_required=0`; not required |
| Non-blocker — correlated self-lookup | `correlated_self_lookup_required=0`; not required; R1 is not measured here |
| Non-blocker — DeliveryStatus | `delivery_status_required=0`; not required; no DeliveryStatus was required for the pass |
| Non-blocker — peer-test verdict | `peer_test_required=0`; not required |
| Non-blocker — session remaining after shutdown | `sessions_after_shutdown_required=0`; not required; the clean shutdown remains the end of the run |
| WP1 handoff without publication wait | `hand_participant_lookup` and `select_participant_lookup_target` do not read `record_has_publishable_direct_address` or require `DirectReachabilityConfirmed`; `the_participant_lookup_handoff_ignores_address_publication` passes; with NTCP2 off the peer profile is `Ssu2Only` and the handoff runs on the established SSU2 session |
| WP2 checker accepts the three facts and rejects inverted non-blockers | `check-public-join-membership-evidence.sh` accepts the evidence and its `--self-test` rejects each required=1 inversion, wrong tier, ungated file, wrong I2NP, low floors, bad prefix, bad reply, caps and URL/raw-hash leaks |
| WP3 live run on the public-trial config before shutdown requested | one process, overlay removing only `[transport.ntcp2]`, committed trial file unchanged, handoff before SIGTERM, clean shutdown at 23:12:17.293675Z |
| Identity and shutdown posture | `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged; `shutdown_clean=1`; ports free after exit |
| No advertisement | no `caps=f`, `router.version` stays `0.9.62`, `ssu2.advertise=false`, floodfill off, no new default or key, no support entry; `local_caps_f=0` |
| R1 and R2-public not measured | Plans 571 and 572 stay blocked with their historical closures untouched; this evidence is a join file, not an R1 or R2-public file |
| No second router or reference router | one i2pr process on the trial data directory; no reference router or fixture peer launched |

## Verification

Local, this working tree, 2026-12-14. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan. The live run used the committed trial file
plus the uncommitted overlay at
`/home/sugarwookie/.local/share/i2pr-public-trial/run-membership-574/i2pr-overlay.toml`.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-membership-evidence.sh docs/operations/public-trial/public-join-membership-2026-12-14.txt` | exit 0, `public-join-membership evidence: ok` |
| `bash scripts/check-public-join-membership-evidence.sh --self-test` | exit 0, `public-join-membership evidence: self-test ok` |
| `I2PR_PUBLIC_JOIN_MEMBERSHIP_CONFIG=.../run-membership-574/i2pr-overlay.toml I2PR_PUBLIC_JOIN_MEMBERSHIP_EVIDENCE=.../public-join-membership-2026-12-14.txt cargo test --locked -p i2pr-daemon --test public_join_lane public_join_membership_three_facts -- --ignored --exact --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --test public_join_membership_boundary -- --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --test public_join_lane -- --test-threads=1` | exit 0, 3 passed, 3 ignored |
| `cargo test --locked -p i2pr-daemon --test peer_pool -- --test-threads=1` | exit 0, 17 passed |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0, `Global plan-number ownership check passed.` |
| `python3 scripts/check-adr-number-uniqueness.py` | exit 0, `ADR-number ownership check passed.` |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, `check-plan-registry-drift: ok (435 plan rows; support surfaces 144: 0 advertised, 135 not advertised, 9 unmarked)` |

## Compatibility

No config migration, no new key, no wire change, no dependency change, and no
new listener or task. The committed trial file is byte-identical. On-disk netdb
and identity in the trial data directory stayed in place. Historical closures
571, 572, and 573 are untouched.

## Unblock audit

Plan 574 closes passed at `passed-demonstrate-the-router-joined-the-public-network`;
it is not a capability advertisement and does not unblock R1, R2-public, Plans
493 or 494, or Plan 598's firewalled-host prerequisite. Plans 571 and 572 remain
blocked at their recorded measurements; Plan 577 remains blocked at
`peer-test-not-confirmed`; Plan 574's join record is now present for any plan
that names it as a prerequisite. Plan 587 and Plan 603 stay their own windows and
are not changed by this record. Nothing is advertised.

## What this plan does not claim

No R1 correlated self-lookup, no R2-public DeliveryStatus, no confirmed globally
routable address, no peer-test verdict, no self-store as a pass fact, no
floodfill role, no `caps=f`, and no post-shutdown session requirement. The
DatabaseStore reply is recorded as a non-gating observation, not a pass
condition. The run used SSU2 with NTCP2 off; it does not claim NTCP2 membership
or any protocol support beyond the existing router version and support
inventory.
