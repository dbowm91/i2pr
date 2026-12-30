# Plan 637 — offline independent signed LeaseSet2 codec and selection matrix

## Objective and boundaries

Prepare a strictly narrower part of Plan 605 WP5: independently demonstrate
stock-produced LeaseSet2 type 6-only, 6+4, and type 4-only wire records,
signature validity, and key selection. Use exact official Java I2P 2.13.0
serializer/signature code and exact official i2pd 2.61.0 parser with a
PQC-capable build. The unchanged I2PR codec must verify, round-trip each
record exactly, and select 6, 6, 4 respectively. Every parser must reject an
altered signature. Identity certificates remain type 4; the fixture reuses
the same session X25519 static public key among the three cases.

This is **not** ECIES session establishment, KEM mixing, New Session/Reply or
Streaming interoperability, LeaseSet network publication, tunnel evidence,
or live network qualification. Plan 605 WP5 remains blocked on actual
independent controlled product sessions. Nothing is advertised. No product
changes, stock source patches, host privilege changes or public contact.
The references are pure library/serializer fixtures, not router processes.

## Exact sources and reproducibility

Use official source checkouts with the annotated tag objects and peeled
commits already recorded in Plan 636:

- i2pd 2.61.0, `https://github.com/PurpleI2P/i2pd.git`, tag object
  `4fef5596f366be4b174a4d090d118e7679707a38`, commit
  `635b013a612ff47278ef02acf8580a28e10e26c5`.
- Java I2P 2.13.0, `https://github.com/i2p/i2p.i2p.git`, tag object
  `3dce17b4ff55f8d7674d25eb3c742b9c84e2581e`, commit
  `9134f808337b401e8e53c73734c81fab04280c9d`.

Acquire those exact tags from the official repositories before fixture
execution. Verify the tag object and commit identity; no claim of independent
GPG signer verification. Install/prepare stock build dependencies from
authenticated package metadata: JDK and Ant/gettext, C++ compiler, Boost,
zlib and PQ-capable OpenSSL >=3.5 or LibreSSL >=4.3 headers/libraries.
The local build used signed Debian snapshot packages, Boost 1.83,
OpenSSL 3.5.10 and JDK 21.0.13.1/Ant 1.10.15.

```sh
I2PR_PLAN637_I2PD_SRC=/path/to/pinned/i2pd \
I2PR_PLAN637_JAVA_SRC=/path/to/pinned/java \
  bash tests/integration/m6-interop/run-pinned-stock-ls2.sh
```

The runner validates source origins, tag objects, commits and tracked clean
status, builds the Rust test before entering offline confinement, creates
fresh local clone copies of the exact Git objects (no stale reference build
outputs), and runs unmodified upstream builds and fixture programs without
external routes. It uses unprivileged user/network namespace safety
confinement, not routine acceptance; no host privilege escalation or
loopback setup is required because no socket or router is needed.
It verifies distinct namespace, loopback-only interface inventory, no
external/gateway routes and zero process capabilities plus no-new-privileges.
If unavailable, fail closed; do not bypass a host security setting.

The Java helper creates fresh private ephemeral signing/static key material
in memory, signs and stock-verifies all three LS2s, writes only their
public serialized LS2 bytes in a mode-0700 temporary fixture tree. The
i2pd helper uses its stock `LeaseSet2` parser with preferred ML-KEM-768,
asserts exact parsed length, signature validity and matching key type, then
rejects a signature flip. The ignored Rust test decodes these exact bytes,
verifies each signature, checks identity/key order/unchanged static key,
exact round-trip, selector result and signature rejection. An explicit
ignored test is fail-closed without the fixture directory. Report only
sanitized shape/key selections and build artifact digests; remove scratch
on exit; no private/public identity or raw fixture material persisted in
Git or uploaded.

## Existing observed local proof (partial)
The exact annotated stock sources were fetched and built unmodified.
Java upstream Ant updater/preppkg output verified `Implementation-Version:
2.13.0-0`; both stock builds and their artifacts are recorded in Plan636.
In a no-external-route namespace (no router), the Java stock serializer
signed 543/579/543-byte LS2s. The exact stock i2pd library parser selected
6/6/4 with preferred ML-KEM-768 and refused all three altered signatures.
The unchanged I2PR Rust 1.89 codec/selector integration test passed
(1/1 matrix, all three exact wire round trips, signature verification,
identity type 4, unchanged static key, 6/6/4 selection, signature rejection).
The fresh-copy offline runner subsequently passed end to end; see the
retained evidence record for the exact local execution and the final narrow
fail-closed guard hardening. An exact final runner replay is a reproducible
pending gate, not necessary to identify the observed partial codec proof.
No independent router session qualification claimed.

## Stop conditions
- Missing or mismatched exact source tags, missing PQ-capable i2pd build,
  missing stock artifacts or namespace capability: fail closed.
- Any key shape, signature, exact round-trip or selector mismatch: fail.
- No public router, no daemon, no version substitution, no weakening
  signature checks or fallback semantics.
