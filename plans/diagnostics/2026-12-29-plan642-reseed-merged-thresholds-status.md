# Plan 642 status — Reseed merged thresholds

`in-progress-reseed-merged-thresholds-ordinary-ci-pending`

Baseline: `d72dbeac06974981b958319f0db6d4e3aad9b40d`.
No public trial, public reseed request, advertisement or role change.

## Requirement-to-evidence

| Requirement | Evidence |
| --- | --- |
| Existing validated cache overlap cannot meet a new-record deficit by itself | Local private signed HTTPS `online_reseed_cached_overlap_requires_second_source`; actual first-only return on predecessor, corrected two-source return and persisted/reloaded 2 routers, 1 floodfill |
| Floodfill-only deficit cannot stop on an ordinary router; same-hash newer replacement counts correctly | Local private signed HTTPS `online_reseed_floodfill_only_requires_second_source`; first-only return on predecessor, corrected two-source return and persisted/reloaded 1 router, 1 floodfill |
| Both thresholds sufficient, or operator disabled: no fetch | Both fixture tests first use sufficient merged probe while the local listener expects the subsequent sparse pass only; explicit disabled test passes; unchanged Plan 570 gate |
| Verification and partial progress remain bounded | Existing cold-start partial bundle and cache-reuse test, verified TLS root/redirect/response bounds, config and sparsity tests; production source order, max-sources configuration, signer checks, SU3 limits, 60s total/20s source, revalidation and persistence unchanged |

## Commands and results (local Rust 1.95.0)

- Baseline (new test fixtures, unchanged predecessor production): `cargo test --locked -p i2pr-daemon --lib online_reseed_ -- --test-threads=1`: 3 passed, 2 failed on the expected threshold assertion. Both returned one verified signed bundle instead of two; no compile/setup failure.
- Corrected: `cargo test --locked -p i2pr-daemon --lib reseed -- --test-threads=2`: 19 passed, 1233 filtered, 0 failed (63.05 s).
- Existing Plan 570 `public_join_reseed_boundary.rs`, compiled with pinned `rustc --edition=2024 --test` and workspace manifest environment: 9 passed (including inverted probes).
- `python3 -m unittest discover -s tests/planning -p 'test_*.py'`: 65 passed.
- `cargo fmt --all`, `git diff --check`: passed.

## Limits and disposition

The copy respects the existing configured record and encoded-byte ceilings.
It uses canonical validated insertion on the same RouterHash inventory; no
bootstrap lock is held across a network await. Each kept bundle remains subject
to the existing persistence owner and verification. No predecessor code guard,
manifest or protocol qualification claim was changed. Public role and existing
external interop blockers remain unchanged. Full ordinary CI (including
MSRV and remote platform lanes) is pending; do not infer live-network
qualification from these controlled tests.
