# Three-node private-LAN address-scope and evidence measurement — 2026-12-06

**Diagnostics record, not a plan of record.** This records what three `i2pr`
routers did on the operator's private LAN while running the tree Plans 557-560
were closed against. It claims nothing about a stock router, a public network,
or any capability letter.

## Purpose

Plans 557-560 changed what a router may **say** about itself: an operator
address scope (`public_bind`, `public_dial`), a publication authority
(`publish_bound_address`), and an evidence gate on the capability letter. Three
of those four statements are refused outside `controlled_loopback`, so a lab
that runs `private_lan_qualification` cannot express them — the interesting
result is not that the mesh still works, but **which gates refuse, on hardware,
with which message**, and that the refusal is the only thing that happens.

## Builds

| Node | Build | SHA-256 | Notes |
| --- | --- | --- | --- |
| A `192.168.182.20` | CI `build-i2pr-arm64.yml`, run `47643169676`, release | `0a6881bf10de22119ebfa9a32da4a6db5091f1002f47bc5431e425b7094766bb` | tarball `d96a9739da7c68d02d63de43451fd4f81d1e76f69b1acb497020e78cb789f679`, `--locked`, toolchain 1.95.0, runner `ubuntu-22.04-arm` (glibc 2.35) |
| C `192.168.182.8` | the same artifact | the same hash | installed over `i2pr`, previous binary kept as `i2pr.prev` |
| B `192.168.182.143` | local `cargo build --locked -p i2pr-daemon --bin i2pr` (debug) | `e524b984477ccb6c09017601514e56b8f1a8573f03bdd32cf3dd6f9638f32ed1` | the measurement host; debug/release differs in timings, not behaviour |

All three run tree `5226a192`, whose `crates/` tree is `d01644c5`. The artifact is
pinned to the commit it was built from: the arm64 binary was **not** compiled on
either SBC, which is the operator's rule for this lab (1 GB RAM) and is why the
CI route exists.

## Topology

| Node | Host | Address | Role in the mesh | Config |
| --- | --- | --- | --- | --- |
| A | aarch64, Ubuntu 22.04.5 | `192.168.182.20` | requests the floodfill role | `~/i2pr-lan.toml` |
| B | x86_64, this workstation | `192.168.182.143` | client peer | `~/i2pr-lan-b.toml` |
| C | aarch64 Raspberry Pi, Ubuntu 24.04.5 | `192.168.182.8` | client peer; also serves this network's DNS | `~/i2pr-lan-c.toml` |

Every node runs `[ssu2] enabled = true`, `[transport.ntcp2] enabled = true`,
`qualification_profile = "private_lan_qualification"`, `peer_pool = true`, and
`peer_test = true`. Ports are SSU2 UDP `19100` and NTCP2 TCP `19101` on each
host. Node C was restarted on the new binary; its DNS role is a separate service
and was not touched or exercised.

## Procedure

1. Each node started once to export its own RouterInfo to
   `<data_dir>/export/<router-hash>`.
2. The three exports were copied out of band to every node's
   `netdb/routers/<router-hash>` (mode `0600`), which is the lab's standing
   handoff: nothing here trusts the wire for identity.
3. All three were stopped with `SIGINT` on the exact PID and restarted within
   about 30 seconds of each other, so no node began with an empty peer set.

Each node then logged `bootstrap pipeline completed … record_count=3`, which is
two live peers plus the node's own record.

## Measured: the operator scope refuses on a lab profile (Plans 557, 558)

Three probe configs, each a full `i2pr run --config`, on node A's arm64 binary.
None of them binds anything: the refusal happens while the configuration is
normalized, before a socket exists.

| Probe | Exit | Message |
| --- | --- | --- |
| `[transport.ntcp2] public_bind = true` | **12** | `invalid transport.ntcp2.public_bind: the operator address-scope keys require the controlled_loopback profile; the private_lan_qualification profile is not widened` |
| `[ssu2] public_bind = true` | **12** | `invalid ssu2.public_bind: the operator address-scope keys require the controlled_loopback profile; the private_lan_qualification profile is not widened` |
| `[transport.ntcp2] publish_bound_address = true` | **12** | `invalid transport.ntcp2.publish_bound_address: publishing the bound address requires the controlled_loopback profile; the private_lan_qualification record is never published` |

Exit `12` is `ExitCode::ConfigSemantic` (`crates/i2pr-daemon/src/error.rs:23`).
Each message names the key and the profile, so an operator reading only the
line knows both what was refused and why — which is the whole of Plan 557's
WP8 for a lab that cannot enable the key.

## Measured: the capability letter is withheld without evidence (Plan 560)

| Fact | Value |
| --- | --- |
| `i2pr advertisement verify --config ~/i2pr-lan.toml`, node A | exit **12** — `advertisement refused: no-record (rows=0, families=0, inbound_families=0, declared_tier=none)` |
| `capability letter withheld: no verified advertisement evidence reason="no-record"`, node A | **1** |
| the same line on nodes B and C | **0** each |

Node A is the only node that requests the role (`[floodfill] enabled = true`),
and it is the only node that logs the withholding. That is the control worth
recording: the gate fires on a **claim**, not on every router, so the rule did
not quietly acquire a broader meaning on its way into the daemon.

## Measured: the reachability ladder and the three-party peer test (Plan 559)

Each node climbed the same three rungs, and the transition line names the class
set at every step:

| Transition | `supporting_classes` | `supporting_class_set` | Missing after it |
| --- | --- | --- | --- |
| `None -> ObservedUnconfirmed` | 1 | `local-configured-bind` | `authenticated-peer-observed-address`, `validated-path`, `peer-test-result`, `relay-firewalled-signal` |
| `-> CandidateReachable` | 2 | adds `authenticated-peer-observed-address` | `validated-path`, `peer-test-result`, `relay-firewalled-signal` |
| `-> Reachable` | 3 | adds `peer-test-result` | `validated-path`, `relay-firewalled-signal` |

Three of five classes is this topology's ceiling: `validated-path` needs a
correlated request/reply the lab cannot produce (§ below), and
`relay-firewalled-signal` needs a peer behind a firewall accepting a relay.

## Measured: publication has no target

Every node logs `router_info_publication … outcome=RefusedNoTarget` (**1** per
node), and the gate in front of it reports `publication_material_refused` before
the ladder reaches its floor. The reason is structural, not a defect:
`floodfill::is_normal_qualified_address` requires `is_publicly_routable_host`,
which refuses `is_private`, so an RFC1918 bind can never supply the floodfill
target a publication needs.

## Not measured, and why

1. **ADR 0043 D3 R2-LAN.** It needs a peer's real `DeliveryStatus` for a
   published record naming a non-loopback address, and there is no floodfill
   target on this LAN (previous section). Unblocking it needs a routable lab
   address or a lab-scoped floodfill eligibility rule; the latter is a capability
   decision and needs its own plan-of-record.
2. **A published NTCP2 address.** Plan 558's authority is expressible only under
   `controlled_loopback`, and the live composition binds no NTCP2 transport
   service, so there is nothing to publish — recorded in
   `plans/closure/ntcp2-transport/558-status.md` §WP8 with the refusal measured
   above.
3. **Stock-peer corroboration.** No stock router was involved in this run. The
   two reference families stay unconfirmed, which is why no evidence record
   exists and why the letter is withheld.

## What this record corrects

`plans/closure/network-participation/559-status.md` previously stated that the
reachability tracker exposes no class composition, and therefore claimed no
per-class attribution. On this tree each transition line carries
`supporting_class_set`, so the class added at each rung **is** observable. What
remains unavailable is the composition of a steady-state snapshot — only the
transition carries the set. The closure record was corrected to claim exactly
that much and no more.

## Observation window

Window: **2026-12-06T11:29:56Z to 12:00:10Z** (30 minutes), all three nodes live
throughout, sampled six times.

| Fact | A (`.20`) | B (`.143`) | C (`.8`) |
| --- | --- | --- | --- |
| `three_party_peer_test_started` | 3 | 3 | 3 |
| `three_party_peer_test_outcome outcome="direct_reachability_confirmed"` | 3 | 3 | 3 |
| refusals (any other outcome) | 0 | 0 | 0 |
| `peer_test_round_trip_completed` | 6 | 6 | 6 |
| `peer_test_answer_sent` | 6 | 0 | 12 |
| `publication_material_refused` | 4 | 1 | 1 |
| `RefusedNoTarget` | 1 | 1 | 1 |
| `capability letter withheld` | 1 | 0 | 0 |

**9 of 9** three-party attempts confirmed, none refused. Two counts need a word,
because an unqualified number would mislead:

- `capability letter withheld` is **1** on node A and stays 1 however often the
  rule refuses, because the state logs a *changed* reason and the reason never
  changed; the counter behind it increments per claim, the line does not. Reading
  the log as "one refusal" undercounts the gate, and reading node B's `0` as
  "the gate never ran" overcounts it: B makes no claim.
- `RefusedNoTarget` is 1 per node because publication runs on a cadence longer
  than this window, not because a target appeared.

Node A's `peer_test_answer_sent` is 6 and node C's is 12: both answer their
peers' probes, and C — the lowest-grade node — answered twice as many because
the other two chose it as Bob/Charlie more often. Nothing about that is a
quality signal; the three-party selection picks helpers by session availability.

## Reproducing it

```text
gh run download 47643169676 -n i2pr-linux-aarch64 -D /tmp/arm64-build
# node A and node C: install the artifact over ~/i2pr, keeping ~/i2pr.prev
# each node: ~/i2pr run --config <config> > <log> 2>&1 &
# exchange export/<router-hash> into every node's netdb/routers/, then restart
```

The refusal probes are three configs that differ from the lab config in exactly
one key each; they are expected to exit 12 and bind nothing.
