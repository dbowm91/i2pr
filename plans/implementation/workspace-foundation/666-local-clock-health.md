# Plan 666 — Local clock health foundation

Status: active. Baseline `487958aa8ae00146dfc0bb29312aa03deae87ad4`. Operator approved local time health work.

Classification: infrastructure (local owner only); invariant (no external time
authority, no freshness-policy change, bounded deterministic assessment).
The existing core is the owner of runtime-neutral health contracts. No
capability or production readiness claim is made. Authority: GUARDRAILS.md
§3–5, existing workspace health boundary, and docs/architecture/clock-health.md.

Scope: one independent core module and export, documentation, local tests.
Independent paired UTC/monotonic evidence, acquisition width, backwards jumps,
forward disagreements, stale sampling and suspend/resume-sized gaps. Healthy
requires sustained stable observations; no recovery from one sample; no
unbounded history. No independent network time, clock mutation, peer input,
OS synchronization configuration, transport policy, readiness, or Prop 170
change. Restart creates an unknown owner.

Acceptance: exercise startup, invalid policy, acquisition bounds, monotonic
and wall regression, forward jump, matched long gap, suspended monotonic
time, unavailable and stale queries, stable recovery count and duration,
cumulative disagreements and exact-boundary behavior. Native Linux/macOS
ordinary CI must pass with `cargo test --locked -p i2pr-core --all-targets`
covered; formatting and lint floor unchanged. No public peers or live
network qualification. Record exact head, observed commands and limitations
before any closure. Followup: a separately qualified runtime consumer and
truthful operator health projection.
