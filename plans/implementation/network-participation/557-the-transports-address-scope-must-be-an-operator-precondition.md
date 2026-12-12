# Plan 557 — the transports' address scope must be an operator precondition

**Status:** passed-operator-address-scope (closed). **Subsystem:** network-participation.
**Registered:** 2026-12-06. **Authority:** ADR 0043.
**Prerequisite for:** Plan 558 (NTCP2 publication path).

## 1. Objective

Let an operator permit the router's own transports to **bind** and to **dial** an address
outside loopback and RFC1918, in both families, with one typed key per direction per surface
— and let nothing else change. This plan grants two permissions and only two: `bind` and
`dial`. It does not make an address publishable, and it does not advertise anything.

The boundary is not a discovery. `specs/QUALIFICATION-GATES.md:1597` records it and names its
own remedy: "the **dial scope** limit — the transport's own dial target accepts a loopback
endpoint or an RFC1918 IPv4 address, so a public deployment cannot use the pool today — is a
transport boundary with its own plan-of-record." No such plan existed. This is it, extended to
the bind direction because a transport that may dial a public peer but can only bind loopback
is still not deployable.

## 2. Why ready

**The predicates are six, each one condition, and each already named.** ADR 0043's table is
the inventory: two qualification-profile enums with no public variant
(`crates/i2pr-daemon/src/config.rs:2047`, `:1774`), one dial admission that refuses every
public literal (`crates/i2pr-runtime/src/ntcp2_runtime.rs:1384`), two publication-side clamps
that this plan must **not** touch (they belong to Plan 546), and the NTCP2 publication absence
(Plan 558's subject).

**The authorization exists.** Plan 546 §1 established that "the loopback-only predicates were
never an architectural invariant" and that the judgement belongs to the operator. ADR 0043 D1
extends that from publication to bind and dial, and D2 requires the four permissions to stay
separate. This plan is the mechanical consequence, not a new argument.

**It is offline-testable and can close without a host.** Every rule here is a pure function of
a configuration and a `SocketAddr`/`IpAddr`: keys gate scopes, scopes admit literals, and a
guard asserts the default is byte-identical. The authorized private-LAN pair is needed only
for one measurement (WP8), and that measurement is recorded as blocked rather than simulated
if the host is unavailable. **This plan's acceptance does not depend on WP8.**

**No hard dependency.** Plan 546 is registered but not executed, and this plan does not read
publication material. The two are parallel; 558 depends on both.

## 3. Current implementation evidence

| Surface | Section | Profile type | Maximum reach today |
|---|---|---|---|
| NTCP2 | `[transport.ntcp2]` | `Ntcp2QualificationProfile` (`config.rs:1774`) | `PrivateLanQualification` — RFC1918 IPv4 only |
| SSU2 | `[ssu2]` | `Ssu2QualificationProfile` (`config.rs:2047`) | `PrivateLan` — RFC1918 IPv4 only |

The two surfaces are already asymmetric — NTCP2 nests under `[transport]`, SSU2 is top-level.
That asymmetry predates this plan, is user-visible, and is **not** this plan's to fix; the new
keys follow each surface's existing shape rather than inventing a shared one.

`Ntcp2DialScope::admits` is the only dial admission in the tree for NTCP2:

```text
// crates/i2pr-runtime/src/ntcp2_runtime.rs:1384
pub fn admits(&self, ip: IpAddr) -> bool {
    match self {
        Self::Loopback => ip.is_loopback(),
        Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private()),
    }
}
```

Both arms are closed sets. There is no arm that admits a public literal, and the function's own
documentation says so: "loopback, the unspecified address, public IPv4, IPv6 (including
unique-local and IPv4-mapped forms) are all refused."

## 4. Invariants

1. **The default posture is byte-identical.** With neither new key present, every bind is
   loopback, every dial target is loopback or RFC1918, and the produced records are unchanged.
   A guard proves this, not a lane.
2. **Four permissions stay four.** Granting `bind` does not grant `dial`; granting either does
   not make an address publishable and does not advertise anything. Each must be proven by its
   own test, and the inverse must be proven too.
3. **The private-LAN profiles are not deprecated and not widened.** They remain the only way to
   reach an RFC1918 endpoint, and adding a public scope must not make them admit anything new.
4. **No new listener, port, task, channel or dependency.** The change replaces an admission
   predicate; it adds no surface.
5. **Client and administrative listeners are untouched.** ADR 0043 D6 and `GUARDRAILS.md:188`
   stand. No `[sam]`, `[i2cp]`, `[i2pcontrol]`, `[service_tunnels]` or `[console]` key moves.
6. **Plan 546's predicates are untouched.** The publication clamps and the corroboration gate
   are 546's; this plan must not relax them by one character, and 546's guard must stay green.
7. **Nothing is advertised.** `router.version` stays `0.9.62`
   (`crates/i2pr-netdb/src/local.rs:172`); the inventory's advertised count stays zero.
8. **One authority per question.** The surface's scope is decided in one place and read
   everywhere; no second re-check is introduced to duplicate it (Plan 546 §7.3).

## 5. Scope

### 5.1 In scope

- `crates/i2pr-daemon/src/config.rs` — per-surface `public_bind` / `public_dial` keys, their
  validation, and their projection into the runtime configuration types.
- `crates/i2pr-daemon/src/ntcp2_activation.rs` — the gate's new branch and its typed refusal
  for a request that is incoherent with the selected profile.
- `crates/i2pr-runtime/src/ntcp2_runtime.rs` — the dial-scope admission for the new scope.
- The SSU2 runtime's dial admission and bind-shape validation, wherever the SSU2 surface
  currently clamps a literal.
- A guard and a lane.

### 5.2 Out of scope

- Publication of a non-loopback bound address (Plan 546; then Plan 558).
- Reachability corroboration for a non-loopback bind (Plan 559).
- Advertisement of any kind (Plan 560).
- The NTCP2 transport's composition, key lifecycle, and two-family fallback (Plan 435).
- NAT traversal, hole punching, introducers (unowned; ADR 0043 does not authorize them).
- Any client or administrative listener (ADR 0043 D6).

### 5.3 Explicitly refused

- A single key that grants both directions. The two are separate because a router may
  legitimately be willing to dial a public peer while not being reachable itself.
- A key that grants a permission and also implies publication. Publication needs 546's
  authority, and conflating them is the coupling 546 §7.1 exists to prevent.

## 6. Required production changes

1. **Configuration** — one `bool` per direction per surface, default `false`, with
   `deny_unknown_fields` retained throughout. Each key requires: the surface enabled; an
   explicit non-zero listen port when `public_bind` is set; and, for `public_dial`, no
   additional shape requirement beyond the surface being enabled. The keys' own documentation
   carries the failure they can cause (see §13), not only the plan.
2. **Scope model** — the dial scope gains an operator scope that admits any unicast literal
   that is neither unspecified, multicast, nor otherwise structurally invalid. The bind scope
   gains the same widening. Both are constructed from configuration and never inferred from a
   bound socket.
3. **Admission wiring** — the daemon passes the configured scope to the runtime instead of
   deriving it exclusively from the qualification profile, and the profile keeps its current
   meaning when the new keys are absent.
4. **Refusals** — every new refusal is typed and named. A configuration that asks for a public
   bind without an explicit port, or a public scope while the surface is disabled, is refused
   at parse or semantic validation, not at first use.

## 7. Work packages

1. **WP1 — configuration keys and validation.** Both surfaces, both directions, with the
   refusal set of §6.1 and unit tests for each refusal and each acceptance.
2. **WP2 — the runtime scope model.** The new admittance arms, plus the invariant that an
   absent key reproduces today's admission set exactly.
3. **WP3 — daemon wiring.** Scope construction, projection, and the activation gate's new
   branch; the surface's existing profile semantics preserved.
4. **WP4 — the lane.** A configuration matrix proving: neither key → today's scopes; `dial`
   only → public dial admitted, bind still loopback; `bind` only → public bind admitted, dial
   unchanged; both → both.
5. **WP5 — the guard.** Pins §4's invariants, with an inverted probe for each: a default that
   admits a public literal, a key that widens the other direction, a widened private-LAN
   profile, a touched 546 predicate, a moved client listener.
6. **WP6 — negative controls.** Prove the guard fires: reintroduce each of the five defects
   above in a scratch copy and confirm the guard reports it.
7. **WP7 — documentation and inventory.** `specs/CONFORMANCE.md`,
   `specs/QUALIFICATION-GATES.md`, `specs/support.toml` (no new `advertised = true`),
   `docs/architecture/i2pr-runtime.md`, `docs/architecture/i2pr-daemon.md`, ADR 0043's
   cross-reference, and the operator note described in §13.
8. **WP8 — the private-LAN measurement (conditional).** With the authorized pair: bind a
   non-loopback address on both surfaces, dial it from the peer, and record sanitized counts
   only. **If the host is unavailable, record the measurement as blocked with the reason;
   do not substitute a loopback run and call it a non-loopback result.**
9. **WP9 — the floor and the closure record.**

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Every refusal is typed and categorical. A refused scope names the key that would
fix it. Nothing is retried: a scope refusal is a configuration fact, not a transient one.

**Cancellation.** No new await, no new task, no new channel. The scope is read from
configuration the service already holds.

**Restart.** Nothing is persisted. A restart re-derives both scopes from the configuration.

**Contention.** One `bool` per direction is read on a path that already reads configuration.
No new lock.

## 9. Compatibility and migration

**No wire change.** RouterInfo encoding and signatures are untouched; what changes is which
addresses a socket may occupy or reach.

**Two new keys per surface, all default `false`.** An existing configuration file parses and
behaves identically — this is invariant 1 and the guard's strongest assertion.

**No dependency change**, no manifest change.

**Reversibility.** Removing the keys returns the router to today's admission set with no state
to migrate.

## 10. Required tests

- Configuration: default-false matrix; enabled-with-key accepted; key-without-enabled refused;
  `public_bind` without an explicit port refused; unknown key refused.
- Admission: loopback admitted only under the loopback scope; RFC1918 only under the private
  scope **and** the operator scope; a public literal admitted **only** under the operator scope;
  unspecified, multicast and structurally invalid literals refused under every scope.
- Independence: four tests, one per permission pair, proving that granting one does not widen
  another.
- Regression: Plan 546's predicates unchanged; Plan 553's `ntcp2_posture_boundary.rs` still
  green with its rules unmodified.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-daemon --lib -- config:: --test-threads=1
cargo test --locked -p i2pr-daemon --test ntcp2_activation -- --test-threads=1
cargo test --locked -p i2pr-runtime --all-targets -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1
```

plus this plan's own lane and guard, the routine floor, and
`python3 scripts/check-plan-registry-drift.py`.

## 12. Documentation updates

`specs/CONFORMANCE.md` (what is and is not claimable after this plan — the answer is "no new
claim"), `specs/QUALIFICATION-GATES.md` (the boundary §1597 named, now owned),
`specs/support.toml` (a surface may be added; **no** `advertised = true`),
`docs/architecture/i2pr-runtime.md`, `docs/architecture/i2pr-daemon.md`, ADR 0043.

## 13. Acceptance criteria and stop conditions

Accepted when: the default posture is byte-identical; each key grants exactly one permission;
a public literal is admitted by admission only under an explicit key; Plan 546's and Plan 553's
guards are green and unmodified; nothing is published and nothing is advertised; and the
configuration documentation states, in the key's own text, that a host which is not directly
reachable at its bind address must not set `bind` (the blacklisting consequence Plan 546 §1
records).

**Stops** if the change would require relaxing a publication predicate (that is 546's or 558's
authority), if one key would widen two permissions, if a client or administrative listener's
bind rule would move, or if the only way to prove the change is to claim a reachability the
evidence does not support.

## 14. Closure evidence required

Configuration matrix with every refusal and every acceptance; admission matrix; four
independence tests; the guard plus its six negative controls; 546 and 553 guards green and
byte-identical; the floor; WP8 either measured with sanitized counts or recorded blocked with
its reason. The closure record must state which tier of ADR 0043 D3 this plan reaches — the
honest answer is **neither R1 nor R2**, because a permission is not evidence.

## 15. Handoff notes

- Do not touch `publication_material`, `note_explicit_bind_for_controlled_qualification`,
  `floodfill::is_normal_qualified_address`, or `build_with_ssu2_address`. All four belong to
  546 or 558.
- The two surfaces are asymmetric by history. Follow each one's existing shape; do not
  unify them in this plan.
- Plan 553's guard asserts that an NTCP2 address is confined to a qualification profile. That
  remains true after this plan — an admitted scope is not a publication. 558 owns changing it.
