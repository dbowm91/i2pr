# Scoped DurableStore candidate contract

Status: offline protocol and single-owner, in-memory qualification model only
(Plan 674). No managed-app or daemon service is registered, no manifest
capability is grantable or advertised, and the current app/manager protocol
minor ceilings remain unchanged.

## Ownership and negotiation

The host derives the stable store scope from the already verified publisher
SHA-256 fingerprint and AppId. Launch instance and owner epoch fence the
session but are not storage keys. A committed administrator policy generation
must match the trusted provenance, and the signed manifest request and
administrator grant must both exist. The candidate requires exactly app
minor 3 and manager minor 2; any other pair is denied. This is a proposed
negotiation gate, not a change to the existing wire or grant list. The
non-serializable candidate attribution is not authentication or a live grant.

A later owner must keep broker data outside the existing guest-writable
`managed-apps/app-data/<publisher>/<app>` tree, for example in a private
host-owned sibling namespace. Guest inputs cannot select a path, publisher,
AppId, database, schema migration, arbitrary SQL or another principal's
namespace. The intended first closed host adapters are IRC and Mail, selected
by trusted policy rather than by guest-supplied code. Existing AppHost
process, Secured syscall and Proposal 170 ownership boundaries stay intact.

## Offline vocabulary

The experimental version-1 JSON envelope carries a nonzero existing request
ID and a closed typed command. A response echoes that request ID. These are
separate from mutation operation IDs, which identify the status receipt. No
message is routed through the existing manager; no new stream implementation.
Numeric record slots in this fixture are synthetic identities, not the final
IRC or Mail application schema.

- Read uses a bounded slot, offset and maximum bytes; reply is a revision,
  offset, bounded data and end-of-record indicator.
- BeginReplace conditionally reserves one complete record against its current
  revision (zero for absent), a nonzero operation ID and bounded relative
  timeout. Host monotonic time sets the deadline.
- Append requires the exact contiguous offset; Commit requires all declared
  bytes and publishes one complete revision; Abort rolls back only staged
  material. Status returns NotStarted, Staged, RolledBack or Committed with
  revision. A lost submitted mutation reply is Unknown, never inferred
  rollback or success. Do not replay an operation.
- Wrong generation/owner instance, explicit revocation or a newer host
  owner epoch fences the old session; pending data is discarded, past
  terminal receipts retained. The in-memory model is not a process-restart
  durability witness.

Both request and response strictly reject oversized or unknown shapes, extra
fields, duplicate fields, incompatible versions and invalid lengths. This
fixture uses at most 16 KiB wire envelopes, 2 KiB JSON chunks, 64 KiB records,
eight numeric slots, one staged mutation, sixteen terminal receipts, four
scopes, 128 KiB logical bytes per scope and 256 KiB logical bytes total.
Quota charges existing bytes plus declared staged bytes before admission,
including a replacement's old record. A full receipt ledger refuses new
operations rather than evicting live status. These deliberately small fixture
ceilings are not proposed production disk quotas, allocator limits or Mail's
25 MiB content allowance. Future streaming transport uses bounded data frames
rather than oversized JSON. The host, not a guest clock, owns time.

## Why not run existing databases in the guest?

IRC's current SQLCipher store starts a blocking OS worker, even for an
in-memory database. It already exposes typed requests and explicit unknown
commit outcomes, and preserves durable history, FTS and cursors. Mail uses
synchronous SQLite plus immutable SHA-addressed content files and durable
UIDL/outbox state; interrupted SMTP DATA is not automatically replayed.
The Secured app profile currently grants a per-app writable directory but
forbids thread creation and lacks SQLite's required write/truncate syscalls.
Do not widen that profile to make existing database engines work.

Use trusted host-side closed operation adapters to reuse these behaviors,
with one owner per scope, bounded per-scope/global admission, independent SAM
and control pump, explicit status and no arbitrary guest SQL or file access.
A future generic transactional record interface is separate from these
reference adapters. This synthetic model deliberately does not implement
either application store.

## Next qualification gates

1. Version the actual AppHost/manager capability and independently test
   administrator authorization and old peers. Implement scoped host-only
   directory/open ownership, no guest path selectors, and bounded worker
   admission distinct from SAM/control backpressure.
2. Qualify atomic durable transactions, persisted operation status,
   quotas including WAL/staging/orphans, restart and revocation before/after
   commit, independent clocks and stalled disk. The current strict synthetic
   model proves only logical ownership/capacity and mutation outcomes.
3. Qualify unique per-app encrypted storage keys outside guest data. Reuse
   IRC's explicit SQLCipher key policy without plaintext fallback; Mail
   metadata and blob confidentiality require their own vetted design.
   Keep mail transport credentials a separate typed authority. No key
   derivation from router identity; no secret logs.
4. Signed static Secured x86_64/aarch64 dual-publisher/same-AppId fixtures,
   denied missing grants, independent SAM liveness, actual storage adapter
   restarts/atomic failure/wrong key, bounded admin backup/restore/delete.
   No live/public network, generic filesystem, app code installation on
   host, or sandbox change.

## Plan 677: offline synthetic persistence witness

A separate Linux/macOS-only host test fixture in
`crates/i2pr-app-proto/tests/fixtures/durable_store_persistence.rs` owns a newly
created private fixture directory and one exclusive owner lock. It is included
only in the unit-test build as a child of the private, already test-only
model to exercise its actual internal snapshot state without making that
state public. The neutral crate's source tree contains no filesystem or
thread implementation, and non-test builds cannot compile the fixture. It is not connected to AppHost or
the SDK. The worker accepts only typed internal model operations carrying the
existing candidate grant, with four pending jobs plus one active operation,
and no guest-facing filesystem selector. Its one-shot tickets distinguish
canceled before start from uncertain started/lost mutation outcomes. Stop
cancels waiting jobs; active disk work is not forcibly interrupted.

A canonical bounded snapshot stores the publisher/AppId scope, owner epoch,
policy generation, record revisions and terminal operation receipts. At most
2 MiB per snapshot, plus at most one equally bounded temporary snapshot.
Staged payload bytes remain memory-only; their operation ID is recorded so
restart rolls it back. Restore validates the single snapshot, never silently
initializes missing or malformed state, retains committed receipts, resets
the monotonic clock, and leaves all sessions inactive until a strictly newer
epoch activates them. The existing model enforces logical scope/global byte
and receipt caps; this is not a generic database or production disk quota.
The worker deliberately snapshots each operation in this small fixture, not
a proposed high-throughput application backend.

The directory and files are mode 0700/0600, same directory UID, regular
single-link files, explicit no-follow and nonblocking open flags, and exact
named-object/owned-handle checks. The stable host-created parent is trusted;
no guarantee against a same-UID attacker rewriting the directory, untrusted
ancestor traversal, ACLs or an adversarial filesystem is implied. Snapshot
creation uses exclusive temporary file, file sync, atomic rename and parent
directory sync. A failed persistence operation seals the owner; a leftover
temporary snapshot is never promoted or deleted automatically. A deterministic
post-rename interruption witness reports Unknown, then a later explicit
reopen reconciles the observed committed receipt. That is not a simulated
power-loss guarantee. No encryption or authenticated snapshot integrity is
implemented. Windows durable semantics are not implemented.

The current app-state owner still uses `app-data` for guest-writable data,
AppHost injects that directory into guest environment, and the app daemon
fixes effective capabilities for the launch. None changes here. Real broker
storage must remain outside that directory, with separately reviewed
confidentiality, key management, atomic database transactions, lifecycle
integration, independent SAM/control pump and actual signed Secured-app
qualification before any privilege is granted.

## Host-only descriptor read prerequisite

The Unix host policy crate `i2pr-app-state::durable_read` exposes a
blocking, bounded read lease over an already opened immutable regular file.
It accepts no locator or guest protocol message. The trusted caller must
supply the descriptor and expected encoded-object length and digest from
a separately resolved typed catalog, and the current nonserializable
publisher/AppId, instance, policy-generation/owner-epoch, record identity
and revision binding on every read. This binding is bookkeeping, not a
live grant or authentication decision. Candidate grants cannot authorize
a descriptor. The actual AppHost and manager grant lists and negotiation
ceilings are unchanged.

The primitive verifies up to 25 MiB once with a 2 KiB hash buffer and uses
positioned reads from that same descriptor. Each contiguous chunk is at
most 2 KiB. Exact private file mode, link count, size and descriptor
metadata are checked; the final delivered stream digest is checked at
EOF. The receiver may not regard partial bytes as an authenticated
complete object. Wrong revision or scope, cancellation, invalid offset,
corruption or expiry closes the descriptor. The absolute 30-second maximum
lifetime is cooperative around synchronous filesystem calls, not a hard
I/O timeout. The owner must reap idle leases and close on revocation or
record removal before GC.

This is compiled host library code, not an activated DurableStore service.
It never opens paths or creates storage, and does not implement
encryption/decryption, OS containment, a persistent index, aggregate
worker admission, key custody or traffic. The owner must still verify
private host path and immutable object ownership before transferring a
descriptor, use an encrypted authenticated storage design, and enforce
per-account/scope/global quotas and bounded scheduling. Descriptor
metadata is not a defense against an adversarial filesystem or same-UID
host process. Windows durable semantics and the signed managed-guest
service remain unimplemented; no sandbox or granted capability changes.
