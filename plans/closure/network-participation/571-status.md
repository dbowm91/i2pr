# Plan 571 closure — one SSU2 session to a public floodfill

**Status: blocked — `blocked-session-not-measured`.** Capability. ADR 0043 R1 was not measured. Plan 570 is closed. This close does not unblock Plan 572.

- Plan: `plans/implementation/network-participation/571-one-ssu2-session-to-a-public-floodfill.md`
- Commits: none. The work is uncommitted in the working tree at `HEAD 4b39b5f9`.

## Stage

`session-not-measured`.

This process has no operator-authorized public egress. The private LAN is not R1. The ignored test fails when `I2PR_PUBLIC_JOIN_R1_CONFIG` or `I2PR_PUBLIC_JOIN_R1_EVIDENCE` is unset, which is what an explicit `--ignored --exact` run did here: it panicked with `missing required env I2PR_PUBLIC_JOIN_R1_CONFIG` and exited 101. It did not skip and it did not succeed.

After a config that passes the preflight, the same test stops at `session-not-measured` and does not open a session. That stop is deliberate. The plan does not authorize a production change in advance, and no source defect was isolated, because no public floodfill was contacted. No evidence file was written. Routine CI does not send this traffic: the test is `#[ignore]`.

## What landed

- `crates/i2pr-daemon/tests/public_join_lane.rs`: ordinary preflight, plus `public_join_r1_one_session_to_a_public_floodfill` behind `#[ignore]`. The preflight requires SSU2 enabled, `controlled_loopback`, `public_dial`, reseed and netdb enabled, and refuses `public_bind` and `publish_bound_address`. `public_dial` on `private_lan_qualification` is still a parse error.
- `scripts/check-public-join-r1-evidence.sh`: accepts one sanitized R1 file (`tier=R1`, `ignore_gate=1`, `session_established=1`, `lookup_correlated=1`, a `DatabaseStore` or `DatabaseSearchReply`, an 8-hex peer-hash prefix, at least two reseed sources, `local_caps_f=0`). It rejects a missing session, a missing correlation, a URL, a full hash, `caps=f`, and a file that was not produced under the ignore gate. No arguments exits 2. `--self-test` does not read a live file and does not contact the network.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Ordinary run skips the ignored test | `cargo test -p i2pr-daemon --test public_join_lane`: 2 passed, 2 ignored |
| Missing environment fails | `--ignored --exact public_join_r1_one_session_to_a_public_floodfill` exited 101 |
| Checker self-test | `bash scripts/check-public-join-r1-evidence.sh --self-test` printed `self-test ok` |
| One SSU2 session and one correlated RouterInfo lookup | not measured |
| Local record carries no `f` | not measured; the checker rejects `local_caps_f=1` |
| Routine CI sent no public traffic | the ignored test was not part of the ordinary run |

## Unblock audit

Plan 572 lists Plan 571 as a hard dependency. This record is blocked, so Plan 572 stays blocked. Plans 433 and 493 stay blocked. Nothing in this close is a pass those plans can consume.

## What this plan does not claim

No session was established. No DatabaseLookup was sent. No reseed URL was fetched. `router.version` stays `0.9.62`. NTCP2 stays off. `caps=f` was not set. ADR 0043 was not edited.

## Findings

The missing measurement is the blocker, not a defect with a source owner in this tree. No critical, high, or medium source defect was found, because the dial and lookup paths were not exercised against a public peer.
