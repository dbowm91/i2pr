# Plan 558 closure — an NTCP2 address is publishable

**Status: retained — `retained-publication-machinery-no-composed-transport`.** There is now a route by which an NTCP2 address can reach a
published RouterInfo, and it is behind four independent refusals. The route is
delivered and proven; the live composition does not use it, because this
workspace composes no NTCP2 transport at all. That consequence is stated below
as the recorded outcome, not as a defect.

- Plan: `plans/implementation/ntcp2-transport/558-an-ntcp2-address-must-be-publishable.md`
- Commits: none. The work is uncommitted in the working tree at `HEAD f323ddce`.

## What the plan closed

Plan 553's SSU2-only production posture was true and self-fulfilling at the same
time: the router could not claim NTCP2 because no route existed by which an NTCP2
address could ever be claimed. This plan builds the route.

Three code changes carry it:

1. **A fourth builder.** `LocalRouterInfoBuilder::build_with_published_dual_transport_addresses`
   in `crates/i2pr-netdb/src/local.rs` signs one qualified SSU2 address plus one
   NTCP2 address, and its NTCP2 rule is `is_published_ntcp2_address` — structural
   only: style `NTCP2`, `v = 2`, exactly the five options `host`, `port`, `v`, `s`,
   `i`, a host literal that carries no scheme, path, port or whitespace, a
   non-zero port and non-empty keys. A refused address raises the new, separate
   `LocalRouterInfoError::InvalidPublishedTransportAddresses`; the controlled form's
   rule is not widened.
2. **A publication authority.** `[transport.ntcp2] publish_bound_address`, default
   `false`, refused unless the transport is enabled, the profile is
   `controlled_loopback` and Plan 557's `public_bind` is present. Three refusals,
   each naming the key the configuration is missing.
3. **An owner that can carry it.** `SelfPublicationOwner::new_with_ntcp2` and
   `decide_ntcp2` / `apply_ntcp2` / `refresh_ntcp2`, with `Ntcp2Publication`
   carrying the address, the bound endpoint and the scope. The authority gates
   the **attached** address; the caller's address additionally identifies the
   record the owner published before, so a revocation can withdraw it.

## The four gates, one by one

The plan named four refusals standing between an NTCP2 address and a published
record. Two were opened, two were left alone, and the reason each one got the
disposition it got is the substance of this closure.

| # | Gate | Disposition | Why |
| --- | --- | --- | --- |
| 1 | `build_with_ssu2_address` refuses every non-SSU2 style | **opened for one form only**, by a fourth builder with its own rule | The plan requires a new artifact with its own contract; weakening the SSU2-only builder is what §5.3 explicitly refuses. That builder still refuses everything it refused before |
| 2 | the single-transport generator refuses a non-loopback host | **left alone** | The published record is not built by that generator. It produces local handshake material, and Plan 558 does not make local handshake material travel |
| 3 | the scoped generator's local-only contract | **left alone** | Same reason, one step further: the published record comes from the self-publication owner instead, so the local-only contract was never opened — it was bypassed by building a different artifact |
| 4 | the plain install form requires `ntcp2_addresses.is_empty()` | **opened only through the scoped form** | `install_scoped_dual_router_info` already accepted exactly one NTCP2 address when the scope admitted it. Plan 557's `Ntcp2DialScope::Public` is what made that reachable. The plain form still refuses, and the guard pins it |

The lesson worth recording: gates 2 and 3 did not have to be opened because the
plan's own objective could be met without touching them. A publication path that
reused the local generators would have had to relax their contracts; this one
does not reuse them.

## One authority per question

| Question | Authority |
| --- | --- |
| may the operator publish? | `[transport.ntcp2] publish_bound_address`, refused without `public_bind` |
| is this a structurally qualified NTCP2 address? | `is_published_ntcp2_address` |
| does the address name the endpoint the socket actually bound, inside the authorized scope? | `Ssu2RuntimeService::install_scoped_dual_router_info` |
| is the installed dual record this owner's to replace? | `is_own_dual_record` — content, not intent |

The daemon synthesises no address and decides no publishability; the runtime
produces the SSU2 material and re-checks the NTCP2 endpoint. Plan 546 §7.3
applied in the other direction.

## Requirement-to-evidence matrix

| §4 invariant | Where it is enforced |
| --- | --- |
| 1. default byte-identical | lane `the_default_record_names_no_ntcp2_address_and_is_byte_identical` compares the two encodings byte for byte, and `the_authority_without_a_bound_surface_withholds_and_counts` proves the authority alone changes nothing |
| 2. publication is its own permission | config's three refusals; lane `the_default_record_names_no_ntcp2_address_and_is_byte_identical` hands the owner an address it was never authorized to use and gets the SSU2-only record; posture guard `the_probe_fires_when_the_owner_drops_the_authority_gate` |
| 3. one authority | the table above |
| 4. the three existing artifacts keep their contracts | gates 2 and 3 left alone; posture guard rules 2 and 3 |
| 5. key lifecycle is not this plan's | `published_ntcp2_address` consumes `Ntcp2TransportIdentityMaterial` as it is produced and refuses a material whose router hash is not the publishing identity; it derives, rotates and stores nothing |
| 6. Plan 553's guard re-derived rule by rule | four written dispositions below |
| 7. nothing advertised | lane `the_authority_advertises_nothing` — `router.version` still `0.9.62`, no forbidden capability letter on the record or on either address |

## Plan 553's guard, re-derived rule by rule

| Rule | Disposition |
| --- | --- |
| 1. the default opens no NTCP2 surface | **kept unchanged** — this plan registers no owner and composes no transport |
| 2. an NTCP2 address is confined to a qualification profile | **kept, and already widened explicitly** — Plan 557 widened it for the public scope, so the rule admits "a profile or an explicit authority" as a property it asserts rather than a hole in it |
| 3. no NTCP2 token reaches a publication owner | **replaced, and stronger in both directions** — no NTCP2 address reaches the published record without the operator's authority, and none reaches it at all when the authority is absent. The inverted probe `the_probe_fires_when_the_owner_drops_the_authority_gate` removes the gate and confirms the rule reports it |
| 4. the matrix matches the posture | **kept** — the matrix rows stay `not claimed`, because a publication path is not interoperability evidence |

The superseded probe `the_probe_fires_when_the_publication_owner_names_an_ntcp2_address`
was **retargeted, not deleted**: it injected the token into the
self-publication owner to assert the blanket ban this plan replaces. It now
injects it into the router publication owner, which must still name no NTCP2
address of its own.

## Plan 520's guard, re-derived rule by rule

`crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs` is the
predecessor guard for the router's **own** published address (Plan 520), and
this plan's owner change is precisely what it asserts about. Four of its twelve
rules were written against an owner with one half per question; this plan gave
each half a form that also carries the NTCP2 authority, and the plain entry
points now **forward** to those forms, so the calls the rules name moved one
link further in. Four rules were therefore re-derived. **None was deleted,
dropped to a doc comment, or relaxed silently**, and each now carries a probe
that asserts it fires *for the reason it names*
(`reason.as_deref().is_some_and(...)`) rather than merely firing.

| Rule | Why its shape moved | Disposition |
| --- | --- | --- |
| 2. the daemon holds no copy of the publication rule | `refresh` is now a one-line delegation to `refresh_ntcp2`, so `service.self_publication_material(` sits one link in | **retargeted, and stronger**: the rule walks the owner's own forwarding through a new `live_path` helper that fails closed on a missing link. An owner that asks for one form alone is still reported, and the probe now asserts that message. |
| 7. the record is installed and published | `apply` delegates to `apply_ntcp2`, which selects between two install forms | **extended, and stronger**: the rule walks `refresh -> refresh_ntcp2 -> apply_ntcp2`, and additionally pins that the scoped form is the **only** form that installs a dual record, that the plain form is reachable from exactly one place, and that the scoped install is handed `publication.endpoint` and `publication.scope`. A new probe installs a dual record through the plain form and is reported. |
| 9. the expiry withdraws the address | `decide` delegates to `decide_ntcp2` | **strengthened**: the rule follows the forwarding **and** now requires the withdrawal to carry the operator's authority (`self.build_record(bundle, None, published,`). Without it the owner could never recognise the dual record it published itself, so a dual record could not be withdrawn at all. A new probe drops the argument and is reported. |
| 11. the owner adds no infrastructure | `Ntcp2Publication` carries the `std::net::SocketAddr` the scoped install form checks the record against | **narrowed in spelling, stronger in effect**: the ban no longer names `std::net`; it names socket constructs (`TcpListener`, `TcpStream`, `TcpSocket`, `UdpSocket`, `UnixListener`, `UnixStream`, `bind(`, `connect(`, `std::net::Shutdown`, `tokio::`, `spawn`) and **asserts** an address-value allow-set of `SocketAddr`/`IpAddr`/`Ipv4Addr`/`Ipv6Addr`, so any other `std::net` path is still refused. An address value is not a socket, and `AGENTS.md` already requires that distinction elsewhere. |

Two defects in that guard were found and fixed while re-deriving it, and both
made a rule weaker than its name claimed:

- The rule-9 probe's fixture had no address-less form, so the rule stopped at
  the withdrawal assertion and the "handle the transport's refusal" assertion
  it was named for had **never been exercised**. The fixture now carries both.
- The rule-7 ordering probe's owner lacked the scoped form, so the rule would
  have reported it one assertion earlier and the composition ordering would
  have had **no** probe. The fixture now carries both install forms, and the
  probe asserts the ordering message.

The rule-11 configuration half was restated, not relaxed. Plan 557 added two
named, typed bindings to `[transport.ssu2]`, so "no key arrives" was never the
invariant; it is that no binding is **free-form** (no map, no `flatten`) and the
publication switch stays one. The assertions are unchanged.

### Plan 525's guard needed the same two dispositions

`crates/i2pr-daemon/tests/ssu2_introducer_publication_boundary.rs` is Plan
525's guard over the same owner, and two of its fourteen rules moved for the
same two reasons. They were re-derived identically rather than differently,
because the shape change is the same one:

- rule 6 *the daemon matches on the typed form* now follows
  `refresh -> refresh_ntcp2` through the same `live_path` helper, and a new
  probe (`the_guard_reports_an_owner_that_asks_for_one_form_alone`) asserts
  the message;
- rule 13 *the owner adds no infrastructure* takes rule 11's narrowed ban and
  its asserted address-value allow-set, with the same three probes (a socket,
  a resolver trait, and the accepted address value).

Result: **32 passed, 0 failed** (14 rules, 18 inverted probes), from 26 passed
and 2 failed before the re-derivation. The rest of that guard was untouched:
rules 1-5, 7-12 and 14 assert shapes this plan did not change, and they
passed unmodified, which is itself evidence that the change was confined to
the two halves Plan 558 split.

Result: **30 passed, 0 failed** (12 rules, 18 inverted probes).

## The live composition, stated plainly

`crates/i2pr-daemon/src/lib.rs` constructs the owner with the authority
(`new_with_ntcp2(ssu2_config.advertise, config.transport.ntcp2.publish_bound_address)`)
and then refreshes with no NTCP2 publication, because **this workspace composes no
NTCP2 transport service** — `daemon_graph_contains_no_ntcp2_transport_service`
still passes, and Plan 558's §4.6 rule 1 says that must not change. With the
authority set, every cycle counts `withheld_no_bound_socket` and publishes the
SSU2-only record.

That is deliberate and it is the honest answer. An authority is not an address: a
record naming an endpoint with no socket behind it is a false claim that costs the
router its place in peers' NetDBs. The seam for a composition that does bind an
NTCP2 surface is `SelfPublicationOwner::refresh_ntcp2`, and the address it would
pass is built by `published_ntcp2_address` in `crates/i2pr-daemon/src/router_i2np.rs`.

**What this means for acceptance.** The plan asks that "an authorized build
publishes an NTCP2 address that verifies". That is proven at the **artifact** level:
the lane builds the dual record, decodes it, verifies its signature and checks both
addresses. It is **not** proven at the live-composition level, and cannot be until a
plan composes the NTCP2 transport. That work is Plan 435's, not this plan's, and the
§5.2 out-of-scope list names it.

## Focused verification

All with `--test-threads=1` and `--locked`:

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-daemon --test ntcp2_publication` | 7 passed |
| `cargo test -p i2pr-daemon --test ntcp2_posture_boundary` | 22 passed (4 rules, 13 inverted probes, matrix probes) |
| `cargo test -p i2pr-daemon --test transport_address_scope_boundary` | 14 passed |
| `cargo test -p i2pr-daemon --test router_info_publication_address_boundary` | 30 passed (12 rules, 18 inverted probes) — Plan 520's guard, re-derived above |
| `cargo test -p i2pr-daemon --test ssu2_introducer_publication_boundary` | 32 passed (14 rules, 18 inverted probes) — Plan 525's guard, re-derived above; it was 26 passed / 2 failed before the re-derivation |
| `cargo test --locked --workspace --all-targets -- --test-threads=1` | **`EXIT=0`**, `7111 passed, 0 failed` over 273 test targets — the whole workspace, run once on the final tree |
| `cargo fmt --all --check`, `cargo check --locked --workspace --all-targets`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps`, `cargo deny check advisories bans sources` | all exit 0 on the final tree |
| `cargo check -p i2pr-daemon --all-targets` | clean |
| `cargo check -p i2pr-netdb --all-targets` | clean |

## WP8 — not run, with three precise reasons

WP8's private-LAN measurement (publish an RFC1918 NTCP2 address and confirm a
peer's `DeliveryStatus`) was **not run**. The lab is not the obstacle: three nodes
are authorized and inventoried in
[`docs/operations/private-lan-lab.md`](../../../docs/operations/private-lan-lab.md),
and they ran a three-node mesh with `peer_test = true` in Plan 550's window. Three
independent reasons keep this measurement from existing, and none of them is a
missing host:

1. **No NTCP2 transport service is composed.** The authority this plan adds is
   inert in the live composition (`daemon_graph_contains_no_ntcp2_transport_service`
   still passes), so there is no bound NTCP2 surface for a record to name. That is
   Plan 435's work, and the §5.2 out-of-scope list names it.
2. **The authority is expressible only under `controlled_loopback`.**
   `[transport.ntcp2] publish_bound_address` requires `public_bind`, and `public_bind`
   is refused outside `controlled_loopback`. Every lab node runs
   `private_lan_qualification`, so the lab cannot express the key at all. Measuring
   WP8 needs a `controlled_loopback` node with `public_bind` set — a different
   configuration and its own run, not a re-run of the mesh. **Measured on
   2026-12-06 rather than inferred:** on node A (arm64,
   `private_lan_qualification`) a config with `[transport.ntcp2] public_bind =
   true` exits **12** with `invalid transport.ntcp2.public_bind: the operator
   address-scope keys require the controlled_loopback profile; the
   private_lan_qualification profile is not widened`, and one with
   `publish_bound_address = true` exits **12** with `publishing the bound
   address requires the controlled_loopback profile; the private_lan_qualification
   record is never published`. The refusal is the evidence, and it is stronger
   than the source reading it replaces.
3. **Even a completed run could not reach R2-LAN.** That tier needs a peer's real
   `DeliveryStatus`, and a private LAN has no floodfill target
   (`is_publicly_routable_host` refuses `is_private`), so publication ends
   `RefusedNoTarget`. Plan 559's §5 records the same limit from the peer-test side.

It reaches ADR 0043 **R2-LAN** at best and, for reason 3, does not currently reach
it; never R2-public.

## What this plan does not claim

The interoperability matrix rows stay `not claimed`. A publication path is not
evidence that a stock router will accept what it publishes: no stock peer has
selected this router, and the two NTCP2 rows need exactly that. `router.version`
is still `0.9.62`, no `caps` letter was added, and `specs/support.toml` still
carries no `advertised = true`.
