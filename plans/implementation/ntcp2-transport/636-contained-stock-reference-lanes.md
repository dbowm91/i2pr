# Plan 636 — safety-contained pinned stock NTCP2 reference qualification

## Outcome and authority
Plan 634/606 WP4 remains blocked until both official stock implementations
complete both controlled product roles, classical and hybrid, with authenticated
I2NP effects and reply correlation. Run the exact Plan 634 product baseline
`ad0eb11a399d894740b4c61b5f2ff9caeb617bd6`, with the exactly documented
inventory-only successor `71bfed77ca51f68d0c41173b2c8a6e091efc3a1a` as
the workflow baseline, on the isolated stock CI branch.
Do not change product source, packet behavior, peers, defaults, or advertisement.

The owner will run public-network qualification separately. GUARDRAILS.md
prohibits namespaces for routine acceptance; this explicitly separate lane uses
an unprivileged, loopback-only namespace solely as safety confinement to deny
unintended public-network traffic while running unchanged independent references.
It is not routine acceptance, live network evidence, or an anonymity claim.
Never bypass an unavailable host capability; preflight must fail closed before
any stock invocation (including the existing version check).

## Pins and provenance
- i2pd 2.61.0 official repo `PurpleI2P/i2pd`, annotated tag object
  `4fef5596f366be4b174a4d090d118e7679707a38`, peeled commit
  `635b013a612ff47278ef02acf8580a28e10e26c5`.
- Java I2P 2.13.0 official repo `i2p/i2p.i2p`, annotated tag object
  `3dce17b4ff55f8d7674d25eb3c742b9c84e2581e`, peeled commit
  `9134f808337b401e8e53c73734c81fab04280c9d`.
- OpenSSL 3.5.10 official repo `openssl/openssl`, annotated tag object
  `777d7e2866af4d21e9b1080c696ba5422b953d4f`, peeled commit
  `938b2b47eb2a7c2d12fd0f23aa14b560249883ca`. Used only to build the
  independent i2pd PQ-capable reference; no product dependency change.

Verify exact tag object type, object ID, peeled revision, tracked clean source
before and after building. This is a pinned official tagged-source build,
not a claim of authenticated GPG signer verification or official binary
reproducibility. System packages come from the runner's signed Ubuntu package
index; record package versions. Use the upstream i2pd Makefile through the
retained fetch script and confirm dynamic crypto resolves to the pinned
OpenSSL prefix. Java uses upstream Ant updater/preppkg with the exact tracked,
bundled GNU gettext/getopt code, avoiding a separate Maven or installer fetch.
Emit build artifact SHA256; do not upload router state, identifying hashes
or raw router logs.

## Execution and acceptance
The opt-in CI branch `work/pqc-stock-reference-lanes` runs two independent
jobs, each using the exact product baseline, and the classical/hybrid profile
pair. The only permitted deviations from the baseline are lane scripts,
workflow and planning entries. Source/build acquisition never starts a router.

Every reference build/version invocation and product-fixture execution is
preceded by a fresh safety preflight in its own namespace:
1. Verify the namespace differs from the outside namespace, exactly one active
   loopback interface, IPv4 and IPv6 route inventories have no default route,
   no gateway or non-loopback route.
2. Drop all inherited/permitted/effective/bounding/ambient capabilities and
   prohibit gaining privileges. Verify those exact protections.
3. Exchange a bounded local TCP and UDP marker on 127.0.0.1 in the same
   namespace before executing the child. A failed check prevents all child
   launches. Preserve the drivers' existing private topology, no-reseed,
   pinned artifact and I2NP/key-agreement acceptance constraints.

Compile I2PR once with locked dependencies; actual fixture execution uses
Cargo offline mode. Bound each invocation and stop its process group on
timeout. Do not repeat unchanged failed lanes or report exit-zero from a
missing/excluded reference. A failed namespace preflight is a blocked
environment, never a stock qualification pass.

## Verification
```sh
python3 scripts/interop/controlled-stock-pq-loopback.py --self-test
timeout --kill-after=10s 30s bash scripts/interop/run-contained-stock-pq.sh true
```
Then use the dedicated workflow. All four profile commands must pass and
retain existing product correlation, authenticated key agreement and positive
effects, not merely process launch. A stock lane that fails or cannot be
provisioned remains blocked with its exact reason. No default promotion,
independent ECIES matrix, public network or merge is implied.

Cloud preparation: both clean official tags peeled to the mandated commits,
and the installed Debian snapshot dependencies were acquired from authenticated
metadata without host system installation. This host permits namespace
creation but denies netlink operations even during a scoped preflight, so
loopback reachability cannot be verified here. No stock router fixture was
launched. Native runner preflight remains mandatory.

## Observed evidence and disposition — 2026-12-29

**Blocked:** the exact dedicated CI run 52617529866 on candidate
`fc21384b4447657861972866acfc2d56e67ec2ce` refused native confinement before
either reference was started. Jobs 162823329897 (Java) and 162823330563 (i2pd)
both reported `unshare: write failed /proc/self/uid_map: Operation not permitted`.
The stock build and product-gate steps were skipped. The cloud host separately
denied netlink setup; the harmless marker check demonstrated a failed
preflight does not execute a child. Do not retry an unchanged host
configuration or bypass host restrictions. A verified host with supported
native isolation is the next prerequisite.

Build-only stock preparation on the cloud succeeded without starting either
stock router. The exact i2pd 2.61.0 checkout remained tracked-clean after
upstream GNU Make (signed Debian snapshot Boost 1.83 and OpenSSL 3.5.10);
ELF SHA256 `c1286b01b46c9920a23f611114f52fa317e2d514c7fc3cefab96134c5a7cf032`.
Read-only ELF inspection confirmed EVP_PKEY encapsulate/decapsulate imports.
The exact Java 2.13.0 source built upstream Ant updater/preppkg with bundled
gettext/getopt inside a no-external-route namespace (no router execution);
manifest Implementation-Version 2.13.0-0, router.jar SHA256
`37d1fd7ca1cb6b075892cc3fbf18c265e33c2f8cbeca08ab44f0db89e70bad64`,
i2p.jar SHA256 `7a707bf27017c73d4d81ee70d4c423e5df3b22d2e01c382e2e8424b51b6460d9`.
The exact I2PR product daemon/interop build passed Rust 1.89/Linux.

Containment self-tests 4/4, shell syntax, YAML, workflow-validity guard,
tooling inventory, global plan ownership, plan registry drift and git whitespace
all passed locally. All four stock NTCP2 product sessions remain unexecuted.
No live network or independent interoperability claim.
