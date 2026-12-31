# Plan 660 — Inherited app channel deadline and cancellation evidence

Status: active. Baseline ae34a391f8826b0a69b72bfab2484c2bf130179e; fixture-only qualification.

The current Secured Linux allowlist already admits fcntl, read, write, and native poll on x86_64 / ppoll on aarch64. The existing locked nix poll wrapper invokes libc poll. Do not infer actual native permission from source: the signed static guest and canonical launch path must succeed on both architectures under unchanged policy.

Development-only external probe. One inherited channel owner, nonblocking existing descriptors, bounded readiness wait, idle deadline, deterministic partial frame write/read cancellation and correct ordered resumption, closed handle refusal, terminal ambiguous correlated open with no replay, actual manager session/stream cleanup. No guest socket/thread, privilege, sandbox change, host-network or public network, production dependency/API or support change. No live qualification or publication.

Acceptance: both native signed Secured jobs execute the exact test and pass all receipts without skip; ordinary CI passes. A later separately reviewed SDK API may use the proven seam, but no application deadline/cancellation support is claimed yet.
