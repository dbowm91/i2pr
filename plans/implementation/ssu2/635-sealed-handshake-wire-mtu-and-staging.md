# Plan 635 — sealed handshake wire-MTU and staging

**Status:** active corrective infrastructure, qualification pending.
**Subsystem:** SSU2.
**Baseline:** `ad0eb11a399d894740b4c61b5f2ff9caeb617bd6` (staged Plan 634 branch).
**References:** [Plan 633](633-hybrid-interop-entry-point-preparation.md), Plan 607, GUARDRAILS.md, specs/CONFORMANCE.md.

## Invariants

The normal daemon remains at 1280; the larger local MTU remains a controlled loopback-only seam. No public operation, setting, support promotion, reachability gate or advertising change. Keep the authenticated Address observation and padding, 1000-byte Confirmed fragment limit, conservative 1280 data/path-validation bounds, and all historic evidence. A refusal may not promote a link, retain uncharged state or leak a charged pending admission.

## Corrective scope

- Compute family-specific UDP budget from declared IP MTU (IPv4 28 bytes and IPv6 48 bytes overhead, protocol maxima 1472/1452). Verify actual sealed SessionRequest and SessionCreated bytes before producing write actions; responder validates local family size and hybrid eligibility before token/replay processing and DH/KEM. Reject oversized Created before processing. Initiator configuration uses minimum of local and signed peer MTU. If v4's actual padded request and Address block cannot fit, pre-select v3 if both advertise it, otherwise classical; no post-commit downgrade. Preserve existing Address/padding contents.
- Atomically preflight handshake write batches against family staging, aggregate count and byte caps. Never retain partial Confirmed fragments or promote a refused initial batch. Release pending inbound accounting/lease when a responder handshake is discarded. Path validation stays at 1280.
- Qualify exact encoded wire-length limits, one-byte overflow, token preservation on responder rejection, actual v2/v3/v4 session keys both families, IPv4/IPv6 loopback matrix, insufficient wire-budget preselection, fragmented Confirmed admission denial and Created staging denial with recovery.

## Qualification

Execute exact Rust 1.89 isolated SSU2 protocol and runtime test targets plus ordinary pinned CI. Existing local and external stock evidence remains separate; no external/public run. A controlled pass proves algorithm and queue invariants, not external PMTU or successful physical delivery: the initial promotion requires all Confirmed datagrams staged, while post-promotion socket I/O is a separate concern.

The operator setting remains out of scope until these wire invariants and a separately qualified explicit local path MTU policy with signed RI composition are accepted. Previously unexecuted stock and live gates remain unqualified.
