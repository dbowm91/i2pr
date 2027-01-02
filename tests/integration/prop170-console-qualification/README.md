# Isolated Proposal 170 console-client qualification

This unpublished, standalone test workspace is not a router component or a
console application. The production client remains runtime-neutral; the
production console and daemon dependency graph, defaults and authority are
unchanged. All dependencies here are development dependencies, and the library
exists only when built as tests. There are no binaries, public listeners,
external router sessions or live-network operations.

Run the same local gates as the isolated workflow:

```sh
python3 -B tests/integration/prop170-console-qualification/verify_fixture.py
cargo test --locked --manifest-path tests/integration/prop170-console-qualification/Cargo.toml -- --test-threads=1 --nocapture
cargo fmt --manifest-path tests/integration/prop170-console-qualification/Cargo.toml -- --check
cargo clippy --locked --manifest-path tests/integration/prop170-console-qualification/Cargo.toml --all-targets -- -D warnings
cargo deny --locked --manifest-path tests/integration/prop170-console-qualification/Cargo.toml --config deny.toml check advisories bans sources
```

## Evidence

- 13 worker tests: the production client's typed overview API and six
  scalar selectors, bounded coalescing and a
  single owner, bounded authentication/re-authentication and read exchanges,
  shared absolute deadlines, cancellation and cache-generation fencing,
  monotonic freshness/stale expiry, incomplete or unsupported projections.
  These tests use deterministic synthetic transports. The worker owns the
  absolute timeout and cache, while the reusable production client owns the
  read transaction and its cancellation guard.
- 7 HTTPS tests: explicit disposable CA and logical-name verification,
  loopback-only physical endpoint, no credential before verified TLS, no
  retry/downgrade/proxy/connection reuse. An exact 16 KiB bounded delimiter
  gate includes the status line and CRLFCRLF, holds bytes until the complete
  bounded head arrives, and leaves HTTP parsing to Hyper. It preserves
  coalesced body bytes, requires a single bounded nonzero Content-Length,
  rejects informational/ambiguous/malformed/framing/redirect cases, and
  requires a clean TLS EOF without successor bytes. Deadline and cancellation
  close held sockets. This is deliberately restricted to the I2PR listener
  envelope, not a general HTTP implementation.
- 1 actual I2PR control-listener test: construct and bind the real standalone
  service on ephemeral IPv4 loopback, using a disposable certificate and
  fixture-only password; exercise all six typed overview reads through the
  actual HTTPS path and owned worker. Unpublished network status is
  unavailable, and unpublished known/active counts currently produce a
  generic remote failure, not fabricated zero. Publishing synthetic owner
  counts produces the corresponding typed values; no real peer counts are
  claimed. Exactly 12 requests and connections, zero authentication failures,
  restored permits, and owned service shutdown.
- 5 donor policy tests: source-derived synthetic response/selector fixtures
  only. Explicit stock i2pd dialect allows its six overview selectors and six
  service selectors; missing, null, empty, and zero remain distinct. The
  service summary is not a full tunnel inventory. Unqualified Java stock and
  Java plugin-preview remain separate dialects. Canonical strict response-ID
  correlation is unchanged; null-ID failures fence the explicit donor
  session to reconnect-required rather than replaying an ambiguous request.
  No stock donor binary or service is contacted.

The fixture lock is independent of the root lock: its package identities
(name/version/source/checksum) must match the root lock apart from the fixture
itself and Hyper client-only transitive packages `want 0.3.2` and
`try-lock 0.2.5`, which have fixed checksums. The fixture dependency audit uses
the existing root advisory, ban and source policies.

## Provenance and limits

The source-derived donor fixtures are based on the exact i2pd source comparison
at [dispatch and errors](https://github.com/PurpleI2P/i2pd/blob/b71abb5dae96f3fee64bb0966c3bde0847f9b40d/daemon/I2PControl.cpp#L92-L95)
and [null-ID error paths](https://github.com/PurpleI2P/i2pd/blob/b71abb5dae96f3fee64bb0966c3bde0847f9b40d/daemon/I2PControl.cpp#L285-L310),
plus [handler selectors](https://github.com/PurpleI2P/i2pd/blob/b71abb5dae96f3fee64bb0966c3bde0847f9b40d/daemon/I2PControlHandlers.cpp#L29-L69).
This is not a claim about any shipped i2pd release. The
[Java plugin proposal implementation](https://github.com/i2p/i2p.plugins.i2pcontrol/pull/6)
and [open Proposal 170](https://www.i2p.net/en/proposals/170-i2pcontrol-expansion/)
are separate compatibility references.

This fixture exercises a narrow HTTP/1.1 fixed-length, connection-close
envelope and explicit CA/name verification. It does not prove general HTTP
framing, HTTP/2 or HTTP/3, SPKI pinning, PQC, certificate revocation,
production operation or third-party donor compatibility. It does not establish
full-router interoperability, console browser integration or proposal
completion. No raw credentials are emitted in test receipts; the fixture does
not claim that all HTTP/TLS internal allocations are zeroized.
