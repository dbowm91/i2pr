# Plan 671 — Read-only tunnel and address-book console pages

Status: **in-progress-typed-inspection-views**.

Classification: capability + browser presentation.

Baseline: Plan 358's closed local principal and overview. This step does not
change the local principal, router internals or the I2PControl wire owner.

## Objective

- Add fixed, typed inspection requests to the injected control trait.
- Render a bounded tunnel inventory, named read-only detail and four fixed
  RouterInfo book selectors under the existing browser guard.
- Present distinct returned, unsupported, unavailable and failed states;
  never substitute empty/zero for an absent response.
- Project only safe scalar fields. Discard destination/credential/options/
  bind material and raw errors; no browser control credential or generic
  method selector.
- Keep the local daemon's original validated two-method principal unchanged.
  New adapters must independently prove authorization for each read.
- No mutation actions, public listener, remote wire transport, stock-router
  interoperability claim, or deployment.

## Required witnesses

- Assembled console router with injected deterministic adapter: actual
  rendered values, selection, bounded rows, missing and malformed response,
  HTML escaping and discarded sensitive fields.
- Browser guard: hostile authority and unauthenticated session deny access
  before invoking the adapter; invalid/unknown/mixed query parameters never
  dispatch; method mismatch returns only the fixed refusal.
- Real existing EggServe loopback entry delivers explicit unsupported states
  from the unchanged daemon adapter.
- Exact native CI and existing ownership, browser-security, planning gates.

No claim of completed qualification until the corresponding exact-head
gates pass. Remote wire authentication, local authority extension and
interoperability remain separate work.
