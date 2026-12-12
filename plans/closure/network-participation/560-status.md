# Plan 560 closure — advertisement must be evidence-gated

**Status: closed — `passed-evidence-gated-advertisement-with-no-advertisement-issued`.**
One verification rule now answers whether this router may assert a capability;
it consults a bounded evidence record on disk and returns either a typed permit
or a named refusal. The offline pre-flight and the daemon's capability seam both
call it. **No advertisement issued, and none can on this host**: the permit
requires R3, R3 requires a stock peer that selected this router across two
independent families, and the authorized private LAN cannot produce that. The
advertised set stays empty. This is the designed outcome, not a defect.

- Plan: `plans/implementation/network-participation/560-advertisement-must-be-evidence-gated.md`
- Implementation: committed at `7bd0c7c0` (new
  `crates/i2pr-daemon/src/advertisement.rs` and
  `crates/i2pr-daemon/tests/advertisement_evidence_boundary.rs`; edits to
  `cli.rs`, `main.rs`, `error.rs`, `floodfill.rs`, and the minimal dispatch in `lib.rs`).
- Depends on: Plans 557 (closed, `passed-operator-address-scope`), 558 (retained),
  559 (`passed-non-loopback-reachability-corroboration`), and the stock-peer
  evidence Plans 434/435 own — **which does not exist and which this LAN cannot
  produce**.

## Two plan premises reconciled, not implemented

**1. `ssu2.advertise` is not a capability advertisement and is deliberately
not gated.** The tree says it plainly: `SelfPublicationOwner::new(ssu2_config.advertise)`
(`crates/i2pr-daemon/src/lib.rs`, the self-publication owner) makes that key the
**publication authority** for the router's own qualified SSU2 address. It
asserts no letter and no claim. Gating it behind this permit would have broken
every self-publication lane and misread the key. ADR 0043 D2 already separates
`publish` (an address may appear) from `advertise` (a capability may be
asserted); this plan implements the second without touching the first.

**2. Capability letters are produced by one builder family, and this rule
answers a different question.** The letters come from
`crates/i2pr-netdb/src/local.rs`: `f` (`build_floodfill`), the bandwidth
classes `K/L/M/N/O/P/X` (`build_floodfill_with_bandwidth_class`,
`build_controlled_addressed_with_bandwidth_class`), `R`
(`build_floodfill_reachable*`), and `C`
(`build_with_ssu2_relay_role_address`). The ADR 0027
`FloodfillAdvertisementPermit` answers *"is the role Active?"*; this plan's
`AdvertisementPermit` answers *"is there verified evidence this claim is
real?"*. Both are required where a letter would be asserted, and the daemon
obtains the role permit where it already did
(`crates/i2pr-daemon/src/floodfill.rs`, `prepare_normal_activation`).

**3. Inventory counts reconciled to the live file.** The brief said 142
surfaces / 133 explicit false / 9 unmarked. At closure the live file declares
**144** `[[surface]]` blocks, **0** `advertised = true`, **139** explicit false and
**5** unmarked — Plans 557–559 registered surfaces concurrently, twice. The
guard therefore asserts the **property** (no `advertised = true` anywhere; every
`ntcp2.*` surface explicitly unadvertised), not a count, so the next legitimate
surface registration cannot break it.

## The rule

`crates/i2pr-daemon/src/advertisement.rs::verify_advertisement_evidence` is the
single rule. It is bounded (16 KiB record, 8 rows, 1 MiB cited file, 128-byte
citation name), exact-consumption (`deny_unknown_fields` on both the record and
each row), synchronous, and it starts no task, timer, channel or network call.
The record path is resolved by the caller through
`evidence_record_path(data_dir)` → `<data_dir>/advertisement/evidence.toml`,
and a cited closure record is resolved **relative to the record's own
directory**, so an installed router needs no repository checkout.

Schema 1:

```toml
schema = 1
tier = "r3"                 # r1 | r2-lan | r2-public | r3
router_identity = "<64 lowercase hex>"   # the router this evidence is about
[[evidence]]
family = "i2pd"             # i2pd | java | i2p+ (i2p+ collapses to java)
direction = "inbound"       # inbound | outbound
closure_record = "550-status.md"        # relative, beside evidence.toml
commit = "635b013a612ff47278ef02acf8580a28e10e26c5"
counts_hash = "<64 lowercase hex>"
```

`router_identity` is an addition to the brief's shape, and it is required for
`foreign-identity` to be reachable at all: without a subject in the record there
is nothing to compare. It is the public router hash other routers already see in
this router's RouterInfo; the pre-flight never prints it.

Fixed predicate order, one label per unmet predicate:

| # | Label | Predicate |
| --- | --- | --- |
| 1 | `no-record` | no resolved record path, or nothing at it |
| 2 | `unreadable-record` | symlink, not a regular file, or open/read failed |
| 3 | `empty-or-oversize` | zero bytes, or over 16 KiB |
| 4 | `record-malformed` | not TOML, unknown/missing field, wrong type, unknown direction, malformed revision, citation that leaves the record's directory |
| 5 | `schema-unsupported` | `schema` is not 1 |
| 6 | `foreign-identity` | `router_identity` is another router |
| 7 | `family-unsupported` | no frozen pin for that family here (e.g. `emissary`) |
| 8 | `counts-hash-malformed` | not 64 lowercase hex |
| 9 | `closure-record-missing` | the citation is not a bounded regular file beside the record |
| 10 | `reference-revision-mismatch` | commit is not the family's frozen pin |
| 11 | `single-family` | fewer than two **distinct** families (ADR 0026) |
| 12 | `no-inbound-selection` | fewer than two families recorded a peer that selected this router |
| 13 | `tier-not-reached` | the record reached a rung below R3 |

**ADR 0026 is asserted from the record, not from prose.** Families are counted
by identifier after alias collapse: `java` and `i2p+` are one family, so a
record pairing them is `single-family`, and listing one family twice is still
one family. Rows are never counted as families.

Frozen pins (unchanged): i2pd `635b013a612ff47278ef02acf8580a28e10e26c5`,
Java I2P `9134f808337b401e8e53c73734c81fab04280c9d`.

## The permit and its construction constraint

`AdvertisementPermit` has one private field (`tier: AdvertisementTier`), no
`Default`, no `Deserialize`, no `Copy`, no public constructor, and a redacted
`Debug` (`AdvertisementPermit(..)`). It is constructed by exactly one expression
in the crate, inside the rule. Proof:

- the guard counts `AdvertisementPermit { tier` occurrences in the module — must
  be exactly 1, and must follow the rule's definition;
- it scans **every** `.rs` file under `crates/i2pr-daemon/src` for a construction
  outside the module — must be none;
- it rejects `impl Default for AdvertisementPermit`, a manual `Deserialize` impl,
  and any `fn new` in the module;
- the configuration type is asserted not to name the permit at all, and the rule
  is asserted not to mention `crate::config`, `std::env` or `Config::`;
- at runtime, a configuration carrying `[advertisement] tier = "r3"` or
  `advertisement_permit = true` is refused by `Config::parse` as an unknown field.

The claim shape is a two-arm enum, so a site cannot read a refusal as an empty
permit: `AdvertisementClaim::Evidenced` / `AdvertisementClaim::Withheld`,
produced only by `AdvertisementVerification::into_claim`.

## Call sites

**The offline pre-flight** — `i2pr advertisement verify --config <path>`, mirroring
Plan 551's `i2pr reseed-anchors verify` exactly: nested clap subcommand, the
existing `--config`, an offline branch in `execute` with no runtime or network
start, its own output branch in `main.rs` separate from `RunReady`, and
`DaemonError::AdvertisementRefused` → **exit 12** (`ConfigSemantic`). A missing
identity is the identity category (**exit 41**), matching `i2pr health`'s
precedent, because the record cannot be matched to a router without it.

Output on admission (counts and stable labels only — no path, no hash, no peer):

```text
advertisement evidence verified: rows=2 families=2 inbound_families=2 tier=r3
```

Output on refusal (stderr, exit 12):

```text
advertisement error: advertisement refused: tier-not-reached (rows=2, families=2, inbound_families=2, declared_tier=r2-lan)
```

**The daemon's capability seam** — `prepare_normal_activation` in
`crates/i2pr-daemon/src/floodfill.rs` now takes the resolved record and asks
the rule before it asserts `f`. With a permit it builds `caps=f` as before; with
a refusal it builds **`build_floodfill_withdrawal`** — the qualified address
survives, the capability letter does not — and the activation still completes.
`FloodfillServiceState` resolves the path from the same configuration parse
that already carries operator intent (`refresh_intent`), counts every withheld
claim (`advertisement_refusals`) and logs a label **once per transition**, never
per tick. A deleted or edited record demotes the claim on the next activation;
nothing is cached as a verdict across restarts.

**`activate_normal`** (the one-shot entry point) carries no resolved record, so
it names `CapabilityForm::Withheld` and never advertises. The live router does
not use it; it is fail-closed rather than a second policy.

**The controlled-loopback qualification lane is not gated by this rule**, and
that is a recorded exemption rather than an oversight. `activation_tail` builds
its `fR` record under Plan 496's `LoopbackReachabilityProof` inside a profile
that cannot run outside loopback, its fixtures live in
`tests/floodfill_controlled_lifecycle.rs` which this session does not own, and
its letters are qualification evidence, not a public claim. The exemption is
named `CapabilityForm::Qualification` in one enum, is reachable only from
`activate_controlled`, and is a **follow-up**: when that lane is next touched,
it should either consult this rule or be recorded as out of scope by its own
plan.

**Address-only NTCP2 publication is not a capability site.** `decide_ntcp2` /
`apply_ntcp2` / `refresh_ntcp2` in `self_publication.rs` and the fourth
`i2pr-netdb` builder carry addresses, not letters. They assert no capability,
and gating them would gate publication (a different authority). They were not
touched.

## Guard — rules and inverted probes

`crates/i2pr-daemon/tests/advertisement_evidence_boundary.rs`, 20 tests:

| Rule | Inverted probe |
| --- | --- |
| permit constructible only by the rule | another module's construction; a `Default` impl |
| configuration cannot construct a permit | the rule importing `crate::config`; a CLI `force_advertise` flag |
| the seam withholds without a permit | the seam's rule call replaced by a literal `Withheld` |
| one rule serves every site | a second `fn verify_...` in the module |
| every label reachable and distinct | runtime matrix; 13 labels and the `java` + `i2p+` collapse asserted |
| nothing advertised, version unchanged | an `advertised = true` surface; `0.9.63`; a matrix row saying `passed` |
| pre-flight counts and labels only, exit 12, path-free | the path-free checker fed a deliberately leaky line |

The runtime half of rule 3 drives the public seam twice: with no record the
record carries no `f` and keeps `198.51.100.7`; with a valid two-family R3
record it carries `f`.

## Negative controls (ten)

1. A record whose cited closure record is absent → `closure-record-missing`.
2. A citation that tries `../550-status.md` → `record-malformed`.
3. A record citing an all-zero revision → `reference-revision-mismatch`.
4. A single-family record → `single-family`.
5. `java` + `i2p+` → `single-family` (ADR 0026, from the record).
6. A record for another router identity → `foreign-identity`.
7. A schema-2 record → `schema-unsupported`.
8. A malformed counts hash → `counts-hash-malformed`.
9. A configuration value claiming a tier → refused by `Config::parse`.
10. A permit constructed outside the rule → caught by the source scan.

## Evidence — commands run from `/home/sugarwookie/projects/i2pr`

| Command | Observed |
| --- | --- |
| `cargo fmt --all --check` | exit 0, no output |
| `cargo check --locked -p i2pr-daemon --all-targets` | `Finished dev profile …`, exit 0 (`in 17.75s` first run, `in 0.17s` cached re-run at session close) |
| `cargo test --locked -p i2pr-daemon --test advertisement_evidence_boundary -- --test-threads=1` | `test result: ok. 20 passed; 0 failed` |
| `cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1` | `test result: ok. 22 passed; 0 failed` |
| `cargo test --locked -p i2pr-daemon --lib -- floodfill --test-threads=1` | `test result: ok. 42 passed; 0 failed` |
| `cargo test --locked -p i2pr-daemon --test floodfill_normal_optin -- --test-threads=1` | `test result: ok. 1 passed` |
| `cargo test --locked -p i2pr-daemon --test cli -- --test-threads=1` | `test result: ok. 7 passed` |
| `cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings` | `Finished dev profile … in 28.04s`, exit 0, no lint emitted (see F1 for the mid-session state) |
| `cargo clippy -p i2pr-daemon --all-targets --all-features -- -D warnings -A clippy::nonminimal_bool` | `Finished dev profile … in 35.35s`, exit 0 — run only while F1 was open; no longer needed |

**Not run:** the full workspace floor, `cargo deny`, the doc build, the
workspace test suite, and every external/interop lane. This session owned one
crate; the workspace floor belongs to the composition pass, and the external
lanes cannot pass on this host for reasons unrelated to this plan.

**Superseded on the first clause by the composition pass:** the workspace floor
has since run green on this tree — `cargo test --locked --workspace --all-targets
-- --test-threads=1` reports **7111 passed, 0 failed, 273 targets**, and
`cargo fmt`, `cargo check`, `cargo clippy -D warnings`, the doc build with
`RUSTDOCFLAGS="-D warnings"`, and `cargo deny check advisories bans sources` all
pass. The external/interop lanes remain unrun, as stated.

### Measured on the lab (2026-12-06, tree `5226a192`)

| Fact | Value |
| --- | --- |
| `i2pr advertisement verify --config ~/i2pr-lan.toml`, node A (arm64) | exit **12** — `advertisement refused: no-record (rows=0, families=0, inbound_families=0, declared_tier=none)` |
| `capability letter withheld: no verified advertisement evidence reason="no-record"`, node A (requests the floodfill role) | **1** |
| the same line on nodes B and C (request no role) | **0** |
| `RefusedNoTarget` | **1** per node |

The control matters more than the count: the rule fires on a **claim**, not on
every router. A node that never asks for the role logs nothing, so the gate did
not acquire a broader meaning on its way into the daemon.

## Invariants (plan §4), one line each

1. **One rule, two callers.** `verify_advertisement_evidence` is defined once,
   called from `lib.rs` (pre-flight) and `floodfill.rs` (seam), and a guard
   counts exactly two call sites across every daemon source file.
2. **Configuration cannot issue a permit.** No key exists; a hostile config is
   refused; the rule never reads configuration or the environment.
3. **The permit is typed and unforgeable.** One private field, one construction
   site, no `Default`/`Deserialize`/constructor.
4. **Refusals are named.** Thirteen labels, each reachable and distinct in the
   guard.
5. **The advertised set stays empty.** `advertised = true` count is **0**;
   `router.version` stays `0.9.62` (`crates/i2pr-netdb/src/local.rs`); both NTCP2
   matrix rows stay `not claimed`.
6. **Existing gates are consulted, not replaced.** The ADR 0027 role permit is
   still required before the build; `ssu2.advertise` keeps its publication
   meaning and its loopback refusal (reconciled above, not gated).
7. **The refusal is not fatal.** A withheld claim installs the withdrawal form
   and the activation completes; the role reaches Active with no capability
   letter.
8. **Nothing is stored as a bool.** The path is a location, not a verdict; the
   rule re-reads the record on every activation, and the only retained state is
   a log-dedup label.

## Failure, cancellation, restart, contention, security

- **Failure:** typed, counted once, logged once per transition, never retried in
  a loop. A refusal never aborts start-up.
- **Cancellation:** no new task, timer or channel; the rule is synchronous over
  one bounded file.
- **Restart:** nothing survives a restart except the file. Removing the record
  demotes the claim on the next activation with no migration.
- **Contention:** one read into an owned value per evaluation; no lock is held
  across I/O.
- **Security:** the record and the cited file are untrusted input — size-bounded,
  symlink-refusing, exact-consumption, typed errors. Logs and pre-flight output
  carry labels and counts only: no path, no key, no router hash, no peer datum.
  No `unsafe`, no new dependency, no new configuration key, no environment
  variable, no `--force`.

## Limitations and findings

**F1 — resolved during the session: clippy was temporarily red on another
writer's file.** Mid-session,
`cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings`
failed at `crates/i2pr-daemon/src/router_i2np.rs:1641` with
`clippy::nonminimal_bool` in a boolean expression around a non-loopback bind.
That file carries another writer's uncommitted Plan 557–559 changes and was
outside this session's ownership, so it was not edited; this plan's own code was
clean under `-A clippy::nonminimal_bool`. The owning writer has since simplified
the expression, and the same `-D warnings` command now exits 0 with no lint
(`in 28.04s`) against the current tree. No allow was added anywhere in this
plan's code, and no script or lint configuration was touched to get there.

**F2 — medium: the controlled qualification lane still asserts `fR` under its
own permit.** Recorded as a named exemption above. Follow-up: either route it
through this rule when the lane is next touched, or record it as out of scope by
a plan-of-record.

**F3 — medium: how an operator obtains `router_identity` is undocumented.**
`router_identity_hex` is public so tooling can render it, but the pre-flight
deliberately does not print it (counts and labels only), and `docs/operations/`
is not owned here. An operator needs a documented one-liner before the record
can be authored against a live router.

**F4 — low: the family set is closed to the two pinned families.** Schema 1
cannot express Emissary or go-i2p because this tree freezes no pin for them;
they are refused as `family-unsupported` rather than admitted unpinned. A
future schema can add them with their pins.

**F5 — low: the record is not signed.** It is local evidence, not a certificate;
its integrity rests on the file system plus the identity binding. A signed
record would be a new plan, not a quiet extension of this one.

## Documentation edits recommended but not made (`specs/` and `docs/` are not owned here)

1. `specs/CONFORMANCE.md` — an "Advertisement ladder" subsection: the four
   predicates, the thirteen labels, and the statement that a refusal means the
   claim is withheld, not that the router is broken.
2. `specs/QUALIFICATION-GATES.md` — next to the `ssu2.advertise` loopback rule,
   state that publication authority is not advertisement authority.
3. `specs/support.toml` — **no change**: the posture is unchanged (0 advertised).
   If a surface is added for this rule, mark it `advertised = false`.
4. `docs/operations/advertisement-evidence.md` (new) — where the record lives,
   the schema, the label-to-remedy table, and how to obtain `router_identity`.
5. `docs/architecture/i2pr-daemon.md` — the rule, the seam, and the degrade
   behaviour.
6. `docs/adr/0043-public-participation-envelope.md` — a D5 implementation note
   only; the ADR text should not be rewritten.
7. `plans/registry.md` — move Plan 560 from `registered` to closed with the token
   `passed-evidence-gated-advertisement-with-no-advertisement-issued`. **Not edited**
   (another writer owns the registry). Unblock audit: no plan in
   `plans/implementation/` lists 560 as a dependency, so nothing moves to ready.
8. `plans/subsystems/network-participation-roadmap.md` §7 — the milestone row,
   not edited for the same reason.

## Disposition

`passed-evidence-gated-advertisement-with-no-advertisement-issued`. The gate, the
refusal vocabulary, the pre-flight and the seam exist and are tested; the
advertisement does not issue, and on the authorized private LAN it never can,
because R3's predicate needs a stock peer that selected this router across two
independent families. A closure record that called that a failure would be
wrong; one that called the gate "working" without showing the refusals would be
worse.
