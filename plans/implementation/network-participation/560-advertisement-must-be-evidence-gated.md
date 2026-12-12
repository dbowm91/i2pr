# Plan 560 — advertisement must be evidence-gated

**Status:** passed-evidence-gated-advertisement-with-no-advertisement-issued (closed). **Subsystem:** network-participation.
**Registered:** 2026-12-06. **Authority:** ADR 0043 (D2, D3 R3, D5).
**Depends on:** Plan 557, Plan 558, Plan 559. **Also requires** the stock-peer evidence that
Plans 434/435 own — which does not exist today, and which a private LAN cannot produce.

## 1. Objective

Make every capability advertisement in this router pass **one** verification rule that consults
a verified evidence record and either issues a typed permit or refuses with a label naming the
missing tier — and make it impossible to advertise by configuration alone.

This is the plan that delivers ADR 0043 D5. It exists in this form because of a decision the
operator made explicitly: the envelope includes capability advertisement. The honest
implementation of that decision is **not** to turn an advertisement on. It is to make the
advertisement *machine-gated*, so the capability exists, the refusal exists and is tested, and
the advertisement issues only when the evidence does.

## 2. Why ready

**The pattern exists and closed.** Plan 551 shipped exactly this shape for a different question:
`verify_anchor_certificate` is the single anchor rule, called by both `build_trust_set` at
start-up and `audit_reseed_anchors` offline, "so the operator's pre-flight and start-up cannot
disagree" (`plans/closure/network-participation/551-status.md`). It ships eight `AnchorRefusal`
labels, an offline `i2pr reseed-anchors verify --config <path>` that reports counts and labels
only, and a `ParticipationRefused::NoPeerSet` that gates participation without being fatal.

That record is the template: one rule, two callers, named refusals, an offline pre-flight, and
a posture that is derived rather than stored.

**The existing gates are named and must not be duplicated.** `ssu2.advertise` is refused outside
the controlled-loopback profile (`specs/QUALIFICATION-GATES.md:1397`). `caps=f` requires an
`Active` floodfill role **and** an in-memory `FloodfillAdvertisementPermit`
(`plans/closure/ntcp2-transport/496-status.md` §4.3, `crates/i2pr-daemon/src/floodfill.rs`).
The inventory's `advertised` flags are asserted by `crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs`
rule 4. This plan does not replace any of them; it adds the rule that a **capability** claim
must satisfy, and requires the existing gates to consult it rather than bypass it.

**The evidence model is already defined.** ADR 0026 requires two independent router families for
a router-to-router claim; ADR 0027 gates the floodfill role; `specs/CONFORMANCE.md:3113-3116`
records that the NTCP2 rows are `not claimed` and the NetDB-lookup and tunnel-build rows are
`pending`. The gate has a vocabulary to refuse against.

## 3. Current implementation evidence

Three advertisement surfaces exist and none of them consults a shared rule:

| Surface | Current gate | Where |
|---|---|---|
| `caps` on the published record | floodfill role `Active` + `FloodfillAdvertisementPermit` | `crates/i2pr-daemon/src/floodfill.rs` |
| `ssu2.advertise` | parsed, default `false`, refused outside controlled loopback | `specs/QUALIFICATION-GATES.md:1397` |
| inventory `advertised` | asserted by a guard against the file | `crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs` rule 4 |

The load-bearing fact is the one `specs/support.toml` states: 142 `[[surface]]` blocks, 0
`advertised = true`. That is the posture. This plan keeps it and explains *how* it is kept.

## 4. Invariants

1. **One rule, two callers.** The verification rule is called by the offline pre-flight and by
   every in-process advertisement site. A second implementation, or a site that decides for
   itself, is a stop condition.
2. **Configuration cannot issue a permit.** No key grants advertisement. The only input is a
   verified evidence record.
3. **The permit is typed and unforgeable in the ordinary sense.** It is constructed only by the
   rule, carries the tier it satisfied, and is not `Default`, not deserializable, and not
   constructible from a configuration value.
4. **Refusals are named.** One label per unmet predicate — at minimum: no record; record
   unreadable; record names a closure record that does not exist on disk; record cites a
   reference revision that does not match the frozen pin; only one family present; tier not
   reached; the record is for a different router identity.
5. **The advertised set stays empty, and the guard says so.** `router.version` stays `0.9.62`
   (`crates/i2pr-netdb/src/local.rs:172`); the inventory's advertised count stays zero; the two
   NTCP2 matrix rows stay `not claimed`.
6. **Existing gates are consulted, not replaced.** `ssu2.advertise` keeps its loopback refusal;
   `caps=f` keeps the floodfill role permit; both additionally require this permit wherever
   they would assert a capability.
7. **The refusal is not fatal.** Like `ParticipationRefused::NoPeerSet`, a refused advertisement
   degrades the claim and never aborts router start-up.
8. **Nothing is stored as a bool.** The posture is derived from the live verification, so a
   deleted evidence record demotes the claim on the next evaluation.

## 5. Scope

### 5.1 In scope

- A bounded, typed evidence-record format and its parser.
- `verify_advertisement_evidence` — the single rule.
- `AdvertisementRefusal` — the label vocabulary.
- `AdvertisementPermit` — constructed only by the rule, carrying its tier.
- An offline pre-flight: `i2pr advertisement verify --config <path>`, reporting counts and
  labels only, mirroring `i2pr reseed-anchors verify`.
- Wiring the capability-advertisement sites to require the permit.
- A guard with an inverted probe per rule.

### 5.2 Out of scope

- Producing the evidence. This plan does not create a stock-peer result, and must not.
- The floodfill role permit (ADR 0027) and its qualification (Plans 493/494).
- Publication of an address (546, 558) and its corroboration (559).
- Any change to `specs/CONFORMANCE.md`'s matrix rows. They stay `not claimed`.

### 5.3 Explicitly refused

- A `--force` / override flag, an environment variable, or a test-only bypass.
- Treating the presence of a file as evidence without verifying its content.
- Treating one family's result as two (ADR 0026).
- Turning on `caps`, `ssu2.advertise`, or an inventory flag to "demonstrate" the gate works.
  The gate is demonstrated by its refusal.

## 6. Required production changes

1. **The evidence record** — bounded size, exact-consumption parse, typed errors, no raw peer
   data. It names: tier, family, direction, closure record path, commit, and a sanitized
   counts hash. Raw reference logs are never admissible.
2. **The rule** — checks each predicate of §4.4 in a fixed order and returns the first refusal,
   or the permit with its tier.
3. **The permit** — constructed only by the rule, carrying the tier it satisfied, documented
   as such in its own type, and proven by the guard to be unconstructible from a configuration
   value.
4. **The call sites** — `caps`, `ssu2.advertise`, the inventory assertion, and any NTCP2
   advertisement added by 558.
5. **The offline command** — path-free output, counts and labels only, `ConfigSemantic` exit on
   refusal, mirroring 551's contract exactly.

## 7. Work packages

1. **WP1 — the record format and its parser**, with the bounded and exact-consumption tests.
2. **WP2 — the rule and the refusal vocabulary.**
3. **WP3 — the permit type and its construction constraint.**
4. **WP4 — the call-site wiring**, one site at a time, each with a refusal test.
5. **WP5 — the offline command** and its refusal exit.
6. **WP6 — the guard** and its inverted probes, including "a site that decides for itself".
7. **WP7 — negative controls**: a record whose closure path is missing; a record citing a
   non-matching reference revision; a single-family record; a record for a different identity;
   a default-constructed permit; a configuration key that claims to grant advertisement.
8. **WP8 — documentation and inventory**: `specs/CONFORMANCE.md`, `specs/QUALIFICATION-GATES.md`,
   `specs/support.toml` (unchanged advertisement posture), `docs/operations/` operator note,
   ADR 0043.
9. **WP9 — the floor and the closure record.**

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A refusal is typed, logged once per evaluation with its label, and counted. It is
never fatal and never retried in a loop.

**Cancellation.** No new task, timer or channel. The rule is synchronous over a bounded file.

**Restart.** Nothing is cached across restarts; the posture is re-derived.

**Contention.** The record is read once per evaluation into an owned value; no lock is held
across I/O.

## 9. Compatibility and migration

**No wire change.** Nothing here touches an encoding.

**No new configuration key.** The offline command takes the existing `--config`.

**No dependency change.**

**Reversibility.** Removing the record demotes every claim on the next evaluation; no state to
migrate.

## 10. Required tests

- A valid two-family record at the reached tier issues a permit carrying that tier.
- Each refusal label is reachable and distinct.
- A site with no permit advertises nothing.
- A configuration value cannot construct a permit.
- The offline command reports counts and labels, exits `ConfigSemantic` on refusal, and is
  path-free.
- The advertised count is zero and `router.version` is unchanged.
- Guard inversions: each of §4.1–§4.8, reintroduced and caught.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-daemon --test advertisement_evidence_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib -- advertisement --test-threads=1
cargo deny check advisories bans sources
```

## 12. Documentation updates

`specs/CONFORMANCE.md` (the advertisement ladder and what a refusal means),
`specs/QUALIFICATION-GATES.md`, `specs/support.toml` (posture unchanged, stated explicitly),
`docs/operations/` (how to run the pre-flight and read its labels),
`docs/architecture/i2pr-daemon.md`, `docs/adr/0043-public-participation-envelope.md`.

## 13. Acceptance criteria and stop conditions

Accepted when: one rule serves both callers; every advertisement site refuses without a permit;
each refusal label is reachable and tested; configuration cannot issue a permit; the advertised
count is zero; `router.version` is unchanged; the matrix rows are `not claimed`; the offline
command matches 551's contract; and the closure states plainly that **no advertisement issued**.

**Stops** if a call site cannot be wired without a bypass; if the permit cannot be made
unconstructible outside the rule; if the evidence record cannot be verified offline; if verifying
the record would require a network call; or if the only way to demonstrate the gate is to
advertise something.

## 14. Closure evidence required

The record format and parser tests; the rule and its label matrix; the permit's construction
constraint; every call site's refusal test; the offline command's output and exit; the guard with
its inversions; seven or more negative controls; the floor; and an explicit statement that the
advertised set is still empty and that this is the expected outcome on the authorized private
LAN, not a defect.

## 15. Handoff notes

- On the authorized private LAN the permit will **always** refuse, because R3 needs a stock peer
  that selected this router and two independent families. That is the designed behaviour. A
  closure record that reports it as a failure is wrong; a closure record that reports the gate
  as "working" without showing the refusals is worse.
- Do not add a key, flag or environment variable to force a permit. Plan 551's precedent is a
  refusal that names the remedy; follow it.
- Read `plans/closure/network-participation/551-status.md` before designing the refusal
  vocabulary. The pattern is already there and copying its shape is the point.
- ADR 0026's two-family requirement is not negotiable and is the predicate most likely to be
  quietly weakened. The guard must assert it from the record, not from prose.
