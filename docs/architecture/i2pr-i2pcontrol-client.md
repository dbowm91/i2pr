# Offline standalone I2PControl client candidate (Plan 676)

This unpublished library owns only immutable endpoint intent and a caller-driven,
single-flight API 1 request/response state machine. It is not the daemon's
embedded console or the Proposal 170 service contract crate. Neither depends on
this library. No sockets, clocks, tasks, filesystem or runtime are owned.

- `endpoint.rs`: literal physical IP, nonzero port, bounded path and separately
  validated logical TLS name. HTTPS requires an explicit CA intent; there is
  no certificate loading or verification yet. Independently selected
  loopback-only HTTP intent accommodates documented Java I2P API defaults;
  neither redirects nor downgrade nor plaintext fallback are permitted.
- `wire.rs`: closed RouterInfo / ClientServicesInfo / named TunnelManager get
  selection, no generic or mutating API, monotonic numeric request IDs,
  strict correlated single-object JSON-RPC, duplicate-key rejection at every
  depth, bounded collections/body/string limits. Error categories are fixed;
  only explicit invalid/expired token permits one refresh and read replay.
  Transport abort clears state without emitting a new request. The future
  transport owns the shared absolute deadline.
- The client and request buffers own zeroizing password/token or serialized
  request material and are not Debug/Clone; no raw peer diagnostics are
  emitted. Temporary allocations in an upstream serializer/parser or caller
  buffer cannot be claimed wiped. Raw result values are not frontend view
  models; a future allowlisted projection must omit private configuration,
  destinations and unexpected fields. Secret reflection is rejected.

The only workspace edge is the canonical runtime-neutral
`i2pr-i2pcontrol`; external dependencies serde/serde_json/thiserror/zeroize are
already workspace dependencies. No new unsafe implementation or provider
dependency is enabled here. Tests are synthetic in-memory only.

## Transport gate (not implemented)

Published EggFetch 0.5.0 exposes explicit custom CA replacement, fixed
resolved target, logical SNI/name validation, HTTP/1-only, retry/redirect and
decompression controls. The intended transport will use explicit
`http1,tls-rustls,tls-aws-lc-pqc` with default features disabled. No public
configurable 16 KiB **preparse** response-head cap nor true cert/SPKI pin
verifier was found in the released API. These block claiming reference-client
parity and production/default activation; a postparse length check is not
equivalent. A true pin mode stays unsupported, never a bypass or TOFU. CA
verification, exact bounds, no DNS/proxy/redirect/transport retry, one
absolute deadline including response streaming, and projection/cache ownership
require separate synthetic loopback and actual listener qualification.
No claim of stock donor interoperability, PQC compliance or release readiness.

Canonical references: [I2PControl API 1](https://www.i2p.net/en/docs/api/i2pcontrol/)
and [open Proposal 170](https://www.i2p.net/en/proposals/170-i2pcontrol-expansion/).
