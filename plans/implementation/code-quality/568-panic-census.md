# Plan 568 — classified panic census (WP1)

Date: 2026-12-08

## Method

1. Scan `crates/{i2pr-netdb,i2pr-client,i2pr-tunnel,i2pr-api,i2pr-i2pcontrol,i2pr-service-tunnels,i2pr-proto}/src/**/*.rs` for `.expect(`, `.unwrap(`, `.expect_err(`, `.unwrap_err(`.
2. Split each file into production vs `#[cfg(test)]` regions by brace-balanced attribute blocks.
3. Classify production sites:
   - **C** — test-only modules compiled into the library (`testing.rs`, `conformance_fixtures.rs`, `MultiHopReferenceFixture`, `build_test_*`, and all `#[cfg(test)]` bodies).
   - **A** — impossible after a local length/invariant check, constant default constructor, fixed-size crypto key, or state-machine exclusivity; requires a one-line invariant at the site.
   - **B** — reachable from external bytes/config without a prior local proof (fail closed: ambiguous → B).
4. Raw machine dump: `568-panic-census-raw.tsv` (heuristic first pass). This markdown is the authority after manual review.

## Per-crate counts (after review)

| Crate | A | B | C | Notes |
| --- | ---: | ---: | ---: | --- |
| i2pr-netdb | 33 | **0** | 575 | Removed one B via match rewrite in `databaselookup.rs`; lookup-engine sites documented as A |
| i2pr-client | 16 | **0** | 369 | Default `try_new` constructors are A |
| i2pr-tunnel | 10 | **0** | 1031 | Multi-hop reference fixture + `build_test_*` counted as C |
| i2pr-api | 0 | **0** | 452 | Production surface already expect/unwrap-free |
| i2pr-i2pcontrol | 4 | **0** | 18 | Proposal inventory / matched-enum expects are A |
| i2pr-service-tunnels | 2 | **0** | 332 | HTTP parser non-empty expect documented as A |
| i2pr-proto | 5 | **0** | 420 | Wire-bound checked arithmetic expects are A |
| **Total** | **70** | **0** | **3197** | Category B = 0 for scoped crates |

## Category B inventory

None remaining after the `build_databaselookup` rewrite and reclassification of fixture/test helpers as C and post-check accounting as A.

## Category A sites needing / carrying invariant statements

Representative production A sites (full raw list in the TSV; comments added or already present):

- `i2pr-netdb/src/lookup_engine.rs` — active lookup exclusivity (annotated 2026-12-08).
- `i2pr-netdb/src/store.rs`, `lease_set*.rs`, `els2.rs`, `server_store.rs` — checked accounting after `checked_add`/`checked_sub`.
- `i2pr-client/src/config.rs` and sibling defaults — constant ceilings inside `try_new`.
- `i2pr-tunnel/src/layer.rs` — AES-256 key length / in-place CBC length.
- `i2pr-service-tunnels/src/http/parser.rs` — non-empty header name (annotated 2026-12-08).
- `i2pr-proto/src/i2cp_data_body.rs` — `N` fits `u16`/`u32` after prior bound checks.

## WP8 readiness

- `i2pr-api`: production A+B = 0 → eligible for `#![deny(clippy::expect_used, clippy::unwrap_used)]` with test allows.
- Other crates: production A remainder > 5 documented allows threshold if deny were crate-wide without allows; keep deny deferred or apply with per-site `#[allow]` only where A is stated. Prefer recording remaining A counts over a noisy deny pass.

## Commands

```text
python3 - <<'PY'  # classifier used for the first pass (see agent transcript / raw TSV)
# … brace-aware cfg(test) strip + keyword heuristics …
PY
```
