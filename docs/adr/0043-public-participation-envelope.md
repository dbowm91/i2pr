# ADR 0043: Public participation envelope — reach tiers, four permissions, and a gated advertisement ladder

Status: **accepted**
Date: 2026-12-06
Plan: 557, 558, 559, 560 — see the implementation-status section at the end of this
record for what the tree does today
Supersedes: ADR 0042 decision **D5** only. Every other decision in ADR 0042 stands.
Related: ADR 0026 (staged interoperability progression), ADR 0027 (floodfill role and
advertisement gates), ADR 0029 (anonymity boundaries), ADR 0041 (network-participation
sequencing), Plan 546 (SSU2 bound-address publication, registered), Plan 553 and
`plans/closure/ntcp2-transport/553-status.md` (`decided-ssu2-only-production-posture`),
`specs/QUALIFICATION-GATES.md`, `specs/CONFORMANCE.md`, `specs/support.toml`.

## Context

ADR 0042 fixed the router's **claims**. It did not fix its **ceiling**, and the two were
being read as the same thing. Three facts separate them.

**First: the loopback predicates were never declared to be invariants.** Plan 546 §1 says
so in its own words — "the loopback-only predicates were never an architectural invariant"
— and gives the reason they exist: a router that advertises a reachability it does not have
gets **blocked** by the peers it wastes, and a widely-blocked address makes live-network
testing harder. That is an argument about *publication*, not about *binding* or *dialling*.
The predicates were a policy whose holder was never named.

**Second: the transport boundary has no owner.** `specs/QUALIFICATION-GATES.md:1597` records
the gap and names its own remedy while admitting the remedy does not exist:

> the **dial scope** limit — the transport's own dial target accepts a loopback endpoint or
> an RFC1918 IPv4 address, so a public deployment cannot use the pool today — is a transport
> boundary with its own plan-of-record.

There is no such plan. The boundary is six predicates, not a decision:

| # | Predicate | Location |
|---|---|---|
| 1 | `Ssu2QualificationProfile` = `{ControlledLoopback, PrivateLan}` — no public variant | `crates/i2pr-daemon/src/config.rs:2047` |
| 2 | `Ntcp2QualificationProfile` = `{Disabled, ControlledLoopback, PrivateLanQualification}` | `crates/i2pr-daemon/src/config.rs:1774` |
| 3 | `Ntcp2DialScope::admits()` refuses every public literal | `crates/i2pr-runtime/src/ntcp2_runtime.rs:1384` |
| 4 | `publication_material` refuses a non-loopback bind | `crates/i2pr-runtime/src/ssu2_runtime.rs` |
| 5 | `note_explicit_bind_for_controlled_qualification` refuses the same binds, and is the **only** production source of a `LocalConfiguredBind` corroboration — therefore the only route to `Reachable` | same file |
| 6 | NTCP2 has **no publication path at all** | four independent refusals, below |

**Third: NTCP2 cannot be published even in principle.** An NTCP2 address cannot reach a
published RouterInfo through any of four gates: `build_with_ssu2_address` refuses every
non-SSU2 style (`crates/i2pr-daemon/src/self_publication.rs:557` →
`crates/i2pr-netdb/src/local.rs:268`); the single-transport generator refuses a non-loopback
host (`crates/i2pr-daemon/src/router_i2np.rs:1815`, `:1822`); the scoped generator holds its
dual-transport record locally and never publishes it (`:1917`); and the plain install form
refuses a record naming an NTCP2 address (`crates/i2pr-runtime/src/ssu2_runtime.rs:4958`).
Plan 553's posture is therefore true *and* self-fulfilling: the router cannot claim NTCP2
because it has no path by which an NTCP2 address could ever be claimed.

**Fourth, and decisive: the operator has decided.** On 2026-12-06 the operator recorded that
the loopback constraint is not a global constraint, that NTCP2 is to be pursued and broadened
beyond loopback, and that a fully functional I2P router cannot be built without it. ADR 0042
§Revisit anticipated exactly this: "a plan overturns Plan 553's SSU2-only decision (D5 would
then become a real flip, with its own evidence)." This ADR is that decision. It supplies the
decision and the envelope; it supplies no evidence, and it flips no default.

## Decision

### D1 — The transport's reach is an **operator precondition**, not an architectural invariant

Loopback remains the shipped default for every transport. A non-loopback bind or dial
requires an explicit, typed operator key, documented with the failure it can cause. This is
Plan 546's rule extended from publication to binding and dialling. A default build behaves
exactly as it does today, and a guard must prove it byte-identically.

This does **not** relax anything about client and administrative listeners. See D6.

### D2 — Four distinct permissions, and no permission widens another

`bind`, `dial`, `publish` and `advertise` are four separate authorities:

- **bind** — the socket may occupy a non-loopback address;
- **dial** — the transport may open a session to a non-loopback peer;
- **publish** — the bound address may appear in a RouterInfo this router installs;
- **advertise** — the router may assert a capability (`caps`, a transport address it does
  not merely hold, an `advertised = true` inventory surface).

Each is granted by its own key, and a guard must prove that granting one does not widen
another. This extends Plan 546 §7.1, which refused to let a *dial* profile widen
*publication*, to all four.

### D3 — Three reach tiers, each with its own predicate and evidence authority

| Tier | What it means | Predicate | Evidence authority |
|---|---|---|---|
| **R1** | The transport may dial a public peer | D2 `dial` key + a peer whose RouterInfo names a non-RFC1918 address | a real session to a public peer |
| **R2** | The router is **addressable** — it publishes a bound, reachable address | D2 `bind` + `publish` keys + runtime reachability corroboration for a non-loopback bind | a peer's `DeliveryStatus` for a record naming that address |
| **R3** | The router may **advertise** a capability | R2 **at public scope**, plus a stock peer that *selected* this router, across the two independent families ADR 0026 and ADR 0027 require | a stock-peer evidence record, verified on disk |

R2 has two scopes and they are not interchangeable. **R2-LAN** (an RFC1918 address published
and confirmed between authorized hosts) proves the *mechanism*. **R2-public** (a globally
routable address confirmed by a peer) proves the *claim*. Only R2-public can support R3.

### D4 — NTCP2 is in scope (supersedes ADR 0042 D5)

ADR 0042 D5 said that reviving NTCP2 "is a new decision, not a config change." This is that
decision: NTCP2 moves from *explicitly out of scope* to *in scope and evidence-gated*. The
consequence is not a capability. `[transport.ntcp2] enabled` stays `false`, its profile stays
`disabled`, and the interoperability matrix rows stay `not claimed` until R3 is evidenced.

Plan 553's closure record is **not rewritten**. Its finding stands: no evidence in this tree
supports a stock-interoperability claim, and the two unattributed mechanisms (the post-Noise
`SessionConfirmed` stage divergence, and the absent stock-owned send) remain unattributed.
What changes is that the tree stops treating "no path to a claim" as a reason not to build
the path. `plans/closure/ntcp2-transport/553-status.md` keeps
`decided-ssu2-only-production-posture`; this ADR's token is
`in-scope-evidence-gated`, and it is forward-looking.

### D5 — Advertisement is **machine-gated**, not a flag

An advertisement must pass a single, shared verification rule — modelled on Plan 551's
`verify_anchor_certificate`, which is called by both `build_trust_set` and
`audit_reseed_anchors` so the operator's pre-flight and start-up cannot disagree — that
consults a verified evidence record on disk and returns either a permit or a typed refusal
naming the missing tier. Absent the record, the router **must refuse** and say which tier is
missing. There is no configuration key that grants R3 by itself.

Consequences that bind immediately:

- `router.version` stays `0.9.62` (`crates/i2pr-netdb/src/local.rs:172`);
- the inventory's advertised count stays **zero** — the file is the authority, not this
  sentence; at registration it declared 142 surfaces with 0 `advertised = true`, and
  after Plans 557 and 558 registered their surfaces it declares 144 with 0;
- `ssu2.advertise` is not repurposed into the advertisement authority;
- no ADR, spec or plan in this tree may describe the router as publicly reachable, a
  floodfill for other routers, or NTCP2-capable.

### D6 — Client and administrative listeners are unchanged, and remain out of scope

ADR 0042 §3 stands without amendment. `GUARDRAILS.md:188` — "Administrative and client
**listeners** bind to loopback by default. Non-loopback exposure requires explicit
configuration and an authentication design appropriate to the interface" — governs SAM,
I2CP, I2PControl, service tunnels and the console. Those surfaces have no authentication
layer, and the transport's reachability is not an argument for opening them. Nothing in this
ADR is a licence to bind one.

## The limit of the chosen evidence host, stated plainly

The operator authorized a **private-LAN host pair**. That reaches some of this envelope and
not the rest, and the difference must be recorded now rather than discovered at closure:

| Tier | Provable on an authorized private LAN? | Why |
|---|---|---|
| R1 | **No** | a private LAN carries no public peer to dial |
| R2-LAN | **Yes** | two authorized hosts, real non-loopback binds, a real `DeliveryStatus` |
| R2-public | **No** | needs a globally routable address and a peer outside the LAN |
| R3 | **No** | needs a *stock* peer that **selected** this router, plus two independent families |

R3 is therefore not merely unevidenced; it is **unevidenceable from this host**, and the
advertisement gate must refuse with a label that says so. This is the honest form of the
operator's "full envelope including capability advertisement": the capability, the gate and
its refusal exist and are tested; the advertisement does not issue.

## Why this is the correct shape rather than a delay

Plan 460 established that pinned i2pd dials only after a normal caller **selects** a peer:
selection, not a transport write, is the precondition. A router that cannot be addressed is
never selected; a router never selected is never dialled. Every loopback attempt to produce
the stock-to-i2pr direction was trying to manufacture a selection the lab structurally
cannot produce.

**This is an inference, not a recorded finding.** It is recorded here as the hypothesis
Plans 558–560 exist to test, and it is falsifiable: if a stock peer ever dials an
`i2pr` address it selected from a NetDB, the loopback ceiling was the blocker; if it does
not, the missing mechanism is elsewhere and Plan 435's audit is where that gets decided.

## Consequences

- The registry gains four dependency-ordered plans and no default changes.
- Plan 546 becomes a hard prerequisite for 558 and 559: publication authority and
  corroboration are what 558 and 559 reuse.
- Plan 435 keeps its own ownership boundary — the NTCP2 transport's composition, key
  lifecycle, and two-family fallback. Plans 557 and 558 own *address scope* and
  *publication path* respectively. Neither is a substitute for 435's stock evidence.
- Plan 553's guard (`crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs`) must keep passing
  unchanged. It asserts that no NTCP2 address reaches a peer, which remains true until 558
  lands, and after 558 it must be re-derived rather than deleted — 558 owns that re-derivation
  and must state which of the four rules change and why.
- `specs/CONFORMANCE.md:5156`'s posture section stays true as written. It is forward-corrected
  by 558's closure, not edited in advance.

## Revisit conditions

Revisit through a new accepted ADR if: an authorized **publicly reachable** host becomes
available (R2-public and R3 become evidenceable, and the gate should then be exercised rather
than only refused); a stock peer selects this router and 435's evidence lands (R3's predicate
is met and D5's gate should issue); the four-permission separation proves unworkable in
practice; or a non-loopback client surface is proposed, which is ADR 0042 §3's review and not
this one's.

## Implementation status (2026-12-06)

Five plans deliver this decision, and all five are closed; this section records
what the tree does, not what the decision intends.

| Decision | Delivering plan | State |
| --- | --- | --- |
| D1 — the reach tiers | 557 | R1 (loopback) is unchanged. **R2-LAN is measured** (561, 2026-12-06): see the D3 R2 row. R2-public is reachable in configuration and measured on nothing, because the authorized hosts hold no globally routable address |
| D2 — four permissions, four keys | 557 (bind/dial), 558/546 (publish), 560 (advertise) | `bind` and `dial` are implemented on both transports; `publish` is implemented for NTCP2 (558) and SSU2 (546); `advertise` is a refusing permit (560). No key widens another and every default is `false` |
| D3 R2 — corroboration | 559 | The three-party SSU2 peer test is the producer; the owner is built from `ssu2.peer_test` alone. Measured on the three-node lab: every node climbed to `Reachable` with three supporting classes on an RFC1918 bind |
| D3 R2-LAN — a peer's `DeliveryStatus` | 561 | **Measured.** With `[floodfill] lab_peers` (ADR 0044) the lab has publication targets without a capability letter: B and C published records whose exported bytes carry their own RFC1918 address and collected three peer `DeliveryStatus` acknowledgements (`acknowledged by the network`), and two nodes admitted a listed peer's store while their role was `Disabled`. R2-public and R3 remain unmeasured |
| D3 R3 — a stock peer selected this router | none | Not attempted and not attemptable on a private LAN. This is the predicate every advertisement refusal returns |
| D5 — a gated advertisement ladder | 560 | One rule with two callers, a typed refusal per unmet predicate, and a permit constructible only by the rule. **No advertisement issued**: `router.version` is `0.9.62` and the inventory's advertised count is zero |

Two consequences worth carrying forward:

- **A permission is not an address, and an address is not evidence.** The NTCP2
  publication authority exists and is refused without a bound surface; this
  workspace composes no NTCP2 transport, so with the authority set the router
  counts `withheld_no_bound_socket` and publishes the SSU2-only record. That is
  the honest state, and a record naming an endpoint with no socket behind it would
  be the false claim the whole envelope exists to prevent.
- **Building the route is not using it.** The value of 557 and 558 is that the next
  plan does not have to open a boundary to get a non-loopback router; it inherits
  one that is already guarded. Nothing in either closure claims a capability.

