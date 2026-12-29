# Plan 591 closure — a stream retries when its tunnel drops

**Status: closed — `passed-stream-retries-when-its-tunnel-drops`.** Infrastructure. No live socket. A lost tunnel rebinds the same stream to another live lease of the already installed LeaseSet2 and resends only the unacknowledged packets. The fourth loss fails that stream. The indexer fetch keeps one deadline and one destination across a replacement. Nothing is advertised.

- Plan: `plans/implementation/network-participation/591-a-stream-retries-when-its-tunnel-drops.md`
- Method: `StreamingManager::rebind_dropped_lease`
- Budget: `MAX_STREAM_LEASE_REPLACEMENTS` is 3
- Failure: `StreamingManagerError::LeaseReplacementsExhausted`
- Commit: the commit that adds this record. The tests below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| An unanswered SYN is resent on a different lease of the same LeaseSet2 | `stream_tunnel_retry_after_unanswered_syn_uses_next_lease` |
| The replacement is the lowest remaining tunnel id | `stream_tunnel_retry_selects_lowest_remaining_tunnel_id` |
| Acknowledged bytes are not resent | `stream_tunnel_retry_omits_acknowledged_sequences` |
| The fourth drop fails and does not send | `stream_tunnel_retry_fourth_drop_fails_stream` |
| The indexer attempt survives the first drop inside the deadline | `indexer_page_survives_first_outbound_tunnel_drop` |
| One destination, one connection, no second lookup | `run_indexer_page` calls `rebind_indexer_stream_after_tunnel_drop` on the connection it already opened |

The pinned lease stays in force for later sends of the same outstanding range. Installing a LeaseSet2 clears that pin only when the pinned tunnel is no longer in the record.

## Verification

Local, this working tree, 2026-12-11. Not CI. No router process was started. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-client --lib stream_tunnel_retry -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1` | exit 0, 6 passed, including `indexer_page_survives_first_outbound_tunnel_drop` |
| `python3 scripts/check-comment-hygiene.py` | exit 0 |

The first `indexer_page` run in the same session failed `indexer_page_survives_first_outbound_tunnel_drop` with `TunnelIdMismatch`, because reinstalling the LeaseSet2 dropped the pin before the resent HTTP was composed. The fix keeps the pin when that tunnel is still present. The single-test rerun of `indexer_page_survives_first_outbound_tunnel_drop` passed. The full `indexer_page` filter was rerun after that fix.

## Compatibility

No Streaming wire change. A stream that never loses its tunnel sends what it sent before. The budget is per stream.

## Unblock audit

Plan 587 lists Plan 591 as a hard dependency. Plan 591 is now passed. Plan 587 stays blocked on Plan 589: the lookup still waits until the integration gate holds on the same data directory. Plan 592 does not depend on this plan. Plan 435 stays blocked. Nothing is advertised.

## What this plan does not claim

An in-process drop is retried. No live indexer page was fetched. A LeaseSet with no remaining lease still fails that stream. No support surface is advertised.

## Findings

None at critical or high. The implementation lands with this record.

## Correction — 2026-12-12 (Plan 593)

The unblock audit above says "Plan 587 stays blocked on Plan 589." The same
commit — `197f59e4` — closes Plan 589, so Plan 587 is ready rather than
blocked. Readiness is not a result: Plan 587's own window is still unrun.

The pinned lease's documentation in `crates/i2pr-client/src/routing.rs`
described the pin as one-shot and as setting only the next composed send.
That was wrong about the code: a pin serves every send until it expires,
until its tunnel leaves the installed LeaseSet2, or until
`forget_remote` clears it. Plan 594 corrects the comments and adds a test
that fails against a one-shot implementation. The behavior this record
relies on does not change.
