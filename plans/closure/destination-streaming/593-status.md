# Plan 593 status — hybrid ML-KEM-768 ratchet and LeaseSet

**Closure token:** `in-progress-local-hybrid-landed-pinned-interop-open`

**Disposition:** Local product work and tests are landed on PR branch `cursor/pq-hybrid-impl-593-4a27`; **acceptance is blocked** until WP5 pinned i2pd 2.61.0 / Java I2P 2.13.0 sessions complete the three LeaseSet shapes. `specs/support.toml` is **unchanged** (no PQ advertisement until a passing closure).

Plan: [`plans/implementation/destination-streaming/593-hybrid-mlkem768-ratchet-and-leaseset.md`](../../implementation/destination-streaming/593-hybrid-mlkem768-ratchet-and-leaseset.md)

## Implementation evidence (landed)

| Area | Evidence |
| --- | --- |
| ML-KEM wrapper (768 + 512 for SSU2 consumer) | `crates/i2pr-crypto/src/mlkem.rs` |
| Hybrid ECIES transcript / session | `i2pr-client`, `i2pr-crypto` hybrid paths; local unit/integration tests |
| LeaseSet publish type 6 then 4 | Destination publication path on branch |
| Classical type 4 unchanged | Existing vectors and local tests |

**Representative head (branch):** `e039d001` (Plan 595 SSU2 commit on same PR stack; 593 commits are earlier on the branch).

## Requirement matrix (partial)

| Requirement | Result |
| --- | --- |
| Reviewed `ml-kem` wrapper in `i2pr-crypto` | **Land.** |
| Local hybrid New Session / NSR (WP2–WP4) | **Land** (branch tests). |
| WP5 pinned i2pd/Java, three LeaseSet shapes | **Open.** `#[ignore]` env-gated lane; explicit run must fail when routers absent. |
| `specs/support.toml` experimental row | **Open** until WP5 passes. |
| `cargo deny` addendum in closure | **Open** (record at final closure). |

## Verification (local, branch)

```text
cargo test --locked -p i2pr-crypto --lib -- --test-threads=1
cargo test --locked -p i2pr-client --lib -- --test-threads=1
```

Pinned-router WP5 commands belong to the controlled destination lane; name exact `#[ignore]` tests in the follow-up closure amendment when those runs execute.

## Roadmap disposition

Remain **active** until WP5 and support-inventory closure complete. Plans 594 and 595 consume the same wrapper but do not close Plan 593.