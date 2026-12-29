# Plan 595 closure — an unsolicited transit tunnel after a store-independent integration gate

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0049.
One 30-minute store-independent gate run on 2026-12-14 with identity
`2ec1012d` loaded its identity and grew its routing table, installed exploratory
tunnels, and sent exploratory lookups, but the loaded-cache baseline was 0 (77
after reseed) against a floor of 500, the first post-baseline routing-table tick
was 25 against a floor of 40, and zero inbound NTCP2 links were promoted against
a floor of 5. Three of six gate facts failed; the driver stopped at the
30-minute budget with `integration-not-established`, no hour started, and no
transit window opened. No pass evidence exists. Plan 602 is the registered
successor for the cache-load and inbound-promotion attribution and one fresh
bounded window. Nothing is advertised.

- Plan: `plans/implementation/network-participation/595-an-unsolicited-transit-tunnel-after-a-store-independent-integration-gate.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file would require the six gate facts and a post-gate
  `build_accepted=1` with `tunnel_data_forwarded=1` on an inbound NTCP2 build.
  No gate held and no hour ran.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with
  `--integration-gate store-independent`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`
- Data directory: the public-trial directory on this workstation, 77 records at
  the second post-load baseline, 311 at shutdown
- Commit: the commit that adds this record. The run used the working tree's
  driver and checker before that commit.

## What the run showed

Baseline line at 2026-12-14T17:43:37.967244Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=0`.
The 30-minute budget ended at 2026-12-14T18:13:37.967244Z.

| Gate fact (section 4.1) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 17:43:29.451928Z; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 0 at 17:43:37.967244Z; reseed accepted 77 / stored 77 at 17:43:39.802325Z; second baseline 77 at 17:43:50.011316Z | failed (77 < 500) |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget; first at 17:43:52.448670Z, last in-budget at 18:03:54.616795Z (8 total after the budget) | held |
| 4. exploratory DatabaseLookup sent at least 60 | 159 inside the budget; first at 17:43:53.311095Z, 60th at 18:01:26.060331Z, last in-budget at 18:13:37.876569Z (219 total) | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first tick at 17:43:50.063365Z `routing_table_len=25`; +5 reached at 17:46:50.040580Z `routing_table_len=32`; maximum in budget 62 at 18:12:51.854087Z | growth held; floor failed (25 < 40) |
| 6. inbound NTCP2 link promotions at least 5 | 0 | failed (0 < 5) |

No gate held at the budget, so the driver's disposition was
`FAILED: integration-not-established` (exit 1). No hour started, no transit
window ran, and no build was accepted or forwarded as this plan's event.

The daemon logged its record refusal at 17:43:50.096652Z:
`the public NTCP2 address could not be built reason=InvalidIdentity`. That
refusal is Plan 592's High finding and belongs to Plan 596's corrective; this
plan claims no letter and does not count the classless record as evidence.

SIGTERM went out after the budget at 18:13:43.317258Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=6`.
The allowance elapsed at 18:23:43.321245Z with `transport_sessions=5 elapsed_secs=600`;
the store recorded `integration_store_count=311` at 18:23:43.349094Z and the
process logged `router shutdown cleanly`. TCP and UDP 17654 were free
afterwards.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Plan 592's closure is authoritative and not edited | unchanged; this record is new |
| 4.1 the six facts hold inside the 30-minute budget | three held (identity, tunnels, lookups); three failed (cache floor, table floor, inbound promotions) |
| Identity was loaded, not minted | loaded prefix `2ec1012d`; identity file mtime unchanged |
| 10-minute exploration-idle stop | not triggered; lookups continued through the budget |
| 4.2 no letter claimed | no `bandwidth_letter` claimed; the record's install refusal is Plan 596's finding |
| 4.3 unsolicited inbound NTCP2 build, one forwarded cell | not observed: the gate did not hold and no hour ran |
| 4.4 one hour after the gate then stop | no hour started; process stopped at the gate budget |
| 4.5 bounded posture: no second router, no bound/LAN publication, `caps=f` refused | one process; committed trial file unchanged; no second router; no advertisement change |
| 4.6 admission after the signal does not count | process stopped after the budget; Plan 597 owns the admission stop |
| Blocked disposition with stop named | `blocked-integration-not-established` |

## Verification

Local, this working tree, 2026-12-14. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan. The live run used the trial file plus an
uncommitted overlay (exploration, routing table, participation, bandwidth) and
`--integration-gate store-independent` on the same data directory.

| Command | Result |
| --- | --- |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0 |
| Lane driver run | `FAILED: integration-not-established`, exit 1 |

The run's raw log is 5,102 lines. The six facts above are counted only inside
the 30-minute budget from the first post-load baseline; lines after the budget
and after the graceful shutdown marker are excluded.

## Unblock audit

Plan 595 closes blocked at `blocked-integration-not-established`; it is not a
pass and claims no transit capability, no inbound NTCP2 build, no forwarded
cell, and no bandwidth letter. Plan 592 stays blocked at
`blocked-exploration-slow` and its closure is not edited. Plan 588 stays blocked
at `blocked-no-unsolicited-build`. Plan 587 stays ready. Plan 574 stays
registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Plans 435,
493, and 494 keep their recorded blockers. Plans 596 and 597 are separate
correctives to Plan 592's findings and do not unblock 595; their status records
are separate.

Plan 602 is the registered successor to this blocked closure. It owns the
source-grounded attribution of the zero cache load and the zero inbound NTCP2
promotions, any proven defect fix with a deterministic regression, a bounded
preceding warm-up only if freshness alone explains the store, and one fresh
store-independent window on the unchanged identity with the same six-fact gate
and no lowered threshold.

## What this plan does not claim

No post-gate inbound NTCP2 build, no forwarded cell, no transit capability, no
bandwidth letter on the live record, no advertisement, and no second router.
Plan 588's 30-minute window stands and is not reused. The run does not prove
the 24-hour RouterInfo freshness rule caused the zero cache load; that
attribution belongs to Plan 602. It also does not attribute the zero inbound
promotions; Plan 602 owns that preflight.
