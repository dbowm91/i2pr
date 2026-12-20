# Plan 615 — direct exploratory DatabaseLookup and peer rotation

**Status:** passed. Closure: `plans/closure/network-participation/615-status.md`. ADR: `docs/adr/0052-direct-exploratory-database-lookup.md`. **Predecessor:** none; blocked Plan 612 (peer-test send) is not reopened, and Plan 513's live discovery spine and Plan 102's amendment are authoritative references, not predecessors. **Successor:** Plan 617 (public indexer-page trial), unblocked by this plan's accepted ADR and passed closure. Plans 613, 614 and 616 are independent and not prerequisites.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-18.
**Depends on:** an accepted ADR from this plan is a hard prerequisite; no direct-lookup production implementation starts before it. The ADR must reconcile a forward direct-lookup policy with Plan 102's closed authority amendment and Plan 513's closure without rewriting either. Plan 514's closest-floodfill request, Plan 509's lookup-target version gate, Plan 526's role state, Plan 589's six-fact gate, Plan 604's classed install and ADR 0050 `R` gate, Plan 612's checked send and Plan 597's shutdown admission remain unchanged. This plan does not create or supply a reply path; its direct lookup avoids the no-reply-path refusal for `RouterInfo`/`Exploratory` only.
**Posture:** Public I2P discovery only. One process at a time on the existing public-trial identity; no second router, reference router or fixture as evidence. No new task, timer, socket, tunnel, crypto primitive, dependency, configuration key or `unsafe` code. No `caps=f`, no support-surface advertisement and no `router.version` change. No new live public gate is required or claimed; Plan 617 owns the public live trial.

## 1. Objective

When the router has **no inbound exploratory reply path**, make it able to send a **stock-shaped direct typed `DatabaseLookup`** for two lookup kinds only — `RouterInfo` and `Exploratory` — instead of refusing every such lookup. The no-reply-path trigger is i2pr's conservative local policy: stock Java also uses a direct `RouterInfo` lookup on an established session when a reply path exists. The change must:

1. **Keep the reply-tunnel path the default.** Whenever an inbound exploratory reply path exists (caller-supplied or from the existing provider), keep using the existing outbound exploratory tunnel and reply tunnel. Direct mode is a fallback only after the ADR accepts it and only when no such reply path exists; this is i2pr's stricter local policy, not stock Java's established-session trigger.
2. **Use the stock direct lookup shape.** A direct `DatabaseLookup` carries `from=self` (the router's own router hash), `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None` and no reply tunnel. It has no placeholder gateway, no invented tunnel id, no extra field and no version change. `RouterInfo` stays wire type `2` and `Exploratory` stays wire type `3`; do not copy i2pd's type-2 downgrade of an exploration.
3. **Restrict direct mode to `RouterInfo` and `Exploratory`.** LeaseSet2, EncryptedLeaseSet2 and client lookups stay reply-tunnel-only and never take a direct peer fallback. A direct request is also bounded by the ADR's eligibility rule: no inbound reply path (i2pr's local conservative policy), a live established direct session to the selected peer, and no new synchronous dial or socket. Stock Java's direct `RouterInfo` trigger is an established session regardless of reply path; the ADR must document that i2pr is stricter.
4. **Rotate candidates within a fixed budget.** A failed or unanswered direct attempt may rotate to another eligible candidate through the existing lookup engine; the already-tried peers are deduplicated in `excluded_peers` and held within `LOOKUP_EXCLUDED_PEER_BUDGET = 256`. Exact capacity is allowed and capacity plus one is a typed refusal. One active lookup and the existing total deadline govern rotation; no unbounded retry and no new timer or task is added.
5. **Correlate and validate direct replies through the existing engine.** A direct reply is accepted only for the active direct lookup's kind and target, validated by the existing lookup engine before any store or reachability change, and counted/ignored when stale, unsolicited, wrong-target or post-cancellation. No reply-path-shaped success is invented for a direct reply.

## 2. Why ready

This plan is registered but **not ready for implementation** until the ADR below is accepted. The blocker is a policy conflict, not a missing primitive: the current tree deliberately refuses direct lookup, and Plan 102's closed amendment and Plan 513's closure record that refusal. The ADR must decide the following before any code lands:

1. **Forward policy versus closed authority.** Plan 102's closed amendment records that a standards-conformant live `RouterInfo` lookup depends on usable inbound/outbound exploratory tunnels and that a direct NTCP2 `DatabaseLookup` substitution remains forbidden (`plans/closure/netdb/102-amendment-status.md:13,37–39`). Plan 513's closure records the direct RouterInfo path as refused and says i2pd's direct type-2 downgrade is not implemented (`plans/closure/network-participation/513-status.md:19–24,93–99,545–556`). The ADR must reconcile a forward direct-lookup policy with those closures: name the narrow `RouterInfo`/`Exploratory` no-reply-path case, preserve the old closures as historical facts, and state that reply-tunnel use remains the default. It must not rewrite or reopen Plan 102 or Plan 513.
2. **Direct fields and reply semantics.** The pinned references differ in their direct forms but agree on the essential shape: i2pd `libi2pd/I2NPProtocol.cpp:144–185` emits no delivery flag and no reply tunnel when `replyTunnelID=0`, `libi2pd/NetDb.cpp:513,521` passes `ourIdent` and `0`, and `libi2pd/NetDbRequests.cpp:42–57,473,500` uses it on a direct session (i2pd's direct exploratory call passes `exploratory=false`, a type-2 downgrade this plan refuses); Java `IterativeSearchJob.java:413–475` uses `from=ctx.routerHash()` with no reply tunnel only for a non-LeaseSet known RouterInfo on an established session, while `SearchJob.java:499` passes a null tunnel and `ctx.routerHash()` for direct exploration with wire type `EXPL` (3), and a LeaseSet still requires a client reply tunnel. Java's direct `RouterInfo` path does not depend on reply-path availability; i2pr's no-reply-path predicate is stricter local policy. The ADR must pin `from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None`, how a direct reply is correlated and validated, and why no reply tunnel is claimed.
3. **Eligibility and refusal when direct is impossible.** The ADR must pin that direct mode is used only under i2pr's conservative no-inbound-reply-path policy, only for `RouterInfo`/`Exploratory`, and only when the ADR's direct-delivery eligibility holds (a live established direct session to the selected peer and the `RouterInfo` known-record/version constraints the references require). The ADR must state explicitly that stock Java also permits direct `RouterInfo` lookup with a reply path on an established session, so i2pr's predicate is stricter local policy. When there is no reply path, no session, the kind is a LeaseSet/client lookup, or the admissibility check fails, the result is a typed counted refusal, not a synchronous dial, a new socket or a silent substitution.
4. **Rotation, exclusion budget and terminal states.** The ADR must pin candidate rotation, deduplication of `excluded_peers`, the exact `256`-entry budget, how a failed direct attempt is released, the existing total deadline and cancellation/shutdown behavior, and which terminal state and counters name each refusal. Existing timers and the single-owner NetDB participation lock are reused; no new task, thread or timer is introduced.

The pinned references make the delta concrete and bounded. No reference pin changes, no new crypto or tunnel is needed, and no live public window is required for this plan; deterministic and loopback proof is the evidence, while Plan 617 owns the public live trial.

## 3. Current implementation evidence

- `crates/i2pr-netdb/src/databaselookup.rs:18–90` — `build_databaselookup` returns `DatabaseLookupBuildError::ReplyPathMissing` whenever `reply_path` is `None`; it sets `delivery_flag = true`, `reply_tunnel_id = Some(path.tunnel_id())`, `from = path.gateway()` and `ReplyEncryption::None`, and rejects `excluded_peers` above `LOOKUP_EXCLUDED_PEER_BUDGET`. The state machine requires an exploratory reply path and has no direct field mode.
- `crates/i2pr-daemon/src/netdb_seam.rs:705–760,841–900` — `begin_routerinfo_lookup` and `begin_exploratory_lookup` call the state machine; on `StartOutcome::NeedsReplyPath` they use a caller path or the injected reply-path provider, and otherwise cancel/return the pending action. No direct `from=self`/no-tunnel branch exists.
- `crates/i2pr-daemon/src/netdb_participation.rs:1787–1884` — `begin_exploration_inner` selects the closest floodfill, sets `reply_path.or(guard.reply_path)` at `:1867` and counts `fell_back_no_reply_path` when the seam needs a path. `begin_peer_resolution` at `:1935` passes the same reply path through `begin_routerinfo_lookup`, so both RouterInfo and Exploratory currently refuse without a reply path.
- `crates/i2pr-netdb/src/lookup_action.rs:328` — `LOOKUP_EXCLUDED_PEER_BUDGET` is `256`; `:49–53` and `:148` model the reply-path requirement and blocked state. The state machine, candidate selection and version gate already exist; only the direct construction/rotation policy is missing.
- Pinned i2pd 2.61.0 and Java 2.13.0 anchors in `2` show the stock direct shape and the differences the ADR must resolve. Plan 514's closest-floodfill selection, Plan 509's version-gated target and the existing route/dial owners remain in place; this plan does not create a second selection or dial path.
- Plan 102's amendment closure and Plan 513's closure are the historical authorities that the ADR must reconcile; neither is edited. Plan 513's guard catches a direct-send fallback in outbound-tunnel delivery, and this plan must distinguish an ADR-approved direct typed lookup from that forbidden fallback.

## 4. Invariants

1. **Reply-tunnel default preserved.** If an inbound exploratory reply path is available from the caller or the existing provider, the lookup uses the existing outbound exploratory tunnel and reply tunnel. Direct mode never pre-empts an available reply path; this is i2pr's stricter local policy (stock Java allows direct `RouterInfo` on an established session even with a reply path). LeaseSet2, EncryptedLeaseSet2 and client lookups remain reply-tunnel-only.
2. **Stock direct wire shape, bounded.** A direct `DatabaseLookup` carries `from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None` and no reply path. The builder exact-consumes and rejects extra/unknown fields, a missing `from`, a non-self `from`, a non-false delivery flag, a reply tunnel id, a non-None reply encryption, an oversized/duplicate excluded list or an unsupported kind with a typed error.
3. **Direct eligibility is narrow.** Direct mode is used only under i2pr's conservative no-inbound-reply-path policy, only for `LookupKind::RouterInfo` and `LookupKind::Exploratory`, only after the ADR's eligibility predicates hold, and only with an established direct session to the selected peer. `RouterInfo` keeps wire type `2` and `Exploratory` keeps wire type `3`; there is no type-2 downgrade of an exploration and no direct LeaseSet/client path. No new dial, socket or transport task is opened to make a direct lookup possible. The ADR declares that stock Java's direct `RouterInfo` trigger is an established session, not the no-reply-path condition.
4. **Bounded rotation, no unbounded state.** One active lookup and the existing total deadline govern rotation. The already-tried peers are deduplicated in `excluded_peers`, never exceed `LOOKUP_EXCLUDED_PEER_BUDGET = 256`, and a `257`-entry request is a typed refusal. Exact `256` is allowed. Every failed, timed-out, cancelled or no-session attempt releases its active entry; no duplicate ask, no peer beyond the budget, no new timer/task/thread and no unbounded retry is added.
5. **Correlation and validation through the existing engine.** A direct reply is accepted only when it matches the active direct lookup's kind and target, is validated by the existing `LookupEngine` rules, and is stored only after validation. Stale, unsolicited, wrong-target, wrong-kind, post-cancel and post-shutdown replies are counted or ignored and never mutate state. Direct replies do not grant reachability or a peer-test capability.
6. **Existing authority preserved.** Plan 102's closed amendment and Plan 513's closure are not rewritten; Plan 514's closest-floodfill request, Plan 509's version-gated target, Plan 589's six-fact gate, Plan 604's classed install/`R` gate, Plan 612's checked send and Plan 597's shutdown admission remain unchanged. No new tunnel, crypto, dependency, configuration key, `unsafe` code or advertisement; `router.version` stays `0.9.62`, `caps=f` stays refused and `specs/support.toml` advertised entries stay zero.

## 5. Scope

### 5.1 In scope

- The ADR reconciling the forward direct-lookup policy with Plan 102's amendment and Plan 513's closure.
- A typed direct `DatabaseLookup` construction path for `RouterInfo` and `Exploratory` with `from=self`, `delivery_flag=false`, `reply_tunnel_id=None` and `ReplyEncryption::None`.
- Seam/participation selection of direct mode only under i2pr's conservative no-reply-path policy and the ADR's eligibility, preserving the reply-tunnel default and LeaseSet/client refusal; the ADR states the stock Java difference.
- Deduplicated, bounded `excluded_peers` rotation through the existing lookup engine and participation lock, with typed capacity and no-session refusals.
- Correlation and validation of direct replies through the existing engine, typed counters and deterministic/loopback tests.
- Updates to the existing direct-send boundary guard and self-tests so they permit only the ADR-approved direct typed lookup and still refuse an outbound-tunnel fallback.

### 5.2 Out of scope

- Rewriting, reopening or superseding Plan 102's amendment closure or Plan 513's closure; the ADR records a forward policy that reconciles with them.
- Changing Plan 514's closest-floodfill selection, Plan 509's version gate, the reply-tunnel path's wire shape or the existing exploratory-tunnel owner.
- Direct LeaseSet2, EncryptedLeaseSet2 or client lookups; any type-2 downgrade of an exploratory request; changing the `leasest2`/reply-encryption forms.
- Adding a dial, socket, socket task, timer, thread, dependency, configuration key, tunnel, crypto primitive or `unsafe` code; replacing the single-owner NetDB participation lock.
- Plan 613's stock peer test, Plan 614's capability publication, Plan 616's bounded transit delivery/terminal telemetry or Plan 617's public indexer-page trial.
- A new live public window, a second router, a seeded store, `caps=f`, a support-surface claim or any `router.version` change.

### 5.3 Explicitly refused

- Direct mode when a reply path is available under i2pr's conservative policy, when the peer has no live established session, when the kind is LeaseSet2/client, or before the ADR is accepted; do not claim this no-path rule is stock Java's trigger.
- Using `from=reply-gateway`, a placeholder tunnel id, `delivery_flag=true`, `ReplyEncryption::None` without the stock direct shape, a fake reply path, a new dial or a type downgrade.
- Accepting more than `256` excluded peers, duplicate excluded peers, an unbounded retry, a second active lookup, a stale/wrong-target reply or a reply after cancellation/shutdown.
- Weakening the direct-send guard, the version gate, Plan 589's six-fact gate, Plan 604's `R` gate or Plan 597's shutdown rule to make a deterministic test pass; rewriting a historical closure.

## 6. Required production changes

1. **Typed direct lookup builder.** Add a direct builder beside `build_databaselookup` for `LookupKind::RouterInfo` and `LookupKind::Exploratory` only. It emits the stock direct fields `from=self`, `delivery_flag=false`, `reply_tunnel_id=None` and `ReplyEncryption::None`, validates exact `excluded_peers` deduplication and the `256` budget, and returns typed errors for a wrong kind, no session/admissibility flag, malformed target, duplicate/excess exclusions or a codec refusal. The existing reply-path builder stays the default and keeps `ReplyPathMissing` for a reply-tunnel caller.
2. **Direct eligibility and selection.** Extend the existing NetDB seam/participation choice with the ADR's direct predicate: only under i2pr's conservative no-inbound-reply-path policy and only for `RouterInfo`/`Exploratory`; stock Java's broader established-session `RouterInfo` trigger stays documented, not claimed. Check the live established direct session and the ADR's `RouterInfo`/version constraints before selecting direct; otherwise return the existing typed refusal and count it. Never synchronously dial, never open a socket and never replace Plan 514's floodfill selection or Plan 509's version gate.
3. **Bounded rotation and correlation.** Reuse the lookup engine's active lookup, candidate rotation, deadline, validation and store ingestion. Remove/avoid the tried peer through the deduplicated `excluded_peers` set within `LOOKUP_EXCLUDED_PEER_BUDGET`; on a failed/unanswered direct attempt, rotate only to an eligible candidate, release the old active entry, and count the refusal reason. Accept a direct reply only for the matching active direct lookup; count/ignore stale, unsolicited, wrong-target, wrong-kind, post-cancel and post-shutdown replies.
4. **Counters and guard.** Add typed sanitized counters for direct attempts, direct successes, direct replies accepted/rejected, reply-path-default uses, direct-eligible refusals, capacity `256`/`257`, rotations, no-session refusals and cancellation/shutdown releases. Extend the Plan 513 direct-send boundary guard and self-tests to distinguish the ADR-approved direct typed lookup from an outbound-tunnel fallback; do not weaken the guard or the reply-tunnel rule.
5. **Deterministic tests and documentation.** Cover the direct builder, eligibility, reply-path default, LeaseSet/client refusal, rotation/budget, correlation/validation, cancellation/shutdown and version gate; update the architecture documentation and this plan's closure evidence requirements. No live window is added.

## 7. Ordered work packages

1. **WP0 — accept the ADR.** Decide the four questions in `2`, link Plan 102's amendment closure and Plan 513's closure, and record the forward policy without rewriting either; record stock Java's established-session trigger versus i2pr's stricter no-reply-path policy and state that direct lookup does not create a reply path. If rejected, close this plan blocked and write no direct-lookup code.
2. **WP1 — direct builder.** Add the typed direct construction path and exact field/kind/excluded-peer tests, while leaving the reply-path builder and LeaseSet/client refusal unchanged.
3. **WP2 — eligibility and seam selection.** Wire the ADR's direct predicate into the seam and participation choice, preserving the reply-path default, the Plan 514 selection and the Plan 509 version gate; add typed no-session and no-path refusal tests.
4. **WP3 — rotation, correlation and counters.** Reuse the existing engine deadline and single-owner lock for bounded deduplicated rotation and reply validation; add capacity `256`/`257`, stale/unsolicited/wrong-target/post-cancel/post-shutdown tests and sanitized counters.
5. **WP4 — guard, regression and deterministic verification.** Update the direct-send boundary guard, run the `10` suites and `11` commands, and prove Plans 102/513/514/509, Plan 597 and the reply-tunnel default remain preserved. No live run is opened.
6. **WP5 — closure.** Write `plans/closure/network-participation/615-status.md` with the ADR, reconciliation statement, deterministic results and sanitized counts; update the registry and roadmap. Do not edit any historical closure.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An ADR refusal leaves the plan blocked and authorizes no direct code. A direct request without i2pr's no-path eligibility, no live established session, a LeaseSet/client kind, a wrong version/eligibility predicate, a malformed target, a duplicate/excess excluded list or a codec error is a typed counted refusal before any send. A failed direct send, no reply or timeout releases the active entry and counts the reason; rotation occurs only to another eligible candidate within the budget or ends in a typed terminal state. A direct reply that fails validation is counted and ignored, never stored; a send failure is never logged as success.

**Cancellation.** Cancellation cancels the active lookup, releases its peer and excluded-peer state, and prevents a post-cancel action or reply from counting. Shutdown stops new direct attempts under Plan 597 and prevents post-shutdown install or storage. A cancelled lookup never rotates or sends a later attempt; one active lookup remains the rule.

**Restart.** No direct-lookup state is durable evidence. A restart starts with no active direct lookup, excluded-peer set or cached direct reply; eligibility is recomputed from the live session and store. A stale on-disk record or previous run is not treated as a direct reply. Identity and the committed trial file are unchanged; no second process owns discovery.

**Contention.** The existing single-owner NetDB participation lock owns the active lookup, exclusion set and rotation; no lock is held across network I/O. Candidate selection and excluded-peer insertion are bounded and allocation-bounded; a concurrent start sees either no active lookup or the one fully formed direct state, never a duplicate active lookup. No new thread, task or timer is added; the existing total deadline governs any rotation.

## 9. Compatibility and migration

The change adds a direct `DatabaseLookup` form beside the existing reply-tunnel form. Reply-path records and `LeaseSet2`/client lookups are unchanged. A stock peer sees the standard direct fields (`from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None`) only for `RouterInfo`/`Exploratory`; it sees no exploratory type downgrade. The existing outbound exploratory tunnel path stays the default when a reply path exists; i2pr's selection remains stricter than stock Java because it requires no reply path, while the wire fields are the same whenever i2pr selects direct. No RouterInfo, LeaseSet2, Streaming, SAM, I2CP or transit wire shape changes; no configuration schema changes; the committed trial file stays unchanged. Plan 102's amendment closure and Plan 513's closure remain historical records; the ADR reconciles the forward policy without editing them. Existing tests that assume a hard reply-path refusal for RouterInfo/Exploratory acquire an explicit ADR-gated direct case, while the reply-tunnel and LeaseSet refusal tests remain exact. No advertisement or support-surface change.

## 10. Required tests

- **Direct builder:** `RouterInfo` (`type 2`) and `Exploratory` (`type 3`) with no reply path emit `from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None` and no reply tunnel; round-trip through the I2NP codec; reject LeaseSet2/EncryptedLeaseSet2/client kinds, missing self, wrong delivery flag, a reply tunnel id, non-None reply encryption, malformed/empty target and codec failure with typed errors.
- **Reply-path default and eligibility:** with a caller path or provider path, use the existing reply path and never direct (i2pr's conservative policy; documented as stricter than stock Java's established-session trigger); with no path and a live established eligible session, direct is used only for `RouterInfo`/`Exploratory`; with no session, failed eligibility, wrong version/`RouterInfo` constraint or LeaseSet/client kind, typed counted refusal and no send/dial/socket.
- **Rotation and excluded peers:** deduplicated exclusions; exact `256` accepted; `257` typed refusal; duplicate input is deduplicated before the builder; capacity one active lookup; a failed/unanswered direct attempt rotates to the next eligible candidate, releases the old entry and never exceeds the budget; existing total deadline expiry, cancellation, shutdown and post-cancel events release state and refuse later action; no duplicate asks.
- **Reply correlation and validation:** matching direct reply is validated by the existing engine and stored only after validation; stale, unsolicited, wrong-target, wrong-kind, malformed, post-cancel and post-shutdown replies are counted/ignored; direct replies grant no reachability or peer-test claim.
- **Regression and guard:** existing reply-tunnel discovery, Plan 514 closest-floodfill, Plan 509 version gate, Plan 597 shutdown and LeaseSet2/client refusal stay green; the direct-send boundary guard accepts only the ADR-approved direct typed lookup and still catches an outbound-tunnel fallback, a direct LeaseSet path and a direct send without the ADR predicate.
- **Static and boundary:** `cargo fmt --all --check`; scoped clippy with `-D warnings`; `bash scripts/check-m12-floodfill-boundaries.sh`; `bash scripts/check-runtime-boundaries.sh`; `bash scripts/check-dependency-direction.sh`.

## 11. Verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-netdb --lib databaselookup -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib netdb_seam -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1
cargo test --locked -p i2pr-daemon --test lookup_peer_budget -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test lookup_target_version_boundary -- --test-threads=1
bash scripts/check-m12-floodfill-boundaries.sh
bash scripts/check-runtime-boundaries.sh
bash scripts/check-dependency-direction.sh
cargo clippy --locked -p i2pr-netdb -p i2pr-daemon --all-targets --all-features -- -D warnings
```

These are deterministic and loopback commands; this plan opens no public live window. Plan 617 owns the public live evidence after Plan 615's ADR/closure and the Plan 589 gate; Plans 613, 614 and 616 are independent. No command edits the committed trial file, seeds a store, starts a second process or changes a pinned reference.

## 12. Documentation

- Record the accepted direct-lookup ADR in `docs/adr/`; state the reconciliation with Plan 102's amendment closure and Plan 513's closure without rewriting either. Update `docs/architecture/i2pr-netdb.md` and `docs/architecture/i2pr-daemon.md` for the direct fields, reply-tunnel default, eligibility, rotation budget and correlation rule; do not mirror plan status in architecture prose.
- Update `specs/CONFORMANCE.md` only for the tested stock direct fields/subset after the deterministic evidence exists; keep `specs/support.toml` advertised entries at zero and never raise an advertisement claim. Do not edit Plan 514's or Plan 509's authority prose.
- On closure, update this plan's status, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`, and write `plans/closure/network-participation/615-status.md`. Do not edit Plan 102, Plan 513, Plan 514, Plan 604, Plan 612 or any historical closure.

## 13. Acceptance criteria

- The ADR is accepted and reconciles the direct `RouterInfo`/`Exploratory` no-reply-path policy with Plan 102's amendment closure and Plan 513's closure without rewriting or reopening them; it records that stock Java also uses direct `RouterInfo` on an established session with a reply path and that i2pr's no-reply-path gate is stricter local policy; direct lookup does not create a reply path; no production direct code lands before it.
- Under i2pr's conservative policy, with a reply path the existing reply-tunnel path remains the default; without a path, direct mode is selected only for `RouterInfo`/`Exploratory` with a live established eligible session, never for LeaseSet2/EncryptedLeaseSet2/client, and never via a new dial/socket or a type-2 downgrade.
- A direct `DatabaseLookup` has `from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None` and no reply tunnel; malformed, wrong-kind, wrong-field and codec-refused requests are typed errors.
- Rotation is bounded by `LOOKUP_EXCLUDED_PEER_BUDGET = 256` with deduplicated exclusions, exact `256` allowed, `257` refused, one active lookup, the existing total deadline, and typed release on failure/timeout/cancel/shutdown; direct replies are correlated and validated through the existing engine and never grant reachability.
- The direct-send boundary guard accepts only the ADR-approved direct typed lookup and still catches an outbound-tunnel fallback, a direct LeaseSet path and a direct send without the ADR predicate; the reply-tunnel default, Plan 509's version gate, Plan 514's selection, Plan 589's gate, Plan 604's `R` gate, Plan 612's checked send and Plan 597's shutdown rule stay green.
- All deterministic `10` suites and static checks pass; no new task, timer, socket, tunnel, crypto primitive, dependency or configuration key; no live public gate is claimed for this plan; `router.version` stays `0.9.62`, `caps=f` stays refused and support-surface advertisement stays zero.

## 14. Stop conditions

- The ADR rejects direct lookup, requires rewriting Plan 102's amendment closure or Plan 513's closure, or leaves the direct fields, eligibility, reply correlation or rotation budget undecided.
- Direct mode would be used with an available reply path under i2pr's conservative policy, for LeaseSet2/client lookups, without a live established session/eligibility, through a new dial/socket, or as i2pd's type-2 exploratory downgrade; or the plan would claim i2pr's no-reply-path gate is stock Java's trigger.
- More than `256` excluded peers, duplicates, unbounded rotation, a second active lookup, a new timer/task/thread, a stale/wrong-target reply or a reply after cancellation/shutdown would be accepted.
- The direct-send guard, the reply-tunnel default, Plan 514's selection, Plan 509's version gate, Plan 589's six-fact gate, Plan 604's classed install/`R` gate, Plan 612's checked send or Plan 597's shutdown admission would be weakened; or this plan would absorb Plans 613, 614, 616 or 617.
- A new task, timer, socket, tunnel, dependency, configuration key, crypto primitive or `unsafe` code is required; a live public window or second router is introduced; `router.version` changes; support-surface advertisement rises; or a historical closure/ADR/pinned reference would be rewritten.

## 15. Closure evidence required

- `plans/closure/network-participation/615-status.md` with the accepted ADR link and reconciliation statement for Plan 102's amendment closure and Plan 513's closure, the requirement-to-evidence matrix, exact commands and results, local-versus-CI truth, invariant/security/migration review, and deterministic test outcomes.
- Sanitized direct-lookup lines only: counts, typed reasons, booleans and 8-character prefixes where needed. Cover the direct fields/kind results, reply-path-default uses, no-path/no-session/eligibility refusals, LeaseSet/client refusal, `256`/`257` capacity, rotations, duplicate/stale/wrong-target/wrong-kind replies, cancellation/shutdown releases, the guard results and the declared stock-Java-versus-i2pr-stricter-policy contrast. No raw hashes, host addresses, payloads or keys.
- State that no new public live gate was opened for Plan 615; deterministic/loopback evidence is the plan evidence and Plan 617 owns the public live trial. Record the unchanged identity/committed trial file, zero support-surface advertisement, unchanged `router.version` and the updated registry/roadmap.
- No closure file is created by registration; write it only after the ADR and deterministic verification finish. Do not edit historical closure records.

## 16. Handoff notes

- Start with WP0; do not implement direct mode before the ADR is accepted. The primary risks are making direct fallback the default, extending it to LeaseSet/client lookups, misdescribing i2pr's no-reply-path gate as stock Java's trigger, or letting a single direct send bypass the reply-tunnel path and the version/eligibility gates.
- Keep the existing `build_databaselookup` reply-path builder and its `ReplyPathMissing` behavior intact for reply-tunnel callers; add the direct typed form beside it and select it only through the ADR predicate. Preserve Plan 514's closest-floodfill request, Plan 509's version gate and the existing single-owner participation lock.
- Reuse the lookup engine's deadline, active lookup, candidate rotation, validation and store ingestion. Do not add a timer, task, thread, socket, dial, tunnel, crypto primitive or configuration key; do not duplicate excluded peers or exceed `256`.
- Do not implement i2pd's type-2 downgrade of an exploration; direct `Exploratory` stays type 3 and direct `RouterInfo` stays type 2. Direct replies grant no reachability; Plan 604's `R` gate and Plan 614's truthful capability publication remain separate.
- Plans 613, 614, 616 and 617 are separate owners. Plan 615 opens no public live window; Plan 617's public trial evidence depends on Plan 615's ADR/closure and the Plan 589 gate, not on Plans 613/614/616. Do not edit Plan 102, Plan 513 or any historical closure.
