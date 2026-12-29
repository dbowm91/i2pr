# Plan 596 closure — the public record installs its classed dual-transport NTCP2 address

**Status: passed — `passed-the-public-record-installs-its-classed-dual-transport-ntcp2-address`.** Infrastructure. ADR 0049. The publication tick on the public trial posture now installs one signed dual-transport RouterInfo whose SSU2 address passes `is_qualified_ssu2_address` and whose NTCP2 address passes `is_published_ntcp2_address`, and a refusal names the failing check and the branch instead of collapsing six checks into `InvalidIdentity`. One bounded live observation on 2026-12-14 observed the classed install with letter `N`, stopped cleanly, left identity `2ec1012d` unchanged, and freed TCP and UDP 17654. Nothing is advertised.

- Plan: `plans/implementation/network-participation/596-the-public-record-installs-its-classed-dual-transport-ntcp2-address.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: `docs/operations/public-trial/ntcp2-classed-install-2026-12-14.txt` (19 lines, sha256 `8f6d72a703567e840659c157918f8803f5ad6d2f3648a5940c7e0af080bf1632`)
- Driver: `tests/integration/network-participation/run-classed-install-observation.sh`
- Checker: `scripts/check-public-join-classed-install-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged
- Data directory: the public-trial directory on this workstation, 311 loaded records at baseline and at shutdown
- Commit: the commit that adds this record. The run used the working tree's production fix and driver before that commit.

## Failing-check reproduction

Plan 592's High finding was a lossy `InvalidIdentity` refusal. The live operator-bind declared-external base record carries the declared global IPv4 host, the bound port, `v=2`, `caps=B`, `s`, and `i`, with no `mtu`; `is_qualified_ssu2_address` requires `caps` to be exactly the family letter (`4` for IPv4) and a canonical `mtu` in `1280..=9000`. The old `install_public_ntcp2_dual_record` passed that base address straight to the builder, so the classed and classless builders both refused at `is_qualified_ssu2_address`, and the caller mapped the refusal to `Ssu2ServiceError::InvalidIdentity` (log: `the public NTCP2 address could not be built reason=InvalidIdentity`).

The reproduction is now a deterministic test, `public_dual_record_live_shaped_base_installs_classed`, that builds the live-shaped operator-bind declared-external record (RFC1918 bind, globally routable declared IPv4, `caps=B`, no `mtu`) and feeds it to the install path. The pre-fix path refused that shape at the SSU2 qualification check before mapping it to `InvalidIdentity` (source and the Plan 592 log), and the test now pins that the live-shaped base installs; it uses the operator-bind shape rather than the pre-qualified fixture.

## Single-source fix

`qualified_public_dual_ssu2_address` in `crates/i2pr-daemon/src/router_i2np.rs` derives the published-form SSU2 address once from the declared-external operator-bind base: it keeps the base's declared host, port, static key `s`, and intro key `i`, sets `v=2`, sets `caps` to the host family letter (`4` or `6`), preserves a valid base `mtu` or uses `SSU2_DEFAULT_MTU` (1280), and then checks the result with the unchanged `is_qualified_ssu2_address`. The qualification rule itself is untouched, the session record's own `caps=B` shape is untouched, and both the classed and classless branches use the same derived address. `install_public_ntcp2_dual_record` now selects `PublicDualRecordBranch` (classed/classless) and returns either `PublicDualRecordInstall` (encoded record, branch, optional class) or `PublicDualRecordError` (one of twelve bounded check tokens plus the branch). Every previous `InvalidIdentity` collapse is replaced by its named check. The publication task logs `check=<token> branch=<classed|classless>` on refusal and `branch=<...>` plus `class_letter=<letter>` on a classed install. `is_published_ntcp2_address` is re-exported from `i2pr-netdb` so the qualification predicate is asserted directly.

The class letter comes only from `CapacityEligibility::issue` and `current_class` for the configured rates and share; a disabled governor or absent eligibility stays classless. `caps=f` stays refused by the unchanged builder authority, and `router.version` stays `0.9.62`.

## Observed live line

The bounded observation ran one process on 2026-12-14 as the only router on the trial data directory, with an uncommitted overlay adding `[bandwidth] enabled=true inbound_bytes_per_second=131072 outbound_bytes_per_second=131072 share_percent=100`. The committed trial file was unchanged, both `publish_bound_address` keys and `ssu2.advertise` stayed false, and the compiled defaults stayed off.

Startup at 18:48:38.283410Z loaded identity `2ec1012d`; the cache loaded 311 records and the post-load baseline was 311. At 18:48:47.845482Z the publication tick logged:

```text
2026-12-14T18:48:47.845482Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed" branch="classed" class_letter=N
```

The driver observed that line, stopped the process, and the daemon logged its graceful shutdown at 18:48:48.317628Z (`allowance_secs=600 transport_sessions=1`). The allowance elapsed at 18:58:49.396830Z (`elapsed_secs=601`), `integration_store_count=311` was recorded at 18:58:49.406479Z, and the process logged `router shutdown cleanly`. TCP and UDP 17654 were free afterwards and the identity file's mtime was unchanged. The raw run log is 586 lines; its line 28 is the classed install.

The sanitized evidence file has 19 fields: `tier=ntcp2-classed-install`, `transition=public_ntcp2_address_installed`, `branch=classed`, `public_ntcp2_install_class=N`, `public_ntcp2_class_install=1`, `bandwidth_bottleneck_kib=128`, `bandwidth_share_percent=100`, `bandwidth_letter=N`, `local_caps_f=0`, `router_version=0.9.62`, `ssu2_qualified=1`, `ntcp2_qualified=1`, `identity_stable=1`, `install_before_shutdown=1`, `observation_seconds=10`, `participation_default=0`, `second_router=0`, `published_lan_host=0`, and `shutdown=1`.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Qualification rules do not move | `is_qualified_ssu2_address` / `is_published_ntcp2_address` unchanged; the fix derives the qualified published address and checks it through the same predicate |
| Published dual record is qualified on both transports | `public_dual_record_live_shaped_base_installs_classed` and `..._classless` assert `is_qualified_ssu2_address` and `is_published_ntcp2_address`; live evidence `ssu2_qualified=1 ntcp2_qualified=1` |
| Declared host, bind rules, `router.version` unchanged | external host remains globally routable, both `publish_bound_address` keys and `ssu2.advertise` false, `router_version=0.9.62`, `published_lan_host=0` |
| No false letter and no `caps=f` | class letter only from `CapacityEligibility`; classless test and `public_bandwidth_letter_builder_refuses_smuggled_floodfill_flag`; live `local_caps_f=0` |
| A refusal names its check and branch | `public_dual_record_refusals_name_their_check_and_branch` asserts distinct sanitized token plus branch for every refusal path; publication log prints check and branch |
| Observation is real | `public_ntcp2_class_install=1` accepted only from an observed classed line before shutdown; checker self-test rejects classless/late/post-shutdown/derived-only claims |
| Internal seeded caps change is explicit | the session record keeps `caps=B`; only the published dual record's derived SSU2 address carries the family letter and `mtu`, documented in the function comment and this record |
| Bounded live observation | one process, classed install 9 seconds after startup, clean shutdown at 18:58:49Z, ports free, identity unchanged |
| Tests and self-tests pass | see Verification |
| Nothing advertised | `specs/support.toml` unchanged; tooling inventory and registry drift checks report zero advertised |

## Verification

Local, this working tree, 2026-12-14. Not CI. The workspace floor in `AGENTS.md` was not run for this plan.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib public_dual_record -- --test-threads=1` | exit 0, 3 passed |
| `cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 2 passed |
| `cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 5 passed |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0, 43 passed, 1 ignored |
| `bash scripts/check-public-join-classed-install-evidence.sh --self-test` | exit 0, `self-test ok` |
| `bash scripts/check-public-join-classed-install-evidence.sh docs/operations/public-trial/ntcp2-classed-install-2026-12-14.txt` | exit 0, `evidence: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, `self-test ok` |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash -n tests/integration/network-participation/run-classed-install-observation.sh` | exit 0 |
| `bash -n scripts/check-public-join-classed-install-evidence.sh` | exit 0 |
| `cargo fmt --all --check` | exit 0 |
| `python3 scripts/check-tooling-inventory.py` | exit 0 |
| `python3 scripts/check-comment-hygiene.py` | exit 0 |

The observation driver has no separate `--self-test` flag; it was validated with `bash -n`, an overlay-preparation dry run using `--binary /bin/false` that confirmed only `[bandwidth]` was added and both `publish_bound_address` keys stayed false, and the bounded live run above.

## Compatibility

No wire-format change to SSU2 or NTCP2. The published RouterInfo is the same signed record shape with a qualified SSU2 address and, when the governor derives a class, the class letter; the NTCP2 address is unchanged in shape. The operator-bind session record still carries `caps=B`, so peer-test and relay runtime behavior and their gates are unchanged. No config schema change, no new dependency, no listener or task change. The committed trial file is unchanged and defaults stay off. `RouterInfo` validation, freshness, qualification, and reachability rules are unchanged.

## Unblock audit

Plan 596 closes passed. It repairs Plan 592's High finding but does not unblock or rewrite Plan 592 (`blocked-exploration-slow`), Plan 588 (`blocked-no-unsolicited-build`), Plan 595 (`blocked-integration-not-established`), Plan 587 (ready), Plan 574 (registered), or Plan 577 (`blocked-peer-test-not-confirmed`). Plans 435, 493, and 494 keep their blockers. Plan 597 remains its own corrective for shutdown admission and the tier label. Plan 602 is the successor to blocked Plan 595 and references this passed install. No other plan gains a completion claim from this record. Nothing is advertised.

## What this plan does not claim

No transit window, no inbound transit build, no forwarded cell, no bandwidth-letter claim for Plan 595's gate, no advertisement, and no second router. The live observation proves the classed dual-transport install on the declared-external trial posture; it does not prove reachability, a confirmed peer test, public addressability, or any capability beyond `router.version` `0.9.62`. The class `N` is derived and observed for the configured 131072 B/s rates and 100% share only, not a claim about other configurations. The derived published SSU2 address changes the record's internal SSU2 capability field from the session record's `caps=B` to the family letter and adds `mtu`; runtime role gates and peer-test behavior are unchanged.

## Findings

None at critical or high. Low: the observation driver is a dedicated script beside the transit-window driver because the transit driver always applies its gate and window; the classed install is a publication-tick observation, not a transit run. Low: the runtime install refusal logs `check` from the typed runtime error alongside `branch`, while the builder refusal logs the bounded `PublicDualRecordCheck` token directly; both paths name the branch and no secret. Low: the session record's internal `caps=B` shape is intentionally preserved, so a reader comparing the session record to the published record sees the published family letter plus `mtu`; the function comment and this record document that choice.
