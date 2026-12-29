# Plan 553 closure — NTCP2 is SSU2-only in production

**Status: closed (decision + guard, no production change).** Closure token:
`decided-ssu2-only-production-posture`.

- Plan: `plans/implementation/ntcp2-transport/553-ntcp2-must-interoperate-or-be-explicitly-out-of-scope.md`
- Commits: (uncommitted; the parent commits)
- Decision: `specs/CONFORMANCE.md`, "NTCP2 is SSU2-only in production
  (Plan 553, decided 2026-12-05)"
- Guard: `crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs`

## What this plan closes

The NTCP2 chain ended in ambiguity rather than in a result: a protocol defect
was localized but never attributed, and the only passes outside a lab were at
controlled-loopback scope. Plan 553's job was to decide, from the closure
records, whether the tree interoperates at a stated scope or records an
explicit posture. The audit found **no new mechanism**, so the plan's single
controlled attempt (WP3) was correctly not spent; the deliverable is the
recorded posture and the guard that keeps it honest.

**The production posture is SSU2-only.** A router running the default
configuration -- and any router outside the two explicitly named NTCP2
qualification profiles -- has no NTCP2 listener, builds no NTCP2 address,
publishes only an SSU2 address, and advertises no NTCP2 capability. Nothing
was removed: nothing was advertised before this plan either. Per the plan's
§16 this is the **posture**, not a limitation.

## WP1 -- decision audit

| Attempt | Closure | What it proved | What it did not prove | Mechanism left unattributed |
| --- | --- | --- | --- | --- |
| 099/100 | `plans/closure/ntcp2-transport/099-status.md:15`, `:16` | One forward instrumented session reached `noise_authenticated` against pinned i2pd; the i2pd listener reported authenticating i2pr. | That i2pr observed the same stage. The dialer recorded `tcp_connected` and then `reference-events-missing` (`099-status.md:18-26`). | The post-Noise `SessionConfirmed` cross-side stage divergence has no shared correlation token, so neither side owns it. |
| 424 | `plans/closure/ntcp2-transport/424-status.md:4`, `:18-24` | The responder's terminal operation is identified (`responder_session_confirmed_read_closed`) and preserved in bounded error context. | A common cause: the pinned helper exited 66 with `control-dialing-session-not-established` and reported no SessionRequest or SessionConfirmed milestone, so its result cannot be attributed to that read. | The helper/session correlation between the i2pr read closure and the i2pd session-not-established report. |
| 446 | `plans/closure/ntcp2-transport/446-status.md:5`, `:9-15` | Pinned i2pd 2.61.0 source and executable were available and pristine; the data-directory-before-config ordering was identified. | Any protocol evidence: the normal-daemon control never isolated its data directory, so no admissible process pair existed. | None in the protocol; the gap is fixture isolation. |
| 455 | `plans/closure/ntcp2-transport/455-status.md:4`, `:7-31` | Gate A (i2pr initiator to stock NTCP2, decoded `DatabaseStore` receipt) and Gate B (stock-owned SAM workload over a four-peer NTCP2-only topology) passed. | Gate C: a stock-owned request delivered to an i2pr NTCP2 responder, and the negative matrix. | The stock-to-i2pr direction's missing send trigger. |
| 456 | `plans/closure/ntcp2-transport/456-status.md:4`, `:7-15` | The normal daemon owns a controlled-loopback NTCP2 listener and initiator with persisted identity-bound keys and a verified signed address. | Any stock peer, public reachability, or dual-family continuity. | None claimed; controlled scope only. |
| 459 | `plans/closure/ntcp2-transport/459-status.md:4`, `:7-25` | Controlled-loopback router-I2NP dispatch, one bounded ingress queue, and an initiator lookup with a correlated reply. | Stock-to-i2pr delivery; same controlled scope. | None claimed; controlled scope only. |
| 460 | `plans/closure/ntcp2-transport/460-status.md:4`, `:29-40` | The stock send precondition is a peer **selection**, not a transport write: pinned i2pd dials only after a normal caller selects a floodfill or transit identity. | Any reason to expect an idle stock peer to dial i2pr. | The stock peer's selection of i2pr, which the loopback controlled profile cannot produce and must not fabricate. |

Two mechanisms remain unattributed and **neither is an i2pr wire defect**: the
post-Noise stage divergence without a shared token (099, 424), and the absent
stock-owned send in the stock-to-i2pr direction (446, 460). WP3's gate ("only if
WP2 names a new mechanism") was therefore not met, and no attempt was spent.

## WP2 -- source-locked localization (this repository)

Question 1: *can any production path emit an NTCP2 address into a published
RouterInfo today?* Settled, in two parts.

- **The default and every non-qualification configuration: no.** The switch
  defaults off (`crates/i2pr-daemon/src/config.rs:1086`), the profile
  defaults `disabled` (`:1090`), the owner is registered only behind that
  switch (`crates/i2pr-daemon/src/lib.rs:1038`), and the pure gate refuses the
  default shape and every shape without an explicit profile
  (`crates/i2pr-daemon/src/ntcp2_activation.rs:70`). The router's own
  publication path builds through `build_with_ssu2_address`
  (`crates/i2pr-daemon/src/self_publication.rs:557`), which refuses every
  non-SSU2 style with `UnqualifiedAddress`
  (`crates/i2pr-netdb/src/local.rs:268`); the router publication owner names
  no NTCP2 address at all
  (`crates/i2pr-daemon/src/router_info_publication.rs`), and the plain
  install form refuses a record that names one
  (`crates/i2pr-runtime/src/ssu2_runtime.rs:4958`).
- **A qualification profile: yes, but confined.** A dual-transport record is
  built only when a profile-derived boolean is set
  (`crates/i2pr-daemon/src/lib.rs:3373-3376`); the single-transport record
  carries the listener's own endpoint
  (`crates/i2pr-daemon/src/router_i2np.rs:1815`, refusing a non-loopback host
  at `:1822`); the scoped generator admits only endpoints inside the
  profile's scope (`:1940`, `:1949`); and no scope admits a publicly
  routable literal (`crates/i2pr-runtime/src/ntcp2_runtime.rs:1384`:
  loopback only, or RFC1918 IPv4 only). The private-LAN record is held locally
  and never published to the NetDB
  (`crates/i2pr-daemon/src/lib.rs:3364-3368`,
  `crates/i2pr-daemon/src/router_i2np.rs:1917`), and the controlled-loopback
  dual record is a **local** NetDB publication with no reflood actions
  (`crates/i2pr-daemon/src/floodfill.rs:752-759`, `:765`).

So a default-off switch is not the proof; the proof is that every emitting path
is profile-gated **and** every profile's address scope excludes public
literals, with publication confined to the local store.

Question 2: *do the conformance rows agree with the posture?* They did not
contradict it -- no row claimed `passed` -- but both NTCP2 rows said
`pending`, which is the ambiguity this plan ends. They now state
`not claimed` and cite this record.

## WP4 -- the decision

`specs/CONFORMANCE.md` gains one section, "NTCP2 is SSU2-only in
production (Plan 553, decided 2026-12-05)", with the audit table, the
consequences, the source citations above, and an explicit "what this posture
does not claim" paragraph. The interoperability matrix's two NTCP2 rows changed
from `pending` to `not claimed`. No historical row or closure record was
rewritten; the correction is forward and cites this plan.

## WP5 -- the guard

`crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs` -- four rules, each with
its own inverted probe, plus five probe controls:

1. `the_default_configuration_opens_no_ntcp2_surface` -- the three defaults,
   the registration switch, and the pure gate called behaviourally (default
   shape refused, enabled-without-profile refused, controlled loopback
   admitted as the positive control).
2. `an_ntcp2_address_is_confined_to_a_qualification_profile` -- the
   profile-derived dual switch, the listener-endpoint single record, both
   generator scope refusals, and the `Ntcp2DialScope::admits` bodies that
   admit no public literal.
3. `an_ntcp2_address_never_reaches_a_peer` -- both publication owners name
   no NTCP2 token, the SSU2-only builder refuses other styles, the plain
   install form requires `ntcp2_addresses.is_empty()`, and the controlled
   record stays a local NetDB publication.
4. `nothing_is_advertised_and_the_matrix_matches_the_posture` -- every
   `ntcp2.*` surface is unadvertised (with a count floor so the scan cannot
   pass vacuously), the decision heading exists, and the matrix probe refuses
   `pending` and refuses `passed` without a closure record that exists on
   disk.

The matrix probe is itself tested against four documents: a bare `passed` is
reported, a `pending` row is reported, a closure-backed `passed` is
accepted, and a row that states nothing is reported. The guard needs no
network, no built binary and no environment variable.

## Requirement-to-evidence matrix

| Plan requirement | Evidence |
| --- | --- |
| §7 WP1 -- audit table from the closure records | the WP1 table above, with `file:line` citations |
| §7 WP2 -- source-locked localization | the two settled questions above, with production citations |
| §7 WP3 -- one attempt only if a new mechanism is named | no new mechanism; attempt not spent (this record) |
| §7 WP4 -- record the decision | `specs/CONFORMANCE.md`, "NTCP2 is SSU2-only in production (Plan 553)" |
| §7 WP5 -- guard the posture | `crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs`, 21 tests |
| §10 -- guard: no NTCP2 address while unqualified | rules 1--3 |
| §10 -- guard: rows and posture agree, no bare `passed` | rule 4 and the matrix probe controls |
| §13.1 -- a written decision derived from the records | the conformance section, not prose alone |
| §13.2 -- SSU2-only stated and proved | rules 1--3 pass on the tree |
| §13.3 -- no reference patched, pins unchanged | no reference or manifest touched |
| §13.4 -- nothing advertised | rule 4; zero `advertised = true` in the inventory |
| §15 -- audit, localization, posture, negative controls | this record plus the guard's inverted probes |

## Focused verification

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1` | Passed: 21 passed, 0 failed |
| `cargo test --locked -p i2pr-transport-ntcp2 --all-targets` | Passed: 35 passed, 0 failed |
| `bash scripts/check-ntcp2-vectors.sh` | Passed: "NTCP2 vector manifest is complete and hashes match." |
| `bash scripts/check-ntcp2-interoperability.sh` | Passed: "Plan 099 NTCP2 interoperability static check: OK" |
| `cargo fmt --all --check` | **Fails outside this plan's ownership.** The only diffs are `crates/i2pr-daemon/src/error.rs` and `crates/i2pr-daemon/src/health.rs`, both carrying another worker's in-flight edits; the new guard is rustfmt-clean (verified by formatting it alone and re-running the check). |
| `cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings` | **Fails outside this plan's ownership.** Three pre-existing lints in the untouched `crates/i2pr-daemon/src/bootstrap.rs` -- `clippy::useless_conversion` at lines 882 and 883 and `clippy::manual_contains` at line 910, introduced by the in-flight dependency bump. Re-running with only those two lint names allowed compiles the whole crate, including the new guard, clean. |

## What is still not claimed

- **No stock NTCP2 interoperability at any stated scope.** Neither direction of
  the interoperability matrix is claimed; the controlled-loopback passes
  (456, 459, 461) are not stock evidence.
- **No attribution of the post-Noise divergence.** Plans 099/424 stopped with
  no shared token; this record does not name a cause.
- **No production NTCP2 transport.** The two qualification profiles remain
  opt-in, loopback-only or RFC1918-only, and non-advertised.
- **No `specs/support.toml` change.** The inventory surfaces stay
  `status = "experimental"`, `scope = "required-later"`,
  `advertised = false`; the decision text lives in `specs/CONFORMANCE.md`.
  A future plan may want to restate the surfaces' notes; this plan's ownership
  did not include that file.
- **`plans/registry.md` is untouched.** Its row still reads `registered`; the
  parent integrates the closure.

## Deviations and notes

- **No production code changed.** The plan's §6 allows "none"; that is the
  branch taken because WP2 found no new mechanism.
- **WP3 not spent.** Spending it would have required an authorized two-host lab
  and a stock-owned send; this host has neither, and an unchanged-input retry
  is forbidden by the planning rules.
- The existing Plan 496 lane is
  `crates/i2pr-daemon/tests/ntcp2_private_lan_profile.rs`. The plan's §11
  names a `ntcp2_private_lan_qualification` target that does not exist; the
  lane's real name is the one cited here.
- The working tree already carried unrelated changes when this plan started
  (`Cargo.toml`, `Cargo.lock`, `README.md`, `cli.rs`, `error.rs`, `lib.rs`,
  `main.rs`, `specs/support.toml`, a new `health.rs`, packaging files); they are
  not this plan's change, and they are why the workspace-wide format and clippy
  commands cannot be reported green here. The guard pins source text in
  `lib.rs` and `support.toml`, so a concurrent edit to either can make it fail;
  that is the guard working, and the fix is to re-read the posture, not to
  loosen the rule.
