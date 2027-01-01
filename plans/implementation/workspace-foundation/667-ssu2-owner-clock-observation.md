# Plan 667 — SSU2 owner local clock observations

Status: active. Baseline `64d70c069826ae561a438f90070c9fd2ad111358` (integrated Plans 665/666). Operator approved host-managed clock health.

Classification: infrastructure (existing supervised owner, local diagnostic only);
invariant (bounded cadence, truthful lifetime, no protocol policy change).
Authority: GUARDRAILS.md §3–5 and docs/architecture/clock-health.md.

Scope: attach the independent core clock monitor to the enabled SSU2 central
pump's existing 250 ms group maintenance turn, with at most one paired sample
per two monotonic seconds. One owner, no additional task, timer, socket, network
request, retained history, clock adjustment or external authority. Read only
typed health in process via inspection, query freshness using the same origin,
invalidate evidence on owner teardown. No observation before start or when SSU2
is disabled; NTCP2-only mode is not qualified by this lane. The NetDB configured
maintenance period defaults to 60 seconds, beyond the core monitor's 30-second
gap; it is not an adequate general clock sampler. No RPC/Prop 170 or
readiness/freshness-sensitive policy consumer, no changes to timestamps,
protocol replay/expiry limits, signing/publication or operational behavior.

Acceptance: deterministic owner samples at bounded cadence, reaches healthy
only after core recovery count/span, detects wall disagreement, monotonic or
unavailable reads, staleness and observation gap, invalidates on drop. Actual
controlled loopback SSU2 graph produces local continuity via its real group
turn and invalidates after supervised shutdown, no public bind/dial/reseed.
Ordinary Linux/macOS CI covers daemon tests, lint, format and existing guards.
Record exact evidence before closure. Followup: a transport-independent owner
and explicitly reviewed sensitive-operation clock policy, not part of this lane.
