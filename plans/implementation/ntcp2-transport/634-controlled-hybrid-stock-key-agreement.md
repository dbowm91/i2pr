# Plan 634 — authenticated NTCP2 key-agreement evidence against stock routers

## Outcome and invariants

Prepare Plan 606 WP4 for explicit controlled hybrid qualification using the retained
Plan 468/469 i2pd and Plan 470 Java router-product drivers. Preserve the independent
I2NP store/reply and initiator lookup/reply gates. A same-code handshake, a
RouterInfo hint, a feature flag, or a TCP connection is not interop.
Governed by GUARDRAILS.md, specs/CONFORMANCE.md, and Plans 605–607.

The pins are i2pd 2.61.0 commit
`635b013a612ff47278ef02acf8580a28e10e26c5` and Java I2P 2.13.0 commit
`9134f808337b401e8e53c73734c81fab04280c9d`. At the i2pd pin, Config.cpp and
RouterContext.cpp expose `ntcp2.version=4` when OPENSSL_PQ is compiled;
Crypto.h gates that on OpenSSL >=3.5 or LibreSSL >=4.3. RouterInfo.cpp serializes
`pq=4` on the signed address. At the Java pin, NTCPTransport.java uses
PQ_INT_VERSION=4 and publishes `pq=4` for the listening address. A version string
alone does not qualify the build.

No reference modifications, public network, new listeners, crypto changes,
default changes, or protocol support promotion. Only bounded sanitized
key-agreement and link-generation metadata is recorded; no keys or payloads.
Use the existing controlled-loopback product paths and disposable state.

## Implementation

1. Record completed ML-KEM-768 secret mixing on the consuming transcript after
   the protected SessionCreated options operation succeeds. Retain typed key
   agreement only in the authenticated result, and emit it on successful
   frame-owner admission.
2. Extend signed RouterInfo summaries with a boolean for NTCP2 `pq=4`.
3. Add explicit hybrid and classical control command lines to the stock product
   harnesses. The classical control disables local opt-in while requiring the
   stock address to advertise `pq=4`. The hybrid lane requires both sides to
   advertise `pq=4`; each expected role must have a nonempty set of matching
   promoted generations, all with completed X25519+ML-KEM-768. Any mismatch,
   missing event, or classical fallback fails the gate.
4. Keep the existing authenticated I2NP product-effect and reply-correlation
   conditions; Java retains fresh process generations per role. Preserve timeout
   and process cleanup and the existing pin preflight.
5. Exercise ordinary classical, hybrid, disabled-hybrid refusal, and data-key
   compatibility in local tests. The independent stock lanes must still run.

## Verification

```sh
cargo test --locked -p i2pr-transport-ntcp2 --test handshake
cargo check --locked -p i2pr-runtime -p i2pr-interop
python3 -m unittest discover -s tests/integration/ntcp2/harness -p 'test_ntcp2_key_agreement.py'
python3 -m unittest discover -s tests/integration/ntcp2/harness -p 'test_plan468_inventory.py'
python3 tests/integration/ntcp2/plan468_private_netdb.py --key-agreement classical
python3 tests/integration/ntcp2/plan468_private_netdb.py --key-agreement hybrid
python3 tests/integration/ntcp2/plan470_java_ntcp2.py classical
python3 tests/integration/ntcp2/plan470_java_ntcp2.py hybrid
```

Use the exact unchanged stock artifacts in the existing driver cache locations.
If an executable or PQ-capable stock signed address is unavailable, stop with
the named missing prerequisite. All four commands must pass separately before
WP4 may close. Independent ECIES/SSU2 and public qualification remain separate.
