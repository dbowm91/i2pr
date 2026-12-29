# Plan 646 status — transport-eligible peer-pool fallback

`in-progress-transport-eligible-peer-pool-fallback-ordinary-ci-pending`

Operator decision: use transport-eligible fallback. This is an explicit,
narrow successor to Plan 570's pre-admission-empty skip rule and Plan 545's
corresponding guard, not a reclassification of their historical evidence.
Exact predecessor: `d72dbeac06974981b958319f0db6d4e3aad9b40d`.

## Local source qualification (pinned Rust 1.95.0)

- Unmodified predecessor production with five new signed local RouterInfo
  fixtures: `cargo test --locked -p i2pr-daemon --lib transport_eligible_fallback -- --test-threads=1`:
  1 passed (eligible floodfill priority); 4 expected failures (zero instead
  of the usable ordinary candidate, zero after a full rejected 32-entry
  first window, zero instead of the two ordered fallback targets, no
  examination/refusal of the below-floor ordinary peer in the empty case).
  No compile/setup failure.
- Final candidate: `cargo test --locked -p i2pr-daemon --lib peer_pool -- --test-threads=2`:
  **22 passed**, 0 failed. Includes the above five, signed local self
  exclusion on both passes, unchanged retry deferral, ordered 15/2
  ceiling, wrong-network/old-version rejection and counted no-address
  skips. The rejected first-pass window is excluded from fallback and
  examined/skipped once; no transport-admitted floodfill is displaced.
- Existing Plan 545 pure signed selector lane: 7/7 passed (direct pinned
  rustc test using the exact local compiled workspace crate dependencies);
  Plan 570 public-join boundary: 9/9 passed. No public traffic.
- `cargo test --locked -p i2pr-daemon --test peer_pool --test public_join_reseed -- --test-threads=2`:
  existing real-loopback peer-pool integration **17/17** and offline
  signed-SU3 public-join lane **3/3** passed. No public peer contact.
- Planning: 65/65 passed; formatting and diff checks clean.

## Historical guard retarget and exact evidence edges

Plan 545's preference rule now requires version-gated FF selection,
canonical SSU2 admission, then a conditional empty admitted set containing
the existing fallback selector and its own admission; only admitted
targets may be iterated. Its self-exclusion rule requires the FF selector
to exclude self, the fallback exclusions to start with self, include the
first transport-refused selection, and actually reach the fallback call.
Seven new in-memory negative probes verify version-only empty checks,
missing second admission, bypassed admitted loop, both self exclusions,
dropped refused exclusion and discarded fallback exclusions fail.
No old rule was deleted or suppressed, and both original selector
ordering/truncation guards and all prior inverse probes remain intact.

The final Plan 545 guard SHA-256 changed
`66f9775ad0a5afceadb288a2d88f4d839ff71f975fe8336234ad8f25fffa04dd` →
`630987a136daff5d9871f27de575ffa3c3ba2347a329e12e83b18e31bd2d7330`.
Only dependent literal pins changed, in the Plan 546 publication-bound
address and SSU2-only reachability guards. The publication-bound
address guard SHA-256 therefore changed
`7816222d148549de9edc82cfd7bcb70a852be85495aece2f6d88b2f0970bb22a` →
`5628ea256487ee76e77279c4779433c3a78832cd1d809f00be3e4237ecd30873`,
re-pinned in SSU2-only reachability and lab-store-exchange guards.
All four checksum edges match actual final file bytes. Each of the three
dependent files, reverse-normalized only at those changed literal digests,
is byte-identical to exact main. Repository search found no other references
to those predecessor hashes. Historical closure records unchanged.

### Inherited main guard failures (measured, not waived)

Direct pinned-rustc execution of all four related guards, before and after:

| Guard | Main | Candidate |
| --- | --- | --- |
| peer_pool_fallback_boundary | 11 pass / 1 fail | 18 pass / 1 fail |
| publication_bound_address_boundary | 13 pass / 1 fail | 13 pass / 1 fail |
| ssu2_only_reachability_boundary | 15 pass / 1 fail | 15 pass / 1 fail |
| lab_store_exchange_boundary | 8 pass / 1 fail | 8 pass / 1 fail |

The same existing manifest digest failure appears at the same test on both
revisions: Cargo.toml differs from the Plan 555 re-pinned dependency posture
(the lab guard reports Cargo.toml moved). Current main's Cargo.lock also
differs from the old pin; the manifest check fails first. No manifest/lock
or unrelated pin was modified, and predecessor-byte assertions pass wherever
independent of the earlier manifest failure. This is an inherited gate
blocker, not a passed ordinary CI claim; reconcile through the separately
tracked dependency-posture repair rather than weakening historical gates.

## Limits

No new trust/selection policy ordering, scope, configuration, role,
advertisement or dependency. If no transport-admitted FF exists in the
existing bounded selection, fallback uses the same version and transport
gates, same per-pass candidate ceiling and existing dial authority.
No retry triggered by dial refusal, timeout or authentication failure of
an admitted FF. No lifetime candidate-map eviction, metric reinterpretation
or shared session closure. No public peer contact, live interop, or new
anonymity/availability claim. Ordinary CI and platform/MSRV gates pending.
