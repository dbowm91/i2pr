# Plan 681 — Return only admitted RouterInfo re-dates

Status: in-progress-committed-router-info-redate.

## Outcome and scope

Corrective infrastructure and invariant only, following Plan 679 on merged `72e3ea146e6e629bf98f58d8c648b6d2aa208c47`. The existing refresh helper signed a fresh record, warned when runtime installation refused it, then still returned that candidate; the publication task could expose or consider uninstalled bytes. The former failure test explicitly expected a different returned record despite unchanged installed bytes. A signing failure also substituted the previously installed record.

Return a publication candidate only after successfully installing it through the existing plain or endpoint-bound authority. Return no candidate on signing or install refusal. Preserve actual SSU2 address/key/role checks, independent endpoint equality, existing successful re-date behavior, and existing generation semantics. This does not activate the static-only NTCP2 installation API, introduce a configuration/profile, change dial scopes, advertise or claim an endpoint, alter dependencies/support inventory, or open any non-local socket.

## Verification and limits

Reuse Plan 679's actual controlled dual-session fixture to prove an unsupported endpoint-based re-date returns no candidate and leaves exact canonical bytes and generation unchanged; both transport sessions remain usable. Existing real plain and scoped dual re-date success fixtures remain unchanged. Actual endpoint-mismatch and wrong signer refusals return no candidate and preserve installed bytes. Run the focused existing publication, reachability and source boundary suites, formatting, Clippy and ordinary exact-head CI. Do not publish or run live I2P traffic.

Local Rust 1.95 locked/offline candidate: canonical dual-session unit fixture 1/1 and six existing integration/boundary suites 113/113 (NTCP2 posture 30, RouterInfo address 8 and boundary 32, re-date boundary 20, SSU2 reachability 7 and boundary 16). Strict targeted Clippy, formatter, diff and plan registry/number checks passed. Ordinary CI remains required.

This is not a complete single-owner succession contract. Subsequent work must serialize legitimate update/withdrawal and re-date across SSU2 self-publication, declared-host suppression, pump watch, floodfill and publication-cycle owners with the shared static-only NTCP2 authority, and distinguish transport owner readiness from listener state. An unactivated internal prerequisite is not a production dual-transport profile or public conformance evidence.
