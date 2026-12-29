# Plan 571 — one SSU2 session to a public floodfill

**Status:** blocked-session-not-measured. See `plans/closure/network-participation/571-status.md`. Plan 570 is closed. No authorized public-egress measurement exists.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plan 570 (reseeded floodfills are dial candidates). **Also requires** an operator-authorized host with public egress. The private LAN (`192.168.182.0/24`) cannot produce this result: ADR 0043 R1 needs a peer whose RouterInfo names a non-RFC1918 address.

## 1. Objective

On one authorized run, the router reseeds from operator-configured HTTPS SU3 sources, opens one SSU2 session to a floodfill taken from that bundle, and completes one RouterInfo-kind DatabaseLookup whose reply names that same session.

That is ADR 0043 R1. It is not addressability (R2) and not an advertisement (R3).

## 2. Why ready

Not executable yet. Plan 570 must close first, because this lane's peer has to be a record the reseed ingest selected. The dial permission itself is closed: Plan 557, `daemon_dial_target_for_profile`.

The lookup engine already emits a RouterInfo-kind DatabaseLookup (`crates/i2pr-daemon/src/netdb_participation.rs`, `the_lookup_kind_is_the_router_info_kind`). `[netdb] exploration_enabled` stays false (ADR 0042 D2). This plan sends one lookup to the peer it just dialed. It does not turn the exploration job on.

Reference behavior, for the oracle and not as code to port:

- i2pd 2.61.0 connects to a floodfill from the reseeded set and sends NetDB traffic on that session (`libi2pd/NetDb.cpp` `Start`, `libi2pd/RouterContext.cpp` `Publish` direct arm). The direct arm is the one this plan matches. The exploratory-tunnel arm is Plan 433.
- The I2P network-database overview: a router reaches a floodfill that advertised itself, over the address in that floodfill's RouterInfo (`https://geti2p.net/en/docs/overview/network-database`).
- Emissary's public embedding guide enables SSU2 and NTCP2 together and reseeds before the router starts. This plan enables SSU2 only. Plan 553 stands. Emissary source stays excluded (ADR 0028, ADR 0041).

## 3. Current implementation evidence

No public session has been measured. ADR 0043 records R1 as unmeasured because the authorized hosts have no public peer. Plan 561 measured R2-LAN on RFC1918 addresses with `[floodfill] lab_peers`. That measurement is a different tier and is not reused as R1.

## 4. Invariants

1. **One session, one lookup, one peer from the reseed bundle.** A second peer, a tunnel build, or a DatabaseStore of this router's own record is out of scope.
2. **Missing environment fails.** The live test is `#[ignore]`. An explicit run without the environment variables exits as a failure. It does not skip, return success, or substitute the private LAN.
3. **Routine CI does not run it.** The floor does not gain an `--ignored` public step. `AGENTS.md` forbids public I2P traffic in routine acceptance; this lane is the named exception and stays manual.
4. **Sanitized evidence only.** Counts and hashes. No raw RouterInfo, no destination, no key, no full identity, no reseed URL with a query or userinfo.
5. **No advertisement and no default flip.** `public_dial` is set in the lane's own config. The shipped defaults stay off. `router.version` stays `0.9.62`. `caps=f` is not published.
6. **The peer must have been selected, not configured as an address.** A hardcoded floodfill IP is a stop condition. The dial address comes from the ingested RouterInfo (Plan 570).
7. **Stock peers are unmodified.** No patch, no helper that calls a private i2pd or Java transport API.

## 5. Scope

### 5.1 In scope

- An ignore-gated daemon test and a checker with negative controls.
- Operator config for the run: `[reseed] enabled` with at least two HTTPS sources and their anchors, `[ssu2] enabled` on `controlled_loopback` with `public_dial = true`, `[netdb] enabled`. `public_bind`, `publish_bound_address`, and every advertisement key stay false.
- The success oracle: SSU2 session established to a router hash that the reseed ingest admitted as a floodfill, then one RouterInfo-kind lookup on that session answered with a DatabaseStore or a DatabaseSearchReply, correlated to the lookup id.
- A sanitized evidence file the checker accepts only when those counts are present and the forbidden keys are absent.

### 5.2 Out of scope

- Publishing this router's RouterInfo (Plan 572).
- Exploratory or client tunnels, SAM, I2CP (Plan 433).
- NTCP2 (Plan 435).
- Turning on exploration, peer test, transit, or floodfill (ADR 0042 D2–D4).
- IPv6. `ssu2_ipv6_interop` stays debt.
- Retrying a failed public run with the same binary and the same bundle. One causal attempt. A source defect found by the attempt is fixed inside this plan and rerun once. A second unrelated failure stops.

### 5.3 Explicitly refused

- `|| true`, `continue-on-error`, a missing-env early success, a fake public address on loopback, or the private LAN labeled as R1.
- Logging the reseed bundle or the remote RouterInfo.
- Raising `router.version` so a peer will admit the lookup.

## 6. Required production changes

None are authorized in advance. If the authorized run shows the session or the lookup failing for a source reason, the fix lands here, with a deterministic regression that does not open a public socket, and the live row is rerun once.

If the run fails because the floodfill's only usable address is NTCP2, that is a counted skip (Plan 570) and the lane tries the next selected SSU2 floodfill within the same attempt budget (at most the peer pool's existing dial ceiling). It does not enable NTCP2.

## 7. Work packages

1. **WP1 — the gate.** Environment variables name the config path and the evidence output path. Absent variables fail the ignored test. Present variables that point at a private-LAN profile or at `public_dial = false` fail before any dial.
2. **WP2 — the checker.** Rejects a file that claims R1 without a session count and a correlated lookup count, rejects raw RouterInfo bytes, rejects `caps=f` on the local record, and rejects an evidence file produced without the ignore gate. `--self-test` covers each rejection.
3. **WP3 — one authorized run.** Record the commit, the reseed source count (not the URLs), the selected peer hash prefix (8 hex chars), session established or the typed dial error, lookup reply type, and correlation. Stop at the first missing stage.
4. **WP4 — closure.** Pass only if WP3 produced the oracle. Otherwise close blocked with the stage, and do not mark R1 measured in ADR 0043's table from this record until a pass exists. The ADR is not edited on a blocked close.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Dial refusal, handshake failure, and lookup timeout are distinct counts. The process exits non-zero. It does not fall through to a local peer.

**Cancellation.** The run has a bounded deadline (the existing publication dial timeout, not a new one). On deadline the sessions drop and the evidence file records the stage reached.

**Restart.** One process. A crash is a failed attempt, not a second try, unless WP3's source fix is the cause of the rerun.

**Contention.** The peer-pool ceiling already bounds dials. This lane does not raise it.

## 9. Compatibility and migration

The lane's config is a file the operator writes. It is not an example that validates as a public join in the tree: `anchors/reseed-sources.example.toml` stays the layout Plan 551 shipped. No shipped default changes.

## 10. Required tests

- Checker `--self-test`, including the negative controls in WP2.
- The ignore-gated test compiles in an ordinary `cargo test` and is not executed there.
- An explicit run with the environment unset fails.
- The live run, once, when the operator supplies the environment.

## 11. Exact verification commands

Ordinary (must pass without a public host):

```text
cargo test --locked -p i2pr-daemon --test <lane> -- --test-threads=1
bash scripts/check-public-join-r1-evidence.sh --self-test
```

The test name and the checker name are fixed when they land. The ordinary command skips the ignored test and the checker self-test does not read a live evidence file.

Authorized run (operator host only):

```text
cargo test --locked -p i2pr-daemon --test <lane> -- --ignored --exact --test-threads=1
bash scripts/check-public-join-r1-evidence.sh <evidence-file>
```

Missing environment on the ignored command is a failure.

## 12. Documentation updates

- Closure record.
- Registry and roadmap rows.
- On a pass only: a dated note in the closure that R1 was measured, with the sanitized counts. `specs/support.toml` stays unadvertised. ADR 0043 is amended by a new ADR if a later plan wants the decision table updated; this plan does not rewrite ADR 0043.

## 13. Acceptance criteria and stop conditions

**Acceptance.** The checker accepts the evidence file from the one run. The local record carried no `f`. The dialed hash was present in the reseed ingest set.

**Stop** when the first stage is missing and the cause is not a defect in this tree's dial or lookup path (peer rejected `0.9.62`, floodfill offered no SSU2 address, operator environment withdrawn). Record the stage. Do not raise the version and do not enable NTCP2 inside the stop.

## 14. Closure evidence required

`plans/closure/network-participation/571-status.md` with the command, the commit, the sanitized counts, and an explicit statement that routine CI did not send the traffic. A blocked close names the stage and does not unblock Plan 572.

## 15. Handoff notes

Plan 572 consumes a pass here plus Plan 549. Plan 433 is not unblocked by one lookup: it still requires multihop application payloads. Plan 493 is not unblocked: R1 is one family, outbound, and not a selection of this router by a stock peer.
