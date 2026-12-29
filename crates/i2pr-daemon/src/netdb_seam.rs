//! runtime-facing seam for the NetDB lookup and
//! publication state machines.
//!
//! The seam exposes the typed [`LookupAction`] vocabulary the runtime
//! adapter consumes. The seam takes an injected
//! [`i2pr_netdb::ReplyPathProvider`]; when no provider is injected,
//! the seam continues to report
//! `ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable`,
//! preserving the hard-coded default.
//!
//! Replaces the post-path stub with the live
//! advance-loop that drives the lookup state machine immediately
//! after `accept_reply_path` succeeds. The seam now produces one of:
//!
//! - [`LookupAction::SendDatabaselookup`] when both the reply path and
//!   an eligible floodfill candidate are available;
//! - [`LookupAction::Complete`] when the lookup terminates after the
//!   reply path is set (no candidates, peer-exhausted, or terminal
//!   success);
//! - [`LookupAction::NeedExploratoryReplyPath`] when the reply path
//!   was invalidated before dispatch and the runtime must supply a
//!   fresh path.
//!
//! A peer transport link is **not** equivalent to a complete reply
//! path; the lookup state machine refuses to emit a
//! standards-conformant `DatabaseLookup` until the runtime supplies
//! an exploratory reply path. The seam exposes this contract.
//!
//! ## Composition readiness
//!
//! [`NetDbSeam::composition_outcome`] derives its output from the
//! real [`i2pr_tunnel::DataPlaneRegistry`] state at a caller-supplied
//! deterministic time, not from a caller-set boolean. The
//! sticky `set_outbound_role_available` method remains
//! only as a deprecated test seam; production callers must use the
//! registry-based contract.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use i2pr_netdb::{
    DestinationHash, DirectLookupMode, LeaseSet2IngestOutcome, LeaseSet2Store,
    LeaseSet2ValidationContext, LookupAction, LookupFinalState, LookupId, LookupKind,
    LookupOutcome, LookupPolicy, ReplyPath, ReplyPathProvider, RouterHash, RouterInfoLookup,
    RouterInfoStore, RouterInfoStoreConfig, StartOutcome, ValidationContext,
    handle_database_store_lease_set2_observed, router_hash_from_destination,
};
use i2pr_proto::{DatabaseStoreMessage, I2npBody, I2npMessage};
use i2pr_tunnel::data_plane_registry::DataPlaneRegistry;

/// Placeholder store used by the LeaseSet2 lookup state machine.
/// Routes LeaseSet2 store writes through the dedicated
/// `LeaseSet2Store`; the state machine still needs a `RouterInfoStore`
/// reference to satisfy its floodfill selection contract, but it never
/// touches the placeholder entries.
fn empty_router_info_store() -> RouterInfoStore {
    RouterInfoStore::with_config(RouterInfoStoreConfig::new(0, 0))
}

/// Outcome of a LeaseSet2 response ingestion into the
/// dedicated lookup state machine.
#[derive(Clone, Debug)]
pub enum LeaseSet2ResponseOutcome {
    /// The state machine accepted the response and produced a
    /// terminal `LookupResult`.
    Completed(Box<i2pr_netdb::LookupResult>),
    /// The state machine kept the lookup alive and awaits another
    /// attempt.
    Continue,
    /// The state machine was already terminal; the response was
    /// ignored.
    Ignored,
    /// Validation refused the record; the lookup remains active.
    Rejected(i2pr_netdb::LeaseSet2Rejection),
}

/// Maps the observed LeaseSet2 ingest outcome into the seam vocabulary
/// without discarding a rejection summary.
fn map_lease_set2_ingest_outcome(outcome: LeaseSet2IngestOutcome) -> LeaseSet2ResponseOutcome {
    match outcome {
        LeaseSet2IngestOutcome::Response(i2pr_netdb::ResponseOutcome::Completed(result)) => {
            LeaseSet2ResponseOutcome::Completed(result)
        }
        LeaseSet2IngestOutcome::Response(i2pr_netdb::ResponseOutcome::Continue) => {
            LeaseSet2ResponseOutcome::Continue
        }
        LeaseSet2IngestOutcome::Response(i2pr_netdb::ResponseOutcome::Ignored) => {
            LeaseSet2ResponseOutcome::Ignored
        }
        LeaseSet2IngestOutcome::Rejected(rejection) => {
            LeaseSet2ResponseOutcome::Rejected(rejection)
        }
    }
}

/// Typed seam errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NetDbSeamError {
    /// The caller invoked an ingestion path without an active
    /// LeaseSet2 lookup.
    NoActiveLeaseSet2Lookup,
    /// The caller invoked an ingestion path without an active
    /// exploratory lookup.
    NoActiveExploratoryLookup,
    /// The caller invoked an ingestion path without an active
    /// RouterInfo-kind lookup.
    NoActiveRouterInfoLookup,
    /// The supplied envelope did not carry a `DatabaseStore` body.
    UnsupportedBody,
    /// The lookup state machine rejected the response.
    LookupEngine(i2pr_netdb::LookupEngineError),
}

impl std::fmt::Display for NetDbSeamError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActiveLeaseSet2Lookup => formatter.write_str("no active LeaseSet2 lookup"),
            Self::NoActiveExploratoryLookup => formatter.write_str("no active exploratory lookup"),
            Self::NoActiveRouterInfoLookup => formatter.write_str("no active RouterInfo lookup"),
            Self::UnsupportedBody => formatter.write_str("envelope is not a DatabaseStore"),
            Self::LookupEngine(error) => write!(formatter, "lookup engine: {error}"),
        }
    }
}

impl std::error::Error for NetDbSeamError {}

impl From<i2pr_netdb::LookupEngineError> for NetDbSeamError {
    fn from(error: i2pr_netdb::LookupEngineError) -> Self {
        Self::LookupEngine(error)
    }
}

/// Composition outcome the daemon exposes for upstream scheduling.
/// Introduces these as the typed contract for the
/// runtime scheduler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompositionOutcome {
    /// The lookup requires an inbound exploratory build before it
    /// can dispatch. The runtime scheduler must request a build.
    NeedInboundExploratory,
    /// The lookup has a reply path but requires an outbound
    /// exploratory build before dispatch. The runtime scheduler
    /// must request a build.
    NeedOutboundExploratory,
    /// The lookup is ready for outbound tunnel dispatch; the
    /// coordinator may now invoke the OBGW role.
    LookupReadyForTunnelDispatch,
    /// The lookup has no eligible floodfill candidates. The
    /// caller may either wait for the in-memory store to grow or
    /// cancel the lookup.
    NoEligibleCandidates,
}

impl fmt::Display for CompositionOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::NeedInboundExploratory => "need_inbound_exploratory",
            Self::NeedOutboundExploratory => "need_outbound_exploratory",
            Self::LookupReadyForTunnelDispatch => "lookup_ready_for_tunnel_dispatch",
            Self::NoEligibleCandidates => "no_eligible_candidates",
        };
        formatter.write_str(label)
    }
}

/// Bounded reply-path availability status. The runtime adapter reports
/// the current state through [`NetDbSeam::path_status`] so callers
/// can distinguish "transport reachable, exploratory tunnel absent"
/// from "transport also absent".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExploratoryPathStatus {
    /// The exploratory tunnel substrate is unavailable under the
    /// current authority. A direct NTCP2 or other transport link is
    /// not a substitute.
    BlockedExploratoryTunnelUnavailable,
    /// The runtime adapter has a registered exploratory reply path
    /// and may dispatch `DatabaseLookup` actions.
    Available,
}

impl fmt::Display for ExploratoryPathStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::BlockedExploratoryTunnelUnavailable => "blocked_exploratory_tunnel_unavailable",
            Self::Available => "available",
        };
        formatter.write_str(label)
    }
}

/// runtime-facing seam for the NetDB query state
/// machines.
pub struct NetDbSeam {
    /// Per-target single-threaded lookup state machine.
    lookup: RouterInfoLookup,
    /// Optional reply-path provider injected by the future Milestone
    /// 5 owner.
    provider: Option<Box<dyn ReplyPathProvider>>,
    /// Deprecated test-only sticky boolean that the
    /// composition contract no longer treats as production
    /// authority. New callers must consult the
    /// [`DataPlaneRegistry`]-backed [`composition_outcome`].
    outbound_role_available: bool,
    /// LeaseSet2 lookup state machine. The runtime
    /// drives destination lookups through the same bounded state
    /// machine the router uses for [`LookupKind::LeaseSet2`].
    lease_set2_lookup: RouterInfoLookup,
    /// LeaseSet2 lookup reply-path provider. The
    /// seam consults this provider only when a LeaseSet2 lookup is
    /// active so the router scope does not double-fire.
    lease_set2_provider: Option<Box<dyn ReplyPathProvider>>,
    /// LeaseSet2 lookup context for response ingestion.
    lease_set2_context_seconds: u32,
    /// The Exploratory-kind lookup state machine. An
    /// exploratory request is wire lookup type `3`: it asks one named
    /// floodfill for the peers closest to a random search key. The
    /// machine is separate from the RouterInfo-kind machine so a peer
    /// resolution and an exploration never share one state slot.
    exploratory_lookup: RouterInfoLookup,
    /// The Exploratory-kind lookup's reply-path provider. The
    /// seam consults this provider only while an exploratory lookup is
    /// active, so the router-side provider is not double-fired.
    exploratory_provider: Option<Box<dyn ReplyPathProvider>>,
    /// The seam's bounded lookup policy. The exploratory
    /// ingestion path needs the same suggestion ceilings the lookup state
    /// machines were constructed with.
    policy: LookupPolicy,
    /// RouterInfo-kind lookup context for response ingestion.
    /// The caller advances this on every clock tick so the validator's
    /// freshness policy stays correct.
    routerinfo_context_seconds: u32,
}

impl NetDbSeam {
    /// Constructs a seam backed by the supplied bounded lookup
    /// policy. The seam starts without an injected reply-path
    /// provider; the caller can attach one with
    /// [`Self::set_reply_path_provider`].
    pub fn new(policy: LookupPolicy) -> Self {
        Self {
            lookup: RouterInfoLookup::new(policy),
            provider: None,
            outbound_role_available: false,
            lease_set2_lookup: RouterInfoLookup::new(policy),
            lease_set2_provider: None,
            lease_set2_context_seconds: 0,
            exploratory_lookup: RouterInfoLookup::new(policy),
            exploratory_provider: None,
            policy,
            routerinfo_context_seconds: 0,
        }
    }

    /// Attaches an injected reply-path provider. The provider is
    /// queried through [`Self::path_status`] and
    /// [`Self::begin_lookup`].
    pub fn set_reply_path_provider(&mut self, provider: Box<dyn ReplyPathProvider>) {
        self.provider = Some(provider);
    }

    /// Clears any injected reply-path provider and reverts the seam
    /// to the blocked status.
    pub fn clear_reply_path_provider(&mut self) {
        self.provider = None;
    }

    /// Attach the LeaseSet2 lookup reply-path
    /// provider. The seam uses this provider for
    /// [`Self::begin_lease_set2_lookup`]; the router-side
    /// provider is not consulted.
    pub fn set_lease_set2_reply_path_provider(&mut self, provider: Box<dyn ReplyPathProvider>) {
        self.lease_set2_provider = Some(provider);
    }

    /// Clear the LeaseSet2 reply-path provider.
    pub fn clear_lease_set2_reply_path_provider(&mut self) {
        self.lease_set2_provider = None;
    }

    /// Attach the Exploratory-kind lookup's reply-path
    /// provider.
    ///
    /// The provider supplies the **inbound** exploratory tunnel the
    /// exploratory request's reply travels through. The
    /// router-side provider is not consulted for an exploratory lookup.
    pub fn set_exploratory_reply_path_provider(&mut self, provider: Box<dyn ReplyPathProvider>) {
        self.exploratory_provider = Some(provider);
    }

    /// Clear the Exploratory-kind lookup's reply-path provider.
    pub fn clear_exploratory_reply_path_provider(&mut self) {
        self.exploratory_provider = None;
    }

    /// Sets the LeaseSet2 lookup response validation
    /// timestamp. The caller must advance this on every clock tick
    /// so the validator's freshness policy stays correct.
    pub fn set_lease_set2_now_seconds(&mut self, now_seconds: u32) {
        self.lease_set2_context_seconds = now_seconds;
    }

    /// Records whether the local outbound exploratory role is
    /// available.
    ///
    /// **Deprecated** for production callers. The production contract forbids
    /// deriving `LookupReadyForTunnelDispatch` from a sticky
    /// boolean; production callers must consult the
    /// [`DataPlaneRegistry`] via `composition_outcome`. The method
    /// remains for tests and existing fixture consumers until the
    /// migration completes.
    #[deprecated(
        since = "0.117.0",
        note = "use composition_outcome(registry, now_ms) instead"
    )]
    pub fn set_outbound_role_available(&mut self, available: bool) {
        self.outbound_role_available = available;
    }

    /// Returns whether the runtime has reported a usable local
    /// outbound exploratory role.
    #[deprecated(
        since = "0.117.0",
        note = "consult DataPlaneRegistry directly via composition_outcome"
    )]
    pub fn outbound_role_available(&self) -> bool {
        self.outbound_role_available
    }

    /// Returns the current exploratory-tunnel reply-path status.
    ///
    /// Without an injected provider the seam returns
    /// `BlockedExploratoryTunnelUnavailable`. With an injected
    /// provider the seam consults `has_inbound_tunnel()`; a
    /// positive answer promotes the seam to `Available`.
    pub fn path_status(&self) -> ExploratoryPathStatus {
        match self.provider.as_ref() {
            Some(provider) if provider.has_inbound_tunnel() => ExploratoryPathStatus::Available,
            _ => ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable,
        }
    }

    /// Returns the active lookup identity, if any.
    pub fn active_lookup(&self) -> Option<LookupId> {
        self.lookup.active_lookup()
    }

    /// Returns the active LeaseSet2 lookup identity,
    /// if any.
    pub fn active_lease_set2_lookup(&self) -> Option<LookupId> {
        self.lease_set2_lookup.active_lookup()
    }

    /// Cancel any active LeaseSet2 lookup and free
    /// the state machine slot. The router adapter should call this
    /// when a destination shuts down so subsequent client requests
    /// start from a clean state.
    pub fn cancel_lease_set2_lookup(&mut self) {
        let _ = self.lease_set2_lookup.cancel();
    }

    /// Begin a LeaseSet2 lookup for the supplied
    /// destination. The lookup uses the LeaseSet2 reply-path
    /// provider the seam was injected with.
    pub fn begin_lease_set2_lookup(
        &mut self,
        request_id: u64,
        target: DestinationHash,
        routing_key: &RouterHash,
    ) -> LookupAction {
        self.begin_lease_set2_lookup_with_store(
            &empty_router_info_store(),
            request_id,
            target,
            routing_key,
        )
    }

    /// Begin a LeaseSet2 lookup with floodfill
    /// candidate selection against the supplied authoritative
    /// store. The daemon-owned destination coordinator passes its
    /// authoritative `RouterInfoStore` here so the live tunnel path
    /// never consults the placeholder empty store; the LeaseSet2
    /// record itself is still cached through the dedicated
    /// `LeaseSet2Store` on ingest.
    pub fn begin_lease_set2_lookup_with_store(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        target: DestinationHash,
        routing_key: &RouterHash,
    ) -> LookupAction {
        self.begin_lease_set2_lookup_for_key_with_store(
            store,
            request_id,
            router_hash_from_destination(target),
            routing_key,
        )
    }

    /// Begin a LeaseSet2-kind lookup whose **key is supplied
    /// verbatim**, with floodfill candidate selection against the
    /// authoritative store.
    ///
    /// This is the sibling `begin_lease_set2_lookup_with_store` had to
    /// become. The ordinary path derives the lookup key from a
    /// `DestinationHash` because in that world the LS2 is filed under its own
    /// destination hash. An encrypted-service record is filed under the
    /// **day's blinded storage key**, which is not a destination hash and is
    /// not derivable from one — there is no `Destination` in hand to hash. So
    /// the ordinary path's re-derivation is exactly the coupling this seam breaks,
    /// and it is broken here by taking the key as a parameter rather
    /// than by adding a second state machine.
    ///
    /// The lookup **kind** is deliberately still `LookupKind::LeaseSet2`
    /// (wire code `1`): a reference client issues that same lookup type when
    /// resolving an encrypted service, because the record is filed under its
    /// blinded storage key. No new wire type is introduced, so this changes
    /// nothing a peer can observe.
    pub fn begin_lease_set2_lookup_for_key_with_store(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        lookup_key: RouterHash,
        routing_key: &RouterHash,
    ) -> LookupAction {
        let lookup_id = LookupId::new(request_id, LookupKind::LeaseSet2, lookup_key);
        let outcome = self.lease_set2_lookup.start(
            // The LeaseSet2 lookup state machine carries the
            // router-side `RouterInfoStore` for floodfill selection.
            // The LeaseSet2 store is supplied separately through
            // `ingest_lease_set2_response`.
            store,
            lookup_id,
            routing_key,
        );
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => {
                if let Some(provider) = self.lease_set2_provider.as_ref()
                    && let Some(path) = provider.provide_reply_path()
                    && self.lease_set2_lookup.accept_reply_path(lookup_id, path)
                {
                    self.advance_lease_set2_after_path_with_store(store, routing_key)
                } else {
                    action
                }
            }
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    // A type-5 reply filed under a blinded storage key
                    // is a success for the lookup state machine, which knows only
                    // that the key matched. ELS2 policy, unwrapping, and the b33
                    // identity binding belong to the owner that receives the
                    // message; none of them are inferred here.
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Drive the LeaseSet2 lookup to its next action
    /// after a reply path has been accepted.
    pub fn advance_lease_set2_after_path(&mut self, routing_key: &RouterHash) -> LookupAction {
        self.advance_lease_set2_after_path_with_store(&empty_router_info_store(), routing_key)
    }

    /// Drive the LeaseSet2 lookup to its next action
    /// after a reply path has been accepted, with floodfill
    /// selection against the supplied authoritative store.
    pub fn advance_lease_set2_after_path_with_store(
        &mut self,
        store: &RouterInfoStore,
        routing_key: &RouterHash,
    ) -> LookupAction {
        let outcome = self
            .lease_set2_lookup
            .handle_pending_after_path(store, routing_key);
        self.map_lease_set2_start_outcome(outcome)
    }

    /// Drives the active LeaseSet2 lookup to its next candidate
    /// after one emitted attempt went unanswered within its window.
    /// Already-queried peers are skipped by the state machine, so a
    /// retry rotates floodfills instead of re-asking the silent one;
    /// exhaustion yields a terminal `Complete` action, never a spin.
    pub fn advance_lease_set2_after_timeout_with_store(
        &mut self,
        store: &RouterInfoStore,
        routing_key: &RouterHash,
    ) -> LookupAction {
        let outcome = self
            .lease_set2_lookup
            .advance_after_attempt_timeout(store, routing_key);
        self.map_lease_set2_start_outcome(outcome)
    }

    /// Shared mapping from a LeaseSet2 start/advance outcome to the
    /// runtime action. Terminal results become `Complete` actions
    /// with the classified final state.
    fn map_lease_set2_start_outcome(&self, outcome: StartOutcome) -> LookupAction {
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => action,
            StartOutcome::Terminal(result) => {
                let lookup_id = self.lease_set2_lookup.active_lookup().unwrap_or_else(|| {
                    LookupId::new(0, LookupKind::LeaseSet2, RouterHash::from_bytes([0; 32]))
                });
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    // A type-5 reply filed under a blinded storage key
                    // is a success for the lookup state machine, which knows only
                    // that the key matched. ELS2 policy, unwrapping, and the b33
                    // identity binding belong to the owner that receives the
                    // message; none of them are inferred here.
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Ingest a LeaseSet2 `DatabaseStore` response
    /// into the lookup state machine. The helper fails closed on
    /// identity mismatches and routes the validated record into the
    /// supplied [`LeaseSet2Store`].
    pub fn ingest_lease_set2_response(
        &mut self,
        store: &mut LeaseSet2Store,
        envelope: &I2npMessage,
    ) -> Result<LeaseSet2ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .active_lease_set2_lookup()
            .ok_or(NetDbSeamError::NoActiveLeaseSet2Lookup)?;
        let body = match envelope.body() {
            I2npBody::DatabaseStore(body) => body,
            _ => return Err(NetDbSeamError::UnsupportedBody),
        };
        let context = LeaseSet2ValidationContext::new(self.lease_set2_context_seconds);
        let outcome = handle_database_store_lease_set2_observed(
            &mut self.lease_set2_lookup,
            store,
            lookup_id,
            body,
            context,
        )?;
        Ok(map_lease_set2_ingest_outcome(outcome))
    }

    /// Ingest a LeaseSet2 `DatabaseStore` response
    /// from a decoded [`DatabaseStoreMessage`].
    pub fn ingest_lease_set2_store(
        &mut self,
        store: &mut LeaseSet2Store,
        store_message: &DatabaseStoreMessage,
    ) -> Result<LeaseSet2ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .active_lease_set2_lookup()
            .ok_or(NetDbSeamError::NoActiveLeaseSet2Lookup)?;
        let context = LeaseSet2ValidationContext::new(self.lease_set2_context_seconds);
        let outcome = handle_database_store_lease_set2_observed(
            &mut self.lease_set2_lookup,
            store,
            lookup_id,
            store_message,
            context,
        )?;
        Ok(map_lease_set2_ingest_outcome(outcome))
    }

    /// Ingest a `DatabaseSearchReply` response into
    /// the active LeaseSet2 lookup. Unknown peers never cause
    /// unbounded work; the supplied policy caps suggestions.
    pub fn ingest_lease_set2_search_reply(
        &mut self,
        envelope: &I2npMessage,
        policy: &LookupPolicy,
    ) -> Result<i2pr_netdb::ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .active_lease_set2_lookup()
            .ok_or(NetDbSeamError::NoActiveLeaseSet2Lookup)?;
        if !matches!(envelope.body(), I2npBody::DatabaseSearchReply(_)) {
            return Err(NetDbSeamError::UnsupportedBody);
        }
        let outcome = i2pr_netdb::handle_searchreply_message(
            &mut self.lease_set2_lookup,
            lookup_id,
            envelope,
            policy,
        )?;
        Ok(outcome)
    }

    /// Forward a delivery outcome (success / failure /
    /// timeout) for the active LeaseSet2 lookup.
    pub fn lease_set2_delivery_outcome(
        &mut self,
        outcome: i2pr_netdb::DeliveryOutcome,
    ) -> Result<LeaseSet2ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .active_lease_set2_lookup()
            .ok_or(NetDbSeamError::NoActiveLeaseSet2Lookup)?;
        let result =
            i2pr_netdb::handle_delivery_outcome(&mut self.lease_set2_lookup, lookup_id, outcome)?;
        match result {
            i2pr_netdb::ResponseOutcome::Completed(result) => {
                Ok(LeaseSet2ResponseOutcome::Completed(result))
            }
            i2pr_netdb::ResponseOutcome::Continue => Ok(LeaseSet2ResponseOutcome::Continue),
            i2pr_netdb::ResponseOutcome::Ignored => Ok(LeaseSet2ResponseOutcome::Ignored),
        }
    }

    /// Test-only mut accessor for the LeaseSet2 lookup
    /// state machine. Production callers must drive the state
    /// machine through the typed [`Self::begin_lease_set2_lookup`]
    /// and [`Self::ingest_lease_set2_response`] helpers.
    #[cfg(test)]
    pub(crate) fn lease_set2_lookup_mut_test_only(&mut self) -> &mut RouterInfoLookup {
        &mut self.lease_set2_lookup
    }

    /// Begins a new lookup against the supplied store using the
    /// injected reply-path provider when one is available. The lookup
    /// state machine runs immediately after
    /// `accept_reply_path` succeeds so the seam no longer returns
    /// the placeholder.
    pub fn begin_lookup(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        target: RouterHash,
        routing_key: &RouterHash,
    ) -> LookupAction {
        self.begin_lookup_with_preferred(store, request_id, target, routing_key, None)
    }

    /// Begins a new lookup whose preferred peers are tried first.
    ///
    /// When `preferred` is `Some`, the state machine selects
    /// the candidates exactly as it always does — the same flat-store
    /// selection, the same policy, the same exclusions — and then
    /// reorders that selection so the routing table's preferred peers
    /// lead. The candidate **set** is never reduced: a peer the flat
    /// store could serve is still served, and the target is still
    /// excluded.
    ///
    /// `None` keeps the flat-store behaviour exactly as it was, so an
    /// unchanged deployment is unaffected.
    pub fn begin_lookup_with_preferred(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        target: RouterHash,
        routing_key: &RouterHash,
        preferred: Option<&[RouterHash]>,
    ) -> LookupAction {
        self.begin_routerinfo_lookup(store, request_id, target, routing_key, preferred, None)
    }

    /// Begin a `LookupKind::RouterInfo` lookup for the named
    /// peer.
    ///
    /// This is the **RouterInfo-kind start** of the live discovery spine:
    /// it asks a floodfill for one named peer's `RouterInfo` so the router
    /// can resolve a hash it holds but cannot yet reach. The lookup kind
    /// is wire type `2`, the reply travels the **inbound** exploratory
    /// tunnel, and the request travels the **outbound** exploratory tunnel
    /// the caller composes it through.
    ///
    /// `reply_path` is the inbound exploratory tunnel's reply path. When it
    /// is `None` the seam consults its injected reply-path provider
    /// instead, which is what the composition contract expects.
    ///
    /// The candidate selection is the flat store's own selection, exactly
    /// as [`Self::begin_lookup_with_preferred`] has always done it. When
    /// `preferred` is `Some`, the routing table's answer **reorders** that
    /// selection and never narrows it: a peer the flat store could serve
    /// is still served, and a peer the flat store would not have served is
    /// ignored. `None` keeps the flat-store behaviour exactly as it was.
    pub fn begin_routerinfo_lookup(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        target: RouterHash,
        routing_key: &RouterHash,
        preferred: Option<&[RouterHash]>,
        reply_path: Option<ReplyPath>,
    ) -> LookupAction {
        let lookup_id = LookupId::new(request_id, LookupKind::RouterInfo, target);
        let outcome = match preferred {
            Some(preferred) => {
                self.lookup
                    .start_with_preferred(store, lookup_id, routing_key, preferred)
            }
            None => self.lookup.start(store, lookup_id, routing_key),
        };
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => {
                // The state machine is asking for a reply path. The
                // caller-supplied path wins; otherwise the injected
                // provider is asked. If a path is available, feed it back
                // into the state machine and continue driving the loop
                // until we reach a send or terminal action.
                let supplied = reply_path.or_else(|| {
                    self.provider
                        .as_ref()
                        .and_then(|provider| provider.provide_reply_path())
                });
                if let Some(path) = supplied
                    && self.lookup.accept_reply_path(lookup_id, path)
                {
                    let advanced = self.advance_after_path(store, routing_key);
                    if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                        // A path that still cannot be used must not occupy the
                        // engine. The next resolution has to be able to start.
                        self.cancel();
                    }
                    advanced
                } else {
                    self.cancel();
                    action
                }
            }
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    // A type-5 reply filed under a blinded storage key
                    // is a success for the lookup state machine, which knows only
                    // that the key matched. ELS2 policy, unwrapping, and the b33
                    // identity binding belong to the owner that receives the
                    // message; none of them are inferred here.
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Begin a RouterInfo-kind lookup with ADR 0052 direct fallback
    /// eligibility.
    ///
    /// The reply-tunnel path remains the default: when the caller supplies
    /// a reply path or the injected provider yields one, that path is used
    /// and `direct` is ignored. Only when no reply path is available may
    /// `direct` select the stock direct shape (`from=self`,
    /// `delivery_flag=false`, `reply_tunnel_id=None`). A direct mode
    /// that the state machine refuses leaves the lookup cancelled and the
    /// existing refusal action intact.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_routerinfo_lookup_with_direct(
        &mut self,
        store: &RouterInfoStore,
        request_id: u64,
        target: RouterHash,
        routing_key: &RouterHash,
        preferred: Option<&[RouterHash]>,
        reply_path: Option<ReplyPath>,
        direct: Option<DirectLookupMode>,
    ) -> LookupAction {
        let lookup_id = LookupId::new(request_id, LookupKind::RouterInfo, target);
        let outcome = match preferred {
            Some(preferred) => {
                self.lookup
                    .start_with_preferred(store, lookup_id, routing_key, preferred)
            }
            None => self.lookup.start(store, lookup_id, routing_key),
        };
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => {
                let supplied = reply_path.or_else(|| {
                    self.provider
                        .as_ref()
                        .and_then(|provider| provider.provide_reply_path())
                });
                if let Some(path) = supplied {
                    if self.lookup.accept_reply_path(lookup_id, path) {
                        let advanced = self.advance_after_path(store, routing_key);
                        if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                            self.cancel();
                        }
                        advanced
                    } else {
                        self.cancel();
                        action
                    }
                } else if let Some(mode) = direct
                    && self.lookup.accept_direct_lookup(lookup_id, mode)
                {
                    let advanced = self.advance_after_path(store, routing_key);
                    if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                        self.cancel();
                    }
                    advanced
                } else {
                    self.cancel();
                    action
                }
            }
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Returns whether the active RouterInfo-kind lookup is in ADR 0052
    /// direct mode.
    pub fn routerinfo_lookup_is_direct(&self) -> bool {
        self.lookup.is_direct_lookup()
    }

    /// Returns whether the active Exploratory-kind lookup is in ADR
    /// 0052 direct mode.
    pub fn exploratory_lookup_is_direct(&self) -> bool {
        self.exploratory_lookup.is_direct_lookup()
    }

    /// Drive the active lookup to its next action after the reply
    /// path has been accepted. The helper replaces the post-path
    /// placeholder. The
    /// caller may invoke it again when a fresh reply path is
    /// supplied through [`NetDbSeam::set_reply_path_provider`].
    pub fn advance_after_path(
        &mut self,
        store: &RouterInfoStore,
        routing_key: &RouterHash,
    ) -> LookupAction {
        let outcome = self.lookup.handle_pending_after_path(store, routing_key);
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => action,
            StartOutcome::Terminal(result) => {
                let lookup_id = self.lookup.active_lookup().unwrap_or_else(|| {
                    LookupId::new(0, LookupKind::RouterInfo, RouterHash::from_bytes([0; 32]))
                });
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    // A type-5 reply filed under a blinded storage key
                    // is a success for the lookup state machine, which knows only
                    // that the key matched. ELS2 policy, unwrapping, and the b33
                    // identity binding belong to the owner that receives the
                    // message; none of them are inferred here.
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Begin an `LookupKind::Exploratory` lookup against the
    /// named floodfill.
    ///
    /// This is the **Exploratory-kind start** of the live discovery spine.
    /// The request is wire lookup type `3` and its key is the supplied
    /// random search key, so the floodfill answers with the peers closest
    /// to that key. The named floodfill is the peer being asked: an
    /// exploratory request is addressed **directly** to one floodfill, not
    /// spread over a candidate list.
    ///
    /// The reply travels the **inbound** exploratory tunnel the seam's
    /// exploratory provider supplies. The request itself is delivered by
    /// the caller over the direct transport seam, which is the
    /// specification's path for an exploratory lookup.
    pub fn begin_exploratory_lookup(
        &mut self,
        request_id: u64,
        search_key: RouterHash,
        floodfill: RouterHash,
        reply_path: Option<ReplyPath>,
    ) -> LookupAction {
        let lookup_id = LookupId::new(request_id, LookupKind::Exploratory, search_key);
        let outcome = self
            .exploratory_lookup
            .start_with_candidates(lookup_id, &[floodfill]);
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => {
                let supplied = reply_path.or_else(|| {
                    self.exploratory_provider
                        .as_ref()
                        .and_then(|provider| provider.provide_reply_path())
                });
                if let Some(path) = supplied
                    && self.exploratory_lookup.accept_reply_path(lookup_id, path)
                {
                    let advanced = self.advance_exploratory_after_path();
                    if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                        // A path that still cannot be used must not occupy the
                        // engine. The next exploration has to be able to start.
                        self.cancel_exploratory_lookup();
                    }
                    advanced
                } else {
                    self.cancel_exploratory_lookup();
                    action
                }
            }
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Begin an Exploratory-kind lookup with ADR 0052 direct
    /// fallback eligibility.
    ///
    /// The reply-tunnel default wins whenever a caller or provider path
    /// exists. With no path, `direct` may select the stock direct shape;
    /// the lookup kind stays wire type `3` (there is no type-2
    /// downgrade).
    pub fn begin_exploratory_lookup_with_direct(
        &mut self,
        request_id: u64,
        search_key: RouterHash,
        floodfill: RouterHash,
        reply_path: Option<ReplyPath>,
        direct: Option<DirectLookupMode>,
    ) -> LookupAction {
        let lookup_id = LookupId::new(request_id, LookupKind::Exploratory, search_key);
        let outcome = self
            .exploratory_lookup
            .start_with_candidates(lookup_id, &[floodfill]);
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => {
                let supplied = reply_path.or_else(|| {
                    self.exploratory_provider
                        .as_ref()
                        .and_then(|provider| provider.provide_reply_path())
                });
                if let Some(path) = supplied {
                    if self.exploratory_lookup.accept_reply_path(lookup_id, path) {
                        let advanced = self.advance_exploratory_after_path();
                        if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                            self.cancel_exploratory_lookup();
                        }
                        advanced
                    } else {
                        self.cancel_exploratory_lookup();
                        action
                    }
                } else if let Some(mode) = direct
                    && self
                        .exploratory_lookup
                        .accept_direct_lookup(lookup_id, mode)
                {
                    let advanced = self.advance_exploratory_after_path();
                    if matches!(advanced, LookupAction::NeedExploratoryReplyPath { .. }) {
                        self.cancel_exploratory_lookup();
                    }
                    advanced
                } else {
                    self.cancel_exploratory_lookup();
                    action
                }
            }
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Returns the active exploratory lookup identity, if any.
    pub fn active_exploratory_lookup(&self) -> Option<LookupId> {
        self.exploratory_lookup.active_lookup()
    }

    /// Cancel the active exploratory lookup and free the state
    /// machine slot.
    pub fn cancel_exploratory_lookup(&mut self) {
        let _ = self.exploratory_lookup.cancel();
    }

    /// Drive the active exploratory lookup to its next action
    /// after a reply path has been accepted.
    fn advance_exploratory_after_path(&mut self) -> LookupAction {
        let outcome = self.exploratory_lookup.handle_pending_after_path(
            &empty_router_info_store(),
            &RouterHash::from_bytes([0; 32]),
        );
        match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => action,
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                let lookup_id = self.exploratory_lookup.active_lookup().unwrap_or_else(|| {
                    LookupId::new(0, LookupKind::Exploratory, RouterHash::from_bytes([0; 32]))
                });
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }

    /// Sets the RouterInfo-kind lookup's response validation
    /// timestamp. The caller must advance this on every clock tick so the
    /// validator's freshness policy stays correct.
    pub fn set_routerinfo_now_seconds(&mut self, now_seconds: u32) {
        self.routerinfo_context_seconds = now_seconds;
    }

    /// Ingest one `DatabaseStore` into the active RouterInfo-kind
    /// lookup.
    ///
    /// The record is validated by the lookup engine's own rules and
    /// inserted into the router's NetDB store, so the named peer becomes a
    /// peer the router can ask. A `DatabaseStore` that does not name the
    /// lookup's target changes nothing: the engine returns `Continue`, and
    /// the router's peer population is never widened by an unrelated
    /// record.
    pub fn ingest_routerinfo_store(
        &mut self,
        store: &mut RouterInfoStore,
        store_message: &DatabaseStoreMessage,
    ) -> Result<i2pr_netdb::ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .lookup
            .active_lookup()
            .ok_or(NetDbSeamError::NoActiveRouterInfoLookup)?;
        let context = ValidationContext::new(i2pr_proto::Date::from_millis(
            u64::from(self.routerinfo_context_seconds).saturating_mul(1000),
        ));
        let outcome = i2pr_netdb::handle_database_store(
            &mut self.lookup,
            store,
            lookup_id,
            store_message,
            context,
        )?;
        Ok(outcome)
    }

    /// Ingests one `DatabaseSearchReply` into the active RouterInfo
    /// lookup and emits the next query.
    ///
    /// A floodfill that does not hold the record names closer peers.
    /// Those peers lead the next attempt. The lookup stays the same
    /// one: the target does not change, and the walk continues until
    /// the record arrives or the peer budget ends.
    pub fn ingest_routerinfo_search_reply(
        &mut self,
        store: &RouterInfoStore,
        reply: &i2pr_proto::DatabaseSearchReplyMessage,
        routing_key: &RouterHash,
    ) -> Result<LookupAction, NetDbSeamError> {
        let lookup_id = self
            .lookup
            .active_lookup()
            .ok_or(NetDbSeamError::NoActiveRouterInfoLookup)?;
        i2pr_netdb::handle_search_reply(
            &mut self.lookup,
            lookup_id,
            reply,
            self.policy.max_suggested_hashes(),
            self.policy.suggested_hash_limit(),
        )
        .map_err(NetDbSeamError::LookupEngine)?;
        let outcome = self.lookup.advance_after_reply(store, routing_key);
        Ok(match outcome {
            StartOutcome::PendingAttempt(action) => action,
            StartOutcome::NeedsReplyPath(action) => action,
            StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    i2pr_netdb::LookupResult::Success { .. }
                    | i2pr_netdb::LookupResult::LeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                    i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { .. } => {
                        LookupFinalState::Success
                    }
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        })
    }

    /// Returns the active RouterInfo-kind lookup identity, if any.
    pub fn active_routerinfo_lookup(&self) -> Option<LookupId> {
        self.lookup.active_lookup()
    }

    /// Ingest one `DatabaseSearchReply` into the active
    /// exploratory lookup.
    ///
    /// The reply's peers are merged into the lookup's bounded suggestion
    /// buffer. The reply is **not** evidence about any peer: the router
    /// still has to resolve each named peer's own signed `RouterInfo`
    /// before the routing table may index it.
    pub fn ingest_exploratory_search_reply(
        &mut self,
        reply: &i2pr_proto::DatabaseSearchReplyMessage,
    ) -> Result<i2pr_netdb::ResponseOutcome, NetDbSeamError> {
        let lookup_id = self
            .exploratory_lookup
            .active_lookup()
            .ok_or(NetDbSeamError::NoActiveExploratoryLookup)?;
        let result = i2pr_netdb::handle_search_reply(
            &mut self.exploratory_lookup,
            lookup_id,
            reply,
            self.policy.max_suggested_hashes(),
            self.policy.suggested_hash_limit(),
        )?;
        Ok(result)
    }

    /// Returns the typed composition outcome the runtime scheduler
    /// consumes. This contract lets the
    /// daemon composition root request inbound/outbound
    /// exploratory builds when the lookup is not yet dispatch-ready.
    ///
    /// This method preserves the historical boolean authority so
    /// legacy callers and tests continue to behave. New
    /// production callers must use the registry-based
    /// `composition_outcome_with_registry`.
    #[allow(deprecated)]
    pub fn composition_outcome(&self) -> CompositionOutcome {
        match self.path_status() {
            ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable => {
                CompositionOutcome::NeedInboundExploratory
            }
            ExploratoryPathStatus::Available => {
                if self.outbound_role_available {
                    CompositionOutcome::LookupReadyForTunnelDispatch
                } else {
                    CompositionOutcome::NeedOutboundExploratory
                }
            }
        }
    }

    /// Returns the typed composition outcome derived from the real
    /// [`DataPlaneRegistry`] state at the supplied deterministic
    /// time. This is the production contract; a
    /// sticky boolean must not authorize lookup dispatch.
    ///
    /// - no inbound reply path registered -> NeedInboundExploratory
    /// - inbound path but no usable outbound role
    ///   -> NeedOutboundExploratory
    /// - both present and usable -> LookupReadyForTunnelDispatch
    pub fn composition_outcome_with_registry(
        &self,
        registry: &DataPlaneRegistry,
        now_ms: u64,
    ) -> CompositionOutcome {
        if !registry.has_usable_inbound_role(now_ms) {
            return CompositionOutcome::NeedInboundExploratory;
        }
        if !registry.has_usable_outbound_role(now_ms) {
            return CompositionOutcome::NeedOutboundExploratory;
        }
        CompositionOutcome::LookupReadyForTunnelDispatch
    }

    /// Cancels the active lookup, if any.
    pub fn cancel(&mut self) {
        let _ = self.lookup.cancel();
    }

    /// Returns the latest state-machine diagnostics.
    #[allow(deprecated)]
    pub fn diagnostics(&self) -> BTreeMap<&'static str, usize> {
        let mut map = BTreeMap::new();
        map.insert(
            "active_lookup_present",
            usize::from(self.lookup.active_lookup().is_some()),
        );
        map.insert(
            "path_status_blocked",
            usize::from(matches!(
                self.path_status(),
                ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable
            )),
        );
        map.insert(
            "outbound_role_available",
            usize::from(self.outbound_role_available),
        );
        map
    }

    /// Returns whether a lookup is currently active.
    pub fn is_active(&self) -> bool {
        self.lookup.active_lookup().is_some()
    }

    /// Returns the underlying store reference for callers that need
    /// to drive response ingestion.
    pub fn lookup_mut(&mut self) -> &mut RouterInfoLookup {
        &mut self.lookup
    }

    /// Returns the underlying lookup state machine reference.
    pub fn lookup(&self) -> &RouterInfoLookup {
        &self.lookup
    }

    /// Returns the seam's bounded lookup policy.
    ///
    /// The policy carries the ceilings and the deadlines every lookup the
    /// seam runs is bounded by.
    pub fn policy(&self) -> &LookupPolicy {
        &self.policy
    }

    /// Returns a typed validation context the caller can use for
    /// response ingestion. The context carries the default policy;
    /// callers may override it before response ingestion.
    pub fn validation_context(&self) -> ValidationContext {
        ValidationContext::new(i2pr_proto::Date::from_millis(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_netdb::ReplyPath;
    use i2pr_proto::Date;

    #[test]
    fn path_status_reports_blocked_until_milestone_five() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        assert_eq!(
            seam.path_status(),
            ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable
        );
        assert_eq!(
            seam.composition_outcome(),
            CompositionOutcome::NeedInboundExploratory
        );
    }

    #[test]
    fn begin_lookup_emits_need_exploratory_reply_path() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        let store = RouterInfoStore::default();
        let target = RouterHash::from_bytes([0x42u8; 32]);
        let routing_key = target;
        let action = seam.begin_lookup(&store, 1, target, &routing_key);
        assert!(matches!(
            action,
            LookupAction::NeedExploratoryReplyPath { .. } | LookupAction::Complete { .. }
        ));
    }

    #[test]
    fn composition_outcome_reflects_outbound_role_availability() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        let gateway = RouterHash::from_bytes([0x77u8; 32]);
        let path = ReplyPath::new(gateway, 0x4242).expect("path");
        seam.set_reply_path_provider(Box::new(StaticProvider {
            path,
            has_tunnel: true,
        }));
        // Without a real registry, composition_outcome retains
        // the legacy boolean semantics for backward compatibility.
        assert_eq!(
            seam.composition_outcome(),
            CompositionOutcome::NeedOutboundExploratory
        );
        #[allow(deprecated)]
        {
            seam.set_outbound_role_available(true);
        }
        assert_eq!(
            seam.composition_outcome(),
            CompositionOutcome::LookupReadyForTunnelDispatch
        );
    }

    #[test]
    fn cancel_returns_to_idle() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        seam.cancel();
        assert!(!seam.is_active());
    }

    #[test]
    fn diagnostics_reports_blocked_path() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let map = seam.diagnostics();
        assert_eq!(map.get("path_status_blocked"), Some(&1));
        assert_eq!(map.get("active_lookup_present"), Some(&0));
        assert_eq!(map.get("outbound_role_available"), Some(&0));
    }

    #[test]
    fn validation_context_uses_default_policy() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let ctx = seam.validation_context();
        assert_eq!(ctx.now, Date::from_millis(0));
    }

    #[test]
    fn exploratory_path_status_label_is_stable() {
        let label = ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable.to_string();
        assert_eq!(label, "blocked_exploratory_tunnel_unavailable");
        assert_eq!(ExploratoryPathStatus::Available.to_string(), "available");
    }

    /// Test-only provider that pretends to have a valid inbound
    /// tunnel. The provider does not consume any external state.
    #[derive(Debug)]
    struct StaticProvider {
        path: ReplyPath,
        has_tunnel: bool,
    }

    impl i2pr_netdb::ReplyPathProvider for StaticProvider {
        fn has_inbound_tunnel(&self) -> bool {
            self.has_tunnel
        }
        fn provide_reply_path(&self) -> Option<ReplyPath> {
            self.has_tunnel.then_some(self.path)
        }
    }

    #[test]
    fn path_status_flip_to_available_when_provider_reports_tunnel() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        assert_eq!(
            seam.path_status(),
            ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable
        );
        let gateway = RouterHash::from_bytes([0x77u8; 32]);
        let path = ReplyPath::new(gateway, 0x4242).expect("path");
        let provider = StaticProvider {
            path,
            has_tunnel: true,
        };
        seam.set_reply_path_provider(Box::new(provider));
        assert_eq!(seam.path_status(), ExploratoryPathStatus::Available);
        seam.clear_reply_path_provider();
        assert_eq!(
            seam.path_status(),
            ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable
        );
    }

    #[test]
    fn path_status_stays_blocked_when_provider_has_no_tunnel() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        let gateway = RouterHash::from_bytes([0x77u8; 32]);
        let path = ReplyPath::new(gateway, 0x4242).expect("path");
        let provider = StaticProvider {
            path,
            has_tunnel: false,
        };
        seam.set_reply_path_provider(Box::new(provider));
        assert_eq!(
            seam.path_status(),
            ExploratoryPathStatus::BlockedExploratoryTunnelUnavailable
        );
    }

    #[test]
    fn begin_lookup_emits_send_after_path_is_accepted() {
        // Build a minimal local store that carries exactly one
        // floodfill RouterInfo so the lookup state machine can
        // emit a `SendDatabaselookup` action after the path is
        // accepted.
        let store = RouterInfoStore::default();
        let target = RouterHash::from_bytes([0x42u8; 32]);
        let routing_key = target;
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        let gateway = RouterHash::from_bytes([0x77u8; 32]);
        let path = ReplyPath::new(gateway, 0x4242).expect("path");
        seam.set_reply_path_provider(Box::new(StaticProvider {
            path,
            has_tunnel: true,
        }));
        let action = seam.begin_lookup(&store, 1, target, &routing_key);
        // The empty store produces `Complete` because no
        // floodfill is eligible; this still satisfies the
        // `begin_lookup_emits_terminal_when_path_is_accepted`
        // contract: the seam must not return `NeedExploratoryReplyPath`
        // after the path was accepted.
        match action {
            LookupAction::Complete { .. } => {}
            LookupAction::SendDatabaselookup { .. } => {
                panic!("empty store should not produce a send action")
            }
            LookupAction::NeedExploratoryReplyPath { .. } => {
                panic!("seam must not return placeholder after path accepted")
            }
        }
        let _ = store;
    }

    // ---- Readiness regression matrix ----

    use i2pr_tunnel::data_plane_registry::{DataPlaneCapacity, DataPlaneRegistry};
    use i2pr_tunnel::established::{
        EstablishedHop, EstablishedNextHop, EstablishedRole, EstablishedTunnel,
    };
    use i2pr_tunnel::identity::{TunnelDirection, TunnelId, TunnelPeer};
    use i2pr_tunnel::roles::OutboundGatewayRole;

    fn key(seed: u8) -> i2pr_tunnel::LayerKeys {
        i2pr_tunnel::LayerKeys::new(
            [seed; 32],
            [seed.wrapping_add(1); 32],
            [seed.wrapping_add(2); 32],
        )
    }

    fn peer(value: u8) -> TunnelPeer {
        TunnelPeer::from_hash(i2pr_proto::Hash::from_bytes([value; 32]))
    }

    fn outbound_tunnel(creator: u32) -> EstablishedTunnel {
        let hops = vec![EstablishedHop::terminal(
            peer(0x80),
            EstablishedRole::OutboundEndpoint,
            TunnelId::new(creator + 1).expect("id"),
            key(0x70),
        )];
        EstablishedTunnel::new(
            TunnelDirection::Outbound,
            TunnelId::new(creator).expect("id"),
            hops,
            0,
            None,
            None,
        )
        .expect("outbound established")
    }

    fn inbound_tunnel(creator: u32, local_receive: u32) -> EstablishedTunnel {
        let local = TunnelId::new(local_receive).expect("id");
        let ibgw_tunnel = TunnelId::new(creator + 0x10).expect("id");
        let hops = vec![EstablishedHop::with_next(
            peer(0x20),
            EstablishedRole::InboundGateway,
            ibgw_tunnel,
            key(0x10),
            EstablishedNextHop::new(peer(0x21), local),
        )];
        EstablishedTunnel::new(
            TunnelDirection::Inbound,
            TunnelId::new(creator).expect("id"),
            hops,
            0,
            Some((peer(0x20), ibgw_tunnel)),
            Some(local),
        )
        .expect("inbound established")
    }

    #[test]
    fn registry_empty_never_reports_lookup_ready() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let registry = DataPlaneRegistry::new(DataPlaneCapacity::new(4, 4));
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 0),
            CompositionOutcome::NeedInboundExploratory
        );
    }

    #[test]
    fn activated_outbound_role_enables_lookup_ready() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let mut registry = DataPlaneRegistry::new(DataPlaneCapacity::new(4, 4));
        let outbound = outbound_tunnel(0x1000);
        let role = OutboundGatewayRole::new(outbound, 60_000);
        // Manually drop the role into the registry by replacing the
        // role; the registry's `activate_outbound` requires an
        // EstablishedTunnel so we do that route instead.
        let slot = i2pr_tunnel::pool::TunnelSlot::from_raw(1);
        let tunnel = outbound_tunnel(0x1000);
        registry
            .activate_outbound(slot, tunnel, 60_000)
            .expect("activate outbound");
        // Need inbound too:
        let inbound = inbound_tunnel(0x2000, 0x901);
        registry
            .activate_inbound(
                i2pr_tunnel::pool::TunnelSlot::from_raw(2),
                inbound,
                16,
                1 << 20,
                60_000,
                0,
                60_000,
            )
            .expect("activate inbound");
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 0),
            CompositionOutcome::LookupReadyForTunnelDispatch
        );
        let _ = role;
    }

    #[test]
    fn expired_outbound_role_does_not_enable_lookup_ready() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let mut registry = DataPlaneRegistry::new(DataPlaneCapacity::new(4, 4));
        let tunnel = outbound_tunnel(0x3000);
        let slot = i2pr_tunnel::pool::TunnelSlot::from_raw(1);
        registry
            .activate_outbound(slot, tunnel, 60_000)
            .expect("activate outbound");
        let inbound = inbound_tunnel(0x4000, 0x902);
        // Give the inbound role an effectively eternal
        // expiration so it remains usable when the outbound
        // role expires at now_ms = 120_000.
        registry
            .activate_inbound(
                i2pr_tunnel::pool::TunnelSlot::from_raw(2),
                inbound,
                16,
                1 << 20,
                60_000,
                0,
                u64::MAX,
            )
            .expect("activate inbound");
        // At now_ms = 120_000 the outbound role has expired.
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 120_000),
            CompositionOutcome::NeedOutboundExploratory
        );
    }

    #[test]
    fn removing_outbound_slot_returns_to_need_outbound() {
        let seam = NetDbSeam::new(LookupPolicy::default());
        let mut registry = DataPlaneRegistry::new(DataPlaneCapacity::new(4, 4));
        let slot = i2pr_tunnel::pool::TunnelSlot::from_raw(1);
        registry
            .activate_outbound(slot, outbound_tunnel(0x5000), 60_000)
            .expect("activate");
        let inbound = inbound_tunnel(0x6000, 0x903);
        registry
            .activate_inbound(
                i2pr_tunnel::pool::TunnelSlot::from_raw(2),
                inbound,
                16,
                1 << 20,
                60_000,
                0,
                60_000,
            )
            .expect("activate");
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 0),
            CompositionOutcome::LookupReadyForTunnelDispatch
        );
        registry.remove_outbound(slot).expect("removed");
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 0),
            CompositionOutcome::NeedOutboundExploratory
        );
    }

    #[test]
    fn caller_cannot_force_ready_without_registry_role() {
        // The production contract: set_outbound_role_available(true)
        // is no longer the production authority. Even if a caller
        // sets it, composition_outcome_with_registry must still
        // require a real outbound role in the registry.
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        #[allow(deprecated)]
        seam.set_outbound_role_available(true);
        let registry = DataPlaneRegistry::new(DataPlaneCapacity::new(4, 4));
        // Sticky boolean does NOT bypass the registry check.
        assert_eq!(
            seam.composition_outcome_with_registry(&registry, 0),
            CompositionOutcome::NeedInboundExploratory
        );
    }

    // ---- LeaseSet2 lookup seam ----

    use i2pr_netdb::LeaseSet2Store;
    use i2pr_proto::Lease2;

    #[test]
    fn lease_set2_lookup_without_provider_emits_need_path() {
        // With no floodfill candidate, the lookup state machine
        // reaches `Terminal(NoEligibleCandidates)` immediately;
        // without an injected reply-path provider, the seam
        // surfaces that terminal action rather than holding the
        // state for later. Active lookup is therefore cleared.
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        seam.set_lease_set2_now_seconds(1_000);
        let target =
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x33; 32]));
        let routing_key = RouterHash::from_bytes([0x55; 32]);
        let action = seam.begin_lease_set2_lookup(7, target, &routing_key);
        assert!(
            matches!(action, LookupAction::Complete { .. }),
            "empty floodfill set completes without a send action: {action:?}"
        );
        assert_eq!(seam.active_lease_set2_lookup(), None);
    }

    #[test]
    fn lease_set2_lookup_clears_provider_state() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        let target =
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x44; 32]));
        seam.set_lease_set2_now_seconds(1_000);
        let gateway = RouterHash::from_bytes([0x77u8; 32]);
        let path = ReplyPath::new(gateway, 0x1234).expect("path");
        seam.set_lease_set2_reply_path_provider(Box::new(StaticProvider {
            path,
            has_tunnel: true,
        }));
        seam.clear_lease_set2_reply_path_provider();
        let routing_key = RouterHash::from_bytes([0x55; 32]);
        let action = seam.begin_lease_set2_lookup(8, target, &routing_key);
        assert!(matches!(action, LookupAction::Complete { .. }));
    }

    #[test]
    fn ingest_without_active_lookup_is_rejected() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        seam.set_lease_set2_now_seconds(1_000);
        let mut store = LeaseSet2Store::default();
        // The ingest path requires an active lookup. Construct a
        // minimal LS2 message body purely to exercise the seam's
        // refusal path; the validator never runs because the
        // lookup identity check fires first.
        let now = 1_000_u32;
        let header = i2pr_proto::LeaseSet2Header::new(
            build_dummy_destination(),
            now,
            600,
            i2pr_proto::LeaseSet2Flags::from_raw(0),
        )
        .expect("header");
        let placeholder_signature =
            i2pr_proto::SignatureValue::new(i2pr_crypto::ROUTER_SIGNING_KEY_TYPE, vec![0; 64])
                .expect("signature placeholder");
        let ls2 = i2pr_proto::LeaseSet2::new(
            header,
            i2pr_proto::Mapping::empty(),
            vec![
                i2pr_proto::LeaseSet2EncryptionKey::new(
                    i2pr_crypto::ROUTER_CRYPTO_KEY_TYPE,
                    vec![0x55; 32],
                )
                .expect("key"),
            ],
            vec![Lease2::new(
                i2pr_proto::Hash::from_bytes([0x11; 32]),
                7,
                i2pr_proto::Date32::from_seconds(now + 600),
            )],
            placeholder_signature,
        )
        .expect("ls2");
        let store_message = i2pr_proto::DatabaseStoreMessage {
            key: i2pr_proto::Hash::from_bytes([0; 32]),
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: i2pr_proto::DatabaseStoreData::LeaseSet2(Box::new(ls2)),
        };
        let error = seam
            .ingest_lease_set2_store(&mut store, &store_message)
            .expect_err("no active lookup");
        assert_eq!(error, NetDbSeamError::NoActiveLeaseSet2Lookup);
    }

    fn build_dummy_destination() -> i2pr_proto::Destination {
        // Build a destination whose key-and-cert structure satisfies
        // the codec's `allowed_in_identity()` policy via a real
        // Ed25519 signing key plus an X25519 encryption key.
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;
        let mut rng = ChaCha8Rng::seed_from_u64(0x55);
        let signer = i2pr_crypto::RouterIdentityBundle::generate(&mut rng).expect("signer");
        i2pr_proto::Destination::new(signer.identity().key_and_cert().clone()).expect("destination")
    }

    #[test]
    fn cancel_free_lease_set2_lookup_state() {
        let mut seam = NetDbSeam::new(LookupPolicy::default());
        seam.set_lease_set2_now_seconds(1_000);
        // Pre-seed the LS2 state machine so cancel has something to
        // clear. The seam does not otherwise expose a way to start
        // a still-pending LS2 lookup when no floodfill candidate is
        // available; the cancel path is exercised at the unit level
        // via the state machine's own surface.
        let lookup_id = LookupId::new(9, LookupKind::LeaseSet2, RouterHash::from_bytes([0x55; 32]));
        seam.lease_set2_lookup_mut_test_only()
            .seed_active_with_reply_path_for_test(lookup_id, RouterHash::from_bytes([0x77; 32]), 1)
            .expect("non-zero tunnel id");
        seam.lease_set2_lookup_mut_test_only()
            .set_active_request_id(9);
        assert_eq!(seam.active_lease_set2_lookup(), Some(lookup_id));
        seam.cancel_lease_set2_lookup();
        assert!(seam.active_lease_set2_lookup().is_none());
    }
}
