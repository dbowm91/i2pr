# Plan 633 — recursive digest qualification corrective

Baseline main: `d72dbeac06974981b958319f0db6d4e3aad9b40d`; failing candidate: `5d191932f8cdb3bda57bddbc80ce169d68d0b1b5` (PR #62, Linux CI run 52606952321, job 162787025075).

## Cause and remedy

Plan 555’s closure, [2026-12-05 addendum](../closure/workspace-foundation/555-status.md#addendum-2026-12-05--the-ten-predecessor-tripwires-and-why-re-pinning-them-is-not-a-weakening), explicitly establishes that predecessor guards pin one another and re-pinning is a fixed point. Plan 633 initially refreshed the workspace manifest and lock pins but omitted the recursive successor edges. The failing Plan 541 predecessor rule therefore detects an actual mismatch.

Main’s manifest and lock bytes are unchanged by PR #62. Plan 633 retains the previously reviewed exact main hashes; the manifest, lock, support inventory and `dependency_posture_boundary.rs` are byte-identical to main. No test logic, inverse probes, runtime source, dependencies, support claims, or historical closure record changes in this corrective.

## Edge inventory

The checked graph is acyclic and contains 123 named/tuple SHA-256 edges across Rust sources. Each old predecessor pin that changed matched the target’s exact bytes at baseline main. Each new pin is the SHA-256 of the final exact target bytes, after its own successor inputs have settled. The repaired files are byte-identical to main after masking only the declared digest-value spans. The 20 direct root manifest/lock pin changes in the preceding corrective remain untouched; the following 30 recursive edges are refreshed here.

| Guard | Pin | Previous SHA-256 | Final SHA-256 |
|---|---|---|---|
| `routing_table_population_lock_boundary.rs` | `PLAN538_GUARD_SHA256` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `netdb_retention_posture_boundary.rs` | `PLAN538_GUARD_SHA256` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `netdb_retention_posture_boundary.rs` | `PLAN539_GUARD_SHA256` | `345994c0aeedce7906775cbe1663b66ecb1212fbcadf2b5a7585ce8ab5caeb6d` | `75e9e5a5ac49eef043f27729620d4a460a8d3e9c1abdbd81d94b30e0b67d8972` |
| `netdb_prune_walk_boundary.rs` | `PLAN538_GUARD_SHA256` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `netdb_prune_walk_boundary.rs` | `PLAN539_GUARD_SHA256` | `345994c0aeedce7906775cbe1663b66ecb1212fbcadf2b5a7585ce8ab5caeb6d` | `75e9e5a5ac49eef043f27729620d4a460a8d3e9c1abdbd81d94b30e0b67d8972` |
| `netdb_retention_posture_boundary.rs` | `PLAN540_GUARD_SHA256` | `0b504b38b94119affffd0cac8f35526ea784208ab651c581d14b8aa857911408` | `b9836933a720c36f0a3ebbda259d15b3f77806cbebb0043ef29456eee42381cc` |
| `floodfill_selection_visibility_boundary.rs` | `PLAN538_GUARD_SHA256` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `floodfill_selection_visibility_boundary.rs` | `PLAN539_GUARD_SHA256` | `345994c0aeedce7906775cbe1663b66ecb1212fbcadf2b5a7585ce8ab5caeb6d` | `75e9e5a5ac49eef043f27729620d4a460a8d3e9c1abdbd81d94b30e0b67d8972` |
| `floodfill_selection_visibility_boundary.rs` | `PLAN540_GUARD_SHA256` | `0b504b38b94119affffd0cac8f35526ea784208ab651c581d14b8aa857911408` | `b9836933a720c36f0a3ebbda259d15b3f77806cbebb0043ef29456eee42381cc` |
| `netdb_retention_posture_boundary.rs` | `PLAN541_GUARD_SHA256` | `d5289cdeca3dd447cfd498403958ed5f2555f3423047ff3f4abebd0e29eb63ab` | `93303fbf52ddf46b4644f1531738bf655ed62ffac19a32e325d4ff211356b45c` |
| `peer_pool_fallback_boundary.rs` | `PLAN538_GUARD` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `peer_pool_fallback_boundary.rs` | `PLAN539_GUARD` | `345994c0aeedce7906775cbe1663b66ecb1212fbcadf2b5a7585ce8ab5caeb6d` | `75e9e5a5ac49eef043f27729620d4a460a8d3e9c1abdbd81d94b30e0b67d8972` |
| `peer_pool_fallback_boundary.rs` | `PLAN540_GUARD` | `0b504b38b94119affffd0cac8f35526ea784208ab651c581d14b8aa857911408` | `b9836933a720c36f0a3ebbda259d15b3f77806cbebb0043ef29456eee42381cc` |
| `peer_pool_fallback_boundary.rs` | `PLAN541_GUARD` | `d5289cdeca3dd447cfd498403958ed5f2555f3423047ff3f4abebd0e29eb63ab` | `93303fbf52ddf46b4644f1531738bf655ed62ffac19a32e325d4ff211356b45c` |
| `peer_pool_fallback_boundary.rs` | `PLAN542_GUARD` | `3c06b8f1123b85765b2849158bef2598d2d9fa80937ed20637ab7861282d4e23` | `aa92b2bfe8616e923ede619753b36bc9e9adcce6cb352bbbaa0851c88daba52d` |
| `participation_release_boundary.rs` | `PLAN538_GUARD_SHA256` | `99c1678ba3a5bb436fb85bca3ffaebef3956563597eece43e6df7cf18db52f42` | `06eb6dc1e2b3d4eb5dd62359e156a9f8a2b8607ce3b39d2da91bd25205f47d6d` |
| `participation_release_boundary.rs` | `PLAN539_GUARD_SHA256` | `345994c0aeedce7906775cbe1663b66ecb1212fbcadf2b5a7585ce8ab5caeb6d` | `75e9e5a5ac49eef043f27729620d4a460a8d3e9c1abdbd81d94b30e0b67d8972` |
| `participation_release_boundary.rs` | `PLAN540_GUARD_SHA256` | `0b504b38b94119affffd0cac8f35526ea784208ab651c581d14b8aa857911408` | `b9836933a720c36f0a3ebbda259d15b3f77806cbebb0043ef29456eee42381cc` |
| `participation_release_boundary.rs` | `PLAN541_GUARD_SHA256` | `d5289cdeca3dd447cfd498403958ed5f2555f3423047ff3f4abebd0e29eb63ab` | `93303fbf52ddf46b4644f1531738bf655ed62ffac19a32e325d4ff211356b45c` |
| `participation_release_boundary.rs` | `PLAN542_GUARD_SHA256` | `3c06b8f1123b85765b2849158bef2598d2d9fa80937ed20637ab7861282d4e23` | `aa92b2bfe8616e923ede619753b36bc9e9adcce6cb352bbbaa0851c88daba52d` |
| `peer_pool_fallback_boundary.rs` | `PLAN543_GUARD` | `fb5ecc12ecf2a0dd82b33168447a780500e4ca6046f96d0dc1786f9d34df5ff5` | `c78704070f8eb629d3c4bb81381637c532d89e3e7368df90238d53ef254cfb6a` |
| `router_info_export_boundary.rs` | `PLAN542_GUARD_SHA256` | `3c06b8f1123b85765b2849158bef2598d2d9fa80937ed20637ab7861282d4e23` | `aa92b2bfe8616e923ede619753b36bc9e9adcce6cb352bbbaa0851c88daba52d` |
| `router_info_export_boundary.rs` | `PLAN543_GUARD_SHA256` | `fb5ecc12ecf2a0dd82b33168447a780500e4ca6046f96d0dc1786f9d34df5ff5` | `c78704070f8eb629d3c4bb81381637c532d89e3e7368df90238d53ef254cfb6a` |
| `peer_pool_fallback_boundary.rs` | `PLAN544_GUARD` | `420a06aa74002bb57adc28bbe5cfb33238f803c232c4f9baf275b58ba92e835a` | `cef78ea70de531f312cc1753304b160ba9d53fca2ec5c0a75cddb658bb66d784` |
| `publication_bound_address_boundary.rs` | `PLAN544_GUARD_SHA256` | `420a06aa74002bb57adc28bbe5cfb33238f803c232c4f9baf275b58ba92e835a` | `cef78ea70de531f312cc1753304b160ba9d53fca2ec5c0a75cddb658bb66d784` |
| `publication_bound_address_boundary.rs` | `PLAN545_GUARD_SHA256` | `66f9775ad0a5afceadb288a2d88f4d839ff71f975fe8336234ad8f25fffa04dd` | `d734d85e069811e33c01749a3039c04e603c804f4dcb4ac8998a32dcb276ac02` |
| `ssu2_only_reachability_boundary.rs` | `PLAN544_GUARD_SHA256` | `420a06aa74002bb57adc28bbe5cfb33238f803c232c4f9baf275b58ba92e835a` | `cef78ea70de531f312cc1753304b160ba9d53fca2ec5c0a75cddb658bb66d784` |
| `ssu2_only_reachability_boundary.rs` | `PLAN545_GUARD_SHA256` | `66f9775ad0a5afceadb288a2d88f4d839ff71f975fe8336234ad8f25fffa04dd` | `d734d85e069811e33c01749a3039c04e603c804f4dcb4ac8998a32dcb276ac02` |
| `ssu2_only_reachability_boundary.rs` | `PLAN546_GUARD_SHA256` | `7816222d148549de9edc82cfd7bcb70a852be85495aece2f6d88b2f0970bb22a` | `271ee49ba96497a9e9474e736d7ed98a01ec519b93f5416c585909a50bde878d` |
| `lab_store_exchange_boundary.rs` | `PLAN546_GUARD_SHA256` | `7816222d148549de9edc82cfd7bcb70a852be85495aece2f6d88b2f0970bb22a` | `271ee49ba96497a9e9474e736d7ed98a01ec519b93f5416c585909a50bde878d` |

## Static evidence

- All 123 exact pinned edges match actual target bytes after a single dependency-ordered visit. No unresolved path, cycle, stale edge, or unrelated baseline mismatch.
- 11 affected guards match baseline main byte-for-byte except their existing digest literal values. Historical lanes and dependency-posture tests remain untouched.
- A one-byte newline perturbation of each target fails its exact checksum (123 independent negative checks); actual Rust inverted probes remain as written.
- Full related Rust guard execution remains a separate qualification requirement; do not equate the static checksum audit with a test run.
- No public-network activity.
