# Plan 650 — Opt-in embedded static eepsite

Status: in-progress-opt-in-embedded-static-eepsite.

## Objective

Reuse released EggServe static and HTTP service primitives over an accepted I2P Streaming connection. The existing Destination ownership, authenticated peer admission, resource ceilings and cancellation remain authoritative. No local server socket, outbound target dial, fabricated IP endpoint or public-network activation.

## Scope and acceptance

- Explicit build feature and single absolute static root on an HTTP server tunnel; no TLS-to-target, multihoming, source bind or alternate targets.
- Existing filtered external target path remains unchanged. Embedded path accepts GET/HEAD only, origin form, one valid Host; refuses request bodies, upgrades and extra same-read bytes; closes after one request.
- Shared per-service file/request limits, bounded duplex and existing Streaming admission; no directory listings, symlinks or dotfiles. No generated identifier, Date or filesystem validator headers. No path, peer or filesystem information in generated errors.
- Local authenticated Streaming fixture: successful GET, HEAD and range; prohibited paths, methods and framing rejected; recovery and zero target dials. Exact ordinary CI including all feature checks and native qualification. Public-network interop and anonymity claims outside this milestone.

No closure until exact-head evidence is recorded; no change to advertised support.
