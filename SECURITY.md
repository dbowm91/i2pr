# Security policy

## Status, stated first

**i2pr is an experimental I2P router. It is not production-ready, and this
repository makes no anonymity or privacy claim.** The non-goals are not
fine print; they are the security posture: read `GUARDRAILS.md` and
`docs/adr/` before deciding that an absence of a property is a
vulnerability.

Supported versions: **none**. `0.9.62` is the development version on `main`;
there are no backports, no long-term-support branches and no security-only
releases.

## Reporting a vulnerability

Report privately. Do **not** open a public issue for a suspected
vulnerability, and do not send a working exploit to a public channel.

- Use the private security-advisory channel of the host that distributes this
  repository (for a GitHub-hosted mirror: *Security* → *Report a
  vulnerability*).
- If you are running a copy with no private channel, say so in the report and
  keep the description minimal in public.

Please include the affected crate and file, the exact commit, a bounded
reproduction, and whether the issue is reachable from a **remote peer**
(a wire message), from the **local operator's configuration**, or only from a
**local process that already shares the service user**. That last distinction
decides whether it is a vulnerability or a hardening gap.

## What is in scope

| Area | Examples |
| --- | --- |
| Wire codecs | unbounded allocation, integer overflow, non-exact decode, panic on hostile bytes in `i2pr-proto`, `i2pr-transport-*`, `i2pr-api`, `i2pr-su3`, `i2pr-netdb` |
| Secret handling | a `Debug`/`Display`/serialization path that prints private material, a secret that is `Clone`-able without cause, a secret not zeroized where the crate supports it |
| Bound enforcement | a queue, buffer, record or peer ceiling that a remote peer can exceed |
| Boundary bypass | a production crate that gains `tokio`, `std::net`, `std::fs` or a task where the architecture forbids it (`scripts/check-*.sh`) |
| Dependencies | a RUSTSEC advisory reachable in the locked graph — `cargo deny check advisories` is part of the routine floor and is **green**; a reported advisory we fail to triage is a defect |
| Local service boundary | a loopback listener reachable from off-host, an authentication bypass in the loopback console or I2PControl, a request that is not matched against an exact `Host` authority |

## What is not a vulnerability (by recorded decision)

- **The absence of anonymity guarantees.** No claim is made; that is the
  recorded posture, not a defect.
- **Experimental, non-advertised features that do not work.** NTCP2
  interoperability, managed-app v1 and the outproxy provider policy are
  documented as non-interoperating, non-advertised or unreachable. Their
  incompleteness is recorded in `specs/CONFORMANCE.md`, not hidden.
- **A loopback service with no authentication**, when the operator has enabled
  it and exposed it themselves. The listeners bind loopback by default and the
  console refuses a non-loopback bind at parse time; an operator who changes
  that has changed their own threat model.
- **The SSU2 `pq=4,3` parse tolerance.** It is parser tolerance only: the
  session stays classical X25519 and publication stays pq-free.
- **Timing or resource exhaustion on a build that is not using the shipped
  profile** (for example a debug build, or `-C target-cpu=native` with
  AVX-512 — see the advisory triage in
  `plans/closure/workspace-foundation/555-status.md`).

## What we do

- Every dependency advisory is triaged in the routine floor; the current
  state and the exact lock diff are in
  `plans/closure/workspace-foundation/555-status.md`.
- `#![forbid(unsafe_code)]` in the protocol, client, API and service crates;
  `unsafe_code` is denied workspace-wide.
- All network and disk bytes are treated as hostile and bounded; decoders are
  exact-consumption and return typed errors.
- The listeners bind loopback by default, and the packaging example disables
  every one of them (`packaging/i2pr.toml.example`).
