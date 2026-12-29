# Plan 578 closure — operator NTCP2 may dial beside SSU2

**Status: closed — `passed-operator-ntcp2-may-dial-beside-ssu2`.** Invariant. An operator config may enable NTCP2 outbound beside the public SSU2 trial keys; the posture guard accepts that shape while defaults still bind no NTCP2 socket and publish no NTCP2 address. This closure does not dial a peer and does not open a socket.

- Plan: `plans/implementation/ntcp2-transport/578-operator-ntcp2-may-dial-beside-ssu2.md`
- ADR: `docs/adr/0048-either-transport-participation.md`
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

Plan 553 pinned SSU2-only production with no operator exception. ADR 0048 records that an operator may opt in beside the SSU2 public keys when `transport.ntcp2.enabled = true`, `qualification_profile = "controlled_loopback"`, `public_dial = true`, `listen_port` is at least 1024, and `publish_bound_address = false`. Config normalization accepts that combined shape and still refuses `publish_bound_address = true` on a public path whose NTCP2 bind is not globally routable. `specs/CONFORMANCE.md` carries an ADR 0048 paragraph. `router.version` stays `0.9.62`. `specs/support.toml` gains no `advertised = true`. Plan 435 stays blocked. Plan 553's closure file was not edited.

`docs/operations/public-trial/i2pr.toml` now has an `[transport.ntcp2]` block because Plan 582 added it. Plan 578's tests do not require that file edit; this closure did not modify the trial file.

No socket was opened by the commands below. They are parse tests and a source-scan guard.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| NTCP2 opt-in beside SSU2 public keys (`public_bind`, `public_dial`, `external_ipv4`) parses; bind is not the published host; fixture does not require an operator address | `the_ntcp2_opt_in_beside_ssu2_public_keys_is_accepted` |
| `publish_bound_address = true` on a non-routable public NTCP2 bind fails at parse | `a_non_routable_public_bind_cannot_be_published` |
| A published host of loopback or RFC1918 on the public path is refused | `a_loopback_or_rfc1918_published_host_is_a_refusal` |
| Private-LAN profile RFC1918 NTCP2 bind stays valid (Plan 496) | `the_private_lan_rfc1918_bind_stays_valid` |
| Default stays off: helpers default false/disabled/0, activation refuses the default shape | `the_default_configuration_opens_no_ntcp2_surface` |
| Combined public-trial TOML parses beside SSU2 keys | `config::tests::ntcp2_opt_in_parses_beside_ssu2_public_trial_keys` |
| Nothing advertised; conformance names ADR 0048 | `nothing_is_advertised_and_the_matrix_matches_the_posture`, `the_ntcp2_opt_in_beside_ssu2_public_keys_is_accepted` (Conformance asserts) |
| Plan 553 guard probes still fire on regressions | inverted probes in `ntcp2_posture_boundary` (for example `the_probe_fires_when_the_default_turns_on`, `the_probe_fires_when_an_ntcp2_surface_is_advertised`) |

Conformance paragraph (one sentence): “The default stays NTCP2 off: a configuration that omits the NTCP2 block binds no NTCP2 listener and publishes no NTCP2 address.”

`git diff --stat -- plans/closure/ntcp2-transport/553-status.md` is empty.

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI.

| Command | Exit | Result |
| --- | --- | --- |
| `cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1` | 0 | `test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --lib ntcp2_opt_in_parses_beside_ssu2_public_trial_keys -- --test-threads=1` | 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1041 filtered out` |

The workspace floor in `AGENTS.md` was not run.

## Unblock audit

Plan 579 and Plan 581 listed Plan 578 as a hard dependency. They are being closed in this same working tree by other work, so they are not left registered-blocked on Plan 578. No other plan was moved to ready in this closure. The registry was not edited.

## What this plan does not claim

No NTCP2 listener is composed into the SSU2 publication tick (Plan 579). No dial admission (Plan 580). No published NTCP2 host bytes (Plan 581). No live peer (Plan 582). No stock interoperability (Plan 435). Controlled-loopback product passes are not promoted as production evidence.

## Findings

None at critical or high.