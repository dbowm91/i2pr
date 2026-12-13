# Plan 592 closure — an unsolicited transit tunnel after the router has integrated

**Status: blocked — `blocked-exploration-slow`.** Capability. ADR 0049. One
30-minute integration-gate run on 2026-12-12 with identity `2ec1012d` loaded the
1,043-record cache, sent 198 exploratory lookups, installed 8 exploratory tunnels,
promoted 13 inbound NTCP2 links, and grew the store by at least 157 RouterInfos —
but only 1 new floodfill. Plan 589 section 4.4 sets the budget: under three new floodfills at
thirty minutes is `exploration-slow` and a blocked close, and the process must not
outlive it. No hour started, no window ran, and no pass evidence exists. The
tooling that would run and check the window is in this working tree, and the
checker now refuses a letter the run never installed. Nothing is advertised.

- Plan: `plans/implementation/network-participation/592-an-unsolicited-transit-tunnel-after-the-router-has-integrated.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file requires `build_accepted=1` and `tunnel_data_forwarded=1` on a post-gate NTCP2 accept, and no hour ran.
- Driver: `tests/integration/network-participation/run-transit-window.sh`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`
- Data directory: the public-trial directory on this workstation, 1,043 records at the cache load
- Commit: `d8db1d4c` — this record, the driver, the checker, the tooling row, and the index rows. Plan 595 is registered separately.

## What the run showed

| Fact | Value |
| --- | --- |
| identity at the load | `2ec1012d` |
| cache reload | 1,043 loaded and 1,043 at the post-load baseline |
| exploratory lookups | 198 |
| exploratory tunnel installs | 8 |
| inbound NTCP2 links promoted | 13, the first at 19:17:31Z |
| stored RouterInfos | at least 157 new (1,043 at the load, 1,200 at the read) |
| new floodfills | 1 (`0c3f99ec`, at 19:21:56Z, eight minutes after the baseline) |
| routing table | 59 to 70 |
| the router's own record | published at 19:13:35Z (`targets: 3, accepted: 2`) and retried at 19:13:39Z (`accepted: 3`), both classless |
| accepted transit builds | 7: 1 on SSU2 at 19:36:44Z and 6 on NTCP2 at 19:46:58Z through 19:52:23Z |
| forwarded cells | 0 |

The gate deadline fired at 1,800 seconds after the post-load baseline. SIGTERM
went out at 19:43:36Z; the daemon retired for its 600-second allowance and logged
`router shutdown cleanly` at 19:53:35Z with `integration_store_count=949`. TCP and
UDP 17654 were free afterwards.

The admit path is live: peers sent seven builds this process did not create, and
every one was accepted. None of them is countable here. One arrived on SSU2, and
the six NTCP2 builds arrived after the signal, inside the retirement allowance.
All seven forwarded zero cells. The first accepted NTCP2 build at 19:46:58Z is the
earliest uncreated build this data directory has produced under transit
participation; the Plan 584 `ShortTunnelBuild` was on a process with transit off.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Plans 584, 589, and 590 passed | each closed before this run |
| 4.1 the gate: identity, reloaded cache, exploratory tunnel, 3 new floodfills | identity, cache, tunnel, and lookups held; the floodfill count did not — 1 of 3 |
| 4.2 the published record carries the letter, without `caps=f` | not observed: the dual-transport install was refused and the record published at startup stayed classless; see the dual-transport finding |
| 4.3 the build is unsolicited and inbound | observed, but only after the signal, and one of the seven was SSU2 |
| 4.4 one hour from the gate, no extension | no hour started; Plan 589's thirty-minute budget closed the run first |
| 4.5 bounded posture | participation and bandwidth only in the uncommitted overlay; share limit and peer caps at their config defaults; no second router |
| 13 the acceptance fields | none recorded; there is no evidence file |
| 10 the checker's new requirements and rejections | `--self-test` exit 0; fourteen rejection cases |
| 11 the driver's self-test | `self-test: ok`, including a pre-gate accept, a post-shutdown accept, and an install printed only after the signal |
| 11 `transit_owner` lib test | 3 passed |

## Why blocked at `exploration-slow` rather than `blocked-no-unsolicited-build`

Plan 592 section 15 names one blocked outcome, `blocked-no-unsolicited-build`, for
an hour that ran after the gate and saw no inbound build. This run has no hour.
Plan 592 section 8 says an early integration stop is that stop, not the quiet-hour
token. Plan 589's stop for under three new floodfills at its thirty-minute budget
is `exploration-slow` with a blocked close, so the inherited stop is the token this
record uses, and the quiet-hour token is not available to it.

The gate counts floodfill RouterInfos whose hash was not in the post-load snapshot.
That measures the novelty of the floodfill set, and this store has already absorbed
it. Plan 593 measured 22 new floodfills on a 1,018-record load; this run measured 1
on a 1,043-record load, and only 1 in its first eight minutes with nothing after
that. An offline scan of the persisted cache finds 580 of its 1,201 records
advertising floodfill, so exploration has almost nothing unknown left to find. The same run shows integration in every
other sense: 198 lookups, 8 tunnel installs, 13 inbound links, and 157 new
RouterInfos. The gate cannot tell a saturated store from an idle router, and no
identical replay can fix that.

The live driver printed `FAILED: exploration-not-growing` at its deadline because
its first stop ordering named a one-to-two floodfill result with the zero-growth
name. Plan 589 gives zero at fifteen minutes the name `exploration-not-growing`
and under three at thirty minutes the name `exploration-slow`. The rule does not
name a flat one-to-two count at fifteen minutes; the thirty-minute sentence governs
it. The driver now implements both, and this record uses `exploration-slow` because
the count was 1. The counts above are from the run; the token is the corrected one.

## Verification

Local, this working tree. Not CI. The changes are one lane driver, one checker,
one tooling row, and this record; no production file changed. The `AGENTS.md`
floor was still run, because a successor uses this driver and this checker.

| Command | Result |
| --- | --- |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok`, including a pre-gate accept, a post-shutdown accept, and an install printed only after the signal |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0 |
| the checker against seven bad fixtures (no gate, no letter, letter `f`, letter/rate mismatch, a letter with no observed classed install, a 588 window, a 588-shaped file) | each failed with its own message; the classless one with `the classed NTCP2 install must be observed before shutdown` |
| `cargo fmt --all --check`, `cargo check --locked --workspace --all-targets`, `cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps`, `cargo test --locked --workspace --doc` | exit 0 each |
| `cargo test --locked --workspace --all-targets -- --test-threads=1` | `i2pr-daemon`'s lib target: 1,090 passed, 1 failed; every other target passed. The one failure is the Linux static secured fixture variant, which the sibling build line does not produce: `target/debug/i2pr-app-fixture-secured` was missing |
| the `AGENTS.md` Linux secured-fixture recipe, then `cargo test --locked -p i2pr-daemon --lib app_runtime_qualification -- --test-threads=1` | the recipe rebuilt the static fixture, copied it to `-secured`, and rebuilt the ordinary binary; 18 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1` | exit 0, 3 passed |
| `cargo build --locked -p i2pr-daemon --bin i2pr` | exit 0; the binary was older than Plan 594 and was rebuilt before the run |
| `python3 scripts/check-tooling-inventory.py`, `check-doc-paths.py`, `check-comment-hygiene.py` | exit 0 |
| the live gate run | the driver printed `FAILED: exploration-not-growing` at 1,800 seconds; the token for a one-to-two count is `exploration-slow`; clean shutdown after the allowance |

The driver bounds every counted accept and forward to the interval between the
gate line and the first graceful-shutdown line. Without that bound the six
post-signal accepts would have been countable, which is exactly what section 8
forbids. A pre-gate accept is equally invisible, and both are covered by the
self-test.

The 1,090-test pass is not the whole floor's test evidence: the secured
variant is a build product, not a source change, and the recipe that produces it
is the one `AGENTS.md` records for Linux. The plan's own change touches no Rust
file, so the failure and its repair are reported rather than hidden.

## Compatibility and security

No tunnel wire change. The committed trial file is unchanged; the overlay that set
`netdb.exploration_enabled`, `routing_table_enabled`, `[bandwidth] enabled`, and
`[transit] participation` stayed in `/tmp`. `caps=f` stays refused and
`router.version` stays `0.9.62`. The NAT bind was not published. No second router
ran. The attempt logs carry 8-character prefixes and counts only; no full hash, no
host, no URL, and no secret reaches this record. The stop was a driver decision
with SIGTERM and a bounded drain, not a forced kill.

## Findings

**High — the integration gate is store-dependent and now unreachable.** Plan 592
inherits Plan 589's gate, which counts floodfill RouterInfos absent from the
post-load snapshot. Once the store has absorbed the floodfill set the count is 1
per half hour, and 589 forbids keeping the process up to wait. The plan cannot
pass on this data directory, and a successor has to state an integration gate that
does not depend on discovering floodfills the store already holds. This is the
blocker.

**High — the letter's install failed, and its reason names no cause.** The
publication tick logged `the public NTCP2 address could not be built
reason=InvalidIdentity` at startup, and no `public_ntcp2_address_installed` line
appeared. That token is the mapped reason for six different checks in
`install_public_ntcp2_dual_record` (`crates/i2pr-daemon/src/router_i2np.rs:3210`):
the base record's decode, the identity hash, the controlled option set,
`published_ntcp2_address`'s router-hash check, the dual builder, and the final
encode. The warning therefore does not say which check refused.

The record itself was published regardless: two seconds after startup the tick
logged `outcome=Published { targets: 3, accepted: 2 }` and two acknowledgements,
and its retry an accepted three. It was a **classless** record, which is exactly
what section 4.2 forbids the run from claiming.

What is certain, and what the successor needs:

- Plans 583, 584, 585, and 588 all observed
  `transition=public_ntcp2_address_installed` with the same
  `form=declared-external`, and all four ran with `[bandwidth]` off.
- This run set `[bandwidth]`, so the classed branch could be taken, and that
  branch is new: `is_qualified_ssu2_address` entered the dual builder in
  `197f59e4` (Plan 590). `InvalidIdentity` cannot separate that branch's
  refusal from the classless branch's, so this record names no branch.
- Either way, the letter this run can support is **derived** from the enforced
  rates. It is never an observed class on a published record.

The lane's checker now refuses that substitution: it requires
`public_ntcp2_class_install=1`, an install line before the shutdown marker, so a
run whose publication tick never installed the classed record cannot present the
derived letter as section 4.2 evidence. The successor must make the install name
its failing check — and the branch it took — before 4.2 can be claimed.

**Medium — shutdown keeps admitting builds.** Plan 592 section 8 says shutdown
stops admitting new builds. The daemon accepted six NTCP2 builds after SIGTERM
inside its ten-minute retirement allowance and answered them. A forward after the
signal is excluded from the evidence, but admission itself is not stopped. The
successor should decide whether admission ends at the signal, and the transit
owner's cancellation seam is where that belongs.

**Low — the tier label is not transport-specific.** The SSU2 accept was logged
with `tier=ntcp2-transit` and `transport=ssu2`; a reader of the tier alone would
mis-attribute it. The checker rejects `transport=ssu2`, so the evidence is not
affected.

## What this plan does not claim

No post-gate inbound NTCP2 build, no forwarded cell, no transit capability, no
bandwidth letter on the live record, no advertisement, no second router. Plan 588's
30-minute window stands and is not reused. Plans 435, 493, 494, and 577 keep their
blockers.

## Unblock audit

Plan 592 is a leaf: no registered plan lists it as a hard or interface dependency,
so nothing unblocks. Plan 587 stays ready on its own gate. Plan 588 stays blocked
at `blocked-no-unsolicited-build`. Plan 577 stays blocked at
`peer-test-not-confirmed`. Plans 435, 493, and 494 keep their recorded blockers.
Nothing is silently unblocked, and no status token other than 592's own changes.

Plan 595 is the registered corrective: it counts six facts the process itself
produced instead of floodfill growth. It references this record and does not
unblock it, so 592 stays blocked.

## Roadmap disposition

Blocked; corrective pass required, and Plan 595 is the registered successor. It
states an integration gate a warm store can satisfy: six facts the process itself
produced, inside a thirty-minute budget. The shutdown-admission question and the
dual-transport install's failure are not closed by 595; both stay open with their own
correctives. An identical replay on this data directory is not a method. The driver and
checker stay as the lane's tooling, and their self-tests keep the gate bound, the
shutdown bound, the install bound, and the recomputed letter under test until the
successor uses them. The checker will not accept a letter as section 4.2 evidence
unless the publication tick installed the classed record before the shutdown
marker, so the successor cannot inherit this run's substitution.
