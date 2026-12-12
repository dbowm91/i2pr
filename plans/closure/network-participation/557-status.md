# Plan 557 closure — the transports' address scope is an operator precondition

**Status: closed — `passed-operator-address-scope`.** The `bind` and `dial` permissions exist on both transports as
separate, default-off operator keys; one shared predicate answers each question
per transport pair; the private-LAN profiles are neither deprecated nor widened;
nothing is published and nothing is advertised.

- Plan: `plans/implementation/network-participation/557-the-transports-address-scope-must-be-an-operator-precondition.md`
- Commits: none. The work is uncommitted in the working tree at `HEAD f323ddce`.

## What the plan closed

The two qualification-profile enums admitted no public literal on either transport,
so a non-loopback host could not be reached or occupied at all, by configuration, in
any profile. That is the boundary `specs/QUALIFICATION-GATES.md` names as needing its
own plan-of-record, and this plan is it.

The four permissions are now separate and each is one key:

| Permission | NTCP2 key | SSU2 key | Grants | Does not |
| --- | --- | --- | --- | --- |
| `bind` | `[transport.ntcp2] public_bind` | `[ssu2] public_bind` | occupying a non-loopback unicast literal | publish or advertise |
| `dial` | `[transport.ntcp2] public_dial` | `[ssu2] public_dial` | reaching a globally routable unicast literal | bind, publish or advertise |
| `publish` | `[transport.ntcp2] publish_bound_address` (Plan 558) | `[ssu2] publish_bound_address` (Plan 546) | naming a bound address in the router's own record | advertise |
| `advertise` | — | — | nothing (Plan 560) | — |

Two shared predicates, each defined once and used by both surfaces of its question:

- `crates/i2pr-daemon/src/ntcp2_activation.rs` `operator_bind_address_permitted`
  — any non-loopback unicast literal; refuses loopback, the unspecified address,
  multicast, broadcast and IPv4-mapped forms. Called by the NTCP2 activation gate,
  the NTCP2 normalizer, `ssu2_socket_config_from` and
  `Ssu2DaemonService::new_with_bandwidth`.
- `crates/i2pr-runtime/src/ntcp2_runtime.rs` `is_globally_routable_unicast`
  — used by `Ntcp2DialScope::Public` and by `Ssu2DialTarget::new_public` in
  `crates/i2pr-runtime/src/ssu2_runtime.rs`. It refuses loopback, RFC1918, CGNAT
  `100.64/10`, benchmarking `198.18/15`, documentation, link-local, broadcast,
  `240/4`, the unspecified address, multicast, IPv6 ULA `fc00::/7`, link-local
  `fe80::/10`, `2001:db8::/32` and IPv4-mapped forms.

## Recorded amendment to the plan's reading

The plan's §5.1 wording does not name a profile restriction. This implementation
**requires `controlled_loopback`** for both operator keys on NTCP2 and refuses them on
`private_lan_qualification` with a field-specific `ConfigSemantic` reason ("...the
private_lan_qualification profile is not widened"). SSU2 does the same. The reason is
§4's invariant 3 read literally: a plan that says the private-LAN profiles are neither
deprecated nor widened may not widen them, and a second key over an RFC1918 profile is
a widening. The operator keys are therefore valid only on the controlled profile, where
`public_bind` replaces the loopback requirement on the bind and `public_dial` selects
the public dial scope.

## Requirement-to-evidence matrix

| §4 invariant | Where it is enforced |
| --- | --- |
| 1. one permission does not widen another | guard `the_permissions_stay_separate` — the activation gate reads neither `publish_bound_address` nor `advertise`; the bind selector reads no dial key; the dial selector reads no bind key. Lane: every one of the four key combinations, per transport, asserting the *other* direction is unmoved |
| 2. the default grants nothing | guard `the_default_posture_is_unchanged` — all four default fns return `false`; the public scope and the public constructor both route through the one public-set rule |
| 3. the private-LAN profiles are not widened | guard `the_private_lan_profiles_are_not_widened` — the NTCP2 RFC1918 arm, the SSU2 `is_private()` test and both config refusals must all survive |
| 4. the four permissions are separate | the key table above, and lane `the_keys_grant_neither_publication_nor_advertisement` |
| 5. Plan 546's predicates are untouched | guard `the_publication_predicates_are_untouched` — `may_publish_bound_address` keeps `bound.ip().is_loopback() || publish_bound_address`, the corroboration recorder keeps calling it, and the floodfill qualification is unchanged |
| 6. Plan 553's guard is not rewritten | `ntcp2_posture_boundary` still passes 22/22, and its rule 2 was widened explicitly for the public scope rather than deleted |
| 7. nothing advertised | guard `nothing_is_advertised` — `specs/support.toml` carries no `advertised = true`, and `router.version` is still `0.9.62` |
| 8. the client listeners are unchanged | guard `the_client_listeners_are_unchanged` — the SAM/I2CP/service-tunnel/console non-loopback binds are still refused, which is the boundary `GUARDRAILS.md:188` governs and this plan does not touch |

## Focused verification

All with `--test-threads=1` and `--locked`:

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-daemon --test transport_address_scope` | 12 passed |
| `cargo test -p i2pr-daemon --test transport_address_scope_boundary` | 14 passed (7 rules, 7 inverted probes) |
| `cargo test -p i2pr-daemon --test ntcp2_posture_boundary` | 22 passed |
| `cargo check -p i2pr-daemon --all-targets` | clean |

## Guard defect found and fixed while landing this plan

The guard's `item_body` helper searched for the first `{` *after* the signature,
even when the signature already ended with the opening brace. For any function whose
body opens with an `if` or a `match` it therefore returned the inner block instead of
the function, which silently turned two rules into checks of the wrong span — and made
`the_probe_fires_when_a_default_turns_on` unable to fire, because it read the *next*
function's body. The helper now treats a signature ending in `{` as its own opening
brace. Two rules and one probe failed before the fix; all fourteen pass after it. This
strengthened the guard: no rule was removed or relaxed to accommodate it.

## WP8 — not run, with the reason and the requirement named

WP8's private-LAN measurement (bind and dial an RFC1918 endpoint with the two operator
keys and observe a real session) was **not run**, and the reason is no longer hardware.
The lab exists and is authorized: three nodes on `192.168.182.0/24`, inventoried in
[`docs/operations/private-lan-lab.md`](../../../docs/operations/private-lan-lab.md).

The reason it was not run is this plan's own admission rule. `public_bind` and
`public_dial` are refused outside `controlled_loopback`, and every LAN node runs the
`private_lan_qualification` profile, so the lab cannot express the keys this plan adds.
Measuring WP8 needs a **`controlled_loopback` node with `public_bind` set**, which is a
different configuration, a different run and its own evidence — not a re-run of the
existing mesh. That is the requirement, stated rather than implied.

It is recorded as not-run rather than simulated, and acceptance does not depend on it:
the lane proves the admission sets exactly, including which literals each permission
does and does not admit, so the measurement would confirm an admission set the guard
already pins rather than compute an unknown value.

## What this plan does not claim

Nothing was published and nothing was advertised. A non-loopback scope is a
precondition, not a claim: no interoperability row moved, `router.version` is still
`0.9.62`, and the inventory's advertised count is still zero.
