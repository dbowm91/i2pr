# External qualification gates: the peer-eligibility layer

This document is the canonical statement of the **external qualification
gate**: what must be known, before any protocol attempt, about whether the
**stock peer** could admit and select `i2pr`, and how a lane must classify a
failure when it happens.

The operator-facing procedure lives in
[`docs/operations/ssu2-private-lan-qualification.md`](../docs/operations/ssu2-private-lan-qualification.md).
This document is the *model*; that one is the *procedure*. Where they differ,
this document governs the model.

The checker that enforces this model is
[`scripts/plan495-peer-eligibility.py`](../scripts/plan495-peer-eligibility.py).
Its `--self-test` is part of the repository's routine floor.

**This document claims no interoperability and no capability.** It says how a
lane must be shaped so that its result means something.

---

## 1. Why the peer is a second source of failure

A qualification lane runs against a **stock peer that has its own admission
and selection state**. That is an independent source of failure, and a gate
that cannot separate the two is not a gate — it is a coin flip that
occasionally lands on a false conclusion about `i2pr`.

This matters far more in an isolated topology than on the live network:

- On the live network a stock router has thousands of alternative peers. One
  bad interaction is noise; it retries elsewhere and forgets.
- In the lab the peer has **no alternatives**. Our router may be the only
  candidate, so one bad interaction *is* the whole topology. The peer's own
  state — its profile store, its selection filters, a ban, a cooldown — can
  dominate the outcome completely.
- Consequently **an isolated-topology failure is not evidence of a
  live-network failure**, and an isolated-topology success is not evidence of
  public reachability.

The asymmetry is not only practical, it is **source-visible**. The pinned
i2pd files a newly learned floodfill into its floodfill set only while it
holds fewer than 2000 floodfills, or when the peer's profile for that router
is already *real*
(`libi2pd/NetDb.cpp:333-344`, `libi2pd/NetDb.hpp:45`). In an isolated lab
i2pd holds zero floodfills, so **our router is filed immediately**; on the
live network the same router is filed only after it has actually been
talked to. A lab lane is therefore *more* permissive than the live network,
and a lab pass is not a live-network statement.

### 1.1 What the failure owner means

Every outcome names **which side owns the failure**, and ownership is a
separate axis from the outcome class:

| Axis | Values | Meaning |
| --- | --- | --- |
| Outcome class | the taxonomy in §5 | *where* the run ended |
| Cause | `i2pr-lab-profile`, `i2pr-implementation`, `peer-state`, `intentional-withholding`, `unattributed` | *whose artifact* was responsible |

Without the cause axis a lab-profile defect would be filed as a peer-side
condition — the exact misreading this gate exists to prevent. A missing
`netId` is refused by the *peer*, but the artifact at fault is *ours*.

The two `i2pr-…` causes are both ours, and the distinction matters:

- **`i2pr-lab-profile`** — the operator-facing lab RouterInfo profile the
  preflight evaluates is wrong. Fix the profile. The preflight can say this
  because it evaluates the profile *before* the attempt.
- **`i2pr-implementation`** — the daemon's own code path is at fault. This is
  the only cause that may accompany `i2pr-defect`.

A peer-side outcome class may still carry an `i2pr-…` cause: the peer
refused, and *our* artifact was why. It may never carry
`i2pr-implementation` — that would be a misfiled implementation defect.

---

## 2. How the predicates were derived

Every predicate in §3 is derived from the **pinned reference's own source**,
and each carries that source's file and line. The pins are frozen:

| Family | Reference | Pin |
| --- | --- | --- |
| `i2pd` | i2pd 2.61.0 | `635b013a612ff47278ef02acf8580a28e10e26c5` |
| `java-i2p` | Java I2P 2.13.0 | `9134f808337b401e8e53c73734c81fab04280c9d` |

The derivation is repeatable: clone the pinned source, read the cited
location, and check the predicate against it. The repository never patches,
vendors or re-tunes a reference to make a lane pass; a peer configuration
that a lane *requires* is itself a finding about the lane's design, and is
recorded as such.

The checker encodes the derived predicates. It does **not** re-derive them at
run time, and it never opens a socket: a gate that could reach the peer
could not be falsified by an offline fixture. What the checker guarantees is
that the encoded predicate set is applied faithfully, that every predicate
reports its state, and that an unknown predicate refuses a lane-ready
verdict.

---

## 3. The predicates

A predicate has one of three kinds:

- **admission** — the peer's ingest gate: will it accept and persist our
  RouterInfo at all? All admission predicates are required.
- **dial** — will the peer establish a transport session to us at all? All
  dial predicates are required.
- **explore** — will the peer's *own selection state* choose us as a target?
  These are grouped into named **routes**. A peer may reach us by more than
  one route; **at least one route must be available** for the profile to be
  lane-ready.

Each predicate's state is one of `satisfied`, `unsatisfied`,
`deliberately-unsatisfied` or `unknown`. An `unknown` predicate **refuses a
lane-ready verdict**: the checker never guesses, and it never converts a
peer's silence into a verdict about `i2pr`.

### 3.1 i2pd 2.61.0

**Admission — the ingest gates.**

| Predicate | Requirement | Source |
| --- | --- | --- |
| `i2pd-ri-signature` | The RouterInfo signature verifies. | `libi2pd/RouterInfo.cpp`, `RouterInfo::VerifySignature` |
| `i2pd-ri-netid-present` | A `netId` property is present. | `libi2pd/RouterInfo.cpp:479-486,502` (`isNetId`, `SetUnreachable`) |
| `i2pd-ri-netid-matches` | The `netId` equals the peer's network id. | `libi2pd/RouterInfo.cpp:482-487` |
| `i2pd-ri-version-present` | A `router.version` property is present and non-zero. | `libi2pd/RouterInfo.cpp:464-476,502` |
| `i2pd-ri-transport-present` | At least one transport the peer supports is published. | `libi2pd/RouterInfo.cpp:502` |
| `i2pd-ri-family-signature` | A published family signature verifies. | `libi2pd/RouterInfo.cpp:495-504` |

The `netId` gate fails **silently**: a missing `netId` marks the RouterInfo
unreachable *without logging*, and the peer's NetDB refuses to persist it
(`libi2pd/RouterInfo.cpp:502`). A silent failure here looks exactly like
"the peer ignored us", and it must never be reported as an `i2pr` defect.

**Dial — will the peer open a session to us?**

| Predicate | Requirement | Source |
| --- | --- | --- |
| `i2pd-not-unreachable` | The peer does not consider our RouterInfo unreachable. | `libi2pd/Transports.cpp:535` (`r->IsUnreachable()`) |
| `i2pd-dial-version-floor` | `router.version` clears the minimum-allowed floor (**0.9.58**), **or** we declare high bandwidth. | `libi2pd/Transports.cpp:536`, `libi2pd/NetDb.hpp:58` |
| `i2pd-reachable-from-peer` | We publish a non-introducer address on a transport the peer supports. SSU2 address caps are parsed strictly over the stock alphabet in any unique order (family-optional when the host defines family); malformed, duplicate, unknown or family-mismatched caps are unsatisfied, and a `C`-bearing address is reachability-only, not dialled. | `libi2pd/RouterInfo.h:275` (`IsReachableFrom`), `libi2pd/Transports.cpp:535` |

A static-key mismatch on the published address makes the peer ban the whole
address; the ban list is cleaned up on a 66 s + 0–20 s cycle
(`libi2pd/Transports.h:131-132`), and a ban is consulted before a peer is
created (`libi2pd/Transports.cpp:526`). The ban is a **peer-state** condition
and is covered by §6, not by a RouterInfo predicate.

**Explore — will the peer's selection state target us?**

Route `floodfill-exploration`:

| Predicate | Requirement | Source |
| --- | --- | --- |
| `i2pd-floodfill-declared` | Our caps declare the floodfill capability (`f`). | `libi2pd/RouterInfo.cpp:451-455` (`CAPS_FLAG_FLOODFILL`) |
| `i2pd-floodfill-eligible` | `router.version` is at or above **0.9.62**, a published (or reachable-then-published) IPv4 address is offered, and the signing key is not DSA. SSU2 caps are stock-parsed strictly with the host family authoritative when no family digit is present; `C`-bearing and malformed/duplicate/unknown/mismatched caps are skipped or unsatisfied. | `libi2pd/RouterInfo.cpp` `IsEligibleFloodfill`, `libi2pd/NetDb.hpp:55` (`NETDB_MIN_FLOODFILL_VERSION = 0.9.62`), `libi2pd/NetDb.cpp:333-344` |

Route `ssu2-peer-test`:

| Predicate | Requirement | Source |
| --- | --- | --- |
| `i2pd-peer-test-cap` | We publish the SSU2 testing address cap (`B`, including stock `B`/`BC`/`B4`/`B6` and i2pr `4B`/`6B`/`4BC`/`6BC` in any unique order; family optional when the host defines it) and `router.version` is at or above **0.9.62**. B-less (including `C`-only), malformed, duplicate, unknown-letter and family-mismatched caps are unsatisfied. | `libi2pd/RouterInfo.cpp:468-475` (i2pd strips `eSSUTesting` below the floor), `libi2pd/NetDb.hpp:57`, `libi2pd/NetDb.cpp:1179-1188` (`GetRandomSSU2PeerTestRouter`) |

> **The floodfill cap alone is not enough.** i2pd files us as a floodfill
> only when `router.version >= 0.9.62` **and** a published IPv4 address is
> offered. A RouterInfo that advertises `f` below that floor is *never*
> filed, so an exploratory request can never target it. The peer then falls
> back to the generic dial path, which needs only the dial predicates.
> Operators must read "advertise floodfill" as "advertise floodfill **and**
> clear the floodfill floor".

### 3.2 Java I2P 2.13.0

**Admission — the ingest gates.**

| Predicate | Requirement | Source |
| --- | --- | --- |
| `java-ri-signature` | The RouterInfo signature verifies. | `router/java/src/net/i2p/data/router/RouterInfo.java` |
| `java-ri-netid` | The `netId` property is present and equals the peer's network id. | `router/java/src/net/i2p/data/router/RouterInfo.java:85` (`PROP_NETWORK_ID`) |
| `java-ri-version-present` | A `router.version` property is present. | `router/java/src/net/i2p/data/router/RouterInfo.java` |
| `java-ri-transport-present` | At least one transport the peer supports is published. | `router/java/src/net/i2p/router/transport/` |
| `java-ban-surface` | Our `(caps, version)` pair does not land on one of the peer's ban triggers. | `router/java/src/net/i2p/router/transport/ntcp/InboundEstablishState.java:797-822` |

**The ban surface is checked offline precisely because it is expensive.** The
peer's NTCP2 inbound-establish path bans a RouterInfo whose caps are exactly
`LU` at version `0.9.56`, or that carry `L` at version `0.9.57`, or that
carry `G`, `X` and `f` at version `0.9.67`. The cooldown is 30 to 120
minutes, which is long enough to make **every later attempt in the same lane
fail**. The trigger is keyed on an *exact* version string, so a RouterInfo at
`0.9.62` is unaffected.

**Explore — will the peer's selection state target us?**

Route `java-selection`:

| Predicate | Requirement | Source |
| --- | --- | --- |
| `java-profile-creation` | The peer's profile-creation predicate accepts our caps: `R` present, and either `f` present, or (no `L` — unless the local router is neither floodfill-enabled nor at 128 KiB/s of share bandwidth) with no `E` and no `G`. | `router/java/src/net/i2p/router/peermanager/ProfileManagerImpl.java:431-441` (`shouldCreate`) |
| `java-not-excluded` | The peer's exclusion rules do not exclude us: no excluded cap letter (`K`, `E`, `G`), caps that say more than reachability, a non-DSA signing key, `ECIES_X25519`, and `router.version` at or above **0.9.62**. | `router/java/src/net/i2p/router/tunnel/pool/TunnelPeerSelector.java:347-403` (`shouldExclude`), `:45-50` (exclude caps), `router/java/src/net/i2p/router/Router.java:1128-1148` (capability letters) |

`shouldCreate` is the **only route to a profile**. Without a profile the
peer never selects the router, which is the exact state recorded as
`P230-D-ELIGIBLE-BUT-NO-PROFILE` — eligible by the capability predicate,
never profiled, never selected, poll exhausted.

> **`R` is required, and it is not free.** Java's `shouldCreate` requires
> the `R` capability, so a RouterInfo without `R` never gets a profile at
> all. In the authorized lab `R` is a *true* statement — the socket really is
> bound and really is reachable at the advertised endpoint — so it is set
> under the lab profile. On an ordinary public dual-transport record it is
> set only under ADR 0050's evidence gate: a fresh class-3 three-party SSU2
> peer test has confirmed the exact published external endpoint and the
> derived bandwidth class is present, so the caps is `RN` and never `R`
> alone. It is never forged, is never inferred from configuration, and is
> never set on a public bind without that confirmation.

---

## 4. The lab RouterInfo profile

One profile, stated once, so that both hosts and the evidence agree. Every
field is a decision, not a default. The checker holds this table too, and
`--profile-drift` fails when the two disagree.

| Field | Value | Reason | Family |
| --- | --- | --- | --- |
| `netId` | `2` | Peer ingest gate; a missing netId marks the RouterInfo unreachable without logging and the peer's NetDB refuses to persist it. | i2pd, java-i2p |
| `router.version` | `0.9.62` | Clears the peer's dial floor (0.9.58), its floodfill-eligibility floor (0.9.62) and its peer-test floor (0.9.62). | i2pd, java-i2p |
| `caps` | `fOR` | 'f' makes us a floodfill exploration target, 'R' is required by Java's profile-creation predicate, 'O' declares high bandwidth so the dial floor is met even below 0.9.58. | i2pd, java-i2p |
| `address caps` | `46` | Publishes the IPv4 (and IPv6) SSU2 address rather than an introducer-only entry. | i2pd, java-i2p |
| `signing key` | `ed25519` | Java excludes DSA peers from selection; i2pd excludes DSA from floodfill eligibility. | i2pd, java-i2p |
| `encryption` | `ECIES_X25519` | Java's peer-exclusion rule requires ECIES_X25519. | java-i2p |
| `published address` | `the bound RFC1918 endpoint` | An honest statement about the lab: the socket really is bound and really is reachable there. | i2pd, java-i2p |

**Reachability is never inferred from configuration.** `R` is set only when
the peer test has confirmed the path at the exact endpoint the record names:
the bound socket in the authorized lab, or the configured external endpoint
on the ordinary public dual-transport record under ADR 0050.

**The profile is scoped to the lab.** It never authorizes publication,
public reachability, a support-inventory claim, or a floodfill capability
claim outside the authorized subnet. The ordinary public dual-transport
record's evidence-gated `R` is ADR 0050's path, not this profile.

---

## 5. The claim ladder and the outcome taxonomy

### 5.1 The tier ladder

Record each tier independently. **A failure at a higher tier never retracts a
lower-tier pass.**

| Tier | What it proves | Predicate layer |
| --- | --- | --- |
| T0 | the peer admitted and persisted our signed RouterInfo | admission |
| T1 | the peer's own selection state admitted us as a dial target | explore |
| T2 | an authenticated transport session was established | dial |
| T3 | an I2NP message travelled in one direction | — |
| T4 | the peer answered a request we originated (correlated two-way reply) | — |
| T5 | the peer **initiated a fresh session to us** | — |
| T6 | our daemon's own product behaviour changed (a tunnel, a published record, a client session) | — |
| T7 | a tunnel was built | — |
| T8 | external SAM/Streaming acceptance | — |

Each tier records `pass`, `fail` or `not-attempted` **with a reason**. A run
that reaches T4 and then fails at T5 is a **T4 pass with a T5 failure**, and
the evidence must say exactly that.

### 5.2 The outcome taxonomy

Every lane run ends in exactly one of these. The taxonomy is what stops a
peer-side condition from being read as an `i2pr` verdict.

| Outcome | Meaning | Counts against the attempt budget? | Says anything about `i2pr`? |
| --- | --- | --- | --- |
| `pass` | the tier ladder completed to its target | — | yes |
| `i2pr-defect` | the failure is in code we own, attributable to a stage we can name | yes | yes — negatively |
| `peer-admission-refused` | the peer refused our RouterInfo (signature, version floor, `netId`, address) | yes | no |
| `peer-selection-refused` | the peer admitted us but its selection state declined to dial us | yes | **no** |
| `peer-state-poisoned` | ban, cooldown, or stale profile store suppressed legitimate traffic | **no** — a material change licenses a rerun | no |
| `environment-unavailable` | missing host, authorization, route, port, clock, or pinned binary | no | no |
| `timeout` | a bounded stage deadline elapsed with no attributable cause | yes | no |

`peer-selection-refused` is a **result about the peer's selection state**, not
about `i2pr`. It must never be reported as an `i2pr` failure, and it must
never be reported as a pass.

### 5.3 The evidence shape

A lane's evidence is one JSON document. The checker validates it.

```json
{
  "schema": "i2pr-plan495-lane-evidence-v1",
  "family": "i2pd",
  "target_tier": 4,
  "outcome": "pass",
  "cause": null,
  "tiers": [
    {"tier": 0, "state": "pass", "reason": "ri-persisted"},
    {"tier": 1, "state": "pass", "reason": "selected"},
    {"tier": 2, "state": "pass", "reason": "session-established"},
    {"tier": 3, "state": "pass", "reason": "one-way-i2np"},
    {"tier": 4, "state": "pass", "reason": "two-way-reply"}
  ],
  "attempts": [
    {"outcome": "peer-state-poisoned", "cause": "peer-state", "consumes_budget": false, "cooldown_seconds": 2100},
    {"outcome": "pass", "cause": null, "consumes_budget": true}
  ],
  "attempts_consumed": 1
}
```

The validator rejects evidence that:

- omits a tier below a tier that was reached;
- records two outcome classes for one run, or an outcome outside the
  taxonomy;
- reports `pass` without the tier that earned it;
- reports `i2pr-defect` without the cause `i2pr-implementation` and a named
  failing tier;
- reports a peer-side outcome with a cause outside
  `i2pr-lab-profile`, `peer-state`, `intentional-withholding` or
  `unattributed`;
- reports `peer-state-poisoned` without a cooldown, or lets it consume the
  attempt budget.

---

## 6. The peer-state hygiene protocol

The peer's local state is the most common cause of a misleading result, so
it is a **first-class precondition**, checked before and after every attempt.

**Before each attempt:**

- use a **fresh peer data directory**. Stale `netDb/r*/*.dat` files carry
  stale peer profiles, and the peer redials previously learned RouterInfos —
  a pending outbound dial to our bind port can then swallow our inbound
  handshake by endpoint routing;
- use a **fresh peer process**;
- never present a mismatched static key on the live port. A static-key
  mismatch on a published address makes the peer ban the whole address for
  **~30–39 minutes**, which breaks every later run until restart;
- ensure the advertised endpoint equals the actually bound socket.

The hygiene record is one JSON document, and the checker validates it:

```json
{
  "schema": "i2pr-plan495-peer-state-v1",
  "peer_data_dir_fresh": true,
  "peer_process_fresh": true,
  "no_stale_netdb_files": true,
  "stale_netdb_file_count": 0,
  "static_key_matches_bound_port": true,
  "advertised_endpoint_matches_bound_socket": true
}
```

Any false condition — or a non-zero stale-file count — is a
**`peer-state-poisoned`** outcome naming the conditions that failed.

**After a failure:**

- a `peer-state-poisoned` outcome names the peer's cooldown and **does not
  consume the attempt budget**. A cooldown expiring is a material change in
  the peer's state, so it licenses a controlled rerun — it is not an
  "unchanged-topology retry".
- a `peer-selection-refused` outcome records the peer's own exclusion reason,
  so the next attempt can fix it rather than re-run blind.

---

## 7. The deliberate-withholding control

Before trusting any result from a lane, run it once with the selection
predicate **deliberately withheld** — for example, a lab RouterInfo that
advertises no floodfill capability.

The lane must then report `peer-selection-refused` **with the peer's own
reason**, and must **not** report `i2pr-defect` and must **not** report a
pass.

This control is the gate's own self-test. It proves the lane can distinguish
"the peer would not choose us" from "our implementation is broken" — the
distinction the whole gate exists to preserve. If the withholding run reports
`i2pr-defect`, the lane's classification is wrong and no result from it may
be cited.

In the checker, the withholding is expressed in the lab profile itself:

```json
{"withheld": ["i2pd-floodfill-declared"]}
```

and the checker's `--withholding` mode asserts that the resulting verdict is
`peer-selection-refused` with the cause `intentional-withholding`, and
neither `i2pr-defect` nor a pass.

---

## 8. What the checker guarantees

`scripts/plan495-peer-eligibility.py` is **pure**: it opens no socket, starts
no process and touches no network. This is not a promise, it is a checked
property — `audit_purity()` walks the checker's own AST and rejects any
import of a networking or process module and any process-spawning call, and
`--self-test` carries the inverted probes that prove the audit fires.

The checker:

1. evaluates every predicate of the candidate profile's family and reports
   each one's state, its requirement and the source it was derived from;
2. refuses a lane-ready verdict when any predicate is `unknown`;
3. classifies a verdict in the gate's own vocabulary, so a lane never has to
   invent a wording for "the peer would not have picked us";
4. validates an evidence document against the tier ladder and the taxonomy;
5. validates a peer-state hygiene record;
6. runs the deliberate-withholding control;
7. compares the checked lab profile with the one documented in §4.

**No raw reference log, RouterInfo, address, key or identity reaches an
evidence file.** The checker's output is states, counts and digests.

---

## 9. What this model does not settle

- **A one-family result is progression evidence, not conformance evidence.**
  At least two independent implementation families are required for a
  router-to-router claim, and Java I2P and I2P+ count as one family.
- **A private-LAN pass does not establish public reachability.** It is
  controlled non-loopback evidence and nothing more.
- **The reference routers are never patched, vendored, or reconfigured to
  accommodate `i2pr`** beyond the recorded lab profile.
- **A predicate the source does not determine is `unknown`, not `satisfied`.**
  The gate would rather refuse a verdict than guess one.

## 10. The API-version component ceiling

This section records what the two pinned references do with a published
`router.version` that carries **more components than the specification's
API-version table has ever used**. The router's own comparator refuses such
a version, so the divergence is recorded here with the evidence behind it,
rather than left implicit.

### 10.1 What the specification's table says, and what the router holds

The specification's API-version table contains a four-component row
(`0.6.1.10`). `i2pr` holds the table's **minimum-peer obligation** rows as
data (`i2pr_proto::MINIMUM_PEER_OBLIGATIONS`, six rows, every one of them
three components); it does **not** hold the table's other rows. The
four-component row the comparator's bound depends on was therefore held only
as prose, and Plan 511 made it a **held record**
(`i2pr_proto::SPECIFICATION_WIDEST_VERSION_ROW`) with the comparator's
component ceiling **derived** from it
(`i2pr_proto::MAX_API_VERSION_COMPONENTS`).

### 10.2 i2pd 2.61.0 — no component count

Pin `635b013a612ff47278ef02acf8580a28e10e26c5` (tag `2.61.0`).

`libi2pd/RouterInfo.cpp` reads the `router.version` property by collapsing
every digit into an `int`:

```cpp
m_Version = 0;
for (auto ch: value)
{
    if (ch >= '0' && ch <= '9')
    {
        m_Version *= 10;
        m_Version += (ch - '0');
    }
}
```

The separators are simply not digits and are skipped, so there is **no
component count** in the parse. `libi2pd/version.h:18` defines

```cpp
#define MAKE_VERSION_NUMBER(a,b,c) ((a*100+b)*100+c)
```

so the floor `0.9.62` is the integer `962`
(`libi2pd/NetDb.hpp:54-58` names `NETDB_MIN_HIGHBANDWIDTH_VERSION`,
`NETDB_MIN_FLOODFILL_VERSION` and `NETDB_MIN_SHORT_TUNNEL_BUILD_VERSION`
from it). `"0.9.62.1.2"` therefore collapses to `96212`, which is **above**
`962`.

**i2pd admits a five-component version and treats it as above the floor.**

Note also what i2pd's model is *not*: it is **not** a component-wise
comparison. It cannot distinguish `0.9.6.2` from `0.9.62` — both collapse to
`962`. That is why the two references do not agree with each other on how a
longer version compares, and why `i2pr` follows the specification's table
rather than either oracle.

### 10.3 Java I2P — no component count either

`net.i2p.util.VersionComparator` walks both strings, extracts the components
separated by `.`, `-` or `_`, parses each with `parseLong` — a **`long`**,
not an `int` — and compares them left to right. The loop runs until **both**
strings are exhausted: the implementation has **no component count cap**.
When one side runs out of components and the other still has one, the
exhausted side is **less** — the rule `i2pr`'s comparator already implements,
and the rule the specification states.

**Java admits a five-component version and orders it above a
three-component version with the same prefix.**

**Provenance caveat, stated plainly.** The pinned Java reference is
**2.13.0** (`9134f808337b401e8e53c73734c81fab04280c9d`). The reading above
was taken from a **2.13.1** installation, because the pinned artifact was not
available on the host. It **corroborates** the behaviour this repository
already records in `scripts/plan495-peer-eligibility.py` — a dotted version
split into integer components, with no count cap — but it is **not** a
reading of the pinned 2.13.0 artifact, and it is labelled as such wherever
it is relied upon. The **primary** derivation is i2pd's, whose checkout is
at the exact pin.

### 10.4 The divergence, and why it is safe

`i2pr` is the **only** one of the three that refuses a version with more
than four components. The refusal is:

- **typed** — `PublishedVersion::Uncomparable` maps to
  `VersionEligibility::UncomparableVersion`, a distinct reason and not a
  generic failure;
- **counted** — `VersionRefusalCounts::record` keeps a separate
  `uncomparable_version` counter, and `counts_by_reason` publishes it under
  the stable label `uncomparable-version`;
- **fail-closed** — the peer is excluded, never admitted;
- **monotone** — a version with more components can only ever be **above** a
  shorter version with the same prefix, so the refusal can only **exclude** a
  peer both references would admit. It can never admit a peer below a floor.

### 10.5 The per-component width, recorded but not settled

The router's per-component bound is a `u16` (≤ 65535). Java parses components
as `long`s and would accept a larger one; i2pd's collapse is an `int`. A
version with a component above 65535 is therefore refused by `i2pr` and
admitted by Java. That is a **second, separate divergence**. It is **not**
settled here: widening the width would multiply the comparator's stored array
again, and a version with a component above 65535 is not a version. It is
recorded for a successor plan.


## 11. When one of the router's own tunnels stops answering

Plan 512 gives the router's **destination** inbound pool the failure detection
it did not have. Plan 487 recorded the gap: *a dead transit hop is invisible
to the router until the tunnel expires*, so a destination whose tunnels die
with a hop is not replenished until the lease expires. This section records
what the two pinned references do when a tunnel stops answering, because they
are the design's source.

### 11.1 What the router had, and what it lacked

The router already had a **pair-level** liveness scheduler (Plan 504). A probe
leaves through one tunnel and must come back through the other; the answer is
correlated on the **acknowledged** message id; and a pair that misses two
consecutive responses is reported unhealthy. That scheduler was installed and
driven, but its **population** was the exploratory role's alone — the
destination role's tunnels were never tracked.

The consequences of a failure were already live: failing a tunnel removes it
from the destination's pool, the daemon's tick notices that the installed
lease set no longer matches the pool's usable set and marks the destination
for republication, the replenishment deficit grows, and the existing submit
path builds the replacement. Only the **detection** and the **routing of the
failure** were missing.

### 11.2 i2pd 2.61.0 — the pair test

Pin `635b013a612ff47278ef02acf8580a28e10e26c5` (tag `2.61.0`).

`libi2pd/TunnelPool.cpp` runs `TestTunnels` on the pool's manage tick
(`libi2pd/TunnelPool.h:32`, `TUNNEL_POOL_MANAGE_INTERVAL = 10` seconds,
dispatched from `libi2pd/TunnelPool.cpp:462-475`).

**The pairing** (`libi2pd/TunnelPool.cpp:400-430`) shuffles the established
**outbound** list and the established **inbound** list and pairs them **one to
one**. There is **no shared-hop requirement**.

**The probe** (`libi2pd/TunnelPool.cpp:428-458`) is a garlic-wrapped
tunnel-test message, sent **out** through the **outbound** tunnel and
**addressed to the inbound tunnel's gateway**:

```cpp
outbound->SendTunnelDataMsgTo (it.second->GetNextIdentHash (),
    it.second->GetNextTunnelID (), msg);
```

The gateway forwards the message into the inbound tunnel and it comes back to
the local destination. **No remote cooperation is required** — the gateway
simply forwards, exactly as it forwards any tunnel's traffic.

**The miss** (`libi2pd/TunnelPool.cpp:342-345`) is a pending test that has not
answered when the next tick swaps the table. The **first** miss sets
`eTunnelStateTestFailed` (`libi2pd/TunnelPool.cpp:356`, `:369`;
`libi2pd/Tunnel.h:63`) and is **not** fatal. The **second** consecutive miss
sets `eTunnelStateFailed` (`libi2pd/Tunnel.h:64`) and the tunnel is **erased
from the pool** (`libi2pd/TunnelPool.cpp:357-366`, `:374-386`) — unless it is
the **last** one, in which case a replacement is created immediately
(`libi2pd/TunnelPool.cpp:360`, `:377`: *"don't fail last tunnel"*).

**The republication** is explicit: when the **inbound** tunnel fails,
`m_LocalDestination->SetLeaseSetUpdated(true)` is called
(`libi2pd/TunnelPool.cpp:389-393`, `:394`), which republishes the lease set.

**The reply** (`libi2pd/TunnelPool.cpp:493-537`, `ProcessTunnelTest`) matches
the answer and restores `eTunnelStateEstablished` from
`eTunnelStateTestFailed`.

**The local drop** (`libi2pd/TunnelPool.cpp:439-451`) blames the **outbound**
tunnel: a probe dropped locally never reached the gateway.

**What the reference does not do.** It does not attribute the failure to a
**hop**. The fault is a property of the **pair**; the router learns that the
path did not answer, not which router on it stopped.

### 11.3 Java I2P — the same shape

**Provenance caveat, stated plainly.** The pinned Java reference is **2.13.0**
(`9134f808337b401e8e53c73734c81fab04280c9d`). The reading below was taken
from a **2.13.1** installation, because the pinned artifact was not available
on the host, and the shipped jar carries **no `.java` sources** — so the
reading is **class and method from `javap`**, not `file:line`. It is labelled
as such wherever it is relied upon. The **primary** derivation is i2pd's,
whose checkout is at the exact pin.

`net.i2p.router.tunnel.pool.TestJob` is the analogue of `TestTunnels`;
`TunnelPool.tunnelFailed(TunnelInfo)` calls `fail(TunnelInfo)`; and for an
**inbound, non-exploratory** pool, `fail` calls `locked_buildNewLeaseSet()`
and then `requestLeaseSet(LeaseSet)` — the direct analogue of i2pd's
`SetLeaseSetUpdated(true)`.

### 11.4 What `i2pr` takes from them, and what it does not

`i2pr` takes the **pair-level** granularity, the **two consecutive misses**
before anything is failed, the **gateway addressing**, and the **"don't fail
last tunnel"** rule.

It does **not** take:

- **per-hop attribution.** The tree has no per-hop delivery-success signal,
  and the tunnel layer's IV and key state are end-to-end. Both references
  treat the fault as pair-level.
- **i2pd's both-sides failure.** i2pd fails the outbound and the inbound of
  the pair. `i2pr` fails the **inbound** only: the recorded gap is about the
  inbound pool and its advertised lease, the inbound's failure already
  produces both a replacement and a republication, and the outbound is the
  router's path to the remote service, whose failure is a **different** gap.
  The cost — a dead outbound produces repeated inbound rebuilds rather than
  one outbound rebuild — is recorded in the closure record.
- **any new wire mechanism.** The probe is the router's existing
  `DeliveryStatus` with the existing correlation id.

### 11.5 The safety property that is inherited, not relaxed

The router's scheduler refuses to tear down a pair that has **never**
answered: only an **authenticated** response proves a pair, and only a proven
pair may be failed. This is the reference's two-miss rule's own safety
margin, and it is the property that bounds the blast radius of the
gateway-addressed probe: a destination probe path that is systematically
broken proves nothing, and therefore **fails nothing**. The rule is
inherited by the destination population unchanged, and a static guard pins
that there is exactly one such gate in the scheduler's production code.

## 12. Finding a peer: the exploration and the RouterInfo lookup

Plan 513 gives the router a live DHT discovery spine. This section records
what the two pinned references do, because they are the design's source, and
it records where the tree's own authority differs from them.

### 12.1 What the router runs today, and what is missing

The live router runs **one** kind of NetDB lookup: `LeaseSet2`
(`crates/i2pr-daemon/src/netdb_seam.rs:362`). The **exploratory** lookup
(wire type `3`) and the **RouterInfo** lookup (wire type `2`) exist in the
source and have **no production caller**. The routing table is populated and
persisted in a live daemon, and **no live lookup consults it**
(`plans/closure/network-participation/497-status.md:342-348`, `:394-398`).

A router that cannot find a peer can only talk to the peers it was handed:
the seed file's floodfills plus unsolicited `DatabaseStore`s
(`plans/closure/network-participation/506-status.md:92-97`).

### 12.2 The dependency between the two kinds

An exploratory lookup's answer is a `DatabaseSearchReply`, and that message
carries peer **hashes**, not records:

```
pub struct DatabaseSearchReplyMessage {
    pub key: Hash,
    pub peer_hashes: Vec<Hash>,
    pub from: Hash,
}
```

(`crates/i2pr-proto/src/i2np/netdb.rs:223-230`.) A peer hash the router
cannot resolve is a **name**, not a peer: the routing table's driver says so
itself with `RoutingLookupOutcome::NeedsPeerResolution` —
*"a peer without an address cannot be asked"*
(`crates/i2pr-daemon/src/netdb_participation.rs:1689-1691`).

So the **RouterInfo-kind resolution is the enabling half**, and it is also
the half the support inventory names as deferred:
`netdb.live-routerinfo-lookup`, structure *"live-standards-conformant-routerinfo-lookup-over-exploratory-tunnels"*
(`specs/support.toml:1372-1379`).

### 12.3 The tree's own authority: Plan 102's amendment

`plans/implementation/netdb/102-amendment-exploratory-tunnel-dependency.md`
is a **closed authority amendment**:

> Current I2P RouterInfo `DatabaseLookup` operation uses an outbound
> exploratory tunnel and requests the response through an inbound
> exploratory tunnel.

> A direct `DatabaseLookup` over NTCP2 is not accepted as a substitute for
> the standard exploratory-tunnel path.

This is binding on `i2pr`, and it is why the RouterInfo-kind lookup is
composed on the exploratory pool's **outbound** role for the request and
its **inbound** role for the reply. The reply-path seam exists:
`ExploratoryPoolReplyPathProvider::provide_reply_path`
(`crates/i2pr-tunnel/src/provider.rs:41`) asks the exploratory pool for its
oldest valid **inbound** tunnel and translates it into a `ReplyPath`.

### 12.4 i2pd 2.61.0 — the exploration

Pin `635b013a612ff47278ef02acf8580a28e10e26c5` (tag `2.61.0`).

`libi2pd/NetDbRequests.cpp:459-507` — `NetDbRequests::Explore`:

- The exploratory pool's **next outbound** and **next inbound** tunnels are
  taken, and `throughTunnels` is true when both exist (`:462-465`).
- For each destination a **random 32-byte hash** is generated (`:472`) and
  the request is created as an **exploratory** request (`:473`).
- The floodfill is the **closest** one to that random hash
  (`netdb.GetClosestFloodfill(randomHash, excluded)`, `:479`).
- If the floodfill is **directly connected**, `throughTunnels` is set to
  false (`:482-483`) and the request is sent **directly**
  (`i2p::transport::transports.SendMessage(floodfill->GetIdentHash(), ...)`,
  `:499-500`). Otherwise the request is sent **through the outbound
  exploratory tunnel** (`:484-497`, delivered by
  `outbound->SendTunnelDataMsgs(msgs)` at `:505-506`), and the floodfill is
  told about the router with a `DatabaseStore` in the same tunnel (`:486-491`).
- The exploration is **scheduled**, not run on demand
  (`ScheduleExploratory`, `:509`; `HandleExploratoryTimer`, `:516`): the
  interval grows with the number of known routers (`:521-522`), and the number of
  destinations per round is bounded to between 1 and 9 (`:528-531`).

`libi2pd/NetDbRequests.cpp:255-311` — `SendNextRequest` is the **non**
exploratory path, and it applies the same rule: direct when the floodfill is
reachable or connected (`:267-269`: *"floodfill can't be reached directly"*
sets `direct = false`), sends directly (`:287`), or through the exploratory
pool's **outbound** tunnel with the reply path on its **inbound** tunnel
(`:291-303`); with no tunnels it refuses the request (`:305-310`).

**The reference's rule is uniform: direct when the floodfill is reachable,
through the exploratory tunnel otherwise.**

### 12.5 The divergence the tree records

`i2pr` sends the **exploratory** lookup **directly**. The reference's
tunnel fallback exists for **reachability** — a floodfill the router cannot
reach directly — and `i2pr`'s floodfills are reached over its established
transport seam. The exploratory lookup is therefore always direct here, and
the reference's fallback is **not** implemented.

This is recorded as a divergence with its reason. It is **not** the same
question as §12.3: Plan 102's amendment binds the **RouterInfo** kind, and
that kind is composed on the exploratory tunnels, exactly as the amendment
requires. The exploratory kind has no such authority in this repository.

### 12.6 Provenance caveat, stated plainly

The pinned Java reference is **2.13.0**
(`9134f808337b401e8e53c73734c81fab04280c9d`). The Java **router** classes
are **not installed** on this host — the local installation's jars carry no
`router/netdb` package at all — so there is **no** Java reading of the
exploration or of the RouterInfo request path to record. The **primary**
derivation is i2pd's, whose checkout is at the exact pin, and the tree's own
authority for the RouterInfo kind is Plan 102's closed amendment.

## 13. Which floodfill an exploratory request asks

### 13.1 The question

An exploratory lookup asks a floodfill for the peers closest to a **random**
search key. The random key changes every time, so the answer the router wants
changes every time too — and the *choice of floodfill* is part of the
question, not a detail of it.

Before Plan 514, `i2pr` answered that question with the flat store's
**first** floodfill advertiser. The store is a `BTreeMap` keyed by the peer's
hash, so that is the **lowest-hash** floodfill, and the answer did not depend
on the search key at all: every exploration asked the same peer.

### 13.2 i2pd 2.61.0 — the closest floodfill

At the exact pin (`635b013a612ff47278ef02acf8580a28e10e26c5`):

- `libi2pd/NetDbRequests.cpp:472` — the exploration draws a **fresh random
  hash** per destination: `RAND_bytes (randomHash, 32);`
- `libi2pd/NetDbRequests.cpp:479` — and asks the **closest** floodfill for
  that hash: `auto floodfill = netdb.GetClosestFloodfill (randomHash,
  dest->GetExcludedPeers ());`
- `libi2pd/NetDb.cpp:1308` — `GetClosestFloodfills` is the underlying
  question, over the floodfill bucket set.
- `libi2pd/NetDb.cpp:1312` — the target's **routing key** is what the search
  runs on: `IdentHash destKey = CreateRoutingKey (destination);`
- `libi2pd/NetDb.cpp:1316` — and the bucket set's closest-first search runs
  on it: `v = m_Floodfills.FindClosest (destKey, num, ...)`.

So the reference's rule is: **derive the random search key's routing key, and
ask the floodfill whose own position is closest to it.** A different random key
gives a different closest floodfill, and the reference excludes the peers it
has already asked — within that one request (`dest->GetExcludedPeers()`).

### 13.3 The reference ends the request rather than asking a substitute

`libi2pd/NetDbRequests.cpp:502-503` — when the bucket set names no
floodfill, the reference **completes the request with nothing**:

```cpp
else
    RequestComplete (randomHash, nullptr);
```

It does **not** fall back to an arbitrary peer it happens to know. `i2pr`
behaves the same way: a table that names no floodfill ends the request, the
refusal is counted under its own reason, and the request is never redirected.

### 13.4 The divergence the tree records, and the one it does not

**Not a divergence — the selection.** `i2pr` now derives the search key's
routing key with the same public `daily_routing_key` the reference's
`CreateRoutingKey` corresponds to, and asks the floodfill whose own daily
routing key is the smallest XOR distance from it. The tree's routing table
already ranked its peers that way; the request simply consults it now.

**Not a divergence — one peer per exploratory request.** The reference's
excluded set is **per request** (`libi2pd/NetDbRequests.h:50`, `:76`): it
holds the router itself when it is a floodfill
(`libi2pd/NetDbRequests.cpp:29`), the routers that answered (`:48`) and the
floodfill that was asked (`:59`), and it is cleared on reset (`:73`). The
advance to the **next closest** floodfill is gated on a destination that is
**not** exploratory (`libi2pd/NetDbRequests.cpp:261`:
`if (!dest->IsExploratory () && count < MAX_NUM_REQUEST_ATTEMPTS)`). So the
reference's **exploratory** request asks exactly **one** floodfill — the
closest for its random key — and does not advance. `i2pr`, after Plan 514,
does exactly that too.

**A divergence — the rate.** The reference asks `1..9` exploratory requests
per `27..55` seconds (`libi2pd/NetDbRequests.cpp:521-531`:
`numRouters = 800/numRouters`, clamped to `9`, with
`EXPLORATORY_REQUEST_INTERVAL = 55` at `libi2pd/NetDbRequests.h:32`).
`i2pr` asks **one** per participation tick, and the tick is
`netdb.participation_maintenance_period_ms` — `60` seconds by default. The
structure is the same; the rate is not. This is recorded as a finding for a
successor, not as a claim of conformance.

### 13.5 Provenance caveat, stated plainly

The same caveat as §12.6, and for the same reason: the pinned Java reference
is **2.13.0** (`9134f808337b401e8e53c73734c81fab04280c9d`), the Java
**router** classes are **not installed** on this host, and the local jars carry
no `router/netdb` package at all. There is therefore **no** Java reading of
how Java chooses the floodfill for an exploratory request, and none is
claimed. The **primary** derivation is i2pd's, at the exact pin.

The pinned Java reference is **2.13.0**
(`9134f808337b401e8e53c73734c81fab04280c9d`). The Java **router** classes
are **not installed** on this host — the local installation's jars carry no
`router/netdb` package at all — so there is **no** Java reading of the
exploration or of the RouterInfo request path to record. The **primary**
derivation is i2pd's, whose checkout is at the exact pin, and the tree's own
authority for the RouterInfo kind is Plan 102's closed amendment.

## 14. How often the router republishes its own RouterInfo

### 14.1 The question

A `RouterInfo` is a record with a lifetime. The network keeps it for a
while and then it stops being served, and a router whose record has aged
out cannot be found by a peer that wants to reach it — however long the
router itself has been running.

So the question is not *whether* the router publishes its record, but *how
often* it publishes it again.

### 14.2 i2pd 2.61.0 — the publication timer

At the exact pin (`635b013a612ff47278ef02acf8580a28e10e26c5`):

- `libi2pd/RouterContext.cpp:1456` — `SchedulePublish()`; the timer expires
  after `ROUTER_INFO_PUBLISH_INTERVAL + rng % ROUTER_INFO_PUBLISH_INTERVAL_VARIANCE`
  seconds (`:1461-1462`).
- `libi2pd/RouterContext.h:34` — `ROUTER_INFO_PUBLISH_INTERVAL = 39 * 60`
  seconds; `:36` — `ROUTER_INFO_PUBLISH_INTERVAL_VARIANCE = 105` seconds.
- `libi2pd/RouterContext.cpp:1470` — `HandlePublishTimer()`; it clears the
  per-cycle exclusion set (`:1477`), updates the record's timestamp, and
  publishes.
- `libi2pd/RouterContext.cpp:1492` — `Publish()`; it asks the **closest**
  floodfill that has not already been asked this cycle
  (`:1502`, derived by `libi2pd/NetDb.cpp:1296`), sends a `DatabaseStore`
  with a fresh reply token — directly when the peer is connected or
  reachable, otherwise through an exploratory tunnel — and adds the peer to
  the exclusion set.
- `libi2pd/RouterContext.cpp:1547` — `SchedulePublishResend()`;
  `libi2pd/RouterContext.h:37` — `ROUTER_INFO_CONFIRMATION_TIMEOUT = 1600`
  milliseconds; `:38` —
  `ROUTER_INFO_MAX_PUBLISH_EXCLUDED_FLOODFILLS = 15`.

### 14.3 What this tree does

`i2pr` published its own record **once**, from the service-tunnel
provisioning path, and never again. Plan 515 changes that:

- a **runtime-neutral schedule** owns the period, the due test and the
  counted outcomes. It takes `now_ms` from its caller and never reads a
  clock, which is what makes the cadence provable without a wall clock, a
  socket, or a sleep;
- a **router-level refresh** republishes the record on that period. It is
  the router's own, so it does not depend on a service tunnel being
  provisioned;
- the refresh and the one-shot publication select through the **same
  version-gated function** — the coordinator over its own store, where it
  leaves a DSM receipt, and the refresh over the router-wide bootstrap's
  store — so Plan 503's API-version floor holds for every publication. They
  share **one** store construction and **one** delivery path;
- the fan-out is bounded at the closest three floodfills, and every outcome
  is counted by reason.

### 14.4 The divergence this tree records

The reference's resend burst is **not** adopted. The reference asks **one**
floodfill and then, every `1600` milliseconds, the next closest ones — up to
fifteen. This tree asks the closest three in **one** pass, once per period.
One pass is not weaker in reach — it asks three peers immediately where the
reference asks one and then waits — but it does not re-ask on failure, and
it asks three where the reference may reach fifteen. The reference's
`105` seconds of variance is also not adopted: a deterministic period is
testable, and the variance exists to de-synchronise a floodfill with the
network, which a router that is not a floodfill has no need for.

### 14.5 Provenance caveat, stated plainly

The pinned i2pd checkout is at the exact pin and the derivation above is
from that checkout. The pinned Java reference is **2.13.0**
(`9134f808337b401e8e53c73734c81fab04280c9d`); the Java **router** classes are
**not installed** on this host — the local installation's jars carry no
`router/netdb` package at all — so there is **no** Java reading of the
publication timer to record. The **primary** derivation is i2pd's.

## 15. The publication's acknowledgement (Plan 516)

### 15.1 The correlation token must reach the wire

A `DatabaseStore` whose reply token is zero asks the peer for **no**
acknowledgement. The correlator's token must therefore be the token the
store message carries, and it must never be zero.

*Gate:* `crates/i2pr-netdb/src/publication.rs`, `begin_attempt`, carries the
minted token; `crates/i2pr-daemon/tests/router_info_publication_confirmation.rs`,
`the_publication_carries_the_correlators_minted_token`.

### 15.2 The reply form must be the reference's direct reply

A **zero** reply tunnel id means "send the `DeliveryStatus` straight back
to me" (`libi2pd/I2NPProtocol.cpp:285`), and the reply gateway is the local
hash. A tunnelled reply would need an inbound tunnel the router may not
hold.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_confirmation.rs`,
`the_store_uses_the_reference_s_direct_reply_form`.

### 15.3 The key, the gateway and the payload must be one record

A `DatabaseStore` whose key is the hash of one record and whose payload is
another stores a record under the wrong key.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_confirmation.rs`,
`the_store_keys_our_own_hash_and_carries_our_own_record`.

### 15.4 There must be one store-message builder

The daemon composes **no** store message of its own. The one-shot
publication and the router-level refresh share the correlator's builder and
its attempt book.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_confirmation_boundary.rs`,
`the_daemon_composes_no_store_message` and
`the_one_shot_goes_through_the_correlator`.

### 15.5 The inbound owner must join the publication

The acknowledgement arrives on the SSU2 service's inbound path. It must be
routed to the correlator, and an answer that matches no live attempt must
be **refused** and counted under its own reason.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_confirmation_boundary.rs`,
`the_inbound_owner_joins_the_publication` and
`an_unmatched_acknowledgement_is_refused`.

### 15.6 A delivery is not an acknowledgement

The two are counted separately, and a delivery admission alone never yields
a confirmation.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_confirmation.rs`,
`a_delivery_admission_is_not_an_acknowledgement` and
`the_acknowledgement_is_counted_separately_from_the_publication`.

### 15.7 What this section does **not** gate

The **stock-peer** half. That a pinned stock floodfill answers a
publication is still blocked on Plan 493's authorized two-host topology, and
no live claim is made. Plan 515's finding **F1** — the reference's resend
burst — is still open and is a successor's subject.
## 16. How the router retries a publication the network did not acknowledge (Plan 517)

### 16.1 The retry must ride the loop's existing tick

The confirmation deadline is the reference's `ROUTER_INFO_CONFIRMATION_TIMEOUT`
(`libi2pd/RouterContext.h:37`). It is observed on the SSU2 service's existing
`100` millisecond tick, so the retry must be driven from that tick and must not
arm a timer of its own.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_retry_rides_the_existing_tick`.

### 16.2 The deadline must be the reference's constant

The deadline is `1600` milliseconds, measured from the moment the batch went
out. A different timeout would be a different protocol.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_deadline_is_the_reference_constant`.

### 16.3 The exclusion set must reach the selection

A target the cycle has already asked must never be asked twice, so the
exclusion set has to reach the **selection** -- and the selection has to keep
going through the version gate, so Plan 503's API-version floor holds for
every target of every batch.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_exclusion_set_reaches_the_selection`.

### 16.4 The cycle must be bounded

The cycle's bound is the reference's
`ROUTER_INFO_MAX_PUBLISH_EXCLUDED_FLOODFILLS` (`libi2pd/RouterContext.h:38`),
and the fan-out stays bounded at the tree's three.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_bound_is_the_reference_constant` and `the_fan_out_stays_bounded`.

### 16.5 A confirmation must end the cycle

The reference clears its exclusion set and schedules the next publish at the
full interval (`libi2pd/RouterContext.cpp:1321-1328`). A confirmed publication
is not retried.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`a_confirmation_ends_the_cycle`.

### 16.6 The cycle must not be able to get stuck

A cycle that is running with nothing to await would never advance, and it
would hold the next period's cycle out. The publication must therefore
**halt** the cycle whenever it cannot proceed, and **abandon** a refused
batch at once.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_cycle_cannot_get_stuck`.

### 16.7 The cycle must never read a clock

The cycle takes the reading from its caller, so the whole ladder is provable
without a wall clock, a socket or a sleep.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_retry_boundary.rs`,
`the_cycle_never_reads_a_clock`.

### 16.8 What this section does **not** gate

The **stock-peer** half. That a pinned stock floodfill answers a publication,
and that the retry therefore reaches one, is still blocked on Plan 493's
authorized two-host topology, and no live claim is made.
## 17. How the router's own record stays current (Plan 518)

### 17.1 The re-dating must happen once per cycle

The reference dates the record in `HandlePublishTimer`
(`libi2pd/RouterContext.cpp:1474`), once per cycle, and its resend rungs publish
that same record. The re-dating must therefore happen at the cycle's start and
**not** per rung.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_re_dating_happens_once_per_cycle`.

### 17.2 The publication must publish the re-dated record

The publication tick must not read the installed record directly: it must
publish the record the cycle re-dated, or the freshness the cycle established
is lost at the last step.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_publication_uses_the_re_dated_record`.

### 17.3 The staleness rule must use the netdb's own window

The window is the netdb's `DEFAULT_MAX_AGE`, not a second constant: the refusal
must fire exactly when a peer would refuse the record, so the two may not drift
apart.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_staleness_rule_uses_the_netdb_window`.

### 17.4 A stale record must be refused, never published

A record the network would refuse wastes a delivery and hides the fault, so it
is refused and counted under its own reason.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`a_stale_record_is_refused`.

### 17.5 The re-dating must not log a secret

The re-dating's diagnostics carry a reason only. No key, no signature, and not
the record's bytes.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_re_dating_logs_no_secret`.

### 17.6 The proto's re-encode must preserve the content

The signed region is re-encoded from the record's own parts, so the addresses,
the peers and the options cannot drift.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_proto_preserves_the_content`.

### 17.7 The crypto's re-sign must verify its own result

A caller must never publish a record the crypto layer could not prove.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_crypto_verifies_its_result`.

### 17.8 The publication module must stay runtime-neutral

The staleness rule takes the reading from its caller and never reads a clock,
and the module holds no key.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_module_stays_runtime_neutral`.

### 17.9 The rungs must publish the cycle's record

A rung must not read a copy of the record back out of the runtime. The
cycle's record lives in the owner, so the record is decided once, at the
cycle's start, and the acknowledgement the correlator matches names the record
the rung published.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_refresh_boundary.rs`,
`the_rungs_publish_the_cycle_record` and `the_cycle_record_is_the_owners`.

### 17.10 What this section does **not** gate

The **stock-peer** half. That a pinned stock floodfill accepts the re-dated
record in the live network is still blocked on Plan 493's authorized two-host
topology, and no live claim is made.

## 18. How the publication leaves the transport's loop (Plan 519)

The router's own RouterInfo publication used to run inside the SSU2 service's
`select!` loop, where its delivery awaited a session establishment. While that
await was pending the loop could not drain its relay queue or correlate an
inbound `DeliveryStatus`. Neither pinned reference blocks its transport's loop
on a handshake: i2pd 2.61.0 posts the send and ignores the returned future
(`libi2pd/Transports.cpp:483-496`), and Java I2P 2.13.0 runs the publication as
a job on its own pool (`PublishLocalRouterInfoJob`, `JobQueue.java:163`).

### 18.1 The transport's service loop never awaits the publication

The publication's work -- the refresh, the retry ladder and the acknowledgement
correlation -- is confined to the publication's own task. Nothing else in the
composition root may name it.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_loop_never_awaits_the_publication`.

### 18.2 The publication's state is not owned by the loop

The loop binds no publication owner, and the owner is constructed **once** and
handed to the task: there is exactly one owner of the cycle.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_publications_state_is_not_owned_by_the_loop`.

### 18.3 The task is owned and cancellable

The task is spawned under the service's own child scope -- never on an
ownerless task -- in a moved closure that owns the publication's state, and it
stops when its cancellation fires.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_task_is_spawned_with_ownership_and_cancellation`.

### 18.4 The acknowledgement handoff is bounded

The channel is bounded, its capacity is bounded, and the hand-over never waits
for room: the transport's service loop is never blocked by the publication. A
full channel counts the acknowledgement as **unmatched** rather than dropping
it silently.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_acknowledgement_handoff_is_bounded`, and
`crates/i2pr-daemon/tests/router_info_publication_off_loop.rs`,
`a_full_handoff_counts_the_acknowledgement_as_unmatched` and
`the_handoff_never_blocks_the_loop`.

### 18.5 The selection prefers an established session

i2pd's `IsConnected` and Java's `isEstablished` both prefer a peer the router
is already connected to, because that is the peer whose send needs no
handshake. The preference is applied **on top of** the version-gated closeness
selection, and the targets it skips for want of one are counted under their
own reason.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_selection_prefers_an_established_session`, and
`crates/i2pr-daemon/tests/router_info_publication_off_loop.rs`,
`the_selection_prefers_an_established_session` and
`the_skipped_targets_are_counted_under_their_own_reason`.

### 18.6 The delivery timeout is bounded and the publication's own

The reference bounds one store attempt at 90 seconds
(`FloodfillNetworkDatabaseFacade.java:174`). A delivery that did not finish
inside the publication's own window is refused under **its own reason** and
counted, so a hung handshake holds neither the transport's loop nor the
publication's task.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_delivery_timeout_is_bounded_and_owned`, and
`crates/i2pr-daemon/tests/router_info_publication_off_loop.rs`,
`the_delivery_timeout_is_bounded_and_is_the_references_own` and
`a_delivery_that_timed_out_is_refused_under_its_own_reason`.

### 18.7 The transport's loop carries no publication timer

The publication's period tick and the ladder's tick belong to the publication's
task, so the transport's loop gains no timer.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs`,
`the_loop_carries_no_publication_timer`.

### 18.8 What this section does **not** gate

The **stock-peer** half, and the **live-dial** half. That a pinned stock
floodfill accepts the router's record in the live network is still blocked on
Plan 493's authorized two-host topology, and the lane drives the publication's
public behaviour without a socket, so a *live* dial inside the transport's loop
is not re-measured here. The structural gates above are what stand between the
publication and the transport's loop, and they read the production files.

## 20. The router's own peer test (Plan 521)

The router publishes its own RouterInfo, and Plan 520 made the SSU2 address
in that record **qualified** — published only while the router's own
reachability evidence admits the direct form. That evidence needs **three**
distinct corroboration classes, and Plan 520 closed with the finding that
the ordinary router could earn only two: the confirmed peer test was
recorded in production only by the controlled floodfill activation.

Plan 521 closes that gap at its source. The mechanism is the I2NP peer test,
message **231**, which the daemon already modelled and the dispatcher
already classified; the transport's separate out-of-session three-party
peer test is untouched and stays controlled-only.

### 20.1 The opt-in is real, and it is off by default

`ssu2.peer_test` is parsed, defaults to `false`, and is refused unless the
SSU2 service itself runs. With the switch off the router sends no probe and
records nothing.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_opt_in_defaults_off_and_needs_the_service`, and
`crates/i2pr-daemon/tests/peer_test_role.rs`, `the_opt_in_is_off_by_default`
and `the_opt_in_requires_the_ssu2_service`.

### 20.2 The probe is recorded before the send

The probe is recorded in the outstanding table **before** it is returned to
the caller, so an answer that arrives quickly is never dropped.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_probe_is_recorded_before_the_send`.

### 20.3 The recorder has one production call site

The runtime's production recorder is called from exactly **one** place in
the daemon: the confirmed-match path. The controlled recorder is a separate
method and is untouched.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_recorder_has_one_production_call_site` and
`the_controlled_recorder_is_untouched`.

### 20.4 The daemon asserts no family and no reachability state

The runtime derives the address family from the session the exchange
travelled on. The daemon never names a family, never names a reachability
signal, and never owns a tracker.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_daemon_asserts_no_family` and
`the_daemon_records_no_reachability_signal`.

### 20.5 The responder derives the answer from the authenticated delivery

The answer carries the authenticated peer and the exact link the test
arrived on, and the responder runs **no** second decoder: the live inbound
path decodes the message once and classifies it once, and the peer-test
seam reads that same classified outcome.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_responder_uses_the_authenticated_delivery` and
`the_inbound_path_decodes_once`.

### 20.6 The owner adds no task, no timer and no listener

The owner is driven by the product's **existing** tick and fed by the live
inbound path. It starts nothing and binds nothing.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_owner_adds_no_infrastructure`.

### 20.7 The reply traffic is bounded by the router

A bounded table of answered keys means one key is answered at most once per
age window, and the table refuses rather than evicting.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_answered_key_table_is_bounded`, and
`crates/i2pr-daemon/tests/peer_test_role.rs`,
`a_repeated_key_is_answered_at_most_once`.

### 20.8 The transport's policy is untouched, and the publication too

The daemon names no corroboration threshold and no class, and the peer test
touches no builder and no permit: `caps=f` stays permit-gated.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`,
`the_corroboration_policy_is_untouched` and `the_publication_is_untouched`.

### 20.9 The confirmed exchange is the third class

The confirmed peer test supplies the class the router could not earn. With
the configured bind and the peer's external-address observation already
present, the transport's tracker reaches `Reachable` only once the peer test
is recorded.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role.rs`,
`the_transport_s_tracker_reaches_reachable_with_the_confirmed_peer_test` and
`a_confirmed_exchange_records_the_router_s_own_reachability`.

### 20.10 The stock-peer half is not claimed

No stock router implements an I2NP 231 responder at the router level. The
stock half stays blocked on Plan 493's authorized two-host topology, and
the lane drives the router-level responder against this router's own peer
over a **real** SSU2 session on loopback.

*Gate:* `crates/i2pr-daemon/tests/peer_test_role.rs`,
`the_responder_answers_with_the_probed_fields_unchanged`.

## 19. The router's own published SSU2 address (Plan 520)

The router publishes its own RouterInfo, and that record has carried one
SSU2 address since the tree began. Plan 520 qualifies it: the published
address carries the family capability and the transport's MTU, so the netdb's
own `is_qualified_ssu2_address` accepts it, and it is published **only**
while the router's own reachability evidence admits the direct form.

### 19.1 The opt-in is real, and it is off by default

`ssu2.advertise` is parsed, defaults to `false`, is refused unless the SSU2
service itself runs, and is refused outside the controlled loopback profile.
With the switch off the installed record stands byte-identical.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_switch_is_not_refused_at_parse_time`, and
`crates/i2pr-daemon/tests/router_info_publication_address.rs`,
`the_opt_in_is_off_by_default` and
`the_router_publishes_no_address_when_the_opt_in_is_off`.

### 19.2 The decision has one owner

The daemon holds no copy of the direct-versus-firewalled rule: the owner asks
the runtime for the material, never names a reachability state, and never
names the transport's builder.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_daemon_holds_no_copy_of_the_publication_rule` and
`the_owner_never_builds_an_address`.

### 19.3 The netdb's own rule qualifies the published address

The netdb's addressed builder validates the address with the netdb's **own**
qualification rule and takes **no** floodfill permit, so it cannot mint
`caps=f`. The floodfill builders still require the permit.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_addressed_builder_qualifies_without_a_permit` and
`the_floodfill_builders_still_require_the_permit`, and
`crates/i2pr-daemon/tests/router_info_publication_address.rs`,
`the_direct_form_is_published_when_the_evidence_admits_it` and
`the_published_record_carries_no_f_capability`.

### 19.4 The capability is the family letter plus truthful live `B`/`C`

The runtime's material carries the family letter derived from the bound
socket, with truthful `B` only while the peer-test seam is live and `C` only
while Plan 526's introducer role is live (Plan 614). The transport writes the
`caps` option only when the capability set is non-empty; the observed
peer-test-confirmed direct form omits `caps` when neither letter is live, and
the netdb's direct rule accepts that stock absent form. Local qualification
still refuses an explicit empty string, duplicate/unknown/`f`/`R`/class
letters and a family/host mismatch.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_family_capability_is_carried`,
`the_guard_accepts_a_truthful_family_capability_composition` and
`the_guard_reports_a_capability_string_that_ignores_live_roles`.

### 19.5 The published record is the installed record

The owner installs the record, and the publication's cycle re-dates and
publishes it **after** the owner has refreshed it, so every rung of the cycle
publishes the same bytes. The re-dating preserves the address.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_record_is_installed_and_published` and
`the_redating_preserves_the_address`, and
`crates/i2pr-daemon/tests/router_info_publication_address.rs`,
`the_redated_record_still_carries_the_address`.

### 19.6 The expiry withdraws the address

When the transport admits no address, the published record returns to the
netdb's ordinary zero-address form. The runtime's install gate binds every
SSU2 address the record carries to the router's own endpoint and keys, and
refuses two conflicting ones.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_expiry_withdraws_the_address` and `the_install_gate_binds_every_address`,
and `crates/i2pr-daemon/tests/router_info_publication_address.rs`,
`the_address_is_withdrawn_when_the_evidence_lapses`.

### 19.7 The daemon records no evidence of its own

The runtime owns the reachability evidence; the daemon owns the opt-in and
the install. A signal the daemon does not genuinely hold is never recorded.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_daemon_records_no_reachability_signal`.

### 19.8 The owner adds no infrastructure

The owner starts no task, no timer and no listener, and the configuration
gains no new key beside `advertise`.

*Gate:* `crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`the_owner_adds_no_infrastructure`.

### 19.9 What this gate does **not** claim

It does not claim that a **stock** peer qualifies the published record in the
live network: that half needs Plan 493's authorized two-host topology and
remains blocked on it. Plan 614 later makes the published SSU2 capability
truthful from the runtime-authored live seam (see §49), without changing the
inventory's advertised count (**zero**) or `router.version` (`0.9.62`).

## 21. The outbound peer-session pool and the outbound keepalive (Plan 522)

The router used to dial per need and hold nothing between needs, so the
publication's ordinary path was the handshake path. Plan 522 gives the
router a **bounded pool** of outbound peer sessions, and the transport an
**outbound-only** keepalive that holds a pooled session open.

### 21.1 The opt-in is real, and it is off by default

`ssu2.peer_pool` is parsed, defaults to `false`, is refused unless the SSU2
service itself runs, and is refused when the session's idle timeout cannot
hold the keepalive's unanswered deadline.

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_an_opt_in_that_defaults_on`, and
`crates/i2pr-daemon/tests/peer_pool.rs`,
`the_opt_in_is_off_by_default`, `the_opt_in_requires_the_ssu2_service` and
`the_opt_in_is_refused_when_the_idle_timeout_cannot_hold_the_keepalive`.

### 21.2 The owner adds no infrastructure

The pool's owner holds no session, no socket, no task and no timer. The dial
is awaited on the pool's own task, and the bootstrap's lock is released
before any dial.

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_pool_that_spawns_a_task` and
`the_guard_reports_a_pool_that_binds_a_socket`.

### 21.3 There is one dial path

The pool dials through the one existing narrow seam and names no other dial
entry point, and the publication's delivery path is unchanged.

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_pool_that_dials_the_transport_directly` and
`the_guard_reports_a_publication_that_names_the_pool`.

### 21.4 The pool writes no peer profile

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_pool_that_writes_a_peer_profile`.

### 21.5 The ceilings refuse rather than evict

The population is bounded by one publication cycle's worth of peers and the
per-period dial budget is two. A candidate beyond either bound is refused and
counted under its own reason, and a peer is never evicted.

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_pool_that_evicts_a_peer` and
`the_guard_reports_a_pool_with_no_dial_budget`, and
`crates/i2pr-daemon/tests/peer_pool.rs`,
`the_pool_refuses_a_candidate_beyond_its_ceiling` and
`the_pool_never_exceeds_its_ceiling`.

### 21.6 The keepalive carries no I2NP message and holds one at a time

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_keepalive_that_carries_an_i2np_message` and
`the_guard_reports_a_session_that_keeps_two_keepalives`.

### 21.7 The keepalive respects the congestion gate and the payload budget

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_keepalive_that_bypasses_the_congestion_gate`.

### 21.8 The keepalive is outbound only

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_keepalive_on_an_inbound_session`.

### 21.9 The keepalive is off unless the pool is on

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_keepalive_that_is_on_without_the_pool`, and
`crates/i2pr-daemon/tests/peer_pool.rs`,
`the_keepalive_reaches_the_runtime_only_when_the_pool_is_on`.

### 21.10 The pool's task runs only under the opt-in

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_pool_task_that_runs_without_the_opt_in`.

### 21.11 A rule whose named item is absent fails closed

*Gate:* `crates/i2pr-daemon/tests/peer_pool_boundary.rs`,
`the_guard_reports_a_missing_named_item`.

### 21.12 The pool establishes a real session

The lane drives two daemon-owned SSU2 services on loopback and shows the pool
establishing a **real** session to a peer it knows.

*Gate:* `crates/i2pr-daemon/tests/peer_pool.rs`,
`the_pool_establishes_a_session_to_a_peer_it_knows`.

### 21.13 Every refusal is counted by reason

*Gate:* `crates/i2pr-daemon/tests/peer_pool.rs`,
`the_pool_counts_every_dial_outcome_under_its_own_reason`,
`the_pool_counts_a_peer_with_no_dialable_address`,
`the_pool_refuses_a_candidate_the_version_gate_refuses` and
`a_cancelled_dial_releases_the_peer`.

**What this gate does not open.** The **stock-peer** half stays blocked on
Plan 493's authorized two-host topology, and the **dial scope** limit — the
transport's own dial target accepts a loopback endpoint or an RFC1918 IPv4
address, so a public deployment cannot use the pool today — is a transport
boundary with its own plan-of-record. Nothing is advertised.

## 22. The SSU2 introducer address form (Plan 523)

Plan 523 corrects the **form** of the SSU2 introducer set — the peers that
will introduce this router to others — to the specification's own. The
gates below are the questions a reviewer asks of the form.

| Gate | Question | How it is answered |
|---|---|---|
| G22.1 | Does an SSU2 address carry the specification's introducer group? | The transport's parser reads `ih[N]` (the introducer's router hash, I2P base64, 32 bytes), `iexp[N]` (the expiry, optional) and `itag[N]` (the nonzero relay tag). |
| G22.2 | Are the SSU 1 introducer options refused? | `ihost[N]`, `iport[N]` and `ikey[N]` are **refused** as unknown options in an SSU2 address, never ignored. The reference says they "are for SSU only and are not used for SSU2". |
| G22.3 | Is an endpoint refused alongside introducers? | The parser returns the typed `HostPortWithIntroducers`, and the netdb's introducer rule refuses a `host` or a `port`. The specification forbids publishing them. |
| G22.4 | Is the netdb's rule exclusive with the direct rule? | `is_qualified_ssu2_address` still demands a host and a port; `is_qualified_ssu2_introducer_address` forbids them. Neither rule is weakened by the other. |
| G22.5 | Can the introducer builder advertise the floodfill role? | No: it takes no floodfill permit, so it cannot produce `caps=f`. |
| G22.6 | Does the plan add wire vocabulary? | No: the proto crate carries no introducer option name, and the guard proves it. |

**What the gates do not cover.** The **composition** — asking a peer for a
relay tag, recording an introducer, publishing the router's own introducer
set, and advertising the `C` capability — is a successor's subject. The
**stock-peer** half needs Plan 493's authorized two-host topology, and a
published introducer set that does not exist yet.

## 24. The router's published introducer set (Plan 525)
Plan 525 gives the router the **publication** half of the SSU2 introducer
composition. The gates below are the questions a reviewer asks of the
published address.

| Gate | Question | How it is answered |
|---|---|---|
| G24.1 | Is the switch real and off by default? | `ssu2.advertise` is the existing opt-in, off by default, and this plan adds **no** new key. |
| G24.2 | Is the published form the specification's? | The address carries `ih[N]`/`iexp[N]`/`itag[N]`, the family `caps`, `i`, `mtu`, `s` and `v`, and **no** `host` and **no** `port` — the reference's unpublished SSU2 form, option for option (`libi2pd/RouterInfo.cpp:1350`-`:1466`). |
| G24.3 | Does the netdb qualify it with its **own** rule? | `is_qualified_ssu2_introducer_address` is the only authority, beside the untouched direct rule, and the builder that carries it takes no floodfill permit. |
| G24.4 | Is the direct form still preferred? | The composition asks for the direct form first and falls back to the introducer-only form only on a reachability refusal. |
| G24.5 | Is a broken router distinguished from a firewalled one? | A closed runtime, an unbound runtime and a poisoned state are propagated unchanged; only a reachability refusal falls through. |
| G24.6 | Is the form's evidence the introducer set? | The snapshot's evidence expiry is the **earliest** expiry among the published introducers, so the form is withdrawn when its first listed introducer dies. |
| G24.7 | Does the router claim a family it has no socket for? | The family capability is derived from the router's bound socket; no family is assumed. |
| G24.8 | Does the install gate bind the router's own address? | A direct address must name the router's own bound endpoint with the router's own keys; an introducer-only address must carry the router's own keys and at least one introducer. |
| G24.9 | Is every refusal counted under its own reason? | The empty introducer set has its own counter, and it **moves**; the two published forms and the withdrawal are counted separately. |
| G24.10 | Is the posture observable? | The counters reach the inspection plane through the existing seam, carrying counts and stable reason labels only. |
| G24.11 | Does the daemon write the address? | No: the daemon names no option and assembles no address; the address is the runtime's, whole. |
| G24.12 | Does the owner add infrastructure? | No: no task, no timer, no listener and no socket. The publication's own cycle drives it. |

**What the gates do not cover.** The **`C` advertisement** — this router
advertising its own introducer role — is a third, separate matter. The
**withdrawal** is unchanged: a firewalled router with no introducer keeps
publishing the netdb's ordinary zero-address record, where the reference
publishes an unpublished `s`+`i`+`v` form. The **stock-peer** half needs
Plan 493's authorized two-host topology.

## 25. The router's advertised introducer role (Plan 526)

Plan 526 gives the router the **advertisement** half of the SSU2 introducer
composition. The gates below are the questions a reviewer asks of the `C`
letter in the router's own address.

| Gate | Question | How it is answered |
|---|---|---|
| G25.1 | Is the role's switch real and off by default? | `ssu2.introducer_service` is the existing opt-in, off by default, and this plan adds **no** new key. |
| G25.2 | Is the letter the specification's? | The `caps` option carries the `"C"` letter, which the specification defines ("Relay — As advertised with a `"C"` in the `"caps"` parameter") and whose alphabet is `[B,C,4,6]`. |
| G25.3 | Does the letter ride the right form? | The **direct** form only. The reference publishes the role letters on the published form only (`libi2pd/RouterInfo.cpp:1350`-`:1373`) and its peer-side check demands an endpoint for an introducer (`:1059`); the netdb's own introducer rule refuses any role letter on the introducer-only form. |
| G25.4 | Is the combination inside the vocabulary? | Plan 526 published `"4C"` / `"6C"`; Plan 614 extends the published string to the family letter plus truthful `B`/`C` (`4B`, `4C`, `4BC`, ...) in i2pr's own order. Both references parse a combination: i2pd's `ExtractAddressCaps` is a per-character switch (`:562`-`:581`), and the pinned Java I2P reads the capability with a containment test. |
| G25.5 | Is the letter published only while the role is live? | The runtime owns the role's live state and composes the capability in one place; the letter is added **only** while the role is live. |
| G25.6 | Can a stale letter reach the wire? | No: the runtime's install gate **refuses** a role-bearing record while the role is not live (`StaleIntroducerRole`), and Plan 614 adds the same typed refusal (`StalePeerTestCapability`) for a `B` record without live peer-test eligibility, with counted reasons. |
| G25.7 | Does the netdb qualify it with its **own** rule? | `is_qualified_ssu2_relay_role_address` is a **third** rule, exclusive from the direct and introducer rules, and the builder that carries it takes no floodfill permit. Plan 614 makes all three local rules stock-aware without collapsing that exclusivity. |
| G25.8 | Is the third rule exact? | Plan 526 required the family letter followed by the role letter exactly. Plan 614 keeps the rule `C`-only and exclusive while accepting the stock alphabet in any unique order with optional `B` and family digits covering the host: `BC`, `4CB`, `46C`, `4BC` and `6BC` are valid stock forms; bare family letters, `B`-only, duplicates, unknown/`f`/`R`/class letters, explicit empty caps and family/host mismatches are refused. |
| G25.9 | Can a floodfill advertise the role? | No: the floodfill builder qualifies with the **direct** rule and refuses the role-bearing address, which matches the reference (`libi2pd/RouterContext.cpp:655`). |
| G25.10 | Is every refusal counted under its own reason? | The third rule's refusal has its own reason and its own counter, the three published forms are counted separately, and Plan 614's stale `B`/`C` refusals each have typed counters. |
| G25.11 | Can the role actually run? | The composition constructs the role owner **only** behind the explicit opt-in. The blanket refusal that made the role owner unreachable in every configuration is gone. |
| G25.12 | Does the owner add infrastructure? | No: no task, no timer, no listener and no socket. The publication's own cycle drives it. |

**What the gates do not cover.** Plan 614 adds the truthful **`B`**
(peer-test) letter from the runtime-authored live seam and broadens the three
local qualifiers to the stock alphabet; Plan 526's live-only `C` and the
exclusive forms remain. The `ssu2.advertise` path stays confined to the
**controlled loopback profile**, because `ssu2.advertise` is refused outside
it, so the published letters there are local qualification claims and not yet
network-reachable ones. The **stock-peer** half needs Plan 493's authorized
two-host topology.

## 23. The router's relay-tag request (Plan 524)

Plan 524 gives the router the **acquisition** half of the SSU2 introducer
composition. The gates below are the questions a reviewer asks of the
request.

| Gate | Question | How it is answered |
|---|---|---|
| G23.1 | Is the opt-in real and off by default? | `ssu2.introducer_request` is parsed, defaults to `false`, and is refused unless the SSU2 service itself runs. |
| G23.2 | Is the peer's capability read from a **validated** record? | The daemon reads the peer's RouterInfo from the authoritative store and parses the address with the transport's strict parser; unvalidated bytes are never parsed. |
| G23.3 | Is the test the peer's **advertised** capability? | The transport's own `supports_relay()` — the `C` letter — is the test. The peer's *published* introducer set is never the test. |
| G23.4 | Does the router ask only while firewalled? | The driver reads the router's own reachability state and refuses every window that is not `Firewalled`, counting the refusal under its own reason. |
| G23.5 | Does the request ride an existing session? | The peer is drawn from the peers with a live session, and the driver never dials. |
| G23.6 | Does one window ask one peer? | The driver queues exactly one relay-tag request, and the candidate window is bounded and rotates. |
| G23.7 | Is a tag recorded only when the router asked? | The runtime records the tag only for a peer in its bounded outstanding-request set; a tag for any other peer is refused and counted. |
| G23.8 | Does the daemon write the wire vocabulary? | No: the request block is the one the transport already builds, and the guard proves the daemon names no block. |
| G23.9 | Does the owner add infrastructure? | No: no task, no timer, no listener and no socket. The product's existing tick drives it. |
| G23.10 | Is the publication untouched? | The acquisition builds no introducer-only address, signs nothing, and advertises no `C` of the router's own. |

**What the gates do not cover.** The **publication** — building the
introducer-only address, choosing it over the direct form, and signing it —
is a successor's subject, and so is the `C` advertisement. The **stock-peer**
half needs Plan 493's authorized two-host topology.

## 26. The router's reachability is contradicted (Plan 527)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G27.1 | the router's reachability has **one** tracker, and the runtime owns it | `crates/i2pr-daemon/tests/ssu2_reachability_contradiction_boundary.rs`, `the_router_has_one_reachability_tracker` |
| G27.2 | the peer-relay service owns **no** tracker | the same file, `the_peer_relay_service_owns_no_tracker` |
| G27.3 | the transport keeps the observed endpoint it already decoded, and its reachability model is untouched | the same file, `the_transport_keeps_the_observed_endpoint` and `the_transport_model_is_untouched` |
| G27.4 | the runtime compares the observation with the router's **own bound address**, and a disagreement contradicts | the same file, `the_runtime_compares_with_the_bound_address` |
| G27.5 | **every** typed peer-test outcome is recorded, each under its own kind | the same file, `every_typed_outcome_is_recorded` |
| G27.6 | the runtime owns the relay-success recorder | the same file, `the_runtime_owns_the_relay_success_recorder` |
| G27.7 | the product reads the runtime's tracker | the same file, `the_product_reads_the_runtime_s_tracker` |
| G27.8 | the firewalled gate stays fail-closed and counts its refusal | the same file, `the_gate_stays_fail_closed` |
| G27.9 | the plan adds no configuration key and no infrastructure | the same file, `no_new_key_and_no_infrastructure` |
| G27.10 | an observation that **agrees** with the bound address corroborates | `crates/i2pr-daemon/tests/ssu2_reachability_contradiction.rs`, `an_observation_that_agrees_with_the_bound_address_corroborates` |
| G27.11 | an observation that **differs** from it contradicts | the same file, `an_observation_that_differs_from_the_bound_address_contradicts` |
| G27.12 | a contradiction is never also a corroboration | the same file, `a_contradiction_is_never_also_a_corroboration` |
| G27.13 | two contradicting classes reach `Firewalled` | the same file, `two_contradicting_classes_reach_firewalled` |
| G27.14 | the gate asks **only** on the state the tracker really holds, and refuses otherwise | the same file, `the_firewalled_gate_asks_only_on_the_state_the_tracker_really_holds` and `a_router_with_no_contradiction_asks_nobody` |
| G27.15 | an unknown family records nothing, and a router with no bound socket refuses the comparison | the same file, `an_unknown_family_records_nothing` and `a_router_with_no_bound_socket_refuses_the_comparison` |

Every gate above is **local**: the lane drives the runtime's **producer** over
a real loopback socket, and never injects the flag the daemon's gate reads.
The **stock-peer** half of this surface remains blocked externally on Plan
493's authorized two-host topology.

## 27. The router's peer-test verdict is a fact (Plan 528)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G28.1 | the **corroboration** floor is unchanged | `crates/i2pr-daemon/tests/ssu2_peer_test_verdict_boundary.rs`, `the_corroboration_floor_is_unchanged`; and `crates/i2pr-daemon/tests/ssu2_peer_test_verdict.rs`, `the_corroboration_floor_is_unchanged` |
| G28.2 | the **contradiction** floor is separate, and follows the specification's own single-test rule | the same guard file, `the_contradiction_floor_is_separate` |
| G28.3 | the **firewalled verdict** is first class | the same guard file, `the_firewalled_verdict_is_first_class` |
| G28.4 | the **neutral** verdicts move nothing | the same guard file, `the_neutral_verdicts_move_nothing` |
| G28.5 | the specification's result table is **transcribed** and **pinned** | the same guard file, `the_result_table_is_transcribed_and_pinned`; and `crates/i2pr-transport-ssu2/src/peer_test.rs`, `the_specification_result_table_is_transcribed_and_pinned` and `the_peer_test_result_lookup_is_total` |
| G28.6 | the mismatch arm is a **fact** and not an error | the same guard file, `the_mismatch_arm_is_a_fact` |
| G28.7 | the comparison is against the router's **own bound socket** | the same guard file, `the_comparison_is_against_the_bound_socket` |
| G28.8 | the firewalled gate stays fail-closed and counts its refusal | the same guard file, `the_gate_stays_fail_closed` |
| G28.9 | the plan adds no configuration key and no infrastructure | the same guard file, `no_new_key_and_no_infrastructure` |
| G28.10 | the transport's signal **vocabulary** and its corroboration classes are untouched | the same guard file, `the_transport_vocabulary_is_untouched` |
| G28.11 | the specification's table is the tree's authority, and every combination of the three messages is a row of it | `crates/i2pr-daemon/tests/ssu2_peer_test_verdict.rs`, `the_specification_table_is_the_trees_authority` |
| G28.12 | the FIREWALLED row is the router's own firewalled fact, and it reaches the tracker | the same lane file, `a_firewalled_row_is_the_routers_firewalled_fact` |
| G28.13 | an OK row proves nothing by itself, and the ambiguous and unknown rows claim nothing | the same lane file, `an_ok_row_proves_nothing_by_itself`, `an_ambiguous_row_claims_nothing` and `an_unknown_row_claims_nothing` |
| G28.14 | a disagreement with the router's own bound address is the same firewalled fact | the same lane file, `the_disagreement_is_the_routers_own_firewalled_verdict` |
| G28.15 | the gate asks **only** on the state the tracker really holds, and a router with no verdict asks nobody | the same lane file, `the_firewalled_gate_asks_only_on_the_state_the_tracker_really_holds` and `a_router_with_no_verdict_asks_nobody` |
| G28.16 | a comparison with no bound socket is refused | the same lane file, `a_comparison_with_no_bound_socket_is_refused` |

Every gate above is **local**: the lane drives the runtime's **producer** over
a real loopback socket, and never injects the flag the daemon's gate reads.
The **stock-peer** half of this surface remains blocked externally on Plan
493's authorized two-host topology, and the **production** SSU2 peer-test
driver stays unbuilt.

## 28. The router learns the address at which a peer sees it (Plan 529)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G29.1 | the responder's Address block carries the **observed source address** | `crates/i2pr-daemon/tests/ssu2_observed_address_boundary.rs`, `the_responder_reports_the_observed_source_address`; and `crates/i2pr-transport-ssu2/tests/handshake.rs`, `the_session_created_carries_the_initiator_address_not_the_responder_own` |
| G29.2 | the initiator **reads** the Address block out of the Session Created payload | the same guard file, `the_initiator_reads_the_address_block` |
| G29.3 | the observation reaches Plan 527's comparison, against the router's **own bound socket** | the same guard file, `the_observation_reaches_the_comparison`; and `crates/i2pr-daemon/tests/ssu2_observed_address.rs`, `a_handshake_corroborates_the_routers_own_reachability` |
| G29.4 | the transport's reachability **model** is untouched, with exactly five corroboration classes | the same guard file, `the_reachability_model_is_untouched` |
| G29.5 | the plan adds no configuration key and no infrastructure | the same guard file, `no_new_key_and_no_infrastructure` |
| G29.6 | the Retry's Address block is still **not** a reachability observation | the same guard file, `the_retry_is_not_a_reachability_observation` |
| G29.7 | the Session Request carries Alice's view of Bob, and the responder reads it | `crates/i2pr-transport-ssu2/tests/handshake.rs`, `the_session_request_carries_alices_view_of_bob_and_the_responder_reads_it` |
| G29.8 | the Retry carries the **same** observed source address as the Session Created | the same transport test file, `the_retry_carries_the_observed_source_address` |
| G29.9 | a session with **no** Address block is established and records nothing | the same transport test file, `a_session_with_no_address_block_is_established_and_records_nothing` |
| G29.10 | a **disagreement** is the router's own firewalled verdict | `crates/i2pr-daemon/tests/ssu2_observed_address.rs`, `a_disagreement_is_the_routers_own_firewalled_verdict` |
| G29.11 | the **corroboration floor** is unchanged: one class corroborates but does not confirm | the same lane file, `the_corroboration_floor_is_unchanged` |
| G29.12 | the comparison is against the router's **own bound socket** | the same lane file, `the_comparison_is_against_the_routers_own_bound_socket` |
| G29.13 | the transport's reachability **model** is untouched: one handshake is one observation | the same lane file, `the_transports_reachability_model_is_untouched` |

Every gate above is **local**: the lane drives a **real** SSU2 handshake
between two real runtime routers over real loopback UDP, and never injects
the observation the tracker reads. The disagreement row puts a **real UDP
relay** between the two routers, because a peer always sees the router's
bound socket without an address rewrite — the relay is the tree's stand-in
for a NAT. The **stock-peer** half of this surface remains blocked
externally on Plan 493's authorized two-host topology, and the **production**
SSU2 peer-test driver stays unbuilt.

## 29. The router records its own bound address (Plan 530)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G30.1 | the recorder lives in the **runtime**, and `start()` calls it **after** the sockets are bound | `crates/i2pr-daemon/tests/ssu2_explicit_bind_corroboration_boundary.rs`, `the_recorder_lives_in_the_runtime` |
| G30.2 | the recorder is **gated** on the existing `explicit_bind_corroboration` opt-in, and the transport's own gate still skips the class | the same guard file, `the_recorder_is_gated` |
| G30.3 | the transport's reachability **model** — its signal kinds, its corroboration classes and both floors — is untouched | the same guard file, `the_reachability_model_is_untouched` |
| G30.4 | the configuration surface gains **no** key, and the daemon's existing mapping is unchanged | the same guard file, `no_new_key_and_the_existing_mapping` |
| G30.5 | the controlled activation's narrow recorder and its call site are unchanged | the same guard file, `the_controlled_path_is_unchanged` |
| G30.6 | the daemon records no reachability signal of its own | the same guard file, `the_daemon_records_no_reachability_signal` |
| G30.7 | the recorder adds no task, no timer, no listener and no socket | the same guard file, `the_recorder_adds_no_infrastructure` |
| G30.8 | the **ordinary** bind records one corroborating class, and the state is below the floor | `crates/i2pr-daemon/tests/ssu2_explicit_bind_corroboration.rs`, `the_ordinary_bind_records_the_explicit_bind_class` |
| G30.9 | the recorder is **silent** without the opt-in: no class, and the state stays `Unknown` | the same lane file, `the_recorder_is_silent_without_the_opt_in` |
| G30.10 | a **wildcard** bind names no address and records nothing | the same lane file, `a_wildcard_bind_names_no_address_and_records_nothing` |
| G30.11 | the bind and the peer's observed external address yield **exactly** the corroboration floor | the same lane file, `the_bind_and_the_peer_observation_yield_exactly_the_floor` |
| G30.12 | the bind, the observation and a **confirmed** peer test reach `Reachable`, and the direct publication material is produced | the same lane file, `the_bind_the_observation_and_the_peer_test_reach_reachable` |
| G30.13 | the **corroboration floor** is unchanged | the same lane file, `the_corroboration_floor_is_unchanged` |
| G30.14 | the transport's reachability **model** is untouched: three distinct classes, and only the third reaches `Reachable` | the same lane file, `the_transports_reachability_model_is_untouched` |

Every gate above is **local**, and none of them injects the state the tracker
reads. The lane drives two **real** daemon-owned SSU2 routers over real
loopback UDP: a real handshake supplies the observation and a real confirmed
peer test supplies the third class, so the triple is earned rather than
asserted. The lane proves the corroboration **structure** — how many distinct
classes the router holds and what state that earns — and the guard is the
authority for the **class** itself, because the runtime's public reachability
view carries a count and never a class list: the transport's model is the
transport's own. The **stock-peer** half of this surface remains blocked
externally on Plan 493's authorized two-host topology, and the **production**
SSU2 peer-test driver stays unbuilt.

## 30. The router reaches a peer through its introducer (Plan 531)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G31.1 | the owner is the **daemon's** and the mechanics stay in the **runtime**: the owner starts the request through the runtime's seam, and the runtime's seam drives the transport's requester table | `crates/i2pr-daemon/tests/ssu2_relay_requester_boundary.rs`, `the_owner_is_the_daemons_and_the_mechanics_are_the_runtimes` |
| G31.2 | the owner adds no task, no timer, no listener and no socket | the same guard file, `the_owner_adds_no_infrastructure` |
| G31.3 | the request is started only from **validated** material, and the requester table is not re-implemented in the daemon | the same guard file, `the_request_is_started_only_from_validated_material` |
| G31.4 | the opt-in is **off** by default and refused without the SSU2 service | the same guard file, `the_opt_in_defaults_off_and_needs_the_service` |
| G31.5 | the transport's relay state machines and the reachability model are untouched | the same guard file, `the_transports_state_machines_and_model_are_untouched` |
| G31.6 | the relay-firewalled fact is a **contradiction**, never a corroboration, and the daemon writes no reachability signal of its own | the same guard file, `the_relay_firewalled_fact_is_a_contradiction` |
| G31.7 | no configuration key beside the one opt-in | the same guard file, `no_configuration_key_besides_the_one_opt_in` |
| G31.8 | the owner is constructed **and** driven on the **existing** relay tick | the same guard file, `the_owner_is_wired_to_the_existing_tick` |
| G31.9 | the opt-in is off by default and refused without the service | `crates/i2pr-daemon/tests/ssu2_relay_requester.rs`, `the_opt_in_is_off_by_default_and_refused_without_the_service` |
| G31.10 | only a peer that **publishes** an introducer set is a target | the same lane file, `only_a_peer_that_publishes_an_introducer_set_is_a_target` |
| G31.11 | the request carries the **published** tag and the target's own hash, and the introducer is resolved by hash from the store | the same lane file, `the_router_reaches_a_peer_through_its_introducer` |
| G31.12 | the exchange **completes** over real loopback UDP between three real routers: the response is correlated and the hole punch is routed out-of-session | the same lane file, `the_router_reaches_a_peer_through_its_introducer` |
| G31.13 | a completed exchange records the relay-firewalled signal and **never** a corroborating class: the corroboration count is unchanged | the same lane file, `the_router_reaches_a_peer_through_its_introducer` |
| G31.14 | every refusal is typed and counted by reason, and writes **nothing** into a peer's record | the same lane file, `every_refusal_is_typed_and_counted_and_writes_nothing` |
| G31.15 | a request is refused when the tag does not identify the target | the same lane file, `a_request_is_refused_when_the_tag_does_not_identify_the_target` |
| G31.16 | the transport's reachability model is untouched, and the corroboration floor is still two | the same lane file, `the_transports_reachability_model_is_untouched` |
| G31.17 | the reads never mutate the store, and the lane's three routers are distinct | the same lane file, `the_reads_never_mutate_the_store`, `the_lanes_routers_are_distinct` |

Every gate above is **local**. The lane drives three **real** daemon-owned SSU2
routers over real loopback UDP — a requester, an introducer and a target — so
the exchange is **earned** rather than asserted: a real request is signed and
carried on a real session, a real introduction is verified, a real response is
correlated by nonce, and a real hole punch arrives out-of-session from a raw
UDP socket. The guard is the authority for the **shape**: that the owner holds
no infrastructure, that the request is built from validated material only,
that the transport's state machines are untouched, and that the relay-firewalled
signal stays a contradiction recorded through the runtime's own owner.

The division of labour is honest and is recorded here: the lane proves that the
exchange **completes** and that the recorded signal **contradicts**; the guard
proves that no second requester table exists in the daemon and that the
transport's own model is untouched. The **target** side's response emission has
**no product wiring** in this tree — the transport says the caller emits the
accept and the hole punch, and no daemon role does that yet — so the lane
completes that half over the transport's own preimage. The **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 31. The router answers a relay introduction (Plan 532)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G32.1 | the owner is the **daemon's** and the mechanics stay in the **runtime**: the owner verifies the introduction through the runtime's seam, and the runtime's seam drives the transport's target table | `crates/i2pr-daemon/tests/ssu2_relay_target_boundary.rs`, `the_owner_is_the_daemons_and_the_mechanics_the_runtimes` |
| G32.2 | the owner adds no task, no timer, no listener and no socket, and writes no reachability signal of its own | the same guard file, `the_owner_adds_no_infrastructure` |
| G32.3 | the answer is produced only from **validated** material and through the router's own shared signing seam | the same guard file, `the_answer_is_produced_only_from_validated_material` |
| G32.4 | the opt-in is **off** by default and refused without the SSU2 service | the same guard file, `the_opt_in_defaults_off_and_needs_the_service` |
| G32.5 | the transport's relay state machines and the reachability model are untouched | the same guard file, `the_transports_state_machines_and_model_are_untouched` |
| G32.6 | the introduction is routed to the **target's** handoff and the introducer's handoff no longer carries it | the same guard file, `the_introduction_reaches_the_targets_handoff` |
| G32.7 | the hole punch is **staged, never sessioned**, and its destination obeys the dial profile | the same guard file, `the_hole_punch_is_staged_and_never_sessioned` |
| G32.8 | no configuration key beside the one opt-in | the same guard file, `no_configuration_key_besides_the_one_opt_in` |
| G32.9 | the owner is constructed **and** driven on the **existing** relay tick | the same guard file, `the_owner_is_wired_to_the_existing_tick` |
| G32.10 | the opt-in is off by default and refused without the service | `crates/i2pr-daemon/tests/ssu2_relay_target.rs`, `the_opt_in_is_off_by_default_and_refused_without_the_service` |
| G32.11 | the introduction reaches the **target's own** bounded handoff, and the introducer's handoff does not carry it | the same lane file, `the_introduction_reaches_the_targets_own_handoff` |
| G32.12 | the introduction keeps travelling the introducer's handoff while the opt-in is off, and the introducer's own refusal path is unchanged | the same lane file, `the_introduction_keeps_travelling_the_introducer_handoff_without_the_opt_in` |
| G32.13 | the target **answers**: the accept reaches the introducer, the introducer verifies it and forwards it, and the requester correlates it | the same lane file, `the_target_answers_the_introduction_and_punches_the_hole` |
| G32.14 | the target **punches the hole** out of session, and the relay-firewalled fact is recorded with **no** corroborating class | the same lane file, `the_target_answers_the_introduction_and_punches_the_hole` |
| G32.15 | the target **verifies** the introduction: a forged signature, a stale timestamp, an unknown requester and a replay are each refused and counted under their own reason | the same lane file, `the_target_verifies_the_introduction` |
| G32.16 | every refusal is typed and counted by reason, and writes **nothing** into a peer's profile | the same lane file, `every_refusal_is_typed_and_counted_and_writes_nothing` |
| G32.17 | the reads never mutate the store, and the lane's three routers are distinct | the same lane file, `the_reads_never_mutate_the_store`, `the_lanes_routers_are_distinct` |
| G32.18 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and `the_guard_fails_closed_when_*` rows |

Every gate above is **local**. The lane drives three **real** daemon-owned SSU2
routers over real loopback UDP — a requester, an introducer and a target — so
the target half is **earned** rather than asserted: a real introduction is
verified by the transport's own target state machine, a real accept is signed
with the target's own identity key over the introducer-bound preimage and is
verified by the introducer, and a real hole punch is staged out of session and
arrives at the requester. The guard is the authority for the **shape**: that
the owner holds no infrastructure and no tracker, that the answer is built from
validated material only, that the transport's state machines are untouched,
that the introduction is routed to the target's own handoff, and that the hole
punch is staged rather than sessioned.

The division of labour is honest and is recorded here: the lane proves that the
target **answers**, that the exchange **completes** and that the recorded signal
**contradicts**; the guard proves that no second target table exists in the
daemon, that the transport's own model is untouched and that the hole punch
obeys the dial profile. Two limits are recorded rather than hidden: the
introduction is routed to the target's handoff **only while the opt-in is on**
— with the opt-in off, the default, it keeps travelling the introducer's
handoff exactly as before — and the transport's own requester table requires
the accept to be correlated before a hole punch is processed, so the lane holds
one punch aside until the accept is correlated and presents it afterwards. The
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology, and the **production** SSU2 peer-test driver stays
unbuilt.

## 32. The router establishes a session with the peer it reached through the relay (Plan 533)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G33.1 | the owner and the task are the **daemon's** and the mechanics stay in the **runtime**: the runtime issues the token from its own responder table, and the daemon re-implements neither | `crates/i2pr-daemon/tests/ssu2_relay_establishment_boundary.rs`, `the_owner_is_the_daemons_and_the_mechanics_the_runtimes` |
| G33.2 | the accept's token is issued by the runtime's responder table, and the daemon draws **no** token of its own | the same guard file, `the_token_is_issued_by_the_runtimes_responder_table` |
| G33.3 | the token is bound to the **requester's** exact source address, taken from the introduction | the same guard file, `the_token_is_bound_to_the_requesters_source` |
| G33.4 | the establishment is the **ordinary** establishment path: no relay-specific session, no bypass of the responder's verification, and the cached-token path is skipped for the explicit token | the same guard file, `the_establishment_is_the_ordinary_establishment_path` |
| G33.5 | the dial target's keys come from the **validated** store through the transport's strict parser, and unvalidated bytes are never parsed | the same guard file, `the_dial_target_comes_from_the_validated_store` |
| G33.6 | the dial target obeys the **qualification profile**, so the relay establishment cannot widen the router's reach | the same guard file, `the_dial_target_obeys_the_qualification_profile` |
| G33.7 | the deferred punch is **bounded** and re-driven once the accept is correlated, and the transport's wrong-role refusal is the deferral signal rather than a refusal | the same guard file, `the_deferred_punch_is_bounded_and_re_driven` |
| G33.8 | the handoff to the task is **bounded**, and a full handoff returns the material to the owner under a counted reason | the same guard file, `the_handoff_to_the_task_is_bounded` |
| G33.9 | the daemon's `select!` loop never awaits a handshake: the task is spawned under the service's own child scope | the same guard file, `the_tick_never_awaits_a_handshake` |
| G33.10 | **no** configuration key is added: the establishment rides the requester role's own opt-in | the same guard file, `no_configuration_key_is_added` |
| G33.11 | the daemon writes **no** reachability signal of its own | the same guard file, `the_daemon_writes_no_reachability_signal` |
| G33.12 | the transport's relay state machines and its token table are untouched | the same guard file, `the_transports_relay_machines_and_token_table_are_untouched` |
| G33.13 | the requester role stays an explicit opt-in, off by default and refused without the SSU2 service | `crates/i2pr-daemon/tests/ssu2_relay_establishment.rs`, `the_establishment_rides_the_requester_role_and_adds_no_key` |
| G33.14 | the requester **establishes an authenticated session** with the peer it reached, the early punch was **held** and re-driven, and the corroboration count is **unchanged** | the same lane file, `the_requester_establishes_a_session_with_the_peer_it_reached` |
| G33.15 | the accept carries a token the target's **own responder** issued, and the establishment's material names the peer and the endpoint the router was relayed to | the same lane file, `the_accept_carries_a_token_the_targets_own_responder_issued` |
| G33.16 | the token is **one-use** and **source-bound**: a second presentation and a presentation from another address are each refused by the responder and counted | the same lane file, `the_token_is_one_use_and_the_responder_refuses_the_second`, `a_token_presented_from_another_address_is_refused` |
| G33.17 | every refusal is typed and counted by reason, and the reads never mutate the store | the same lane file, `every_refusal_is_typed_and_counted_and_writes_nothing` |
| G33.18 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and `the_guard_fails_closed_when_*` rows |

Every gate above is **local**. The lane drives three **real** daemon-owned SSU2
routers over real loopback UDP — a requester, an introducer and a target — so
the establishment is **earned** rather than asserted: the accept's token is
issued by the target's own responder and consumed by it, the early hole punch
is held and re-driven, and the requester ends the exchange holding an
authenticated session with the peer it was relayed to.

The guard is the authority for the **shape**: that the token is issued by the
runtime's responder table and bound to the requester's source, that the
establishment is the ordinary establishment path, that the dial target's keys
come from the validated store and obey the qualification profile, that the
deferral is bounded and re-driven, that the handoff is bounded and never a
silent drop, that the relay tick never awaits a handshake, that no
configuration key is added, that the daemon writes no reachability signal, and
that the transport's relay machines and token table are untouched.

The delivery stays confined to the **controlled loopback profile**, the
**production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and
the `caps=f` advertisement stay with their owners, and the **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 33. The router builds a tunnel toward the peer it reached through the relay (Plan 534)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G34.1 | the route still selects through the **version-gated** selection, and a named target is gated by the **same** function with its verdict carried faithfully | `crates/i2pr-daemon/tests/relay_session_peer_boundary.rs`, `the_route_selects_through_the_gate_and_a_named_target_passes_the_same_gate` |
| G34.2 | the driver owns **no** task, no timer, no listener and no socket, and the observation table owns none either | the same guard file, `the_driver_owns_no_task_no_timer_no_listener_and_no_socket` |
| G34.3 | the observation table is **bounded**, and every full-table refusal is counted under its own reason | the same guard file, `the_observation_table_is_bounded_and_every_full_table_refusal_is_counted` |
| G34.4 | the material is read from the **validated** store, and unvalidated bytes are never parsed | the same guard file, `the_material_is_read_from_the_validated_store` |
| G34.5 | the peer profile is **not** written for a local condition, and **no** reachability signal is written | the same guard file, `the_peer_profile_is_not_written_and_no_reachability_is_claimed` |
| G34.6 | the build goes through the **existing** coordinator, and **no** second build path exists | the same guard file, `the_build_goes_through_the_existing_coordinator` |
| G34.7 | the observation is **consumed**, it **expires**, and the establishment's own task records it | the same guard file, `the_observation_is_consumed_and_it_expires` |
| G34.8 | **no** configuration key is added, and the table rides the requester role's own opt-in | the same guard file, `no_configuration_key_is_added` |
| G34.9 | the transport's relay state machines and the reachability model are **untouched** | the same guard file, `the_transports_relay_machines_and_the_reachability_model_are_untouched` |
| G34.10 | the route **names** the relayed peer and the build **installs** through the existing coordinator, and the peer's profile carries no corroborating class | `crates/i2pr-daemon/tests/relay_session_peer.rs`, `the_route_names_the_relayed_peer_and_the_build_installs` |
| G34.11 | a named target below the version floor is **refused** and counted, and **no** build is submitted | the same lane file, `a_named_target_below_the_version_floor_is_refused_and_counted` |
| G34.12 | a named target the store does not hold is refused as a **local** condition, never as the peer's missing version | the same lane file, `a_named_target_the_store_does_not_hold_is_refused_as_a_local_condition` |
| G34.13 | the observation **expires**, and the expiry is counted | the same lane file, `the_observation_expires_and_the_expiry_is_counted` |
| G34.14 | the observation table is **bounded**, and a full table is refused under its own reason | the same lane file, `the_observation_table_is_bounded_and_a_full_table_is_refused` |
| G34.15 | every refusal is typed and counted, and the counts reach the operator through the inspection seam | the same lane file, `every_refusal_is_typed_and_counted`, `the_counts_reach_the_operator_through_the_inspection_seam` |
| G34.16 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and `the_guard_fails_closed_when_*` rows |

Every gate above is **local**. The lane drives the real driver, the real
coordinator, the real peer-profile store and the real delivery seam over
**real loopback UDP**, with the controlled responder that answers the short
tunnel build with the peer's **identity** encryption key — the key the
production `peer_static_encryption_key` seam derives — so the build toward
the relayed peer is **earned** rather than asserted: the route names the relayed
peer, the coordinator installs the tunnel, and the peer's profile is left
untouched.

The guard is the authority for the **shape**: that the named target passes the
same gate as a drawn candidate, that the driver owns no task, timer, listener
or socket, that the table is bounded and its refusals counted, that the
material comes from the validated store, that no profile write and no
reachability claim happens, that the build goes through the existing
coordinator, that the observation is consumed and expires, that no
configuration key is added, and that the transport's relay machines and the
reachability model are untouched.

The delivery stays confined to the **controlled loopback profile**, the
**production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and
the `caps=f` advertisement stay with their owners, and the **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 34. The router keeps its own bound address counted (Plan 535)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G35.1 | the rule is **pure**, and its truth table is exactly the stated one: the re-assertion is due once the record has aged past **half** the observation lifetime, and never after | `crates/i2pr-daemon/tests/ssu2_explicit_bind_refresh.rs`, `the_rule_re_asserts_strictly_before_the_record_can_lapse` |
| G35.2 | the re-assertion is due **strictly before** the record can lapse, over a fine grid of lifetimes, and the rule **fails closed** on a fact that was never asserted and on a zero lifetime | the same lane file, the same row |
| G35.3 | a router whose observation lifetime is short **keeps** its own class counted **past** that lifetime, and the transport's own expiry still lapses an observation that is not refreshed | the same lane file, `a_router_keeps_its_own_class_counted_past_the_observation_lifetime` |
| G35.4 | every re-assertion is **counted**, and the counter carries counts only | the same lane file, `the_re_assertions_are_counted_and_the_counter_carries_counts_only` |
| G35.5 | a runtime **without** the opt-in re-asserts **nothing** and records nothing | the same lane file, `a_runtime_without_the_opt_in_re_asserts_nothing` |
| G35.6 | the transport's reachability **model** is **untouched** — its vocabulary, its corroboration classes, both floors, its observation lifetime and its expiry semantics | the same lane file, `the_transports_reachability_model_is_untouched` |
| G35.7 | the re-assertion is gated on the **same** opt-in the recorder is, and the recorder captures the standing fact the re-assertion re-asserts | `crates/i2pr-daemon/tests/ssu2_explicit_bind_refresh_boundary.rs`, `the_re_assertion_is_gated_on_the_same_opt_in` |
| G35.8 | the observation lifetime is read from the tracker's **own policy** and is never restated in the runtime | the same guard file, `the_lifetime_comes_from_the_trackers_policy` |
| G35.9 | the re-assertion rides the runtime's **existing** maintenance pass and adds **no** timer | the same guard file, `the_re_assertion_rides_the_existing_maintenance` |
| G35.10 | the rule re-asserts **strictly before** the record can lapse | the same guard file, `the_rule_re_asserts_before_the_lapse` |
| G35.11 | the re-assertion touches the router's **own** tracker: it writes no peer profile, claims no peer, and records no reachability signal but its own | the same guard file, `the_re_assertion_touches_only_the_routers_own_tracker` |
| G35.12 | the transport's model is **untouched**, and the tracker gains **no** method | the same guard file, `the_transports_model_is_untouched` |
| G35.13 | **no** configuration key is added, in the daemon's surface or in the daemon's mapping | the same guard file, `no_configuration_key_is_added` |
| G35.14 | every re-assertion is **counted**, and the counter carries counts only | the same guard file, `every_re_assertion_is_counted` |
| G35.15 | Plan 530's guard stays **in force**, not merely present | the same guard file, `the_predecessors_guard_stays_in_force` |
| G35.16 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and the `the_guard_fails_closed_on_*` rows |

Every gate above is **local**. The lane drives a **real** runtime over **real**
loopback UDP, with the runtime's own clock read from Tokio's `Instant` and a
paused test clock, so the wait is virtual, deterministic and instant. The
transport's own expiry is the **control** for the end-to-end row: it still
lapses an observation it is not told to refresh, so a class that is still
counted after the lifetime has elapsed can only be counted because the router
re-asserted it.

The guard is the authority for the **shape**: that the re-assertion is gated
on the same opt-in the recorder is, that the recorder captures the standing
fact, that the lifetime is read from the tracker's own policy and never
restated, that the re-assertion rides the existing maintenance and adds no
timer, that the rule re-asserts strictly before the record can lapse, that
the re-assertion touches only the router's own tracker, that the transport's
model and the tracker's public surface are untouched, that no configuration
key is added, and that every re-assertion is counted.

The delivery stays confined to the **controlled loopback profile**, the
**production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and
the `caps=f` advertisement stay with their owners, and the **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 35. The relay target answers with no lock held (Plan 536)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G36.1 | the accept is signed with the router's NetDB lock **free**: the material read releases the guard before it returns, and the probe observes the lock at the moment the accept is signed | `crates/i2pr-daemon/tests/ssu2_relay_target_lock.rs`, `the_answer_is_signed_with_the_netdb_lock_free` |
| G36.2 | the measurement is **not vacuous**: a signer that holds the lock while it signs is observed as holding it, so the probe can tell the two apart | the same lane file, `the_lock_measurement_detects_a_lock_held_across_the_answer` |
| G36.3 | the drain **runs** when the router holds no store, and the introduction is refused with the **typed** reason and counted under its own reason — never skipped | the same lane file, `the_drain_runs_without_a_store_and_counts_the_typed_refusal` |
| G36.4 | a **poisoned** NetDB lock is the same typed refusal: the drain still runs, the refusal is still counted, and nothing is skipped | the same lane file, `a_poisoned_netdb_lock_is_the_same_typed_refusal` |
| G36.5 | the answer is still produced **correctly** when the store is present, and the transport's own replay suppression is unchanged | the same lane file, `the_answer_is_still_produced_correctly_with_a_store` |
| G36.6 | the read **mutates nothing** and writes no peer profile | the same lane file, `the_read_mutates_nothing_and_writes_no_peer_profile` |
| G36.7 | every refusal the drain can reach is **typed** and counted under **its own reason**, and none of them writes into a peer's profile | the same lane file, `every_refusal_is_typed_and_counted_and_writes_nothing` |
| G36.8 | the target's drain is **not** gated on the bootstrap, and it holds no NetDB lock across the answer | `crates/i2pr-daemon/tests/ssu2_relay_target_lock_boundary.rs`, `the_target_drain_is_not_gated_on_the_bootstrap` |
| G36.9 | the production source's read **releases** the lock before it returns, and the answer is produced after the read returns | the same guard file, `the_source_releases_the_lock_before_the_answer` |
| G36.10 | the read is **read-only** and mutates no store state | the same guard file, `the_read_is_read_only` |
| G36.11 | the missing store is a **typed** refusal and it is **counted** under its own reason | the same guard file, `the_missing_store_is_a_typed_and_counted_refusal` |
| G36.12 | the target role's machinery — the transport seam, the signature, the hole punch and the dial profile — is **untouched** | the same guard file, `the_target_roles_machinery_is_untouched` |
| G36.13 | the transport's target table and its refusal order are **untouched** | the same guard file, `the_transports_target_table_is_untouched` |
| G36.14 | **no** configuration key is added, **no** task, timer, listener or socket is added, and the drain rides the **existing** tick | the same guard file, `no_new_surface_and_the_drain_rides_the_existing_tick` |
| G36.15 | Plan 532's lane and guard stay **byte-identical**, and Plan 532's guard still finds the strings it looks for | the same guard file, `the_predecessors_evidence_is_untouched` |
| G36.16 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and the `the_guard_fails_closed_when_*` rows |

Every gate above is **local**. The lane drives a **real** runtime over **real**
loopback UDP, with the router's NetDB held in the **production** source the
composition root uses, so the lock that is measured is the lock that is held in
production. The **control** for the end-to-end row is a second signer that
deliberately holds the lock while it signs: it is observed as holding it, so
the first row can only pass because the read released the guard.

The guard is the authority for the **shape**: that the drain is not gated on
the bootstrap, that the read releases the lock before it returns, that the
read is read-only, that the missing store is typed and counted, that the
target's machinery and the transport's table are untouched, that no new
surface is added and the drain rides the existing tick, and that the
predecessor's evidence is byte-identical.

The delivery stays confined to the **controlled loopback profile**, the
**production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and
the `caps=f` advertisement stay with their owners, and the **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 36. The relay requester asks with no lock held (Plan 537)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G37.1 | the request is signed with the router's NetDB lock **free**: each material read releases the guard before it returns, and the probe observes the lock at the moment the request is signed | `crates/i2pr-daemon/tests/ssu2_relay_requester_lock.rs`, `the_request_is_signed_with_the_netdb_lock_free` |
| G37.2 | the measurement is **not vacuous**: a signer that holds the lock while it signs is observed as holding it, so the probe can tell the two apart | the same lane file, `the_lock_measurement_detects_a_lock_held_across_the_request` |
| G37.3 | the outbound step **runs** when the router holds no store, and the request is refused with the **typed** reason and counted under its own reason — never skipped | the same lane file, `the_outbound_step_runs_without_a_store_and_counts_the_typed_refusal` |
| G37.4 | a **poisoned** NetDB lock is the same typed refusal: the step still runs, the refusal is still counted, and nothing is skipped | the same lane file, `a_poisoned_netdb_lock_is_the_same_typed_refusal` |
| G37.5 | the request is still produced **correctly** when the store is present, and the requester's semantics are unchanged | the same lane file, `the_request_is_still_produced_correctly_with_a_store` |
| G37.6 | the reads **mutate nothing** and write no peer profile | the same lane file, `the_reads_mutate_nothing_and_write_no_peer_profile` |
| G37.7 | every refusal the outbound step can reach is **typed** and counted under **its own reason**, and none of them writes into a peer's profile | the same lane file, `every_refusal_is_typed_and_counted` |
| G37.8 | the outbound step is **not** gated on the bootstrap, and it holds no NetDB lock across the request | `crates/i2pr-daemon/tests/ssu2_relay_requester_lock_boundary.rs`, `the_outbound_step_is_not_gated_on_the_bootstrap` |
| G37.9 | the production source's reads **release** the lock before they return, and the signature and the transport's writes happen after the reads return | the same guard file, `the_source_releases_the_lock_before_the_request` |
| G37.10 | the reads are **read-only** and mutate no store state | the same guard file, `the_reads_are_read_only` |
| G37.11 | the missing store is a **typed** refusal and it is **counted** under its own reason | the same guard file, `the_missing_store_is_a_typed_and_counted_refusal` |
| G37.12 | the requester's machinery — the preimage, the signature, the nonce, the session gate and the runtime's seams — is **untouched** | the same guard file, `the_requesters_machinery_is_untouched` |
| G37.13 | the transport's requester table and its refusal order are **untouched** | the same guard file, `the_transports_requester_table_is_untouched` |
| G37.14 | **no** configuration key is added, **no** task, timer, listener or socket is added, and the outbound step rides the **existing** tick | the same guard file, `no_new_surface_and_the_step_rides_the_existing_tick` |
| G37.15 | Plan 531's and Plan 536's lanes and guards stay **byte-identical**, and Plan 531's guard still finds the strings it looks for | the same guard file, `the_predecessors_evidence_is_untouched` |
| G37.16 | every guard rule has an inverted probe that fires it, and a probe that removes the item it names, so every rule **fails closed** | the same guard file, the `the_guard_reports_*` and the `the_guard_fails_closed_when_*` rows |

Every gate above is **local**. The lane drives a **real** runtime over **real**
loopback UDP, with the router's NetDB held in the **production** source the
composition root uses, so the lock that is measured is the lock that is held in
production. The **control** for the end-to-end row is a second signer that
deliberately holds the lock while it signs: it is observed as holding it, so
the first row can only pass because the read released the guard.

The guard is the authority for the **shape**: that the outbound step is not
gated on the bootstrap, that the reads release the lock before they return,
that the reads are read-only, that the missing store is typed and counted, that
the requester's machinery and the transport's table are untouched, that no new
surface is added and the step rides the existing tick, and that the
predecessors' evidence is byte-identical.

The delivery stays confined to the **controlled loopback profile**, the
**production** SSU2 peer-test driver stays unbuilt, the `B` advertisement and
the `caps=f` advertisement stay with their owners, and the **stock-peer** half
of this surface remains blocked externally on Plan 493's authorized two-host
topology.

## 37. The NetDB's floodfill statistic is accounted (Plan 538)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G38.1 | a **new-key** insert accounts the advertiser, and the reported count is the count the store's **contents** imply | `crates/i2pr-daemon/tests/floodfill_statistic_accounting.rs`, `a_new_key_insert_accounts_the_advertiser` |
| G38.2 | a record that advertises **no** capability accounts nothing | the same lane file, `a_record_without_the_capability_accounts_nothing` |
| G38.3 | an **idempotent** insert leaves the count unchanged | the same lane file, `an_idempotent_insert_leaves_the_count_unchanged` |
| G38.4 | a **conflict** leaves the count unchanged, because the existing record is retained | the same lane file, `a_conflicting_insert_leaves_the_count_unchanged` |
| G38.5 | a **stale** insert leaves the count unchanged | the same lane file, `a_stale_insert_leaves_the_count_unchanged` |
| G38.6 | a **capacity refusal** leaves the count unchanged, because nothing is inserted | the same lane file, `a_capacity_refusal_leaves_the_count_unchanged` |
| G38.7 | a **replacement** that gains the `f` capability accounts the advertiser | the same lane file, `a_replacement_that_gains_the_capability_accounts_the_advertiser` |
| G38.8 | a **replacement** that loses the `f` capability releases the advertiser | the same lane file, `a_replacement_that_loses_the_capability_releases_the_advertiser` |
| G38.9 | a **removal** releases the advertiser, and removing an unknown key changes nothing | the same lane file, `a_removal_releases_the_advertiser` |
| G38.10 | a **prune** that removes several records releases every advertiser it removed | the same lane file, `a_prune_that_removes_several_records_releases_every_advertiser` |
| G38.11 | the count is **exact** for a large population — not a sample, not a bound | the same lane file, `the_count_is_exact_for_a_large_population` |
| G38.12 | the store's **selection** surface is unchanged: `floodfill_advertisers()` yields exactly the advertisers and `iter()` yields every record | the same lane file, `the_selection_surface_is_unchanged` |
| G38.13 | the daemon's bootstrap **reports** the same count, and the state's decision is unchanged | the same lane file, `the_bootstrap_reports_the_same_count` and `the_bootstrap_reaches_the_same_state` |
| G38.14 | the store **maintains** the count and `stats()` walks **no** record map | `crates/i2pr-daemon/tests/floodfill_statistic_accounting_boundary.rs`, `the_store_maintains_the_floodfill_advertiser_count` |
| G38.15 | `insert` accounts the new advertiser and the replacement delta, `remove` releases what it removed, and the arithmetic is **checked** and refuses an impossible adjustment | the same guard file, `the_insert_and_remove_paths_maintain_the_count` and `the_count_never_goes_below_zero` |
| G38.16 | the bootstrap computes the statistics **once** per operation, the bootstrap's and the store's public surfaces are **unchanged**, **no** configuration key or infrastructure is added, `Cargo.toml` and `Cargo.lock` stay **byte-identical**, `router.version` stays `0.9.62`, the inventory advertises **nothing**, and Plan 536's and Plan 537's lanes and guards stay **byte-identical** | the same guard file, `the_bootstrap_computes_the_statistics_once`, `the_bootstrap_public_surface_is_unchanged`, `the_stores_selection_surface_is_unchanged`, `no_new_surface_and_the_manifest_is_unchanged`, `the_advertisement_is_unchanged` and `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane computes the count the store's contents
imply by walking the store's own **iterator**, and never by reading the value
the store reports, so the reported count and the independent count are two
different things that must agree. The gate that says "exact" is a gate about a
**number**, not about a bound.

The guard is the authority for the **shape**: that the store maintains the
count and `stats()` walks no record map, that the mutation paths account it,
that the arithmetic is checked, that the bootstrap computes the statistics once
and the state computation does not read them again, that both public surfaces
are unchanged, that no new surface or infrastructure is added and the manifest
is byte-identical, that nothing is advertised, and that the predecessors'
evidence is byte-identical.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 38. The routing table's population holds no NetDB lock (Plan 539)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G39.1 | the production source reads the router's **advertisers** | `crates/i2pr-daemon/tests/routing_table_population_lock.rs`, `the_source_reads_the_advertisers` |
| G39.2 | the read **releases** the lock before it returns — the lane takes it with `try_lock`, which fails immediately rather than blocking | the same lane file, `the_read_releases_the_lock_before_it_returns` |
| G39.3 | the indexing needs **no** NetDB lock: the returned advertisers index into the table while the bootstrap's lock is held | the same lane file, `the_indexing_needs_no_netdb_lock` |
| G39.4 | an **absent** store is a **typed** refusal, counted under its own reason | the same lane file, `an_absent_store_is_a_typed_refusal` |
| G39.5 | a **poisoned** lock is the same typed refusal | the same lane file, `a_poisoned_lock_is_the_same_typed_refusal` |
| G39.6 | the population is the **same set** the store's own selection yields | the same lane file, `the_population_is_the_same_set` |
| G39.7 | the table still **refuses** a peer whose own record does not advertise `f` | the same lane file, `the_table_refuses_a_peer_that_does_not_advertise_f` |
| G39.8 | the population **mutates nothing** in the store | the same lane file, `the_population_mutates_nothing` |
| G39.9 | the store **is** its own source, so a lane that passes a `&store` still compiles and still passes | the same lane file, `the_store_is_its_own_source` |
| G39.10 | **every** refusal is counted under its own reason, and a successful read counts nothing | the same lane file, `every_refusal_is_counted_under_its_own_reason` |
| G39.11 | the population is read through the **source**, the composition root holds **no** NetDB lock across the indexing, the source returns **owned** material, the absence is typed and counted, the table's signed-evidence rule is **untouched**, the existing surfaces are **unchanged**, **no** configuration key or infrastructure is added, **nothing** is advertised, and the population rides the **existing** tick | `crates/i2pr-daemon/tests/routing_table_population_lock_boundary.rs`, `the_population_is_read_through_the_source`, `the_source_releases_the_lock_before_it_returns`, `the_absence_is_a_typed_and_counted_refusal`, `the_table_still_refuses_a_non_advertiser`, `the_existing_surfaces_are_untouched`, `no_new_surface_and_the_population_rides_the_existing_tick` |
| G39.12 | Plan 536's, Plan 537's and Plan 538's lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane measures the lock with `try_lock`,
which fails **immediately** rather than blocking, so the gate that says
"releases" is a gate about an **observation**, not about a timing. And the
gate that says the indexing needs no NetDB lock is proved by holding that lock
while the indexing runs: the material the read returned is owned, so the
indexing cannot need the lock, and if it did the lane would deadlock rather
than pass.

The guard is the authority for the **shape**: that the population is read
through the source, that the composition root holds no NetDB lock across the
indexing, that the source returns owned material so the guard cannot outlive
the read, that the absence is typed and counted, that the table's
signed-evidence rule is untouched, that the existing surfaces are unchanged,
that no new surface or infrastructure is added and nothing is advertised, and
that the predecessors' evidence is byte-identical.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 39. The NetDB's prune does not walk the population (Plan 540)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G40.1 | the prune removes **exactly** the records the store's own iterator says are stale, and the count matches | `crates/i2pr-daemon/tests/netdb_prune_walk.rs`, `the_prune_removes_exactly_the_stale_set` |
| G40.2 | the prune removes **every** stale record in **one** call, even when the population is far larger than the number of stale records | the same lane file, `the_prune_removes_every_stale_record_in_one_call` |
| G40.3 | the prune removes **nothing** when nothing is stale, and the store's contents are unchanged | the same lane file, `the_prune_removes_nothing_when_nothing_is_stale` |
| G40.4 | the index does not drift: a record that is inserted and then made stale **is** removed | the same lane file, `the_index_does_not_drift_on_an_insert` |
| G40.5 | a record that is **replaced** with a newer publication time is removed at the **new** time and not at the old one | the same lane file, `a_replacement_is_removed_at_its_new_time` |
| G40.6 | a record published in the **future** is never stale | the same lane file, `a_record_published_in_the_future_is_never_stale` |
| G40.7 | a `now` **below** the window removes nothing | the same lane file, `a_now_below_the_window_removes_nothing` |
| G40.8 | the prune releases the record's **bytes** and its **floodfill advertiser** with the record | the same lane file, `the_prune_releases_the_bytes_and_the_advertiser` |
| G40.9 | the store's **statistics** survive the prune, and the store's selection still yields exactly the advertisers | the same lane file, `the_statistics_and_the_selection_survive_the_prune` |
| G40.10 | the prune is **deterministic**: two identical stores prune to the same result | the same lane file, `the_prune_is_deterministic` |
| G40.11 | the store **maintains** the age index on every path that inserts or removes a record, the prune walks the **index** and not the record map, the prune's **signature** and the store's public surfaces are **unchanged**, the daemon's call site and the reconcile's shape are **unchanged**, **no** configuration key or infrastructure is added, and nothing is advertised | `crates/i2pr-daemon/tests/netdb_prune_walk_boundary.rs`, `the_store_maintains_an_age_index`, `the_prune_walks_the_index_and_not_the_record_map`, `the_prune_signature_and_the_surfaces_are_unchanged`, `the_call_site_and_the_reconcile_are_unchanged` and `no_new_key_and_nothing_is_advertised` |
| G40.12 | Plan 507's, Plan 538's and Plan 539's lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane computes the stale set by walking the
store's own **iterator** and never by reading the index, so the lane's
expectation and the store's own bookkeeping are two different things that must
agree. The gates that say "exactly" and "deterministic" are gates about a
**set** and a **number**, not about a bound.

The guard is the authority for the **shape**: that the store maintains the
index on every path that inserts or removes a record, that the prune walks the
index and not the record map, that the prune's signature and the store's
public surfaces are unchanged, that the daemon's call site and the reconcile's
shape are unchanged, that no configuration key or infrastructure is added and
nothing is advertised, and that the predecessors' evidence is byte-identical.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 40. The router's floodfill selection is not narrowed by the group provider's bound (Plan 541)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G41.1 | the selection yields **exactly** the advertisers the store's own iterator says advertise `f`, and the count matches | `crates/i2pr-daemon/tests/floodfill_selection_visibility.rs`, `the_selection_yields_exactly_the_advertisers` |
| G41.2 | the index does not drift: an inserted advertiser is selected | the same lane file, `the_index_does_not_drift_on_an_insert` |
| G41.3 | a replacement that **gains** the capability is selected | the same lane file, `a_replacement_that_gains_the_capability_is_selected` |
| G41.4 | a replacement that **loses** the capability is **not** selected | the same lane file, `a_replacement_that_loses_the_capability_is_not_selected` |
| G41.5 | a removal drops the advertiser from the selection | the same lane file, `a_removal_drops_the_advertiser_from_the_selection` |
| G41.6 | the advertiser snapshot carries the advertisers and **not** the group provider's prefix | the same lane file, `the_snapshot_carries_the_advertisers_and_not_the_prefix` |
| G41.7 | an advertiser **outside** the group provider's prefix is still reachable through the selection and through the snapshot | the same lane file, `an_advertiser_outside_the_prefix_is_still_reachable` |
| G41.8 | the coordinator selects the advertiser it was fed | the same lane file, `the_coordinator_selects_the_advertiser_it_was_fed` |
| G41.9 | the selection's order is unchanged — ascending by router hash | the same lane file, `the_selection_order_is_unchanged` |
| G41.10 | a peer that does not advertise `f` is never selected and never reaches the snapshot | the same lane file, `a_non_advertiser_is_never_selected` |
| G41.11 | the store **maintains** an advertiser index on every path that inserts or removes a record, the selection walks the **index** and **still filters** on the capability, the coordinator's seed and the reconcile's feed carry the **advertisers**, the group provider's bound and the three other consumers are **unchanged**, **no** configuration key or infrastructure is added, and nothing is advertised | `crates/i2pr-daemon/tests/floodfill_selection_visibility_boundary.rs`, `the_store_maintains_an_advertiser_index`, `the_selection_walks_the_index_and_still_filters`, `the_coordinator_is_fed_the_advertisers`, `the_group_providers_bound_is_unchanged` and `no_new_key_and_nothing_is_advertised` |
| G41.12 | Plan 506's, Plan 507's, Plan 538's, Plan 539's and Plan 540's lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane computes the advertiser set
**independently**, by walking the store's own **iterator** and applying the
capability predicate, so the lane's expectation and the store's own bookkeeping
are two different things that must agree. The gates that say "exactly" are
gates about a **set** and a **number**, not about a bound.

The guard is the authority for the **shape**: that the store maintains the
index on every path that inserts or removes a record, that the selection walks
the index and still filters, that the coordinator's seed and the reconcile's
feed carry the advertisers, that the group provider's bound and the three other
consumers are unchanged, that no configuration key or infrastructure is added
and nothing is advertised, and that the predecessors' evidence is
byte-identical.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 41. The NetDB's retention does not depend on the service-tunnel posture (Plan 542)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G42.1 | a store at its record ceiling **refuses** the next peer | `crates/i2pr-daemon/tests/netdb_retention_posture.rs`, `the_store_at_its_quota_refuses_the_next_peer` |
| G42.2 | the step removes **exactly** the stale set, computed independently from the store's own iterator | the same lane file, `the_step_removes_exactly_the_stale_records` |
| G42.3 | the peer the store refused is **accepted** after the step | the same lane file, `the_peer_the_store_refused_is_accepted_after_the_step` |
| G42.4 | a record at the window's boundary **survives** | the same lane file, `a_record_at_the_boundary_survives` |
| G42.5 | the step is **idempotent** | the same lane file, `the_step_is_idempotent` |
| G42.6 | an absent store is `NotApplicable`, never a silent success | the same lane file, `the_step_names_an_absent_store_rather_than_reporting_a_prune` |
| G42.7 | a poisoned lock is `Unavailable` and the store keeps its contents | the same lane file, `a_poisoned_lock_is_counted_and_the_store_keeps_its_contents` |
| G42.8 | the router's own identity is never a victim | the same lane file, `the_routers_own_record_is_never_a_victim` |
| G42.9 | the cadence runs the step and counts what it removed | the same lane file, `the_cadence_runs_the_step_and_counts_it` |
| G42.10 | a cadence period outside the bound is refused | the same lane file, `a_period_outside_the_bound_is_refused` |
| G42.11 | the step has a caller **outside** the reconcile, that caller is **not** behind the routing-table switch, the window has **one** definition, the reconcile is unchanged, the features over the NetDB keep their gates, **no** runtime construct is added, and nothing is advertised | `crates/i2pr-daemon/tests/netdb_retention_posture_boundary.rs`, `the_step_has_a_caller_outside_the_reconcile`, `the_caller_is_not_behind_the_routing_table_switch`, `the_window_has_one_definition`, `the_reconcile_is_unchanged`, `the_features_keep_their_gates` and `nothing_new_runs_and_nothing_is_advertised` |
| G42.12 | Plan 506's, Plan 507's, Plan 538's, Plan 539's, Plan 540's and Plan 541's lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane computes the stale set by walking the
store's own **iterator** and never by reading the age index, so the lane's
expectation and the store's own bookkeeping are two different things that must
agree. Every row drives the **production** step rather than `Bootstrap::prune`
directly: the first draft of the lane called `Bootstrap::prune` in two rows, and
this plan's own negative controls caught it, because a mutation that stopped the
step from pruning at all left those rows passing.

The guard is the authority for **reachability**, which the lane cannot see. Plan
507's lane constructed `PeerReconcile` by hand, which is why the reachability
defect survived it; Plan 542's guard, not its lane, is the authority for the
step's presence in the daemon's graph.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 42. The participation ledger releases an over-used peer (Plan 543)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G43.1 | a pool at the cap is still skipped while its entries are **inside** the window | `crates/i2pr-daemon/tests/participation_release.rs`, `a_peer_inside_the_window_is_still_skipped` |
| G43.2 | the same pool is **selectable again** once the window passes | the same lane file, `a_peer_outside_the_window_is_selectable_again` |
| G43.3 | the pool is **not permanently exhausted**, and it stays available after the release | the same lane file, `the_pool_is_not_permanently_exhausted` |
| G43.4 | the window **restarts** from the instant of the new selection | the same lane file, `a_released_peer_is_recorded_with_the_new_instant` |
| G43.5 | the counter still **saturates** at the cap | the same lane file, `the_counter_still_saturates_at_the_cap` |
| G43.6 | the ledger still respects its **entry bound** | the same lane file, `the_ledger_still_respects_its_entry_bound` |
| G43.7 | the reclaim is **exact** and reports what it released | the same lane file, `the_reclaim_is_exact_and_counts_what_it_released` |
| G43.8 | the ungated selection is unchanged | the same lane file, `the_selection_without_a_ledger_is_unchanged` |
| G43.9 | the ledger's entry carries an instant, `record` stamps it, and eviction releases it with the counter | `crates/i2pr-daemon/tests/participation_release_boundary.rs`, `the_entry_carries_an_instant` |
| G43.10 | the driver **reclaims on the clock it already advances**, and every recording site stamps that clock | the same guard file, `the_driver_reclaims_on_its_clock` |
| G43.11 | the window is **derived** through a `const fn` and is **not restated** | the same guard file, `the_window_is_derived_and_not_restated` |
| G43.12 | the cap, the entry bound and the skip rule are **unchanged** | the same guard file, `the_bounds_and_the_skip_rule_are_unchanged` |
| G43.13 | the selection's other gates are unchanged, and **no** configuration key is added | the same guard file, `the_selection_keeps_its_gates` |
| G43.14 | **no** task, timer, listener or socket is added, and nothing is advertised | the same guard file, `nothing_new_runs_and_nothing_is_advertised` |
| G43.15 | the sixteen predecessor lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane drives the **real** selection through a
**real** ledger and a **real** profile store, and fixes its clock explicitly, so
it never reads the wall clock and never sleeps.

The defect is **permanent exhaustion**, not slowness: raising the cap only moves
the exhaustion later, and shrinking the ledger would evict peers the policy
never intended to release. The release is a check at use time, so it adds no
tick of its own.

The delivery stays confined to the **controlled loopback profile**, and the
**stock-peer** half of this surface remains blocked externally on Plan 493's
authorized two-host topology.

## 43. The router's own RouterInfo reaches a peer out of band (Plan 544)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G44.1 | the exported filename is the hash of the record's **own** contents | `crates/i2pr-daemon/tests/router_info_export.rs`, `the_export_name_is_the_hash_of_its_own_contents` |
| G44.2 | the bytes on disk are the bytes the router **signed**, and they still hash to the file name | the same lane file, `the_exported_bytes_are_the_bytes_the_router_signed` |
| G44.3 | the record round-trips through the peer's **own** cache loader to exactly one inserted entry under its own hash | the same lane file, `the_exported_record_round_trips_through_the_peer_cache_loader` |
| G44.4 | the **same bytes under any other name** are refused, so the name is load-bearing and not advisory | the same lane file, `the_peer_refuses_the_same_record_under_any_other_name` |
| G44.5 | the export never lands in the two directories the router itself loads, and never creates them | the same lane file, `the_export_never_lands_in_the_directories_the_router_itself_loads` |
| G44.6 | the directory is `0700` and the file `0600` | the same lane file, `the_export_is_written_private` |
| G44.7 | an undecodable record is skipped and writes **nothing** | the same lane file, `an_undecodable_record_is_skipped_without_writing_anything` |
| G44.8 | a second publication of the same identity **rewrites the same name**, so the file matches the record in force | the same lane file, `a_second_publication_of_the_same_identity_rewrites_the_same_name` |
| G44.9 | the destination is `export/`, and the helper never names the router's own load path or reaches for the cache seam | `crates/i2pr-daemon/tests/router_info_export_boundary.rs`, `the_export_is_written_to_the_export_directory` |
| G44.10 | the name is the record's hash in **lowercase** hexadecimal, derived from the bytes being written, and the file is named by it | the same guard file, `the_name_is_the_hash_in_lowercase_hex` |
| G44.11 | the private permissions are the only modes the helper uses | the same guard file, `the_export_is_written_private` |
| G44.12 | the helper reads **no** configuration, opens **no** socket, spawns nothing and takes no lock — a bounded synchronous write that creates only its own directory | the same guard file, `the_export_needs_no_configuration_and_opens_no_socket` |
| G44.13 | the inspection publication is unchanged and the helper has exactly **one** production call site | the same guard file, `the_publication_path_is_unchanged` |
| G44.14 | nothing is advertised: `router.version` stays `0.9.62` and the export surface is not advertised | the same guard file, `nothing_is_advertised` |
| G44.15 | `Cargo.toml` and `Cargo.lock` stay **byte-identical** | the same guard file, `the_manifest_and_the_lock_are_unchanged` |
| G44.16 | the six predecessor lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane calls the **production** helper — not a
re-implementation of the naming rule — and hands the resulting file to the
peer's own `ByteCache` and `CacheLoader`, whose `validate_name` accepts exactly
64 lowercase hexadecimal characters. G44.4 is what makes G44.1 and G44.3 more
than a convention: the peer derives its expected key from the name, so a
misnamed record is a silent key mismatch rather than a visible failure.

**What this surface does not settle.** The export is a **lab handoff**. The
router still does not publish to a NetDB it cannot reach; the SSU2 publication
clamp and its reachability gate keep their named owner; the correlated two-way
reply, the peer-initiated session and stock-router admission are not claimed;
and the **stock-peer** half remains blocked externally on Plan 493's authorized
two-host topology.

## 44. The SSU2 pool is not floodfill-only (Plan 545)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G45.1 | a store of plain peers yields **no** floodfill and a **non-empty** peer selection | `crates/i2pr-daemon/tests/peer_pool_fallback.rs`, `a_store_of_plain_peers_yields_no_floodfill_and_a_peer_selection` |
| G45.2 | a floodfill still **wins** when one exists, so the fallback is not a replacement | the same lane file, `a_floodfill_still_wins` |
| G45.3 | both selectors refuse a **below-floor** peer, and count the same number of refusals | the same lane file, `both_selectors_refuse_a_below_floor_peer_with_the_same_reason` |
| G45.4 | `examined == accepted + refused` holds on the peer selection | the same lane file, `the_identity_holds_on_the_peer_selection` |
| G45.5 | the peer selection's order is **nearest-first** by XOR distance | the same lane file, `the_ordering_is_the_same_as_the_floodfill_selection` |
| G45.6 | the peer selection respects the **policy's** ceiling | the same lane file, `the_ceiling_is_the_policy_ceiling` |
| G45.7 | neither selection names the **router's own hash** | the same lane file, `the_router_excludes_itself_from_both_selections` |
| G45.8 | the pool **prefers** floodfills and reaches the fallback **only** when that selection is empty | `crates/i2pr-daemon/tests/peer_pool_fallback_boundary.rs`, `the_pool_prefers_floodfills` |
| G45.9 | the eligibility gate is defined **once** and reached by **both** selectors, and the version rule is applied in one place | the same guard file, `the_gate_is_shared` |
| G45.10 | **both** candidate builders apply the ceiling and order nearest-first; the pool keeps excluding its own hash; the pool's own ceilings do not move | the same guard file, `the_policy_is_unchanged` |
| G45.11 | the peer selection is exported from the crate root | the same guard file, `the_selection_is_exported` |
| G45.12 | **no** configuration key, task, timer, listener or socket is added, nothing is advertised, and `Cargo.toml`/`Cargo.lock` are byte-identical | the same guard file, `nothing_new_and_nothing_advertised` |
| G45.13 | the twenty predecessor lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. The lane proves what the two selections **yield**
and deliberately does not claim the pool's **preference**: that the floodfill
selector is called first and the fallback only when it is empty is G45.8's
claim, and G45.8 does not make the lane's. The negative-control sweep exercises
that division directly — reordering the pool fires the guard while the lane
still passes, because the lane cannot see an ordering it does not exercise.

G45.10 exists because a presence-only check of the ceiling step passes when one
of the two builders loses it. The rule counts **two** applications of the
ceiling and **two** nearest-first orderings, and an inverted probe removes one.

**What this surface does not settle.** The pool is not claimed to reach a public
NetDB, and no capability, version or RouterInfo behaviour is advertised beyond
the tested subset. The two-host result is `i2pr` to `i2pr`; the **stock-peer**
half remains blocked externally on Plan 493's authorized two-host topology.

## 45. The publication interlock is an operator precondition (Plan 546)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G46.1 | the default runtime configuration does **not** publish a bound address | `crates/i2pr-daemon/tests/publication_bound_address.rs`, `the_default_runtime_config_refuses_a_bound_address` |
| G46.2 | loopback is publishable **without** any opt-in, as it always was | the same lane file, `a_loopback_bind_is_publishable_without_the_opt_in` |
| G46.3 | a private bind is **refused** without the opt-in | the same lane file, `a_private_bind_is_refused_without_the_opt_in` |
| G46.4 | a private bind is publishable **with** the opt-in | the same lane file, `a_private_bind_is_publishable_with_the_opt_in` |
| G46.5 | a public bind is publishable with the opt-in, which is what live testing needs | the same lane file, `a_public_bind_is_publishable_with_the_opt_in` |
| G46.6 | an unbound port is never publishable | the same lane file, `an_unbound_port_is_never_publishable` |
| G46.7 | an unspecified bind is never publishable | the same lane file, `an_unspecified_bind_is_never_publishable` |
| G46.8 | the configuration key parses as **off** when absent and is honoured when set | the same lane file, `the_configuration_key_is_off_unless_the_operator_sets_it` |
| G46.9 | the floodfill refuses the address with the same reason when the opt-in is absent | the same lane file, `the_floodfill_refuses_the_address_without_the_opt_in` |
| G46.10 | the floodfill accepts the runtime's material when the operator opted in | the same lane file, `the_floodfill_accepts_the_runtime_material_with_the_opt_in` |
| G46.11 | the opt-in never invents material the runtime did not produce | the same lane file, `the_floodfill_does_not_invent_material_from_the_opt_in` |
| G46.12 | reachability still gates, whatever the operator said about the address | the same lane file, `the_reachability_gate_is_untouched_by_the_opt_in` |
| G46.13 | every other measured signal still gates with the opt-in set | the same lane file, `the_opt_in_changes_nothing_about_the_other_signals` |
| G46.14 | the predicate is the **single** authority and neither site restates the loopback condition | `crates/i2pr-daemon/tests/publication_bound_address_boundary.rs`, `the_predicate_is_one_authority` |
| G46.15 | `publication_material` keeps its reachability and expiry tests | the same guard file, `the_reachability_gates_are_untouched` |
| G46.16 | the default is off in the runtime config, the raw key and the default helper | the same guard file, `the_default_is_off` |
| G46.17 | the floodfill keeps its routability arm and the opt-in is its only bypass | the same guard file, `the_floodfill_keeps_one_authority` |
| G46.18 | the key's own documentation names the NAT precondition | the same guard file, `the_key_documents_the_precondition` |
| G46.19 | the changed items add no runtime construct, nothing is advertised, and the manifest and lock are byte-identical | the same guard file, `nothing_new_runs_and_nothing_is_advertised` |
| G46.20 | the four predecessor lanes and guards stay byte-identical | the same guard file, `the_predecessors_evidence_is_untouched` |

Every gate above is **local**. G46.14 and G46.17 are the two that keep the
relaxation from becoming a blanket one: one authority for "may this address be
published", and one bypass that an operator's own key controls.

**What this surface does not settle.** Nothing here proves that a published
address is reachable. `Reachable` from a configured bind means the socket is
bound to that address, which is the right fact on a lab LAN or a
directly-connected public host and the wrong fact behind NAT. Live testing from
behind NAT therefore stays blocked until a peer test's verdict reaches the
runtime's reachability, which is named as the successor rather than claimed
here. The floodfill's serving behaviour against stock peers remains Plan 493's
question, and the **stock-peer** half of every surface above is still blocked
on that plan's authorized topology.

## 46. The peer test lives beside the transport it measures (Plan 547)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G47.1 | the opt-in is **off** by default, and a router with it off owns no peer test at all | `crates/i2pr-daemon/tests/ssu2_only_reachability.rs`, `the_opt_in_is_off_by_default_and_the_owner_then_does_not_exist` |
| G47.2 | two corroboration classes are **not** enough, and the router refuses to publish before it corroborates itself | the same lane file, `a_completed_exchange_makes_the_bound_address_publishable` |
| G47.3 | a completed exchange turns the router's **own** publication from refused to accepted | the same lane file, `a_completed_exchange_makes_the_bound_address_publishable` |
| G47.4 | the responder records **nothing** about itself and still refuses to publish | the same lane file, `a_completed_exchange_makes_the_bound_address_publishable` |
| G47.5 | a router with the opt-in off answers **nobody** and records no corroboration | the same lane file, `a_router_with_the_opt_in_off_answers_nobody` |
| G47.6 | a **contradiction** vetoes the publication, because a corroboration that can only say yes is an assertion with extra steps | the same lane file, `a_contradiction_vetoes_the_publication` |
| G47.7 | a dual-transport record re-dates and installs through the scoped form | the same lane file, `a_dual_transport_record_re_dates_and_installs` |
| G47.8 | a record whose NTCP2 address names a **different** endpoint is still refused | the same lane file, `a_record_whose_ntcp2_address_names_another_endpoint_is_still_refused` |
| G47.9 | there is exactly **one** owner and exactly **one** consumer, and the destination-group product owns none | `crates/i2pr-daemon/tests/ssu2_only_reachability_boundary.rs`, `the_owner_lives_in_one_place` |
| G47.10 | the default posture is unchanged: the opt-in is still off, still refused without the SSU2 service, and the owner does not depend on the destination-group posture | the same guard file, `the_default_posture_is_unchanged` |
| G47.11 | the install gate keeps its meaning: the endpoint is **supplied**, the plain form still requires a record with no NTCP2 address, and the scoped form still compares the record's address with the endpoint | the same guard file, `the_install_gate_keeps_its_meaning` |
| G47.12 | the daemon never writes reachability of its own and names no address family | the same guard file, `the_daemon_never_writes_reachability` |
| G47.13 | nothing new runs, nothing is advertised, and the manifest and lock are byte-identical | the same guard file, `nothing_new_runs_and_nothing_is_advertised` |
| G47.14 | the six predecessor lanes and guards stay **byte-identical** | the same guard file, `the_predecessors_evidence_is_untouched` |
| G47.15 | Plan 521's own guard still holds against the owner's **new** home, and now fails **closed** on an absent definition | `crates/i2pr-daemon/tests/peer_test_role_boundary.rs`, all thirty-two rules |

G47.9 and G47.10 are the two that keep the move honest: an owner that is
built from the destination-group posture, or a second consumer that answers
the same probe twice, would both look like a working router from the outside.

G47.11 is the one that keeps the install gate a gate: the plumbing supplies
the endpoint, it does not skip the comparison.

**What this surface does not settle.** Nothing here proves that a published
address is reachable from the public Internet, and nothing here changes the
floodfill's serving behaviour against stock peers — Plan 493 owns that. The
contradiction the lane proves is the runtime's own typed contradiction route;
whether a **production** caller reaches it is a separate question, and
`note_observed_external_address` still has none.

## 47. A validated path is re-proved while the session lives (Plan 549)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G48.1 | a **live** session, over real loopback UDP, issues a PathChallenge and counts the re-validation when the peer answers | `crates/i2pr-runtime/tests/ssu2_path_revalidation.rs`, `a_live_session_re_proves_its_path_without_migrating` |
| G48.2 | re-proving the path in use is **not** a migration: the migration counter stays at zero | the same lane file, `a_live_session_re_proves_its_path_without_migrating` |
| G48.3 | with the cadence out of reach the probe **never** fires, so the lane cannot pass on traffic it did not cause | the same lane file, `an_out_of_reach_cadence_never_re_proves_the_path` |
| G48.4 | three classes hold `Reachable` across **two** observation lifetimes only when the path class is re-recorded, and fall to the floor without it | the same lane file, `the_path_class_is_what_holds_reachable_past_two_lifetimes` |
| G48.5 | the reachability **model** is untouched: the floor stays at two, the contradiction floor at one, and `ValidatedPath` still maps to class 2 | `crates/i2pr-daemon/tests/ssu2_path_revalidation_boundary.rs`, `the_model_is_untouched` |
| G48.6 | a re-validation **cannot** migrate: the outcome is distinct and the validated endpoint is assigned on exactly one path | the same guard file, `a_revalidation_cannot_migrate` |
| G48.7 | **one observation records one class** — the recorder names `ValidatedPath` and nothing else | the same guard file, `one_observation_records_one_class` |
| G48.8 | the **daemon** records no reachability signal of its own | the same guard file, `the_daemon_records_no_signal` |
| G48.9 | the probe is **bounded**: a named ceiling that is enforced, one session per pass, no task and no listener | the same guard file, `the_probe_is_bounded` |
| G48.10 | the cadence is a **scheduler deadline**, so an idle session still wakes to prove itself | the same guard file, `the_cadence_is_a_deadline` |

G48.2 and G48.6 are the two that keep the fix from becoming a different fix: a
re-validation that migrated would re-run per-IP and per-subnet accounting
against an unchanged address and would blur the one distinction the path module
exists to make.

G48.3 is the one that makes the lane non-vacuous. A lane that only asserts
"some counter moved" passes on traffic the runtime would have produced anyway;
the control arm pins the counter to **zero** when the cadence cannot be
reached.

G48.10 is the one that would have made the plan look finished while doing
nothing. `drive_timeouts_locked` is reached both from the loop's `notify` arm
and from its deadline arm, so a cadence that never enters the `sleep_for`
computation leaves an idle session asleep past its own probe — the exact
dependency this plan removes.

**What was not settled within this surface's scope.** Class 1
(`AuthenticatedPeerObservedExternalAddress`) still had no steady-state
producer when Plan 549 closed; Plan 550 below adds the in-band peer-test
producer. Nothing here is a public-network reachability claim, and nothing
here qualifies the floodfill's serving path against stock peers — Plan 493
owns that.

## 48. The SSU2 in-band three-party peer test runs in production (Plan 550)

| Gate | What it proves | Evidence |
| --- | --- | --- |
| G49.1 | the production peer-test APIs refuse operation when the existing opt-in is off by default | `crates/i2pr-daemon/tests/ssu2_three_party_peer_test.rs`, `the_operator_gate_refuses_every_production_call_when_off` |
| G49.2 | a completed confirmation records both existing facts: class 3 for the round trip and class 1 for the observed address, for exactly two supporting classes | the same lane, `one_exchange_records_both_facts_of_a_completed_test` |
| G49.3 | a contradicting observation records no supporting corroboration and does not confirm reachability | the same lane, `a_contradicting_observation_is_the_firewalled_fact` |
| G49.4 | three distinct runtime services complete an exchange across real loopback UDP; Bob relays, Charlie answers, and only Alice records the two classes | `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_mesh.rs`, `three_routers_complete_one_exchange_over_udp` |
| G49.5 | the ten structural invariants hold, and each rule reports its own violation under a mutation | `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_boundary.rs`, `tree_satisfies_every_rule` plus ten inverted probes |
| G49.6 | on three hosts over a real LAN, the floodfill host's own exchange confirms direct reachability and its supporting class count reaches four — and the role still withdraws with `[AddressUnqualified, ReachabilityUnconfirmed]`, which is the publication-material path and not class 1's absence | `plans/closure/network-participation/550-status.md`: 12 of 13 attempts `outcome="direct_reachability_confirmed"`, `supporting_classes=4`, 19 withdrawals over 95 minutes |

The two classes place one completed exchange at `CandidateReachable`, the
existing corroboration floor. The exchange does not provide the third
supporting class required for `Reachable` or by itself authorize publication.
A contradiction is not a supporting class; an inconclusive or rejected result
records nothing. The operator key, wire messages, class map, floor and
observation lifetime are unchanged, and Plan 521's separate I2NP peer test
remains available for a router with only one peer.

The daemon driver is tick-owned and adds no task, timer, listener or socket;
the runtime authenticates and bounds inbound handoff before the daemon assigns
roles. Bob is chosen from live-session peers; Charlie is a distinct live-session
peer whose out-of-session target and verification key are resolved from a
validated NetDB record, never an inferred endpoint. This gate does not claim a
stock-peer result, public-network reachability or production readiness.

**Guard.** `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_boundary.rs`
carries this plan's ten structural rules, one per §4 invariant, each with an
inverted probe and a `tree_satisfies_every_rule` pass over the real tree: one
production owner; the two existing recorders in class-3-then-class-1 order; the
five signals, the classes 0..=4 and the floor of 2 unchanged; no reachability
write, signal, state or policy in the driver; `&Ssu2RuntimeService` as the only
runtime authority the driver holds; all five typed outcomes with
`Inconclusive`/`Rejected` as a no-record arm; helpers and signing keys from
validated `RouterInfo` records; admission before the out-of-session parser; one
caller-supplied signer; no task, socket or timer and one `drive` call; and an
unadvertised, unexpanded surface. Plan 521's `peer_test_role_boundary.rs`
remains its own guard for the separate I2NP peer test and is not substituted
here.

## The address-scope envelope: four permissions, four keys (Plans 557, 558, 546, 560)

This section replaces the placeholder note that pointed at "a plan-of-record"
for the two qualification-profile enums. The plans exist and two of them have
closed.

| Permission | NTCP2 key | SSU2 key | Refused when | Closure |
| --- | --- | --- | --- | --- |
| `bind` | `[transport.ntcp2] public_bind` | `[ssu2] public_bind` | the profile is not `controlled_loopback`, or the literal is loopback / unspecified / multicast / broadcast / IPv4-mapped | 557 |
| `dial` | `[transport.ntcp2] public_dial` | `[ssu2] public_dial` | the profile is not `controlled_loopback`, or the literal is not globally routable unicast | 557 |
| `publish` | `[transport.ntcp2] publish_bound_address` | `[ssu2] publish_bound_address` | disabled, a non-controlled profile, or the fn is not confirmed reachable | 558 / 546 |
| `advertise` | — | — | no key exists; a capability claim needs a verified evidence record | 560 |

Three rules hold the envelope together, and each has a guard:

1. **Granting one permission never widens another.** The NTCP2 activation gate
   reads neither `publish_bound_address` nor `advertise`; the bind selector reads
   no dial key; the dial selector reads no bind key
   (`crates/i2pr-daemon/tests/transport_address_scope_boundary.rs`).
2. **The private-LAN profiles are neither deprecated nor widened.** Both operator
   keys are refused on `private_lan_qualification` with a field-specific reason,
   and the profile's own RFC1918 admission sets are asserted unchanged.
3. **The defaults grant nothing.** All four default functions return `false`, and
   a guard asserts it from the source, with an inverted probe per default.

What the envelope does **not** do is publish an address or claim a capability.
On the authorized private LAN every advertisement is refused by design, and a
published NTCP2 address does not move an interoperability row: the rows stay
`not claimed` until a stock peer selects this router.

### The lab store exchange (Plan 561)

The envelope grants four permissions. One thing an authorized lab needs is **not**
a permission: a peer to publish to, and a receiver that will answer. No lab node
can be a floodfill, because `is_publicly_routable_host`
(`crates/i2pr-daemon/src/floodfill.rs`) refuses `is_private()` and the
capability letter is evidence-gated by Plan 560 — so a lab publication has no
target and a lab store has no acceptor.

`[floodfill] lab_peers` (authority:
`docs/adr/0044-lab-scoped-store-exchange.md`) is a closed, operator-named set of
at most **four** lower-case hex router hashes. It is refused on every profile but
`private_lan_qualification`, and it is refused unless `[floodfill] enabled` is
true: a set that names receivers must be able to be one, or the exchange is
one-way by construction.

| Half | Admission | Refused when |
| --- | --- | --- |
| sender | a listed peer is a publication-target **fallback**, consulted only when the version-gated floodfill selection is empty | the network supplied a target — a real floodfill always wins |
| receiver | a listed **direct** peer's **RouterInfo** store, while the role is `Disabled` | any other ingress, any LeaseSet type, any lookup |

It grants nothing. There is no `caps` letter, no `router.version` change, no
`specs/support.toml` movement, and `is_publicly_routable_host` still refuses
`is_private` — lowering it was **rejected on the record** rather than relaxed,
because that would make a private address floodfill-eligible for every peer, which
is a capability claim by another name. A lab confirmation is **not** advertisement
evidence: ADR 0043's evidence rows must name a reference family and a lab peer is
not one, so this gate moves **R2-LAN** from unreachable to measurable and cannot
move **R3**.

Guard: `crates/i2pr-daemon/tests/lab_store_exchange_boundary.rs` — seven rules,
each with an inverted probe, plus the predecessors' byte-identity. Lane:
`crates/i2pr-daemon/tests/lab_store_exchange.rs`.

## 49. Truthful SSU2 capability publication (Plan 614)

Plan 614 makes the SSU2 `B` and `C` capability letters the router publishes
come only from runtime live state, using the stock `[4, 6, B, C]` alphabet
without imposing a family-first order on peers.

| Gate | Question | How it is answered |
|---|---|---|
| G49.1 | Is `B` runtime-authored and eligible only while live? | `Ssu2RuntimeService::live_capabilities(family)` sets `peer_test` only while the runtime is running, the existing `peer_test` opt-in is enabled, and a usable socket for that family is bound (non-unspecified, non-zero port, matching family, valid endpoint); shutdown, unbound, unspecified and port-zero states report false. Configuration alone is not eligibility. |
| G49.2 | Does `C` stay live-role-only and direct-form-only? | `capability_string` adds `C` only while `introducer_service_enabled()` is true; the introducer-only form uses `introducer_capability_string`, which can produce only `4`/`4B`/`6`/`6B` and never carries `C`. |
| G49.3 | Does composition cover the intended strings and never manufacture letters? | Direct publication composes `4`/`4B`/`4C`/`4BC` and `6`/`6B`/`6C`/`6BC`; observed direct publication emits optional `B`/`C`/`BC` or omits `caps`; the operator-bind published branch reads the runtime seam (pre-bind `NONE` gives the family digit), and the unpublished branch emits the bind family only. The old unconditional `B` is gone. |
| G49.4 | Are stale `B`/`C` refusals typed, counted and prioritised? | The install gate refuses stale `C` with `StaleIntroducerRole` before stale `B` with `StalePeerTestCapability`, increments `install_refused_stale_introducer_role`/`install_refused_stale_peer_test`, leaves the installed record untouched, and never counts shutdown as a stale refusal. |
| G49.5 | Are the three netdb rules stock-aware and exclusive? | Local qualifiers accept direct absent/`B`/family-optional and any unique order with no `C`; role-bearing requires `C` with optional `B`/family digits covering the host; introducer-only requires a family digit with optional `B` and never `C`. Duplicates, explicit empty, unknown/`f`/`R`/class letters and family/host mismatches are refused. Remote `Ssu2Capabilities::parse` stays stock-permissive. |
| G49.6 | Is the Plan 495 predicate truthful and conservative? | The script strictly parses the stock alphabet in any order, takes the host family when family digits are absent, skips `C`-bearing rows for reachability, keeps `B`-less and below-0.9.62 rows unsatisfied, refuses malformed/duplicate/unknown/family-mismatched caps, and leaves the peer-selection verdict and version floor unchanged. |
| G49.7 | Is the work bounded and unadvertised? | No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe`; no live window opened for Plan 614; `caps=f` stays refused, `specs/support.toml` keeps zero advertised entries and `router.version` stays `0.9.62`. |

*Gates:* `crates/i2pr-netdb/src/floodfill_role.rs`
(`direct_ssu2_qualifier_accepts_stock_shapes_and_refuses_invalid_caps`,
`relay_role_ssu2_qualifier_is_c_only_and_family_covered_any_order`,
`introducer_only_ssu2_qualifier_requires_family_optional_b_and_no_c`),
`crates/i2pr-runtime/src/ssu2_runtime.rs`
(`capability_string_covers_the_stock_alphabet_and_unknown_family`,
`live_capabilities_require_enabled_usable_bound_family_and_running_runtime`,
`direct_publication_material_composes_truthful_caps_and_role_flag`,
`observed_publication_material_uses_stock_optional_caps_from_live_seam`,
`install_gate_refuses_stale_b_and_c_with_typed_counters`,
`introducer_publication_material_composes_optional_b_and_never_c`,
`install_gate_enforces_local_stock_caps_and_hostless_family`),
`crates/i2pr-daemon/src/router_i2np.rs`
(`operator_bind_caps_follow_live_seam_and_never_manufacture_b_or_c`,
`public_dual_record_composes_truthful_caps_from_live_seam`),
`crates/i2pr-daemon/tests/ssu2_introducer_advertisement.rs`,
`crates/i2pr-daemon/tests/ssu2_introducer_advertisement_boundary.rs`,
`crates/i2pr-daemon/tests/router_info_publication_address.rs`,
`crates/i2pr-daemon/tests/router_info_publication_address_boundary.rs`,
`crates/i2pr-daemon/tests/ssu2_introducer_publication_boundary.rs`, and
`scripts/plan495-peer-eligibility.py --self-test`.

