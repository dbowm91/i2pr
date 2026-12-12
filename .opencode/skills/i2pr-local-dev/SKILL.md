---
name: i2pr-local-dev
description: Work on the local product path of the i2pr Rust I2P router — M6 destinations/garlic/LeaseSet2/Streaming, M7 SAM 3.1, M8 SSU2, M9 I2CP, M10 service tunnels (12 kinds), M11 transit tunnels, M12 floodfill, Proposal 170 I2PControl, the loopback router console, the addressbook and outproxy seams, and ELS2/Red25519 encrypted LeaseSet2. Load before touching product/SSU2/SAM/I2CP/I2PControl/console/tunnel/transit/floodfill code. Current plan authority lives in plans/registry.md and plans/closure/, not in this skill.
---

# I2PR Local Development

The local product/SAM/SSU2/I2CP/I2PControl execution side of the router.
Historical mixed-router NTCP2 work remains separate acceptance debt. For plan
registration and closure load `i2pr-planning`; for doc/ADR navigation load
`i2pr-architecture`; for the closed NTCP2/rootless/Multipass lanes load
`i2pr-historical-lanes`.

**Status authority is not in this skill.** Read `plans/registry.md` for current
work and `plans/closure/<subsystem>/<newest>-status.md` for the authoritative
token. Do not copy a status token into this file: an earlier ledger here went
~90 plans stale while the closure records moved.

Plan 236 is closed at `P236-C-JAVA-RESPONSE-EMISSION-OBSERVABILITY-GAP`: its
source-lock and test-only classifier live in the mixed-router harness. Do not
treat the returned Java socket as response emission, and do not touch
production Streaming/tunnel/NetDB code unless a new plan proves exact inbound
TunnelData. M6 Java full-router compatibility is **retained nonblocking debt**
under ADR 0026 — it gates nothing.

## Current authority

Read the live index, not this file. In order:

1. `plans/registry.md` — roadmaps, milestone authorities, ready plans,
   blockers. Maintained with the code.
2. `plans/subsystems/<subsystem>-roadmap.md` — the workstream and its
   milestone table. One roadmap per subsystem; derive the set with
   `ls plans/subsystems/*-roadmap.md`.
3. `plans/closure/<subsystem>/<newest>-status.md` — **authoritative**. The token
   there beats this skill, the registry prose, and `specs/support.toml`.
4. `specs/support.toml` + `specs/CONFORMANCE.md` before claiming any support.

There is no single "active plan": authority is milestone-keyed with parallel
lanes. Never cache a token from the registry in a skill.

Do not rebuild a working subsystem without a concrete defect. Its authoritative
design record is the per-crate deep-dive plus the closure record, and those are
kept current in a way this file is not.

## Evidence-integrity rule

No required final row may be marked passed because another plan or status says
it passed. A row derives from a command or test that actually ran.
`tests/integration/sam/run-independent.sh` derives required SAM rows from
executed commands, and `scripts/check-sam-acceptance-evidence.sh` is enforced in
routine Linux CI and the manual SAM external workflow. Do not weaken either to
make CI pass.

Environment-gated tests are `#[ignore]`-gated: an ordinary run compiles and
skips them, an explicit run selects `--ignored --exact`, and a missing
environment **fails**. Forbidden: missing-env early return or success, CI
executable-name filtering, `|| true`, `continue-on-error`, fake peer env, broad
crate exclusion, early-return-success, and production wire changes made to go
green.

An external test that is skipped because no peer exists is **not** an
external-interoperability pass.

## Reference pins (frozen)

```text
i2pd
  version: 2.61.0
  repo: PurpleI2P/i2pd
  pin: 635b013a612ff47278ef02acf8580a28e10e26c5
  role: mandatory independent SSU2 reference

Java I2P
  version: 2.13.0
  repo: i2p/i2p.i2p
  pin: 9134f808337b401e8e53c73734c81fab04280c9d
  role: preferred secondary; nonblocking if narrow unprivileged orchestration is disproportionate

i2psam
  repo: https://github.com/i2p/i2psam
  pin: b80ecd487f7b8d1a743a1f40337b2eb0caaae6ac
  role: counted external client

i2plib
  repo: https://github.com/l-n-s/i2plib
  pin: 6edf51cd5d21cc745aa7e23cb98c582144884fa8
  role: counted qualified SAM-surface substitute

libsam3
  repo: https://github.com/i2p/libsam3
  pin: 7d6e658798baec31394c5685f9583343cc00900b
  role: built/probed, not counted
```

Do not patch or vendor external routers or clients. Raw reference logs are
never evidence; only sanitized counts and hashes reach evidence files. Change a
pin only under a new plan-of-record.

## Environment contract

```text
root/sudo                          = no
Linux namespaces                   = no
Docker                             = no
VM/Multipass                       = no
systemd                            = no
public I2P network                 = no
localhost TCP                      = yes
localhost UDP                      = yes
exact-pinned external i2pd process = yes, dedicated SSU2 lane only
routine CI external peer           = no
manual GitHub external lane        = yes
```

M6 Java full-router compatibility is the exception that is *not* runnable here:
it needs an exact-pinned Java 2.13.0 cache and the dedicated M6 interop lane, and
it is retained nonblocking debt. Do not reconstruct it from a local checkout, and
do not relabel its result.

## Development commands

**The routine floor is `AGENTS.md` and only `AGENTS.md`.** Do not maintain a copy
here — an earlier copy silently lost six entries, including two
boundary/evidence checkers. Read the floor there and run it verbatim. Use
`--test-threads=1` locally for the `i2pr-daemon`/`i2pr-runtime` loopback suites.

Two things the floor makes easy to miss:

- `python3 scripts/check-global-plan-number-uniqueness.py` is a `.py` script.
  Running it with `bash` garbles it and exits 2, which reads like a failure
  rather than a misuse. The same is true of every other `.py` checker.
- A green floor is not full coverage. The open holes are in `AGENTS.md` →
  "Known checker gaps": `tools/i2pr-interop` is outside
  `check-runtime-boundaries.sh`, and that script's Tokio-manifest rule cannot
  fire against this repo's `tokio.workspace = true` style, so its allowlist is
  stale.

The floors below are **subsets scoped to a milestone**, not the routine floor.

Focused SAM floor:

```text
cargo test --locked -p i2pr-api --all-targets
cargo test --locked -p i2pr-client --all-targets
cargo test --locked -p i2pr-daemon --test sam_loopback
cargo test --locked -p i2pr-daemon --test sam_plan146_reference -- --test-threads=1
cargo test --locked -p i2pr-daemon --test sam_stream_product
cargo test --locked -p i2pr-daemon --test sam_stream_independent
cargo test --locked -p i2pr-daemon --test sam_stream_raw_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test sam_stream_self_composed -- --test-threads=1
cargo test --locked -p i2pr-daemon --test sam_forward_naming -- --test-threads=1
```

Focused SSU2 floor:

```text
cargo test --locked -p i2pr-transport --all-targets
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-runtime --lib
cargo test --locked -p i2pr-runtime --test ssu2_local -- --test-threads=1
cargo test --locked -p i2pr-runtime --test ssu2_peer_relay -- --test-threads=1
bash scripts/check-ssu2-vectors.sh
```

Focused I2CP floor:

```text
cargo test --locked -p i2pr-api --all-targets
cargo test --locked -p i2pr-api --test i2cp_vectors
cargo test --locked -p i2pr-daemon --test i2cp_loopback -- --test-threads=1
cargo test --locked -p i2pr-daemon --test i2cp_message_data_plane -- --test-threads=1
cargo test --locked -p i2pr-daemon --test i2cp_final_acceptance -- --test-threads=1
cargo test --locked -p i2pr-daemon --test i2cp_adversarial_matrix -- --test-threads=1
cargo test --locked -p i2pr-daemon --test i2cp_resource_matrix -- --test-threads=1
bash scripts/check-i2cp-vectors.sh
bash scripts/check-i2cp-acceptance-evidence.sh
```

Focused M10 service-tunnel floor:

```text
cargo test --locked -p i2pr-service-tunnels --all-targets
cargo test --locked -p i2pr-daemon --lib destination_streaming
cargo test --locked -p i2pr-daemon --lib config
cargo test --locked -p i2pr-daemon --test service_tunnels_foundation -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_generic_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_http_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_socks5_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_irc_client_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_irc_server_product -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_final_acceptance -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_adversarial_matrix -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_local_roundtrip -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_independent_application_clients -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_application_remote_qualification -- --test-threads=1
bash scripts/check-service-tunnel-boundaries.sh
bash scripts/check-service-tunnel-acceptance-evidence.sh
```

Focused router-console floor:

```text
cargo test --locked -p i2pr-console --all-targets
cargo test --locked -p i2pr-daemon --test console_loopback -- --test-threads=1
bash scripts/check-console-boundaries.sh
bash scripts/check-console-browser-security.sh
```

The console is **experimental, loopback-only, disabled by default, and
non-advertised** — it is absent from `specs/support.toml`. When
`[console] enabled = true` the daemon registers a `router-console` listener
service, normalises the bind to loopback, and serves the embedded assets;
nothing else in the router depends on it.

Focused M11 transit / M12 floodfill / Proposal 170 floor:

```text
bash scripts/check-m11-transit-boundaries.sh
bash scripts/check-m11-per-epoch-composition.sh
bash scripts/check-m11-transit-qualification-evidence.sh
bash scripts/check-m12-floodfill-qualification-evidence.sh --self-test
bash scripts/check-m12-floodfill-boundaries.sh --self-test
bash scripts/check-i2pcontrol-acceptance-evidence.sh
bash scripts/check-service-anonymity-boundaries.sh
cargo test --locked -p i2pr-tunnel --all-targets
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-addressbook --all-targets
cargo test --locked -p i2pr-i2pcontrol --all-targets
cargo test --locked -p i2pr-su3 --all-targets
```

`i2pr-tunnel` and `i2pr-addressbook` have **no dedicated CI boundary script**,
so these are test-only safety nets, not boundary proofs.

SSU2 external lane (fail-closed; missing env must fail):

```text
cargo test --locked -p i2pr-runtime --test ssu2_independent -- --test-threads=1
cargo test --locked -p i2pr-runtime --test ssu2_independent \
  ssu2_independent_ipv4_interop -- --ignored --exact --test-threads=1
bash tests/integration/ssu2/run-independent.sh
bash scripts/check-ssu2-acceptance-evidence.sh
```

M10 remote application qualification (positive driver; needs the exact-pinned
i2pd cache and emits `manager-routing-decision`,
`http-streaming-established=true`, `http-remote-application-established`, and
`irc-remote-application-established`):

```text
cargo test --locked -p i2pr-daemon --test service_tunnels_application_remote_qualification \
  m10_positive_remote_http_and_irc_application_interop -- --ignored --exact --test-threads=1
```

## Coding rules

- No new unbounded channels/queues.
- Runtime/socket ownership stays in the daemon/runtime layers.
- The SSU2 central scheduler replaces a handshake's resend deadline with each
  new arm batch; never min-merge with a stale past value.
- SSU2 path migration must requeue unacked fragments through the bounded loss
  policy; never just clear sent provenance.
- SSU2 peer-test correlation is by nonce plus role/state, never by source;
  unsigned out-of-session corroboration never confirms direct reachability.
- SSU2 relay success proves firewalled, never direct; verify HolePunch against
  nonce-derived connection IDs before touching request state.
- SSU2 path challenges/responses are single-shot minimum-MTU control datagrams;
  never migrate on source change alone.
- Direction-A SSU2 handshake transcripts were corrected against an independent
  i2pd comparison. Do not revert them to match older i2pr-to-i2pr assumptions.
- OS CSPRNG for runtime material; deterministic randomness is test-only.
- Never log private destination material, SSU2 static/session keys, tokens, or
  raw payloads.
- No second private identity copy for SAM bridge ownership.
- Do not weaken M6 Streaming semantics for SAM tests.
- Do not weaken SSU2 authentication/RouterInfo/token/replay semantics for
  external interop.
- I2CP framing/session state stays in `i2pr-api` with no sockets, Tokio, timers,
  or task ownership; TCP/Tokio ownership stays in `i2pr-daemon`; destination
  behavior stays in `i2pr-client` (which must never depend on `i2pr-api`).
- I2CP decryption material stays non-`Clone`, redacted, and zeroized.
- `i2pr-api` runtime-neutrality is enforced by
  `scripts/check-runtime-boundaries.sh` (own section, grouped `use` trees
  normalised). Keep it that way; do not add sockets or Tokio there.
- Transit: `TransitParticipation::Disabled` is the enforced production state.
  Never enable transit or advertise it to make a test pass.
- Floodfill: never add a broad `caps=f` advertisement or a capability/version
  field to satisfy a peer's admission gate.
- ELS2/Red25519: type-5 LeaseSet storage and PSK/DH client authorization are
  in-repo and pq-free. Never add ML-KEM, never advertise
  `common.leaseset2-family`, and never imply i2pd or Java can verify it.
- Outproxy (Proposal 170): the provider policy and daemon route owner may only
  route through an I2P Streaming connection. Never add a direct clearnet socket,
  resolver, TLS client, plugin load, or process spawn.
  `scripts/check-service-tunnel-boundaries.sh` rules 9–11 enforce this, and
  `std::net::IpAddr` is deliberately allowed so the grammar can reject IP
  literals — do not "fix" that allowance.
- Addressbook: `i2pr-addressbook` is a no-I/O naming owner. Do not give it
  sockets, fs, or Tokio, and do not fork a second naming precedence
  implementation elsewhere.
- `i2pr-i2pcontrol` and `i2pr-addressbook` are runtime-neutral like `i2pr-api`:
  wire/domain only, no I/O.
- Router console: `i2pr-console` owns **no socket** and has **zero** workspace
  deps; `axum` is built without `tokio`, so the crate stays runtime-neutral. The
  daemon owns the loopback listener, the bind policy, and the
  `ControlDispatcher` the console reads from. Never give `i2pr-console` an
  `i2pr-*` edge, a socket, or a runtime.
- The console is read-only. `LocalConsolePrincipal` allows `RouterInfo` +
  `ClientServices`; never add `TunnelManager`, `AddressBook`, a mutating method,
  or an external I2PControl connection/password/token. Enabling the console must
  not require an I2PControl listener.
- `[console]` refuses a non-loopback bind at parse time, and requests must match
  an exact `Host` authority *including the port* — bare `localhost` is a 403.
  Browser-security headers are applied centrally; bypasses go through the local
  `redirect()`/`respond()` helpers, never `axum::response::Redirect`.
- Do not vendor Halloy or any other third-party GPL theme files into
  `crates/i2pr-console/assets/themes/`; the bundled palettes are original i2pr work.
- Do not claim I2CP behavior, sessions, listeners, or client interop from
  structural codecs alone.

## Final claim rules

Each claim below is traceable to a closure record, which is the authority for
which plans passed.

- SAM, I2CP, and service tunnels stay **disabled by default, loopback-only,
  experimental, and non-advertised**. I2CP has no `HostLookup`/`HostReply`.
- NTCP2 stays experimental and non-advertised; the daemon's NTCP2 is disabled.
  The closed lane's result is `protocol-defect-localized` at
  `noise_authenticated` — never a pass. See `i2pr-historical-lanes`.
- SSU2 public advertisement, public-network participation, broad router
  interoperability, IPv6 external interop, PQ v3/v4, and SSU1 remain
  unclaimed/deferred. Sessions stay classical X25519; publication stays pq-free.
- Transit stays non-advertised and `TransitParticipation::Disabled` is the
  enforced production state. M11 is a **one-family experimental qualification**,
  not general transit capability.
- No broad floodfill advertisement. M12 has no second-family qualification and
  no `caps=f` claim.
- M6 Java full-router compatibility is **retained nonblocking debt** (ADR 0026).
  No Java result is relabeled. `milestone6_interoperable` is `not-yet-claimed`;
  full two-family router conformance is not claimed.
- The Proposal 170 outproxy request path exists and is structurally guarded:
  `scripts/check-outproxy-request-path.sh` pins one `classify_client_target` for
  HTTP forward, CONNECT, strict-CONNECT and SOCKS5, a client-visible refusal, no
  expressible clearnet socket, and a single sealed-password open site.
  `crates/i2pr-daemon/tests/outproxy_loopback_wire.rs` is the loopback wire lane.
  It is still **not a capability claim**: no outproxy capability is advertised,
  and there is no direct clearnet fallback — none may be added.
- ELS2/Red25519 type-5 LeaseSets are implemented in-repo. i2pd and Java I2P
  verify **each other's** type-11 signatures and both reject i2pr's former
  strict-only form, with blinded public keys identical across all three.
  **Do not call that a reference defect**: Proposal 146/standalone Red25519
  frames HStar with domain and length while the Encrypted-LS2 specification and
  deployed Java/i2pd use randomized RedDSA without them (ADR 0032). The deployed
  ELS2-only profile is implemented and cross-verified against executed
  reference output; what is missing is **live** end-to-end cross-router proof.
  Until that lands, no interoperability is claimed and
  `common.leaseset2-family` stays `advertised = false`.
- Self-composed rows are never substituted for interop.
- Do not advance `advertised = true` without `specs/CONFORMANCE.md` evidence.

## Cross-references

- `AGENTS.md` — routine floor, hard boundaries, known checker gaps.
- `docs/architecture/overview.md` — crate index, data flow, capability snapshot.
- `docs/architecture/i2pr-<crate>.md` — per-crate deep dive.
- `../i2pr-architecture/SKILL.md` — ADR/plan navigation and doc-vs-source audits.
- `../i2pr-planning/SKILL.md` — registry/roadmap/closure mechanics.
- `../i2pr-historical-lanes/SKILL.md` — closed NTCP2, rootless, Multipass lanes.
- `plans/registry.md`, `plans/subsystems/`, `plans/closure/`.
