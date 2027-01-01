# Plan 678 — Existing SSU2 product owner bind authority

Status: in-progress-existing-ssu2-product-owner-authority.

## Objective and evidence

A validated non-loopback SSU2 owner is unconditionally refused by the existing-daemon `ServiceProduct` constructor, even with no configured Destination groups, when I2PControl needs the shared manager. The router-only owner and the normal transport bind already have explicit scope authority; the product must consume that authority rather than re-apply the standalone loopback fixture restriction.

The 2027-01-01 authorized single normal-router trial of merged `3d5fa8446583f3d351eb04822645e64740821c8b` completed a successful HTTPS reseed (one source accepted, 77 bootstrap records) and exited with code 46 after bootstrap. It did not prove authenticated peers or the I2PControl listener. The source trace from `service_tunnels_active` through `build_normal_ssu2_owner` to `start_over_existing_daemon` identifies a guaranteed explicit non-loopback refusal at the latter gate; the discarded private raw log is not evidence of its exact emitted reason. No repeated live run is part of this plan.

## Scope and invariants

- Preserve the standalone `ServiceProduct::start` loopback-only gate, current default-off/public bind, dial, publication, advertise, transit and floodfill policies, and one SSU2 owner.
- A normal existing product must receive the actual bound owner, exact nonzero OS endpoint, matching normalized profile and bind/dial grants from the same construction and startup configuration. Public dial does not authorize public bind. Missing, mismatched and invalid authority must fail closed before provisioning and release the actual owner.
- No new sockets, listeners, addresses, services, roles or public traffic. The hosted synthetic nonloopback witness is a dedicated internal-only Docker CI lane, not local developer requirements, external interoperability or public participation. Explicit ignored test requires the designated isolated fixture and verifies no IPv4/IPv6 default route; ordinary tests do not execute it.
- No protocol/crypto/dependency/MSRV/support inventory change. ADR 0048's separate operator authorities, GUARDRAILS and the CONFORMANCE evidence boundary remain unchanged.

## Qualification

Reviewed immutable source candidate `dae607a9898f38b3c7e09e12c1024f4a26986284`, tree `9c7065d2804ff273436cb3fb301dee0847feed93`:

- Mac Rust 1.95 locked offline normalized authority test 1/1 and real existing loopback owner 4/4, including refusal and rebound of the original UDP socket. Full daemon lib 1277 passed, 0 failed, 3 existing ignored after building the four shipped fixture binaries; initial missing fixture binaries were an environmental prerequisite, not a passed run.
- Exact contained Linux scratch CI [53202101322](https://github.com/dbowm91/i2pr/actions/runs/53202101322) job `164751378246`: build and fixture green on immutable source candidate; binary SHA256 `346d33ed18234e00a9785cb110af29fbd2e27f6a77d9dd16b79b0855831ea737`. Verified one isolated container, internal-only network, no published host ports/credentials, nonroot, actual explicit nonloopback bind, no default route. Actual `normal_owner_starts_over_authorized_operator_bind` 1 passed, 0 failed, 0 ignored under explicit test selection; no configured groups or public dial/advertise/publish; exact owner socket rebound and container/network removed.
- Mac `cargo fmt --all -- --check`, `cargo clippy --locked --offline -j2 -p i2pr-daemon --lib --tests -- -D warnings`, and plan-number/registry-drift checks passed. Run native ordinary CI and the dedicated isolated-owner workflow on the final exact candidate. Recheck main and source tree provenance before any acceptance. Do not close until ordinary final-head evidence and the dedicated positive witness are green.

No external peer session, live Prop170 metric, inbound reachability, ELS2, advertised role or full conformance claim. An explicitly authorized subsequent normal-router live qualification is separate and requires its own reviewed profile and bounded evidence; no automatic public retry.
