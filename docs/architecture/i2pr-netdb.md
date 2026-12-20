# `i2pr-netdb` — Deep Dive

Runtime-neutral NetDB record validation and bounded storage: RouterInfo,
classic LeaseSet, LeaseSet2, MetaLeaseSet, and Encrypted LeaseSet2
(DatabaseStore type 5) validation; bounded in-memory stores; SU3 reseed
verification; XOR-distance peer selection; local signed RouterInfo
construction; transport-neutral lookup and publication state machines;
and the M12 floodfill provenance / record / replication / resource layer.

Path: `crates/i2pr-netdb/`

> Status: experimental. Not production-ready. See `README.md` and
> `GUARDRAILS.md`. Nothing in this crate is advertised; see
> [Encrypted LeaseSet2 (type 5) and the floodfill floor](#encrypted-leaseset2-type-5-and-the-floodfill-floor)
> for the exact per-surface status.

## Purpose

`i2pr-netdb` is the first stateful router-information subsystem in
`i2pr`. It owns:

- cryptographic, freshness, and key-binding validation for `RouterInfo`
  records (`ValidatedRouterInfo`);
- validation and bounded storage for the supported record floor —
  classic LeaseSet (type 1, `lease_set`), LeaseSet2 (type 3,
  `lease_set2`), MetaLeaseSet (type 7) — plus the Plan 272 server-side
  variants;
- Encrypted LeaseSet2 (type 5) validation, layer cryptography, the
  per-UTC-day blinding lifecycle, and a bounded store (`els2`,
  `els2_auth`);
- bounded in-memory stores with deterministic
  replacement/conflict/expiry semantics (`RouterInfoStore`,
  `LeaseSet2Store`, `Els2Store`);
- the I2P Base64 codec used by reseed filenames (`base64`);
- SU3 reseed container parsing and RSA-SHA512-4096 signature
  verification over a bounded ZIP archive (`reseed`);
- pure routing primitives and the daily routing-key derivation
  (`routing`);
- local signed RouterInfo construction with a non-advertisement guard
  (`local`);
- the typed lookup identity, the exploratory-tunnel reply-path token,
  the waiter-set/coalescing primitives, the iterative `DatabaseLookup`
  state machine, and the bounded `DatabaseStore` decompressor
  (`lookup_id`, `lookup_action`, `lookup_policy`, `databaselookup`,
  `lookup_engine`);
- the local RouterInfo publication coordinator (`publication`) and the
  bounded unsolicited `DatabaseStore` handler (`store_message`);
- the M12 floodfill layer: provenance policy, server-authority record
  admission, the bounded DatabaseStore/DatabaseLookup service, direct
  replication planning, drop-released resource leases, and the
  role/advertisement vocabulary (`provenance`, `server_store`,
  `floodfill_service`, `replication`, `resource`, `floodfill_role`).

It must **not** own:

- **Filesystem I/O.** No `std::fs`, no file handles, no cache paths.
  Persistence, the reseed ingestor, and the Plan 276 floodfill envelope
  belong to [`i2pr-netdb-persist`](i2pr-netdb-persist.md), which composes
  the narrow APIs here. The raw-byte cache seam itself belongs to
  `i2pr-storage`.
- **Sockets, timers, channels, cancellation, DNS, or network
  acquisition.** This crate performs no download of any kind; the
  offline SU3 byte path is the only acquisition input. All Tokio,
  socket, and timer ownership is `i2pr-runtime`.
- **Unbounded growth.** Every store, buffer, waiter set, and resource
  budget is a caller-visible bound with a fail-closed outcome.

## Module layout

`crates/i2pr-netdb/src/` holds 31 modules plus `lib.rs`
(23 982 lines total; line counts from `wc -l`).

| Module | File | Lines | Responsibility | Key public types |
| --- | --- | ---: | --- | --- |
| `base64` | `base64.rs` | 315 | Strict bounded I2P Base64 alphabet codec (`-`/`~` in the `+`/`/` slots, `=` padding) for reseed filenames | `I2pBase64Error`, `MAX_DECODED_LEN`, `encode`, `decode`, `encode_filename_prefix` |
| `bucket_set` | `bucket_set.rs` | 1 401 | Plan 489 floodfill-only, day-keyed Kademlia routing table: distance-bucketed partition, deterministic furthest-first eviction, closest-first selection, and the bounded sanitized projection | `BucketSet`, `BucketSetConfig`, `BucketSetConfigError`, `TableEntry`, `TableCandidate`, `TableInsertOutcome`, `FloodfillEvidence`, `RotationReport`, `RoutingTableProjectionError`, `BUCKET_COUNT`, `MAX_BUCKET_SIZE`, `MAX_TABLE_SIZE`, `MAX_PROJECTION_BYTES`, `ROUTING_TABLE_PROJECTION_VERSION` |
| `databaselookup` | `databaselookup.rs` | 188 | Standards-conformant `DatabaseLookupMessage` builder; **Plan 615** adds the direct typed builder and validator beside it | `DatabaseLookupBuildError`, `build_databaselookup`, `build_databaselookup_direct`, `validate_direct_databaselookup` |
| `els2` | `els2.rs` | 1868 | Plan 332 type-5 credential/subcredential derivation, two layer key derivations and ChaCha20 layers, encrypt/decrypt, signature/freshness/key-binding validation, bounded `Els2Store`, per-UTC-day `BlindingSchedule` | `ValidatedEncryptedLeaseSet2`, `Els2Store`, `Els2StoreConfig`, `Els2StoreStats`, `Els2InsertOutcome`, `BlindedStorageKey`, `BlindingIdentity`, `BlindingSchedule`, `DailyBlinding`, `OwnerBlinding`, `Els2Credentials`, `DecryptedEls2`, `Layer1Authorization`, `Els2ValidationPolicy` / `Els2ValidationContext` / `Els2ValidationError`, `Els2Error` |
| `els2_auth` | `els2_auth.rs` | 1125 | Plan 333 per-client ELS2 authorization: PSK and X25519 derivations, bounded `AuthBlock` codec, constant-time `recover_auth_cookie`, `Els2AuthorizationServerConfig`, `Els2ClientAuthSecret` lifecycle | `AuthBlock`, `AuthClientEntry`, `AuthClientMaterial`, `AuthClientPublicKey`, `AuthCookie`, `ClientName`, `PskClientKey`, `Els2ClientAuth`, `Els2AuthScheme`, `Els2AuthSecretRole`, `Els2ClientAuthSecret`, `Els2AuthorizationServerConfig`, `Els2AuthError` |
| `els2_transcript` | `els2_transcript.rs` | 188 | Plan 346 ELS2 type-11 deployed signature-profile classification and verification | `Els2RecordSignatureProfile`, `Els2Type11Profile`, `classify_type11`, `sign_type11_deployed`, `verify_type11` |
| `exploration` | `exploration.rs` | 649 | Plan 489 bounded exploration job: peer budget, deadline, outstanding-request table, cancel-safe release and the reply's suggestion accounting | `ExplorationJob`, `ExplorationBudget`, `ExplorationBudgetError`, `ExplorationPolicy`, `ExplorationReplyOutcome`, `ExplorationReport`, `ExplorationStop`, `DEFAULT_EXPLORATION_MAX_PEERS`, `DEFAULT_EXPLORATION_DEADLINE_MS`, `MAX_EXPLORATION_OUTSTANDING`, `MAX_EXPLORATION_SUGGESTIONS` |
| `floodfill_role` | `floodfill_role.rs` | 301 | Daemon-owned floodfill eligibility and advertisement-authority vocabulary; qualified-SSU2 address predicate | `FloodfillRoleController`, `FloodfillRoleState`, `FloodfillRoleEffect`, `FloodfillEligibilitySnapshot`, `FloodfillAdvertisementPermit`, `LoopbackReachabilityProof`, `is_qualified_ssu2_address` |
| `floodfill_service` | `floodfill_service.rs` | 1601 | Plan 273/274 synchronous bounded DatabaseStore admission plus DatabaseLookup selection and one-shot supplied-key ECIES reply effects | `FloodfillStoreService`, `FloodfillStorePolicy`, `FloodfillStoreStats`, `FloodfillStoreEffect`, `FloodfillAck`, `FloodfillIngress`, `FloodfillLookupEffect`, `FloodfillReplyIntent`, `FloodfillRole`, `FloodfillTime`, `ReplyProtection`, `LookupFailure`, `ReplicationCandidate` |
| `lease_set` | `lease_set.rs` | 574 | Plan 272 validated classic LeaseSet and MetaLeaseSet plus their bounded stores | `ValidatedLeaseSet`, `ValidatedMetaLeaseSet`, `LeaseSetValidationContext`, `LeaseSetValidationError`, `LeaseSetStore`, `LeaseSetStoreConfig`, `LeaseSetInsertOutcome`, `MetaLeaseSetStore`, `MetaLeaseSetStoreConfig`, `MetaLeaseSetInsertOutcome` |
| `lease_set2` | `lease_set2.rs` | 1000 | Plan 119 Standard LeaseSet2 validation, freshness policy, disclosure block, and bounded store | `ValidatedLeaseSet2`, `DestinationHash`, `LeaseSet2ValidationPolicy` / `LeaseSet2ValidationContext` / `LeaseSet2ValidationError`, `LeaseSetDisclosureBlock`, `LeaseSet2Store`, `LeaseSet2StoreConfig`, `LeaseSet2StoreStats`, `LeaseSet2InsertOutcome` |
| `local` | `local.rs` | 1440 | Local signed RouterInfo builder, controlled option declaration, data-only Java-compatible bandwidth-class derivation, self-validation, non-advertisement guard | `LocalRouterInfoBuilder`, `LocalRouterInfo`, `LocalRouterInfoError`, `BandwidthClass`, `BandwidthClassError`, `controlled_router_options`, `CONTROLLED_ROUTER_VERSION`, `CONTROLLED_NET_ID` |
| `lookup_action` | `lookup_action.rs` | 500 | Typed action vocabulary emitted by the lookup machine; bounded gzip decompression; reply-path sink trait | `LookupAction`, `LookupOutcome`, `LookupFinalState`, `DecompressionError`, `ReplyPathSink`, `decompress_router_info`, `MAX_COMPRESSED_ROUTER_INFO_BYTES`, `MAX_DECOMPRESSED_ROUTER_INFO_BYTES`, `LOOKUP_EXCLUDED_PEER_BUDGET` |
| `lookup_engine` | `lookup_engine.rs` | 1 849 | Iterative `RouterInfo`/`LeaseSet2` lookup state machine and bounded coalescing; **Plan 497** adds the preferred-order entry point `start_with_preferred`, which reorders the flat store's own selection without narrowing it; **Plan 500** enforces the policy's per-lookup peer ceiling in the single attempt site, so it binds on every entry point and narrows attempts, never candidates; **Plan 615** adds the ADR 0052 direct mode, gated by the reply-path default, the narrow eligible peer snapshot and the existing rotation/correlation validation | `RouterInfoLookup`, `CoalescedRouterInfoLookup`, `LookupResult`, `LookupEngineError`, `LookupDiagnostics`, `StartOutcome`, `ResponseOutcome`, `DeliveryOutcome`, `accept_direct_lookup`, `is_direct_lookup`, `handle_database_store`, `handle_database_store_lease_set2`, `handle_search_reply`, `handle_delivery_outcome`, `handle_databasestore_message`, `handle_searchreply_message` |
| `lookup_id` | `lookup_id.rs` | 366 | Typed lookup identity, exploratory reply-path token, bounded waiter/target sets, `ReplyPathProvider`; **Plan 615** adds the direct-lookup eligibility snapshot and the kind predicate | `LookupId`, `LookupKind`, `supports_direct_lookup`, `DirectLookupMode`, `ReplyPath`, `ReplyPathError`, `ReplyPathProvider`, `WaiterSet`, `CoalescedTargets`, `router_hash_from_proto_hash`, `router_hash_from_destination`, `MAX_DIRECT_ELIGIBLE_PEERS`, `MAX_WAITERS_PER_LOOKUP`, `MAX_COALESCED_LOOKUPS` |
| `lookup_policy` | `lookup_policy.rs` | 468 | Bounded lookup budgets and nearest-N floodfill candidate selection | `LookupPolicy`, `LookupPolicyError`, `FloodfillSelection`, `select_floodfill_candidates`, `MAX_SUGGESTED_HASH_LIMIT`, `DEFAULT_*` budget constants |
| `profile` | `profile.rs` | 857 | Plan 488 peer profile vocabulary: capacity tier, reachability state, the bounded explainable score, the capacity-class parser, and Plan 491's per-peer published API version evidence | `Profile`, `ProfileTier`, `ProfileState`, `ProfileScore`, `ProfileError`, `PeerCapacityClass`, `network_prefix16`, `MAX_PROFILE_SCORE`, `SCORE_*` |
| `profile_store` | `profile_store.rs` | 1 686 | Plan 488 tiered bounded profile store over the Plan 103 validated-RouterInfo store: classification, failure model, maintenance pass, and the bounded sanitized projection | `ProfileStore`, `ProfileStoreConfig`, `ProfileStoreStats`, `ProfileInsertOutcome`, `ObserveOutcome`, `MaintenanceReport`, `ProfileProjection`, `ProfileProjectionRecord`, `ProfileProjectionError`, `RestoreReport` |
| `optimized_lookup` | `optimized_lookup.rs` | 310 | Plan 489 pure optimized lookup plan: closest-first candidates from the routing table, split into queryable and pending peers | `OptimizedPlan`, `OptimizedCandidate`, `plan_optimized_lookup`, `MAX_OPTIMIZED_QUERYABLE`, `MAX_OPTIMIZED_PENDING` |
| `provenance` | `provenance.rs` | 476 | Plan 271 bounded privacy-safe provenance metadata and the pure namespace/disclosure eligibility policy | `ProvenanceIndex`, `RecordProvenance`, `RecordId`, `NetDbNamespace`, `ClientNamespaceId`, `InboundProvenance`, `StorePurpose`, `ProvenanceLimits`, `Eligibility` (re-exported as `ProvenanceEligibility`) |
| `publication` | `publication.rs` | 911 | Local RouterInfo publication coordinator emitting one bounded `DatabaseStore` per nearest floodfill; Plan 491 refuses a floodfill below the DSM API-version floor and counts the refusal; Plan 516 publishes an explicitly registered record and puts the minted correlation token **on the wire**, in the reference's direct-reply form, so the peer can answer | `PublicationCoordinator`, `PublicationLocalRecord`, `PublicationAttempt`, `PublicationAttemptRecord`, `PublicationAttemptState`, `PublicationCorrelation`, `PublicationSnapshot`, `PublicationError`, `FloodfillTargetSelection`, `MAX_PUBLICATION_ATTEMPTS` |
| `replication` | `replication.rs` | 308 | Plan 275 bounded source-excluding direct DatabaseStore action planning over current/next daily routing keys | `ReplicationPlanner`, `ReplicationPolicy`, `ReplicationPlan`, `ReplicationStats`, `ReplicationError`, `DirectFloodAction`, `FloodfillPeerView`, `RoutingKeyClass`, `nearest_peers` |
| `reseed` | `reseed.rs` | 1547 | SU3 framing, signer trust, RSA-SHA512-4096 verification, bounded ZIP ingestion, per-entry RouterInfo validation | `parse_su3`, `verify_su3`, `verify_su3_with_signers`, `verify_su3_archive`, `trust_signer_from_certificate`, `ReseedSignerTrustSet`, `TrustedSigner`, `ReseedSignerId`, `ReseedLimits`, `ReseedSignatureType`, `ReseedVerifyReport`, `ReseedVerifyOutcome`, `ReseedEntryReport`, `ReseedEntryState`, `ReseedVerifiedBundle`, `ReseedParseError`, `ReseedTrustError`, `ReseedEntryError`, `MAX_*` scan budgets |
| `resource` | `resource.rs` | 154 | Plan 276 shared floodfill admission budgets with drop-released leases | `FloodfillResourceBudget`, `FloodfillResourcePolicy`, `FloodfillResourceSnapshot`, `ResourceKind`, `ResourceLease` |
| `router_info` | `router_info.rs` | 598 | RouterInfo validation, `RouterHash` derivation, and the validated boundary | `ValidatedRouterInfo`, `RouterHash`, `router_hash`, `RouterInfoValidationPolicy` (also re-exported as `ValidationPolicy`), `ValidationContext`, `RouterInfoValidationError` |
| `routing` | `routing.rs` | 384 | XOR distance, daily routing-key derivation, `NearestSelection` ordering | `xor_distance`, `daily_routing_key`, `format_daily_key`, `NearestSelection`, `RoutingKeyError` |
| `selection` | `selection.rs` | 747 | Plan 488 pure peer selection policy: eligibility, deterministic order, seeded shuffle, /16 diversity, participation cap; Plan 491 adds the API-version gate and its counted refusals | `Candidate`, `SelectionConstraints`, `ParticipationLedger`, `VersionGate`, `VersionGatedSelection`, `select_candidates`, `select_candidates_with_report`, `MAX_SELECTION_COUNT`, `MAX_PARTICIPATION_TRACKED_PEERS` |
| `server_store` | `server_store.rs` | 731 | Plan 272 main-router-only, explicit-provenance validated-record admission with aggregate count/byte caps and answer-safe getters | `ServerNetDb`, `ServerNetDbConfig`, `ValidatedNetDbRecord`, `ServerInsertOutcome`, `MaintenanceBatch`, `daily_rollover_due` |
| `store` | `store.rs` | 584 | Bounded in-memory `RouterInfoStore` with checked arithmetic and deterministic replacement semantics | `RouterInfoStore`, `RouterInfoStoreConfig`, `RouterInfoStoreStats`, `InsertOutcome` |
| `version` | `version.rs` | 247 | Plan 491 the router's peer-eligibility policy: the declared level parsed once, the two minimum-version floors derived from the specification's table, the typed eligibility decisions, and the counted refusal vocabulary | `CONTROLLED_API_VERSION`, `CONTROLLED_VERSION_FLOORS`, `MIN_PEER_VERSION_FOR_TUNNEL_BUILD`, `MIN_FLOODFILL_VERSION_FOR_DSM`, `SPECIFICATION_RELEASE`, `ROUTER_VERSION_PROPERTY`, `VersionRefusalCounts`, `published_version_of`, `tunnel_peer_eligibility`, `dsm_target_eligibility` |
| `store_message` | `store_message.rs` | 318 | Plan 105 bounded ingestion handler for `DatabaseStore` arriving outside an active lookup | `handle_unsolicited_databasestore`, `UnsolicitedStorePolicy`, `UnsolicitedStoreOutcome`, `UnsolicitedStoreError` |
| *(root)* | `lib.rs` | 214 | `#![forbid(unsafe_code)]`, 31 private module declarations, and the crate's whole public surface | — (re-exports only) |

## Public surface

Every module is `mod`-private. `lib.rs` re-exports the entire public
surface; nothing is reachable by module path. The re-exports are:

```text
base64        I2pBase64Error, MAX_DECODED_LEN, decode, encode, encode_filename_prefix
bucket_set    BUCKET_COUNT, BucketSet, BucketSetConfig, BucketSetConfigError, FloodfillEvidence,
              MAX_BUCKET_SIZE, MAX_BUCKET_SIZE_LIMIT, MAX_PROJECTION_BYTES, MAX_TABLE_SIZE,
              MAX_TABLE_SIZE_LIMIT, MIN_BUCKET_SIZE, ROUTING_TABLE_PROJECTION_MAGIC,
              ROUTING_TABLE_PROJECTION_VERSION, RotationReport, RoutingTableProjectionError,
              TableCandidate, TableEntry, TableInsertOutcome
databaselookup DatabaseLookupBuildError, build_databaselookup
els2          BlindedStorageKey, BlindingIdentity, BlindingSchedule, BlindingScheduleConfig,
              DailyBlinding, DecryptedEls2, ELS2_AUTH_CLIENT_LENGTH,
              ELS2_CREDENTIAL_PERSONALIZATION, ELS2_LAYER_KEY_MATERIAL_LENGTH,
              ELS2_LAYER1_FLAG_PER_CLIENT, ELS2_LAYER1_HKDF_INFO, ELS2_LAYER1_RESERVED_MASK,
              ELS2_LAYER1_SCHEME_DH, ELS2_LAYER1_SCHEME_MASK, ELS2_LAYER1_SCHEME_PSK,
              ELS2_LAYER1_SCHEME_SHIFT, ELS2_LAYER2_HKDF_INFO, ELS2_SALT_LENGTH,
              ELS2_SUBCREDENTIAL_PERSONALIZATION, Els2Credentials, Els2Error, Els2InsertOutcome,
              Els2Store, Els2StoreConfig, Els2StoreStats, Els2ValidationContext,
              Els2ValidationError, Els2ValidationPolicy, Layer1Authorization, LookupSecret,
              MAX_ELS2_AUTH_CLIENTS, MAX_ELS2_INNER_LEASE_SET_LENGTH,
              MAX_ELS2_OUTER_CIPHERTEXT_LENGTH, MAX_ELS2_RECORD_LENGTH, OwnerBlinding,
              ValidatedEncryptedLeaseSet2, day_bound_expiry_offset, decrypt_no_auth_outer_ciphertext,
              decrypt_outer_ciphertext, derive_els2_credentials, encrypt_no_auth_outer_ciphertext,
              encrypt_outer_ciphertext, next_utc_day_boundary_seconds,
              unblinded_scalar_from_ed25519_seed, utc_blinding_day
els2_auth     AuthBlock, AuthClientEntry, AuthClientMaterial, AuthClientPublicKey, AuthCookie,
              ClientName, ELS2_AUTH_CLIENT_ID_LENGTH, ELS2_AUTH_COOKIE_LENGTH, ELS2_AUTH_OKM_LENGTH,
              ELS2_DH_AUTH_HKDF_INFO, ELS2_DH_AUTH_KEY_TYPE_CODE, ELS2_PSK_AUTH_HKDF_INFO,
              Els2AuthError, Els2AuthScheme, Els2AuthSecretRole, Els2AuthorizationServerConfig,
              Els2ClientAuth, Els2ClientAuthSecret, MAX_ELS2_CLIENT_NAME_LENGTH, PskClientKey,
              build_dh_block, build_psk_block, dh_client_material, draw_generation_secrets,
              psk_client_material, recover_auth_cookie
exploration   DEFAULT_EXPLORATION_DEADLINE_MS, DEFAULT_EXPLORATION_MAX_PEERS, ExplorationBudget,
              ExplorationBudgetError, ExplorationJob, ExplorationPolicy, ExplorationReplyOutcome,
              ExplorationReport, ExplorationStop, MAX_EXPLORATION_DEADLINE_MS_LIMIT,
              MAX_EXPLORATION_OUTSTANDING, MAX_EXPLORATION_PEERS_LIMIT, MAX_EXPLORATION_SUGGESTIONS,
              MIN_EXPLORATION_DEADLINE_MS
floodfill_role      FloodfillAdvertisementPermit, FloodfillEligibilitySnapshot,
                    FloodfillRoleController, FloodfillRoleEffect, FloodfillRoleState,
                    LoopbackReachabilityProof, is_qualified_ssu2_address
floodfill_service   FloodfillAck, FloodfillIngress, FloodfillLookupEffect, FloodfillReplyIntent,
                    FloodfillRole, FloodfillStoreEffect, FloodfillStorePolicy, FloodfillStoreService,
                    FloodfillStoreStats, FloodfillTime, LookupFailure, ReplicationCandidate,
                    ReplyProtection
lease_set     LeaseSetInsertOutcome, LeaseSetStore, LeaseSetStoreConfig, LeaseSetValidationContext,
              LeaseSetValidationError, MetaLeaseSetInsertOutcome, MetaLeaseSetStore,
              MetaLeaseSetStoreConfig, ValidatedLeaseSet, ValidatedMetaLeaseSet
lease_set2    DestinationHash, LeaseSet2InsertOutcome, LeaseSet2Store, LeaseSet2StoreConfig,
              LeaseSet2StoreStats, LeaseSet2ValidationContext, LeaseSet2ValidationError,
              LeaseSet2ValidationPolicy, LeaseSetDisclosureBlock, ValidatedLeaseSet2
local         CONTROLLED_NET_ID, CONTROLLED_ROUTER_VERSION, LocalRouterInfo,
              LocalRouterInfoBuilder, LocalRouterInfoError, controlled_router_options
lookup_action DecompressionError, LOOKUP_EXCLUDED_PEER_BUDGET, LookupAction, LookupFinalState,
              LookupOutcome, MAX_COMPRESSED_ROUTER_INFO_BYTES,
              MAX_DECOMPRESSED_ROUTER_INFO_BYTES, ReplyPathSink, decompress_router_info
lookup_engine CoalescedRouterInfoLookup, DeliveryOutcome, LookupDiagnostics, LookupEngineError,
              LookupResult, MAX_PINNED_CANDIDATES, ResponseOutcome, RouterInfoLookup, StartOutcome,
              handle_database_store, handle_database_store_lease_set2, handle_databasestore_message,
              handle_delivery_outcome, handle_search_reply, handle_searchreply_message
lookup_id     CoalescedTargets, LookupId, LookupKind, MAX_COALESCED_LOOKUPS, MAX_WAITERS_PER_LOOKUP,
              ReplyPath, ReplyPathError, ReplyPathProvider, WaiterSet,
              router_hash_from_destination, router_hash_from_proto_hash
lookup_policy DEFAULT_MAX_CANDIDATES_CONSIDERED, DEFAULT_MAX_PEERS_PER_LOOKUP,
              DEFAULT_MAX_SUGGESTED_HASHES, DEFAULT_PER_ATTEMPT_DEADLINE_MS,
              DEFAULT_SUGGESTED_HASH_LIMIT, DEFAULT_TOTAL_DEADLINE_MS, FloodfillSelection,
              LookupPolicy, LookupPolicyError, MAX_SUGGESTED_HASH_LIMIT, select_floodfill_candidates
profile       MAX_ANSWERED_COUNT, MAX_CONSECUTIVE_FAILURES, MAX_PROFILE_SCORE, MAX_TOTAL_FAILURES,
              MIN_PROFILE_SCORE, PeerCapacityClass, Profile, ProfileError, ProfileScore, ProfileState,
              ProfileTier, SCORE_CREDIT_ANSWERED, SCORE_CREDIT_ANSWERED_EMPTY, SCORE_CREDIT_REFUSED,
              SCORE_PENALTY_MISBEHAVING, SCORE_PENALTY_UNANSWERED, SCORE_PENALTY_UNREACHABLE,
              TIER_BONUS_HIGH_CAPACITY, TIER_BONUS_STANDARD, TIER_BONUS_UNTRACKED, network_prefix16
profile_store DEFAULT_DEMOTE_AFTER_MS, DEFAULT_DROP_AFTER_MS, DEFAULT_MAINTENANCE_INTERVAL_MS,
              DEFAULT_MAX_HIGH_CAPACITY_PROFILES, DEFAULT_MAX_PROFILES, DEFAULT_MAX_PROJECTION_BYTES,
              DEFAULT_MAX_STANDARD_PROFILES, DEFAULT_MAX_UNTRACKED_PROFILES, MaintenanceReport,
              ObserveOutcome, PROFILE_PROJECTION_MAGIC, PROFILE_PROJECTION_VERSION,
              ProfileInsertOutcome, ProfileProjection, ProfileProjectionError,
              ProfileProjectionRecord, ProfileStore, ProfileStoreConfig, ProfileStoreStats,
              RestoreReport
optimized_lookup MAX_OPTIMIZED_PENDING, MAX_OPTIMIZED_PENDING_LIMIT, MAX_OPTIMIZED_QUERYABLE,
              MAX_OPTIMIZED_QUERYABLE_LIMIT, OptimizedCandidate, OptimizedPlan,
              plan_optimized_lookup
provenance    ClientNamespaceId, Eligibility as ProvenanceEligibility, InboundProvenance,
              NetDbNamespace, ProvenanceIndex, ProvenanceLimits, RecordId, RecordProvenance,
              StorePurpose
publication   MAX_PUBLICATION_ATTEMPTS, PublicationAttempt, PublicationAttemptRecord,
              PublicationAttemptState, PublicationCoordinator, PublicationCorrelation,
              PublicationError, PublicationLocalRecord, PublicationSnapshot
replication   DirectFloodAction, FloodfillPeerView, ReplicationError, ReplicationPlan,
              ReplicationPlanner, ReplicationPolicy, ReplicationStats, RoutingKeyClass,
              nearest_peers
reseed        ReseedEntryReport, ReseedEntryState, ReseedLimits, ReseedSignatureType,
              ReseedSignerId, ReseedSignerTrustSet, ReseedTrustError, ReseedVerifiedBundle,
              ReseedVerifyOutcome, ReseedVerifyReport, TrustedSigner, parse_su3,
              trust_signer_from_certificate, verify_su3, verify_su3_archive, verify_su3_with_signers
resource      FloodfillResourceBudget, FloodfillResourcePolicy, FloodfillResourceSnapshot,
              ResourceKind, ResourceLease
router_info   RouterHash, RouterInfoValidationError, RouterInfoValidationPolicy, ValidatedRouterInfo,
              ValidationContext, ValidationPolicy (alias), router_hash
routing       NearestSelection, RoutingKeyError, daily_routing_key, format_daily_key, xor_distance
selection     Candidate, DEFAULT_MAX_PARTICIPATION, MAX_PARTICIPATION_TRACKED_PEERS,
              MAX_SELECTION_COUNT, ParticipationLedger, SelectionConstraints, select_candidates
server_store  MaintenanceBatch, ServerInsertOutcome, ServerNetDb, ServerNetDbConfig,
              ValidatedNetDbRecord, daily_rollover_due
store         InsertOutcome, RouterInfoStore, RouterInfoStoreConfig, RouterInfoStoreStats
store_message UnsolicitedStoreError, UnsolicitedStoreOutcome, UnsolicitedStorePolicy,
              handle_unsolicited_databasestore
```

Items that exist in a module but are deliberately **not** re-exported,
because they are module-internal helpers rather than surface:

- `routing::nearest` and `routing::nearest_floodfill` — present,
  `#[allow(dead_code)]`, and used by the in-module tests; not part of the
  public surface. Use `lookup_policy::select_floodfill_candidates` for
  bounded floodfill selection.
- `router_info::reencode_router_info`, `router_info::DEFAULT_MAX_AGE`,
  `DEFAULT_MAX_FUTURE_SKEW`, `DEFAULT_MAX_ENCODED_LEN` — module-visible
  policy defaults folded into `RouterInfoValidationPolicy::default_const`.
- `local::LocalRouterInfoSummary`, `local::assert_no_forbidden_caps`,
  `local::options_to_sorted_entries`, `local::options_to_btree`.
- `reseed::router_info_filename_hash`, and the `MAX_SU3_BYTES` /
  `MAX_ARCHIVE_*` / `MAX_ENTRY_UNCOMPRESSED_BYTES` / `MAX_SIGNER_ID_LEN` /
  `MAX_VERSION_LEN` / `RESEED_FILE_TYPE` / `RESEED_CONTENT_TYPE`
  constants, which are folded into `ReseedLimits::default`.
- `els2_auth::ELS2_AUTH_KEY_LENGTH`, `ELS2_AUTH_IV_LENGTH` and
  `els2::ELS2_LAYER1_FLAGS_NO_AUTH` — fixed by the specification and used
  by the codecs.
- `els2::ValidatedEncryptedLeaseSet2::validate` and
  `els2::Els2Store::insert` are public but reachable only through the
  re-exported type.

## Key contracts

### `ValidatedRouterInfo` — decodable vs. validated

`ValidatedRouterInfo::from_router_info` is the **only** constructor; the
type has private fields and there is no unchecked insertion path. It
enforces the Plan 103 §2.3 fail-closed order
(`router_info.rs:232-309`):

1. **Length** — `signed_bytes().len() + signature().as_bytes().len()`,
   computed with `checked_add`; over the cap is
   `EncodedTooLarge { actual, maximum }`, arithmetic overflow is
   `ArithmeticOverflow`.
2. **Key derivation** — `router_hash()` delegates to
   `i2pr_crypto::router_identity_hash`, i.e. SHA-256 over the **canonical
   encoded `RouterIdentity` only**. It is not the whole RouterInfo, not
   the signing key alone, and not a debug representation. A *decodable*
   `RouterInfo` from `i2pr-proto` therefore has no NetDB identity until
   this step runs.
3. **Expected-key check** — when the caller supplies `expected_key`
   (lookup answers, unsolicited stores, reseed entries) it must equal the
   derived `RouterHash`, else `KeyMismatch`.
4. **Algorithm support** — the identity's signing key must advertise a
   `public_key_len`; otherwise `UnsupportedAlgorithm { algorithm }`. The
   category is kept distinct from `InvalidSignature` so protocol drift is
   not masked.
5. **Signature verification** — `i2pr_crypto::verify_router_info` against
   the signing key **embedded in the record itself**, over the record's
   own retained signed bytes. This is a self-consistency check, not a
   trust decision: the key material is the attacker's own key, so a
   valid `ValidatedRouterInfo` proves only that the bytes are internally
   consistent. Trust for reseed bytes comes from `reseed`, and trust for
   a peer comes from transport/provenance.
6. **Freshness** — against caller-supplied `ValidationContext::now`; the
   validator never calls `SystemTime::now()`. Too old is `Stale`; too far
   ahead is `ExcessiveFuture`.
7. **Wrap.**

`RouterInfoValidationError` variants: `EncodedTooLarge { actual, maximum }`,
`UnsupportedAlgorithm { algorithm }`, `InvalidSignature`, `KeyMismatch`,
`Stale { age_secs, max_age_secs }`,
`ExcessiveFuture { skew_secs, max_skew_secs }`, `ArithmeticOverflow`,
`Crypto(CryptoError)`.

Defaults (`router_info.rs:20-30`): `DEFAULT_MAX_AGE` = 24 h. **Plan 518** re-exports `DEFAULT_MAX_AGE` and `DEFAULT_MAX_FUTURE_SKEW` at the crate root, so the daemon's publication staleness rule uses **this** window rather than a second constant:
`DEFAULT_MAX_FUTURE_SKEW` = 1 h, `DEFAULT_MAX_ENCODED_LEN` = 16 KiB.
`RouterInfoValidationPolicy::default_const()` is `const`-evaluable.

`advertises_floodfill()` reports the presence of the signed `f` letter in
`caps` and is documented as signed-but-self-asserted data: it never
implies honesty, health, or trust.

### Bounded stores: capacity, replacement, conflict, expiry

`RouterInfoStore::insert` is the only public entry point and takes a
`ValidatedRouterInfo` by value (`store.rs:118-174`):

| Incoming vs. existing | Outcome |
| --- | --- |
| newer `published` | `Replaced` (byte budget re-checked with `checked_add`) |
| older `published` | `StaleReplacement` |
| equal `published`, byte-identical record | `Idempotent` (no-op) |
| equal `published`, different signed bytes | `Conflict` (existing retained) |
| new key, over count or byte budget | `CapacityExceeded` (no mutation) |

Default `RouterInfoStoreConfig`: `max_records = 4_096`,
`max_total_encoded_bytes = 4 MiB`. A zero in either field is an explicit
reject-everything configuration. **There is no eviction** — capacity
exceeded is fail-closed, and reclamation is the caller's `remove` /
`prune(now, max_age_ms)` call.

All other stores mirror the same outcome vocabulary with their own
budgets:

| Store | `max_records` | `max_total_encoded_bytes` | Outcome enum |
| --- | ---: | ---: | --- |
| `RouterInfoStore` | 4 096 | 4 MiB | `InsertOutcome` |
| `LeaseSet2Store` | 4 096 | 4 MiB | `LeaseSet2InsertOutcome` |
| `Els2Store` | 4 096 | 8 MiB | `Els2InsertOutcome` |
| `LeaseSetStore` (type 1) | 2 048 | 2 MiB | `LeaseSetInsertOutcome` |
| `MetaLeaseSetStore` (type 7) | 1 024 | 2 MiB | `MetaLeaseSetInsertOutcome` |
| `ServerNetDb` | 8 192 | 16 MiB | `ServerInsertOutcome` |
| `ProvenanceIndex` | 8 192 | 512 KiB (64 B/entry) | `Eligibility::CapacityExceeded` |

`LeaseSet2Store` is keyed by `DestinationHash` and budgeted independently
of `RouterInfoStore`, so neither entry class can starve the other.

### I2P Base64 rules (`base64.rs`)

The I2P alphabet is
`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~` —
slots 62/63 are `-` (0x2D) and `~` (0x7E) in place of RFC 4648's `+`
and `/`. Padding is `=`, **not** `~`; `~` is the value-63 digit. A
filename that embeds a RouterHash must use exactly this alphabet, because
the RFC 4648 alphabet encodes to a different hash. The frozen form is
Plan 142 (see [closure record](../../plans/closure/sam/142-status.md)).

The codec is strict and bounded (`base64.rs:132-186`):

- length must be a multiple of four → `InvalidLength { actual }`;
- any byte outside the alphabet, **including** `+`, `/`, and `?`, →
  `InvalidCharacter { index, byte }`;
- `=` is legal only at index 2 or 3 of a chunk, and never before a
  non-padding byte → `InvalidPadding { index }`;
- decoded length over `MAX_DECODED_LEN = 512` → `DecodedTooLarge { actual,
  maximum }`.

Output length is always `4 * ceil(n / 3)`. A 32-byte SHA-256 RouterHash
encodes to exactly 44 characters; `encode_filename_prefix` is the
reseed-filename form. `I2pBase64Error` variants: `InvalidLength`,
`InvalidCharacter`, `InvalidPadding`, `DecodedTooLarge`.

### SU3 reseed (`reseed.rs`)

`parse_su3` validates the container framing only; the archive is not
touched until trust has been established. `verify_su3` /
`verify_su3_with_signers` / `verify_su3_archive` are the full pipeline.
`i2pr-su3` owns the framing; `sad-rsa` (the Marvin-Attack-hardened
pure-Rust fork of `rsa`, which removes RUSTSEC-2023-0071) owns PKCS#1
v1.5 + SHA-512. This crate implements no RSA primitive.

`ReseedSignatureType` has exactly one variant, `RsaSha512_4096`, wire
code `6`, signature length `ceil(key_bits / 8)`. Any other SU3 signature
type is `UnsupportedSignatureType`; a header signature length that
disagrees with the certificate is `SignatureLengthMismatch`; a non-zero
reserved byte is `NonZeroReserved`.

`ReseedSignerTrustSet` maps `ReseedSignerId` to `TrustedSigner`; the
verifier requires an **exact** signer match (`UnknownSigner`) before any
signature work, and enforces the certificate's `NotBefore` / `NotAfter`
(`CertificateExpired`). `ReseedSignerId` rejects anything over
`MAX_SIGNER_ID_LEN = 256` UTF-8 bytes.

**ZIP posture.** The suite accepts only `Stored` and `Deflated` entries
(`UnsupportedCompressionMethod` otherwise). There is no explicit
expansion-*ratio* check; the defence is a set of independent absolute
ceilings, each enforced both against the declared ZIP size and again
against the bytes actually read, so a lying header cannot help:

| Bound | Value | Error |
| --- | ---: | --- |
| `MAX_SU3_BYTES` (single file) | 8 MiB | `LengthExceeded` |
| `MAX_ARCHIVE_ENTRIES` | 4 096 | `ArchiveEntriesExceeded` |
| `MAX_ENTRY_UNCOMPRESSED_BYTES` (per entry) | 256 KiB | `EntryTooLarge` |
| `MAX_ARCHIVE_UNCOMPRESSED_BYTES` (cumulative) | 64 MiB | `ArchiveUncompressedBytesExceeded` |
| `MAX_ARCHIVE_ROUTERINFO_BYTES` (accepted records) | 32 MiB | `ArchiveRouterInfoBytesExceeded` |
| per-record RouterInfo | `MAX_COMMON_STRUCTURE_SIZE` | `ReseedEntryError::RouterInfoInvalid` |

Entry names are checked for path validity (`InvalidPath`) and duplicates
(`DuplicateEntry`). Each entry's filename must carry the I2P Base64
RouterHash prefix and that hash must equal the hash derived from the
contained `RouterIdentity` (`RejectedFilename` /
`RouterHashMismatch` / `RejectedValidation`).

Failure policy (`reseed.rs:11-21`): a trust, framing, or aggregate-limit
failure accepts **zero** records and mutates nothing. A single bad
RouterInfo inside an otherwise authentic archive is counted and the scan
continues. Ingestion into a store is `i2pr-netdb-persist`'s job, not
this crate's.

`ReseedParseError` variants: `MagicMismatch`,
`UnsupportedFormatVersion { .. }`, `NonZeroReserved { .. }`,
`SignatureLengthMismatch { .. }`, `LengthExceeded { .. }`,
`Truncated { .. }`, `InvalidSignerId`, `InvalidVersion`,
`UnsupportedSignatureType { .. }`, `UnsupportedFileType`,
`UnsupportedContentType`, `ArchiveEntriesExceeded { .. }`,
`ArchiveUncompressedBytesExceeded { .. }`,
`ArchiveRouterInfoBytesExceeded { .. }`, `EntryTooLarge { .. }`,
`UnsupportedCompressionMethod { .. }`, `InvalidPath { .. }`,
`DuplicateEntry { .. }`, `ZipDecode`, `SignatureInvalid`, `UnknownSigner`,
`CertificateExpired`, `SignedRegionMismatch`.

`ReseedTrustError` variants: `SignerIdTooLong { .. }`,
`UnsupportedKeyType { .. }`, `CertificateNotValid { .. }`.
`ReseedEntryError` variants: `InvalidFilename { .. }`,
`RouterHashMismatch { .. }`, `RouterInfoInvalid { .. }`.
`ReseedEntryState`: `Accepted`, `RejectedFilename`, `RejectedDecode`,
`RejectedValidation`. `ReseedVerifyOutcome`: `Accepted { accepted }`,
`RejectedTrust { reason }`.

### XOR-distance peer selection (`routing.rs`)

- `xor_distance(left, right)` is a 32-byte bytewise XOR, allocation-free.
- The distance metric is compared **lexicographically as a big-endian
  256-bit integer**, the Kademlia convention.
- `NearestSelection` implements `Ord` as `distance` ascending, then
  **`RouterHash` ascending** as the deterministic tie-break
  (`routing.rs:132-140`). Two routers at the same XOR distance therefore
  always order identically across processes and runs.
- `daily_routing_key(search_key, now)` is
  `SHA256(search_key || UTC_yyyyMMdd[8])`. `format_daily_key` produces
  exactly 8 ASCII bytes via Howard Hinnant's proleptic-Gregorian
  conversion; dates outside year 0..=9999 are `RoutingKeyError::DateOutOfRange { days }`
  rather than silently truncated. The function never reads a clock and
  never widens to local time, so the same `Date` always yields the same
  key on any host.
- `lookup_policy::select_floodfill_candidates` applies the distance
  ordering under three simultaneous bounds — the caller's candidate
  ceiling, the policy peer budget, and the caller's exclusion set.

### Peer profile store, tiers, score, and the selection policy (`profile.rs`, `profile_store.rs`, `selection.rs`)

Plan 488 layers a **profile** over the flat Plan 103 store: a tier, a
reachability state, bounded counters, and a bounded score per peer, plus a
pure selection policy that draws diverse candidate sets from it. The store
is internal and **non-advertised**; nothing here changes `router.version`,
`caps`, the published RouterInfo, or any support entry.

- **Capacity tier** (`ProfileTier`) — `HighCapacity`, `Standard`, or
  `Untracked`. The tier is derived from the peer's *signed* `caps` option,
  which is self-asserted data and is treated as a hint, never as trust.
  `PeerCapacityClass::from_capabilities` scans the whole option for a class
  letter (`K`, `L`, `M`, `N`, `O`, `P`, `X`), so it accepts both orders: the
  pinned i2pd 2.61.0 emits the class first (`"Nf"`) and this repository's own
  controlled builders append it last (`"fN"`). The class letters do not
  collide with the flag letters either implementation uses (`f`, `H`, `R`,
  `U`, `D`, `E`, `G`, `4`, `6`, `B`, `C`). A peer at or above the pinned
  Java floodfill floor (`N`) is `HighCapacity`; below it is `Standard`; a
  peer that declares no class is `Untracked`, which is an honest *unknown*,
  never a downgrade. `ProfileTier` orders **stronger-is-greater** through a
  hand-written `Ord`, so `tier < min_tier` reads as "weaker than the
  minimum".
- **State** (`ProfileState`) — `NeverTried`, `Answered`, `AnsweredEmpty`,
  `Refused`, `Misbehaving`, `Unanswered`, `Unreachable`. The distinction
  Plan 488 requires is explicit: a peer that was never tried is not the same
  as a peer that was tried and did not answer, and a peer that answered is
  demonstrably alive even when its answer was negative.
- **Score** (`ProfileScore`) — an integer in `[0, 1 000]` starting from
  `SCORE_BASE` (100), so a penalty is observable rather than clamped away at
  zero. Named credits and penalties only: `+400` answered, `+150` answered
  without the record, `+25` refused, `−50` unanswered, `−75` unreachable,
  `−300` a reply that did not match the requested key. The Plan 488
  ordering rule — *a peer that answered without having the data ranks above
  a peer that did not answer at all* — follows from these constants and is
  asserted directly. Counters saturate at their ceilings
  (`MAX_CONSECUTIVE_FAILURES` 32, `MAX_TOTAL_FAILURES` 1 000,
  `MAX_ANSWERED_COUNT` 1 000).
- **Rank** — the responsive score plus the tier's bounded bonus
  (`TIER_BONUS_HIGH_CAPACITY` 120, `TIER_BONUS_STANDARD` 40,
  `TIER_BONUS_UNTRACKED` 0), clamped to the score ceiling. It is the single
  ordering key the selection policy uses.
- **The store** (`ProfileStore`) — owns a Plan 103 `RouterInfoStore`, so the
  record ceiling (4 096) and the byte ceiling (4 MiB) keep their current
  defaults and their current semantics; the tiering is layered on top, not
  instead of it. The only insertion path consumes a `ValidatedRouterInfo`;
  there is no unchecked bypass. A peer is classified only because a
  validated record for it exists. Per-tier ceilings evict the **worst-ranked**
  peer deterministically (lowest rank first, then the highest RouterHash).
- **Maintenance** — a pass demotes an aged failure one tier per pass
  (`DEFAULT_DEMOTE_AFTER_MS` 15 min) and drops an aged failure or an
  untried peer at `DEFAULT_DROP_AFTER_MS` (60 min). Both transitions are
  counted, the peer record and its byte accounting are released together,
  and the pass is idempotent.
- **Projection** (`ProfileProjection`) — a bounded, sanitized, deterministic
  text projection: a magic line, a record count, a SHA-256 body digest, and
  one line per peer carrying only the RouterHash, the tier, the state, the
  bounded counters, the floodfill flag, the capacity-evidence flag and two
  timestamps. No address, no key material, no session state, no payload. A
  corrupt or oversized projection is **discarded with a count**, never a
  startup failure.
- **Selection** (`select_candidates`) — a pure function. It filters by
  exclusion, minimum rank, minimum tier, floodfill requirement and the
  participation cap; orders the survivors by rank descending with the
  RouterHash ascending as the tie-break; **shuffles** them with a
  caller-supplied seed before the pick; and then applies the /16 diversity
  rule — no more than `max_per_prefix16` peers from one leading-two-byte
  network prefix per selection. When the store cannot satisfy the rule the
  selection returns **fewer** candidates; it never violates the rule to
  reach the requested count. The returned order is by rank descending, so a
  caller can see that a responsive peer was preferred. The participation
  ledger (`ParticipationLedger`) is bounded in size and evicts its oldest
  tracked peer rather than growing without limit.

### Peer eligibility and the minimum-version floors (`version.rs`)

Plan 491 binds the specification's obligation rows to **this** router. The
declared level (`CONTROLLED_ROUTER_VERSION`, owned by `local.rs`) is parsed
once into `CONTROLLED_API_VERSION`; `CONTROLLED_VERSION_FLOORS` derives the
two floors from the table; `MIN_PEER_VERSION_FOR_TUNNEL_BUILD` and
`MIN_FLOODFILL_VERSION_FOR_DSM` are the derived constants. A compilation
failure — not a runtime fallback — is what happens if the table stops
imposing a floor at the declared level.

The two constants live here rather than in `i2pr-proto` because the
derivation is keyed on the declaration `i2pr-netdb` owns. Keeping the
derivation and the declaration in one crate is what stops the floors from
becoming a second, hand-maintained copy of the truth.

`published_version_of` reads a validated record's `router.version` and
returns the three-state `PublishedVersion`. `tunnel_peer_eligibility` and
`dsm_target_eligibility` turn that into a typed `VersionEligibility`:
`Eligible`, `UnknownVersion`, `UncomparableVersion`, or `BelowFloor`. The
decision is *fail-closed*: an unknown or uncomparable version is refused
whatever the floor is.

`VersionRefusalCounts` is the counted vocabulary. It holds three counters
and nothing else — no peer hash, no address, no key, no version string — so
a refusal can be reported without disclosing who was refused.

### The shared version-gated floodfill selection (Plan 503, `lookup_policy.rs`)

Plan 491 built one version-gated selection — `PublicationCoordinator::
nearest_eligible_floodfills` — and it had **no production caller**. The
router's two live `DatabaseStore` sends selected floodfills by XOR distance
alone, through `select_floodfill_candidates`, which filters on nothing but
distance and exclusion. So the router published to floodfills that publish
no API version, an uncomparable version, or a version below the floor.

Plan 503 puts the gate in the crate that owns the ordering, so the closed
enforcement point and the live paths are **one** implementation:

- `nearest_floodfill_candidates` is the shared ordering core — the nearest
  floodfill set for a routing key, with the caller's exclusions applied and
  the set truncated to `policy.max_candidates_considered()`. The exclusion
  set is the caller's; a caller that must also exclude a target adds it.
- `select_floodfill_candidates` keeps its signature, its set, its order, its
  truncation and its exclusion semantics, and delegates to the core with the
  target added to the excluded slice.
- `select_version_gated_floodfills` applies `dsm_target_eligibility(
  published_version_of(record))` to each nearest candidate and returns
  `VersionGatedFloodfillSelection { targets, refusals, examined }`. A
  floodfill that is unknown, uncomparable or below the floor is **never** a
  target, and every refusal is counted by reason. A refusal is never a
  silent skip.
- `PublicationCoordinator::nearest_eligible_floodfills` now delegates to the
  shared selection with the local RouterHash as both the routing key and the
  exclusion — the shape the hand-rolled selection always used. Its public
  behaviour is unchanged.

**The examined count is the identity the gate can carry exactly.** It counts
only the candidates whose stored record could be read, so every examined
candidate is either an accepted target or a refusal counted by reason, and
`examined == accepted + refused` holds. The unreadable branch is unreachable
today — the candidate list is derived from the same store the records are
read from, and the store is borrowed immutably for the whole selection — but
it is written so the identity cannot drift if that ever changes.

The selection is **runtime-neutral**: no Tokio, no async function, no
socket, no filesystem, no clock, no task. The `i2pr-netdb` section of
`scripts/check-runtime-boundaries.sh` enforces that over the whole crate,
`version.rs` and `selection.rs` included.

### The lab-scoped target selection (Plan 561, `lookup_policy.rs`)

Plan 561 lets an authorized private LAN exchange RouterInfo stores with an
operator-named peer set, because no lab node can be a floodfill: `is_publicly_routable_host`
refuses a private address, and a capability letter is evidence-gated (Plan 560).
The selection half is one function, and it reuses Plan 503's gate rather than
inventing a second one:

- `nearest_listed_candidates` is the ordering core for an **explicit** candidate
  set: the listed hashes intersected with the store, the caller's exclusions
  applied, ordered by XOR distance and truncated to
  `policy.max_candidates_considered()`.
- `select_version_gated_lab_targets` applies the **same** `gate_candidates` to
  those candidates and returns the same `VersionGatedFloodfillSelection`, so
  `examined == accepted + refused` holds for this form too.
- A listed peer this router holds **no record** for is not a candidate: the key
  cannot fabricate a target, and the caller sees `RefusedNoTarget` as it does
  today.

The set is a **fallback**, never a displacement: the publication computes the
version-gated floodfill selection first and consults the lab set only when that
selection is empty (`RouterInfoPublicationOwner::cycle_batch`). Nothing here
widens floodfill eligibility — a peer that is not listed is not a candidate, and
a listed peer does not become a floodfill on this router's behalf.

### The floodfill-indexed routing table, the exploration job, and the optimized lookup (`bucket_set.rs`, `exploration.rs`, `optimized_lookup.rs`)

Plan 489 replaces the flat, undifferentiated peer map with a **bounded,
day-keyed Kademlia table over the floodfill set only**, plus a pure
selection policy that draws from it. The table is internal and
**non-advertised**; nothing here changes `router.version`, `caps`, the
published RouterInfo, or any support entry.

- **Only floodfills are indexed** (`BucketSet::insert_signed`). A peer
  whose own signed `RouterInfo` does not advertise `f` is refused with
  `TableInsertOutcome::RejectedNotFloodfill` and counted. Connectivity
  alone never earns a peer a place in the table.
- **Evidence, not trust** (`FloodfillEvidence`). A `Signed` entry has
  published its own `f` capability in a validated `RouterInfo`. A
  `Suggested` entry was named as a routing-table member by a peer whose
  own `f` capability was observed; its own `RouterInfo` has not been
  resolved yet. `insert_suggested` accepts a suggestion **only** from a
  peer already indexed with `Signed` evidence — a peer that is not a
  verified floodfill can never introduce another peer. A `Suggested`
  entry is promoted to `Signed` the moment its own record is resolved,
  and `retain_verified` evicts a peer whose resolved record shows it is
  *not* a floodfill.
- **The keyspace is date-keyed.** A peer's position is
  `daily_routing_key(router_hash, date)` — the same daily key the
  lookup path already uses. `BucketSet::rotate` recomputes every
  position against the new UTC day and the new anchor. The peer set
  survives the rotation; the *keyspace* rotates. The entry count never
  grows across a rotation, so a clock jump cannot push the table past
  its bound.
- **The partition and the eviction.** The table is anchored at the
  router's own position in today's keyspace
  (`daily_routing_key(local_router_hash, date)`) and split into
  `BUCKET_COUNT` (256) buckets by the count of leading zero bits of the
  XOR distance between a peer's position and the anchor — the
  libp2p-Kademlia shape. Within a bucket the peers are ordered by
  distance to the anchor. When a bucket is full, the peer **furthest
  from the anchor** leaves, with the **highest `RouterHash`** breaking a
  distance tie; a peer that is not strictly closer than the departing
  one is refused rather than displacing a better neighbour. The same
  rule governs the global ceiling (`MAX_TABLE_SIZE`).
- **Selection is target-relative** (`BucketSet::select`). The anchor
  decides the partition and which peer is evicted first; it never
  decides which peer a lookup prefers. `select` returns the peers
  closest to a supplied routing key, ordered by XOR distance with the
  lower `RouterHash` breaking a tie, bounded by the requested count.
- **The optimized plan** (`plan_optimized_lookup`) is a pure function
  over the table and the flat store. It splits the table's peers into
  **queryable** (the router holds the peer's `RouterInfo`, so the peer
  can be addressed and asked) and **pending** (the table knows the peer
  but its `RouterInfo` is unresolved, so the peer cannot be asked yet).
  A peer whose resolved record shows it is *not* a floodfill is neither:
  it is **refused** and counted. Both lists are bounded
  (`MAX_OPTIMIZED_QUERYABLE`, `MAX_OPTIMIZED_PENDING`).
- **The exploration job** (`ExplorationJob`) is a bounded accounting
  unit for one exploratory `DatabaseLookup`: a **peer budget**
  (`DEFAULT_EXPLORATION_MAX_PEERS` 8), a **deadline**
  (`DEFAULT_EXPLORATION_DEADLINE_MS` 30 s), and an **outstanding table**
  bounded by `MAX_EXPLORATION_OUTSTANDING` (16). A reply's suggestions
  are accepted up to `MAX_EXPLORATION_SUGGESTIONS` (64) per reply; the
  rest are counted as dropped. A timeout releases the outstanding slot
  but the query still counts against the budget. Cancelling releases
  every slot and consumes the budget — a cancelled exploration never
  refunds a query.
- **The projection** (`BucketSet::encode_projection` /
  `decode_projection`) is bounded (`MAX_PROJECTION_BYTES` 128 KiB),
  sanitized and digest-framed: a magic prefix, a format version, the
  UTC day the table was built for, the peers' `RouterHash`es and their
  evidence labels, and a SHA-256 digest over the body **verbatim**. No
  address, no key material, no session state, no payload. A malformed,
  oversized, truncated or digest-mismatched projection is refused with
  a typed error, and the caller discards it with a count rather than
  failing startup. The projection carries its day, so a **restart never
  resurrects an expired table**.
- **The lookup engine extension** (`lookup_engine.rs`,
  `lookup_id.rs`). `LookupKind::Exploratory` (wire lookup type `3`)
  joins the vocabulary, and `RouterInfoLookup::start_with_candidates`
  starts a lookup whose candidates come from an explicit, ordered list
  instead of the flat store; the list is truncated to
  `MAX_PINNED_CANDIDATES` (64). Everything else is unchanged: the
  deadline, the peer budget, the duplicate coalescing, the suggestion
  merging and the fail-closed terminal states behave exactly as before,
  and a lookup that used to fail closed still fails closed. An
  exploratory lookup is never completed by a `DatabaseStore`: its
  answer is a `DatabaseSearchReply`, and only the peer list is
  consumed.
- **Runtime neutrality.** The table, the job and the plan read no
  clock, open no socket and touch no file. Every time input — the
  publication date, the day boundary, the deadline — is supplied by the
  caller, so the table's contents are reproducible. The crate-local
  guard `tests/profile_boundary.rs` enforces this, including a clock
  read (`std::time::Instant`, `std::time::SystemTime`) as a forbidden
  construct with its own inverted probe. **Plan 497** adds the crate's
  own section to the repository-wide guard
  `scripts/check-runtime-boundaries.sh` (12 rules, one positive control
  per rule), so the crate is no longer unpoliced by that script. The
  script's rule set keys on the **module**, not the address type:
  `std::net` is forbidden and `core::net` is the permitted spelling,
  because the crate parses peer addresses with `core::net::IpAddr`. The
  crate-local guard stays in place: Plan 488's informational finding F5
  expected the duplication to be removed when F1 closed, and closing F1
  did not remove it.

### The preferred-order lookup entry point (Plan 497, `lookup_engine.rs`)

Plan 489's `start_with_candidates` **freezes** the candidate list. Plan 497 adds
a second entry point, `RouterInfoLookup::start_with_preferred`
(`lookup_engine.rs:373`), for the case where a **cache of derived state** — the
daemon's floodfill-indexed routing table — has an opinion about the *order* but
must not be allowed to change the candidate *set*.

- **The set is never reduced.** `start_with_preferred` computes exactly the
  selection `start` computes —
  `lookup_policy::select_floodfill_candidates` (`lookup_policy.rs:257`) — and
  then only **reorders** it. A preferred peer the flat store would not have
  served is ignored, and the target stays excluded exactly as it is for every
  other entry point (`lookup_policy.rs:266` inserts the target into the
  exclusion set). The table may reorder; it may never widen.
- **The preference is a priority prefix, not a closed set.** On every later
  advance the engine re-selects against the authoritative store and puts the
  preferred peers first (`lookup_engine.rs:588`), so **a peer ingested while the
  lookup runs is still queried**. A preferred peer the store no longer holds as
  a floodfill advertiser drops out of the prefix on that advance
  (`lookup_engine.rs:606`).
- **`start_with_candidates` is unchanged.** It keeps its closed-list behaviour:
  the list is pinned, truncated to `MAX_PINNED_CANDIDATES` (64)
  (`lookup_engine.rs:341`), and the engine never re-sorts it or consults the
  flat store behind the caller's back. The two entry points are **not** the
  same thing, and a test pins the difference.

**The two ordering metrics are different quantities.** The routing table orders
a peer by its **daily keyspace position** against the routing key
(`bucket_set.rs:530` — `distance(entry.position, *target)`), because a table
entry's `position` is `daily_routing_key(router_hash, date)`
(`bucket_set.rs:145`, and `position_of`). The flat store orders by the peer's
**canonical `RouterHash`** XOR distance against the routing key
(`lookup_policy.rs:274` — `xor_distance(&key, routing_key)`, with
`xor_distance` in `routing.rs:115`). Both measure an XOR distance, but over
different values — the day-keyed position versus the raw hash — so the two
orders can disagree. That is what makes the table's answer a genuine
**reordering** rather than a restatement of the flat store's own order.

### The per-lookup peer budget (Plan 500, `lookup_engine.rs`)

`LookupPolicy::max_peers_per_lookup` (default 8) is a **hard ceiling on the
number of peers a lookup queries**. It is enforced in the engine's single
attempt site, `advance_attempt` — the one place `start`,
`start_with_candidates`, `start_with_preferred` and the response-driven
advance all emit an attempt from — so the budget binds on **every** entry
point rather than on one of them.

**The budget narrows attempts, never candidates.** The check sits *before* the
peer is pushed onto the lookup's `queried` set and *before* the attempt
counter moves, so a candidate the budget prevented querying stays
unqueried, and the candidate list itself is untouched. Plan 489's pinned list
and Plan 497's preference prefix are both unchanged: the engine still knows
the same peers, it simply stops asking sooner.

The exhaustion is **typed and distinguishable**. `LookupFinalState` carries
two separate terminal states:

| State | Means |
| --- | --- |
| `PeerExhausted` | the **candidate list** ran out — the lookup asked every peer it could and none answered |
| `PeerBudgetExhausted` | the **policy** ceiling on attempts was reached while candidates were still left |

`LookupFinalState::label()` returns the stable label a receipt counts the
state under (`"peer-exhausted"`, `"peer-budget-exhausted"`, …), and the
`Display` impl delegates to it, so the same final state always lands in the
same bucket.

**The behaviour change is on the failure path.** A lookup that *succeeds*
within the budget is unaffected. A lookup that *fails* now stops at the
budget instead of querying as many peers as the candidate list holds (up to
`max_candidates_considered`, 32) — so it does less work, finishes sooner,
and may fail where it previously succeeded. That is the declared policy's
intent: two distinct ceilings, the tighter one on peers actually queried.

### Transport-neutral lookup and publication machines

`LookupKind` has two variants with I2NP lookup-type bits:
`RouterInfo` → `2`, `LeaseSet2` → `1`. `LookupId` is
`(request_id, kind, target RouterHash)`; the machine never aliases a
caller-supplied request id.

- `lookup_action::LookupAction` — `SendDatabaselookup { .. }` carrying the
  typed `DatabaseLookupMessage` to dispatch, `NeedExploratoryReplyPath`,
  `Complete { .. }`.
- The machine **refuses to emit a standards-conformant `DatabaseLookup`
  until a `ReplyPath` has been supplied** (`StartOutcome::NeedsReplyPath`).
  A direct peer link is not equivalent to a reply path.
- `databaselookup::build_databaselookup` puts the **raw `RouterHash`** on
  the wire as the key — not the daily routing key — takes `from` /
  reply-tunnel fields from the supplied reply path, and bounds excluded
  peers by `LOOKUP_EXCLUDED_PEER_BUDGET = 256`.
- `decompress_router_info` enforces `MAX_COMPRESSED_ROUTER_INFO_BYTES = 16 KiB`
  and `MAX_DECOMPRESSED_ROUTER_INFO_BYTES = 32 KiB` **before** allocating
  the output buffer.
- **Bounded duplicate suppression** is three separate ceilings:
  `MAX_WAITERS_PER_LOOKUP = 32` per active lookup (`WaiterSet`),
  `MAX_COALESCED_LOOKUPS = 8` distinct targets
  (`CoalescedRouterInfoLookup` / `CoalescedTargets`), and
  `MAX_SUGGESTED_HASH_LIMIT = 256` (ceiling) against
  `DEFAULT_SUGGESTED_HASH_LIMIT = 64` on the accepted `DatabaseSearchReply`
  suggestion set. Each `add` returns `bool` and is a no-op at capacity.
- `lookup_policy::LookupPolicy` defaults: `max_peers_per_lookup = 8`,
  `total_deadline_ms = 5_000`, `per_attempt_deadline_ms = 1_500`,
  `max_suggested_hashes = 128`, `max_candidates_considered = 32`. All
  are caller-overridable and validated at construction
  (`LookupPolicyError`). **Plan 500** makes `max_peers_per_lookup`
  load-bearing: it is the ceiling on the number of peers a lookup queries,
  enforced in the engine's attempt site (see *The per-lookup peer budget*
  above). `max_candidates_considered` remains the separate ceiling on the
  candidate set the selector produces.
- `PublicationCoordinator` emits one bounded `DatabaseStore` per nearest
  floodfill, tracks acknowledgement tokens, **never re-signs the local
  RouterInfo** (a retry reuses the originally encoded bytes and the
  originally minted reply token), and surfaces `needs_verification_lookup()`
  for the verification path. **Plan 516** changes the wire: the store
  message carries the **minted** reply token rather than zero, in the
  reference's **direct-reply** form -- a nonzero token, a **zero** reply
  tunnel id (the reference's *"zero tunnelID means direct reply"*,
  `libi2pd/I2NPProtocol.cpp:285`), and the local hash as the reply gateway
  (`:287-289`). Until then the token was minted, recorded and documented as
  the key the peer would correlate the acknowledgement with, and then left
  off the wire, so `correlate_delivery_status` could never match. The
  coordinator also publishes an **explicitly registered record**
  (`PublicationLocalRecord`) rather than re-encoding a snapshot, so the
  store message's key, its reply gateway and its payload are provably one
  record. `MAX_PUBLICATION_ATTEMPTS = 32` bounds concurrent
  attempts; `PublicationError` is `UnknownRequest { .. }`,
  `AlreadyTerminal { .. }`, `ReplyTokenReuse { .. }`.
  `PublicationAttemptRecord` (Plan 117 §5.2) carries the typed
  `DatabaseStoreMessage`; the runtime owns standard-header field
  assignment and the single canonical envelope encode.
- `store_message::handle_unsolicited_databasestore` refuses any payload
  other than `DatabaseStoreData::RouterInfoCompressed` — `LeaseSet`,
  `LeaseSet2`, `MetaLeaseSet`, `EncryptedLeaseSet`, and `Deferred` are
  all `UnsupportedPayload` — then decompresses under the same ceilings,
  binds the derived RouterHash to the message key (`KeyMismatch`), runs
  the full validator, and maps the `InsertOutcome` onto
  `UnsolicitedStoreOutcome`. `UnsolicitedStorePolicy::Reject` is
  `NotAllowed` before any parsing.

### `ValidatedLeaseSet2` and `LeaseSet2Store`

`ValidatedLeaseSet2::from_lease_set2` is the only constructor and
enforces the Plan 119 Phase H order
(`lease_set2.rs:217-315`): length → key derivation from the embedded
Destination → optional `expected_key` check (`DestinationMismatch`) →
**signature verification against the signing key embedded in the LS2's
own Destination, over the preimage `0x03 || LeaseSet2::signed_bytes()`**
(`InvalidSignature`) → disclosure policy → offline-delegation expiry →
encryption-key policy → freshness → wrap.

- **Encryption-key type and matching.** The record must yield exactly
  one usable X25519 key for ECIES-X25519-AEAD-Ratchet routing:
  none is `NoUsableX25519`, more than one is `DuplicateX25519`.
  `encryption_keys()` exposes the published public key sections
  (`i2pr_proto::LeaseSet2EncryptionKey`) without handing back the wrapped
  record, so a caller cannot bypass the validation gate.
- **Expiry.** `published` beyond
  `max_future_skew_seconds` (default 1 h) is `ExcessiveFuture`;
  `expires <= now` is `Expired`; every lease already past is
  `AllLeasesExpired`.
- **Disclosure.** `is_unpublished()` and
  `disclosure_block() -> Option<LeaseSetDisclosureBlock>` mark a record
  that must not be served (`LeaseSetDisclosureBlock::Unpublished` or
  `::BlindedPublicationDeferred`). A record that *requests*
  blinded-on-publication is rejected outright
  (`BlindedPublicationDeferred`) while type 5 remains the blinding
  mechanism. An expired offline Ed25519 delegation is
  `OfflineSignatureExpired`.
- `LeaseSet2ValidationError` variants: `EncodedTooLarge { actual, maximum }`,
  `InvalidSignature`, `DestinationMismatch`, `NoUsableX25519`,
  `DuplicateX25519`, `BlindedPublicationDeferred`, `OfflineSignatureExpired`,
  `AllLeasesExpired`, `ExcessiveFuture { skew_secs, max_skew_secs }`,
  `Expired { expires_secs, now_secs }`, `ArithmeticOverflow`,
  `Crypto(CryptoError)`.

Classic LeaseSet (type 1) and MetaLeaseSet (type 7) use
`LeaseSetValidationError`: `EncodedTooLarge`, `DestinationMismatch`,
`NoLeases`, `Expired`, `InvalidSignature`, `Crypto(CryptoError)`,
`Codec(CodecError)`. The classic store uses deterministic
**earliest-expiry** replacement; `ValidatedMetaLeaseSet::is_unpublished()`
and `is_blinded_on_publication()` gate MetaLeaseSet disclosure.

### Provenance (`provenance.rs`)

Provenance is deliberately **separate from validation**: a validated
record is not implicitly answerable, replicable, or persistable. Each
record carries `(NetDbNamespace, InboundProvenance, StorePurpose,
observed_at_ms)`.

- `NetDbNamespace` is `MainRouter` or `Client(ClientNamespaceId)`.
- `InboundProvenance` is `AuthenticatedDirectPeer`, `RouterTunnel`,
  `ClientTunnel`, `Local`.
- `StorePurpose` is `PublishedStore`, `LookupResponse`, `FloodReplica`,
  `LocalPublication`.

The four policy predicates return `Eligibility`:

| Predicate | Rule |
| --- | --- |
| `may_answer_router_lookup` | main-router namespace, router-bound inbound, `PublishedStore` |
| `may_answer_client_lookup` | client lookup-response metadata **never** grants router-answer eligibility |
| `may_replicate` | main-router namespace, **token-bearing** `PublishedStore`; a zero-token `FloodReplica` is `ReplicaCannotReflood` and is never re-flooded |
| `may_persist` | main-router namespace and an answerable purpose |

`Eligibility` variants: `Allowed`, `WrongNamespace`, `LookupResponseOnly`,
`ClientTunnelOnly`, `ReplicaCannotReflood`, `Expired`, `NotPublished`,
`CapacityExceeded`. A restored record's provenance is never a silent
default: `i2pr-netdb-persist` restores through mandatory revalidation and
narrows provenance to flood replica.

**Privacy.** `RecordId`'s `key` is rendered `"[redacted]"` in `Debug`, and
`ClientNamespaceId` renders as `ClientNamespaceId(..)`. This crate holds
no peer or namespace identity in any other serialized form.

### Replication (`replication.rs`)

`ReplicationPlanner` produces a bounded, source-excluding
`ReplicationPlan` of `DirectFloodAction`s over the current **and** next
daily routing keys, so a rollover is covered before it happens
(`RoutingKeyClass::Current` / `::Next`, `NEXT_KEY_TARGETS = 2`). Defaults:
`fanout = 3`, `max_candidates = 256`, `max_work = 4 096`,
`max_record_age_ms = 1 h`, `deadline_ms = 30 000`; rollover offsets are
`RI_ROLLOVER_MS = 45 min` and `LS_ROLLOVER_MS = 10 min`. The source peer
is always excluded, and a `DirectFloodAction` carries **no tunnel or
gateway route** — failed direct replication cannot silently name a
fallback. Only token-bearing publisher stores are planned; zero-token
flood replicas are never reflooded. `nearest_peers(peers, target, limit)`
applies the same XOR-distance-then-`RouterHash` ordering.

### Local RouterInfo builder and the non-advertisement guard (`local.rs`)

`LocalRouterInfoBuilder` borrows a `RouterIdentityBundle` for the length
of one call; it never clones private key material and never retains the
bundle. Every build path signs and then immediately self-validates the
record through `ValidatedRouterInfo::from_router_info` before returning
a `LocalRouterInfo`.

- `controlled_router_options()` declares `router.version =
  CONTROLLED_ROUTER_VERSION` (`"0.9.62"`) and `netId = CONTROLLED_NET_ID`
  (`"2"`). `router.version` is an I2NP feature/API level, not a release
  string, and is pinned by a test that fails if the declaration outruns
  the implemented I2NP surface. A controlled record omitting `netId` is
  marked unreachable by the reference, so it is always present.
- **The non-advertisement guard** is `validate_options`
  (`local.rs:344-358`): if a `caps` mapping is present, any of
  `f B K L M N P R S U X` is refused with
  `LocalRouterInfoError::InvalidMapping { context: "caps" }`. That covers
  floodfill (`f`), bandwidth tiering (`B`), and the transport-capability
  letters. `BandwidthClass` derives a data-only tier from configured rates;
  it does not authorize publication or construct a `caps` value. The **normal**
  build path carries zero `RouterAddress` entries,
  and a supplied transport style is `ForbiddenTransport { style }`.
- `build_floodfill`, `build_floodfill_reachable`, and
  `build_floodfill_withdrawal` are the **controlled** paths, and each is
  permit-gated: they require a `FloodfillAdvertisementPermit`, and
  `build_floodfill_reachable` additionally requires a
  `LoopbackReachabilityProof`. A normal daemon config can never mint
  either (`LocalRouterInfoError::UnqualifiedFloodfillAddress` otherwise).
- **Plan 520** adds `build_with_ssu2_address`, the **non-floodfill** addressed
  builder. It signs a record carrying **one** qualified SSU2 address, and it
  takes **no** floodfill permit, so it cannot mint `caps=f`: the permit stays
  the only route to the floodfill capability. The address is accepted only
  when the netdb's **own** qualification rule accepts it
  (`is_qualified_ssu2_address`: the transport style is `SSU2`, the options
  are `host`, `port`, `mtu`, `v`, `s` and `i` with an optional `caps`, the
  port is non-zero, the MTU is within `1280..=9000`, `v` is `2`, and the
  optional `caps` is a unique stock `4`/`6`/`B` string with no `C` and any
  family digit covering the host; the role-bearing form is qualified by the
  third rule, not this builder). An address the rule refuses is
  never signed and never installed
  (`LocalRouterInfoError::UnqualifiedAddress`).
- `LocalRouterInfoError` variants: `ForbiddenTransport { style }`,
  `InvalidMapping { context }`, `SigningFailed`,
  `UnqualifiedFloodfillAddress`, `UnqualifiedAddress`,
  `Validation(RouterInfoValidationError)`.

### Resource accounting owned here (`resource.rs`)

`FloodfillResourceBudget` is a `Clone`-able `Arc<Mutex<..>>` counter set
whose `reserve(kind)` returns `Option<ResourceLease>`; the lease releases
its slot in `Drop`, so every path — success, refusal, error, or teardown —
returns the budget. Defaults: `active_requests = 128`,
`queued_effects = 256`, `queued_bytes = 4 MiB`,
`crypto_validations = 1 024`, `direct_flood_attempts = 128`,
`maintenance_records = 256`. `ResourceKind`: `ActiveRequest`,
`QueuedEffect`, `QueuedBytes(usize)`, `CryptoValidation`,
`DirectFloodAttempt`, `MaintenanceRecord`. `queued_bytes` uses
`checked_add` and refuses rather than wrapping.

This is the **only** interior mutability in the crate; there is no
channel, no queue with an unbounded variant, and no `spawn`.

### Server store and DatabaseStore publication path

`ServerNetDb` is the main-router-only admission gate. It couples a
`ProvenanceIndex` with the validated record stores and **never treats the
client `RouterInfoStore` / `LeaseSet2Store` iterators as answerable
views**. `ValidatedNetDbRecord` is an enum over `RouterInfo`, `LeaseSet`,
`LeaseSet2`, `MetaLeaseSet`, `EncryptedLeaseSet2`. `insert` takes explicit
provenance and validates before any server-authority mutation;
`ServerInsertOutcome` is `Inserted`, `Replaced`, `Idempotent`, `Conflict`,
`Stale`, `CapacityExceeded`. The `*_for_answer` getters and
`database_store_for_answer` consult the provenance predicates first, so a
rejected record is unreachable by construction. `maintenance_batch` and
`daily_rollover_due(last_ms, now_ms)` bound periodic work.

`FloodfillStoreService` (Plans 273–274) accepts only explicit
authenticated ingress classifications (`FloodfillIngress`), validates
before mutation, and returns bounded typed effects
(`FloodfillStoreEffect::Stored { .. }`, `FloodfillAck`,
`ReplicationCandidate`). Zero-token replicas are stored without
acknowledgment and without re-flood eligibility. `handle_lookup` returns
`FloodfillLookupEffect::NoResponse(LookupFailure)` or
`::Reply(FloodfillReplyIntent::{Direct, Tunnel})` plus `ReplyProtection`,
using a **one-shot supplied-key** ECIES path; the service must not reach
for destination session state. `FloodfillStorePolicy` defaults:
`window_ms = 10_000`, `max_global_requests = 4_096`,
`max_source_requests = 64`, `max_key_requests = 32`,
`max_global_bytes = 4 MiB`, `max_source_bytes = 256 KiB`,
`max_compressed_bytes = 64 KiB`, `max_record_bytes = 64 KiB`,
`max_crypto_validations = 1 024`, `max_provenance_age_ms = 24 h`,
`lookup_reply_peer_count = 3`, `max_reply_bytes = MAX_I2NP_PAYLOAD_SIZE`,
`own_router_hash = None`. Internal trackers: `MAX_TRACKED_SOURCES = 1024`,
`MAX_TRACKED_KEYS = 2048`.

### Floodfill role and the advertisement gap

`FloodfillRoleController` is a **vocabulary and state machine**, not a
daemon service. `FloodfillEligibilitySnapshot::eligible()` is the
conjunction of nine daemon-owned signals (controlled qualification
permit, qualified SSU2 address, direct reachability, NetDB ready, storage
ready, maintenance ready, resource headroom, sane clock, healthy
supervision). `FloodfillRoleState` is `Disabled`, `Eligible`,
`Activating`, `Active`, `Draining`, `Failed`; losing eligibility from a
live state yields `FloodfillRoleEffect::WithdrawAdvertisementAndStopAdmission`,
and `accepts_new_work()` is true only in `Active`. The advertisement
token itself is a zero-sized `FloodfillAdvertisementPermit` that only
`complete_activation()` can mint.

**No floodfill advertisement is claimed by this crate.** It owns the
permit type and the eligibility vocabulary so the daemon has one
unambiguous authority surface; daemon role lifecycle, qualification
composition, and any advertisement emission live in `i2pr-daemon`. Per
`specs/support.toml`, daemon role lifecycle, qualification, and all
floodfill advertisement remain unimplemented/unclaimed.

### Encrypted LeaseSet2 (type 5) and the floodfill floor

`els2.rs` (Plan 332) and `els2_auth.rs` (Plan 333) implement type 5 as
real code, not a stub. What the source actually does:

- **Key binding.** A type-5 record lives at
  `SHA-256(sigtype || blindedPublicKey)`. `BlindedStorageKey` is that
  DHT storage key. `ValidatedEncryptedLeaseSet2::validate` re-derives the
  storage key from the record's own blinded public key and, when the
  caller supplies `expected_key`, requires a match
  (`StorageKeyMismatch`) — this is what stops a record minted under one
  day's blinded key from being accepted at a lookup for another.
- **Validation order** (`els2.rs:1427-1429`): length → blinded sigtype
  (`UnsupportedBlindedSigtype`) → blinded public-key decode
  (`InvalidBlindedPublicKey`) → storage key → offline delegation
  (`OfflineSignatureExpired`, `InvalidOfflineSignature`) → record
  signature (`InvalidSignature`, and the unblinded sigtype is checked
  first, `UnsupportedTransientSigtype`) → freshness
  (`ExcessiveFuture`, `Expired`) → wrap.
- **Two layers.** The `credential` and `subcredential` derivations
  (`ELS2_CREDENTIAL_PERSONALIZATION = b"credential"`,
  `ELS2_SUBCREDENTIAL_PERSONALIZATION = b"subcredential"`) bind the
  record to knowledge of the *unblinded* signing public key. Layer keys
  are HKDF-SHA256 over `ELS2_LAYER1_HKDF_INFO = b"ELS2_L1K"` and
  `ELS2_LAYER2_HKDF_INFO = b"ELS2_L2K"`, each
  `ELS2_LAYER_KEY_MATERIAL_LENGTH` bytes (32-byte ChaCha20 key + 12-byte
  nonce). The ChaCha20 stream starts at **block counter 1**, not 0.
  `encrypt_no_auth_outer_ciphertext` /
  `decrypt_no_auth_outer_ciphertext` are thin wrappers over the
  general `encrypt_outer_ciphertext` / `decrypt_outer_ciphertext` entry
  points that Plan 333 generalized to take an optional
  `Layer1Authorization`.
- **Layer-1 flags.** `ELS2_LAYER1_FLAG_PER_CLIENT = 0x01`,
  scheme bits `ELS2_LAYER1_SCHEME_MASK = 0x06` at
  `ELS2_LAYER1_SCHEME_SHIFT = 1`, with `ELS2_LAYER1_SCHEME_DH = 0x00` and
  `ELS2_LAYER1_SCHEME_PSK = 0x01`. Bits in
  `ELS2_LAYER1_RESERVED_MASK = 0xf0` are `Layer1ReservedFlags`; unknown
  bits are `UnrecognizedLayer1Flags`; a per-client flag with no
  authorization material is `InconsistentLayer1Authorization`.
- **Per-client authorization** (`els2_auth.rs`). One HKDF code path for
  both mechanisms: `HKDF(salt, authInput, label, ELS2_AUTH_OKM_LENGTH = 52)`
  sliced `0..32` (key) / `32..44` (IV) / `44..52`
  (`ELS2_AUTH_CLIENT_ID_LENGTH = 8`). PSK uses
  `ELS2_PSK_AUTH_HKDF_INFO = b"ELS2PSKA"`; DH uses
  `ELS2_DH_AUTH_HKDF_INFO = b"ELS2_XCA"` with
  `ELS2_DH_AUTH_KEY_TYPE_CODE = 4` and an ephemeral X25519 keypair per
  publication. The recovered `AuthCookie` is
  `ELS2_AUTH_COOKIE_LENGTH = 32` bytes and is prepended to the **layer-2**
  key input only, so a client that cannot recover it derives a wrong
  layer-2 key while layer-1 plaintext stays visible. `recover_auth_cookie`
  matches client identifiers in **constant time**
  (`i2pr_crypto::constant_time_eq`) and returns one
  `Els2AuthError::NotAuthorized` for both a wrong secret and an absent
  one, so the response is not an oracle. The bounded `AuthBlock` codec
  caps clients at `MAX_ELS2_AUTH_CLIENTS = 255`
  (`ELS2_AUTH_CLIENT_LENGTH = 40` per entry) and
  `MAX_ELS2_CLIENT_NAME_LENGTH = 64`. Secrets are
  `Zeroizing<[u8; 32]>` with no `Debug`/`Display`, no serde, and
  `Els2ClientAuthSecret` enforces the four `Els2AuthSecretRole`s so a PSK
  can never be used where a DH private key belongs
  (`WrongSecretRole`).
- **Blinding lifecycle.** `BlindingSchedule` owns the per-UTC-day
  material, refuses to mix an old `alpha` with a new signing key /
  storage key / address, supports bounded precomputation, and makes
  rollover atomic and restart-safe. `utc_blinding_day`,
  `day_bound_expiry_offset`, and `next_utc_day_boundary_seconds` are the
  clock helpers; the record's expiry is bound to the same UTC day.
- **Bounds.** `MAX_ELS2_INNER_LEASE_SET_LENGTH = 8 KiB`;
  `MAX_ELS2_OUTER_CIPHERTEXT_LENGTH = MAX_ELS2_INNER_LEASE_SET_LENGTH +
  2 * ELS2_SALT_LENGTH + 2` (8 258) — derived from the framing rather
  than asserted, after Plan 332 measured the real 66-byte ciphertext
  overhead in place of the 130 it first recorded; and
  `MAX_ELS2_RECORD_LENGTH = MAX_ELS2_OUTER_CIPHERTEXT_LENGTH + 128`
  (8 386), the default `Els2ValidationPolicy::max_encoded_len`.
  `Els2Store` is keyed by `BlindedStorageKey` with the same insertion
  vocabulary as the other stores.
- **Opaque serving.** `server_store::encrypted_lease_set2_for_answer` and
  `database_store_for_answer` return a type-5 record **opaquely**. A
  floodfill holds no unblinded public key, so it cannot decrypt what it
  stores, and the code does not try.

What is **not** claimed, stated explicitly:

- **Nothing is advertised.** `specs/support.toml` carries
  `common.leaseset2-family` with `advertised = false` and the note "No
  floodfill serving is claimed"; the type-5 surface is `status =
  "experimental"`.
- **No live interoperability yet, but the transcript is no longer i2pr-only.** Per
  ADR 0032 and Plan 346, the ELS2 network use of type 11 is a bounded
  compatibility profile: `els2_transcript` owns it, outbound records carry the
  deployed Java/i2pd transcript, and inbound records accept both that and the
  Proposal-146 strict transcript, reporting a typed four-state result and
  failing closed on an ambiguous match. Plan 347 owns the still-unexecuted live
  evidence. See
  [`332-status.md`](../../plans/closure/i2pcontrol-proposal-170/332-status.md)
  and
  [`333-status.md`](../../plans/closure/i2pcontrol-proposal-170/333-status.md):
  both "promote **no** capability advertisement and no live
  interoperability".
- **Plan 280 stopped, Plan 281 deferred — then the provider gap was
  closed in-tree.** `plans/closure/floodfill/280-status.md` records
  `stopped-no-acceptable-maintained-i2p-red25519-provider` after
  rejecting `reddsa`, `zakura-reddsa`, crates.io search, and the Go
  provider as out of boundary. `plans/closure/floodfill/281-status.md`
  narrowed the floor to types 0/1/3/7 and deferred type 5. Plans 330 and
  331 then closed that gap with an in-repo Red25519 implementation, and
  Plans 332/333 built on it. So the Plan 281 deferral was **superseded
  for the cryptographic provider**, while its downstream consequences
  still stand: `specs/support.toml`'s `m12_type11_red25519` row still
  reads "type5-deferred; no acceptable reviewed Rust provider; plan280
  stopped", and the same file's `m12_transit_tunnels` and
  `m12_floodfill_status` rows still describe type 5 as deferred. Those
  rows are **stale projections**; the `common.leaseset2-family` surface
  entry and the Plan 330–333 closure records are the later authority.

> **Boundary-checker note (resolved by Plan 364).**
> `scripts/check-m12-floodfill-boundaries.sh` used to enforce the Plan 281
> floor with `rg 'DatabaseStoreData::EncryptedLeaseSet|ValidatedEncryptedLeaseSet|ServerEncryptedLeaseSet'
> crates/i2pr-netdb/src`. Plans 332/333 added `els2.rs` / `els2_auth.rs`
> and the type-5 server representation to this crate, so that rule went stale
> and the script **exited 1** on the repository head. It was in neither the
> `AGENTS.md` routine floor nor `.github/workflows/ci.yml`, so the failure
> was silent. **Plan 364** replaced the stale rule with 9 positive assertions
> traced to the Plans 332/333/334/346 closure records, each negative-tested;
> `--self-test` drives 11 deliberate breaks and every one is caught on its own
> gate. The script now exits 0 and runs in **both** the routine floor and
> `ci.yml`. No source in this crate was changed to make it pass — the fix was
> to the rule, not the type-5 floor it policed.

### Every `MAX_*` / bound constant

| Constant | Value | Site |
| --- | ---: | --- |
| `MAX_DECODED_LEN` (I2P Base64) | 512 | `base64.rs:31` |
| `DEFAULT_MAX_AGE` | 24 h | `router_info.rs:20` |
| `DEFAULT_MAX_FUTURE_SKEW` | 1 h | `router_info.rs:24` |
| `DEFAULT_MAX_ENCODED_LEN` | 16 KiB | `router_info.rs:30` |
| `MAX_COMPRESSED_ROUTER_INFO_BYTES` | 16 KiB | `lookup_action.rs:24` |
| `MAX_DECOMPRESSED_ROUTER_INFO_BYTES` | 32 KiB | `lookup_action.rs:28` |
| `LOOKUP_EXCLUDED_PEER_BUDGET` | 256 | `lookup_action.rs:304` |
| `MAX_WAITERS_PER_LOOKUP` | 32 | `lookup_id.rs:75` |
| `MAX_COALESCED_LOOKUPS` | 8 | `lookup_id.rs:80` |
| `MAX_SUGGESTED_HASH_LIMIT` | 256 | `lookup_policy.rs:18` |
| `DEFAULT_SUGGESTED_HASH_LIMIT` | 64 | `lookup_policy.rs:22` |
| `DEFAULT_MAX_PEERS_PER_LOOKUP` | 8 | `lookup_policy.rs:24` |
| `DEFAULT_TOTAL_DEADLINE_MS` | 5 000 | `lookup_policy.rs:26` |
| `DEFAULT_PER_ATTEMPT_DEADLINE_MS` | 1 500 | `lookup_policy.rs:28` |
| `DEFAULT_MAX_SUGGESTED_HASHES` | 128 | `lookup_policy.rs:31` |
| `DEFAULT_MAX_CANDIDATES_CONSIDERED` | 32 | `lookup_policy.rs:35` |
| `MAX_PUBLICATION_ATTEMPTS` | 32 | `publication.rs:25` |
| `MAX_SU3_BYTES` | 8 MiB | `reseed.rs:33` |
| `MAX_ARCHIVE_ENTRIES` | 4 096 | `reseed.rs:37` |
| `MAX_ARCHIVE_ROUTERINFO_BYTES` | 32 MiB | `reseed.rs:41` |
| `MAX_ENTRY_UNCOMPRESSED_BYTES` | 256 KiB | `reseed.rs:45` |
| `MAX_ARCHIVE_UNCOMPRESSED_BYTES` | 64 MiB | `reseed.rs:49` |
| `MAX_SIGNER_ID_LEN` | 256 | `reseed.rs:52` |
| `MAX_VERSION_LEN` | 16 | `reseed.rs:55` |
| `RESEED_FILE_TYPE` / `RESEED_CONTENT_TYPE` | 2 / 0 | `reseed.rs:58,61` |
| `ELS2_SALT_LENGTH` | 32 | `els2.rs:60` |
| `ELS2_LAYER_KEY_MATERIAL_LENGTH` | 44 | `els2.rs:71` |
| `ELS2_LAYER1_FLAG_PER_CLIENT` | `0x01` | `els2.rs:73` |
| `ELS2_LAYER1_SCHEME_MASK` | `0x06` | `els2.rs:75` |
| `ELS2_LAYER1_SCHEME_SHIFT` | 1 | `els2.rs:77` |
| `ELS2_LAYER1_RESERVED_MASK` | `0xf0` | `els2.rs:79` |
| `ELS2_LAYER1_SCHEME_DH` / `_PSK` | `0x00` / `0x01` | `els2.rs:81,83` |
| `MAX_ELS2_INNER_LEASE_SET_LENGTH` | 8 KiB | `els2.rs:92` |
| `MAX_ELS2_OUTER_CIPHERTEXT_LENGTH` | inner + 2·salt + 2 = 8 258 | `els2.rs:106` |
| `MAX_ELS2_RECORD_LENGTH` | outer + 128 = 8 386 | `els2.rs:109` |
| `MAX_ELS2_AUTH_CLIENTS` | 255 | `els2.rs:112` |
| `ELS2_AUTH_CLIENT_LENGTH` | 40 | `els2.rs:114` |
| `ELS2_AUTH_OKM_LENGTH` | 52 | `els2_auth.rs:54` |
| `ELS2_AUTH_KEY_LENGTH` | 32 (module-private) | `els2_auth.rs:56` |
| `ELS2_AUTH_IV_LENGTH` | 12 (module-private) | `els2_auth.rs:58` |
| `ELS2_AUTH_CLIENT_ID_LENGTH` | 8 | `els2_auth.rs:60` |
| `ELS2_AUTH_COOKIE_LENGTH` | 32 | `els2_auth.rs:62` |
| `ELS2_DH_AUTH_HKDF_INFO` | `b"ELS2_XCA"` | `els2_auth.rs:64` |
| `ELS2_PSK_AUTH_HKDF_INFO` | `b"ELS2PSKA"` | `els2_auth.rs:66` |
| `ELS2_DH_AUTH_KEY_TYPE_CODE` | 4 | `els2_auth.rs:74` |
| `MAX_ELS2_CLIENT_NAME_LENGTH` | 64 | `els2_auth.rs:902` |
| `MAX_TRACKED_SOURCES` | 1 024 (module-private) | `floodfill_service.rs:24` |
| `MAX_TRACKED_KEYS` | 2 048 (module-private) | `floodfill_service.rs:25` |
| `DAY_MS` / `RI_ROLLOVER_MS` / `LS_ROLLOVER_MS` / `NEXT_KEY_TARGETS` | 86 400 000 / 45 min / 10 min / 2 | `replication.rs:12-15` |
| `MAX_PROFILE_SCORE` / `MIN_PROFILE_SCORE` | 1 000 / 0 | `profile.rs:26,29` |
| `SCORE_BASE` | 100 | `profile.rs:36` |
| `SCORE_CREDIT_ANSWERED` / `_ANSWERED_EMPTY` / `_REFUSED` | 400 / 150 / 25 | `profile.rs:39,47,50` |
| `SCORE_PENALTY_UNANSWERED` / `_UNREACHABLE` / `_MISBEHAVING` | 50 / 75 / 300 | `profile.rs:53,56,62` |
| `MAX_CONSECUTIVE_FAILURES` / `MAX_TOTAL_FAILURES` / `MAX_ANSWERED_COUNT` | 32 / 1 000 / 1 000 | `profile.rs:65,68,71` |
| `TIER_BONUS_HIGH_CAPACITY` / `_STANDARD` / `_UNTRACKED` | 120 / 40 / 0 | `profile.rs:74,77,84` |
| `DEFAULT_MAX_PROFILES` | 4 096 | `profile_store.rs:38` |
| `DEFAULT_MAX_HIGH_CAPACITY_PROFILES` / `_STANDARD_` / `_UNTRACKED_` | 1 024 / 2 048 / 1 024 | `profile_store.rs:41,44,47` |
| `DEFAULT_MAX_PROJECTION_BYTES` | 256 KiB | `profile_store.rs:50` |
| `DEFAULT_DEMOTE_AFTER_MS` / `DEFAULT_DROP_AFTER_MS` | 15 min / 60 min | `profile_store.rs:53,56` |
| `DEFAULT_MAINTENANCE_INTERVAL_MS` | 60 s | `profile_store.rs:59` |
| `PROFILE_PROJECTION_VERSION` | 1 | `profile_store.rs:62` |
| `MAX_SELECTION_COUNT` | 64 | `selection.rs:33` |
| `MAX_PARTICIPATION_TRACKED_PEERS` | 4 096 | `selection.rs:36` |
| `DEFAULT_MAX_PARTICIPATION` | 8 | `selection.rs:39` |
| `BUCKET_COUNT` | 256 | `bucket_set.rs:56` |
| `MAX_BUCKET_SIZE` / `MAX_BUCKET_SIZE_LIMIT` | 8 / 64 | `bucket_set.rs:59,69` |
| `MIN_BUCKET_SIZE` | 1 | `bucket_set.rs:66` |
| `MAX_TABLE_SIZE` / `MAX_TABLE_SIZE_LIMIT` | 1 024 / 16 384 | `bucket_set.rs:62,72` |
| `MAX_PROJECTION_BYTES` (routing table) | 128 KiB | `bucket_set.rs:75` |
| `ROUTING_TABLE_PROJECTION_VERSION` | 1 | `bucket_set.rs:78` |
| `DEFAULT_EXPLORATION_MAX_PEERS` | 8 | `exploration.rs:27` |
| `DEFAULT_EXPLORATION_DEADLINE_MS` | 30 s | `exploration.rs:30` |
| `MAX_EXPLORATION_PEERS_LIMIT` | 64 | `exploration.rs:33` |
| `MIN_EXPLORATION_DEADLINE_MS` / `MAX_EXPLORATION_DEADLINE_MS_LIMIT` | 1 s / 1 h | `exploration.rs:39,36` |
| `MAX_EXPLORATION_SUGGESTIONS` | 64 | `exploration.rs:42` |
| `MAX_EXPLORATION_OUTSTANDING` | 16 | `exploration.rs:45` |
| `MAX_OPTIMIZED_QUERYABLE` / `_LIMIT` | 32 / 64 | `optimized_lookup.rs:27,33` |
| `MAX_OPTIMIZED_PENDING` / `_LIMIT` | 32 / 64 | `optimized_lookup.rs:30,36` |
| `MAX_PINNED_CANDIDATES` | 64 | `lookup_engine.rs:222` |

## Dependencies

`crates/i2pr-netdb/Cargo.toml`:

**Production** — `base64ct`, `flate2`, `i2pr-crypto`, `i2pr-proto`,
`i2pr-su3`, `sha2`, `thiserror`, `zip`.

| Dependency | Why |
| --- | --- |
| `i2pr-proto` | Wire codecs and `Date`/`Hash`/`RouterInfo`/`LeaseSet2`/`EncryptedLeaseSet2` structures |
| `i2pr-crypto` | Signature verification, `router_identity_hash`, Red25519, HKDF, ChaCha20 layers, `constant_time_eq`, `Zeroizing` |
| `i2pr-su3` | SU3 container framing |
| `zip` | **Makes reseed ZIP parsing possible at all.** Resigning or vendoring a ZIP reader would mean patching an external archive format; `zip` is the bounded reader the reseed pipeline uses, with entry-count, per-entry, and cumulative-byte limits enforced by this crate on top of it. |
| `flate2` | Bounded gzip **de**compression of `DatabaseStore` `RouterInfo` payloads in `lookup_action::decompress_router_info` and the `store_message` path. Decompression ceilings are enforced before allocation. |
| `sha2` | The daily routing-key derivation `SHA256(search_key || yyyyMMdd)` in `routing` |
| `base64ct` | Constant-time base64 primitives backing the strict I2P Base64 codec |
| `thiserror` | Typed error enums — no `anyhow` in this crate |

**Dev** — `serde_json`, `rand_chacha` (0.10), `rand_chacha` 0.3,
`rand_core` (0.10), `rand_core` 0.6, `sad-rsa` (with `encoding`),
`sha2`, `zip`.

Checker allowlist (`scripts/check-dependency-direction.sh:30`):

```python
"i2pr-netdb": {"i2pr-crypto", "i2pr-proto", "i2pr-su3"},
```

The allowlist covers the three `i2pr-*` path dependencies exactly; the
remaining production dependencies are third-party crates the checker
governs separately. `i2pr-netdb-persist` is the only workspace crate
that may depend on `i2pr-netdb` for persistence composition, and
`i2pr-client`, `i2pr-daemon`, and `i2pr-i2cp`-adjacent composition read
the validated surface. There is no production dependency on
`i2pr-testkit`.

**Runtime-neutrality is verified, not assumed.** Greps over
`crates/i2pr-netdb/src/` find no `tokio`, no `tokio::*`, no `std::net`,
no `TcpStream`/`UdpSocket`/`SocketAddr`, no `std::fs`, no `async fn`, no
`.await`, no `spawn`, no `JoinHandle`, no `thread::`, and no unbounded
channel type. The only `write_all` hits are `std::io::Write` on in-memory
cursors and ZIP writers. `bash scripts/check-runtime-boundaries.sh`
passes on the current head, and since **Plan 497** it carries a dedicated
`i2pr-netdb` section — so this crate's runtime neutrality is enforced by the
repository-wide guard and not only by the crate-local one. The one
interior-mutability construct is
`Arc<Mutex<FloodfillResourceSnapshot>>` in `resource.rs`, which is
synchronous, bounded, and drop-released.

## Tests

420 tests, all local, all deterministic; no root, namespaces, Java I2P,
i2pd, or Internet connection. `cargo test --locked -p i2pr-netdb
--all-targets -- --test-threads=1` passes: **302 in-crate unit tests,
118 integration tests, 0 failed, 0 ignored.**

Integration files under `crates/i2pr-netdb/tests/` (8 files, 5 616 lines):

| File | Lines | Tests | Coverage |
| --- | ---: | ---: | --- |
| `els2_foundation.rs` | 1 456 | 25 | Type-5 foundation: distinct blinded/storage keys per UTC day, day-bound expiry, opaque floodfill store-and-serve, freshness and storage-key enforcement, an **independent Python derivation** agreeing on credentials and layer ciphertexts, counter-1 stream start, lookup-secret bound, non-Red25519 blinded sigtype rejection, offline key-block parsing and delegation verification, owner-schedule self-consistency, per-client layer-1 flags refused by the no-auth floor, bounded precomputation, reserved layer-1 flag rejection, atomic counted restart-safe rollover, size ceilings on both layers, store capacity without mutating existing state, newer-replaces / stale-rejects semantics, tampered ciphertext rejected by the record signature, tampered signature and header fields rejected, type-7 owner blinding, unsupported unblinded sigtype rejected before derivation, wrong published timestamp and wrong secret yielding no decryption |
| `els2_client_authorization.rs` | 1 147 | 31 | PSK and DH client authorization: both HKDF paths, bounded `AuthBlock` codec round-trips, client-count ceilings, wrong-role secret refusal, `AuthBlock` flag validation, `AuthClientMaterial` recovery, and the negative rows a tampered cookie yielding a *different* cookie rather than an error and a wrong PSK refused with the **same** error as an absent one (no oracle) |
| `els2_auth_emissary_differential.rs` | 384 | 9 | Differential against a pinned reference transcript; fixtures `tests/data/els2-auth-emissary-differential.json` and `tests/data/els2-independent-derivation.json` |
| `lease_set2_integration.rs` | 201 | 8 | `DestinationHash` indexing, the Plan 119 signature path, typed rejection of an invalid signature, a wrong expected key, and an expired LS2, deterministic replacement idempotency, swap on different bytes, capacity isolation from `RouterInfoStore`, `LeaseSet2StoreStats` contract |
| `els2_type11_profile.rs` | 769 | 18 | Plan 346 ELS2 type-11 deployed signature-profile classification and verification |
| `floodfill_type5_serve.rs` | 834 | 13 | Plan 332/346 floodfill store-and-serve of encrypted LeaseSet2 records |
| `profile_boundary.rs` | 365 | 6 | Plan 488 static boundary guard for the crate: the production sources carry no `tokio::*`, no `std::net`, no `std::fs`, no `async fn`, no task ownership and no unchecked-insertion path. The guard carries its own inverted probe — a synthetic violating source must be reported, and a source that only *mentions* a forbidden construct in a comment or inside a `#[cfg(test)]` block must not be. |
| `lookup_peer_budget.rs` | 460 | 7 | Plan 500 the per-lookup peer budget: a candidate set larger than the budget stops at the budget with `PeerBudgetExhausted`; a set at or below the budget still reports the candidate exhaustion; a successful lookup is unaffected; the policy still refuses a zero budget and a budget above the candidate ceiling; the budget binds on **every** entry point, not just one; the pinned candidate list is unchanged under the budget; and the preferred path still reaches a peer ingested mid-lookup under the budget |

In-crate `#[cfg(test)]` modules (302 tests) are distributed as:
`profile_store` 27, `bucket_set` 25, `local` 19, `lookup_engine` 18,
`profile` 18, `selection` 17, `floodfill_service` 16, `lease_set2` 14,
`lookup_policy` 14, `routing` 13, `exploration` 13, `store` 12,
`publication` 12, `router_info` 11, `reseed` 9, `lookup_action` 9,
`base64` 9, `version` 8, `lookup_id` 8, `optimized_lookup` 6,
`store_message` 5, `databaselookup` 4, `replication` 3, `provenance` 3,
`lease_set` 3, `els2` 3, and 1 each in `server_store`, `resource`, and
`floodfill_role`. `els2_auth.rs` has no in-crate test module; its coverage
is entirely in `tests/els2_client_authorization.rs` and
`tests/els2_auth_emissary_differential.rs`.

**Malformed / negative corpus coverage.** Every bounded surface has a
negative row rather than a happy-path-only row: RouterInfo rejects
expected-key mismatch *before* signature work, mutated signature bytes,
mutated signed bytes, stale and future-skewed publication; I2P Base64
rejects `+`, `/`, `?`, unknown bytes, wrong length, and over-padding, and
pins that `~` is value 63 rather than padding; the decompressor is tested
at, below, and above both ceilings; stores cover capacity, exact load,
over-capacity, idempotent, conflict, and stale paths; the SU3 suite
drives the full header + signature + ZIP + RouterInfo path with a
deterministic RSA test signer; `els2_foundation.rs` covers tampered
ciphertext, tampered signature, tampered header fields, and both
wrong-secret and wrong-timestamp decryption failures.

**Determinism.** All identities, RSA keys, and blindings are derived
from fixed seeds (`rand_chacha` `seed_from_u64`) or supplied `Date`
values; no test reads a wall clock or sleeps. Time is always injected
through `ValidationContext` / `*ValidationContext` / `FloodfillTime` /
`now_seconds`, which is why the crate needs `start_paused`-style
control to be exercised by its callers rather than internally.

## Distinctive design choices

1. **Validation is a type boundary, not a function result.** Every
   validated record (`ValidatedRouterInfo`, `ValidatedLeaseSet`,
   `ValidatedLeaseSet2`, `ValidatedMetaLeaseSet`,
   `ValidatedEncryptedLeaseSet2`) has private fields and exactly one
   constructor, so an unchecked record cannot enter a store.
2. **Every store fails closed and never evicts.** Capacity exceeded is a
   typed rejection with no state mutation; reclamation is an explicit
   caller `remove` / `prune`.
3. **Determinism is engineered, not hoped for.** XOR-distance selection
   breaks ties on `RouterHash`, daily routing keys are caller-`Date`-driven
   with no clock read, and all hashing is SHA-256 over canonical bytes.
4. **A valid signature is not a trust decision.** RouterInfo, LeaseSet2,
   and type-5 records are verified against key material the record itself
   carries; that proves internal consistency, and trust comes from
   `reseed` (signer certificates) or from transport plus provenance.
5. **Provenance is orthogonal to validation.** A validated record is not
   automatically answerable, replicable, or persistable; zero-token flood
   replicas are stored but never re-flooded.
6. **No-auth is the default, authorization is an explicit layer.** The
   ELS2 cookie gates **layer 2 only**, so a passive observer still sees
   the client-count in layer-1 plaintext — the privacy property the
   specification asks for, and the reason the PSK and DH paths share one
   code path.
7. **Authorization failure is uniform.** A wrong secret and an absent
   secret return the same typed error, and client identifiers are matched
   in constant time, so the control surface is not an oracle.
8. **Secrets are `Zeroizing` and role-typed.** PSK, cookie, and X25519
   private material have no `Debug`/`Display`/serde, and
   `Els2ClientAuthSecret` refuses to reinterpret a secret across
   `Els2AuthSecretRole`s.
9. **Time is always injected.** The crate never calls
   `SystemTime::now()`; every freshness decision takes a caller-supplied
   `Date` or `now_seconds`.
10. **Redaction is structural.** `RouterHash` and `DestinationHash`
    render as `X(..)` in `Debug`, and `RecordId`'s key renders as
    `"[redacted]"`, so a log line cannot leak identity.
11. **A cache may reorder, never narrow.** Plan 497's `start_with_preferred`
    computes the flat store's own selection and only permutes it. The
    preferred peers are a **priority prefix**, so a peer ingested while the
    lookup runs is still queried — the cache's opinion expires with each
    advance instead of freezing the candidate set for the lookup's lifetime.

## LeaseSet2-kind lookups against a non-destination key (Plan 351, ADR 0033)

`LookupKind::LeaseSet2` codes to `1`, and that is also what a reference client issues when
resolving an encrypted service — the record is filed under its **blinded storage key** rather than
a destination hash. Plan 351 relies on that being correct rather than inventing a lookup type: no
new wire type is introduced, so nothing a peer can observe changes.

The consequence inside this crate is that a `LeaseSet2`-kind lookup's `RouterHash` is no longer
always derivable from a `DestinationHash`. `handle_database_store` gained one arm:

- the key match at the top of the function is unchanged and is the only check that applies;
- a `DatabaseStoreData::EncryptedLeaseSet` record then produces
  `LookupResult::EncryptedLeaseSet2Success { lookup_id, message }` carrying the **raw** message.

That arm deliberately does **not** validate, decrypt, or install:

- the closed type-11 signature profile is ADR 0032's policy and stays with the ELS2 owner;
- unwrapping needs the daily blinding material and, for an authorized service, per-client key
  material that this crate has no business holding;
- the identity binding — that the unwrapped record signs with the unblinded public key the `.b33`
  names — cannot be checked here at all, because this crate never sees the address.

A caller that matches only `LeaseSet2Success` therefore treats a type-5 reply as a non-match and
keeps waiting, which is the correct fail-closed outcome for an ordinary consumer. No
`store.insert` happens on the encrypted arm: the `LeaseSet2Store` is keyed by destination hash and a
blinded storage key is not one. The unwrapped record is installed by the owner under the
unblinded destination hash the record itself carries.

`scripts/check-encrypted-service-consumer-caller.sh` fails if this arm ever starts validating,
unwrapping, or inserting.

## The address qualification rules (Plans 526 and 614)

The netdb owns the rules that say what the router's own published address may
look like. It owns **three** of them, and they are **three rules**, not one
rule with three shapes.

| Rule | Form | Capability string |
|---|---|---|
| `is_qualified_ssu2_address` | the direct form — host and port | absent, or unique stock `4`/`6`/`B` in any order (`4`, `6`, `B`, `4B`, `B4`, `46`, ...), no `C`, family digits covering the host when present |
| `is_qualified_ssu2_introducer_address` | the introducer-only form — no host, no port | at least one family digit and optional `B` in any order, never `C` (`4`, `6`, `46`, `B4`, `B6`, ...) |
| `is_qualified_ssu2_relay_role_address` | the **role-bearing** direct form — host and port | `C` with optional `B` and optional family digits in any order (`C`, `BC`, `4C`, `6C`, `4BC`, `6BC`, `4CB`, `46C`, ...), family digits covering the host when present |

Plan 526 added the third rule because the specification's Relay capability is
advertised with a `"C"` in the address's `caps` option. Plan 614 made the
three local rules stock-aware without collapsing their exclusivity: the stock
alphabet is `[4, 6, B, C]` in any unique order (Java 2.13.0
`UDPAddress.java:41-43`, i2pd 2.61.0 `RouterInfo.cpp:561-584`), the host's IP
family is authoritative, and a family digit is optional when the host defines
the family. The direct rule accepts absent `caps` and stock family-optional
`B` but refuses any `C`; the introducer rule requires a family digit and
optional `B` and refuses `C`; the role-bearing rule requires `C` and accepts
optional `B` and family digits. Family digits, when present, must cover the
host family (`6C` is refused on an IPv4 host), and an introducer-only address
keeps its endpoint-less shape. There is no family-first canonical order.

**Local strictness versus remote tolerance.** Remote parsing stays
stock-permissive in `Ssu2Capabilities::parse`: known `4`/`6`/`B`/`C` in any
unique order, unknown bytes ignored, duplicate known letters refused, and an
absent option treated as empty. Local qualification refuses duplicate known
letters, an explicit empty `caps`, unknown letters (as local strictness only,
including `f`, `R` and class letters) and a family/host mismatch. `R` remains
the classed-record reachability letter under ADR 0050 and never enters SSU2
address caps.

**Each rule has its own builder**, and each builder carries **no** floodfill
permit: `build_with_ssu2_address`, `build_with_ssu2_introducer_address` and
`build_with_ssu2_relay_role_address`. A reader can therefore tell which rule
admitted an address, and the daemon's refusal reason names the rule. The
published dual-transport builders accept an SSU2 address qualified by the
direct **or** role-bearing rule and keep the NTCP2 structural rule, so a
truthful `4B`/`4C`/`4BC` record can travel.

The floodfill builders are unchanged and qualify with the **direct** rule, so
a floodfill router's address can never carry the role letter. That matches the
reference, which clears the introducer role for a floodfill router
(`libi2pd/RouterContext.cpp:655`).

The runtime composes truthful capability letters only from its live seam
(`docs/architecture/i2pr-runtime.md`), and the install gate refuses a stale
`B` or `C` rather than trusting the record text.

## The floodfill advertiser count is accounted (Plan 538)

The store already maintained its **encoded byte total** incrementally, on
exactly the paths that insert and remove a record. The floodfill advertiser
count — the second number the same struct reports about the same set — was
**derived**: `stats()` walked every record on every call, so the method was
O(the population) where it is now O(1).

**The store now accounts the count.** `RouterInfoStore` carries a
`floodfill_advertiser_count` field alongside `total_encoded_bytes`, and the
same discipline applies to both:

- `insert` accounts the incoming advertiser on the **new-key** path;
- `insert` accounts the **capability delta** on the **replacement** path,
  because a replacement of the same identity may publish a different
  capability set;
- `remove` releases the advertiser it removed;
- the store's own `prune` goes through `remove`, so it accounts as it removes.

The adjustment is **checked** in both directions and refuses an impossible
adjustment rather than wrapping it — the same rule the byte total already
follows.

**`stats()` reads the counter.** The record map's *length* is O(1) and is not
a walk; a walk is a scan of the records themselves, so `stats()` no longer
touches one.

**The count is exact.** It is not a sample, not a cap and not an estimate. A
consumer that compares it against a floor — the daemon's bootstrap compares it
against `min_floodfill_advertisers` — needs the true number, because an
inexact count would change when the router believes it is ready.

**The selection paths are untouched.** `floodfill_advertisers()` still yields
exactly the advertisers and `iter()` still yields every record: a selection
over the floodfill advertisers is a walk by its nature, and this plan changes
what the store **reports**, not how it **selects**.

**The prune is untouched by this plan.** Plan 538 did not change it, and
Plan 540 does: the prune walks a maintained age index, not the records.

## The routing table's population holds no NetDB lock (Plan 539)

The netdb crate's own surfaces are **unchanged** by Plan 539. The store's
**selection** path, `floodfill_advertisers()`, still yields exactly the
advertisers — the records whose own signed `RouterInfo` advertises the `f`
capability — and it still filters on that capability. A selection over the
floodfill advertisers is a walk by its nature, and this plan does not move it.

The bucket set's **signed-evidence rule** is also unchanged: `insert_signed`
still refuses a peer whose own record does not advertise `f`, and still
counts that refusal. The plan's source yields the **records** — never a
peer's word about another peer — so the rule stays the **table's** rule and
does not move into the reader.

What the plan changes is on the daemon's side of the seam, and it is
described in `docs/architecture/i2pr-daemon.md`. The netdb crate's public
surface is exactly what the tree already had.

## The NetDB's prune walks an age index (Plan 540)

The store now **maintains** an **age index**: an ordered set of the retained
records' publication times, keyed by the record's hash. The index is maintained
on exactly the paths that maintain the record map —

- the **new-key** path gains the record's publication time;
- the **replacement** path swaps the old entry for the new one, because a
  replacement may carry a different publication time;
- the **removal** path releases the entry with the record.

The index is **never rebuilt by a scan**: no path that maintains it walks the
record map.

**The prune walks only the stale records.** The index is ordered by
publication time first, so the stale records are a **contiguous prefix** of it,
and the prune's cost is proportional to what it removes rather than to the
population it does not remove.

**The index is exact.** A stale record the index missed would never be
removed — a silent retention failure — so every retained record has exactly
one entry and every entry names a retained record. The index is bounded by the
record ceiling.

**The prune's semantics are unchanged.** It still removes every record past
the window, in one call. The index changes how the stale records are *found*,
never *which* records are removed, and the prune's **signature** is unchanged,
so Plan 507's pinned call site and signature stay exactly as they are and no
predecessor's guard is extended.

**The prune does not change the selection's semantics.** `floodfill_advertisers()`
still yields exactly the advertisers and `iter()` still yields every record, and
Plan 541 changes only how the selection *finds* the advertisers.

## The store's selection walks an advertiser index (Plan 541)

The store now **maintains** an **advertiser index**: an ordered set of the
retained floodfill advertisers' hashes. The index is maintained on exactly the
paths that maintain the record map and Plan 538's floodfill advertiser count —

- the **new-key** path notes the incoming record's capability;
- the **replacement** path notes it again, because a replacement may carry a
  different capability set;
- the **removal** path releases the entry with the record.

The note is **idempotent**, so the count and the set can never disagree about
which records are advertisers. The index is **never rebuilt by a scan**.

**The selection walks the index.** `floodfill_advertisers()` walks the
maintained index instead of the record map, so the walk is proportional to the
number of advertisers rather than to the population.

**The selection still filters.** The index's word never replaces the record's
own evidence: a peer whose own record does not advertise `f` is never
yielded, whatever the index says. The filter is what makes the selection
**exact**, and it is the defence in depth for the index's exactness.

**The advertiser snapshot is the selection's copy.**
`floodfill_advertiser_snapshot()` publishes the advertisers' records, and the
copy is bounded by the store's own record ceiling.


## The peer selection shares the floodfill gate (Plan 545)

`nearest_peer_candidates` is the whole store's nearest set for a routing key —
the same ordering, exclusion and truncation as
[`nearest_floodfill_candidates`](#the-shared-version-gated-floodfill-selection-plan-503-lookup_policyrs),
drawn from `store.iter()` instead of the advertiser index. `select_version_gated_peers`
applies the **same** `gate_candidates` with the **same**
`dsm_target_eligibility(published_version_of(record))` rule and the **same**
refusal counting.

**One gate, two populations.** The gate is not duplicated, so the two selectors
cannot come to disagree about a peer: a peer the floodfill selection refuses for
a below-floor version is refused by the peer selection for the same reason, and
`examined == accepted + refused` holds on both.

**The population is the difference, not the eligibility.** The floodfill
selector reads the advertiser index because a lookup must ask a floodfill; a
**dial** does not, because any version-eligible peer can carry a session. The
daemon's outbound pool prefers the floodfill selection and falls back to this one
when that selection is empty — which on a private LAN it always is, since
floodfill eligibility requires a publicly routable address.

Both builders order nearest-first by XOR distance and both apply
`policy.max_candidates_considered()`. The crate stays runtime-neutral: no Tokio,
no async function, no socket, no filesystem, no clock, no task.
## Cross-references

**ADRs**

- [ADR 0002 — Tokio runtime boundary](../../docs/adr/0002-tokio-runtime-boundary.md)
  — why this crate has no Tokio.
- [ADR 0003 — Bounded supervised services](../../docs/adr/0003-bounded-supervised-services.md)
  — the bound-everything posture.
- [ADR 0004 — Router identity algorithms](../../docs/adr/0004-router-identity-algorithms.md).
- [ADR 0005 — Crypto dependency selection](../../docs/adr/0005-crypto-dependency-selection.md)
  — external crypto only; amended by ADR 0032 for the ELS2 use of type 11.
- [ADR 0032 — The encrypted LeaseSet2 type-11 signature-profile
  boundary](../../docs/adr/0032-els2-type11-signature-profile-boundary.md) —
  the strict primitive stays byte-exact; the deployed Java/i2pd transcript is a
  separate, bounded, ELS2-owned profile with no generic dual-transcript verifier.
- [ADR 0010 — Transport contracts and crate boundaries](../../docs/adr/0010-transport-contracts-and-crate-boundaries.md).
- [ADR 0027 — Floodfill role, provenance, and advertisement](../../docs/adr/0027-floodfill-role-provenance-and-advertisement.md)
  — the type-5 deferral floor as originally written (later superseded
  for the provider; see above).
- [ADR 0028 — I2PControl Proposal 170 control plane](../../docs/adr/0028-i2pcontrol-proposal-170-control-plane.md)
  — the control surface that maps onto `Els2AuthorizationServerConfig`.

**NetDB subsystem closure records (Plans 102–106)**

- [`plans/closure/netdb/103-status.md`](../../plans/closure/netdb/103-status.md) —
  the validation floor and store semantics.
- [`plans/closure/netdb/104-status.md`](../../plans/closure/netdb/104-status.md) —
  SU3/reseed.
- [`plans/closure/netdb/105-status.md`](../../plans/closure/netdb/105-status.md) —
  routing keys, lookup identity, action vocabulary, decompressor bounds.
- [`plans/closure/netdb/106-status.md`](../../plans/closure/netdb/106-status.md) —
  the bootstrap handoff.

**M12 floodfill closure records**

- [270](../../plans/closure/floodfill/270-status.md) — architecture authority.
- [271](../../plans/closure/floodfill/271-status.md) — provenance segmentation.
- [272](../../plans/closure/floodfill/272-status.md) — record validation and storage (types 1/3/7).
- [273](../../plans/closure/floodfill/273-status.md) — DatabaseStore service.
- [274](../../plans/closure/floodfill/274-status.md) — DatabaseLookup service and reply protection.
- [275](../../plans/closure/floodfill/275-status.md) — direct replication and routing-key rollover.
- [276](../../plans/closure/floodfill/276-status.md) — persistence, maintenance, and resource governance.
- [277](../../plans/closure/floodfill/277-status.md) — daemon role lifecycle; **stopped with retained work**.
- [280](../../plans/closure/floodfill/280-status.md) — Red25519 provider qualification; **stopped, no acceptable provider**.
- [281](../../plans/closure/floodfill/281-status.md) — passed; deferred type 5 (provider gap later closed in-tree by Plans 330/331).
- [282](../../plans/closure/floodfill/282-status.md) — **stopped with retained work**; Store ack body-id and `DatabaseLookup.from` corrections.
- [283](../../plans/closure/floodfill/283-status.md) — passed; controlled activation and withdrawal composition.
- [332](../../plans/closure/i2pcontrol-proposal-170/332-status.md) and
  [333](../../plans/closure/i2pcontrol-proposal-170/333-status.md) —
  passed; type-5 foundation and per-client authorization, no advertisement
  and no interoperability.

**Network-participation closure records and plan of record**

- [`488-status.md`](../../plans/closure/network-participation/488-status.md) — the
  peer-profile store, the selection policy, and the bounded projection.
- [`489-status.md`](../../plans/closure/network-participation/489-status.md) — the
  floodfill-indexed routing table, the exploration job, and the optimized plan.
- [`497-netdb-participation-consumer-phase.md`](../../plans/implementation/network-participation/497-netdb-participation-consumer-phase.md)
  — the consumer phase: the routing-table consumer seam, the daemon's
  `netdb-participation` service, and `start_with_preferred`.

**Other closure records cited for specific contracts**

- [`119-status.md`](../../plans/closure/destination-streaming/119-status.md) —
  the Standard LeaseSet2 carrier.
- [`117-status.md`](../../plans/closure/exploratory-tunnels/117-status.md) —
  the `PublicationAttemptRecord` and lookup-reply-path handoff.
- [`142-status.md`](../../plans/closure/sam/142-status.md) — the frozen I2P
  Base64 alphabet.

**Specs**

- [`specs/support.toml`](../../specs/support.toml) — machine-readable
  support inventory; `common.leaseset2-family` is `advertised = false`.
- [`specs/CONFORMANCE.md`](../../specs/CONFORMANCE.md) — what counts as
  evidence.

**Related deep dives**

- [i2pr-proto.md](i2pr-proto.md) — the wire codecs and structures this
  crate validates.
- [i2pr-crypto.md](i2pr-crypto.md) — signature verification, Red25519,
  HKDF, ChaCha20.
- [i2pr-su3.md](i2pr-su3.md) — SU3 framing and `sad-rsa`.
- [i2pr-netdb-persist.md](i2pr-netdb-persist.md) — the filesystem layer
  that composes this crate.
- [i2pr-tunnel.md](i2pr-tunnel.md) — the Plan 107
  `ExploratoryPoolReplyPathProvider` that feeds `ReplyPath`.
- [i2pr-client.md](i2pr-client.md) — destination lifecycle and ECIES
  routing.
- [i2pr-daemon.md](i2pr-daemon.md) — the composition root and the
  floodfill role owner.
- [i2pr-runtime.md](i2pr-runtime.md) — the sole owner of Tokio, sockets,
  and timers.
- [i2pr-storage.md](i2pr-storage.md) — identity and the raw-byte cache seam.
- [dependency-graph.md](dependency-graph.md) and
  [overview.md](overview.md) — crate index and allowlist.

## The publishable dual-transport builder (Plan 558)

`build_with_published_dual_transport_addresses` is the fourth builder and the
only one whose contract says the record may travel. Its two addresses are
qualified by two rules: the SSU2 address by `is_qualified_ssu2_address` or
the role-bearing `is_qualified_ssu2_relay_role_address`, as before, and the
NTCP2 address by `is_published_ntcp2_address`, which is
**structural only** — style, `v == 2`, exactly the five options `host`, `port`,
`v`, `s`, `i`, a host literal with no scheme, path, port or whitespace, a
non-zero port and non-empty keys. It refuses a refusal reason of its own
(`InvalidPublishedTransportAddresses`) rather than reusing the controlled form's,
because the controlled form's addresses are fixed loopback endpoints that must
never travel and this form's are published.

Address **scope** is not this crate's question: it is runtime-neutral and keeps no
`std::net` dependency, so it asks the structural question and leaves "is this the
endpoint the socket actually bound, inside the authorized scope?" to
`Ssu2RuntimeService::install_scoped_dual_router_info`, which can answer it.

## Direct exploratory DatabaseLookup (Plan 615)

ADR 0052 reconciles the forward policy without rewriting Plan 102's closed
amendment or Plan 513's closure: whenever an inbound exploratory reply path
exists from the caller or the existing provider, the lookup keeps the existing
outbound exploratory tunnel and reply tunnel. Direct mode is a fallback only
when no reply path exists, and that no-reply-path trigger is i2pr's stricter
local policy — stock Java also permits direct `RouterInfo` on an established
session that has a reply path.

- **Exact stock direct shape.** `build_databaselookup_direct` emits
  `from = self`, `delivery_flag = false`, `reply_tunnel_id = None` and
  `ReplyEncryption::None` for `RouterInfo` (wire type 2) and
  `Exploratory` (wire type 3) only. `validate_direct_databaselookup`
  refuses a missing or non-self `from`, a true delivery flag, a reply
  tunnel id, non-`None` reply encryption, an unsupported kind, and a
  malformed, oversized or duplicate excluded list with typed errors.
- **Narrow eligibility.** `LookupKind::supports_direct_lookup` is true only
  for `RouterInfo` and `Exploratory`. `DirectLookupMode::new(self_hash,
  live_sessions)` refuses an all-zero self hash, collapses duplicate peers
  and bounds the eligible live-session snapshot at
  `MAX_DIRECT_ELIGIBLE_PEERS = 256`. `accept_direct_lookup` sets the mode
  only for the active lookup id, a supported kind and a lookup with no
  stored reply path; `is_direct_lookup` reports the active direct mode.
  `LeaseSet2`, `EncryptedLeaseSet2` and client lookups stay
  reply-tunnel-only with no direct fallback, and no new dial, socket or
  transport task is opened.
- **Bounded rotation through the existing engine.** One active lookup and the
  existing total deadline govern rotation. A candidate without a live
  established session in the snapshot is skipped, and failed, unanswered,
  timed-out, cancelled or no-session direct attempts release the active
  entry and may rotate only to another eligible candidate. Already-tried
  peers are deduplicated in `excluded_peers` and bounded by
  `LOOKUP_EXCLUDED_PEER_BUDGET = 256`: exactly `256` is accepted and
  `257` is a typed refusal. Plan 514's closest-floodfill selection and
  Plan 509's version gate are unchanged.
- **Correlation and validation.** A direct reply is accepted only when it
  matches the active direct lookup's kind and target and passes the existing
  engine's validation before any store or reachability change. Stale,
  unsolicited, wrong-target, wrong-kind, malformed, post-cancel and
  post-shutdown replies are counted or ignored and never mutate state; a
  direct reply grants no reachability and no peer-test result.

The deterministic and loopback tests are the plan evidence; Plan 615 claims
no public live gate or stock-peer interoperability. The no-reply-path
trigger is not a claim about stock Java's broader behavior.

