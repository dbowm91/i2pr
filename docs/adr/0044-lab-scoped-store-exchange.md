# ADR 0044 — A lab-scoped store exchange is an explicit, both-sided statement, and never a capability

**Status:** Accepted (2026-12-06). **Supersedes:** nothing. **Depends on:** ADR 0043
(public-participation envelope), ADR 0027 (floodfill role and advertisement).

## Context

ADR 0043 D3 defines **R2-LAN**: an RFC1918 address published and confirmed between
authorized hosts, whose evidence authority is *a peer's `DeliveryStatus` for a record
naming that address* (`docs/adr/0043-public-participation-envelope.md:94`). The
three-node lab reaches the corroboration rung but not R2-LAN, because publication
needs a **target** and the lab has none:

- `select_version_gated_floodfills` selects only peers whose RouterInfo advertises the
  floodfill capability (`crates/i2pr-netdb/src/lookup_policy.rs:420`),
- no lab node advertises it, because `f` is a capability letter and Plan 560 gates it on
  a stock-peer evidence record that a private LAN cannot produce,
- and `is_publicly_routable_host` (`crates/i2pr-daemon/src/floodfill.rs:977`) refuses
  `is_private`, so the floodfill role itself evaluates to `Disabled` on every lab node.

So every lab publication ends `outcome=RefusedNoTarget`, and the measured ladder stops at
three of five reachability classes, with `validated-path` unmet.

The obvious repair — accept a private address as floodfill-eligible — is prohibited and
would be wrong: it would put a capability letter on a private interface, and the letter is
exactly what Plan 560 exists to gate.

## Decision

**A lab-scoped store exchange is a statement about a closed set of authorized peers, made
by both ends, under the lab qualification profile. It confers no capability and is
invisible on the wire.**

1. **One key, one set.** `[floodfill] lab_peers = ["<64 lower hex>", ...]` names at most
   four router hashes. It is `deny_unknown_fields` like the rest of the configuration and
   is **refused unless the SSU2 qualification profile is `private_lan_qualification`**. The
   refusal is typed, names the key and the profile, and happens before any socket exists.
2. **The set is symmetric.** A listed peer is (a) a publication target this node may ask
   even though that peer advertises no `f`, and (b) an ingress peer whose RouterInfo store
   this node may accept and acknowledge even though this node's own role is `Disabled`.
   One list, because two lists could disagree, and a half-configured exchange is a silent
   one-way publication.
3. **The receiver half is narrower than the role.** A lab-scoped store is admitted only
   for `FloodfillIngress::DirectPeer` whose hash is in the set, and only for a
   `RouterInfo` store. It never admits a `DatabaseLookup`, never admits a `RouterTunnel`
   ingress, never admits a LeaseSet, and never contributes to the floodfill statistics
   that feed role eligibility. A lab-scoped admission is counted under its own reason.
4. **The sender half is a fallback, never a displacement.** The version-gated floodfill
   selection is attempted first and, when it yields any target, the lab set is not
   consulted. The lab set is used only when the network supplied no target at all. Every
   lab target still passes the same API-version gate as any other target.
5. **Nothing is advertised.** No `caps` letter is added, `router.version` does not move,
   no RouterInfo field changes, and an R2-LAN confirmation produced this way **cannot**
   reach the advertisement rule: ADR 0043 states that only R2-public can support R3, and
   the evidence record's rows must name a reference family, which a lab peer is not.

## Consequences

- R2-LAN becomes measurable on the authorized lab, which is what D3 recorded as its
  honest ceiling. R2-public and R3 remain unevidenceable there, unchanged.
- The lab profile gains one key that can widen who may store a record on this node. It is
  bounded (four hashes), scoped (one profile), typed (refused elsewhere), counted, and
  guarded by tests that assert each of those properties independently.
- A router configured with `lab_peers` is **not** a floodfill: it advertises nothing, and a
  third router that has not listed it will not select it.
- The alternative — lowering the floodfill eligibility rule — is rejected outright. It
  would make a private address look floodfill-capable to every peer, which is a capability
  claim, and it would silently disable Plan 560's gate.

## What would falsify this decision

A lab-scoped exchange that is observable by a peer outside the set; a lab confirmation
that can be written into an advertisement evidence record; a lab admission that answers a
lookup; or any `caps` change. Each is asserted against in
`crates/i2pr-daemon/tests/lab_store_exchange_boundary.rs`.
