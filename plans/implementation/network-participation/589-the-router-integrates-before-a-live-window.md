# Plan 589 — the router integrates before a live window

**Status:** passed. Closure: `plans/closure/network-participation/589-status.md`.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-11.
**Depends on:** Plans 570 and 585 passed. The identity file and the RouterInfo cache already have owners. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** Public I2P. This plan measures one process becoming a persistent participant the way a stock router does. It does not retrieve an indexer page and it does not accept transit.

## 1. Objective

One data directory keeps the same router identity across two processes. The second process reloads the RouterInfo cache the first process left on disk. With exploration on, exploratory tunnels stay up and the cache gains floodfill RouterInfos that were not in the cache at the end of load. The run stops early when that machinery is idle. It does not sit up waiting for an application result this plan does not measure.

## 2. Why ready

`router.identity` is the only router identity file (`IDENTITY_FILE_NAME`). Bootstrap loads the persisted RouterInfo cache through `ByteCache` before it reseeds. `netdb.exploration_enabled` gates exploratory `DatabaseLookup` type 3, addressed to the closest verified floodfill for a fresh search key, and a later tick resolves the hashes that reply names. Plan 585 already installed one exploratory tunnel whose first hop was NTCP2. The committed trial file still leaves exploration off.

A stock i2pd or Java I2P router does not treat the first half hour as a verdict. It reloads one identity and one netdb, builds exploratory tunnels, and keeps asking floodfills until the store grows past the reseed. Peer profiles and hop selection settle after that, often well after 30 minutes. Plans 587 and 588 judged application facts on processes that had not shown this. Those facts stay with those plans.

## 3. Current implementation evidence

The exploratory request exists and is default-off. A search reply names hashes; the following tick can resolve a named peer into a RouterInfo. Nothing in the public-trial evidence records that the loaded identity matched the previous process, that the cache on disk survived shutdown, or that floodfills stored after load were absent from the post-load snapshot. Plan 585's one installed tunnel is not that record.

## 4. Invariants

1. **One identity.** The process loads `router.identity` from the data directory. A second start of that directory logs the same 8-character router prefix. Replacing an existing file with a new identity is `identity-replaced` and a stop.
2. **The cache is reloaded, not only reseeded.** The post-load RouterInfo count is taken before exploration stores anything. The second process's post-load count is at least the first process's count at shutdown. An empty cache after a shutdown that had files is `netdb-not-reloaded`.
3. **Exploration grows the floodfill set.** A new floodfill is a validated RouterInfo, stored after the post-load snapshot, whose hash was not in that snapshot, and whose record advertises floodfill. The pass is at least 3 such hashes. The evidence records the count. One hash is not the pass.
4. **Stop when the machinery is idle.** At 5 minutes, no installed exploratory tunnel, or no authenticated session to a public peer, or exploration enabled with no exploratory lookup sent, is `not-integrating`. Stop. At 15 minutes, tunnels up and zero new floodfills is `exploration-not-growing`. Stop. If the count is still increasing at 15 minutes and is still under 3, continue until 3 or until 30 minutes, whichever is first. Under 3 at 30 minutes is `exploration-slow` and a blocked close. Do not keep the process up past that.
5. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. The NAT bind is not published. Exploration stays default-off in the committed trial file. The overlay for this run turns it on. Transit stays off. No second router.

## 5. Scope

### 5.1 In scope

- Log the router prefix at load, the post-load cache count, each exploratory lookup, each newly stored floodfill prefix, and the installed exploratory tunnel count.
- A checker and a sanitized evidence file.
- Two processes on one data directory: grow, shut down clean, start again, and show the same prefix and a reloaded cache.

### 5.2 Out of scope

- The indexer page. Plan 587.
- Transit participation. Plan 592.
- Publishing a bandwidth letter. Plan 590.
- Changing how many exploratory tunnels the pool wants, except where the run cannot install the tunnels it already knows how to build.

### 5.3 Explicitly refused

- A fresh identity when `router.identity` is already present.
- Counting reseeded floodfills as exploration growth.
- Holding the process open after `not-integrating` or `exploration-not-growing` in case a later hour improves the count.
- Starting i2pd, Java I2P, or a second i2pr.

## 6. Required production changes

The owners already load the identity, load the cache, send the exploratory lookup, and store a resolved RouterInfo. This plan adds the snapshot and the log lines that make the three facts checkable, and it persists an explored RouterInfo into the same cache bootstrap will load next time if that write is missing today. No new crate and no new dependency.

## 7. Work packages

1. **WP1 — the snapshot.** Post-load hashes are the baseline. A store after that, of a floodfill not in the baseline, increments the growth count.
2. **WP2 — the logs.** Prefix, post-load count, exploratory lookup sent, new floodfill prefix, tunnel count. An 8-character prefix only.
3. **WP3 — the checker.** Requires two starts, one prefix, `cache_reloaded=1`, `new_floodfills` at least 3, `exploratory_tunnel=1`, `exploration_default=0`, and the posture bits below. Rejects a single start, a changed prefix, and a count that includes the baseline.
4. **WP4 — one run.** Exploration on in the overlay. The early stops in §4 are enforced by the operator from the log, not by leaving the process up.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** `identity-replaced`, `netdb-not-reloaded`, `not-integrating`, `exploration-not-growing`, and `exploration-slow` are blocked closes of that kind. None of them is a reason to start another router.

**Cancellation.** SIGTERM is the normal end after the second start has reloaded the cache. A floodfill stored after that signal does not count.

**Restart.** Two processes, one data directory, one identity file. The second start is the reload proof, not a new attempt with a new identity.

**Contention.** Exploration and the existing tunnel pool share the process. This plan does not add a second exploration loop.

## 9. Compatibility and migration

No wire change. An empty overlay preserves today's trial, which does not explore. The committed trial file does not turn exploration on.

## 10. Required tests

- A second load of one identity file yields the same router hash.
- A RouterInfo written to the cache is present on the next load, and a hash in the post-load snapshot does not increment the growth count.
- The checker rejects one start, two prefixes, a zero growth count, and a LAN token.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib integration_snapshot -- --test-threads=1
bash scripts/check-public-join-integration-evidence.sh --self-test
```

The live command is the public trial file plus an uncommitted overlay with `netdb.exploration_enabled` set. Two processes, one data directory.

## 12. Documentation

The trial README states that a live indexer or transit window waits until this plan's facts hold in that same data directory, and that an idle exploration is a stop rather than a longer timer. The tooling inventory gains the checker row. No inventory advertisement.

## 13. Acceptance criteria

`tier=ntcp2-integration`, `starts=2`, `router_prefix` one 8-character lowercase hex prefix on both starts, `cache_reloaded=1`, `new_floodfills` at least 3, `exploratory_tunnel=1`, `exploration_default=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0`, `shutdown=1`.

## 14. Stop conditions

- `router.identity` is replaced or deleted to obtain a new prefix.
- The reseed set is counted as `new_floodfills`.
- The process is left up after an early-stop condition in §4.
- `caps=f` is set, or a second router is started.
- The committed trial file is changed to leave exploration on.

## 15. Closure evidence required

One sanitized file under `docs/operations/public-trial/`. It carries the counts above and the new floodfill prefixes, each 8 characters. It does not carry a full hash, a RouterInfo, or the cache. A blocked close names which fact was missing.

## 16. Handoff notes

The identity owner is `i2pr-storage` (`router.identity`). The cache owner is `i2pr-netdb-persist`'s loader over `ByteCache`. The exploratory request owner is the discovery spine in `crates/i2pr-daemon/src/lib.rs`. Plan 587 and Plan 592 do not start their own clocks until this plan has passed on the data directory they use. Plan 590 is independent and may be implemented beside this one.
