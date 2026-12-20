# ADR 0053 — A fresh peer-test confirmation supersedes older contradictions

**Status:** Accepted (2026-12-20). **Amends:** the contradiction-precedence rule of the reachability tracker described by ADR 0043 and consumed by ADR 0050. **Does not supersede:** ADR 0050's public `R` gate (fresh `Reachable`, class 3, at least three supporting classes, exact `confirmed_external`, derived bandwidth class, peer test enabled, no stale `R`), the contradiction floor of one, the corroboration floor of two (three classes for `Reachable`), the 30-minute observation TTL, or any other ADR. **Related:** Plans 604, 613, 618; `crates/i2pr-transport/src/reachability.rs`; `plans/closure/network-participation/613-status.md`.

## Context

Plan 613's live gate observed a stock-compatible peer test outcome `address_mismatch` at 18:07:45Z and a later stock-confirmed `direct_reachability_confirmed` outcome at 18:27:42Z with `confirmed_external_installed`. The reachability tracker retained the older mismatch as a live contradicting signal for its full 30-minute TTL, so its contradiction-first `recompute` kept the state `Unreachable` even though the newer confirmation had already arrived. The supporting class set at that instant held three classes including class 3 (`peer-test-result`), but the stale contradiction masked them; no classed `R` install followed.

A contradiction-first rule is necessary while a contradiction is the latest relevant peer-test evidence. It is not correct to let an older contradiction override a newer confirmation until the older signal's separate TTL expires: the newer observation is evidence about the same router and the same endpoint after the earlier failure. Treating the older contradiction as still active makes a confirmed endpoint unable to recover for a full TTL after a transient or pre-configuration mismatch, and it prevented ADR 0050's fresh-evidence gate from ever being reachable in the observed public window.

## Decision

**D1 — Time-ordered supersession for the latest address family.** For the tracker's latest address family, find the newest retained `PeerTestResult { outcome: Confirmed }` observation time `T_conf`. A contradicting signal (`PeerTestResult::AddressMismatch`, `PeerTestResult::FirewalledLikely`, or `RelayFirewalledSignal`) strictly older than `T_conf` is inactive and does not contribute a contradicting class. Contradicting signals at `T_conf` or later remain active and continue to take precedence over supporting evidence.

**D2 — Conservative ties and active verdicts.** A contradiction with the same timestamp as a confirmation is active, so equal-time evidence remains conservative. If one or more active contradictions exist at or after `T_conf`, the contradiction floor and precedence are unchanged: one active contradiction keeps the router off a positive state, and any active firewalled verdict selects `Firewalled` rather than `Unreachable`. A contradiction received after a confirmation is not cleared by the earlier confirmation. Neutral outcomes (`Inconclusive`, `Rejected`) never create or move `T_conf` and never act as contradictions.

**D3 — No change to positive or freshness floors.** `Reachable` still requires freshness under the observation TTL, the corroboration floor of at least two marked classes, at least three distinct supporting classes including class 3, and ADR 0050's `confirmed_external` and classed-record requirements. Only `PeerTestResult::Confirmed` creates a supersession cutoff; observations of one class never supersede another class by age. Signals for a different address family do not participate in the latest family's cutoff.

**D4 — Implementation and tests remain in the runtime-neutral tracker.** The precedence change is confined to `i2pr-transport`'s `ReachabilityTracker`; it adds no transport dependency, socket, task, timer, configuration key, wire change, or advertisement. Deterministic tests must cover older confirmation superseding an older mismatch/firewalled/relay contradiction, a newer contradiction winning, same-timestamp contradiction winning conservatively, neutral outcomes not moving the cutoff, and the existing single-contradiction and three-class promotion behavior.

## Consequences

- A stock-confirmed peer test after an earlier mismatch can earn `Reachable` when the other ADR 0050 conditions are present, instead of waiting for the earlier contradiction's TTL to expire.
- A later contradiction still withdraws eligibility immediately, and an active firewalled verdict still wins over the earlier confirmation.
- Plan 613's historical closure stays unchanged; Plan 618 introduces this forward precedence and records the new live evidence. Plan 613's recorded mass of the live run remains accurate for its date.

## What would falsify this decision

A stale contradiction older than the newest confirmation still blocks `Reachable`; a contradiction newer than or tied with the confirmation stops winning; neutral outcomes clear a contradiction; a signal for another family clears the latest family's contradiction; the corroboration floor, contradiction floor, TTL, or ADR 0050 `R` gate is weakened; or the change adds wire/config/runtime machinery beyond the tracker.
