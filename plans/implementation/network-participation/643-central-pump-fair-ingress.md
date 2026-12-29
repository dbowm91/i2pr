# Plan 643 — bound central-pump ingress turns and maintenance latency

**Status:** active — `in-progress-central-pump-fair-ingress`.
**Subsystem:** network-participation. **Classification:** local scheduling correctness.
**Posture:** deterministic injected bounded queues and paused timers only; no public or private peer contact, router deployment, independent interoperability claim, or capability advertisement.

## Objective and readiness

Prevent continuously ready authenticated SSU2 ingress from masking NTCP2 ingress or due central maintenance. The existing central pump owns both receivers and all four timers. Its nested biased selection always polls SSU2 before NTCP2, and ingress precedes evaluation, receipt export, group and relay ticks. The existing bounded receiver queues and Tokio's cooperative budget cap retained memory/work but do not establish which ready branch receives a turn.

No new interface or ADR decision is required: this changes the scheduling of the existing composition owner only. The normal floodfill evaluation (30 s), receipt export (500 ms), group (250 ms) and relay (100 ms) periods and their missed-tick policy remain unchanged; the existing configuration, authorization, current-link checks, cancellation and product effects remain authoritative.

## Scope, invariants and implementation

- `crates/i2pr-daemon/src/ssu2_pump.rs`: private round state and a shared select-policy seam used by the existing owner and injected regression tests. At most eight ingress selections and one selection of each existing due maintenance timer per round before rearming. When no eligible source is immediately ready, rearm only a nonempty round; an empty idle round waits normally. Prefer the other transport after an ingress win; if that transport is pending, take the available family. A closed receiver is still terminal and cannot be masked indefinitely by the other family.
- Preserve biased shutdown precedence and the local RouterInfo watch's authority priority; that watch is not another remote ingress source. Count rejected/stale/invalid ingress before its handler can skip processing. Maintain the original single transport owner, receiver ownership, exact per-message admission and byte-lease lifetime, handler bodies, timer owners and existing tick arm literals; no additional task, queue, wire, authentication, capability, public behavior, timer period or config change.
- Bounds are event selections with continuously ready branches, not an absolute wall-clock guarantee: an awaited dispatch, timer handler or repeated higher-priority local RouterInfo update can still delay progress. Do not add concurrency to handlers to claim stronger guarantees.
- No changes to `ssu2_runtime.rs` governor/writer, PMTU, reseed, peer pool, trial queue, public reachability, transit/floodfill activation, privacy, or support inventory. No changes to predecessor closure records or boundary guards.
- Cancellation and watch closure retain their existing precedence and shutdown path; a round lasts only in the pump's in-memory state and restarts on recreation. No migration, new dependency, persistent state, or external effect.

## Work packages, tests and acceptance

1. Extract the existing biased choice into a production-used selection seam without changing its ordering; run the exact injected tests to show pre-fix failure.
2. Apply the bounded turn algorithm and alternate ready ingress. Test always-ready bounded queues with current production timer instances (paused time), all four maintenance lanes due independently, and each ready family alone. Assert bounded maintenance gaps, no loss of queued items, idle rearm waiting, priority of cancellation/watch changes and closure, and detection of a closed other family under sustained traffic.
3. Verify source diff and routine checks without changing historical rules. Local test commands from repo root after the AGENTS-required sibling builds and static fixture preparation:
   - `cargo fmt --all --check`
   - `cargo test --locked -p i2pr-daemon --lib ssu2_pump::tests:: -- --test-threads=1`
   - `cargo check --locked --workspace --all-targets` and normal CI quality, managed-app secured fixture, MSRV, dependency policy gates; report any not run.
   - `python3 scripts/check-global-plan-number-uniqueness.py`, `python3 scripts/check-plan-registry-drift.py`, `python3 scripts/check-tooling-inventory.py`, `python3 scripts/check-comment-hygiene.py`, and `bash scripts/check-m11-transit-boundaries.sh`.
4. Acceptance requires expected pre-fix regression failures (not build errors, zero selected tests, or flaky timeouts) and all focused corrected tests passing. Keep the plan active until exact ordinary CI passes; closure will record exact commits/tests, local versus CI evidence, any historical unrelated failure, invariant audit/limitations and follow-up work (governor/await duration) without changing public qualification. No blanket public-network or throughput claim.

Stop on failed source invariants, inability to demonstrate actual regression, or environment limits preventing exact verification. Retain draft and explicitly label any absent CI/platform evidence.

## Local evidence (pinned toolchain, 2026-12-29)

Baseline main `d72dbeac06974981b958319f0db6d4e3aad9b40d`; local extraction retained the original outer biased cancellation/RouterInfo/ingress/tick order and inner SSU2-first bias. A test-only replay of those exact choices using the same production select macro and actual bounded Tokio channels/intervals ran six daemon unit tests on Rust 1.95.0 after the required managed-app sibling builds and static fixture preparation (offline locked graph). Exit 101, **2 passed, 4 failed**, 0 ignored: second both-ready turn received SSU2 rather than NTCP2, SSU2 hid a closed NTCP2 channel, all due maintenance lanes starved within the twelve-turn bound, exhausted idle round did not rearm; any-single-ready-family progress and shutdown/watch precedence passed. No wall-clock sleep or public socket was required.

The branch then applies the corrective scheduling policy; final exact test and CI evidence will be recorded separately from these observed baseline failures.

Corrected Rust 1.95.0 run of the same six tests: **6/6 passed**, 0 failed or ignored, 1,250 filtered, exit 0. The paused-time test uses the production timer construction and reestablishes the due state of all four timers while keeping both bounded ingress channels ready; each maintenance arm is selected within twelve dispatch turns (eight ingress plus four timers), over three consecutive rounds. The other tests prove the preferred-family fall-through, alternation and pending-byte preservation, exhausted-round idle wait, terminal channel result, and cancellation/RouterInfo watch precedence. This is dispatch-turn fairness, not a wall-clock or public-network/throughput claim.

Workspace formatting and whitespace, planning 65/65, global and ADR number ownership, registry drift (465 rows, 0 advertised), tooling inventory, comment hygiene, M11 transit boundaries and positive/negative controls, router-readiness contract and core-router recovery contract all passed on the local candidate. Manifests, locks, timer code and existing guard/closure files are byte unchanged. Full ordinary remote CI remains required; no capability or closure asserted.
