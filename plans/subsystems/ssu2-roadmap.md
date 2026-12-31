# SSU2 Transport Roadmap

Status: closed

**Recovery continuation (2026-10-10):** [Plan 431](../implementation/core-router-recovery/431-public-capable-ssu2-runtime-and-routerinfo.md), gated by Plan 430, extends the closed M8 **controlled-loopback** SSU2 qualification to opt-in non-loopback transport identity, socket and RouterInfo lifecycle. Two independent router families still gate broad normal/public capability claims. Normal-daemon public advertisement remains unqualified. See [core-router recovery](core-router-recovery-roadmap.md).

**Corrective successor (2026-10-10):** [Plan 442](../implementation/core-router-recovery/442-ssu2-normal-owner-preparation-and-independent-topology.md), blocked on Plan 440, separates implementable runtime-owned SSU2 persistent-key/normal-process work from the separately authorized two-host non-loopback qualification needed by stopped Plan 431. Emissary's scoped `allow_local` SSU2 loopback tests prove loopback is a valid local transport mode; that does not establish public reachability. [Plan 443](../implementation/core-router-recovery/443-controlled-router-product-integration-without-public-ssu2.md) can exercise controlled multihop product networking after 440/432, but not close 431 or normal-public claims. [Cross-subsystem graph](core-router-recovery-roadmap.md).

**Next corrective owner (2026-10-10):** [Plan 449](../implementation/core-router-recovery/449-portable-ssu2-independent-lan-qualification-lane.md) is **registered / ready for bounded harness/preflight**, with external-run gate conditioned on an **authorized separately addressed two-host LAN**. Plan 442 local persistent transport identity and signed-loopback-SSU2 path passed, but Plan 431 still lacks real non-loopback reference evidence and remains stopped. Existing rootless/offline routine-test policy stays unchanged; partial preflight never authorizes a public bind or `R` advertisement. [Plan 447](../implementation/core-router-recovery/447-real-daemon-ssu2-netdb-sam-e2e-corrective.md) independently tests the actual normal daemon in controlled loopback without needing the LAN host. [Core recovery graph](core-router-recovery-roadmap.md).
**Gate repair (Plan 495, 2026-10-24):** the SSU2 controlled lane already demonstrates the peer-selection design this roadmap's external gates need — the peer is configured with **no reseed source at all**, learns our RouterInfo **in-band** during the session we initiate, and dials back because we advertise the **floodfill** capability. The two-host lane did not carry that design forward, and its operator procedure told the operator to *"stop on the first failed stage"* with no peer-eligibility preflight — so a stock peer declining to select us was indistinguishable from an `i2pr` defect. [Plan 495](../implementation/core-router-recovery/495-peer-eligibility-preflight-and-first-failure-owner-gate.md) (core-router recovery owner, **ready**, no external environment needed) makes the peer's admission and selection preconditions checked offline before any process launch, records the claim-tier ladder, and classifies every outcome by its failure owner — `peer-selection-refused` is a result about the peer's selection state, never an `i2pr` verdict and never a pass. It binds Plan 449's live column and Plan 476's executor. **Closed** as `passed-peer-eligibility-gate-and-first-failure-owner` (`plans/closure/core-router-recovery/495-status.md`): the canonical model is [`specs/QUALIFICATION-GATES.md`](../../specs/QUALIFICATION-GATES.md), the enforcement is `scripts/plan495-peer-eligibility.py` (an offline checker that opens no socket and starts no process), and the operator procedure is [`docs/operations/ssu2-private-lan-qualification.md`](../../docs/operations/ssu2-private-lan-qualification.md). The predicates are derived from the pinned i2pd 2.61.0 and Java I2P 2.13.0 sources themselves — which corrected this roadmap's own understanding: advertising the floodfill capability is **necessary but not sufficient**, because i2pd also requires `router.version >= 0.9.62` before it files a router as a floodfill.

**Source-vs-environment decoupling (Plans 450/451/453, 2026-10-10):** [Plan 450](../implementation/core-router-recovery/450-real-daemon-gate-a-router-lifecycle-and-readiness.md) finishes the real-process controlled identity/socket/SAM lifecycle; [Plan 451](../implementation/core-router-recovery/451-real-process-ssu2-netdb-multihop-application-acceptance.md) follows with stock-i2pd authenticated NetDB and >0-hop application data. [Plan 453](../implementation/core-router-recovery/453-ssu2-nonloopback-owner-without-external-claim.md) is an **independent ready** guarded private-LAN address/key/RouterInfo source implementation, without claiming two-host qualification. Plan 449 has only passed offline preflight; its authorized live two-host path remains Plan 431's distinct external gate. No loopback success creates public `R`, introducers or RouterInfo advertisement permission.

Long-term references:

- `GUARDRAILS.md` (non-negotiable security/architecture constraints)
- `specs/CONFORMANCE.md` (what counts as protocol-support evidence)
- `specs/support.toml` (machine-readable support inventory)

Research specs (dossier map: `specs/README.md`):

- `specs/protocols/09-ssu2.md` (UDP transport dossier)
- `specs/IMPLEMENTATIONS.md` (M8 Java/i2pd entry points)

Related ADRs:

- See `docs/adr/` index for SSU2 decisions.

## 1. Purpose and ownership boundary

SSU2 v2 protocol foundation/addresses, handshake/token/RouterInfo, data-phase reliability/fragmentation, UDP runtime + local session product, path validation/publication/selection, peer-test/relay reachability, independent i2pd interop, CI lane correction.

Historic plans: 154–162 (global i2pr numbers, preserved).

## 2. Work classification

- **Capability** — the milestone-scoped user/operator-visible behavior each plan closes.
- **Infrastructure** — runtime-neutral crates, state machines, and harnesses underneath the capabilities.
- **Invariant** — bounded decodes, typed errors, loopback-by-default disclosure, fail-closed lanes.
- **Polish** — CI hygiene, docs normalization, and lane isolation passes.

## 3. Non-goals

- The closed M8 line is classical X25519. Java `pq` is parser-tolerance (`MAX_SSU2_PQ_SCHEMES = 8`) until Plan 607. That plan owns hybrid ML-KEM-512/768 and does not reopen Plans 161/162. No public-network transport claim.

## 4. Current state

Plan 161 (independent IPv4 interop + final closure) + Plan 162 (external-test lane isolation).

## 5. Target architecture

Retained historical subsystem: no new architecture is planned here. Changes require a new plan-of-record
in this subsystem, following `plans/README.md`.

## 6. Dependency graph

```text
154 -> 155 -> 156 -> 157 -> 158 -> 159 -> 160 -> 161 -> 162 (linear).
605 (hybrid ratchet KEM wrapper) -> 607 (SSU2 hybrid; in progress — product at `e039d001`, pinned interop open).
```

## 7. Milestones

One row per historic plan. `i2pr token` is the authoritative classification (newest status wins on
conflict); `state` is the codegg-registry projection. Filenames keep global i2pr numbers.

| Plan | State | i2pr token | Implementation | Closure |
|---|---|---|---|---|
| 154 | ready | registered-m8-ssu2-v2-roadmap | `plans/implementation/ssu2/154-m8-ssu2-transport-and-reachability-roadmap.md` | `plans/closure/ssu2/154-status.md` |
| 155 | closed | passed-m8-ssu2-v2-protocol-foundation-and-addresses | `plans/implementation/ssu2/155-m8-ssu2-v2-protocol-foundation-and-addresses.md` | `plans/closure/ssu2/155-status.md` |
| 156 | closed | passed-m8-ssu2-v2-handshake-token-and-routerinfo | `plans/implementation/ssu2/156-m8-ssu2-v2-handshake-token-and-routerinfo.md` | `plans/closure/ssu2/156-status.md` |
| 157 | closed | passed-m8-ssu2-v2-data-phase-reliability-and-fragmentation | `plans/implementation/ssu2/157-m8-ssu2-v2-data-phase-reliability-and-fragmentation.md` | `plans/closure/ssu2/157-status.md` |
| 158 | closed | passed-m8-ssu2-udp-runtime-and-local-session-product | `plans/implementation/ssu2/158-m8-ssu2-udp-runtime-and-local-session-product.md` | `plans/closure/ssu2/158-status.md` |
| 159 | closed | passed-m8-ssu2-path-validation-publication-and-transport-selection | `plans/implementation/ssu2/159-m8-ssu2-path-validation-publication-and-transport-selection.md` | `plans/closure/ssu2/159-status.md` |
| 160 | closed | passed-m8-ssu2-v2-peer-test-and-relay-reachability | `plans/implementation/ssu2/160-m8-ssu2-peer-test-and-relay-reachability.md` | `plans/closure/ssu2/160-status.md` |
| 161 | closed | passed-m8-ssu2-independent-ipv4-interop-and-final-closure | — | `plans/closure/ssu2/161-m8-ssu2-independent-ipv4-interop-and-final-closure.md`; `plans/closure/ssu2/161-status.md` |
| 162 | closed | passed-m8-ssu2-external-test-lane-isolation-and-ci-restoration | `plans/implementation/ssu2/162-m8-ssu2-external-test-lane-isolation-and-ci-restoration.md` | `plans/closure/ssu2/162-status.md` |
| 607 | blocked | in-progress-hybrid-product-landed-pinned-interop-open | `plans/implementation/ssu2/607-ssu2-hybrid-mlkem-512-and-768.md` | `plans/closure/ssu2/607-status.md` |
| 633 | active | in-progress-hybrid-interop-entry-point-preparation | `plans/implementation/ssu2/633-hybrid-interop-entry-point-preparation.md` | — |
| 635 | active | in-progress-sealed-handshake-wire-mtu-and-staging | `plans/implementation/ssu2/635-sealed-handshake-wire-mtu-and-staging.md` | — |
| 638 | active | in-progress-isolated-daemon-handshake-mtu | `plans/implementation/ssu2/638-isolated-daemon-handshake-mtu.md` | — |
| 661 | active | in-progress-native-loopback-udp-option-readback | `plans/implementation/ssu2/661-native-loopback-udp-options.md` | — |
| 644 | active | in-progress-ssu2-inbound-bandwidth-timer-progress | `plans/implementation/ssu2/644-inbound-bandwidth-timer-progress.md` | `plans/diagnostics/2026-12-29-plan644-local-evidence.md` (controlled local timer/retransmission and authenticated recovery passed; ordinary CI pending) |

### Operator-authorized independently addressed SSU2 qualification — Plan 472 (2026-10-12)

**Plan 472** is registered under [core router recovery](../implementation/core-router-recovery/472-authorized-two-host-ssu2-live-qualification-runner.md) to extend Plan 449's no-packet preflight and Plan 453's guarded private-LAN SSU2 owner. The current runner provides offline per-host preparation and signed RouterInfo endpoint, network, freshness, and distinct-identity checks. The traffic executor is not yet implemented; `run --live` fails closed. Owner-authored private manifests, separately invoked per-host commands, explicit consent, and two independently addressed hosts remain mandatory before any live qualification. Plan 449's infrastructure pass and Plan 442's durable-key local work cannot substitute for two physical/private-LAN endpoint sessions with authentic I2NP. Do not promote broad RouterInfo reachability, NAT/introducers, IPv6, Java-family interop or public availability from a private-LAN result; see [Plan 472 status](../closure/core-router-recovery/472-status.md).

### Plan 476 — live SSU2 per-host executor after Plan 472 offline-only pass (2026-10-12)

[Plan 476](../implementation/core-router-recovery/476-authorized-ssu2-lan-live-executor-not-environment-shortcut.md) explicitly owns the missing *implementation* behind `tests/integration/ssu2/plan472_live.py run --live`: Plan 472's `prepare`/`verify` cryptographic/preflight contracts passed but **no executor exists**, no authorized host pair has been supplied, and **no live packets were sent**. Build a local per-host, operator-consented bounded source-owned executor with offline positive/negative simulator tests and fail-closed topology/identity/route revalidation **before network I/O**. No SSH, root, namespace/VM, shared hosts or public network.

Report two independent closure tiers: an offline runner implementation may pass, but live bidirectional independently addressed SSU2/I2NP/DeliveryStatus, restart/withdrawal require a separately owner-approved private pair and remain environment-blocked until executed. This does not reopen passed local one-family Plans 161/162, or qualify public/private-introducers, Java, IPv6 or NAT.

### Plan 480 — source-authenticated SSU2 product receipts for continuing Plan 476 (2026-10-13)

[Plan 480](../implementation/core-router-recovery/480-ssu2-source-observer-and-plan476-executor-unblock.md) is registered/ready as the *distinct daemon/runtime observation owner* needed by the existing Plan 476 per-host local process runner. Session promotion, current authenticated peer/link generation, actual router-I2NP/NetDB product effect and correlated reply submission need source-originated bounded event receipts; aggregate Ssu2Snapshot counters and an offline fake adapter cannot establish those claims. Plan 480 is local infrastructure only, never executes two-host traffic in routine CI, and must not mark Plan 476 passed. On 480 completion, the **same Plan 476** implements process spawning, host-specific receipt collection, revocation/cancellation, and—only with separately authorized private physical host pair—the live two-way I2NP/restart/withdrawal evidence. Plan 431 external/public capability remains separately gated.

### Plan 552 — the reachability snapshot must name the class that lapsed (closed 2026-12-05)

[Plan 552](../implementation/ssu2/552-the-reachability-snapshot-must-name-the-class-that-lapsed.md)
is **closed** by [`552-status.md`](../closure/ssu2/552-status.md). The tracker already
computed a five-class mask internally and `ReachabilitySnapshot` threw it away for a count,
so Plan 550's nineteen withdrawals could only be reported as an aggregate reason pair.
`ReachabilitySnapshot` now carries `supporting_classes: ReachabilityClassMask`, whose
`count()` **is** `corroboration`; one `supporting_class_mask` pass computes both. The
publication refusal, the reachability transition report and the floodfill-withdrawal line
print `supporting_class_set` and `missing_classes`, and the transition dedupe key is the
state and the class set rather than the state and the count. A live loopback lane drives
Plan 550's exact shape (`local-configured-bind,peer-test-result`, validated path absent) and
asserts the captured refusal names the lapsed class. The model is unchanged: five signal
kinds, classes 0..=4, floors 2/1, the 30-minute TTL and the state lattice are pinned by a new
guard, and the Plan 521/527/528/550 guards stay byte-identical and green. It does **not** fix
the flap; Plan 549 owns the durable role. No configuration key, task, timer, wire or
advertisement change; `router.version` stays `0.9.62`.

### Plan 658 — Initial Confirmed physical writer ownership

Active: `plans/implementation/ssu2/658-initial-confirmed-writer-ownership.md`. The local baseline diagnostic witnessed early completion despite a failed physical write; the corrective must retain the pending owner until the entire initial Confirmed batch receives full UDP write acceptance. This is not a peer-delivery or route MTU proof.

## 8. Cross-cutting requirements

Storage, protocol, security, concurrency, observability, and docs constraints per `GUARDRAILS.md`;
evidence model per `specs/CONFORMANCE.md`. Service/transport/API crates stay runtime-neutral;
`i2pr-runtime` owns Tokio/sockets/timers; listeners stay loopback-only and disabled by default.

## 9. Verification strategy

Routine floor plus `scripts/check-ssu2-vectors.sh` and `scripts/check-ssu2-acceptance-evidence.sh`.

Environment-gated lanes are `#[ignore]`-gated: ordinary runs skip them, explicit runs require
`--ignored --exact`, and missing env must fail, never silently pass.

## 10. Risks and decision points

- None open; reference pins frozen.

## 11. Completion definition

Closed: both session directions against exact-pinned i2pd 2.61.0 (Plan 161); lane hygiene (Plan 162).

## 12. Milestone status summary

Full row history is §7. Current authority: Plan 161 (independent IPv4 interop + final closure) + Plan 162 (external-test lane isolation). Plan 607 is blocked on WP5 pinned interop (hybrid product landed) and does not reopen 161/162.
