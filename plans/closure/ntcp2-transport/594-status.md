# Plan 594 status — NTCP2 hybrid ML-KEM-768 on the same port

**Closure token:** `in-progress-hybrid-runtime-landed-pinned-interop-open`

**Disposition:** Hybrid transcript, state machine, daemon/runtime opt-in, typed `pq` parse, and opt-in `pq=4` publication are landed on PR branch `cursor/pq-hybrid-impl-593-4a27`. **Acceptance is blocked** until WP4 pinned i2pd 2.61.0 / Java I2P 2.13.0 hybrid sessions (both directions) and the classical opt-in-off control pass. Default publication remains without `pq`. **Advertises nothing.**

Plan: [`plans/implementation/ntcp2-transport/594-ntcp2-hybrid-mlkem768-on-the-same-port.md`](../../implementation/ntcp2-transport/594-ntcp2-hybrid-mlkem768-on-the-same-port.md)

## Implementation evidence (landed)

| Area | Evidence |
| --- | --- |
| Hybrid Noise transcript + handshake | `crates/i2pr-transport-ntcp2` (`Transcript::new_hybrid`, hybrid request/created) |
| State machine / integration tests | `crates/i2pr-transport-ntcp2/tests/handshake.rs` |
| `[transport.ntcp2] pq_hybrid_enabled` | `i2pr-daemon` config → `i2pr-runtime` NTCP2 runtime |
| Peer `pq=4` parse + dial policy | `Ntcp2RouterAddress`, `ResolvedDialTarget::peer_offers_mlkem768` |
| Opt-in publication `pq=4` | `published_ntcp2_address(..., emit_pq_hybrid)`; boundary tests |

**Representative head (branch):** `e039d001` (stacked with Plan 595 on the same PR).

## Requirement matrix (partial)

| Requirement | Result |
| --- | --- |
| Local hybrid round-trip (initiator/responder) | **Land.** |
| Classical default unchanged | **Land.** |
| WP4 pinned i2pd/Java hybrid both directions | **Open.** Controlled lane, `#[ignore]` where applicable; missing env fails. |
| Classical control with opt-in off vs hybrid peer | **Open** (pinned). |
| `specs/support.toml` | **Unchanged** (no NTCP2 PQ row until closure). |

## Verification (local, branch)

```text
cargo test --locked -p i2pr-transport-ntcp2 --test handshake -- --test-threads=1
cargo test --locked -p i2pr-transport-ntcp2 --lib parses_pq -- --test-threads=1
bash scripts/check-ntcp2-vectors.sh
```

## Roadmap disposition

Remain **active** until WP4 pinned sessions close the capability. Plan 161/162 SSU2 classical interop authority is not reopened.