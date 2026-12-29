# Plan 610 closure — the ELS2 mutation table catches every declared guard regression

**Status: passed (checker-coverage strengthening; no production, test, or behavior change).**
Closure token: `passed-els2-mutation-table-catches-every-declared-guard-regression`.

- Plan: `plans/implementation/i2pcontrol-proposal-170/610-the-els2-mutation-table-catches-every-declared-guard-regression.md`
- Implementation commit: `7462a48f`
- Registration commit: `133f30fd`
- Date: 2026-12-17

## Result

After Plan 609 restored the one-line replenishment anchor, the checker baseline
and `--self-test` passed, but `--mutation-table` exited 1 with
`38 mutation(s) detected, 5 missed, 2 control(s) ok, 0 control(s) broken`.
All five misses were caused by required-property rules that were too weak to
distinguish a deleted production fact from a surviving reference. The five
rules are now stricter, and the mutation table exits 0 with all 43 declared
mutations detected and both negative controls unflagged.

Only `scripts/check-els2-live-lane-evidence.py` changed
(13 insertions, 8 deletions). No production source, test, manifest,
dependency, configuration, checker mutation, negative control, or required
anchor changed.

## Checker changes

| Declared mutation | Before | After |
| --- | --- | --- |
| bounded inbound server SYN observation | required bare `server_syns_observed_total`, which survives in local and assignment uses | requires the declaration `pub server_syns_observed_total: u64,` |
| authenticated inbound Garlic attribution | required bare `service_garlic_authenticated`, which survives in delta and assignment uses | requires the declaration `pub service_garlic_authenticated: u64,` |
| sender-LeaseSet2 freshness rejection attribution | required bare `service_sender_ls2_freshness_rejected`, which survives in delta and assignment uses | requires the declaration `pub service_sender_ls2_freshness_rejected: u64,` |
| LeaseSet2 protocol-crypto classification | no required production property for the matched result | requires `RouterGarlicRejection::LeaseSet2CryptoProtocol` |
| publication coordinator-intent cancellation | required at least 3 `.cancel_ls2_publication(request_id)` calls while 7 exist | requires at least 7 calls, so losing any current failure path rejects the guard |

The mutation table entries, their anchors, and the two negative controls are
byte-identical. No mutation was removed, broadened, or made easier; the guard
became stricter only.

## Commands and outcomes

| Command | Outcome |
| --- | --- |
| `bash scripts/check-els2-live-lane-evidence.sh` | exit 0; `check-els2-live-lane-evidence: ok` |
| `python3 scripts/check-els2-live-lane-evidence.py --self-test` | exit 0; `self-test holds` |
| `python3 scripts/check-els2-live-lane-evidence.py --mutation-table` | exit 0; `43 mutation(s) detected, 0 missed, 2 control(s) ok, 0 control(s) broken` |
| `bash scripts/check-encrypted-service-consumer-caller.sh` | exit 0; `encrypted-service consumer wiring OK` |
| `cargo fmt --all --check` | exit 0 |
| `git diff --check` | exit 0 |
| `git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs` | hit on line 5526 |
| Pre-fix mutation table (on the Plan 609 baseline) | exit 1; 38 detected, 5 missed, 2 controls ok |

## Invariants held

1. No mutation entry, mutation anchor, negative control, guard invocation, or
   required anchor was removed or relaxed.
2. The five fixes are stricter required properties; they detect the declared
   mutations they previously missed.
3. Driver, runner, unit-row, contract, extractor, loopback, unsafe, and
   encrypted-service consumer checks are unchanged.
4. Plan 609's one-line replenishment anchor and its required property remain
   unchanged, and `cargo fmt --all --check` remains clean.
5. No Rust, manifest, configuration, support-inventory, wire, or runtime change.
6. No live ELS2 claim; Plans 381/388/389–393 are unchanged.

## Handoff

The ELS2 live-lane checker now has a green baseline, a green self-test, and a
green mutation table that detects every declared regression. This does not
promote Plans 389–393 or claim any live ELS2 result. Plan 609's layout repair
is recorded separately and its closure cites this mutation-table result.
