# Plan 645 — exclusive controlled NTCP2 lookup ownership

## Outcome and evidence
Plan641's exact tested controlled hybrid signed-RI source
`f36ff5cd99d9a0671a10ff7e07c6c536306f6185` is the baseline.
The independent contained [Plan639 run 52632656212](https://github.com/dbowm91/i2pr/actions/runs/52632656212)
proved the signed classical/hybrid profiles and private stock cache bootstrap.
Java classical and hybrid both recorded phase2
`generic_participant_lookup_handoff=1`, `lookup_slot_refused=1`,
`daemon_lookup_submitted=0`, `daemon_lookup_correlated=0` after authentic
outbound promotion. The automatic participant lookup reserves the same
bounded `(peer,link_generation)` slot before the explicit controlled
probe attempts its separate key. That is an actual ownership collision,
not a failed address seed or transport proof; one stock lookup received
and matched is not controlled product correlation.

The separate hybrid Java inbound handshake / stock StoreJob failure and
i2pd outbound dial/Noise failure remain open. No wire/protocol change,
public route/advertisement or support claim is made here.

## Ownership and scope
- The existing single bounded direct lookup correlation registry receives
  one immutable typed owner: normal/default Participant; ControlledProbe
  only with validated controlled-loopback intent, explicit dedicated probe,
  and absent public bind/dial/publication/external-host/reseed authorities.
  The controlled profile token alone is not a public-traffic restriction.
  A mixed/public configuration retains normal Participant behavior and
  withholds the dedicated controlled probe with a named diagnostic; no
  change to normal product lookup or route selection.
- The generic participant auto-handoff on outbound promotion exits only
  under the dedicated isolated probe owner. Both entry points enforce
  their own owner when registering/cancelling. The existing single slot per
  authenticated peer/generation, global pending ceiling, deadline,
  removal, source/key/generation and replay rules remain unchanged.
- The two authenticated ingress paths consume the same existing
  DatabaseSearchReply contract and return the actual typed owner. Only
  ControlledProbe emits the existing controlled product-correlation
  marker. Generic participant replies have their own distinct marker;
  no remote counter, generic handoff, or transport promotion is credited
  as a controlled correlation. No peer identifiers added to logs.
- No scheduling or retries added; no broader lookup response acceptance,
  transport, membership, storage, default, or public-surface change.

## Acceptance and stop conditions
Run pinned Rust1.95.0 and the daemon app fixture floor. Exercise actual
normal/default and dedicated controlled registry registration with a real
signed peer, real bounded RouterDeliveryService request and queue, actual
authenticated I2NP reply correlation; wrong owner register/cancel,
incorrect peer/key/stale generation, replay, invalid/elapsed deadline,
per-generation duplicate, global pending ceiling and link-removal cleanup
must fail closed. Verify explicit controlled-policy selection rejects
public authority and leaves generic normal policy selected.
Run existing generation-safe registry regression, posture and local
composition tests, workspace fmt and planning guards, ordinary CI.
The independently pinned stock product gates must still run with unchanged
pass criteria only on a distinct corrective candidate after review.
No public peer contact; the owner handles live network qualification.
