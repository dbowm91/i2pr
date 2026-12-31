# Plan 663 — Typed SDK interruption

Status: active. Stacked on the exact Plan 660 qualified fixture.

Additive optional Tokio adapter API accepts caller-owned stop futures with
deadline or cancellation reasons. Distinguish no new operation started,
resumable reads, staged sends that must not replay, and terminal ambiguous
mutations. Preserve bounded session state, existing capability checks, and
single-owner channel access. No runtime, timer, guest socket, thread,
dependency, sandbox, protocol or support changes.

Acceptance: deterministic SDK regressions and the signed inherited-channel
probe use the actual new API, including both native Linux Secured architectures.
Ordinary CI and signed native gates must pass before claiming qualification.
No live traffic, publication or rollout.
