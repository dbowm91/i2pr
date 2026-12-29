# Plan 621 closure — verify legacy LeaseSet2 signatures (DSA-SHA1 and ECDSA-P256)

**Status: closed — `passed-verify-legacy-leaseset2-signatures`.** Capability (verification-only). `i2pr-crypto::verify_signature` now verifies DSA-SHA1 (signing type 0) and ECDSA-SHA256-P256 (signing type 1) with the reviewed `dsa` 0.7, `p256` 0.14 and `sha1` 0.11 dependencies (ADR 0054), while Ed25519 stays the default, the generation policy is unchanged, and every later validation stage keeps its order. The two shipped indexer LeaseSet2s now pass validation: the bounded public-trial window recorded zero typed validation rejections (windows 621–626; the Plan 620 window had recorded five `unsupported-signing-algorithm` rejections), both indexer lookups were sent, both Streaming SYNs left over NTCP2 through the validated leases, and the `notbob.i2p` page was retrieved with HTTP 200, 261,936 body bytes and 486 entries. `i2p-projekt.i2p` sent its SYN over NTCP2 but received no SYN-ACK before the 180-second deadline — an open observation, not a failure of verification. Shutdown was clean, identity `2ec1012d` was unchanged, and TCP/UDP 17654 was free. No advertisement, no legacy signing/generation, and no support-inventory entry.

- Plan: `plans/implementation/network-participation/621-verify-legacy-leaseset2-signatures.md`
- Registration: commit `cac5f369` (plan, ADR 0054 reference, registry and roadmap row).
- Predecessor: Plan 620's passed closure (`plans/closure/network-participation/620-status.md`, unchanged); Plan 619's blocked closure is unchanged and not rewritten.
- Preserved: ADR 0004 (legacy algorithms verification/decode-only) as amended by ADR 0054; Ed25519 default and generation policy; validation order (encoded length, destination hash, expected key, signature, blinded publication, offline expiry, X25519 policy, freshness); every existing rejection and counter; `router.version=0.9.62`; zero advertised `specs/support.toml` entries; `caps=f` refusal; Plan 589's gate, Plan 591's retry, Plan 597's shutdown, Plan 587's fetch path and checker, Plan 614 and 618 closures.
- Companion: Plan 622 (trial-destination NTCP2 first hop and hybrid ECIES delivery) owns the daemon/client corrective whose built binary ran window 626; its commit is separate and its closure cites the same window. Neither closure is rewritten by the other.
- Evidence: the shared sanitized record `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt` is accepted by `bash scripts/check-public-join-indexer-page-evidence.sh`; its `--self-test` passes. No separate Plan 621 pass file exists; the sanitized observation in this closure and the shared accepted file are the verification evidence.
- Driver: `run-indexer-624-driver.sh` reused for `run-indexer-626` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; it stops on a retrieved page, Plan 589 early stops, 480 seconds after the gate, or a typed rejection whose stage is not `unsupported-signing-algorithm`, then requests graceful shutdown.
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after.
- Trial file: `docs/operations/public-trial/i2pr.toml` byte-identical before and after (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); the uncommitted overlay was copied byte-identically from the Plan 619 window and kept floodfill, both `publish_bound_address` keys, `ssu2.advertise`, SAM, I2CP, console, service tunnels and transit off.
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=711`.
- Run directory: `run-indexer-626` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; `window.log`, `window.clean.log`, `status.txt`, `retrieved-line.txt`, the overlay and `indexer-seed-619.txt` are uncommitted artifacts outside git. Windows 621–625 are the preceding attempts on the same identity.
- Commit: the commit that adds this record, the Plan 621 code/tests, the architecture docs, and the registry/roadmap updates. The live run used the working tree's built binary before that commit; the tree also contained the uncommitted Plan 622 corrective, committed separately.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Reviewed legacy dependencies only; no local primitive or `unsafe` | Workspace `Cargo.toml` adds `dsa = { version = "0.7", default-features = false }`, `p256 = { version = "0.14", default-features = false, features = ["ecdsa"] }`, `sha1 = { version = "0.11", default-features = false }`; `crates/i2pr-crypto/Cargo.toml` selects them; `Cargo.lock` resolves the reviewed family; ADR 0054 records the review; `cargo deny check advisories bans sources` → `advisories ok, bans ok, sources ok` | passed (local) |
| `verify_signature` verifies DSA-SHA1 and ECDSA-P256 vectors, rejects mutations, mismatched declared types, zero/malformed components with typed errors, keeps Ed25519, and returns numeric `UnsupportedAlgorithm` for types 2–6 and unknown | `crates/i2pr-crypto/src/legacy_signature.rs` (fixed I2P DSA `p`/`q`/`g` from pinned i2pd 2.61.0 and Java I2P 2.13.0; 128-byte big-endian public key; 40-byte `r||s`; SHA-1 prehash; P-256 SEC1 0x04 key, 64-byte `r||s`, SHA-256 prehash; `InvalidKey`/`InvalidSignature` typed failures) and `verify_signature` dispatch in `crates/i2pr-crypto/src/lib.rs`; tests `legacy_dsa_sha1_vector_verifies_and_rejects_mutations`, `legacy_ecdsa_p256_vector_verifies_and_rejects_mutations`, `unsupported_signing_types_keep_their_numeric_code`; RFC 6979 A.2.5 P-256 vector plus an independently generated DSA-SHA1 vector; `cargo test --locked -p i2pr-crypto --all-targets -- --test-threads=1` exit 0; `--lib legacy` 2 passed; all existing Ed25519/Red25519 suites pass | passed (local) |
| `ValidatedLeaseSet2::from_lease_set2` keeps its validation order; valid legacy records reach the X25519 policy and freshness stages; invalid signatures still `InvalidSignature`; unsupported types still `UnsupportedAlgorithm` | `crates/i2pr-netdb/src/lease_set2.rs`: `legacy_dsa_leaseset2_zero_signature_is_invalid`, `legacy_ecdsa_leaseset2_zero_signature_reports_key_type_bits`, `legacy_ecdsa_p384_leaseset2_is_still_unsupported`, `valid_dsa_leaseset2_signature_reaches_x25519_policy_and_validates`, `valid_ecdsa_leaseset2_signature_reaches_x25519_policy_and_validates`; daemon `destination_tunnel_unit.rs`: `legacy_dsa_leaseset2_rejection_is_typed_and_counted`, `valid_dsa_leaseset2_signature_reaches_x25519_policy`, `valid_dsa_leaseset2_signature_completes_ingest`; `cargo test --locked -p i2pr-netdb --all-targets -- --test-threads=1` exit 0 (348 lib + suites); `destination_tunnel_unit` 57 passed; `lookup_target_version_boundary` 12 passed | passed (local) |
| Deterministic tests and routine checks are green; no checker or gate is weakened | `cargo fmt --all --check` exit 0; `cargo clippy --locked -p i2pr-daemon -p i2pr-client -p i2pr-crypto -p i2pr-netdb --all-targets --all-features -- -D warnings` exit 0; `cargo test --locked -p i2pr-netdb --all-targets -- --test-threads=1` exit 0; `cargo test --locked -p i2pr-client --all-targets -- --test-threads=1` exit 0; `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` exit 0; no checker, gate, trial file, or historical closure changed | passed (local) |
| One bounded public window on unchanged identity `2ec1012d` and the unchanged trial file; gate opens; clean log records validation passing and page retrieval | Window 626: `router_prefix=2ec1012d`; gate open 06:34:11.184Z `integration_gate=1 new_floodfills=3 exploratory_tunnel=1`; both indexer lookups sent (06:34:11.199Z, 06:37:11.204Z); both page SYNs `first_hop_transport="ntcp2"` (06:34:11.718Z, 06:37:11.579Z); 0 `indexer leaseset2 validation rejected`, 0 `unsupported-signing-algorithm`, 0 `invalid-signature`, 0 `no-usable-x25519`, 0 `expired`, 0 classic LeaseSet matches; `notbob` SYN-ACK 06:37:15.333Z, request 91 bytes, page retrieved 06:37:20.421Z (`tier="ntcp2-indexer"`, `http_status=200`, `body_bytes=261936`, `entries=486`, `first_hop_transport="ntcp2"`); clean shutdown 06:47:26Z with 711 records; identity mtime unchanged; ports free | passed |
| Closure records exact observed stages/fields, interprets signature/X25519/freshness/page outcomes, and names the next bounded step | Sanitized observation below; `i2p-projekt` SYN over NTCP2 at 06:34:11.718Z with deadline 06:37:11.200Z (`syn_ack_seen=false`) is an open observation; no path change authorized here | recorded |
| No capability or support advertisement | `router.version` stays `0.9.62`; `specs/support.toml` advertised entries stay zero; `caps=f` refused; SAM/I2CP/console/service tunnels/transit/floodfill off in the overlay; committed trial file unchanged | held |

### Sanitized observation (window 626, shared with Plan 622)

```text
reason=page-retrieved
gate_open=1
gate_opened=2026-12-22T06:34:11.184397000Z
stop_requested=2026-12-22T06:37:20.879238921Z
end=2026-12-22T06:47:26.843132291Z
elapsed_seconds=853
in_budget_lookups_sent=30
in_budget_exploratory_tunnels=4
in_budget_new_floodfills=20
in_budget_trial_streaming_sends=52
in_budget_trial_streaming_ssu2_sends=0
in_budget_indexer_lookups=2
in_budget_page_syn_sent=2
in_budget_page_syn_ack=1
in_budget_page_request_sent=1
in_budget_ls2_validation_rejected=0
unsupported_signing=0
invalid_signature=0
no_usable_x25519=0
expired=0
classic_leaseset=0
page_retrieved=1
http_status=200
body_bytes=261936
entries=486
destination_prefix=6e27989e
first_hop_transport=ntcp2
shutdown_clean=1
integration_store_count=711
identity_mtime_unchanged=1
port_free=1
```

The post-shutdown `status.txt` totals (`lookups_sent=86`, `tunnels_installed=6`, `new_floodfills=24`) include drain traffic and are not used as in-budget counts. The clean log has no secret/PEM/URL/hash markers.

## Interpretation and named successor decision

- **Signature verification passed.** Windows 621–626 recorded zero `indexer leaseset2 validation rejected` lines, where Plan 620's window had recorded five `stage="unsupported-signing-algorithm"` lines (four DSA-SHA1, one ECDSA-P256). Both indexer LeaseSet2s reached later stages and lease selection; both page lookups were sent and both SYNs used the validated leases.
- **X25519 policy and freshness passed.** No `no-usable-x25519` or `expired` rejection was recorded; the two destinations' mixed X25519 + ML-KEM-768 keys were accepted.
- **A page followed for `notbob.i2p`.** Window 626 retrieved the page with HTTP 200, 261,936 body bytes and 486 entries over an NTCP2 first hop; the accepted sanitized evidence is committed.
- **`i2p-projekt.i2p` remains an open observation.** Its SYN left over NTCP2 at 06:34:11.718Z but no SYN-ACK arrived before the 180-second deadline. Verification is not the failing stage (its LeaseSet2 validated). The next bounded step is named in Plan 622's closure: a successor plan with a pinned-source audit of its NTCP2 address/lease gateways and one typed bounded observation before any production change.
- **No successor is needed for verification.** No legacy signing/generation, P-384/P-521/RSA, or advertisement is authorized; any such request is a new plan and, where crypto changes, a new ADR.

## Findings

- No critical or high findings.
- Low: the shared window is one page from one indexer; it does not measure `i2p-projekt` or any transit/floodfill behavior. The i2pd external Streaming qualification remains `#[ignore]` and was not run; no external qualification is claimed.
- None of these findings changes the Plan 621 pass: the verification code, dependencies, tests, and bounded window evidence are sufficient for this plan's acceptance.

## Roadmap disposition

Closed passed. `plans/registry.md` row 621 moves from registered to closed, `plans/subsystems/network-participation-roadmap.md` §7 row and §4/§8 narrative record the pass, and the registry/roadmap updates land with this record. Plan 619's and Plan 620's closures are not rewritten.
