# Plan 590 closure — the public record carries the bandwidth letter

**Status: closed — `passed-public-record-carries-the-bandwidth-letter`.** Infrastructure. No live socket. When bandwidth enforcement is healthy, the RouterInfo installed for a public NTCP2 address carries the capacity letter `CapacityEligibility` derives, on the declared external host, with no `caps=f`. A disabled governor leaves the classless public record. Loopback builders stay loopback-only. `router.version` stays `0.9.62`. Nothing is advertised.

- Plan: `plans/implementation/network-participation/590-the-public-record-carries-the-bandwidth-letter.md`
- Builder: `LocalRouterInfoBuilder::build_with_published_dual_transport_bandwidth_class`
- Install path: `install_public_ntcp2_dual_record`, called from the publication tick
- Commit: the commit that adds this record. The tests below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| The letter is the enforced class | `public_bandwidth_letter_install_adds_class_when_enforcement_on` |
| A disabled governor publishes no letter | `public_bandwidth_letter_install_stays_classless_when_governor_disabled` |
| The host is a public host | `public_bandwidth_letter_builder_carries_class_on_public_host` |
| A loopback host is refused | `public_bandwidth_letter_builder_refuses_loopback_host` returns `InvalidPublishedTransportAddresses` |
| No `caps=f` | `public_bandwidth_letter_builder_refuses_smuggled_floodfill_flag`; the class-N record's caps contain `N` and not `f` |
| Loopback gate is not widened | `public_bandwidth_letter_dual_loopback_still_rejects_public_host` |
| `router.version` stays `0.9.62` | the public-host builder test asserts `CONTROLLED_ROUTER_VERSION` |

## Verification

Local, this working tree, 2026-12-11. Not CI. No router process was started. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 2 passed |
| `python3 scripts/check-comment-hygiene.py` | exit 0 |

## Compatibility

No wire change beyond the `caps` option of our own RouterInfo. The committed trial file does not enable bandwidth. A trial without enforcement still publishes the classless record. A builder refusal leaves the previous public record in place.

## Unblock audit

Plan 592 lists Plan 590 as a hard dependency, and also lists Plan 584 (passed) and Plan 589 (not passed). Plan 592 stays registered. Plan 587 does not depend on this plan. Plan 435 stays blocked. Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

The letter is on the record the publication tick installs. No peer has been shown to select this router because of that letter. No transit window was run. No support surface is advertised.

## Findings

None at critical or high. The implementation lands with this record.

## Correction — 2026-12-12 (Plan 593)

The unblock audit above says "Plan 592 lists Plan 590 as a hard dependency,
and also lists Plan 584 (passed) and Plan 589 (not passed). Plan 592 stays
registered." The commit that adds this record — `197f59e4` — closes Plan
589 in the same change and marks Plan 592 ready, which the registry now
records. The tests, the builder behavior, and this plan's status are
unchanged.
