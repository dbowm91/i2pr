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
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use i2pr_crypto::RouterIdentityBundle;
use i2pr_netdb::{RouterHash, published_version_of, tunnel_peer_eligibility};
use i2pr_proto::SigningPublicKey;
use i2pr_runtime::{
    CancellationToken, IntroKey, MAX_PEER_TESTS_GLOBAL, PEER_TEST_TIMEOUT_MS, PeerTestBlock,
    PeerTestOutcome, PeerTestRole, PeerTestState, Ssu2Endpoint, Ssu2RouterAddress,
    Ssu2RuntimeService, constants as ssu2_constants, peer_test_preimage,
};
use i2pr_transport::{AddressFamily, PeerId};

use crate::bootstrap::Bootstrap;
use crate::netdb_participation::NetDbDiscoverySpine;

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

/// The stock delay before Alice sends Msg 6 after an accepted Msg 4.
///
/// Java waits five seconds before sending Msg 6 when no Msg 5 has arrived;
/// an accepted Msg 5 cancels the delay and sends Msg 6 immediately. This is a
/// driver constant on the existing tick, not a new timer.
pub const THREE_PARTY_MSG6_DELAY_MS: u64 = 5_000;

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
    /// Deferred Msg 4s that requested their named Charlie's record.
    pub deferred_charlie_lookups: u64,
    /// Deferred lookups whose Msg 4 completed after a validated record.
    pub completed_charlie_lookups: u64,
    /// Deferred lookups whose deadline passed before a record arrived.
    pub refused_charlie_lookup_timeout: u64,
    /// Deferred lookups refused because the bounded queue was full.
    pub refused_charlie_lookup_capacity: u64,
    /// Out-of-session targets refused because no SSU2 address matched a
    /// bound peer-test address family.
    pub refused_charlie_target: u64,
    /// Out-of-session Msg 6 sends refused by the runtime.
    pub refused_charlie_send: u64,
    /// Helper candidates skipped because B, version, family or closeness
    /// did not pass the stock eligibility rule.
    pub refused_helper_ineligible: u64,
    /// Out-of-session Msg 5 sends refused by the runtime.
    pub refused_msg5_send: u64,
    /// Out-of-session Msg 7 sends refused by the runtime.
    pub refused_msg7_send: u64,
    /// Observed or claimed endpoints refused by the local endpoint policy.
    pub refused_observation_endpoint: u64,
    /// Msg 5 answers retained before the signed Msg 4 bound a helper.
    pub pending_msg5_stored: u64,
    /// Delayed Msg 6 sends accepted after the stock five-second wait.
    pub delayed_msg6_sends: u64,
    /// Msg 5 answers discarded after Msg 6 was sent.
    pub ignored_msg5_after_msg6: u64,
}

/// One exchange this driver is tracking.
///
/// No `Debug`: this names three peers, a nonce and an endpoint, and a derived
/// `Debug` is one stray `{:?}` away from putting all of that in a log. The
/// driver's own `Debug` reports the length instead.
#[derive(Clone)]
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
    /// Charlie's validated destination and introduction key, bound when
    /// Alice accepts the signed Msg 4. Msg 6 is addressed here.
    charlie_target: Option<(SocketAddr, IntroKey)>,
    /// One stock Msg 5 retained before Msg 4 binds the helper.
    pending_msg5: Option<(PeerTestBlock, Ssu2Endpoint)>,
    /// When the delayed stock Msg 6 becomes due, in milliseconds.
    msg6_due_ms: Option<u64>,
    /// Whether Alice's accepted Msg 6 send has been observed.
    msg6_sent: bool,
    /// Whether an accepted Msg 5 has already corroborated this exchange.
    msg5_seen: bool,
}

/// One Msg 4 held while its named Charlie is resolved.
///
/// No `Debug`: the stored block names a peer and an endpoint, and a derived
/// `Debug` is one stray `{:?}` away from putting both in a log. The driver's
/// own `Debug` reports the pending count only.
/// What the runtime decided about one Msg 5.
enum Msg5Outcome {
    /// Msg 5 was accepted; Msg 6 may be sent.
    Accepted,
    /// Msg 5 produced a terminal outcome and the exchange was released.
    Terminal,
    /// Msg 5 was refused; the exchange remains until timeout.
    Refused,
}

#[derive(Clone)]
struct PendingCharlie {
    /// The Charlie the signed Msg 4 named.
    charlie_hash: [u8; 32],
    /// The signed Msg 4, re-ingested once the validated record arrives.
    block: PeerTestBlock,
    /// The sender endpoint the original block arrived from, kept for the
    /// runtime's address-family gate.
    sender_endpoint: Ssu2Endpoint,
    /// The transport entry's deadline, in milliseconds.
    deadline_ms: u64,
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
    /// Msg 4s deferred for a named helper's validated record.
    pending_charlie: BTreeMap<u32, PendingCharlie>,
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
            .field("pending_charlie", &self.pending_charlie.len())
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
            pending_charlie: BTreeMap::new(),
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
    #[allow(clippy::too_many_arguments)]
    pub fn drive(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        _discovery: Option<&NetDbDiscoverySpine>,
        token: &CancellationToken,
        now_secs: u64,
        now_ms: u64,
    ) {
        self.drive_once(
            bundle, service, bootstrap, _discovery, token, now_secs, now_ms,
        );
        self.publish_counters();
    }

    /// One attempt, before the counters cell is refreshed.
    #[allow(clippy::too_many_arguments)]
    fn drive_once(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        _discovery: Option<&NetDbDiscoverySpine>,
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
        // A deferred Msg 4 is completed or timed out on this tick, before
        // the nothing-due return: a pending exchange keeps a live entry, so
        // waiting for live to empty would never process it.
        self.process_pending_charlie(bundle, service, bootstrap, now_secs, now_ms);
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
                charlie_target: None,
                pending_msg5: None,
                msg6_due_ms: None,
                msg6_sent: false,
                msg5_seen: false,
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

    /// Completes or times out every deferred Msg 4 on the existing tick.
    ///
    /// The transport table's 10-second lifetime owns the exchange. A
    /// record that arrives after the entry expired is counted as a timeout
    /// refusal, never used to revive the exchange. No timer or task is
    /// added: this runs inside the driver's existing drive call.
    fn process_pending_charlie(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        now_secs: u64,
        now_ms: u64,
    ) {
        if self.pending_charlie.is_empty() {
            self.process_delayed_msg6(service, now_secs, now_ms);
            return;
        }
        let nonces: Vec<u32> = self.pending_charlie.keys().copied().collect();
        for nonce in nonces {
            let Some(pending) = self.pending_charlie.get(&nonce).cloned() else {
                continue;
            };
            let expired = now_ms >= pending.deadline_ms || !service.owns_peer_test(nonce);
            let charlie_hash = pending.charlie_hash;
            if expired {
                self.pending_charlie.remove(&nonce);
                self.counters.refused_charlie_lookup_timeout = self
                    .counters
                    .refused_charlie_lookup_timeout
                    .saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_refused",
                    reason = "charlie_lookup_timeout",
                    role = "alice",
                    "the deferred helper lookup expired before a validated record arrived"
                );
                continue;
            }
            let Some(entry) = self.live.get(&nonce).cloned() else {
                // The live exchange is gone; the deferral cannot complete.
                self.pending_charlie.remove(&nonce);
                self.counters.refused_charlie_lookup_timeout = self
                    .counters
                    .refused_charlie_lookup_timeout
                    .saturating_add(1);
                tracing::info!(
                    transition = "three_party_peer_test_refused",
                    reason = "charlie_lookup_timeout",
                    role = "alice",
                    "the deferred helper lookup lost its live exchange"
                );
                continue;
            };
            let Some(charlie_key) =
                bootstrap.and_then(|store| validated_signer(store, &charlie_hash))
            else {
                continue;
            };
            let completed = self.complete_msg4(
                bundle,
                service,
                bootstrap,
                entry,
                pending.sender_endpoint,
                &pending.block,
                pending.charlie_hash,
                &charlie_key,
                now_secs,
                now_ms,
            );
            if completed {
                self.pending_charlie.remove(&nonce);
                self.counters.completed_charlie_lookups =
                    self.counters.completed_charlie_lookups.saturating_add(1);
            }
        }
        self.process_delayed_msg6(service, now_secs, now_ms);
    }

    /// Sends the stock delayed Msg 6 on the existing tick.
    ///
    /// Java waits five seconds after an accepted Msg 4 when no Msg 5 arrived,
    /// then sends a fresh unsigned Msg 6; an accepted Msg 5 sends it earlier
    /// and clears the delay. A refused send is counted once and ends the
    /// delay without claiming completion. No timer or task is added.
    fn process_delayed_msg6(&mut self, service: &Ssu2RuntimeService, now_secs: u64, now_ms: u64) {
        let due: Vec<u32> = self
            .live
            .iter()
            .filter(|(_, entry)| entry.msg6_due_ms.is_some_and(|at| now_ms >= at))
            .map(|(nonce, _)| *nonce)
            .collect();
        for nonce in due {
            let Some(entry) = self.live.get(&nonce).cloned() else {
                continue;
            };
            if entry.role != PeerTestRole::Alice || entry.msg6_sent {
                continue;
            }
            if let Some(live) = self.live.get_mut(&nonce) {
                live.msg6_due_ms = None;
            }
            let Some((target, intro)) = entry.charlie_target else {
                continue;
            };
            let timestamp = now_secs.min(u64::from(u32::MAX)) as u32;
            let Some(block6) =
                build_block(6, None, nonce, timestamp, entry.alice_endpoint, Vec::new())
            else {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                continue;
            };
            if self.send_msg6(service, target, &intro, block6)
                && let Some(live) = self.live.get_mut(&nonce)
            {
                live.msg6_sent = true;
                live.pending_msg5 = None;
                self.counters.delayed_msg6_sends =
                    self.counters.delayed_msg6_sends.saturating_add(1);
            }
        }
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
        discovery: Option<&NetDbDiscoverySpine>,
        sender_hash: [u8; 32],
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
        now_ms: u64,
    ) {
        self.on_in_session_block_once(
            bundle,
            service,
            bootstrap,
            discovery,
            sender_hash,
            source,
            block,
            now_secs,
            now_ms,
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
        discovery: Option<&NetDbDiscoverySpine>,
        sender_hash: [u8; 32],
        source: SocketAddr,
        block: &PeerTestBlock,
        now_secs: u64,
        now_ms: u64,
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
                let alice_endpoint = block.endpoint();
                let Some(charlie_hash) = self.select_third_peer(
                    service,
                    bootstrap,
                    &local_hash,
                    &sender_hash,
                    alice_endpoint.family(),
                ) else {
                    self.counters.refused_no_third_peer =
                        self.counters.refused_no_third_peer.saturating_add(1);
                    return;
                };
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
                            charlie_target: None,
                            pending_msg5: None,
                            msg6_due_ms: None,
                            msg6_sent: false,
                            msg5_seen: false,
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
                let msg3_signature = block3.signature().to_vec();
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
                            charlie_target: None,
                            pending_msg5: None,
                            msg6_due_ms: None,
                            msg6_sent: false,
                            msg5_seen: false,
                        },
                    );
                }
                if self.send_msg5_answer(
                    service,
                    bootstrap,
                    &alice_hash,
                    alice_endpoint,
                    nonce,
                    block.timestamp(),
                    &msg3_signature,
                ) {
                    self.counters.answers = self.counters.answers.saturating_add(1);
                }
            }
            // Charlie answers the relay.
            3 => {
                let Some(entry) = self.live.get(&nonce).cloned() else {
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
                        None,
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
                let Some(entry) = self.live.get(&nonce).cloned() else {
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
                let Some(bootstrap) = bootstrap else {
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
                let Some(charlie_key) = validated_signer(bootstrap, &charlie_hash) else {
                    let _ = self.defer_charlie_msg4(
                        nonce,
                        charlie_hash,
                        block,
                        sender_endpoint,
                        discovery,
                        now_ms,
                    );
                    return;
                };
                let completed = self.complete_msg4(
                    bundle,
                    service,
                    Some(bootstrap),
                    entry,
                    sender_endpoint,
                    block,
                    charlie_hash,
                    &charlie_key,
                    now_secs,
                    now_ms,
                );
                if completed {
                    self.pending_charlie.remove(&nonce);
                }
            }
            // Alice asks this router, as Charlie, to observe her.
            6 => {
                let Some(entry) = self.live.get(&nonce).cloned() else {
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
                        None,
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                self.answer_observation(service, bootstrap, &entry, sender_endpoint, now_secs);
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
        address: Option<Ssu2Endpoint>,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        self.on_out_of_session_block_once(
            bundle, service, bootstrap, source, address, block, now_secs,
        );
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
        address: Option<Ssu2Endpoint>,
        block: &PeerTestBlock,
        now_secs: u64,
    ) {
        let _ = bundle;
        if !self.enabled {
            return;
        }
        let nonce = block.nonce();
        let Some(entry) = self.live.get(&nonce).cloned() else {
            self.counters.unknown_blocks = self.counters.unknown_blocks.saturating_add(1);
            return;
        };
        let Ok(sender_endpoint) = Ssu2Endpoint::from_socket_addr(source) else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return;
        };
        match (entry.role, block.message()) {
            (PeerTestRole::Alice, 5) => {
                // A Msg 5 after an accepted Msg 6 is discarded unread.
                if entry.msg6_sent {
                    self.counters.ignored_msg5_after_msg6 =
                        self.counters.ignored_msg5_after_msg6.saturating_add(1);
                    return;
                }
                // A Msg 5 before Msg 4 is one bounded pending answer;
                // duplicates are ignored without extending the state.
                let Some(charlie_hash) = entry.charlie_hash else {
                    if let Some(live) = self.live.get_mut(&nonce)
                        && live.pending_msg5.is_none()
                    {
                        live.pending_msg5 = Some((block.clone(), sender_endpoint));
                        self.counters.pending_msg5_stored =
                            self.counters.pending_msg5_stored.saturating_add(1);
                    }
                    return;
                };
                if entry.msg5_seen {
                    return;
                }
                let Some(charlie_key) = self.signers.get(&charlie_hash).cloned() else {
                    self.counters.refused_signer = self.counters.refused_signer.saturating_add(1);
                    return;
                };
                if matches!(
                    self.ingest_msg5(
                        service,
                        &entry,
                        &charlie_hash,
                        &charlie_key,
                        block,
                        sender_endpoint,
                        now_secs,
                    ),
                    Msg5Outcome::Accepted
                ) {
                    // Stock Alice cancels the five-second wait and sends
                    // Msg 6 as soon as an accepted Msg 5 arrives after
                    // Msg 4.
                    self.send_msg6_now(service, nonce, now_secs);
                }
            }
            (PeerTestRole::Alice, 7) => {
                // Msg 7 must match the Charlie the signed Msg 4 bound:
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
                // The Msg 7 outer Address block is Alice's actual source
                // endpoint as Charlie received Msg 6; it is authoritative
                // over the body when the body is copied signed data.
                let observed = address.unwrap_or_else(|| block.endpoint());
                if !endpoint_allowed_for_peer_test(
                    service,
                    entry.alice_endpoint.family(),
                    observed.ip(),
                ) {
                    self.counters.refused_observation_endpoint =
                        self.counters.refused_observation_endpoint.saturating_add(1);
                    tracing::info!(
                        transition = "three_party_peer_test_refused",
                        reason = "observation_endpoint",
                        role = "alice",
                        "the observed endpoint failed the local endpoint policy"
                    );
                    return;
                }
                match service.ingest_peer_test_block(
                    block,
                    &charlie_hash,
                    sender_endpoint,
                    &entry.bob_hash,
                    Some(&entry.alice_hash),
                    &charlie_key,
                    block.signature(),
                    Some(observed),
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
                        None,
                        now_secs,
                    )
                    .is_err()
                {
                    self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                    return;
                }
                self.answer_observation(service, bootstrap, &entry, sender_endpoint, now_secs);
            }
            _ => {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            }
        }
    }

    /// Feeds one Msg 5 to the runtime under the bound helper.
    #[allow(clippy::too_many_arguments)]
    fn ingest_msg5(
        &mut self,
        service: &Ssu2RuntimeService,
        entry: &LiveTest,
        charlie_hash: &[u8; 32],
        charlie_key: &SigningPublicKey,
        block: &PeerTestBlock,
        sender_endpoint: Ssu2Endpoint,
        now_secs: u64,
    ) -> Msg5Outcome {
        match service.ingest_peer_test_block(
            block,
            charlie_hash,
            sender_endpoint,
            &entry.bob_hash,
            Some(&entry.alice_hash),
            charlie_key,
            block.signature(),
            None,
            now_secs,
        ) {
            Ok(Some(outcome)) => {
                self.record_outcome(outcome);
                service.release_peer_test(entry.nonce);
                self.live.remove(&entry.nonce);
                Msg5Outcome::Terminal
            }
            Ok(None) => {
                if let Some(live) = self.live.get_mut(&entry.nonce) {
                    live.msg5_seen = true;
                    live.pending_msg5 = None;
                    live.msg6_due_ms = None;
                }
                Msg5Outcome::Accepted
            }
            Err(_) => {
                self.counters.refused_role = self.counters.refused_role.saturating_add(1);
                Msg5Outcome::Refused
            }
        }
    }

    /// Sends a fresh unsigned Msg 6 immediately after an accepted Msg 5.
    fn send_msg6_now(&mut self, service: &Ssu2RuntimeService, nonce: u32, now_secs: u64) -> bool {
        let Some(entry) = self.live.get(&nonce).cloned() else {
            return false;
        };
        if entry.msg6_sent {
            return false;
        }
        let Some((target, intro)) = entry.charlie_target else {
            return false;
        };
        let timestamp = now_secs.min(u64::from(u32::MAX)) as u32;
        let Some(block6) = build_block(6, None, nonce, timestamp, entry.alice_endpoint, Vec::new())
        else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return false;
        };
        if !self.send_msg6(service, target, &intro, block6) {
            return false;
        }
        if let Some(live) = self.live.get_mut(&nonce) {
            live.msg6_sent = true;
            live.msg6_due_ms = None;
            live.pending_msg5 = None;
        }
        true
    }

    /// Sends Msg 5 with Charlie's copied signed Msg 3 data on accepted Msg 2.
    #[allow(clippy::too_many_arguments)]
    fn send_msg5_answer(
        &mut self,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        alice_hash: &[u8; 32],
        alice_endpoint: Ssu2Endpoint,
        nonce: u32,
        timestamp: u32,
        signature: &[u8],
    ) -> bool {
        let Some(intro) =
            bootstrap.and_then(|store| validated_intro(store, alice_hash, alice_endpoint.family()))
        else {
            self.counters.refused_msg5_send = self.counters.refused_msg5_send.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "msg5_send",
                role = "charlie",
                "the out-of-session Msg 5 had no validated Alice introduction key"
            );
            return false;
        };
        let Some(block5) = build_block(
            5,
            None,
            nonce,
            timestamp,
            alice_endpoint,
            signature.to_vec(),
        ) else {
            self.counters.refused_msg5_send = self.counters.refused_msg5_send.saturating_add(1);
            return false;
        };
        let target = SocketAddr::new(alice_endpoint.ip(), alice_endpoint.port());
        if service
            .send_peer_test_out_of_session(target, &intro, block5)
            .is_err()
        {
            self.counters.refused_msg5_send = self.counters.refused_msg5_send.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "msg5_send",
                role = "charlie",
                "the out-of-session Msg 5 was refused and not sent"
            );
            return false;
        }
        true
    }

    /// Sends the fresh unsigned Msg 7 on an accepted Msg 6.
    ///
    /// The endpoint Charlie reports is the **datagram source**, never the
    /// endpoint Alice claimed: the whole point of the third party is that it
    /// says what it sees. Msg 7 is a fresh unsigned body sent to the observed
    /// source using Alice's validated introduction key.
    fn answer_observation(
        &mut self,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        entry: &LiveTest,
        observed: Ssu2Endpoint,
        now_secs: u64,
    ) {
        if !endpoint_allowed_for_peer_test(service, observed.family(), observed.ip()) {
            self.counters.refused_observation_endpoint =
                self.counters.refused_observation_endpoint.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "observation_endpoint",
                role = "charlie",
                "the observed endpoint failed the local endpoint policy"
            );
            return;
        }
        let Some(intro) = bootstrap
            .and_then(|store| validated_intro(store, &entry.alice_hash, observed.family()))
        else {
            self.counters.refused_observation_endpoint =
                self.counters.refused_observation_endpoint.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "observation_endpoint",
                role = "charlie",
                "the helper had no validated Alice introduction key for the observed endpoint"
            );
            return;
        };
        let target = SocketAddr::new(observed.ip(), observed.port());
        let timestamp = now_secs.min(u64::from(u32::MAX)) as u32;
        let Some(block7) = build_block(7, None, entry.nonce, timestamp, observed, Vec::new())
        else {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return;
        };
        if service
            .send_peer_test_out_of_session(target, &intro, block7)
            .is_err()
        {
            self.counters.refused_msg7_send = self.counters.refused_msg7_send.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "msg7_send",
                role = "charlie",
                "the out-of-session Msg 7 was refused and not sent"
            );
            return;
        }
        self.counters.answers = self.counters.answers.saturating_add(1);
        // Charlie's role ends here: Msg 5 went on the accepted Msg 2 and
        // Msg 7 is on the wire.
        service.release_peer_test(entry.nonce);
        self.live.remove(&entry.nonce);
    }

    /// Defers one Msg 4 until its named Charlie's validated record
    /// arrives.
    ///
    /// Returns `true` when the block was stored and the bounded lookup
    /// requested. A missing discovery handle is the existing counted
    /// refusal; a full queue or refused request is the typed capacity
    /// refusal. No raw value is logged.
    fn defer_charlie_msg4(
        &mut self,
        nonce: u32,
        charlie_hash: [u8; 32],
        block: &PeerTestBlock,
        sender_endpoint: Ssu2Endpoint,
        discovery: Option<&NetDbDiscoverySpine>,
        now_ms: u64,
    ) -> bool {
        let Some(discovery) = discovery else {
            self.counters.refused_charlie_record =
                self.counters.refused_charlie_record.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "no_charlie_record",
                role = "alice",
                "the peer test named a helper with no validated record"
            );
            return false;
        };
        let pending_full = !self.pending_charlie.contains_key(&nonce)
            && self.pending_charlie.len() >= THREE_PARTY_MAX_LIVE;
        if pending_full || !discovery.request_resolution(RouterHash::from_bytes(charlie_hash)) {
            self.counters.refused_charlie_lookup_capacity = self
                .counters
                .refused_charlie_lookup_capacity
                .saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "charlie_lookup_capacity",
                role = "alice",
                "the deferred helper lookup was refused by the bounded queue"
            );
            return false;
        }
        self.pending_charlie.insert(
            nonce,
            PendingCharlie {
                charlie_hash,
                block: block.clone(),
                sender_endpoint,
                deadline_ms: now_ms.saturating_add(PEER_TEST_TIMEOUT_MS),
            },
        );
        self.counters.deferred_charlie_lookups =
            self.counters.deferred_charlie_lookups.saturating_add(1);
        tracing::info!(
            transition = "three_party_peer_test_deferred",
            reason = "charlie_lookup",
            role = "alice",
            "the peer test deferred its relayed Msg 4 for the helper's record"
        );
        true
    }

    /// Completes one Msg 4 whose named Charlie's key is validated.
    ///
    /// Shared by the direct path and the deferred path. The signature is
    /// verified under the validated key and the helper's destination and
    /// eligibility are resolved before the runtime ingests the block. With a
    /// parked Msg 5, Msg 6 is sent immediately; otherwise the stock
    /// five-second delay is scheduled on the existing tick. Returns `true`
    /// when the Msg 4 was processed so a deferred lookup can retire.
    #[allow(clippy::too_many_arguments)]
    fn complete_msg4(
        &mut self,
        bundle: &RouterIdentityBundle,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        entry: LiveTest,
        sender_endpoint: Ssu2Endpoint,
        block: &PeerTestBlock,
        charlie_hash: [u8; 32],
        charlie_key: &SigningPublicKey,
        now_secs: u64,
        now_ms: u64,
    ) -> bool {
        let _ = bundle;
        if service
            .verify_peer_test_carrier(
                block,
                &entry.bob_hash,
                Some(&entry.alice_hash),
                charlie_key,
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
            return false;
        }
        // The endpoint under test is the declared endpoint signed in
        // Msg 4; a bare private, loopback or not-too-close claim is refused
        // while the router is in the public posture.
        if !endpoint_allowed_for_peer_test(
            service,
            entry.alice_endpoint.family(),
            block.endpoint().ip(),
        ) {
            self.counters.refused_observation_endpoint =
                self.counters.refused_observation_endpoint.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "observation_endpoint",
                role = "alice",
                "the signed endpoint under test failed the local endpoint policy"
            );
            return false;
        }
        // Messages 5-7 travel out of session and are addressed to
        // Charlie's validated published endpoint, never to an inferred one.
        let Some((target, intro)) = self.dialable_target(
            service,
            bootstrap,
            &charlie_hash,
            entry.alice_endpoint.family(),
            "alice",
        ) else {
            return false;
        };
        if service
            .ingest_peer_test_block(
                block,
                &entry.bob_hash,
                sender_endpoint,
                &entry.bob_hash,
                Some(&entry.alice_hash),
                charlie_key,
                block.signature(),
                None,
                now_secs,
            )
            .is_err()
        {
            self.counters.refused_role = self.counters.refused_role.saturating_add(1);
            return false;
        }
        if let Some(live) = self.live.get_mut(&entry.nonce) {
            live.charlie_hash = Some(charlie_hash);
            live.charlie_target = Some((target, intro));
        }
        if let Some(bootstrap) = bootstrap {
            self.register_signer(service, bootstrap, charlie_hash);
        }
        let pending = self
            .live
            .get(&entry.nonce)
            .and_then(|live| live.pending_msg5.clone());
        if let Some((pending_block, pending_endpoint)) = pending {
            if let Some(live) = self.live.get_mut(&entry.nonce) {
                live.pending_msg5 = None;
            }
            match self.ingest_msg5(
                service,
                &entry,
                &charlie_hash,
                charlie_key,
                &pending_block,
                pending_endpoint,
                now_secs,
            ) {
                Msg5Outcome::Accepted => {
                    self.send_msg6_now(service, entry.nonce, now_secs);
                }
                Msg5Outcome::Terminal => {}
                Msg5Outcome::Refused => {
                    // A refused parked answer is not corroboration: the
                    // stock five-second wait still applies once Msg 4
                    // exists.
                    if let Some(live) = self.live.get_mut(&entry.nonce)
                        && !live.msg6_sent
                    {
                        live.msg6_due_ms = Some(now_ms.saturating_add(THREE_PARTY_MSG6_DELAY_MS));
                    }
                }
            }
            return true;
        }
        if let Some(live) = self.live.get_mut(&entry.nonce) {
            live.msg6_due_ms = Some(now_ms.saturating_add(THREE_PARTY_MSG6_DELAY_MS));
        }
        true
    }

    /// Counts one typed target-selection refusal without naming a peer.
    fn dialable_target(
        &mut self,
        service: &Ssu2RuntimeService,
        bootstrap: Option<&Mutex<Bootstrap>>,
        peer_hash: &[u8; 32],
        family: AddressFamily,
        role: &'static str,
    ) -> Option<(SocketAddr, IntroKey)> {
        let resolved = resolve_target(service, bootstrap, peer_hash, family);
        if resolved.is_none() {
            self.counters.refused_charlie_target =
                self.counters.refused_charlie_target.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "no_dialable_target",
                role,
                "the peer test found no dialable SSU2 target for the bound family"
            );
        }
        resolved
    }

    /// Sends Msg 6 out of session and reports the runtime outcome.
    ///
    /// Only a runtime-accepted send is resolved; a refusal is counted with
    /// a stable reason and never reported as a completion. No raw value is
    /// logged.
    fn send_msg6(
        &mut self,
        service: &Ssu2RuntimeService,
        target: SocketAddr,
        intro: &IntroKey,
        block6: PeerTestBlock,
    ) -> bool {
        if service
            .send_peer_test_out_of_session(target, intro, block6)
            .is_err()
        {
            self.counters.refused_charlie_send =
                self.counters.refused_charlie_send.saturating_add(1);
            tracing::info!(
                transition = "three_party_peer_test_refused",
                reason = "charlie_send",
                role = "alice",
                "the out-of-session Msg 6 was refused and not sent"
            );
            return false;
        }
        tracing::info!(
            transition = "three_party_peer_test_resolved",
            reason = "charlie_record",
            role = "alice",
            "the accepted out-of-session Msg 6 completed the peer test"
        );
        true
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
        family: AddressFamily,
    ) -> Option<[u8; 32]> {
        for charlie in established_peers(service, local_hash) {
            if &charlie == alice_hash {
                continue;
            }
            if resolve_target(service, Some(bootstrap), &charlie, family).is_some() {
                return Some(charlie);
            }
            self.counters.refused_helper_ineligible =
                self.counters.refused_helper_ineligible.saturating_add(1);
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
/// record for a bound peer-test address family.
fn resolve_target(
    service: &Ssu2RuntimeService,
    bootstrap: Option<&Mutex<Bootstrap>>,
    peer_hash: &[u8; 32],
    family: AddressFamily,
) -> Option<(SocketAddr, IntroKey)> {
    // The runtime call happens before the NetDB lock: the runtime knows
    // nothing about the NetDB, and a lock held across it would make the two
    // orderings a deadlock waiting to happen.
    let local_ip = service.bound_peer_test_endpoint(family)?.ip();
    // The NetDB lock is held only for the lookup, never across a runtime
    // call.
    let bootstrap = bootstrap?.lock().ok()?;
    let record = bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?;
    // Stock helper eligibility: a known validated record at or above the
    // 0.9.62 peer-test version floor. Java picks a peer by B, version and
    // family; i2pd additionally requires reachability. i2pr keeps no public
    // routability predicate and applies its local endpoint posture below.
    if !tunnel_peer_eligibility(published_version_of(record)).is_eligible() {
        return None;
    }
    for address in record.router_info().addresses() {
        if address.transport_style() != "SSU2" {
            continue;
        }
        let Ok(parsed) = Ssu2RouterAddress::parse(address) else {
            continue;
        };
        if parsed.family() != Some(family) {
            continue;
        }
        if !parsed.capabilities().supports_peer_test() {
            continue;
        }
        let (Some(host), Some(port), Some(intro)) =
            (parsed.host(), parsed.port(), parsed.intro_key())
        else {
            continue;
        };
        if !peer_test_endpoint_allowed(local_ip, host) {
            continue;
        }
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

/// Whether an observed or claimed endpoint passes the local endpoint policy.
///
/// The public posture refuses private, loopback, unspecified, multicast and
/// too-close endpoints, matching Java's `isTooClose` without claiming a
/// public-routability predicate. A loopback or private bind is the explicit
/// local-lab posture and admits loopback/private observations so the
/// deterministic loopback lanes exercise the stock wire shape.
fn endpoint_allowed_for_peer_test(
    service: &Ssu2RuntimeService,
    family: AddressFamily,
    remote: IpAddr,
) -> bool {
    let Some(local) = service.bound_peer_test_endpoint(family) else {
        return false;
    };
    peer_test_endpoint_allowed(local.ip(), remote)
}

fn peer_test_endpoint_allowed(local: IpAddr, remote: IpAddr) -> bool {
    if remote.is_unspecified() || remote.is_multicast() || local.is_ipv4() != remote.is_ipv4() {
        return false;
    }
    if local_or_private_ip(local) {
        return true;
    }
    if local_or_private_ip(remote) {
        return false;
    }
    !too_close(local, remote)
}

fn local_or_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Java's `UDPTransport.isTooClose`: same first two IPv4 octets or same
/// first four IPv6 octets as the local address.
fn too_close(local: IpAddr, remote: IpAddr) -> bool {
    match (local, remote) {
        (IpAddr::V4(left), IpAddr::V4(right)) => left.octets()[..2] == right.octets()[..2],
        (IpAddr::V6(left), IpAddr::V6(right)) => left.octets()[..4] == right.octets()[..4],
        _ => false,
    }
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

/// Resolves one peer's introduction key from its validated record for a
/// bound peer-test address family. Used for the tester, who is not a helper
/// and therefore needs no B/version eligibility.
fn validated_intro(
    bootstrap: &Mutex<Bootstrap>,
    peer_hash: &[u8; 32],
    family: AddressFamily,
) -> Option<IntroKey> {
    let bootstrap = bootstrap.lock().ok()?;
    let record = bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?;
    for address in record.router_info().addresses() {
        if address.transport_style() != "SSU2" {
            continue;
        }
        let Ok(parsed) = Ssu2RouterAddress::parse(address) else {
            continue;
        };
        if parsed.family() != Some(family) {
            continue;
        }
        let Some(intro) = parsed.intro_key() else {
            continue;
        };
        return Some(IntroKey::new(*intro.as_bytes()));
    }
    None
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
    use i2pr_crypto::X25519PrivateKey;
    use i2pr_netdb::{LookupPolicy, RouterInfoStoreConfig, ValidatedRouterInfo, ValidationContext};
    use i2pr_proto::{Date, Mapping, RouterAddress};
    use i2pr_runtime::{
        ChildFailurePolicy, ChildScope, ProductionPeerTestError, Ssu2RuntimeConfig,
        Ssu2RuntimeLimits, Ssu2SocketConfig,
    };
    use rand_chacha::ChaCha8Rng;
    use rand_core::{OsRng, SeedableRng};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use crate::config::ReseedConfig;
    use crate::netdb_participation::{
        MAX_REQUESTED_RESOLUTIONS, RoutingTableConfig, RoutingTableConsumer, RoutingTableDriver,
    };

    const NOW_MS: u64 = 1_000;

    fn test_bundle() -> RouterIdentityBundle {
        RouterIdentityBundle::generate(&mut ChaCha8Rng::seed_from_u64(0x611))
            .expect("deterministic test identity")
    }

    fn test_endpoint() -> Ssu2Endpoint {
        Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 12_345).expect("endpoint")
    }

    fn test_block(nonce: u32, charlie_hash: [u8; 32]) -> PeerTestBlock {
        build_block(
            4,
            Some(charlie_hash),
            nonce,
            100,
            test_endpoint(),
            vec![1_u8; 64],
        )
        .expect("peer-test block")
    }

    fn test_service(bundle: &RouterIdentityBundle) -> Ssu2RuntimeService {
        let mut rng = ChaCha8Rng::seed_from_u64(0x612);
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport =
            i2pr_storage::Ssu2TransportIdentityMaterial::generate(hash, &mut rng).expect("keys");
        let identity = crate::router_i2np::generate_controlled_identity_with_keys(
            bundle,
            "127.0.0.1",
            34_567,
            &transport,
        )
        .expect("controlled identity");
        Ssu2RuntimeService::new(
            Ssu2RuntimeConfig {
                peer_test: true,
                ..Ssu2RuntimeConfig::default()
            },
            identity,
        )
        .expect("runtime service")
    }

    fn test_spine() -> NetDbDiscoverySpine {
        let local = test_bundle();
        let driver = RoutingTableDriver::new(
            RouterHash::from_bytes(*local.identity().hash().expect("hash").as_bytes()),
            Date::from_millis(NOW_MS),
            RoutingTableConfig::default(),
        );
        let table = std::sync::Arc::new(RoutingTableConsumer::new(driver, false));
        NetDbDiscoverySpine::new(table, LookupPolicy::default())
    }

    #[test]
    fn deferral_without_discovery_records_the_existing_refusal() {
        let mut driver = ThreePartyPeerTest::new(true);
        let charlie_hash = [0xAB; 32];
        let block = test_block(7, charlie_hash);
        assert!(
            !driver.defer_charlie_msg4(7, charlie_hash, &block, test_endpoint(), None, NOW_MS,)
        );
        let counters = driver.counters();
        assert_eq!(counters.refused_charlie_record, 1);
        assert_eq!(counters.deferred_charlie_lookups, 0);
        assert_eq!(counters.refused_charlie_lookup_capacity, 0);
        assert!(driver.pending_charlie.is_empty());
    }

    #[test]
    fn deferral_requests_one_lookup_and_updates_one_pending_block_per_nonce() {
        let mut driver = ThreePartyPeerTest::new(true);
        let spine = test_spine();
        let first = [0xAB; 32];
        let second = [0xCD; 32];
        let block = test_block(7, first);
        assert!(
            driver.defer_charlie_msg4(7, first, &block, test_endpoint(), Some(&spine), NOW_MS,)
        );
        assert_eq!(driver.pending_charlie.len(), 1);
        assert_eq!(driver.counters().deferred_charlie_lookups, 1);
        assert_eq!(
            spine.requested_resolutions(),
            vec![RouterHash::from_bytes(first)]
        );
        assert_eq!(spine.counters().requested_resolutions_queued, 1);
        assert_eq!(
            driver
                .pending_charlie
                .get(&7)
                .expect("pending entry")
                .deadline_ms,
            NOW_MS + PEER_TEST_TIMEOUT_MS
        );

        let updated = test_block(7, second);
        assert!(driver.defer_charlie_msg4(
            7,
            second,
            &updated,
            test_endpoint(),
            Some(&spine),
            NOW_MS + 500,
        ));
        assert_eq!(driver.pending_charlie.len(), 1);
        assert_eq!(driver.counters().deferred_charlie_lookups, 2);
        assert_eq!(
            driver
                .pending_charlie
                .get(&7)
                .expect("pending entry")
                .charlie_hash,
            second
        );
        assert_eq!(
            driver
                .pending_charlie
                .get(&7)
                .expect("pending entry")
                .deadline_ms,
            NOW_MS + 500 + PEER_TEST_TIMEOUT_MS
        );
    }

    #[test]
    fn deferral_with_a_full_queue_is_a_typed_capacity_refusal() {
        let mut driver = ThreePartyPeerTest::new(true);
        let spine = test_spine();
        let block = test_block(9, [0x99; 32]);
        for index in 0_u8..u8::try_from(THREE_PARTY_MAX_LIVE).expect("bound") {
            driver.pending_charlie.insert(
                u32::from(index) + 1,
                PendingCharlie {
                    charlie_hash: [index; 32],
                    block: block.clone(),
                    sender_endpoint: test_endpoint(),
                    deadline_ms: NOW_MS + PEER_TEST_TIMEOUT_MS,
                },
            );
        }
        assert!(!driver.defer_charlie_msg4(
            9,
            [0x99; 32],
            &block,
            test_endpoint(),
            Some(&spine),
            NOW_MS,
        ));
        assert_eq!(driver.counters().refused_charlie_lookup_capacity, 1);
        assert_eq!(driver.counters().deferred_charlie_lookups, 0);
        assert_eq!(driver.pending_charlie.len(), THREE_PARTY_MAX_LIVE);
        assert!(spine.requested_resolutions().is_empty());

        // The discovery spine's own bounded queue is also a capacity
        // refusal, and it is counted by the driver.
        let mut driver = ThreePartyPeerTest::new(true);
        let spine = test_spine();
        for index in 0_u8..u8::try_from(MAX_REQUESTED_RESOLUTIONS).expect("bound") {
            let mut bytes = [0_u8; 32];
            bytes[0] = index + 1;
            assert!(spine.request_resolution(RouterHash::from_bytes(bytes)));
        }
        assert!(!driver.defer_charlie_msg4(
            10,
            [0x9A; 32],
            &block,
            test_endpoint(),
            Some(&spine),
            NOW_MS,
        ));
        assert_eq!(driver.counters().refused_charlie_lookup_capacity, 1);
        assert_eq!(driver.counters().deferred_charlie_lookups, 0);
        assert!(driver.pending_charlie.is_empty());
        assert_eq!(spine.counters().requested_resolutions_refused_bound, 1);
    }

    #[test]
    fn a_pending_entry_times_out_on_the_driver_clock() {
        let mut driver = ThreePartyPeerTest::new(true);
        let bundle = test_bundle();
        let spine = test_spine();
        let block = test_block(7, [0xAB; 32]);
        assert!(driver.defer_charlie_msg4(
            7,
            [0xAB; 32],
            &block,
            test_endpoint(),
            Some(&spine),
            NOW_MS,
        ));
        let service = test_service(&bundle);
        driver.process_pending_charlie(&bundle, &service, None, 2, NOW_MS + PEER_TEST_TIMEOUT_MS);
        let counters = driver.counters();
        assert_eq!(counters.refused_charlie_lookup_timeout, 1);
        assert_eq!(counters.completed_charlie_lookups, 0);
        assert!(driver.pending_charlie.is_empty());
        driver.publish_counters();
        let cell = driver.counters_cell();
        let snapshot = cell.lock().expect("counters cell");
        assert_eq!(*snapshot, counters);
    }

    #[test]
    fn the_driver_debug_reports_pending_length_without_raw_peer_values() {
        let mut driver = ThreePartyPeerTest::new(true);
        let spine = test_spine();
        let charlie_hash = [0xAB; 32];
        let block = test_block(7, charlie_hash);
        assert!(driver.defer_charlie_msg4(
            7,
            charlie_hash,
            &block,
            test_endpoint(),
            Some(&spine),
            NOW_MS,
        ));
        let rendered = format!("{:?}", driver);
        assert!(rendered.contains("pending_charlie: 1"));
        assert!(!rendered.contains(&format!("{:?}", charlie_hash)));
        assert!(!rendered.contains("12345"));
    }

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

    fn test_bundle_with_seed(seed: u64) -> RouterIdentityBundle {
        RouterIdentityBundle::generate(&mut ChaCha8Rng::seed_from_u64(seed))
            .expect("deterministic test identity")
    }

    fn wall_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(1_700_000_000)
    }

    fn wall_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_millis() as u64)
            .unwrap_or(1_700_000_000_000)
    }

    fn i2p_b64_encode(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
        let mut output = String::new();
        for chunk in bytes.chunks(3) {
            let mut n: u32 = 0;
            for byte in chunk {
                n = (n << 8) | u32::from(*byte);
            }
            n <<= 8 * (3 - chunk.len());
            let digits = match chunk.len() {
                1 => 2,
                2 => 3,
                _ => 4,
            };
            for index in 0..digits {
                output.push(ALPHABET[((n >> (18 - 6 * index)) & 0x3f) as usize] as char);
            }
            for _ in digits..4 {
                output.push('=');
            }
        }
        output
    }

    fn ssu2_address(host: &str, port: u16, static_b64: &str, intro_b64: &str) -> RouterAddress {
        router_address(
            "SSU2",
            &[
                ("host", host),
                ("port", &port.to_string()),
                ("v", "2"),
                ("s", static_b64),
                ("i", intro_b64),
                ("caps", "B"),
            ],
        )
    }

    fn router_address(style: &str, entries: &[(&str, &str)]) -> RouterAddress {
        let options = Mapping::from_entries(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect(),
        )
        .expect("options");
        RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            style.to_string(),
            options,
        )
        .expect("address")
    }

    fn validated_record(
        bundle: &RouterIdentityBundle,
        addresses: Vec<RouterAddress>,
    ) -> ValidatedRouterInfo {
        let now_ms = wall_ms();
        let info = bundle
            .sign_router_info(
                Date::from_millis(now_ms),
                addresses,
                Vec::new(),
                Mapping::from_entries(vec![("router.version".to_string(), "0.9.62".to_string())])
                    .expect("options"),
            )
            .expect("sign router info");
        ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(now_ms)),
        )
        .expect("validated record")
    }

    fn ssu2_record(
        bundle: &RouterIdentityBundle,
        endpoints: &[(&str, u16)],
    ) -> ValidatedRouterInfo {
        let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static key");
        let static_b64 = i2p_b64_encode(&static_key.public_bytes());
        let intro_b64 = i2p_b64_encode(&[0x5A_u8; 32]);
        let addresses = endpoints
            .iter()
            .map(|(host, port)| ssu2_address(host, *port, &static_b64, &intro_b64))
            .collect();
        validated_record(bundle, addresses)
    }

    fn test_bootstrap(records: Vec<ValidatedRouterInfo>) -> Mutex<Bootstrap> {
        let mut bootstrap = Bootstrap::new(
            RouterInfoStoreConfig::default(),
            ReseedConfig {
                enabled: false,
                max_sources: 0,
                max_su3_bytes: 0,
                sources: Vec::new(),
            },
        );
        for record in records {
            bootstrap.store_mut().insert(record);
        }
        Mutex::new(bootstrap)
    }

    async fn start_bound_service(
        bundle: &RouterIdentityBundle,
        ipv4: Option<SocketAddr>,
        ipv6: Option<SocketAddr>,
        limits: Ssu2RuntimeLimits,
    ) -> (Ssu2RuntimeService, ChildScope) {
        let mut rng = ChaCha8Rng::seed_from_u64(0x612);
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport =
            i2pr_storage::Ssu2TransportIdentityMaterial::generate(hash, &mut rng).expect("keys");
        let identity = crate::router_i2np::generate_controlled_identity_with_keys(
            bundle,
            "127.0.0.1",
            34_567,
            &transport,
        )
        .expect("controlled identity");
        let service = Ssu2RuntimeService::new(
            Ssu2RuntimeConfig {
                peer_test: true,
                limits,
                ..Ssu2RuntimeConfig::default()
            },
            identity,
        )
        .expect("runtime service");
        let token = CancellationToken::new();
        let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
        service
            .start(&scope, Ssu2SocketConfig { ipv4, ipv6 })
            .await
            .expect("bind");
        (service, scope)
    }

    async fn shutdown_bound_service(service: Ssu2RuntimeService, scope: ChildScope) {
        service.shutdown();
        let report = scope.shutdown().await;
        assert!(report.joined() >= 1, "loop task joined");
    }

    #[tokio::test]
    async fn resolve_target_selects_the_bound_family_from_mixed_addresses() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x617);
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();

        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (v4_service, v4_scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let v4_record = ssu2_record(&charlie, &[("::1", 43_002), ("127.0.0.1", 43_001)]);
        let v4_bootstrap = test_bootstrap(vec![v4_record]);
        let (target, intro) = resolve_target(
            &v4_service,
            Some(&v4_bootstrap),
            &charlie_hash,
            AddressFamily::Ipv4,
        )
        .expect("v4 target");
        assert_eq!(target, "127.0.0.1:43001".parse().expect("v4 endpoint"));
        assert_eq!(*intro.as_bytes(), [0x5A_u8; 32]);
        shutdown_bound_service(v4_service, v4_scope).await;

        let bind: SocketAddr = "[::1]:0".parse().expect("v6 bind");
        let (v6_service, v6_scope) =
            start_bound_service(&alice, None, Some(bind), Ssu2RuntimeLimits::default()).await;
        let v6_record = ssu2_record(&charlie, &[("127.0.0.1", 43_001), ("::1", 43_002)]);
        let v6_bootstrap = test_bootstrap(vec![v6_record]);
        let (target, intro) = resolve_target(
            &v6_service,
            Some(&v6_bootstrap),
            &charlie_hash,
            AddressFamily::Ipv6,
        )
        .expect("v6 target");
        assert_eq!(target, "[::1]:43002".parse().expect("v6 endpoint"));
        assert_eq!(*intro.as_bytes(), [0x5A_u8; 32]);
        shutdown_bound_service(v6_service, v6_scope).await;
    }

    #[tokio::test]
    async fn dialable_target_counts_every_missing_target() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x618);
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let mut driver = ThreePartyPeerTest::new(true);
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("::1", 43_002)])]);
        assert!(
            driver
                .dialable_target(
                    &service,
                    Some(&bootstrap),
                    &charlie_hash,
                    AddressFamily::Ipv4,
                    "alice",
                )
                .is_none()
        );
        assert_eq!(driver.counters().refused_charlie_target, 1);
        // The IPv6 family is not bound on this service, so even the matching
        // record cannot produce a target.
        assert!(
            driver
                .dialable_target(
                    &service,
                    Some(&bootstrap),
                    &charlie_hash,
                    AddressFamily::Ipv6,
                    "alice",
                )
                .is_none()
        );
        assert_eq!(driver.counters().refused_charlie_target, 2);
        // A missing record is the same counted target refusal.
        let empty = test_bootstrap(Vec::new());
        assert!(
            driver
                .dialable_target(
                    &service,
                    Some(&empty),
                    &charlie_hash,
                    AddressFamily::Ipv4,
                    "alice",
                )
                .is_none()
        );
        assert_eq!(driver.counters().refused_charlie_target, 3);
        shutdown_bound_service(service, scope).await;
    }

    #[tokio::test]
    async fn dialable_target_refuses_unusable_records() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x619);
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let mut driver = ThreePartyPeerTest::new(true);
        let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static key");
        let static_b64 = i2p_b64_encode(&static_key.public_bytes());
        let cases = [
            // No SSU2 address at all.
            vec![router_address(
                "NTCP2",
                &[("host", "127.0.0.1"), ("port", "43001"), ("v", "2")],
            )],
            // An SSU2 address without an introduction key.
            vec![router_address(
                "SSU2",
                &[
                    ("host", "127.0.0.1"),
                    ("port", "43001"),
                    ("v", "2"),
                    ("s", static_b64.as_str()),
                ],
            )],
            // An SSU2 address the strict parser refuses.
            vec![router_address(
                "SSU2",
                &[("host", "127.0.0.1"), ("port", "43001"), ("v", "2")],
            )],
        ];
        for (index, addresses) in cases.into_iter().enumerate() {
            let bootstrap = test_bootstrap(vec![validated_record(&charlie, addresses)]);
            assert!(
                driver
                    .dialable_target(
                        &service,
                        Some(&bootstrap),
                        &charlie_hash,
                        AddressFamily::Ipv4,
                        "alice",
                    )
                    .is_none(),
                "case {index} must not resolve"
            );
            assert_eq!(
                driver.counters().refused_charlie_target,
                u64::try_from(index + 1).expect("count")
            );
        }
        shutdown_bound_service(service, scope).await;
    }

    #[test]
    fn msg6_refusal_is_counted_and_not_a_completion() {
        let bundle = test_bundle();
        let service = test_service(&bundle);
        service.shutdown();
        let mut driver = ThreePartyPeerTest::new(true);
        let target: SocketAddr = "127.0.0.1:43001".parse().expect("v4 target");
        let intro = IntroKey::new([0x77; 32]);
        let block6 =
            build_block(6, None, 7, 100, test_endpoint(), vec![0xCD; 64]).expect("peer-test block");
        assert!(!driver.send_msg6(&service, target, &intro, block6));
        let counters = driver.counters();
        assert_eq!(counters.refused_charlie_send, 1);
        assert_eq!(counters.completed_charlie_lookups, 0);
        assert_eq!(counters.confirmed, 0);
        assert_eq!(counters.refused_charlie_target, 0);
        assert_eq!(counters.refused_charlie_record, 0);
    }

    #[tokio::test]
    async fn refused_delayed_msg6_send_is_counted_and_never_confirmed() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x61A);
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let bob_hash = [0x0B_u8; 32];
        let nonce = 7_u32;
        let now_secs = wall_secs();
        let timestamp = u32::try_from(now_secs).expect("timestamp");
        let limits = Ssu2RuntimeLimits {
            max_outbound_bytes: 1,
            ..Ssu2RuntimeLimits::default()
        };
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) = start_bound_service(&alice, Some(bind), None, limits).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        service
            .start_peer_test(
                nonce,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            )
            .expect("start peer test");
        let signature = sign(
            &charlie,
            4,
            &bob_hash,
            Some(&alice_hash),
            nonce,
            timestamp,
            alice_endpoint,
        )
        .expect("sign msg 4");
        let block4 = build_block(
            4,
            Some(charlie_hash),
            nonce,
            timestamp,
            alice_endpoint,
            signature,
        )
        .expect("msg 4 block");
        let mut driver = ThreePartyPeerTest::new(true);
        driver.live.insert(
            nonce,
            LiveTest {
                role: PeerTestRole::Alice,
                nonce,
                alice_hash,
                bob_hash,
                charlie_hash: None,
                alice_endpoint,
                charlie_target: None,
                pending_msg5: None,
                msg6_due_ms: None,
                msg6_sent: false,
                msg5_seen: false,
            },
        );
        driver.pending_charlie.insert(
            nonce,
            PendingCharlie {
                charlie_hash,
                block: block4.clone(),
                sender_endpoint: test_endpoint(),
                deadline_ms: NOW_MS + PEER_TEST_TIMEOUT_MS,
            },
        );
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_001)])]);
        driver.process_pending_charlie(&alice, &service, Some(&bootstrap), now_secs, NOW_MS);
        let counters = driver.counters();
        assert!(driver.pending_charlie.is_empty());
        assert_eq!(counters.completed_charlie_lookups, 1);
        assert_eq!(
            counters.refused_charlie_send, 0,
            "Msg 6 waits for the stock delay"
        );
        assert_eq!(counters.delayed_msg6_sends, 0);
        assert_eq!(counters.confirmed, 0);
        // The stock five-second delay elapses on the existing tick: the
        // fresh unsigned Msg 6 is attempted once and its refused staging is
        // counted without resolving.
        driver.process_pending_charlie(
            &alice,
            &service,
            Some(&bootstrap),
            now_secs,
            NOW_MS + THREE_PARTY_MSG6_DELAY_MS,
        );
        let counters = driver.counters();
        assert_eq!(counters.refused_charlie_send, 1);
        assert_eq!(counters.delayed_msg6_sends, 0);
        assert_eq!(counters.completed_charlie_lookups, 1);
        assert_eq!(counters.refused_charlie_target, 0);
        assert_eq!(counters.refused_charlie_signature, 0);
        assert_eq!(counters.refused_role, 0);
        assert_eq!(counters.confirmed, 0);
        let snapshot = service.snapshot();
        assert_eq!(snapshot.staging_drops, 1);
        assert_eq!(snapshot.datagrams_sent, 0);
        shutdown_bound_service(service, scope).await;
    }

    fn ssu2_address_options(
        host: &str,
        port: u16,
        static_b64: &str,
        intro_b64: &str,
        caps: Option<&str>,
    ) -> RouterAddress {
        let port = port.to_string();
        let mut entries: Vec<(&str, &str)> = vec![
            ("host", host),
            ("port", &port),
            ("v", "2"),
            ("s", static_b64),
            ("i", intro_b64),
        ];
        if let Some(caps) = caps {
            entries.push(("caps", caps));
        }
        router_address("SSU2", &entries)
    }

    fn make_ssu2_record(
        bundle: &RouterIdentityBundle,
        host: &str,
        port: u16,
        caps: Option<&str>,
        version: Option<&str>,
    ) -> ValidatedRouterInfo {
        let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static key");
        let static_b64 = i2p_b64_encode(&static_key.public_bytes());
        let intro_b64 = i2p_b64_encode(&[0x5A_u8; 32]);
        let address = ssu2_address_options(host, port, &static_b64, &intro_b64, caps);
        let now_ms = wall_ms();
        let options = match version {
            Some(version) => {
                Mapping::from_entries(vec![("router.version".to_string(), version.to_string())])
                    .expect("options")
            }
            None => Mapping::from_entries(Vec::<(String, String)>::new()).expect("options"),
        };
        let info = bundle
            .sign_router_info(
                Date::from_millis(now_ms),
                vec![address],
                Vec::new(),
                options,
            )
            .expect("sign router info");
        ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(now_ms)),
        )
        .expect("validated record")
    }

    fn charlie_signed_data(
        charlie: &RouterIdentityBundle,
        bob_hash: &[u8; 32],
        alice_hash: &[u8; 32],
        nonce: u32,
        timestamp: u32,
        endpoint: Ssu2Endpoint,
    ) -> Vec<u8> {
        sign(
            charlie,
            3,
            bob_hash,
            Some(alice_hash),
            nonce,
            timestamp,
            endpoint,
        )
        .expect("charlie signature")
    }

    fn insert_alice_live(
        driver: &mut ThreePartyPeerTest,
        nonce: u32,
        alice_hash: [u8; 32],
        bob_hash: [u8; 32],
        alice_endpoint: Ssu2Endpoint,
    ) {
        driver.live.insert(
            nonce,
            LiveTest {
                role: PeerTestRole::Alice,
                nonce,
                alice_hash,
                bob_hash,
                charlie_hash: None,
                alice_endpoint,
                charlie_target: None,
                pending_msg5: None,
                msg6_due_ms: None,
                msg6_sent: false,
                msg5_seen: false,
            },
        );
    }

    fn msg4_from_charlie(
        charlie: &RouterIdentityBundle,
        charlie_hash: [u8; 32],
        bob_hash: &[u8; 32],
        alice_hash: &[u8; 32],
        nonce: u32,
        timestamp: u32,
        endpoint: Ssu2Endpoint,
    ) -> PeerTestBlock {
        let signature =
            charlie_signed_data(charlie, bob_hash, alice_hash, nonce, timestamp, endpoint);
        build_block(4, Some(charlie_hash), nonce, timestamp, endpoint, signature).expect("msg4")
    }

    fn msg5_from_charlie(
        _charlie: &RouterIdentityBundle,
        _bob_hash: &[u8; 32],
        _alice_hash: &[u8; 32],
        nonce: u32,
        timestamp: u32,
        endpoint: Ssu2Endpoint,
        signature: Vec<u8>,
    ) -> PeerTestBlock {
        build_block(5, None, nonce, timestamp, endpoint, signature).expect("msg5")
    }

    fn unsigned_msg7(nonce: u32, timestamp: u32, endpoint: Ssu2Endpoint) -> PeerTestBlock {
        build_block(7, None, nonce, timestamp, endpoint, Vec::new()).expect("msg7")
    }

    #[tokio::test]
    async fn pending_msg5_before_msg4_is_stored_once_and_sends_msg6_immediately() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x71B);
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bob_hash = [0x0B_u8; 32];
        let nonce = 0x613_0101;
        let timestamp = 1_700_000_000;
        let now_secs = u64::from(timestamp);
        let source: SocketAddr = "127.0.0.1:43011".parse().expect("charlie source");
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        service
            .start_peer_test(
                nonce,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            )
            .expect("start alice");
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_011)])]);
        let charlie_key = validated_signer(&bootstrap, &charlie_hash).expect("charlie key");
        let mut driver = ThreePartyPeerTest::new(true);
        driver.register_signer(&service, &bootstrap, charlie_hash);
        insert_alice_live(&mut driver, nonce, alice_hash, bob_hash, alice_endpoint);
        let signature = charlie_signed_data(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let first = msg5_from_charlie(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
            signature.clone(),
        );
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            None,
            &first,
            now_secs,
        );
        assert_eq!(driver.counters().pending_msg5_stored, 1);
        assert_eq!(
            driver
                .live
                .get(&nonce)
                .and_then(|live| live.pending_msg5.as_ref())
                .map(|(block, _)| block.timestamp()),
            Some(timestamp)
        );
        // A duplicate before Msg 4 is ignored without replacing the one
        // bounded entry.
        let duplicate = msg5_from_charlie(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp + 1,
            alice_endpoint,
            signature,
        );
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            None,
            &duplicate,
            u64::from(timestamp + 1),
        );
        assert_eq!(driver.counters().pending_msg5_stored, 1);
        assert_eq!(
            driver
                .live
                .get(&nonce)
                .and_then(|live| live.pending_msg5.as_ref())
                .map(|(block, _)| block.timestamp()),
            Some(timestamp)
        );
        let entry = driver.live.get(&nonce).cloned().expect("alice live");
        let block4 = msg4_from_charlie(
            &charlie,
            charlie_hash,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let bob_endpoint =
            Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 43_012).expect("bob endpoint");
        assert!(driver.complete_msg4(
            &alice,
            &service,
            Some(&bootstrap),
            entry,
            bob_endpoint,
            &block4,
            charlie_hash,
            &charlie_key,
            now_secs,
            NOW_MS,
        ));
        let live = driver.live.get(&nonce).expect("alice still live");
        assert!(live.msg6_sent, "an accepted parked Msg 5 sends Msg 6 now");
        assert!(live.msg5_seen);
        assert!(live.pending_msg5.is_none());
        assert_eq!(driver.counters().delayed_msg6_sends, 0);
        assert_eq!(driver.counters().refused_charlie_send, 0);
        // A Msg 5 after the accepted Msg 6 is discarded unread.
        let late_signature = charlie_signed_data(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let late = msg5_from_charlie(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
            late_signature,
        );
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            None,
            &late,
            now_secs,
        );
        assert_eq!(driver.counters().ignored_msg5_after_msg6, 1);
        assert_eq!(driver.counters().confirmed, 0);
        shutdown_bound_service(service, scope).await;
    }

    #[tokio::test]
    async fn accepted_msg4_without_msg5_waits_then_sends_and_unsigned_msg7_is_ambiguous() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x71C);
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bob_hash = [0x0C_u8; 32];
        let nonce = 0x613_0102;
        let timestamp = 1_700_000_100;
        let now_secs = u64::from(timestamp);
        let source: SocketAddr = "127.0.0.1:43013".parse().expect("charlie source");
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        service
            .start_peer_test(
                nonce,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            )
            .expect("start alice");
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_013)])]);
        let charlie_key = validated_signer(&bootstrap, &charlie_hash).expect("charlie key");
        let mut driver = ThreePartyPeerTest::new(true);
        driver.register_signer(&service, &bootstrap, charlie_hash);
        insert_alice_live(&mut driver, nonce, alice_hash, bob_hash, alice_endpoint);
        let entry = driver.live.get(&nonce).cloned().expect("alice live");
        let block4 = msg4_from_charlie(
            &charlie,
            charlie_hash,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let bob_endpoint =
            Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 43_014).expect("bob endpoint");
        assert!(driver.complete_msg4(
            &alice,
            &service,
            Some(&bootstrap),
            entry,
            bob_endpoint,
            &block4,
            charlie_hash,
            &charlie_key,
            now_secs,
            NOW_MS,
        ));
        assert_eq!(
            driver.live.get(&nonce).and_then(|live| live.msg6_due_ms),
            Some(NOW_MS + THREE_PARTY_MSG6_DELAY_MS)
        );
        assert!(!driver.live.get(&nonce).expect("live").msg6_sent);
        driver.process_delayed_msg6(&service, now_secs, NOW_MS + THREE_PARTY_MSG6_DELAY_MS - 1);
        assert!(!driver.live.get(&nonce).expect("live").msg6_sent);
        driver.process_delayed_msg6(&service, now_secs, NOW_MS + THREE_PARTY_MSG6_DELAY_MS);
        assert!(driver.live.get(&nonce).expect("live").msg6_sent);
        assert_eq!(driver.counters().delayed_msg6_sends, 1);
        assert_eq!(driver.counters().confirmed, 0);
        // Msg 7 after Msg 6 with no Msg 5: the stock 4 y, 5 n, 7 y row is
        // conservatively Inconclusive and never grants R.
        let msg7 = unsigned_msg7(nonce, timestamp, alice_endpoint);
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            Some(alice_endpoint),
            &msg7,
            now_secs,
        );
        let counters = driver.counters();
        assert_eq!(counters.inconclusive, 1);
        assert_eq!(counters.confirmed, 0);
        assert!(driver.live.is_empty());
        shutdown_bound_service(service, scope).await;
    }

    #[tokio::test]
    async fn msg7_before_msg6_is_refused_and_endpoint_mismatch_is_contradicted() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x71D);
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bob_hash = [0x0D_u8; 32];
        let nonce = 0x613_0103;
        let timestamp = 1_700_000_200;
        let now_secs = u64::from(timestamp);
        let source: SocketAddr = "127.0.0.1:43015".parse().expect("charlie source");
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        service
            .start_peer_test(
                nonce,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            )
            .expect("start alice");
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_015)])]);
        let charlie_key = validated_signer(&bootstrap, &charlie_hash).expect("charlie key");
        let mut driver = ThreePartyPeerTest::new(true);
        driver.register_signer(&service, &bootstrap, charlie_hash);
        insert_alice_live(&mut driver, nonce, alice_hash, bob_hash, alice_endpoint);
        let entry = driver.live.get(&nonce).cloned().expect("alice live");
        let block4 = msg4_from_charlie(
            &charlie,
            charlie_hash,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let bob_endpoint =
            Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 43_016).expect("bob endpoint");
        assert!(driver.complete_msg4(
            &alice,
            &service,
            Some(&bootstrap),
            entry,
            bob_endpoint,
            &block4,
            charlie_hash,
            &charlie_key,
            now_secs,
            NOW_MS,
        ));
        let before_send = unsigned_msg7(nonce, timestamp, alice_endpoint);
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            Some(alice_endpoint),
            &before_send,
            now_secs,
        );
        assert_eq!(driver.counters().refused_role, 1);
        assert_eq!(driver.counters().confirmed, 0);
        assert!(driver.live.contains_key(&nonce));
        driver.process_delayed_msg6(&service, now_secs, NOW_MS + THREE_PARTY_MSG6_DELAY_MS);
        assert!(driver.live.get(&nonce).expect("live").msg6_sent);
        let actual = Ssu2Endpoint::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            if alice_endpoint.port() == u16::MAX {
                1
            } else {
                alice_endpoint.port() + 1
            },
        )
        .expect("actual endpoint");
        let mismatch = unsigned_msg7(nonce, timestamp, alice_endpoint);
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            Some(actual),
            &mismatch,
            now_secs,
        );
        let counters = driver.counters();
        assert_eq!(counters.contradicted, 1);
        assert_eq!(counters.confirmed, 0);
        assert!(driver.live.is_empty());
        shutdown_bound_service(service, scope).await;
    }

    #[tokio::test]
    async fn refused_parked_msg5_still_schedules_the_stock_delay() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x71E);
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bob_hash = [0x0E_u8; 32];
        let nonce = 0x613_0104;
        let timestamp = 1_700_000_300;
        let now_secs = u64::from(timestamp);
        let source: SocketAddr = "127.0.0.1:43017".parse().expect("charlie source");
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        service
            .start_peer_test(
                nonce,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            )
            .expect("start alice");
        let bootstrap = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_017)])]);
        let charlie_key = validated_signer(&bootstrap, &charlie_hash).expect("charlie key");
        let mut driver = ThreePartyPeerTest::new(true);
        driver.register_signer(&service, &bootstrap, charlie_hash);
        insert_alice_live(&mut driver, nonce, alice_hash, bob_hash, alice_endpoint);
        let bad = msg5_from_charlie(
            &charlie,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
            vec![0xAA_u8; 64],
        );
        driver.on_out_of_session_block(
            &alice,
            &service,
            Some(&bootstrap),
            source,
            None,
            &bad,
            now_secs,
        );
        assert_eq!(driver.counters().pending_msg5_stored, 1);
        let entry = driver.live.get(&nonce).cloned().expect("alice live");
        let block4 = msg4_from_charlie(
            &charlie,
            charlie_hash,
            &bob_hash,
            &alice_hash,
            nonce,
            timestamp,
            alice_endpoint,
        );
        let bob_endpoint =
            Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 43_018).expect("bob endpoint");
        assert!(driver.complete_msg4(
            &alice,
            &service,
            Some(&bootstrap),
            entry,
            bob_endpoint,
            &block4,
            charlie_hash,
            &charlie_key,
            now_secs,
            NOW_MS,
        ));
        let live = driver.live.get(&nonce).expect("alice live");
        assert!(live.pending_msg5.is_none());
        assert_eq!(live.msg6_due_ms, Some(NOW_MS + THREE_PARTY_MSG6_DELAY_MS));
        assert!(!live.msg6_sent);
        assert_eq!(driver.counters().refused_role, 1);
        driver.process_delayed_msg6(&service, now_secs, NOW_MS + THREE_PARTY_MSG6_DELAY_MS);
        assert!(driver.live.get(&nonce).expect("live").msg6_sent);
        assert_eq!(driver.counters().delayed_msg6_sends, 1);
        assert_eq!(driver.counters().confirmed, 0);
        shutdown_bound_service(service, scope).await;
    }

    #[tokio::test]
    async fn helper_eligibility_checks_b_version_family_and_endpoint_posture() {
        let alice = test_bundle();
        let charlie = test_bundle_with_seed(0x71F);
        let charlie_hash = *charlie.identity().hash().expect("charlie hash").as_bytes();
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let valid = test_bootstrap(vec![ssu2_record(&charlie, &[("127.0.0.1", 43_001)])]);
        assert!(
            resolve_target(&service, Some(&valid), &charlie_hash, AddressFamily::Ipv4).is_some()
        );
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(vec![make_ssu2_record(
                    &charlie,
                    "127.0.0.1",
                    43_001,
                    None,
                    Some("0.9.62"),
                )])),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_none(),
            "a helper without B is refused"
        );
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(vec![make_ssu2_record(
                    &charlie,
                    "127.0.0.1",
                    43_001,
                    Some("B"),
                    Some("0.9.61"),
                )])),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_none(),
            "a helper below 0.9.62 is refused"
        );
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(vec![make_ssu2_record(
                    &charlie,
                    "127.0.0.1",
                    43_001,
                    Some("B"),
                    None,
                )])),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_none(),
            "a helper without a version is refused"
        );
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(vec![ssu2_record(
                    &charlie,
                    &[("::1", 43_001)]
                )])),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_none(),
            "a helper without the bound family is refused"
        );
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(Vec::new())),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_none(),
            "a helper without a validated record is refused"
        );
        // Java's pickTestPeer does not test public routability and i2pr
        // keeps no i2pd-only IsReachableSSU gate: a known B/version/family
        // public helper resolves without a separate reachability bit.
        assert!(
            resolve_target(
                &service,
                Some(&test_bootstrap(vec![make_ssu2_record(
                    &charlie,
                    "198.51.100.20",
                    43_001,
                    Some("B"),
                    Some("0.9.62"),
                )])),
                &charlie_hash,
                AddressFamily::Ipv4
            )
            .is_some()
        );
        let public = |last: u8| IpAddr::V4(Ipv4Addr::new(203, 0, 113, last));
        assert!(!peer_test_endpoint_allowed(
            public(10),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 20))
        ));
        assert!(peer_test_endpoint_allowed(
            public(10),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 20))
        ));
        assert!(!peer_test_endpoint_allowed(
            public(10),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 20))
        ));
        assert!(peer_test_endpoint_allowed(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            public(20)
        ));
        assert!(!peer_test_endpoint_allowed(
            public(10),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        ));
        assert!(peer_test_endpoint_allowed(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        ));
        assert!(!peer_test_endpoint_allowed(
            public(10),
            "2001:db8::1".parse().expect("v6")
        ));
        assert!(!peer_test_endpoint_allowed(
            "2001:db8:1:2::1".parse().expect("v6"),
            "2001:db8:1:3::2".parse().expect("v6"),
        ));
        assert!(peer_test_endpoint_allowed(
            "2001:db8:1:2::1".parse().expect("v6"),
            "2001:db9::2".parse().expect("v6"),
        ));
        shutdown_bound_service(service, scope).await;
    }

    #[test]
    fn no_third_peer_refusal_is_typed_and_counted() {
        let alice = test_bundle();
        let service = test_service(&alice);
        let source: SocketAddr = "127.0.0.1:43019".parse().expect("bob source");
        let nonce = 0x613_0105;
        let timestamp = 1_700_000_400;
        let now_secs = u64::from(timestamp);
        let block1 =
            build_block(1, None, nonce, timestamp, test_endpoint(), vec![1_u8; 64]).expect("msg1");
        let mut driver = ThreePartyPeerTest::new(true);
        let empty = test_bootstrap(Vec::new());
        driver.on_in_session_block(
            &alice,
            &service,
            Some(&empty),
            None,
            [0x11_u8; 32],
            source,
            &block1,
            now_secs,
            NOW_MS,
        );
        assert_eq!(driver.counters().refused_no_third_peer, 1);
        assert_eq!(driver.counters().refused_no_bound_endpoint, 0);
        driver.on_in_session_block(
            &alice,
            &service,
            None,
            None,
            [0x11_u8; 32],
            source,
            &block1,
            now_secs,
            NOW_MS,
        );
        assert_eq!(driver.counters().refused_no_third_peer, 2);
        assert_eq!(driver.counters().relays, 0);
    }

    #[tokio::test]
    async fn cancelled_drive_starts_nothing_and_shutdown_never_starts() {
        let alice = test_bundle();
        let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
        let bob_hash = [0x0F_u8; 32];
        let bind: SocketAddr = "127.0.0.1:0".parse().expect("v4 bind");
        let (service, scope) =
            start_bound_service(&alice, Some(bind), None, Ssu2RuntimeLimits::default()).await;
        let alice_endpoint = service
            .bound_peer_test_endpoint(AddressFamily::Ipv4)
            .expect("bound endpoint");
        let bootstrap = test_bootstrap(Vec::new());
        let mut driver = ThreePartyPeerTest::new(true);
        let token = CancellationToken::new();
        token.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        driver.drive(
            &alice,
            &service,
            Some(&bootstrap),
            None,
            &token,
            1_700_000_500,
            NOW_MS,
        );
        assert_eq!(driver.counters().started_as_alice, 0);
        assert_eq!(driver.counters().refused_no_third_peer, 0);
        // The runtime's own checked start refuses after shutdown; the
        // driver records a typed refusal and starts nothing.
        service.shutdown();
        assert_eq!(
            service.start_peer_test(
                0x613_0106,
                PeerTestRole::Alice,
                alice_hash,
                bob_hash,
                None,
                alice_endpoint,
            ),
            Err(ProductionPeerTestError::Unavailable)
        );
        let live_token = CancellationToken::new();
        driver.drive(
            &alice,
            &service,
            Some(&bootstrap),
            None,
            &live_token,
            1_700_000_500,
            NOW_MS,
        );
        assert_eq!(driver.counters().started_as_alice, 0);
        shutdown_bound_service(service, scope).await;
    }
}
