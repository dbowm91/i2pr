# Plan 594 — NTCP2 hybrid ML-KEM-768 on the same port

**Status:** blocked on Plan 593.
**Subsystem:** ntcp2-transport. **Classification:** capability.
**Registered:** 2026-12-12.
**Depends on:** Plan 593 passed, so `i2pr-crypto` already wraps ML-KEM-768. Classical NTCP2 (`Noise_XKaesobfse+hs2+hs3_25519_ChaChaPoly_SHA256`) stays the default. Plans 578–584 stay as closed. Plan 435 stays blocked.
**Posture:** Same address and port as classical NTCP2. Address `v` stays 2. One hybrid variant, `pq=4`. No public network. Nothing advertised.

## 1. Objective

When a peer's NTCP2 address publishes `pq=4`, an opt-in session completes the Proposal 169 hybrid handshake with pinned i2pd 2.61.0 and Java I2P 2.13.0. A peer with no `pq` option, and a local listener that did not opt in, still completes classical NTCP2 on that port.

## 2. Why ready

Not ready to implement. Plan 593 owns the KEM wrapper and the dependency review. This plan starts when that wrapper is in `i2pr-crypto`. The handshake pattern is the same idea as the ratchet (encrypted encap key in message 1, encrypted ciphertext in message 2, then `MixKey`), with the NTCP2 protocol name `Noise_XKhfsaesobfse+hs2+hs3_25519+MLKEM768_ChaChaPoly_SHA256`. The initiator sets the ephemeral X25519 MSB (`key[31] |= 0x80`) before obfuscation so the responder can detect hybrid after de-obfuscation. That point is not a valid X25519 key and must not enter the classical DH.

## 3. Current implementation evidence

`crates/i2pr-transport-ntcp2` is classical only. `MAX_FRAME_LENGTH` is 65535, so a 1184-byte encap key fits an existing frame. `MAX_SESSION_REQUEST_PADDING` is 880. i2pd 2.60 raised SessionRequest and SessionCreated padding; the closure must show the hybrid messages are accepted by pinned i2pd 2.61.0, not merely that they fit our cap. There is no `pq` option on our published NTCP2 address. Java 2.14.1 (2026-11) records later NTCP2-PQ handshake fixes. The pin stays 2.13.0. A failure that 2.14.1 later fixed is a finding, not a pin bump and not a pass.

## 4. Invariants

1. **Same port, `v=2`.** A PQ-only address (`v=4` without classical) is not published and not dialed.
2. **Default stays classical.** No `pq` option unless the operator opts in. Plan 553's default-off NTCP2 posture is unchanged. Public-join publication stays pq-free.
3. **MSB is the branch.** After de-obfuscation, the high bit selects hybrid. Classical peers never set it. Hybrid peers set it only on this path.
4. **One variant.** Inbound and outbound hybrid is ML-KEM-768. A peer that offers only `pq=3` or only `pq=5` is dialed classical, because those routers still accept X25519 on the same port. We do not implement 512 or 1024 here.
5. **Data phase is unchanged** after Noise `split()`.
6. **No advertisement** in `specs/support.toml` until the closure, and then `advertised = false`.

## 5. Scope

### 5.1 In scope

- Hybrid SessionRequest and SessionCreated using Plan 593's wrapper.
- Initiator: if the peer published `pq=4` and the local opt-in is on, set the MSB and send `e1`.
- Responder: if the MSB is set and the local opt-in is on, decaps and continue. If the MSB is set and the opt-in is off, fail the handshake. Do not fall through into classical DH on a marked key.
- Opt-in publishes `pq=4` with `v=2` on the existing NTCP2 address. Default publishes neither.
- Controlled sessions, both directions, against pinned i2pd 2.61.0 and Java I2P 2.13.0, plus one classical control with the opt-in off.

### 5.2 Out of scope

- ML-KEM-512 and ML-KEM-1024 (`pq=3`, `pq=5`).
- SSU2 (Plan 595) and ratchet (Plan 593's implementation; this plan only calls the wrapper).
- Plan 435's two-family public qualification. A controlled hybrid session does not close it.
- Public I2P. Plans 583 and 584 are not re-run as hybrid.

### 5.3 Explicitly refused

- Dialing a `v=4` address.
- Running the marked ephemeral through X25519.
- Copying Emissary's NTCP2 session sources.
- Bumping the Java pin to 2.14.1 inside this plan.

## 6. Required production changes

`i2pr-transport-ntcp2` handshake and protocol-name selection. The daemon's NTCP2 address builder emits `pq=4` only under the new opt-in, default off. No new listener. No change to `router.version`.

## 7. Work packages

1. **WP1 — the transcript.** Hybrid protocol name, `e1`, `ekem1`, `MixKey`. Classical name and transcript unchanged.
2. **WP2 — the MSB.** Set before obfuscation, test after de-obfuscation, refuse classical DH on a marked key.
3. **WP3 — the address.** Opt-in publishes `v=2` and `pq=4`. Default omits `pq`.
4. **WP4 — the pinned sessions.** i2pd and Java, inbound and outbound hybrid, plus classical with the opt-in off.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A hybrid tag failure closes the connection. It does not retry as classical on the same socket. A peer without `pq=4` is classical from the first byte.

**Cancellation.** Handshake drop releases the decap key.

**Restart.** The opt-in is configuration, read at publish time. A restart without the opt-in withdraws `pq` on the next RouterInfo.

**Contention.** One handshake, one variant. Padding stays inside the existing frame cap. If pinned i2pd rejects the padding, fix the padding bound in this plan; do not raise it without a regression that names the peer's limit.

## 9. Compatibility and migration

Older routers ignore `pq` and complete X25519, which is why the default can stay classical and why an opted-in `pq=4` address is still `v=2`. Java 2.13.0 is the interop oracle. Divergence that matches a documented 2.14.1 fix is recorded and stops the Java half; the i2pd half can still pass.

## 10. Required tests

- Classical SessionRequest with the opt-in off matches the existing vectors.
- Hybrid SessionRequest sets the MSB before obfuscation and clears it from the DH input.
- A marked key with the opt-in off fails and does not call X25519.
- Address builder: default has no `pq`; opt-in has `pq=4` and `v=2`.
- Explicit pinned runs: i2pd and Java, each direction, hybrid; one classical control.

## 11. Verification commands

```text
cargo test --locked -p i2pr-transport-ntcp2 --all-targets -- --test-threads=1
bash scripts/check-ntcp2-vectors.sh
```

Pinned runs use the existing NTCP2 controlled lane, `--ignored --exact` when ignored, and fail when the router is absent. Name the commands in the closure.

## 12. Documentation

Closure states whether Java 2.13.0 matched, and if not, the 2.14.1 delta that explains it, without changing the pin. Support inventory row only in the closure, experimental, `advertised = false`.

## 13. Acceptance criteria

Both pinned routers complete hybrid in both directions, the classical control still completes, and the default address has no `pq` key.

## 14. Stop conditions

- A public router is used as the oracle.
- `v` is published as 4.
- The Java pin is moved.
- Plan 435 is marked passed from this evidence.
- Classical vectors are rewritten to hybrid bytes.

## 15. Closure evidence required

Sanitized results: peer family, direction, variant (`pq=4` or classical), and success or typed failure. Padding bound if it changed, with the i2pd limit that forced it. Dependency review is Plan 593's; this closure cites that crate version and does not add another KEM implementation.

## 16. Handoff notes

Blocked until Plan 593 passes. Plan 595 is independent once 593 has passed; neither transport plan starts early by inlining ML-KEM.
