# Plan 595 status — SSU2 hybrid ML-KEM-512 and ML-KEM-768

**Closure token:** `in-progress-hybrid-product-landed-pinned-interop-open`

**Disposition:** Long-header v3/v4 hybrid handshake, version selection, opt-in publication, and `[ssu2] pq_hybrid_enabled` runtime/daemon wiring are landed at **`e039d001`**. **Acceptance is blocked** until WP5 pinned i2pd 2.61.0 / Java I2P 2.13.0 hybrid sessions (v4 when MTU allows, v3 under 768 MTU floor, classical with opt-in off). Default builder still satisfies `publication_never_emits_pq`. Classical Plan 161 evidence rows unchanged. **`ssu2_pq_v3_v4` stays deferred in `specs/support.toml`** until a passing closure.

Plan: [`plans/implementation/ssu2/595-ssu2-hybrid-mlkem-512-and-768.md`](../../implementation/ssu2/595-ssu2-hybrid-mlkem-512-and-768.md)

## Implementation evidence (landed at `e039d001`)

| Area | Evidence |
| --- | --- |
| Hybrid protocol names + `Ssu2Transcript` hybrid paths | `crates/i2pr-transport-ssu2/src/crypto.rs`, `constants.rs` |
| Long-header versions 2/3/4 | `header.rs`, `handshake.rs`, `state_machine.rs` |
| `select_handshake_version` + MTU gates | `address.rs` |
| Opt-in `pq` publication | `PublicationPolicy::with_pq_hybrid()`; default denies `pq` |
| Runtime + daemon opt-in | `[ssu2] pq_hybrid_enabled` → `Ssu2RuntimeConfig` |
| Local v2/v3/v4 handshake round-trips | `crates/i2pr-transport-ssu2/tests/handshake.rs` |
| Spec pointer | `specs/protocols/09-ssu2.md` (hybrid = Plan 595; M8 evidence remains v2) |

## Requirement matrix (partial)

| Requirement | Result |
| --- | --- |
| `publication_never_emits_pq` on default builder | **Pass** (unit test). |
| Opt-in `pq=4,3` / `pq=3` by MTU | **Pass** (unit tests). |
| Version 4 not selected below MTU floor | **Pass** (selection tests). |
| Local hybrid + classical round-trips | **Pass** (transport tests). |
| `check-ssu2-vectors.sh` / Plan 161 acceptance evidence | **Pass** (classical rows only; no hybrid evidence rows added). |
| WP5 `ssu2_hybrid_pinned_interop` | **Open.** `crates/i2pr-runtime/tests/ssu2_independent.rs`; env `I2PR_SSU2_HYBRID_INTEROP`, `I2PR_SSU2_HYBRID_VARIANT`; `#[ignore]` until lane runs. |
| Registry + support inventory move | **Open** after WP5. |

## Verification (local)

```text
cargo test --locked -p i2pr-transport-ssu2 --all-targets -- --test-threads=1
bash scripts/check-ssu2-vectors.sh
bash scripts/check-ssu2-acceptance-evidence.sh
```

## Roadmap disposition

Remain **active** until WP5 pinned sessions and closure evidence complete. Plans 161 and 162 are not rewritten.