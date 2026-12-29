# Plan 637 status — offline independent signed LeaseSet2 codec proof

**Closure token:** `retained-offline-stock-ls2-codec-selection-proof`.

Retain the successful partial Plan605 WP5 evidence. Plan605 remains
blocked on actual independent hybrid/classical ECIES product sessions.
This is not a ratchet, KEM mixing, New Session/Reply, Streaming, network
publication, tunnel, stock router or public-network qualification claim.

## Exact evidence
- Java official 2.13.0 source pin
  `9134f808337b401e8e53c73734c81fab04280c9d` and i2pd 2.61.0 source pin
  `635b013a612ff47278ef02acf8580a28e10e26c5` both matched annotated
  release tag objects and tracked-clean checks. Exact source rebuilds used
  the locally authenticated Debian 2026-12-21 snapshot dependencies
  (OpenSSL 3.5.10, Boost 1.83, JDK 21.0.13.1/Ant 1.10.15).
- Fresh local copies built and all pure codec fixtures executed inside a
  distinct namespace with only loopback interface (no external routes),
  all five capability sets zero and no-new-privileges. No loopback
  reachability was required; no router or session was started.
- Stock Java independently signed [6], [6,4], [4] LS2 records; both exact
  stock i2pd PQ-capable library parser with explicit preferred type 6
  and unchanged I2PR Rust1.89 codec/selector accepted and chose 6/6/4.
  All three signature-flipped records refused in both readers. Product
  codec verified type-4 identity, identical static key, wire order and
  byte-exact roundtrip. All three fixtures remained temporary private
  scratch; no raw bytes, identifiers, keys or stock logs retained.
- Full fresh-copy predecessor runner finished exit 0, printed
  `offline signed LS2 codec/selection matrix passed (not ECIES session
  interoperability)`. Fresh stock artifact hashes:
  - i2pd libi2pd.a SHA256
    `16d8d7799a90137bc9b991ae96fcdbfb0f3ec0f7570994ec20347d9895442e94`.
  - Java i2p.jar SHA256
    `d3d79733b89ef172ff3911a46c9e6384d07747ddf9b9d468cc9a6e4689099939`.
  - Java router.jar SHA256
    `a457ea03ca212ffa281a4097a42d177d46ad12a23ae15f6fcacac958baef7ff7`.
- Exact staged source `60cdbb9a8099081c27664bbf1fc1526431a6efe5`:
  all three Java/C++/Rust helper files compared byte-identical to the full
  successful runner execution. Final shell-only narrowing makes a git
  status command failure propagate, and makes the manifest version failure
  independent of Python assert settings. Exact source/tag checks pass and
  wrong tag/status error refuse; exact Java manifest version passes and
  wrong version exits 2. Shell syntax, Rustfmt1.89, global plan ownership,
  plan registry drift, tooling and workflow validity, whitespace passed.
  Do not represent the expensive fresh-copy predecessor run as an exact
  replay of those final shell guards; one later exact replay was stopped
  before fresh stock compilation to avoid redundant resource use.

## Reproducible final replay
```sh
I2PR_PLAN637_I2PD_SRC=/path/to/pinned/i2pd \
I2PR_PLAN637_JAVA_SRC=/path/to/pinned/java \
  bash tests/integration/m6-interop/run-pinned-stock-ls2.sh
```
Run on a host with verified native isolation, exact tag objects and signed
build dependencies; absent capabilities fail before fixture execution.
The final wrapper full replay is a pending independently reproducible gate.
The observed narrow codec proof stands, but actual controlled independent
stock ECIES session qualification remains separate and open.
