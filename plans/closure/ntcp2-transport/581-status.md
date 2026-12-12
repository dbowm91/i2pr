# Plan 581 closure — an NTCP2 address names the external host or no host

**Status: closed — `passed-an-ntcp2-address-names-the-external-host-or-no-host`.** Infrastructure. On a public path, a published NTCP2 address names `ssu2.external_ipv4` and the NTCP2 listen port, or the address is withheld. It does not name the bound socket when that socket is not globally routable. The private-LAN path still names its RFC1918 bind.

- Plan: `plans/implementation/ntcp2-transport/581-an-ntcp2-address-names-the-external-host-or-no-host.md`
- ADR: `docs/adr/0048-either-transport-participation.md`
- Depends on: Plan 578 closed, Plan 579 closed.
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

`published_ntcp2_address` in `crates/i2pr-daemon/src/router_i2np.rs` takes `PublishedNtcp2HostPolicy::PublicDeclaredExternal { external_ipv4 }` on the public path or `PublishedNtcp2HostPolicy::BoundEndpoint` on the private-LAN path. A public grant with `external_ipv4 = 8.8.8.8` encodes `host=8.8.8.8` and the listen port while the socket remains bound to `192.168.182.143`. The same grant with the key absent returns `PublishedNtcp2Outcome::Withheld`. The private-LAN policy encodes the bound endpoint (`192.168.10.25` in the fixture). No test encodes `192.168.182.143` as a public NTCP2 host. `router.version` stays `0.9.62`. Plan 496's closure was not edited.

No live peer was contacted by the commands below.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Public grant encodes declared external host and listen port | `the_public_path_encodes_the_declared_external_host` — `ntcp2_host == Some("8.8.8.8")`, port `17654`; bind is `192.168.182.143` |
| Public grant without external host encodes no NTCP2 address | `the_public_path_without_external_encodes_no_host` — `PublishedNtcp2Outcome::Withheld` |
| Private-LAN path still encodes RFC1918 bind | `the_private_lan_path_encodes_the_rfc1918_bind` — `host == "192.168.10.25"` |
| No public NTCP2 host is `192.168.182.143` | `the_public_path_encodes_the_declared_external_host` — `assert_ne!(ntcp2_host(&address), Some("192.168.182.143"))` |
| SSU2 address-boundary suite unchanged | `router_info_publication_address_boundary` 30 passed |

## Spec anchor

`specs/protocols/03-ntcp2.md` states:

> On a public path, a published NTCP2 address names `ssu2.external_ipv4` and `transport.ntcp2.listen_port`; when that declaration is absent the address is withheld and the NAT bind is not substituted.

No support claim.

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI. The `AGENTS.md` workspace floor was not run.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --test ntcp2_published_host_boundary -- --test-threads=1` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1` | `test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |

## Unblock audit

Plan 582 depends on Plan 580 and Plan 581. Both dependencies are now closed. Plan 582 is being closed from an already-finished manual run. Do not mark Plan 435 passed. Plan 496's closure was not edited.

## What this plan does not claim

No inbound NTCP2 session on the public host. No publication enabled in the trial file. No support-inventory change.

## Findings

None at critical or high.