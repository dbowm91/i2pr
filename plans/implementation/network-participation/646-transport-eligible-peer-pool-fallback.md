# Plan 646 — Prefer transport-eligible SSU2 floodfills

Status: in progress. Explicit operator decision: use transport-eligible
fallback. Supersedes only Plan 570's documented pre-admission skip rule
(and the corresponding preference guard from Plan 545), not either plan's
historical qualification.

## Outcome

Keep the first bounded version-gated floodfill selection if SSU2 transport
admission leaves even one candidate. Only when that admission leaves none,
use the existing all-peer version selector, then the same direct SSU2
admission. If the first selection was nonempty, exclude its already
transport-refused hashes from the second bounded candidate window, preserving
self exclusion, ordering, deterministic tie break and version gate.

## Prior authority and safety

Plan 545 prefers floodfills so the pool retains useful NetDB peers; Plan
570 deliberately keyed fallback on the version-only set before transport
admission. A native signed local fixture proved that a valid-version
NTCP2-only floodfill can leave the SSU2 pool empty even when an ordinary
direct SSU2 peer is present. The operator explicitly selected the
transport-eligible successor. Do not disguise the change as historical
behavior.

No change to signed RouterInfo trust, netId, version floor, transport
parser, lookup score/order, max_candidates_considered (32 per pass),
15 current selected candidates, 2 dials per period, existing retry/deferral,
runtime dial profile, role, advertisement or configuration defaults.
Never trigger fallback merely because a transport-admitted floodfill
fails authentication, times out or is refused by a dial profile. No
public call, new session ownership or peer-tracking pruning. The additional
all-peer scan is bounded by the existing NetDB and selector limits; this
does not imply a candidate outside either bounded selection becomes usable.

If a nonempty FF selection is refused at admission, count that actual
first pass plus the subsequent fallback evaluation; exclude the first
pass's transport-refused version-eligible hashes so the same SSU2 skip
is not counted twice. Version-refused peers can be examined in either pass
because the gate exposes aggregate refusal counts, not their hashes.
Existing version-empty fallback reporting remains unchanged. No new
counter or identity disclosure.

## Evidence and disposition

Native signed local RouterInfo rows must prove old zero vs proposed one
ordinary admitted candidate with NTCP2/introducer-only floodfills,
eligible FF preference retained, wrong-network/below-floor refusals,
empty result, full 32-entry rejected first window, unchanged deterministic
order/15/2 ceiling and failure deferral. Existing peer-pool, Plan 545
and Plan 570 guards must continue their other invariants. Retarget the
Plan 545 preference guard openly for the successor, including inversion
tests for pre-admission fallback, missing second admission and bypassing
admitted targets. Update only genuine downstream digest pins of that
deliberately changed guard and recursively affected guard bytes; retain
all other historic assertions and records. Inherited main manifest/lock
digest drift is separately tracked, not silently suppressed.

No public-network qualification. Ordinary CI and native source checks
remain required; draft only and no merge/publication.
