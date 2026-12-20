# ADR 0052 — Direct exploratory DatabaseLookup for RouterInfo and Exploratory

**Status:** Accepted (2026-12-18). **Implementation status:** Plan 615 implemented the typed direct `DatabaseLookup` builder, reply-tunnel default, narrow eligibility and bounded rotation, and closed passed at `passed-direct-exploratory-database-lookup-and-peer-rotation` (`plans/closure/network-participation/615-status.md`) with deterministic and loopback proof only. Plan 617 then ran one bounded public-trial window: the Plan 589 integration gate opened at 2026-12-20T05:41:56Z and 31 in-budget exploratory `DatabaseLookup` messages were sent, but Plan 617 closed blocked at `blocked-page-not-retrieved` (`plans/closure/network-participation/617-status.md`) because the in-process trial destination's own build deliveries were rejected and no indexer lookup or page fetch opened. No live claim is made by Plan 615. **Authorizes:** Plan 615, and Plan 617 only after Plan 615 closes passed. **Reconciles without rewriting:** Plan 102's closed amendment (`plans/closure/netdb/102-amendment-status.md`) and Plan 513's closure (`plans/closure/network-participation/513-status.md`). **Related:** ADR 0043, ADR 0049, ADR 0050, Plans 509, 514, 526, 589, 597, 604, 612, 615, 617.

## Context

i2pr refuses any outbound exploratory lookup without an inbound exploratory reply path. Plan 102's closed amendment records that a standards-conformant live `RouterInfo` lookup depends on usable exploratory tunnels and that a direct `DatabaseLookup` substitution remains forbidden; Plan 513's closure records the direct path as refused and i2pd's type-2 exploration downgrade as not implemented. Plan 587 then stopped at the Plan 589 early stop with 86 `no-reply-path` refusals and zero exploratory lookups sent.

The pinned references take a different route. Java 2.13.0 `IterativeSearchJob` sends a direct `RouterInfo` lookup (`from = router hash`, no reply tunnel) on a live established session and does not require the absence of a reply path; `SearchJob` sends a direct exploration with wire type 3. i2pd `NetDbRequests` sends direct lookups with no delivery flag and reply tunnel id `0`, but passes `exploratory = false`, downgrading direct exploration to type 2. The wire fields of a direct lookup are the same in both references; only the trigger and the exploration type differ.

The tree's existing direct-send guard rejects any direct fallback in outbound-tunnel delivery. A forward policy is needed that permits one narrow direct form without reopening the closed records or weakening that guard.

## Decision

**D1 — Reply-tunnel default; narrow forward policy reconciled with the closed records.** Plan 102's amendment closure and Plan 513's closure stand as historical records and are not rewritten or reopened. For future code, whenever an inbound exploratory reply path exists from the caller or the existing provider, the lookup keeps using the existing outbound exploratory tunnel and reply tunnel. Direct mode is a fallback only when no such reply path exists. That no-reply-path trigger is i2pr's **stricter local policy**: stock Java also permits direct `RouterInfo` on an established session that has a reply path, and i2pr does not claim that broader trigger.

**D2 — Stock direct wire shape, exactly consumed.** A direct `DatabaseLookup` carries `from = self` (the router's own router hash), `delivery_flag = false`, `reply_tunnel_id = None`, `ReplyEncryption::None` and no reply tunnel. It has no placeholder gateway, no invented tunnel id and no extra field. `RouterInfo` stays wire type `2` and `Exploratory` stays wire type `3`; i2pd's type-2 downgrade of an exploration is refused. The builder exact-consumes and returns typed errors for a missing or non-self `from`, a true delivery flag, a reply tunnel id, non-`None` reply encryption, an oversized or duplicate excluded list and an unsupported kind.

**D3 — Direct eligibility is narrow.** Direct mode is used only under i2pr's no-inbound-reply-path policy, only for `LookupKind::RouterInfo` and `LookupKind::Exploratory`, only when the selected peer has a live established direct session, and only when the existing target/version and validated-`RouterInfo` constraints hold. `LeaseSet2`, `EncryptedLeaseSet2` and client lookups stay reply-tunnel-only with no direct peer fallback. No new synchronous dial, socket or transport task is opened to enable a direct lookup, and no reply path is created.

**D4 — Bounded rotation through the existing engine.** One active lookup and the existing total deadline govern rotation. Failed, unanswered, timed-out, cancelled or no-session direct attempts release their active entry and may rotate only to another eligible candidate. Already-tried peers are deduplicated in `excluded_peers` and held within `LOOKUP_EXCLUDED_PEER_BUDGET = 256`; exact `256` is allowed and `257` is a typed refusal. Plan 514's closest-floodfill selection and Plan 509's version gate are preserved; no unbounded retry, new timer, task or thread is added.

**D5 — Correlation and validation through the existing engine.** A direct reply is accepted only when it matches the active direct lookup's kind and target and passes the existing lookup engine's validation before any store or reachability change. Stale, unsolicited, wrong-target, wrong-kind, malformed, post-cancel and post-shutdown replies are counted or ignored and never mutate state. A direct reply grants no reachability and no peer-test capability.

**D6 — Guard updated, not weakened.** The direct-send boundary guard is extended to permit only this ADR-approved direct typed lookup and still refuses an outbound-tunnel fallback, any direct `LeaseSet2`/client send and any direct send without the ADR predicate. The reply-tunnel default, Plan 597's shutdown rule and ADR 0050's `R` gate remain in force.

**D7 — No new machinery or advertisement.** No new tunnel, crypto primitive, dependency, configuration key, `unsafe` code, task, timer or thread. `router.version` stays `0.9.62`, `caps=f` stays refused and support-surface advertisement stays zero. Plan 615 opens no public live window; Plan 617 owns the public trial after this ADR and Plan 615's closure.

## Consequences

- Plan 615 adds a typed direct builder beside the existing reply-path builder, wires the ADR predicate into the NetDB seam/participation choice, and reuses the existing engine for rotation, correlation and validation.
- A no-reply-path `RouterInfo`/`Exploratory` lookup can proceed on a live established session; a LeaseSet or a no-session request remains a typed counted refusal.
- The historical closures stay accurate for their dates; the forward policy is recorded here rather than by editing them.
- Deterministic and loopback tests are the plan evidence; no public live claim is made by Plan 615.

## Alternatives considered

- **Reopen Plan 102's amendment closure or Plan 513's closure.** Rejected: closure records are historical and are not rewritten; the reconciliation belongs in this forward ADR.
- **Use direct lookups whenever an established session exists, as stock Java does.** Rejected for now as broader than i2pr's conservative local policy; reply tunnels remain the default whenever a path exists.
- **Copy i2pd's type-2 downgrade of direct exploration.** Rejected: direct `Exploratory` stays type `3`.

## What would falsify this decision

A direct lookup is used when a reply path exists under i2pr's policy; a LeaseSet or client lookup takes a direct path; direct mode opens a dial or socket; a direct exploration is downgraded to type 2; a direct reply is stored without matching validation; `excluded_peers` exceeds 256; or a direct reply grants reachability.

## Review trail

Written with Plan 615 on 2026-12-18. Decision owner: repository maintainer; accepted as part of the user-authorized implementation of Plans 613–617. Implementation status: Plan 615 implemented the typed direct builder, reply-tunnel default, narrow eligibility and bounded rotation, and closed passed at `passed-direct-exploratory-database-lookup-and-peer-rotation`; evidence is deterministic/loopback only.
