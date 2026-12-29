# Plan 589 closure — the router integrates before a live window

**Status: closed — `passed-the-router-integrates-before-a-live-window`.** Capability. Two processes, one data directory, one `router.identity`. The second start reloaded the cache the first start left on disk. Exploratory tunnels stayed up, and 59 floodfill RouterInfos were stored that were not in the post-load snapshot. Nothing is advertised.

- Plan: `plans/implementation/network-participation/589-the-router-integrates-before-a-live-window.md`
- Evidence: `docs/operations/public-trial/ntcp2-integration-2026-12-11.txt`
- Identity: `2ec1012d`
- Data directory: the public-trial directory on this workstation
- Commit: the commit that adds this record. The commands below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| The same router identity across two processes | Evidence `router_prefix=2ec1012d` on both starts. The driver refused a mismatched prefix. |
| The second process reloads the cache | `cache_reloaded=1`, `post_load_first=185`, `post_load_second=285`. The second post-load count is greater than the first. |
| Exploratory tunnels stay up | `exploratory_tunnel=1`. The passing run installed a pair, and an earlier run of the same tree logged `exploratory tunnel expired` followed by a new install. |
| At least 3 new floodfills, baseline excluded | `new_floodfills=59`, `baseline_excluded=1`. The counter ignores hashes present at the post-load snapshot. |
| Exploration stays off in the committed trial file | `exploration_default=0`. The overlay that turned exploration on is not the committed trial file. |
| No floodfill advertisement, no published LAN host, no second router | `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0` |
| Both processes shut down cleanly | `shutdown=1`. The driver requires `router shutdown cleanly` before the second start and again after it. |

## Causal attempts

The passing run is the third window on this data directory. The first two stops are recorded here and were not left as the close.

1. A window that ended `exploration-not-growing` with tunnels installed once and zero new floodfills. The exploratory pair's lifetime is 10 minutes. The pool treated the expired pair as still satisfying it, so no replacement was built and discovery went idle. The coordinator now retires an expired pair and drops its data-plane roles, and the transport tick drives discovery about once a second. `an_expired_exploratory_pair_leaves_the_pool` covers the retirement.
2. The next window, 2026-12-11 19:53Z–20:18Z, printed `FAILED: exploration-not-growing elapsed=902s tunnels=4 new_floodfills=0`. Tunnels were rebuilt and RouterInfo stores came back. None of those stores advertised floodfill. An exploratory `DatabaseLookup` (wire type 3) is answered with non-floodfill hashes. The floodfill hashes are the peers a RouterInfo search reply names, and that path used them only as the next hop. `follow_routerinfo_referral` now queues a named peer the store does not already hold. `a_routerinfo_referral_asks_the_next_named_peer` covers that queue.

The passing window started at 2026-12-11 20:19:17Z and the driver printed `DONE: integration starts=2 router_prefix=2ec1012d new_floodfills=59 post_load_first=185 post_load_second=285 prefixes=60` at 20:40:08Z.

## Verification

Local, this working tree, 2026-12-11. Not CI. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib integration_snapshot -- --test-threads=1` | exit 0, 3 passed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_live a_routerinfo_referral_asks_the_next_named_peer -- --test-threads=1` | exit 0, 1 passed |
| `bash scripts/check-public-join-integration-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-integration-evidence.sh docs/operations/public-trial/ntcp2-integration-2026-12-11.txt` | exit 0 |
| `python3 scripts/check-comment-hygiene.py` | exit 0, earlier in this same tree after the referral change |

The live driver is `run-integration-589.sh` against `/tmp/i2pr-integration-589.toml`. That overlay sets `netdb.exploration_enabled`. The committed trial file does not.

## Compatibility

No wire change. A process whose exploration switch is off does not send the exploratory lookup. The committed trial file is unchanged.

## Security

`caps=f` stays off. `router.version` stays `0.9.62`. The published host is the declared external address. The evidence checker rejects a LAN token, a full router hash, a single start, and a growth count that includes the baseline. No second router was started.

## Unblock audit

Plan 587 listed Plan 589 as its remaining hard dependency. Plan 591 had already passed. Plan 587 is ready. Its own window still waits until that process has loaded this identity, reloaded the cache, installed an exploratory tunnel, and holds at least 3 floodfills outside the post-load snapshot. Transit stays off for that window.

Plan 592 listed Plans 584, 589, and 590. All three are passed. Plan 592 is ready. Plan 588 stays blocked at `blocked-no-unsolicited-build`. Plan 592 does not repeat that window. Its clock starts only after the integration gate, on a record that carries the bandwidth letter.

Plan 435 stays blocked. Nothing is advertised.

## What this plan does not claim

An indexer page was not retrieved. No unsolicited transit build was accepted. The 59 floodfills are records stored after the post-load snapshot of the passing start. They are not a claim that this router is a floodfill, and they are not a support advertisement.

## Findings

None at critical or high. Low: the evidence file lists 60 `floodfill_prefix` values and `new_floodfills=59`. The extra value, `29eb2e52`, is the publication target logged by the publication task. It is not a row from `new floodfill RouterInfo stored`. The checker requires both the count and the prefix list to be at least 3. It does not require the two numbers to be equal. The implementation lands with this record.
