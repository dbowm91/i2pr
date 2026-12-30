# Plan 642 — Reseed completion uses the merged validated inventory

Status: in progress; controlled qualification only.

## Outcome and scope

Startup already requests online reseed when either configured NetDB threshold
is unmet. Its fetch pass must stop only when the **actual merged** bounded
validated inventory reaches both thresholds, or the existing source/time
budget is exhausted. A verified duplicate or stale replacement does not
increase its record count; a newer replacement can change the floodfill count.
Keep partial verified bundles and apply them through the existing persistent
bootstrap owner.

## Dependencies and invariants

Plans 104/106 own validation, persistence and bootstrap; Plan 570 owns the
existing sparsity decision. Preserve source order, configured signer identity,
HTTPS trust, SU3 signature/freshness verification, RouterHash replacement
semantics, quotas, 60-second total and 20-second source limits. No new public
authority, role, capability, protocol, periodic reseed, or default behavior.
Do not hold the bootstrap mutex across any network await.

## Work and evidence

Construct the temporary probe from the existing validated store under its
same quotas, using its canonical insertion path. Reuse the canonical
sparsity predicate on both current counts after every verified bundle. Keep
the existing revalidation/persistence path and return partial evidence when
sources exhaust.

The local signed HTTPS regression must reproduce premature stop on the
predecessor for both existing-hash overlap and floodfill-only deficit;
the corrected path must fetch the second useful source, persist the merged
inventory and reload it. A store meeting both thresholds must not initiate
a fetch. Recheck the existing cold-cache partial-result/restart behavior,
disabled posture, Plan 570 guard and ordinary CI. No public router or
online public reseed qualification is authorized.

## Stop condition

Hold as controlled-only until exact-head ordinary CI is available. A
successful local fixture is not a live-network statement, and this plan does
not close prior external participation gates.
