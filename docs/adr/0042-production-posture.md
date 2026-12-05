# ADR 0042: Production posture — definition, default order, client boundary, advertisement ladder

Status: **accepted**
Date: 2026-12-05
Plan: 556
Related: ADR 0026 (staged interoperability progression), ADR 0027 (floodfill role and
advertisement gates), ADR 0029 (anonymity boundaries), ADR 0030
(`0030-destination-linkability-domains-service-lifecycle-and-i2pd-streaming.md`) and ADR 0030
(`0030-loopback-controlled-floodfill-reachability-advertisement.md`), ADR 0041 (network
participation sequencing), `specs/support.toml`, `specs/CONFORMANCE.md`,
`plans/diagnostics/2026-12-05-production-readiness-gap-review.md`.

## Context

The repository has said "not production-ready" since its first commit, and it has never
written down what would make the sentence false. That is a defect in its own right: without a
definition, every subsystem decides for itself what "ready" means, and the claim can be lost
by drift rather than earned by evidence. The 2026-12-05 gap review reached the same
conclusion from the other direction — it found ten blockers, several of them owned by nobody,
and it could not say which of them would have to close before the word "production" was
usable.

Three facts frame the decision:

- **The shipped posture is "everything off".** `[ssu2]` (`crates/i2pr-daemon/src/config.rs:1425`),
  `[ntcp2]` (`:1086`), `[reseed]` (`:1195`), `[netdb] exploration_enabled` (`:1174`),
  `[console]` (`:1223`), `[sam]` (`:1278`), `[i2cp]` (`:1328`), `[i2pcontrol]` (`:1386`) and
  `[service_tunnels]` (`:1554`) all default to `false`. A default build is not a network
  participant, and it is not an application server either.
- **Nothing is advertised.** At the time of writing `specs/support.toml` declares 142
  `[[surface]]` blocks, 133 `advertised = false` declarations, 0 `advertised = true`, and 9
  surfaces that carry no `advertised` key at all. The authoritative state is the file, not
  this count; the load-bearing fact is that the advertised set is empty.
- **Two boundaries are deliberate and were being read as debt.** `plans/subsystems/sam-roadmap.md:50`
  says "No non-loopback SAM exposure; ordinary SAM stays disabled by default", while the gap
  review listed the loopback-only client surface as blocker B7. A deliberate boundary and an
  unowned gap are not the same thing, and only the ADR can say which this is.

Existing ADRs already fix the parts they cover: ADR 0026 separates experimental progression
from full conformance and requires two independent router families for a router-to-router
advertisement; ADR 0027 §9–10 gate `caps=f` on demonstrated readiness and define the M12
evidence tiers; ADR 0041 §2 and §4 make participation evidence-gated and opt-in. What was
missing is the layer above them: what the repository as a whole means by "production", in
which order defaults may move, and which evidence flips an `advertised` flag on any surface —
not just the floodfill's.

## Decision

### 1. "Production ready" is a repository-level claim, and it is not made

"Production ready" means: an operator can install this router, start it with the shipped
defaults, and obtain a network participant whose behaviour every claim in this repository
describes truthfully. It is a claim about the whole product, never about one subsystem, and it
may be used only when **all** of the following hold:

| # | Requirement | Why it is in the definition | State at the time of writing |
| --- | --- | --- | --- |
| P1 | A default build finds peers without hand-seeded records: verified trust anchors ship, `[reseed] enabled` is on, and the operator precondition (if any) is documented | a router with no peers is not a router | not met — Plan 551 closed the admission rule and the anchors layout, but `[reseed] enabled` stays `false` and the operator supplies the DER |
| P2 | A publication cycle reaches a floodfill and completes a correlated acknowledgement, and a peer can fetch the published record | being found is what makes a participant useful | not met — Plan 548 is registered with no closure record |
| P3 | A role that is claimed holds across two observation TTLs, and a withdrawal names the class that lapsed | an intermittent role is not a role | half — Plan 552 closed the naming; Plan 549 (durable path) is registered with no closure |
| P4 | The router terminates its own outbound tunnel endpoint (the LOCAL OBEP consumer exists) | otherwise its clients' traffic leaves but nothing can be served locally | not met — Plan 554 is registered with no closure record |
| P5 | The transport posture is settled: NTCP2 either interoperates against a stock peer or is recorded as explicitly out of scope | "we support two transports" cannot stay ambiguous | **met** — Plan 553 records SSU2-only as the production posture (`decided-ssu2-only-production-posture`), with no production NTCP2 change |
| P6 | Release engineering exists: a green `cargo deny check advisories`, an installable artifact, and an operator health surface | nothing installs or upgrades this router unattended today | not met — Plan 555 is registered with no closure record |
| P7 | Every claim in `specs/support.toml`, the §6 capability snapshot and `specs/CONFORMANCE.md` is backed by a closure record that exists, and any `advertised` flag satisfies §4 | the authority order only works if the claims obey it | partially — this ADR's plan re-baselines the snapshot and adds a guard; the support notes that cited superseded tokens are corrected |
| P8 | No default was flipped to make P1–P7 true | an evidence gate satisfied by changing the product until it passes is not evidence | binding rule |

It also says what "production ready" does **not** mean, because each of these has been
mistaken for a synonym: it makes no anonymity or privacy claim (no plan on this line may), it
is not a security audit, it is not a support contract, and it is not implied by any single
subsystem's closure — passing P1–P7 permits the phrase only for the exact scope that a future
acceptance plan names.

**Therefore: the router remains experimental and not production-ready. This ADR defines the
gate; it does not pass it, and it flips no flag.**

### 2. Defaults change in this order, each as its own plan

The order is a dependency order, not a schedule. No flip may precede the closure that proves
the behaviour it exposes, and no flip may be bundled with the delivery that first makes it
true. Every entry is a **successor plan that does not yet exist**; this ADR implements
nothing.

| # | Default(s) | Precondition (closure that must exist first) | What the flip asserts |
| --- | --- | --- | --- |
| D1 | `[ssu2] enabled` **and** `[reseed] enabled` with a verified source list and shipped anchors — one atomic plan, because each is useless alone | P1: a fresh build reaches a peer with no hand-seeded records | "the router joins a network from a clean install" |
| D2 | `[netdb] exploration_enabled` | D1 plus a measured lookup/publication round trip (Plan 548's successor) | "the router maintains its own view of the network" |
| D3 | `ssu2.peer_test` | D2 plus P3 (Plan 549 closed) | "the router learns where peers see it, and the role does not flap" |
| D4 | Role switches and address publication: `[floodfill]`, `[transit] participation`, `ssu2.advertise`, `publish_bound_address`, and the `caps=f` letter | D3 plus the two-family evidence ADR 0027 §9 and ADR 0041 §2 require (Plans 493 → 494) | "this router may be relied on for other routers' data" |
| D5 | `[ntcp2] enabled` | Plan 553 chose the "out of scope" arm: `plans/closure/ntcp2-transport/553-status.md` records `decided-ssu2-only-production-posture`. D5 therefore **does not flip** under this posture; `[ntcp2]` stays default-off and is documented as explicitly unsupported. Reviving it is a new decision, not a config change | "the second transport is a supported surface" — a claim this router does not make |
| D6 | Client listeners (`[sam]`, `[i2cp]`, `[i2pcontrol]`, `[service_tunnels]`, `[console]`) | **never under this posture** — see §3 | nothing; they stay off |

Two rules bind every row. First, a flip that binds a listener or publishes an address
additionally requires the explicit-configuration-plus-auth-design work that `AGENTS.md`
demands; D6 is the case where that work is deliberately not done. Second, `[transit]
participation` never defaults on regardless of P1–P8 (ADR 0041 §4), and `caps=f` never leaves
statement-of-evidence territory (§4).

### 3. A non-loopback client surface is a deliberate non-goal, not a debt row

SAM, I2CP, I2PControl, service tunnels and the console stay **loopback-only and disabled by
default**. `plans/subsystems/sam-roadmap.md:50` is reaffirmed rather than overridden.

The reason is concrete: SAM 3.1/3.3 and I2CP in this tree have no authentication layer, so a
non-loopback bind is an unauthenticated trust grant to every host on the segment. `AGENTS.md`
already requires explicit configuration *and* an auth design before such a bind; the auth
design does not exist, and inventing it inside a "make it production ready" pass would be a new
security boundary delivered without its own threat model. The console's read-only
`LocalConsolePrincipal` allow-set is correct and is **not** a substitute: it is a read-only
operator view, not an application API.

Changing this is a posture change, not a bug fix. It requires its own ADR with a threat model,
an authentication design, and evidence — and this ADR deliberately does not pre-authorize it.
Consequence: under this posture the router is a network participant and (at D4) a floodfill /
transit peer; it is not an application server for a LAN.

### 4. The advertisement ladder: the exact evidence that flips an `advertised` flag

Every surface climbs the same ladder. A lower rung never implies a higher one, and no surface
may skip a rung.

| Rung | Name | What it requires | May set `advertised = true`? |
| --- | --- | --- | --- |
| A0 | declared | a `specs/support.toml` surface exists and names its evidence | no |
| A1 | implemented | a closure record, production code, and unit tests | no |
| A2 | qualified locally | a bounded lane plus an evidence checker in the routine floor, and an independent client or fixed vectors/transcripts from a pinned reference where the surface is externally visible | no |
| A3 | advertised | **all six** conditions below | yes |

A3's conditions, in full:

1. A closure record exists and **names the exact `support.toml` surface id**.
2. That closure record appears in the surface's `evidence` list, and every path in that list
   resolves on disk. (Enforced mechanically for any `advertised = true` surface by
   `scripts/check-plan-registry-drift.py`; a flip without a resolving closure fails closed.)
3. The evidence class matches ADR 0026: a router-to-router surface needs two independent
   implementation families (i2pd plus Java I2P/I2P+, which count as one); a client/application
   surface needs an independent client plus vectors or a transcript from a pinned reference.
4. If the surface is visible on the wire (RouterInfo address, `caps`, `router.version`), the
   published record shows exactly the advertised subset and a typed refusal exists for
   everything outside it.
5. A withdrawal condition is named and implemented: health loss withdraws the advertisement
   promptly, observably, and without a second authority for the same question.
6. The flag is a statement of evidence, not of default posture. Flipping it changes no default
   in §2, and it does not authorize a default flip.

ADR 0027 §9–10 and ADR 0030
(`0030-loopback-controlled-floodfill-reachability-advertisement.md`) remain the specific gates
for `caps=f` and for the controlled `R` letter; this ladder is the general form and does not
lower them. `m12_caps_f_advertised` and `common.leaseset2-family` stay `false` until their
own A3 evidence exists.

## Consequences

- "Not production-ready" stays true, and it is now a statement with a definition behind it
  instead of a mood. The README and `AGENTS.md` need no correction.
- The gap review's B7 stops being a blocker and becomes a non-goal; its B1–B6, B8–B10 keep
  their owners, and P1–P6 give each one a completion test.
- The §6 capability snapshot is re-baselined against closure records that exist, and the
  `support.toml` notes that still described the Plan 280/281 stopped/deferred state are
  corrected in the same pass. Metadata booleans and the advertised count are unchanged.
- A drift guard (`scripts/check-plan-registry-drift.py`) fails when a registry row says
  `registered`/`active` while its closure record exists, when a `closed` row names a closure
  file that does not exist, when an `advertised = true` surface names no resolving closure
  evidence, or when any surface's evidence path does not resolve. Documentation drift now fails
  the floor instead of being found by a reader.
- The next production step is a successor plan for D1, not another posture debate. Plans
  546, 548, 549, 554 and 555 keep their registrations; nothing is unblocked by this ADR,
  and nothing is advertised.
- A future reader who wants to advertise something has a checklist instead of an argument.

## Alternatives considered

- **Declare production-ready now, on the strength of the SSU2 lab evidence.** Rejected: a
  default build has no peers, no publication target, no durable role, no LOCAL OBEP, an
  unsettled transport posture and a failing advisory gate. The three-host LAN measured a
  cooperative lab, not a production deployment.
- **Flip the defaults to match the reference routers, which participate by default.** Rejected:
  it inverts the evidence order (P8), exposes addresses and listeners nobody qualified, and
  ADR 0041 §4 already decided that participation is opt-in here. The divergence is deliberate.
- **Open one non-loopback SAM/I2CP profile to close B7.** Rejected for now: there is no
  authentication design, so the "fix" is an unauthenticated LAN trust grant. It is a posture
  change with its own threat model, and §3 names it as such.
- **Advertise `caps=f`/the floodfill role because the LAN lab reached `Active`.** Rejected:
  the same lab withdrew the role 19 times, and Plans 546/548/549 remain registered. ADR 0027 §9
  requires demonstrated readiness, and ADR 0026 requires a second family.
- **Keep the posture implicit.** Rejected: that is the state this ADR was written to end. It is
  why the §6 snapshot still cited Plan 280/281 tokens and why a registered plan (549) has no
  closure record.

## Review triggers

Revisit through a new accepted ADR if: a successor plan for D1–D6 is registered (the order may
need re-sequencing against what is actually measurable); a plan overturns Plan 553's SSU2-only
decision (D5 would then become a real flip, with its own evidence); Plan 555 lands release
engineering (P6 gains
evidence); a non-loopback client surface is proposed (that is the §3 review this ADR
anticipates); a second router family becomes qualified (A3 condition 3 may be satisfiable for a
router-to-router surface); or the `support.toml` schema gains a per-surface advertisement
ledger (in which case §4 condition 2 should be enforced against that ledger rather than the
`evidence` list).

## Status of prior decisions

This ADR supersedes no ADR. It applies ADR 0026 (the two-family rule is unchanged), ADR 0027
(§9–10 gates unchanged), ADR 0030 in both of its files (linkability domains and the controlled
`R` unchanged) and ADR 0041 (opt-in participation unchanged). It reclassifies one finding of
`plans/diagnostics/2026-12-05-production-readiness-gap-review.md`: B7 is a deliberate non-goal,
not an unowned gap. The diagnostic is prose and lower authority; its body is not edited, and
its own amendment of the same day already moved B7 from "blocker" to "posture decision".
