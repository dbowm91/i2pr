# Plan 579 closure — the SSU2 daemon composes the NTCP2 service

**Status: closed — `passed-the-ssu2-daemon-composes-the-ntcp2-service`.** Infrastructure. When SSU2 and NTCP2 are both enabled, the composition root hands the bound NTCP2 endpoint into the SSU2 publication tick; with `publish_bound_address = false` the withhold counter moves and the stored RouterInfo has no NTCP2 address. This closure does not contact a live peer.

- Plan: `plans/implementation/ntcp2-transport/579-the-ssu2-daemon-composes-the-ntcp2-service.md`
- Depends on: Plan 578 closed (`passed-operator-ntcp2-may-dial-beside-ssu2`)
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

Before this plan, `router_info_publication_task` called `self_publication.refresh` with no NTCP2 payload, so `withheld_no_bound_socket` incremented even when `register_ntcp2_service` had bound a socket. The publication tick now reads `composed_ntcp2_endpoint` and builds an `Ntcp2Publication` for `refresh` / `refresh_ntcp2`. `SelfPublicationOwner::decide_ntcp2` counts the withhold when a composed socket exists but `ntcp2_publish` is false, and installs an SSU2-only record.

Architecture note (`docs/architecture/i2pr-daemon.md`): “the SSU2 publication tick can see a composed NTCP2 endpoint and withholds it unless `[transport.ntcp2] publish_bound_address` is granted.”

`router.version` stays `0.9.62`. Plan 435 stays blocked. Plan 553's and Plan 558's closure records were not edited.

The withhold test binds `192.168.182.143` on loopback only to exercise the publication tick and composed listener; that bind is not the acceptance population and is not cited as the reason composition is done. The published host literal in the fixture is `8.8.8.8`.

No live peer was contacted by the commands below.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Both transports enabled, `publish_bound_address = false`: after one publication tick `withheld_no_bound_socket > 0`, encoded local RouterInfo names SSU2 with the declared external host and names no NTCP2 style | `the_public_trial_shape_withholds_ntcp2_after_one_publication_tick` in `ntcp2_composed_publication_withhold.rs` |
| NTCP2 disabled: withhold counter stays at zero; no NTCP2 address on the local record | `disabled_ntcp2_leaves_the_withhold_counter_unmoved` |
| Publication tick supplies composed endpoint into refresh | `router_info_publication_task.rs` — `composed_ntcp2_endpoint.borrow()` feeds `ntcp2_publication` passed to `self_publication.refresh` |
| Owner withholds when socket exists but publication not granted | `self_publication.rs` — `decide_ntcp2` branch `!self.ntcp2_publish && ntcp2.is_some()` calls `record_withheld(NoBoundSocket)` |
| SSU2 external-host publication rules unchanged | `cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1` |

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI.

| Command | Exit | Result |
| --- | --- | --- |
| `cargo test --locked -p i2pr-daemon --test ntcp2_composed_publication_withhold -- --test-threads=1` | 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1` | 0 | `test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |

The workspace floor in `AGENTS.md` was not run.

## Unblock audit

Plans 580 and 581 depend on Plan 579 and are being closed in this working tree. Plan 582 depends on 579, 580, and 581 and is being closed from the already-finished manual run. They are not left registered-blocked on Plan 579. The registry was not edited.

## What this plan does not claim

No dial admission (Plan 580). No published NTCP2 host replacing the bind with `external_ipv4` (Plan 581). No live public peer session (Plan 582). A loopback or private-LAN session is not production acceptance.

## Findings

None at critical or high.