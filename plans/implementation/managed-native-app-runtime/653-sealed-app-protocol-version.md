# Plan 653 — Seal managed application protocol versions

Status: active. Baseline exact Plan 651 candidate
`99fd6c8a61bf9f8ce3f6aa830074775b2452e0d5`.
Classification: immutable authorization and compatibility invariant.
Depends on Plan 649 single-owner SDK and Plan 651 shared records.

The signed manifest's host range is currently discarded by the trusted
catalog when assembling launch authority. Appd checks the hello minor
against its own supported ceiling but does not require the application
greeting and hello to agree. This pass seals the exact manifest range,
rejects disjoint ranges before launch, and rejects any mismatched or
out-of-range greeting/hello before success or capability disclosure.
Existing legacy AuthorityRequest callers default to supported v1.0–1.1.
Stock SDK defaults to v1.1 and can explicitly select v1.0; unsupported
minor is rejected before write. No capability, protocol minor or schema
change.

Qualification: deterministic version-range boundary and mismatch tests; the
real signed and secured production catalog fixture must autostart both a
v1.0-only and v1.1 package on private SAM through actual apphost, restart
with fresh instance identities, and preserve I2CP and tampered-package
blocking. Run ordinary exact native CI and existing recursive guards.
No public network use, privilege or sandbox changes.

The subsequent coordinated v1.2 grant remains unavailable pending a
private-only SAM child admission path. The current SAM parser requires
a host UDP PORT for datagram/RAW child creation; the existing private
driver does not bind UDP, but requiring or retaining a host endpoint is
not the intended contract. Design an explicit managed-private parse
profile that refuses HOST/PORT, allows typed destination-owned children
without host UDP endpoints, preserves ordinary SAM parsing, and
qualifies signed17/raw18 with STREAM on the same PRIMARY under signed
secured apphost before enabling the distinct SamDatagram capability.
Until then, no new service, grant, advertising or publication.
