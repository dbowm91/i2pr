# Plan 669 — Controlled Java ELS2 requester readiness

Status: active, test-infrastructure corrective only. Baseline: `483d598126bab163eb6aa4833e2ac2e3ff4270fd`.

## Authority and boundary

Plan 479's executed profile B is a genuine controlled Java candidate-selection
receipt: stock Java 2.13.0 at `9134f808337b401e8e53c73734c81fab04280c9d`
observed truthful `fN` and `L` i2pr records, selected the eligible candidate
for its local-RouterInfo Store, and obtained an authenticated accepted effect
only there. Profile A attributed a Store among two healthy floodfills. Reuse
the exact controlled capacity configuration, source pin, role-shaped
RouterInfo checks, read-only diagnostic selectors and stock-owned request
path in `tests/integration/ntcp2/plan479_java_comparator.py`.

This proves a controlled candidate can be eligible, not that a different
Java client queried its blinded LeaseSet key. Plan 479 explicitly does not
satisfy normal-role Plans 433/436/437. Plan 413's stated execution gate is
unchanged. Plans 375/377/378 and the support inventory remain blocked.
An eventual independently scoped controlled diagnostic can use Plan 479
as a prerequisite, but must establish fresh same-run selection and actual
blinded-key request/response evidence. It is not a Plan 413 execution or
a substitute for its hard dependency.

## Correct the reusable requester

The exact-pinned stock Java source
[`SAMv3Handler.java` lines 326–354 and 380–394](https://github.com/i2p/i2p.i2p/blob/9134f808337b401e8e53c73734c81fab04280c9d/apps/sam/java/src/net/i2p/sam/SAMv3Handler.java#L326-L394)
closes the session and removes its ID when the owning control handler dies.
Its STREAM constructor blocks while building tunnels (lines 489–524).
The existing Plan 412 helper closed that control socket immediately after
success, and its initial 30-second socket timeout silently overrode later
240/300-second readiness budgets. It also treated any occurrence of
`RESULT=OK` as success, even inside an error message, and accepted a
payload substring while hashing a different request literal.

Keep the control socket alive through the separate STREAM CONNECT and
one-shot application exchange. Bound each I/O phase by a monotonic deadline;
validate configuration before opening a socket; require actual status tokens
and the exact expected response ending at EOF. Report only categorical
status and integrity digests under the new v2 helper receipt schema. No
transient destination text is retained. A non-EOF server is not a qualified
one-shot fixture. This helper is not itself an ELS2 proof.

The STREAM-only helper opens no UDP listener. Preserve Plan 411's exact
diagnosis: any future DATAGRAM or PRIMARY helper must use an explicitly
selected available loopback UDP port distinct from every router's UDP port
and from 7655 (`sam.udp.host=127.0.0.1 sam.udp.port=<port>`), hold the
reservation until immediately before the stock bind, and fail the attempt
on collision. No DATAGRAM helper is needed in this scope.

## Qualification and stop

Run the executable helper self-test using synthetic local socket pairs:
ordinary success, control lifetime, exact request digest, wrong-status
and prefix/suffix payload rejection, bounded absolute deadline and invalid
configuration with zero dials. The ordinary CI executes this without a Java
router, reference build, public peer, or real credentials. Reintroducing
early control close, status substring acceptance, or payload substring
acceptance must fail the test.

The controlled Java/ELS2 execution remains unperformed. Before a
separately registered one-attempt controlled diagnostic, require exact
stock source and built artifacts, an isolated loopback-only process mesh,
fresh independently healthy Java relay queues and truthful eligible F
rate/share gates (Plan 479 N: 262144 B/s each direction, share 50,
131072-byte burst). Require stock-observed F tier and selection for the
actual blinded routing key, real owner publication/Store acknowledgement,
actual F blinded lookup and correlated type-5 response, successful
Java decrypt/inner LS2 validation, and exact payload. No seeded record
alone, patched stock jar, decoded injection, public traffic, or local
shortcut can satisfy this. A typed first missing transition stops the
attempt. Artifact carries only bounded categorical/hash evidence and no
raw key/log material. Do not consume Plan 279's spent budget.

No product code, protocol, trust policy, public capabilities, Plan 437
closure, or full Proposal 170 conformance change. Remaining Java publisher,
PSK/DH, secret/negative/persistence/rollover rows remain separately gated.

The first ordinary CI exposed a pre-existing inventory-derivation weakness:
a blank separator before the new standalone helper step caused the previous
planning unittest step to vanish from the checker count. Recompute the
existing named run-command inventory structurally, distinguishing literal
run blocks and inline commands from comments and metadata. Exclude the
PyYAML-provisioning comment's checker reference, which is not an invocation.
Keep the actual helper step and all other CI gates unchanged; regression
controls cover both blank separators and comment/metadata false positives.
This infrastructure-only correction does not change any Java execution gate.
