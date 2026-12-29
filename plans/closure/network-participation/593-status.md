# Plan 593 closure — the closure records and their evidence agree

**Status: closed — `passed-closure-records-and-evidence-agree`.** Infrastructure. The
closed 588–591 records, the registry, the roadmap, and the integration evidence now
state what the tree and the executed replay establish. The 589 reload invariant is
measured by its own comparator on a tracked driver; `new_floodfills` equals the number
of distinct stored prefixes; the publication target is recorded separately. No status
token changed and nothing is advertised.

- Plan: `plans/implementation/network-participation/593-the-closure-records-and-their-evidence-must-agree.md`
- Evidence: `docs/operations/public-trial/ntcp2-integration-2026-12-12.txt`
- Driver: `tests/integration/network-participation/run-integration-replay.sh`
- Checker: `scripts/check-public-join-integration-evidence.sh`
- Identity: `2ec1012d`
- Data directory: the public-trial directory on this workstation (921 records at the
  first cache load)
- Commit: the commit that adds this record. Every command below ran on that tree
  before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| §1.1 the second process's cache-load count is at least the first process's count at clean shutdown | Evidence `first_shutdown_records=1018` and `second_cache_loaded_records=1018`; equality satisfies "at least". The checker rejects a smaller load. |
| §1.1 its post-load count is at least its cache-load count | `post_load_second=1018`, equal to the load. The checker rejects a smaller post-load count. |
| §1.2 `new_floodfills` is exactly the number of distinct stored prefixes | `new_floodfills=22` with 22 distinct `floodfill_prefix` rows. The checker compares the two numbers and rejects a mismatch. |
| §1.2 the publication target is separate and not counted | `publication_target=2e95cede` is on one line and is not a `floodfill_prefix` row. The checker rejects a target that appears as a prefix row. |
| §1.3 the two-process driver is committed | `tests/integration/network-participation/run-integration-replay.sh`, executable, with a synthetic-log `--self-test` that prints `self-test: ok`. It lands with the commit that adds this record, so a checkout of that commit reproduces the run. |
| §1.4 the records state the facts the closing commit established | Correction blocks in 588, 589, 590, and 591; the registry and roadmap "one passing run after two stopped windows" wording; this record. |
| §13 `tier=ntcp2-integration`, `starts=2`, one 8-character `router_prefix` | Present; `router_prefix=2ec1012d` appears once. |
| §13 posture bits | `baseline_excluded=1`, `cache_reloaded=1`, `exploratory_tunnel=1`, `exploration_default=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0`, `shutdown=1`. |
| §13 the checker's new self-test passes | `--self-test` exit 0, including five new rejection cases (missing shutdown comparator, short reload, short post-load, count/list mismatch, target as a prefix row). |
| §13 the old evidence is not edited and is not the pass | `ntcp2-integration-2026-12-11.txt` is unchanged and now exits 1 on the tightened checker. |

## WP1 is a stale premise, not a missing field

Plan 593 §2 and §6 say the first process's count at shutdown is not logged and that
the plan adds `netdb_records_at_shutdown`. That premise is wrong for this tree:
`197f59e4` already logs the count on the existing graceful-shutdown line as
`integration_store_count = bootstrap.remote_record_count()`
(`crates/i2pr-daemon/src/lib.rs:4659-4661`, over
`crates/i2pr-daemon/src/bootstrap.rs:981`).

This record therefore does not add a second field and does not rename the existing
one. A duplicate count under a new name would add observability nobody reads, and a
rename would break the field the driver and checker now require. The plan's intent —
the first process's count at shutdown is logged on a clean shutdown — is satisfied by
the field that already exists. The name difference is the correction.

The field is populated in both starts of the replay: `integration_store_count=1018`
after the first and `1111` after the second, each after
`graceful shutdown allowance elapsed`.

## The replay (WP4)

The tracked driver ran two sequential starts on one data directory and one
`router.identity`, with exploration on in an uncommitted `/tmp` overlay derived from
the committed trial file. Transit and the indexer stayed off. The committed trial
file was not edited.

| Fact | First start | Second start |
| --- | --- | --- |
| Identity | `2ec1012d` at 11:32:50Z | `2ec1012d` at 12:03:01Z |
| Cache load from disk | 921 at 11:32:56Z | 1018 at 12:03:08Z |
| Post-load baseline | 921 | 1018 |
| Window | 1200 s, to 11:53:00Z | 1200 s, to 12:23:12Z |
| Retirement | allowance elapsed at 600 s, 10 sessions | allowance elapsed at 600 s, 17 sessions |
| Store at clean shutdown | 1018 | 1111 |

The overlay differs from the committed trial file only by
`routing_table_enabled = true` and `exploration_enabled = true` under `[netdb]`:
filtering those two lines out of the overlay makes it identical to the committed
file.

The first start logged 18 distinct floodfill growths inside its window and 21 by the
end of its retirement; its store's 921 → 1018 growth is wider than either figure
because it counts every stored record, not only floodfills. The evidence counts the
second start's 22 distinct floodfill growths, all logged inside that window, because
§8 says a store after the signal does not count. The second start's cache load equals
the first start's shutdown count exactly, which is the reload proof §4.2 asks for.

Plan 589 §4's stops governed both windows: neither tripped `not-integrating`,
`exploration-not-growing`, or `exploration-slow`. Both starts ended with
`router shutdown cleanly`.

## The driver (WP2)

`run-integration-replay.sh` derives the overlay from `docs/operations/public-trial/i2pr.toml`
by inserting the two switches after `[netdb]`, refuses a trial file that has already
set exploration or enabled the floodfill role, refuses a trial file that publishes a
bound address, runs the two starts sequentially, and prints only the sanitized
`key=value` set plus 8-character prefixes. It selects prefixes only from
`new floodfill RouterInfo stored after post-load baseline` lines, requires the
publication target to come from `RouterInfo publication` lines, and never records a
raw log. Its `--self-test` runs `summarize` over synthetic logs and asserts the
rejections `netdb-not-reloaded`, `growth-not-attributable` (count mismatch and
target-as-row), `identity-replaced`, `exploration-not-growing`, and
`not-integrating`.

Two defects of the earlier untracked driver were found and fixed here, both in the
driver rather than the router:

- **ANSI colour.** The formatter emits colour even to a file, so every field parse
  read an empty value and the first replay stopped at `exploration-not-growing`
  although the log held 69 growth lines. The driver now strips ANSI sequences into a
  `.clean` copy and parses that copy everywhere.
- **Drain shorter than the daemon's allowance.** A 300-second drain killed a
  legitimate retirement. On the first signal the daemon allows existing transport
  sessions up to `SERVICE_RETIREMENT_TARGET` (600 s), logs
  `graceful shutdown allowance elapsed`, and only then stops the supervisor with its
  own 30-second deadline. The driver now drains for 720 s and reports the drain
  bound in its failure message.

Neither defect touches production code, and neither changes the router's shutdown
behavior.

## The checker (WP3)

`scripts/check-public-join-integration-evidence.sh` now requires
`first_shutdown_records`, `second_cache_loaded_records`, `post_load_second`,
`second_cache_loaded_records >= first_shutdown_records`,
`post_load_second >= second_cache_loaded_records`, and
`new_floodfills` equal to the distinct `floodfill_prefix` count. It accepts at most
one `publication_target` line and rejects a target that is also a prefix row.

Five self-test rejection cases were added: a missing shutdown comparator, a cache
load below the shutdown count, a post-load count below the cache load, a count that
differs from the row list, and a publication target listed as a prefix row.

## The correction log (WP5)

- `plans/closure/network-participation/588-status.md`: correction block — 587's
  destination was reframed at `e0cbe5ab`; no operator-named destination is part of
  the run. Status unchanged.
- `plans/closure/network-participation/589-status.md`: correction block — the
  post-load-to-post-load comparator is replaced by the §4.2 shutdown comparator, the
  60-row/59-count mismatch is named, and the 2026-12-12 evidence is the current
  authority. Status unchanged.
- `plans/closure/network-participation/590-status.md`: correction block — the same
  commit that adds the record closes 589 and marks 592 ready. Status unchanged.
- `plans/closure/network-participation/591-status.md`: correction block — 587 is
  ready, not blocked on 589, and 594's pin correction is named. Status unchanged.
- `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`: the
  589 summaries now say one passing run after two stopped windows, and 593 is
  `passed` with this record.

## Verification

Local, this working tree, 2026-12-12. Not CI.

| Command | Result |
| --- | --- |
| `bash tests/integration/network-participation/run-integration-replay.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-integration-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-integration-evidence.sh docs/operations/public-trial/ntcp2-integration-2026-12-12.txt` | exit 0 |
| `bash scripts/check-public-join-integration-evidence.sh docs/operations/public-trial/ntcp2-integration-2026-12-11.txt` | exit 1, `new_floodfills must equal the distinct floodfill_prefix count` (expected: the old file is historical) |
| `cargo test --locked -p i2pr-daemon --lib integration_snapshot -- --test-threads=1` | exit 0, 3 passed |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, 425 plan rows |
| `python3 scripts/check-doc-paths.py` | exit 0 |
| `python3 scripts/check-comment-hygiene.py` | exit 0, clean |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0 |
| `python3 scripts/check-tooling-inventory.py` | exit 0 |

The live replay is the two-start run above, driven by the committed driver against
the committed trial file and an uncommitted overlay. Plan 593 changes no Rust, so the
workspace clippy floor is the one Plan 594 verified green on this same tree.

## Compatibility

No wire change. No configuration change. No new dependency. No production behavior
change: the shutdown field already existed, and the two driver defects are in test
tooling. The committed trial file is unchanged and the overlay is uncommitted. The
2026-12-11 evidence remains readable and is deliberately not expected to satisfy the
tightened checker.

## Unblock audit

Plan 587 stays `ready`. It listed 589, 590, and 591; all three are `passed`, and
this plan changes none of them. Its own window is still unrun until the process loads
this identity, reloads the cache, installs an exploratory tunnel, and holds at least 3
floodfills outside the post-load snapshot.

Plan 592 stays `ready`. It listed 584, 589, and 590; all three are `passed`. It does
not repeat 588's window and its clock starts only after the integration gate on a
record that carries the bandwidth letter.

Plan 588 stays `blocked-no-unsolicited-build`. Plan 589, 590, and 591 stay `passed`.
No status token moved in this plan, and no plan is registered by it. Plan 435 stays
blocked, and Plans 493 and 494 stay blocked.

## What this plan does not claim

This is not a support advertisement and not a claim that the router is a floodfill.
The 22 records are RouterInfos stored after the second start's post-load baseline; a
stored floodfill record is not a local floodfill role. No indexer page was retrieved,
no unsolicited transit build was accepted, and no inbound session was demonstrated.
The replay used the LAN address and a router already on the public network; no second
router was started. Operating a second router remains a stop condition.

## Findings

- **Medium, corrected here:** the earlier driver killed a legitimate retirement at
  300 s because the daemon allows existing sessions up to 600 s. A reader could have
  mistaken that for a shutdown hang; it was a driver bound. The tracked driver now
  drains for 720 s and names the bound when it fails.
- **Low, corrected here:** the earlier driver parsed ANSI-coloured fields, so its
  in-window growth checks read empty and could fail a window that was growing.
- **Low, recorded here:** Plan 593's WP1 premise is stale. The shutdown count exists
  as `integration_store_count` from `197f59e4`; the plan's
  `netdb_records_at_shutdown` was not added, and the field was not renamed.
- **Low, unchanged:** the 2026-12-11 evidence's `29eb2e52` row is the publication
  target. The file is historical and is not edited.
- **Info:** the first start's clean shutdown at 600 s means each replay start costs
  its window plus the allowance; a two-start replay is a ~60-minute run, not ~40.
- **Pre-existing, not fixed here:**
  `crates/i2pr-daemon/tests/ntcp2_composed_publication_withhold.rs::the_public_trial_shape_publishes_the_external_ntcp2_host`
  fails on this tree. After the publication tick the installed record carries no
  NTCP2 host (`left: None`, `right: Some("8.8.8.8")`), although the SSU2 host is the
  declared external address. The test fails identically at `fc170cb7` with the Rust
  working tree stashed, so neither Plan 593 nor Plan 594 caused it: it asserts a
  behavior the base tree does not exhibit. It is outside this plan's acceptance
  surface and needs its own plan-of-record; nothing here weakens or skips it, and the
  plan does not claim the workspace test suite was run.
