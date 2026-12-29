# Plan 558 — an NTCP2 address must be publishable

**Status:** retained-publication-machinery-no-composed-transport. **Subsystem:** ntcp2-transport.
**Registered:** 2026-12-06. **Authority:** ADR 0043 (D2, D3, D4).
**Depends on:** Plan 546 (publication authority and the "runtime is the authority" pattern),
Plan 557 (a non-loopback scope must exist before an address can occupy one).

## 1. Objective

Give an NTCP2 RouterAddress a path to a **published** RouterInfo, under an explicit operator
publication authority, when the operator asserts the host is reachable at that address — and
give it no path at all when they do not.

Today no such path exists. Plan 553's posture is true, and it is also self-fulfilling: the
router cannot claim NTCP2 because there is no route by which an NTCP2 address could ever be
claimed. This plan builds the route. It does not use it: the key defaults `false`, and no
default build gains an NTCP2 address.

## 2. Why ready

**The gates are four, they are independent, and each is one refusal.** Plan 553's WP2 localized
them and its closure record states them:

| # | Gate | Location | What it refuses |
|---|---|---|---|
| 1 | `build_with_ssu2_address` | `crates/i2pr-daemon/src/self_publication.rs:557` → `crates/i2pr-netdb/src/local.rs:268` | every non-SSU2 address style, with `UnqualifiedAddress` |
| 2 | single-transport generator | `crates/i2pr-daemon/src/router_i2np.rs:1815`, refusal at `:1822` | a non-loopback host in the listener-derived record |
| 3 | scoped generator contract | `crates/i2pr-daemon/src/router_i2np.rs:1917` | publication: the record is held locally, never installed into the NetDB |
| 4 | plain install form | `crates/i2pr-runtime/src/ssu2_runtime.rs:4958` | a record naming an NTCP2 address: it requires `ntcp2_addresses.is_empty()` |

**The authority pattern already exists.** Plan 546 §7.1 established that publication is its own
permission and that a dial profile must never widen it; §7.3 established one authority per
question. This plan applies both to the NTCP2 direction rather than inventing a second model.

**The key material already exists.** The private-LAN profile persists NTCP2 transport keys and
produces a stable signed record across restarts
(`docs/operations/ntcp2-private-lan-qualification.md` §1). This plan **consumes** that
material. It does not own key lifecycle: rotation, backup and versioned storage remain Plan
435's, and this plan must not claim them.

**The baseline guard exists and must be re-derived, not deleted.** Plan 553 shipped
`crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs` — four rules, each with an inverted probe.
Rule 3 asserts no NTCP2 token reaches a publication owner; rule 4 asserts the matrix states the
posture. This plan changes the fact those rules pin, so it owns their re-derivation, and §4.6
states exactly what that means.

## 3. Current implementation evidence

A qualification artifact is built from the listener's own endpoint and admitted only inside the
profile's scope. `Ntcp2DialScope::admits` (`crates/i2pr-runtime/src/ntcp2_runtime.rs:1384`)
admits loopback, or RFC1918 IPv4, and nothing else. The private-LAN record is delivered to the
local `local_router_info` watch and never published (`crates/i2pr-daemon/src/lib.rs:3373`).
The controlled-loopback dual record is a **local** NetDB publication the planner never refloods
(`crates/i2pr-daemon/src/floodfill.rs:752`).

So today there are three artifacts — listener-derived, private-LAN, controlled-loopback — and
**none of them can travel**. This plan adds a fourth, and the difference between it and the
other three is the only thing it changes: it may be installed into the NetDB and published.

## 4. Invariants

1. **Default byte-identical.** With the new key absent, no published record names an NTCP2
   address, and every produced record is byte-identical to today's. A guard proves it.
2. **Publication is its own permission.** The `bind` and `dial` keys from Plan 557 do not
   publish. `publish` without an admitted bind scope is refused, and bind without publish still
   publishes nothing.
3. **One authority.** The runtime produces the address; the daemon does not synthesize one and
   does not decide publishability. This is Plan 546 §7.3 applied here.
4. **The three existing artifacts keep their contracts.** The private-LAN record still never
   travels; the controlled-loopback record is still local-only; the listener-derived record
   still refuses a non-loopback host unless the new authority applies to it.
5. **Key lifecycle is not this plan's.** No rotation, no new storage format, no new key
   derivation. The material is consumed as it is produced today.
6. **Plan 553's guard is re-derived, rule by rule, with a written justification.**
   - Rule 1 (the default composes no NTCP2 owner) — **kept unchanged**; this plan does not
     register the owner.
   - Rule 2 (an NTCP2 address is confined to a qualification profile) — **kept and widened
     explicitly**: an address is now confined to a qualification profile *or* an explicit
     publication authority, and the widening is the thing the rule asserts rather than a hole
     in it.
   - Rule 3 (no NTCP2 token reaches a publication owner) — **replaced**, and the replacement
     must be stronger than the original: no NTCP2 address reaches a publication owner *without
     the authority*, and no address reaches one *at all* when the authority is absent. The
     inverted probe must show that removing the authority check fails the new rule.
   - Rule 4 (the matrix matches the posture) — **kept**; the matrix rows stay `not claimed`,
     because a publication path is not interoperability evidence.
   The closure record must quote each rule and name which of these four dispositions applied.
   Deleting a rule without a replacement is a stop condition (§13).
7. **Nothing is advertised.** No `caps` change, no inventory `advertised = true`, no
   `router.version` change. A published address is not an advertisement of capability.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-daemon/src/config.rs` — `[transport.ntcp2] publish_bound_address`, default
   `false`, requiring `enabled` and requiring Plan 557's bind authority.
- `crates/i2pr-daemon/src/router_i2np.rs` — a **fourth** generator: a publishable
  dual-transport record, distinct from the local-only qualification artifacts.
- `crates/i2pr-daemon/src/self_publication.rs` — the SSU2-only builder becomes SSU2-by-default
  with an explicit dual path, without weakening its refusal for every other style.
- `crates/i2pr-runtime/src/ssu2_runtime.rs` — the install form accepts a record naming an
  NTCP2 address only when the authority is present.
- `crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs` — the rule re-derivation of §4.6.
- A lane and a guard.

### 5.2 Out of scope

- Reachability corroboration for the non-loopback bind (Plan 559). Until it lands, this plan's
  authority is the operator's explicit assertion — the same shape Plan 546 uses — and it must
  be documented as an assertion, not as evidence.
- Advertisement (Plan 560).
- Transport composition, fallback, and key lifecycle (Plan 435).
- Any change to the interoperability matrix rows, which stay `not claimed`.

### 5.3 Explicitly refused

- A default-on publication authority, or one inferred from a non-loopback bind.
- Publishing an NTCP2 address whose host is not the address the socket is actually bound to.
- Reusing the private-LAN generator by relaxing its "never published" contract. A new artifact
  with its own contract is the point; weakening an existing contract is not.

## 6. Required production changes

1. **Configuration** — one key, default `false`, with the NAT/reachability precondition and the
   blacklisting consequence in its own documentation (Plan 546 §7.4's rule).
2. **A publishable dual-transport record** — built from the actual bound endpoint and the
   persisted NTCP2 key material, admitted only inside the configured scope, and carrying no
   token it cannot justify.
3. **A publication path** — the daemon may install that record into the NetDB and hand it to
   the publication owner; the floodfill re-check keeps Plan 546 §7.3's one-authority rule.
4. **The install form** — `ntcp2_addresses.is_empty()` becomes "empty unless the authority is
   present", with the refusal retained and named for every other case.
5. **The guard re-derivation** — §4.6, rule by rule.

## 7. Work packages

1. **WP1 — the key and its validation.** Including the refusal when `bind` is absent.
2. **WP2 — the publishable generator.** Fourth artifact, its own contract, its own refusal set.
3. **WP3 — the publication path and the install form.** One authority, no second re-check.
4. **WP4 — the lane.** Default publishes nothing; authority publishes the bound address;
   a record naming an address the socket is not bound to is refused.
5. **WP5 — the guard re-derivation.** The four dispositions, each with an inverted probe.
6. **WP6 — negative controls.** Reintroduce each of the three defects (authority inferred from a
   bind; address not matching the bind; rule 3 deleted rather than replaced) and confirm the
   guard reports each.
7. **WP7 — documentation.** `specs/CONFORMANCE.md`'s posture section gains a forward correction
   (not an edit of the decision), `specs/support.toml` gains no advertisement,
   `docs/operations/ntcp2-private-lan-qualification.md` gains the distinction between a
   qualification artifact and a published record, ADR 0043.
8. **WP8 — the private-LAN measurement (conditional).** Publish an RFC1918 NTCP2 address and
   confirm a peer's `DeliveryStatus`. Record blocked with the reason if the host is unavailable.
   This reaches ADR 0043 **R2-LAN**, not R2-public.
9. **WP9 — the floor and the closure record.**

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Publication is refused with a typed error and counted, exactly as Plan 546
requires. A refused publication changes no record.

**Cancellation.** The generator runs on the publication path that already exists. No new task.

**Restart.** Nothing new is persisted beyond the keys that already persist. A restart rebuilds
the record from the live bind and the stored keys.

**Contention.** The record is built from an owned snapshot of the bind and the key material; no
new lock, no new ordering.

## 9. Compatibility and migration

**No wire change to the encoding.** An NTCP2 address is already representable; what changes is
which record may contain one and where that record may go.

**One new key, default `false`.** Existing configurations parse and behave identically.

**No dependency change.**

**Reversibility.** Removing the key returns the router to today's posture; any published record
is replaced on the next publication cycle by an SSU2-only record, which must be tested.

## 10. Required tests

- Default: no NTCP2 address in any published record; the produced record is byte-identical.
- Authority present: the published record names the bound address and the record verifies.
- Authority present, bind absent: refused, typed, named.
- Address mismatch: refused.
- Round trip: with the authority removed after a publication, the next record is SSU2-only.
- Guard: the four rules with their four dispositions, each inverted.
- Regression: Plan 546's guard, Plan 557's guard, and Plan 553's remaining rules.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test publication_bound_address_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ntcp2_publication -- --test-threads=1
cargo test --locked -p i2pr-runtime --all-targets -- --test-threads=1
```

## 12. Documentation updates

`specs/CONFORMANCE.md` (the posture section's forward correction and the "not claimed" matrix
rows), `specs/QUALIFICATION-GATES.md`, `specs/support.toml` (surface added if warranted; no
advertisement), `docs/architecture/i2pr-daemon.md`, `docs/architecture/i2pr-netdb.md`,
`docs/operations/ntcp2-private-lan-qualification.md`, ADR 0043.

## 13. Acceptance criteria and stop conditions

Accepted when: the default is byte-identical; an authorized build publishes an NTCP2 address
that verifies; an unauthorized build cannot, through any of the four gates; the guard's four
rules are each re-derived with a written disposition and an inverted probe; Plan 546's and 557's
guards are green; the matrix rows stay `not claimed`; nothing is advertised.

**Stops** if any of the four gates can only be opened by removing a guard rule rather than
replacing it; if the publishable record requires synthesizing key material this tree does not
carry; if the private-LAN generator's "never published" contract would have to be relaxed; or if
the only available evidence for the published record is a loopback recipient, which would
establish nothing.

## 14. Closure evidence required

The four dispositions with justifications; the lane; the guard; six or more negative controls;
byte-identical default proof; the round-trip withdrawal test; 546/557/553 guards green; the
floor; WP8 measured or recorded blocked. The closure record must state that the interoperability
matrix rows remain `not claimed`, and why — a publication path is not evidence that a stock
router will accept what it publishes.

## 15. Handoff notes

- Do not edit `plans/closure/ntcp2-transport/553-status.md`. It keeps
  `decided-ssu2-only-production-posture`. This plan's forward correction lives in
  `specs/CONFORMANCE.md` and cites both records.
- Do not touch `Ntcp2DialScope::admits` (`ntcp2_runtime.rs:1384`) — that is Plan 557's.
- Do not touch the controlled-loopback local publication in `floodfill.rs:752`.
- The tempting shortcut is to let the private-LAN artifact be published "because it is already
  built and already signed". That is exactly the contract Plan 496 wrote, and relaxing it would
  put an RFC1918 address into a NetDB the operator did not authorize. Refuse it.
