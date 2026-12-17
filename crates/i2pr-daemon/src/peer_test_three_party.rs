//! The SSU2 three-party peer test, driven in production.
//!
//! Reachability corroboration class 1 (AuthenticatedPeerObservedExternalAddress)
//! refreshes today only when a peer sends an SSU2 Address block, and in ordinary
//! operation that happens only inside a handshake. A stable session therefore
//! sits at exactly three supporting classes, the publication gate samples
//! "three or more, now", and the floodfill role withdraws at every class
//! boundary (measured).
//!
//! The reference supplies the missing class with the **in-band three-party peer
//! test**, whose messages carry the endpoint the helper observes. The transport
//! (i2pr-transport-ssu2::peer_test) and the runtime
//! (i2pr-runtime::Ssu2PeerRelayService) already implement it end to end. This
//! module is the missing **driver**: it decides the role, builds and signs the
//! messages, and hands every authenticated block to the runtime, which owns the
//! table and records the two facts one completed exchange produces.
//!
//! Three rules shape the module:
//!
//! - **The daemon writes no reachability.** It hands the runtime a typed
//!   outcome and the endpoint the exchange produced; the runtime's own
//!   recorder decides what that means. There is no second owner.
//! - **Only this router's own signature is produced here.** Signing key
//!   material never leaves RouterIdentityBundle; the bundle is borrowed for the
//!   duration of one call and never stored, and this type has no Debug of its
//!   own for the same reason the bundle has none.
//! - **Every helper is chosen from validated records.** Charlie's endpoint,
//!   intro key and signing key come from a ValidatedRouterInfo; a peer with no
//!   validated record is a legitimate Inconclusive, never a guess.
//!
//! The roles follow the specification's seven messages, and the signature
//! preimage excludes the message number (peer_test_preimage), so:
//!
//!   Alice   -> Bob      Msg 1        in-session      Alice-signed
//!   Bob     -> Charlie  Msg 2        in-session      Alice's signature forwarded
//!   Charlie -> Bob      Msg 3        in-session      Charlie-signed
//!   Bob     -> Alice    Msg 4        in-session      Charlie's signature forwarded
//!   Alice   -> Charlie  Msg 6        out-of-session  Alice-signed
//!   Charlie -> Alice    Msgs 5/7     out-of-session  Charlie-signed, observed endpoint
//!
//! Bob holds no key: he relays the two signatures he received. That is why the
//! router can help a test it cannot itself attest.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use i2pr_crypto::RouterIdentityBundle;
use i2pr_netdb::RouterHash;
use i2pr_proto::SigningPublicKey;
use i2pr_runtime::{
    CancellationToken, IntroKey, MAX_PEER_TESTS_GLOBAL, PeerTestBlock, PeerTestOutcome,
    PeerTestRole, PeerTestState, Ssu2Endpoint, Ssu2RouterAddress, Ssu2RuntimeService,
    constants as ssu2_constants, peer_test_preimage,
};
use i2pr_transport::PeerId;

use crate::bootstrap::Bootstrap;

/// How often this router starts a three-party test.
///
/// The observation TTL is thirty minutes, so one exchange every ten minutes
/// keeps class 1 refreshed across the whole window with two failures of margin.
/// The cadence is a **driver** constant: the transport's table lifetime (10 s)
/// is what bounds one exchange, and nothing here extends it.
pub const THREE_PARTY_INTERVAL_MS: u64 = 600_000;

/// The delay before a refused or inconclusive attempt is retried.
///
/// A network without a third peer is a legitimate state, not a fault: the
/// retry waits, and the router generates no test traffic in between.
pub const THREE_PARTY_RETRY_MS: u64 = 60_000;

/// The maximum live tests this driver tracks, matching the transport's own
/// global ceiling. The driver keeps one exchange in flight; the bound exists so
/// a future change cannot grow the map without a decision.
pub const THREE_PARTY_MAX_LIVE: usize = MAX_PEER_TESTS_GLOBAL;

/// The maximum peer signer keys this driver caches, matching the runtime's own
/// signer registry bound.
pub const THREE_PARTY_MAX_SIGNERS: usize = 128;

/// Privacy-safe counters (counts only: no peer, hash, nonce, endpoint or key).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ThreePartyCounters {
    /// Tests this router started as Alice.
    pub started_as_alice: u64,
    /// Messages relayed as Bob.
    pub relays: u64,
    /// Messages answered as Charlie.
    pub answers: u64,
    /// Outcomes that confirmed direct reachability.
    pub confirmed: u64,
    /// Outcomes that contradicted the address.
    pub contradicted: u64,
    /// Outcomes that decided nothing.
    pub inconclusive: u64,
    /// Attempts refused because no third peer was available.
    pub refused_no_third_peer: u64,
    /// Attempts refused because this router had no bound endpoint.
    pub refused_no_bound_endpoint: u64,
    /// Blocks refused because the sender, role or state did not match.
    pub refused_role: u64,
    /// Blocks refused because no validated signer key was known.
    pub refused_signer: u64,
    /// Requests refused because the carried signature did not verify.
    pub refused_signature: u64,
    /// Inbound blocks that correlated with no live test of this driver.
    pub unknown_blocks: u64,
    /// Alice starts refused because the operator disabled `ssu2.peer_test`.
    pub refused_not_permitted: u64,
    /// Alice starts refused because the service was shutting down.
    pub refused_unavailable: u64,
    /// Alice starts refused because the role, hash or endpoint did not bind.
    pub refused_binding_mismatch: u64,
    /// Alice starts refused by a table, quota or staging bound.
    pub refused_resource_denied: u64,
    /// Alice starts refused for any other typed reason.
    pub refused_start_refused: u64,
    /// Msg 5/7 received before the signed Msg 4 bound a Charlie.
    pub refused_charlie_unbound: u64,
    /// Msg 4 named a Charlie with no validated record.
    pub refused_charlie_record: u64,
    /// Msg 4's carried signature did not verify under Charlie's key.
    pub refused_charlie_signature: u64,
}

/// One exchange this driver is tracking.
///
/// No `Debug`: this names three peers, a nonce and an endpoint, and a derived
/// `Debug` is one stray `{:?}` away from putting all of that in a log. The
/// driver's own `Debug` reports the length instead.
#[derive(Clone, Copy)]
struct LiveTest {
    role: PeerTestRole,
    nonce: u32,
    alice_hash: [u8; 32],
    bob_hash: [u8; 32],
    /// The Charlie bound by the signed Msg 4 (Alice), or the selected
    /// helper at start (Bob, Charlie). `None` for Alice until Msg 4.
    charlie_hash: Option<[u8; 32]>,
    /// The endpoint under test. The address Alice submitted in the Alice
    /// role; the endpoint Alice advertised, otherwise.
    alice_endpoint: Ssu2Endpoint,
    timestamp: u32,
}

/// The production three-party peer-test driver.
///
/// It holds no task, no timer and no listener: the daemon's existing tick calls
/// drive and the daemon's existing inbound path calls the two on_bl_ methods.
/// Shutdown is observed through the caller's cancellation.
pub struct ThreePartyPeerTest {
    enabled: bool,
    next_at_ms: u64,
    live: BTreeMap<u32, LiveTest>,
    signers: BTreeMap<[u8; 32], SigningPublicKey>,
    counters: ThreePartyCounters,
    /// The live counters cell, published through the inspection seam.
    counters_cell: std::sync::Arc<crate::i2pcontrol_inspection::ThreePartyPeerTestCounterCell>,
}

impl std::fmt::Debug for ThreePartyPeerTest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Counts only: a live test names peers, endpoints and a nonce.
        formatter
            .debug_struct("ThreePartyPeerTest")
            .field("enabled", &self.enabled)
            .field("live", &self.live.len())
            .field("signers", &self.signers.len())
            .field("counters", &self.counters)
            .finish()
    }
}

impl ThreePartyPeerTest {
    /// Builds the driver from the operator's existing ssu2.peer_test opt-in.
    ///
    /// The opt-in is off by default, so a default router owns no driver state
    /// and sends nothing. This adds no second key: a separate switch would
    /// let an operator enable half a protocol.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            next_at_ms: 0,
            live: BTreeMap::new(),
            signers: BTreeMap::new(),
            counters: ThreePartyCounters::default(),
            counters_cell: std::sync::Arc::new(
                std::sync::Mutex::new(ThreePartyCounters::default()),
            ),
        }
    }

    /// Whether the operator enabled the test.
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// A privacy-safe snapshot of the counters.
    pub const fn counters(&self) -> ThreePartyCounters {
        self.counters
    }

    /// The live counters cell.
    ///
    /// The cell carries counts and stable reason labels only: no peer, no
    /// hash, no nonce, no address and no key.
    pub fn counters_cell(
        &self,
    ) -> std::sync::Arc<crate::i2pcontrol_inspection::ThreePartyPeerTestCounterCell> {
        std::sync::Arc::clone(&self.counters_cell)
    }

    /// Records one typed Alice start refusal and returns its stable reason.
    fn record_start_refusal(
        &mut self,
        error: i2pr_runtime::ProductionPeerTestError,
    ) -> &'static str {
        match error {
            i2pr_runtime::ProductionPeerTestError::NotPermitted => {
                self.counters.refused_not_permitted =
                    self.counters.refused_not_permitted.saturating_add(1);
                "not_permitted"
            }
            i2pr_runtime::ProductionPeerTestError::Unavailable => {
                self.counters.refused_unavailable =
                    self.counters.refused_unavailable.saturating_add(1);
                "unavailable"
            }
            i2pr_runtime::ProductionPeerTestError::BindingMismatch => {
                self.counters.refused_binding_mismatch =
                    self.counters.refused_binding_mismatch.saturating_add(1);
                "binding_mismatch"
            }
            i2pr_runtime::ProductionPeerTestError::ResourceDenied => {
                self.counters.refused_resource_denied =
                    self.counters.refused_resource_denied.saturating_add(1);
                "resource_denied"
            }
            _ => {
                self.counters.refused_start_refused =
                    self.counters.refused_start_refused.saturating_add(1);
                "start_refused"
            }
        }
    }

    /// Publishes the authoring counters into the live cell.
    ///
    /// A poisoned lock is a gap, never a zero: the cell keeps its last
    /// published snapshot.
    fn publish_counters(&self) {
        if let Ok(mut cell) = self.counters_cell.lock() {
            *cell = self.counters;
        }
    }

    /// Drives one attempt on the daemon's existing tick.
    ///
    /// The method never awaits and never blocks: it starts at most one exchange
    /// and refuses with a counted reason when the network cannot run one.
    pub fn drive(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        token: &CancellationToken,
        now_secs: u64,
        now_ms: u64,
    ) {
        self.drive_once(bundle, service, bootstrap, token, now_secs, now_ms);
        self.publish_counters();
    }

    /// One attempt, before the counters cell is refreshed.
    fn drive_once(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        token: &CancellationToken,
        now_secs: u64,
        now_ms: u64,
    ) {
        if !self.enabled || token.is_cancelled() {
            return;
        }
        // Reap what the runtime's own table has already released. The table is
        // the lifetime owner; this map is only a routing cache.
        self.live.retain(|nonce, _| service.owns_peer_test(*nonce));
        if now_ms < self.next_at_ms || !self.live.is_empty() {
            return;
        }
        let Some(bootstrap) = bootstrap else {
            self.counters.refused_no_third_peer =
                self.counters.refused_no_third_peer.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        let Some(alice_endpoint) = address_under_test(service) else {
            self.counters.refused_no_bound_endpoint =
                self.counters.refused_no_bound_endpoint.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        let Ok(local_identity) = bundle.identity().hash() else {
            return;
        };
        let local_hash = *local_identity.as_bytes();
        // Alice needs one helper, not two: Bob selects Charlie in his own
        // established set and the signed Msg 4 names that Charlie.
        let Some(bob_hash) = self.select_bob(service, &local_hash) else {
            // No third peer: a legitimate Inconclusive. Nothing is dialled that
            // nobody published, and no message is invented.
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "no_third_peer",
                "the three-party peer test found no validated third peer"
            );
            self.counters.refused_no_third_peer =
                self.counters.refused_no_third_peer.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        let Some(nonce) = fresh_nonce(&self.live) else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        let timestamp = now_secs.min(u64::from(u32::MAX)) as u32;
        if let Err(error) = service.start_peer_test(
            nonce,
            PeerTestRole::Alice,
            local_hash,
            bob_hash,
            None,
            alice_endpoint,
        ) {
            let reason = self.record_start_refusal(error);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = reason,
                role = "alice",
                "the router could not start its own three-party peer test"
            );
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        }
        let Some(signature) = sign(bundle, 1, &bob_hash, None, nonce, timestamp, alice_endpoint)
        else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        let Some(block) = build_block(1, None, nonce, timestamp, alice_endpoint, signature) else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        };
        if service
            .queue_peer_test_block(PeerId::from_bytes(bob_hash), block)
            .is_err()
        {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            self.next_at_ms = now_ms.saturating_add(THREE_PARTY_RETRY_MS);
            return;
        }
        self.live.insert(
            nonce,
            LiveTest {
                role: PeerTestRole::Alice,
                nonce,
                alice_hash: local_hash,
                bob_hash,
                charlie_hash: None,
                alice_endpoint,
                timestamp,
            },
        );
        // Alice knows only Bob: Charlie's key arrives with the signed
        // Msg 4 and is resolved from that Charlie's validated record.
        self.register_signer(service, bootstrap, bob_hash);
        self.counters.started_as_alice = self.counters.started_as_alice.saturating_add(1);
        self.next_at_ms = now_ms.saturating_add(THREE_PARTY_INTERVAL_MS);
        let address = if service
            .declared_external_peer_test_endpoint()
            .is_some_and(|declared| declared == alice_endpoint)
        {
            "declared_external"
        } else {
            "bound_socket"
        };
        tracing::info!(
            transition = "three_party_peer_test_started",
            role = "alice",
            address,
            "the router started its own three-party peer test"
        );
    }

    /// Handles one authenticated **in-session** peer-test block.
    ///
    /// The session has already authenticated the sender; this method decides
    /// the role from the message number and the driver's own live table, and
    /// hands every block to the runtime's table. A block that correlates with
    /// nothing is counted and dropped.
    #[allow(clippy::too_many_arguments)]
    pub fn on_in_session_block(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        sender_hash: [u8; 32],
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        self.on_in_session_block_once(
            bundle,
            service,
            bootstrap,
            sender_hash,
            source,
            block,
            now_secs,
        );
        self.publish_counters();
    }

    /// One in-session block, before the counters cell is refreshed.
    #[allow(clippy::too_many_arguments)]
    fn on_in_session_block_once(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        sender_hash: [u8; 32],
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        if !self.enabled {
            return;
        }
        let Ok(local_identity) = bundle.identity().hash() else {
            return;
        };
        let local_hash = *local_identity.as_bytes();
        let nonce = block.nonce();
        let Ok(sender_endpoint) = Ssu2Endpoint::from_socket_addr(source) else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return;
        };
        match block.message() {
            // Alice asks this router to relay.
            1 => {
                if service.owns_peer_test(nonce) {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                let Some(bootstrap) = bootstrap else {
                    self.counters.refused_no_third_peer =
                        self.counters.refused_no_third_peer.saturating_add(1);
                    return;
                };
                let Some(charlie_hash) =
                    self.select_third_peer(service, bootstrap, &local_hash, &sender_hash)
                else {
                    self.counters.refused_no_third_peer =
                        self.counters.refused_no_third_peer.saturating_add(1);
                    return;
                };
                let alice_endpoint = block.endpoint();
                if service
                    .start_peer_test(
                        nonce,
                        PeerTestRole::Bob,
                        sender_hash,
                        local_hash,
                        Some(charlie_hash),
                        alice_endpoint,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                // Msg 2 carries Alice's signature: the preimage excludes the
                // message number, so the forwarded bytes verify unchanged.
                let Some(block2) = build_block(
                    2,
                    Some(sender_hash),
                    nonce,
                    block.timestamp(),
                    alice_endpoint,
                    block.signature().to_vec(),
                ) else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                if service
                    .queue_peer_test_block(PeerId::from_bytes(charlie_hash), block2)
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                self.register_signer(service, bootstrap, charlie_hash);
                if self.live.len() < THREE_PARTY_MAX_LIVE {
                    self.live.insert(
                        nonce,
                        LiveTest {
                            role: PeerTestRole::Bob,
                            nonce,
                            alice_hash: sender_hash,
                            bob_hash: local_hash,
                            charlie_hash: Some(charlie_hash),
                            alice_endpoint,
                            timestamp: block.timestamp(),
                        },
                    );
                }
                self.counters.relays = self.counters.relays.saturating_add(1);
            }
            // Bob asks this router to answer.
            2 => {
                let Some(alice_hash) = block.router_hash().copied() else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                let alice_endpoint = block.endpoint();
                // Verify before attesting. Msg 2 carries Alice's signature, and
                // Msg 3 is this router's signed statement about where it sees
                // Alice, so the request has to be Alice's before the answer is
                // signed. The key comes from Alice's validated record -- never
                // from the message that carries the signature -- and no record
                // means no answer: the request is simply not authenticated, and
                // Alice's own test expires as `Inconclusive`, which is the
                // honest outcome for an unverifiable request.
                let Some(alice_key) =
                    bootstrap.and_then(|store| validated_signer(store, &alice_hash))
                else {
                    self.counters.refused_signature =
                        self.counters.refused_signature.saturating_add(1);
                    return;
                };
                if service
                    .register_peer_test_signer(alice_hash, &alice_key)
                    .is_err()
                    || service
                        .verify_peer_test_carrier(
                            block,
                            &sender_hash,
                            None,
                            &alice_key,
                            block.signature(),
                        )
                        .is_err()
                {
                    self.counters.refused_signature =
                        self.counters.refused_signature.saturating_add(1);
                    return;
                }
                if service
                    .start_peer_test(
                        nonce,
                        PeerTestRole::Charlie,
                        alice_hash,
                        sender_hash,
                        Some(local_hash),
                        alice_endpoint,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                let Some(signature) = sign(
                    bundle,
                    3,
                    &sender_hash,
                    Some(&alice_hash),
                    nonce,
                    block.timestamp(),
                    alice_endpoint,
                ) else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                let Some(block3) =
                    build_block(3, None, nonce, block.timestamp(), alice_endpoint, signature)
                else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                if service
                    .queue_peer_test_block(PeerId::from_bytes(sender_hash), block3)
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                if let Some(bootstrap) = bootstrap {
                    self.register_signer(service, bootstrap, alice_hash);
                }
                if self.live.len() < THREE_PARTY_MAX_LIVE {
                    self.live.insert(
                        nonce,
                        LiveTest {
                            role: PeerTestRole::Charlie,
                            nonce,
                            alice_hash,
                            bob_hash: sender_hash,
                            charlie_hash: Some(local_hash),
                            alice_endpoint,
                            timestamp: block.timestamp(),
                        },
                    );
                }
                self.counters.answers = self.counters.answers.saturating_add(1);
            }
            // Charlie answers the relay.
            3 => {
                let Some(entry) = self.live.get(&nonce).copied() else {
                    self.counters.unknown_blocks = self.counters.unknown_blocks.saturating_add(1);
                    return;
                };
                let Some(charlie_hash) = entry.charlie_hash else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                if entry.role != PeerTestRole::Bob || sender_hash != charlie_hash {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                let Some(charlie_key) = self.signers.get(&charlie_hash).cloned() else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                if service
                    .ingest_peer_test_block(
                        block,
                        &charlie_hash,
                        sender_endpoint,
                        &entry.bob_hash,
                        Some(&entry.alice_hash),
                        &charlie_key,
                        block.signature(),
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                // Msg 4 forwards Charlie's Msg 3 signature to Alice.
                let Some(block4) = build_block(
                    4,
                    Some(charlie_hash),
                    nonce,
                    block.timestamp(),
                    block.endpoint(),
                    block.signature().to_vec(),
                ) else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                if service
                    .queue_peer_test_block(PeerId::from_bytes(entry.alice_hash), block4)
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                // Bob's role ends here: the answer is relayed. Charlie's and
                // Alice's nonces are their own.
                service.release_peer_test(nonce);
                self.live.remove(&nonce);
                self.counters.relays = self.counters.relays.saturating_add(1);
            }
            // Bob relays Charlie's answer.
            4 => {
                let Some(entry) = self.live.get(&nonce).copied() else {
                    self.counters.unknown_blocks = self.counters.unknown_blocks.saturating_add(1);
                    return;
                };
                if entry.role != PeerTestRole::Alice || sender_hash != entry.bob_hash {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                // Alice learns Charlie from the signed Msg 4 itself. The
                // signing key comes from that Charlie's validated record,
                // never from the message that carries the signature.
                let Some(charlie_hash) = block.router_hash().copied() else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                if charlie_hash == entry.alice_hash || charlie_hash == entry.bob_hash {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                let Some(charlie_key) =
                    bootstrap.and_then(|store| validated_signer(store, &charlie_hash))
                else {
                    self.counters.refused_charlie_record =
                        self.counters.refused_charlie_record.saturating_add(1);
                    tracing::info!(
                        transition = "three_party_peer_test_refused",
                        reason = "no_charlie_record",
                        role = "alice",
                        "the peer test named a helper with no validated record"
                    );
                    return;
                };
                if service
                    .verify_peer_test_carrier(
                        block,
                        &entry.bob_hash,
                        Some(&entry.alice_hash),
                        &charlie_key,
                        block.signature(),
                    )
                    .is_err()
                {
                    self.counters.refused_charlie_signature =
                        self.counters.refused_charlie_signature.saturating_add(1);
                    tracing::info!(
                        transition = "three_party_peer_test_refused",
                        reason = "charlie_signature",
                        role = "alice",
                        "the relayed Msg 4 did not verify under the helper's key"
                    );
                    return;
                }
                if service
                    .ingest_peer_test_block(
                        block,
                        &entry.bob_hash,
                        sender_endpoint,
                        &entry.bob_hash,
                        Some(&entry.alice_hash),
                        &charlie_key,
                        block.signature(),
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                if let Some(live) = self.live.get_mut(&nonce) {
                    live.charlie_hash = Some(charlie_hash);
                }
                if let Some(bootstrap) = bootstrap {
                    self.register_signer(service, bootstrap, charlie_hash);
                }
                // Messages 5-7 travel out of session and are addressed to
                // Charlie's published endpoint, never to an inferred one.
                let Some((target, intro)) = resolve_target(bootstrap, &charlie_hash) else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                let Some(signature) = sign(
                    bundle,
                    6,
                    &entry.bob_hash,
                    None,
                    nonce,
                    block.timestamp(),
                    entry.alice_endpoint,
                ) else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                let Some(block6) = build_block(
                    6,
                    None,
                    nonce,
                    block.timestamp(),
                    entry.alice_endpoint,
                    signature,
                ) else {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                };
                let _ = service.send_peer_test_out_of_session(target, &intro, block6);
            }
            // Alice asks this router, as Charlie, to observe her.
            6 => {
                let Some(entry) = self.live.get(&nonce).copied() else {
                    self.counters.unknown_blocks = self.counters.unknown_blocks.saturating_add(1);
                    return;
                };
                if entry.role != PeerTestRole::Charlie || sender_hash != entry.alice_hash {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                let Some(alice_key) = self.signers.get(&entry.alice_hash).cloned() else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                if service
                    .ingest_peer_test_block(
                        block,
                        &entry.alice_hash,
                        sender_endpoint,
                        &entry.bob_hash,
                        None,
                        &alice_key,
                        block.signature(),
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                self.answer_observation(bundle, service, bootstrap, &entry, sender_endpoint);
            }
            _ => {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            }
        }
    }

    /// Handles one authenticated **out-of-session** peer-test block.
    ///
    /// The runtime has already applied admission before parsing and has opened
    /// the datagram under this router's introduction key. Only Msgs 5/7 (Alice)
    /// and Msg 6 (Charlie) have a meaning here.
    #[allow(clippy::too_many_arguments)]
    pub fn on_out_of_session_block(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        self.on_out_of_session_block_once(bundle, service, bootstrap, source, block, now_secs);
        self.publish_counters();
    }

    /// One out-of-session block, before the counters cell is refreshed.
    #[allow(clippy::too_many_arguments)]
    fn on_out_of_session_block_once(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        if !self.enabled {
            return;
        }
        let nonce = block.nonce();
        let Some(entry) = self.live.get(&nonce).copied() else {
            self.counters.unknown_blocks = self.counters.unknown_blocks.saturating_add(1);
            return;
        };
        let Ok(sender_endpoint) = Ssu2Endpoint::from_socket_addr(source) else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return;
        };
        match (entry.role, block.message()) {
            (PeerTestRole::Alice, 5 | 7) => {
                // Msgs 5/7 must match the Charlie the signed Msg 4 bound:
                // no helper answer can match a test that never bound one.
                let Some(charlie_hash) = entry.charlie_hash else {
                    self.counters.refused_charlie_unbound =
                        self.counters.refused_charlie_unbound.saturating_add(1);
                    tracing::info!(
                        transition = "three_party_peer_test_refused",
                        reason = "charlie_unbound",
                        role = "alice",
                        "the peer test received an answer before Msg 4 bound a helper"
                    );
                    return;
                };
                let Some(charlie_key) = self.signers.get(&charlie_hash).cloned() else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                match service.ingest_peer_test_block(
                    block,
                    &charlie_hash,
                    sender_endpoint,
                    &entry.bob_hash,
                    Some(&entry.alice_hash),
                    &charlie_key,
                    block.signature(),
                    now_secs,
                ) {
                    Ok(Some(outcome)) => {
                        self.record_outcome(outcome);
                        // Alice's role ends here: the exchange decided.
                        service.release_peer_test(nonce);
                        self.live.remove(&nonce);
                    }
                    Ok(None) => {}
                    Err(_) => {
                        self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    }
                }
            }
            (PeerTestRole::Charlie, 6) => {
                let Some(alice_key) = self.signers.get(&entry.alice_hash).cloned() else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                if service
                    .ingest_peer_test_block(
                        block,
                        &entry.alice_hash,
                        sender_endpoint,
                        &entry.bob_hash,
                        None,
                        &alice_key,
                        block.signature(),
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                self.answer_observation(bundle, service, bootstrap, &entry, sender_endpoint);
            }
            _ => {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            }
        }
    }

    /// Answers Alice's observation with Msgs 5 and 7.
    ///
    /// The endpoint Charlie reports is the **datagram source**, never the
    /// endpoint Alice claimed: the whole point of the third party is that it
    /// says what it sees. Both messages carry Charlie's signature, because an
    /// unsigned Msg 7 can never confirm.
    fn answer_observation(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        entry: &LiveTest,
        observed: Ssu2Endpoint,
    ) {
        let Some((target, intro)) = resolve_target(bootstrap, &entry.alice_hash) else {
            self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
            return;
        };
        for message in [5_u8, 7_u8] {
            let Some(signature) = sign(
                bundle,
                message,
                &entry.bob_hash,
                Some(&entry.alice_hash),
                entry.nonce,
                entry.timestamp,
                observed,
            ) else {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                return;
            };
            let Some(block) = build_block(
                message,
                None,
                entry.nonce,
                entry.timestamp,
                observed,
                signature,
            ) else {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                return;
            };
            if service
                .send_peer_test_out_of_session(target, &intro, block)
                .is_err()
            {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                return;
            }
        }
        self.counters.answers = self.counters.answers.saturating_add(1);
        // Charlie's role ends here: both observations are on the wire.
        service.release_peer_test(entry.nonce);
        self.live.remove(&entry.nonce);
    }

    /// Counts one typed outcome and reports it without naming a peer or address.
    fn record_outcome(&mut self, outcome: PeerTestOutcome) {
        match outcome {
            PeerTestOutcome::DirectReachabilityConfirmed { .. } => {
                self.counters.confirmed = self.counters.confirmed.saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_outcome",
                    outcome = "direct_reachability_confirmed",
                    "the three-party peer test confirmed direct reachability"
                );
            }
            PeerTestOutcome::AddressMismatch { .. } => {
                self.counters.contradicted = self.counters.contradicted.saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_outcome",
                    outcome = "address_mismatch",
                    "the three-party peer test observed a different address"
                );
            }
            PeerTestOutcome::FirewalledLikely { .. } => {
                self.counters.contradicted = self.counters.contradicted.saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_outcome",
                    outcome = "firewalled_likely",
                    "the three-party peer test indicates a firewalled posture"
                );
            }
            PeerTestOutcome::Inconclusive { .. } | PeerTestOutcome::Rejected { .. } => {
                self.counters.inconclusive = self.counters.inconclusive.saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_outcome",
                    outcome = "inconclusive",
                    "the three-party peer test decided nothing"
                );
            }
        }
    }

    /// Chooses one Bob from peers holding live sessions.
    ///
    /// Bob selects his own Charlie from his own established set; Alice
    /// learns which one from the signed Msg 4. The first peer in the
    /// deterministic order is used, so no Charlie is pre-picked.
    fn select_bob(
        &mut self,
        service: &Ssu2RuntimeService,
        local_hash: &[u8; 32],
    ) -> Option<[u8; 32]> {
        established_peers(service, local_hash).into_iter().next()
    }

    /// Chooses Charlie for a relay this router is asked to perform.
    fn select_third_peer(
        &mut self,
        service: &Ssu2RuntimeService,
        bootstrap: &Mutex<Bootstrap>,
        local_hash: &[u8; 32],
        alice_hash: &[u8; 32],
    ) -> Option<[u8; 32]> {
        for charlie in established_peers(service, local_hash) {
            if &charlie == alice_hash {
                continue;
            }
            if resolve_target(Some(bootstrap), &charlie).is_some() {
                return Some(charlie);
            }
        }
        None
    }

    /// Caches one peer's signing key from its **validated** record.
    fn register_signer(
        &mut self,
        service: &Ssu2RuntimeService,
        bootstrap: &Mutex<Bootstrap>,
        peer_hash: [u8; 32],
    ) {
        if self.signers.contains_key(&peer_hash) {
            return;
        }
        if self.signers.len() >= THREE_PARTY_MAX_SIGNERS {
            // Counted rather than silent: a full cache means later exchanges
            // cannot be verified, and a counter is the only way that reaches
            // an operator without naming a peer.
            self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
            return;
        }
        let Some(key) = validated_signer(bootstrap, &peer_hash) else {
            self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
            return;
        };
        if service.register_peer_test_signer(peer_hash, &key).is_err() {
            self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
            return;
        }
        self.signers.insert(peer_hash, key);
    }
}

/// The peers holding a live session, in deterministic order.
fn established_peers(service: &Ssu2RuntimeService, local_hash: &[u8; 32]) -> Vec<[u8; 32]> {
    let mut peers: Vec<[u8; 32]> = service
        .active_peer_hashes()
        .iter()
        .map(|hash| *hash.as_bytes())
        .filter(|hash| hash != local_hash)
        .collect();
    peers.sort_unstable();
    peers.dedup();
    peers
}

/// The endpoint Alice submits in her three-party request.
///
/// When `ssu2.external_ipv4` is set, the request names that host on
/// `ssu2.port`. A missing or unusable port refuses the attempt: the bind is
/// not a fallback, because a public peer cannot confirm an RFC1918 socket.
/// Private-LAN and loopback profiles leave the key unset and keep naming the
/// bound socket, which is the address those peers see.
pub fn address_under_test(service: &Ssu2RuntimeService) -> Option<Ssu2Endpoint> {
    if service.external_ipv4().is_some() {
        return service.declared_external_peer_test_endpoint();
    }
    bound_endpoint(service)
}

/// Reads this router's own bound endpoint for the peer test.
fn bound_endpoint(service: &Ssu2RuntimeService) -> Option<Ssu2Endpoint> {
    service
        .bound_peer_test_endpoint(i2pr_transport::AddressFamily::Ipv4)
        .or_else(|| service.bound_peer_test_endpoint(i2pr_transport::AddressFamily::Ipv6))
}

/// Resolves one peer's SSU2 endpoint and introduction key from its validated
/// record.
fn resolve_target(
    bootstrap: Option<&Mutex<Bootstrap>>,
    peer_hash: &[u8; 32],
) -> Option<(SocketAddr, IntroKey)> {
    // The NetDB lock is held only for the lookup, never across a runtime
    // call: the runtime knows nothing about the NetDB, and a lock held across
    // it would make the two orderings a deadlock waiting to happen.
    let bootstrap = bootstrap?.lock().ok()?;
    let record = bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?;
    for address in record.router_info().addresses() {
        if address.transport_style() != "SSU2" {
            continue;
        }
        let Ok(parsed) = Ssu2RouterAddress::parse(address) else {
            continue;
        };
        let (Some(host), Some(port), Some(intro)) =
            (parsed.host(), parsed.port(), parsed.intro_key())
        else {
            continue;
        };
        // The address carries the published intro key bytes; the
        // out-of-session codec takes the crypto wrapper, which is a different
        // newtype over the same 32 bytes.
        return Some((
            SocketAddr::new(host, port),
            IntroKey::new(*intro.as_bytes()),
        ));
    }
    None
}

/// Resolves one peer's signing key from its validated record.
fn validated_signer(
    bootstrap: &Mutex<Bootstrap>,
    peer_hash: &[u8; 32],
) -> Option<SigningPublicKey> {
    // Guard dropped when this function returns, before the caller hands the
    // key to the runtime.
    let bootstrap = bootstrap.lock().ok()?;
    let record = bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?;
    Some(record.router_info().router_identity().signing_key().clone())
}

/// Builds one peer-test block with a zero status code.
fn build_block(
    message: u8,
    router_hash: Option<[u8; 32]>,
    nonce: u32,
    timestamp: u32,
    endpoint: Ssu2Endpoint,
    signature: Vec<u8>,
) -> Option<PeerTestBlock> {
    PeerTestBlock::new(
        message,
        0,
        router_hash,
        ssu2_constants::SSU2_VERSION,
        nonce,
        timestamp,
        endpoint,
        signature,
    )
    .ok()
}

/// Signs one peer-test preimage with this router's own key.
fn sign(
    bundle: &RouterIdentityBundle,
    message: u8,
    bob_hash: &[u8; 32],
    alice_hash: Option<&[u8; 32]>,
    nonce: u32,
    timestamp: u32,
    endpoint: Ssu2Endpoint,
) -> Option<Vec<u8>> {
    let preimage = peer_test_preimage(
        message,
        bob_hash,
        alice_hash,
        ssu2_constants::SSU2_VERSION,
        nonce,
        timestamp,
        endpoint,
    );
    bundle
        .signing_key()
        .sign(&preimage)
        .ok()
        .map(|value| value.as_bytes().to_vec())
}

/// Draws a nonzero nonce that collides with no live test.
fn fresh_nonce(live: &BTreeMap<u32, LiveTest>) -> Option<u32> {
    use rand_core::{RngCore, SeedableRng};

    let mut rng = rand_chacha::ChaCha8Rng::try_from_os_rng().ok()?;
    for _ in 0..8 {
        let candidate = rng.next_u32();
        if candidate != 0 && !live.contains_key(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Reads one live test's state, for diagnostics only.
pub fn test_state(service: &Ssu2RuntimeService, nonce: u32) -> Option<PeerTestState> {
    service.peer_test_state(nonce)
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_runtime::ProductionPeerTestError;

    #[test]
    fn start_refusals_record_typed_reason_and_counter() {
        let mut driver = ThreePartyPeerTest::new(true);
        let cases = [
            (ProductionPeerTestError::NotPermitted, "not_permitted"),
            (ProductionPeerTestError::Unavailable, "unavailable"),
            (ProductionPeerTestError::BindingMismatch, "binding_mismatch"),
            (ProductionPeerTestError::ResourceDenied, "resource_denied"),
            (ProductionPeerTestError::NoSession, "start_refused"),
        ];
        for (error, expected) in cases {
            assert_eq!(driver.record_start_refusal(error), expected);
        }
        let counters = driver.counters();
        assert_eq!(counters.refused_not_permitted, 1);
        assert_eq!(counters.refused_unavailable, 1);
        assert_eq!(counters.refused_binding_mismatch, 1);
        assert_eq!(counters.refused_resource_denied, 1);
        assert_eq!(counters.refused_start_refused, 1);
        driver.publish_counters();
        let cell = driver.counters_cell();
        let snapshot = cell.lock().expect("counters cell");
        assert_eq!(*snapshot, counters);
    }
}
