# Plan 575 closure — SessionConfirmed names the address public peers see

**Status: closed — `passed-sessionconfirmed-names-the-address-peers-see`.** Infrastructure. On a public-internet bind that is not globally routable, the RouterInfo carried in SessionConfirmed names `ssu2.external_ipv4` and `ssu2.port`, or i2pd's unpublished SSU2 address. It does not name the LAN bind. This closure does not say a peer accepted the session.

- Plan: `plans/implementation/network-participation/575-sessionconfirmed-names-the-address-peers-see.md`
- ADR: `docs/adr/0047-public-session-address.md`
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

The 2026-12-08 trial put `192.168.182.143` in SessionConfirmed. Pinned i2pd and Java I2P drop that record before the data phase. The router now has optional `ssu2.external_ipv4`, absent by default. When it is set and the bind is not globally routable, the operator-bind record carries that host, the configured port, `v=2`, the static key, the intro key, and caps `B` (`BC` only while the introducer role is live). When the key is absent, the record carries port, `v=2`, static key, intro key, and caps `4`, and it carries no host. A firewalled peer-test result suppresses the declared host and the next installed record is that unpublished form. `ObservedUnconfirmed` does not.

`external_ipv4` is refused when it is not a globally routable IPv4, when `publish_bound_address` is set, when the profile is private LAN, and when the bind is already globally routable. Private-LAN identity generation still names its RFC1918 bind. `router.version` stays `0.9.62`. NTCP2 stays off. Floodfill stays off. `Cargo.lock` was not edited.

No live peer was contacted by the commands below.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Declared host `8.8.8.8:17654` is encoded and `192.168.182.143` is not | `controlled_identity_rejects_non_loopback_and_zero_port` |
| Absent key encodes no host, and encodes port, `i`, `s`, `v=2`, and caps containing `4`; the parser accepts it | the same test, and `parses_unpublished_address_with_port_intro_and_ipv4_caps` |
| `192.168.182.143`, `127.0.0.1`, `0.0.0.0`, and `203.0.113.1` are refused; `publish_bound_address` and the private-LAN profile are refused | `ssu2_external_ipv4_refusals_and_acceptance` |
| Install gate accepts `8.8.8.8` on an RFC1918 socket and rejects the LAN host while `publish_bound_address` is false | `install_gate_accepts_declared_external_and_refuses_lan_host` |
| A firewalled verdict removes the declared host; `ObservedUnconfirmed` does not | `firewalled_reinstall_drops_declared_external_host`, `firewalled_suppression_installs_unpublished_record_without_host`, `observed_unconfirmed_leaves_declared_external_host_installed` |
| Private-LAN identity still names its RFC1918 bind | `private_lan_identity_still_names_rfc1918_bind` |
| Trial file names a freshly read public IPv4 and keeps the LAN bind | `docs/operations/public-trial/i2pr.toml`; `curl -4 -fsS https://api.ipify.org` returned `96.236.59.180` on 2026-12-08 |

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI.

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-transport-ssu2 --lib` | 169 passed |
| `cargo test -p i2pr-runtime --lib install_gate_accepts` | 1 passed |
| `cargo test -p i2pr-runtime --lib firewalled_suppression` | 1 passed |
| `cargo test -p i2pr-runtime --lib observed_unconfirmed` | 1 passed |
| `cargo test -p i2pr-daemon --lib firewalled_reinstall` | 1 passed |
| `cargo test -p i2pr-daemon --lib ssu2_external_ipv4` | 1 passed |
| `cargo test -p i2pr-daemon --lib controlled_identity` | 2 passed |
| `cargo test -p i2pr-daemon --test public_join_membership_boundary` | 1 passed |
| `cargo test -p i2pr-daemon --test router_info_publication_address_boundary` | 30 passed |
| `cargo fmt --all` | applied before the test run |

The subagent that landed the address forms also reported `cargo fmt --all --check` clean, `i2pr-daemon --lib config` 148 passed, `ssu2_introducer_publication_boundary` 32 passed, `ssu2_only_reachability_boundary` 16 passed, `i2pr-runtime --lib` 141 passed, `parses_unpublished` 2 passed, `check-comment-hygiene.py` clean, and `check-doc-paths.py` passed. Those extra commands were not re-run after the later outbound-delivery log. The workspace floor in `AGENTS.md` was not run.

## Unblock audit

Plan 575 does not unblock Plan 571, Plan 572, Plan 493, or Plan 494. Plan 571 stays blocked at `session-not-measured`. Plan 572 stays blocked at `delivery-status-not-measured` on Plan 549 and Plan 571. Plans 493 and 494 stay blocked. ADR 0042 D1 stays unimplemented.

Plan 576 listed Plan 575 as its hard dependency. That dependency is now closed, so Plan 576 moves to active for its one authorized run. Plan 574 stays registered. Its bar is unchanged.

## What this plan does not claim

No public peer was contacted. No DatabaseLookup was answered. No ACK was observed. `ssu2_outbound_dial_established` is not acceptance.

## Findings

None at critical or high.

Low: the declared-host caps are `B`, plus `C` only while the introducer role is live. The public trial does not enable that role.
