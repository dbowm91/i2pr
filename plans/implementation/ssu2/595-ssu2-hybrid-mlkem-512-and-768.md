# Plan 595 — SSU2 hybrid ML-KEM-512 and ML-KEM-768

**Status:** in progress (product landed at `e039d001`; WP5 pinned interop open). See [`plans/closure/ssu2/595-status.md`](../../closure/ssu2/595-status.md).
**Subsystem:** ssu2. **Classification:** capability.
**Registered:** 2026-12-12.
**Depends on:** Plan 593 passed, so `i2pr-crypto` wraps ML-KEM-768. This plan adds ML-KEM-512 to that wrapper, because SSU2 cannot use 1024 and must fall back when MTU forbids 768. Plans 161 and 162 stay the classical interop authority and are not reopened. Plan 197's parser tolerance stays.
**Posture:** Same address and port as classical SSU2. RouterAddress `v` stays 2. The long-header version is 3 for ML-KEM-512 and 4 for ML-KEM-768. No ML-KEM-1024. No public network. Nothing advertised.

## 1. Objective

An opted-in SSU2 session completes a Proposal 169 hybrid handshake with pinned i2pd 2.61.0 and Java I2P 2.13.0, preferring ML-KEM-768 when both sides and both MTUs allow it, otherwise ML-KEM-512. The default session stays version 2 and the default RouterAddress still omits `pq`.

## 2. Why ready

Not ready to implement. Plan 593 delivers the 768 wrapper and the review. SSU2's extra constraint is the datagram: ML-KEM-1024 does not fit, and ML-KEM-768 needs MTU at least 1318 (IPv4) or 1338 (IPv6). The floor elsewhere is 1280, so a low-MTU peer is 512 or classical, not 768. `Ssu2PqKem` already parses `4,3` and `is_supported` is documented as diagnostic and unused. `publication_never_emits_pq` is the production rule and stays the default.

## 3. Current implementation evidence

`crates/i2pr-transport-ssu2/src/crypto.rs` uses `Noise_XKchaobfse+hs1+hs2+hs3_25519_ChaChaPoly_SHA256` and X25519 only. `publication.rs` tests `publication_never_emits_pq`. Java 2.13.0 publishes `pq=4,3` on SSU2; we parse it and then negotiate version 2. i2pd 2.60 added SSU2 hybrid for 512 and 768; 2.61.0 defaults to 768 when the build has the KEM. Relay, peer test, and introducer signatures stay Ed25519. Proposal 169 says PQ signatures for those blocks need a later fragmentation proposal.

## 4. Invariants

1. **Address `v` stays 2.** The long header carries 3 or 4. A version-3-or-4-only address, with no classical SSU2, is not published and not dialed.
2. **Default emits no `pq`.** `publication_never_emits_pq` remains true for the default builder. The opt-in builder may emit `pq=4,3` or `pq=3`.
3. **768 is MTU-gated.** Do not send version 4 when local or peer MTU is under 1318 (IPv4) or 1338 (IPv6). Do not put `4` in `pq` in that case.
4. **No 1024.** An offered scheme other than 3 or 4 is ignored. Session establishment does not grow a third KEM.
5. **Relay and peer test stay classical.** No ML-DSA on those blocks.
6. **Data phase after `split()` is unchanged.**
7. **No advertisement** until the closure, then `advertised = false`. Plans 161 and 162 are not rewritten.

## 5. Scope

### 5.1 In scope

- Extend Plan 593's wrapper with ML-KEM-512 (encap key 800, ciphertext 768, shared secret 32). Same crate, same review addendum. Not a second crate.
- Hybrid protocol names `Noise_XKhfschaobfse+hs1+hs2+hs3_25519+MLKEM512_ChaChaPoly_SHA256` and the 768 counterpart.
- Long-header version selection: prefer 4 when both `pq` lists include 4 and both MTUs allow it; else 3 when both include 3; else version 2.
- Opt-in publication of `pq`. Default publication unchanged, and the existing test still passes for the default builder.
- Controlled sessions against pinned i2pd 2.61.0 and Java I2P 2.13.0: 768 when MTU allows, 512 when the peer MTU is under the 768 floor, classical when the opt-in is off.

### 5.2 Out of scope

- NTCP2 (Plan 594) and ratchet transcript changes (Plan 593).
- ML-KEM-1024. PQ signatures on relay and peer test.
- Public I2P, Plan 431's two-host gate, and Plan 574's join bar.
- Treating Plan 197's parser tests as a handshake pass.

### 5.3 Explicitly refused

- Deleting `publication_never_emits_pq` to make the opt-in exist. The default builder keeps the test. The opt-in is a separate builder.
- Sending version 4 into a 1280-byte MTU.
- Copying Emissary's SSU2 session sources.

## 6. Required production changes

`i2pr-transport-ssu2` handshake gains the two hybrid transcripts and the version byte. The dial path reads the parsed `pq` list, which today is ignored, and chooses 4, 3, or 2. The opt-in publication path may emit `pq`. The runtime send path rejects a version-4 packet that would exceed the peer MTU before it is queued. No new socket.

## 7. Work packages

1. **WP1 — ML-KEM-512 on the existing wrapper.** 768 stays as Plan 593 left it.
2. **WP2 — the transcripts and the long-header version.**
3. **WP3 — selection.** Peer `pq`, local opt-in, both MTUs. Default is version 2.
4. **WP4 — publication.** Default builder still fails `publication_never_emits_pq` if it emits `pq`. Opt-in builder emits `4,3` or `3` only.
5. **WP5 — pinned sessions.** i2pd and Java at 768, a forced low-MTU 512, and classical with the opt-in off.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A version-4 handshake that cannot fit is not retried as 1024. It is not sent. Selection picks 3 or 2 first. A tag failure closes that attempt.

**Cancellation.** In-flight hybrid handshake drop releases the decap key and does not leave a version-4 session in the established table.

**Restart.** Opt-in off on the next publish withdraws `pq`. Existing established sessions are not rewritten.

**Contention.** One outbound attempt, one version. Token request and retry stay on the chosen version for that attempt.

## 9. Compatibility and migration

Java and i2pd ignore an absent `pq` and complete version 2, which is the default. An opted-in address with `v=2` and `pq=4,3` is what those routers already publish. Introducers and peer test keep their current signatures, so a hybrid data session does not require a PQ introducer.

## 10. Required tests

- Default publication still has no `pq` key (`publication_never_emits_pq`).
- Opt-in at MTU 1500 publishes `4,3`. Opt-in at MTU 1280 publishes `3` only.
- Version 4 is not built when the peer MTU is 1280.
- A `pq` list of only `5` or `7` selects version 2.
- Hybrid and classical local round-trips for versions 4, 3, and 2.
- Explicit pinned i2pd and Java sessions for those three outcomes.

## 11. Verification commands

```text
cargo test --locked -p i2pr-transport-ssu2 --all-targets -- --test-threads=1
bash scripts/check-ssu2-vectors.sh
bash scripts/check-ssu2-acceptance-evidence.sh
```

Pinned runs use the existing SSU2 controlled lane, fail when the router is absent, and are named in the closure. `check-ssu2-acceptance-evidence.sh` must stay green for the classical rows; hybrid rows are additional and do not replace Plan 161.

## 12. Documentation

`specs/protocols/09-ssu2.md` gains a short pointer that hybrid is this plan and that M8 evidence is version 2. The support-inventory row is closure-only, `advertised = false`. `ssu2_pq_v3_v4` stays `deferred-compatibility-watch` until that closure moves it, and the move is still not an advertisement.

## 13. Acceptance criteria

Both pinned routers complete version 4 at a sufficient MTU and version 3 under the 768 floor. The default builder emits no `pq`. Classical version-2 vectors and Plan 161's evidence checker stay green.

## 14. Stop conditions

- `publication_never_emits_pq` is deleted or weakened for the default builder.
- A version-4 packet is sent below the MTU floor to satisfy a test.
- ML-KEM-1024 is implemented for SSU2.
- A public router is the oracle.
- Plan 161's closure is edited.

## 15. Closure evidence required

Sanitized results per family, version, and MTU class. The default-publication test name. Confirmation that relay and peer-test signatures were not changed. The ML-KEM-512 addendum to Plan 593's dependency review.

## 16. Handoff notes

Blocked on Plan 593, not on Plan 594. Either transport plan may proceed once 593 has passed. Neither plan authorizes a public-join run that turns the opt-in on.
