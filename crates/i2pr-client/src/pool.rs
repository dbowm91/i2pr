//! Destination-owned tunnel pool policy.
//!
//! Destination policy requires destination-specific pool ownership without forking
//! tunnel cryptography or the data plane. The pool below reuses the shared
//! bounded container [`BoundedTunnelPool`] from `i2pr-tunnel` (the exploratory
//! pool's slot lifetime, expiry, activation ownership, and failure accounting)
//! and layers destination policy on top. Only real one-shot
//! [`EstablishedMaterial`] is accepted; there is no production placeholder
//! path.

use std::collections::BTreeMap;

use i2pr_proto::Hash;
use i2pr_tunnel::pool::ActivationError;
use i2pr_tunnel::{
    BoundedTunnelPool, EstablishedMaterial, EstablishedTunnel, LocalZeroHopInbound,
    LocalZeroHopOutbound, PoolFullError, RegisterError, RegisterOutcome, RegistrationError,
    TunnelDirection, TunnelId, TunnelSlot, TunnelState, ZeroHopError,
};

use crate::config::{DestinationConfig, DestinationConfigError};

/// Public routing metadata for one usable destination inbound tunnel.
///
/// This is exactly the non-secret data a `Lease2` advertises. Secret tunnel
/// layer keys never reach this struct.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InboundLeaseSource {
    slot: TunnelSlot,
    gateway: Hash,
    gateway_receive_tunnel_id: u32,
    tunnel_expires_seconds: u64,
    advertised_expires_seconds: u64,
}

impl InboundLeaseSource {
    /// Constructs a lease source from explicit parts. Used by the
    /// destination pool for both remote and local zero-hop entries.
    pub const fn from_parts(
        slot: TunnelSlot,
        gateway: Hash,
        gateway_receive_tunnel_id: u32,
        tunnel_expires_seconds: u64,
        advertised_expires_seconds: u64,
    ) -> Self {
        Self {
            slot,
            gateway,
            gateway_receive_tunnel_id,
            tunnel_expires_seconds,
            advertised_expires_seconds,
        }
    }

    /// Pool slot that owns the tunnel.
    pub const fn slot(&self) -> TunnelSlot {
        self.slot
    }

    /// Inbound gateway router hash advertised in the `Lease2`.
    pub const fn gateway(&self) -> Hash {
        self.gateway
    }

    /// Inbound gateway receive tunnel id advertised in the `Lease2`.
    pub const fn gateway_receive_tunnel_id(&self) -> u32 {
        self.gateway_receive_tunnel_id
    }

    /// Real tunnel usability deadline in seconds.
    pub const fn tunnel_expires_seconds(&self) -> u64 {
        self.tunnel_expires_seconds
    }

    /// Advertised lease end date in seconds. Always strictly less than
    /// [`Self::tunnel_expires_seconds`] whenever the configured publication
    /// margin is nonzero, and never greater than it.
    pub const fn advertised_expires_seconds(&self) -> u64 {
        self.advertised_expires_seconds
    }
}

/// Disposition of a bounded destination build failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildFailureDisposition {
    /// The destination may schedule another bounded replacement attempt.
    RetryPermitted {
        /// Number of consecutive failures observed so far.
        consecutive_failures: u16,
    },
    /// The configured failure threshold was reached; replacement is paused
    /// until a successful registration resets the counter.
    Exhausted {
        /// Number of consecutive failures observed so far.
        consecutive_failures: u16,
    },
}

/// Bounded destination tunnel pool.
#[derive(Debug)]
pub struct DestinationTunnelPool {
    config: DestinationConfig,
    inner: BoundedTunnelPool,
    consecutive_failures: u16,
    zero_hop_inbound: Option<(TunnelSlot, LocalZeroHopInbound)>,
    zero_hop_outbound: Option<(TunnelSlot, LocalZeroHopOutbound)>,
    next_zero_hop_slot: u32,
    /// Cumulative standby-to-base promotions since construction or
    /// the last [`Self::release_all`].
    standby_promotions: u64,
    /// Pool slot to local inbound endpoint receive tunnel id, for
    /// every live remote or zero-hop inbound registration. The
    /// shared pool registrations are keyed by the creator tunnel
    /// id, which is a distinct allocator draw from the local
    /// endpoint id the data plane and the owner table key on
    /// (mixing the two deafened all tunneled service inbound after
    /// the first pool refresh). This map is the
    /// single durable translation; it is maintained on every
    /// insert and every removal path.
    inbound_local_receive: BTreeMap<TunnelSlot, TunnelId>,
}

impl DestinationTunnelPool {
    /// Constructs a destination pool from the bounded destination policy.
    pub fn new(config: DestinationConfig) -> Result<Self, DestinationPoolError> {
        let pool_config = config
            .pool_config()
            .map_err(|error| DestinationPoolError::Configuration(Box::new(error)))?;
        Ok(Self {
            config,
            inner: BoundedTunnelPool::new(pool_config),
            consecutive_failures: 0,
            zero_hop_inbound: None,
            zero_hop_outbound: None,
            // Zero-hop slots live in a disjoint namespace so they can
            // never alias a remote pool slot. Remote slots allocate
            // from zero upward; zero-hop allocates from 0x4000_0000.
            next_zero_hop_slot: 0x4000_0000,
            standby_promotions: 0,
            inbound_local_receive: BTreeMap::new(),
        })
    }

    /// Returns the destination policy backing this pool.
    pub const fn config(&self) -> DestinationConfig {
        self.config
    }

    /// Allocates the next zero-hop slot identifier.
    fn alloc_zero_hop_slot(&mut self) -> TunnelSlot {
        let slot = TunnelSlot::from_raw(self.next_zero_hop_slot);
        self.next_zero_hop_slot = self.next_zero_hop_slot.saturating_add(1);
        slot
    }

    /// Registers one bounded local zero-hop inbound tunnel.
    ///
    /// The gateway must be the actual local router hash; the tunnel id
    /// must be fresh, non-zero, and non-sentinel. Capacity follows the
    /// destination inbound target: a second distinct inbound entry is
    /// rejected once the combined remote + zero-hop inbound count
    /// reaches the target. A duplicate tunnel id is idempotent per the
    /// existing pool policy.
    pub fn register_local_zero_hop_inbound(
        &mut self,
        entry: LocalZeroHopInbound,
        now_seconds: u64,
    ) -> Result<TunnelSlot, DestinationPoolError> {
        if !entry.is_usable(now_seconds) {
            return Err(DestinationPoolError::Register(
                DestinationPoolRegisterError::from("zero-hop inbound already expired"),
            ));
        }
        // Duplicate tunnel id is idempotent.
        if let Some((slot, existing)) = &self.zero_hop_inbound
            && existing.receive_tunnel() == entry.receive_tunnel()
        {
            let _ = existing;
            return Ok(*slot);
        }
        // Also check remote registrations for aliasing.
        for registration in self.inner.inbound_registrations() {
            if registration.tunnel_id() == entry.receive_tunnel() {
                return Err(DestinationPoolError::Register(
                    DestinationPoolRegisterError::from(
                        "zero-hop tunnel id aliases an active remote route",
                    ),
                ));
            }
        }
        let combined =
            self.inner.inbound_len() + usize::from(self.zero_hop_inbound.is_some() as u8);
        if combined >= usize::from(self.config.inbound_target()) {
            return Err(DestinationPoolError::Register(
                DestinationPoolRegisterError::from("destination inbound pool full"),
            ));
        }
        let slot = self.alloc_zero_hop_slot();
        self.zero_hop_inbound = Some((slot, entry));
        self.inbound_local_receive
            .insert(slot, entry.receive_tunnel());
        self.consecutive_failures = 0;
        Ok(slot)
    }

    /// Registers one bounded local zero-hop outbound path.
    ///
    /// The entry is the destination tunnel product's local route, not a
    /// fabricated transport peer. Local cross-destination routing may
    /// continue to use the shortcut; this entry makes
    /// [`Self::is_usable`] honest about the outbound route.
    pub fn register_local_zero_hop_outbound(
        &mut self,
        entry: LocalZeroHopOutbound,
        now_seconds: u64,
    ) -> Result<TunnelSlot, DestinationPoolError> {
        if !entry.is_usable(now_seconds) {
            return Err(DestinationPoolError::Register(
                DestinationPoolRegisterError::from("zero-hop outbound already expired"),
            ));
        }
        if let Some((slot, existing)) = &self.zero_hop_outbound
            && existing.local_route() == entry.local_route()
        {
            let _ = existing;
            return Ok(*slot);
        }
        let combined =
            self.inner.outbound_len() + usize::from(self.zero_hop_outbound.is_some() as u8);
        if combined >= usize::from(self.config.outbound_target()) {
            return Err(DestinationPoolError::Register(
                DestinationPoolRegisterError::from("destination outbound pool full"),
            ));
        }
        let slot = self.alloc_zero_hop_slot();
        self.zero_hop_outbound = Some((slot, entry));
        self.consecutive_failures = 0;
        Ok(slot)
    }

    /// Returns the local zero-hop inbound entry when present.
    pub const fn zero_hop_inbound(&self) -> Option<(TunnelSlot, LocalZeroHopInbound)> {
        match &self.zero_hop_inbound {
            Some((slot, entry)) => Some((*slot, *entry)),
            None => None,
        }
    }

    /// Returns the local zero-hop outbound entry when present.
    pub const fn zero_hop_outbound(&self) -> Option<(TunnelSlot, LocalZeroHopOutbound)> {
        match &self.zero_hop_outbound {
            Some((slot, entry)) => Some((*slot, *entry)),
            None => None,
        }
    }

    /// Registers real inbound established material.
    pub fn register_inbound(
        &mut self,
        established: EstablishedMaterial,
        now_seconds: u64,
    ) -> Result<TunnelSlot, DestinationPoolError> {
        if established.direction() != TunnelDirection::Inbound {
            return Err(DestinationPoolError::DirectionMismatch {
                expected: TunnelDirection::Inbound,
            });
        }
        // Capture the local endpoint receive id before the material
        // moves into the shared pool.
        let local_receive = established.local_inbound_receive();
        let outcome = self
            .inner
            .register_inbound_with_material(established, now_seconds)
            .map_err(DestinationPoolError::from)?;
        // The shared pool keys registrations by the creator tunnel
        // id, which never reaches the data plane or the owner
        // table; record the local endpoint id from the pre-move
        // material so refresh/eviction translate slots without
        // mixing the namespaces. Insert-if-absent: a
        // duplicate registration names an already-mapped slot.
        self.inbound_local_receive
            .entry(outcome.slot())
            .or_insert(local_receive);
        self.consecutive_failures = 0;
        Ok(outcome.slot())
    }

    /// Registers real outbound established material.
    pub fn register_outbound(
        &mut self,
        established: EstablishedMaterial,
        now_seconds: u64,
    ) -> Result<TunnelSlot, DestinationPoolError> {
        if established.direction() != TunnelDirection::Outbound {
            return Err(DestinationPoolError::DirectionMismatch {
                expected: TunnelDirection::Outbound,
            });
        }
        let outcome = self
            .inner
            .register_outbound_with_material(established, now_seconds)
            .map_err(DestinationPoolError::from)?;
        self.consecutive_failures = 0;
        Ok(outcome.slot())
    }

    /// Advances the pool's deterministic view of time and returns the slots
    /// evicted because their tunnels expired. Zero-hop entries expire
    /// through the same deterministic clock and are removed so the
    /// lease source disappears.
    ///
    /// Remote evictions that standby tunnels cover count
    /// as standby promotions (a standby moves into base coverage).
    pub fn advance_time(&mut self, now_seconds: u64) -> Vec<TunnelSlot> {
        let standby_in_before = self.standby_inbound();
        let standby_out_before = self.standby_outbound();
        let inbound_before = self.inner.inbound_len();
        let outbound_before = self.inner.outbound_len();
        let mut evicted = self.inner.advance_time(now_seconds);
        for slot in &evicted {
            self.inbound_local_receive.remove(slot);
        }
        if let Some((slot, entry)) = &self.zero_hop_inbound
            && !entry.is_usable(now_seconds)
        {
            evicted.push(*slot);
            self.zero_hop_inbound = None;
        }
        if let Some((slot, entry)) = &self.zero_hop_outbound
            && !entry.is_usable(now_seconds)
        {
            evicted.push(*slot);
            self.zero_hop_outbound = None;
        }
        let inbound_lost = inbound_before.saturating_sub(self.inner.inbound_len());
        let outbound_lost = outbound_before.saturating_sub(self.inner.outbound_len());
        self.standby_promotions = self.standby_promotions.saturating_add(
            (inbound_lost.min(standby_in_before) as u64)
                .saturating_add(outbound_lost.min(standby_out_before) as u64),
        );
        evicted
    }

    /// Records a bounded destination build/replacement failure.
    pub fn note_build_failure(&mut self) -> BuildFailureDisposition {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= self.config.failure_threshold() {
            BuildFailureDisposition::Exhausted {
                consecutive_failures: self.consecutive_failures,
            }
        } else {
            BuildFailureDisposition::RetryPermitted {
                consecutive_failures: self.consecutive_failures,
            }
        }
    }

    /// Number of consecutive build/replacement failures since the last
    /// successful registration.
    pub const fn consecutive_failures(&self) -> u16 {
        self.consecutive_failures
    }

    /// Whether bounded replacement is paused because the failure threshold was
    /// reached.
    pub const fn replacement_paused(&self) -> bool {
        self.consecutive_failures >= self.config.failure_threshold()
    }

    /// Marks a slot failed, removing it and incrementing the bounded failure
    /// counter. Zero-hop slots are removed from the zero-hop tables.
    ///
    /// Losing a remote slot while standby tunnels are held
    /// counts one standby promotion (a standby moves into base
    /// coverage, so usability computed on the base target is
    /// preserved). Deliberate [`Self::remove`] capacity changes do
    /// not promote.
    pub fn mark_failed(&mut self, slot: TunnelSlot) -> bool {
        if let Some((stored, _)) = &self.zero_hop_inbound
            && *stored == slot
        {
            self.zero_hop_inbound = None;
            self.inbound_local_receive.remove(&slot);
            let _ = self.note_build_failure();
            return true;
        }
        if let Some((stored, _)) = &self.zero_hop_outbound
            && *stored == slot
        {
            self.zero_hop_outbound = None;
            let _ = self.note_build_failure();
            return true;
        }
        let standby_in_before = self.standby_inbound();
        let standby_out_before = self.standby_outbound();
        let inbound_before = self.inner.inbound_len();
        let outbound_before = self.inner.outbound_len();
        let removed = self.inner.mark_failed(slot).is_some();
        if removed {
            self.inbound_local_receive.remove(&slot);
            // Exactly one remote slot left; a held standby covers it.
            if inbound_before > self.inner.inbound_len() {
                if standby_in_before > 0 {
                    self.standby_promotions = self.standby_promotions.saturating_add(1);
                }
            } else if outbound_before > self.inner.outbound_len() && standby_out_before > 0 {
                self.standby_promotions = self.standby_promotions.saturating_add(1);
            }
            let _ = self.note_build_failure();
        }
        removed
    }

    /// Removes a slot unconditionally, dropping (and zeroizing) its material.
    /// Zero-hop entries return to baseline.
    pub fn remove(&mut self, slot: TunnelSlot) -> bool {
        if let Some((stored, _)) = &self.zero_hop_inbound
            && *stored == slot
        {
            self.zero_hop_inbound = None;
            self.inbound_local_receive.remove(&slot);
            return true;
        }
        if let Some((stored, _)) = &self.zero_hop_outbound
            && *stored == slot
        {
            self.zero_hop_outbound = None;
            return true;
        }
        if self.inner.remove(slot).is_some() {
            self.inbound_local_receive.remove(&slot);
            return true;
        }
        false
    }

    /// Number of registered inbound tunnels (remote + zero-hop).
    pub fn inbound_len(&self) -> usize {
        self.inner.inbound_len() + usize::from(self.zero_hop_inbound.is_some())
    }

    /// Established remote inbound tunnels held ready beyond the base
    /// quantity target. Zero-hop local routes are
    /// not standby: they are not built spares. Standby tunnels
    /// promote automatically when a base tunnel fails or expires
    /// (see [`Self::standby_promotions`]).
    pub fn standby_inbound(&self) -> usize {
        self.inner
            .inbound_len()
            .saturating_sub(usize::from(self.config.inbound_target()))
    }

    /// Established remote outbound tunnels held ready beyond the base
    /// quantity target (standby; see
    /// [`Self::standby_inbound`]).
    pub fn standby_outbound(&self) -> usize {
        self.inner
            .outbound_len()
            .saturating_sub(usize::from(self.config.outbound_target()))
    }

    /// Cumulative standby-to-base promotions since construction or
    /// the last [`Self::release_all`]. Each promotion is one lost
    /// base tunnel a held standby covered, preserving usability
    /// computed on the base target.
    pub const fn standby_promotions(&self) -> u64 {
        self.standby_promotions
    }

    /// Number of registered outbound tunnels (remote + zero-hop).
    pub fn outbound_len(&self) -> usize {
        self.inner.outbound_len() + usize::from(self.zero_hop_outbound.is_some())
    }

    /// Total number of registered tunnels.
    pub fn len(&self) -> usize {
        self.inbound_len() + self.outbound_len()
    }

    /// Whether the pool holds no tunnels.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the pool satisfies the configured minimum usable inbound count
    /// and holds at least one usable outbound tunnel. Zero-hop entries
    /// count as honest local routes; remote-only callers are unaffected.
    pub fn is_usable(&self, now_seconds: u64) -> bool {
        let inbound = self.inbound_lease_sources(now_seconds).len();
        let outbound_usable = self.inner.outbound_len()
            + usize::from(
                self.zero_hop_outbound
                    .as_ref()
                    .is_some_and(|(_, entry)| entry.is_usable(now_seconds)),
            );
        inbound >= usize::from(self.config.minimum_usable_inbound()) && outbound_usable > 0
    }

    /// Returns the public routing metadata for every currently usable inbound
    /// tunnel, in deterministic slot order.
    ///
    /// A tunnel is excluded when it is not `Established`, when its real expiry
    /// has already passed, or when the configured publication margin would
    /// produce a lease that has already ended. A usable local zero-hop
    /// inbound entry is returned as a normal [`InboundLeaseSource`] with
    /// the exact local router hash and registered tunnel id.
    pub fn inbound_lease_sources(&self, now_seconds: u64) -> Vec<InboundLeaseSource> {
        let lifetime = u64::from(self.config.tunnel_lifetime_seconds());
        let margin = u64::from(self.config.lease_publication_margin_seconds());
        let mut sources = Vec::new();
        for registration in self.inner.inbound_registrations() {
            if registration.state() != TunnelState::Established {
                continue;
            }
            let slot = registration.slot();
            let Some(routing) = self.inner.routing(slot) else {
                continue;
            };
            let tunnel_expires = registration.created_at_seconds().saturating_add(lifetime);
            if tunnel_expires <= now_seconds {
                continue;
            }
            let advertised = tunnel_expires.saturating_sub(margin);
            if advertised <= now_seconds {
                continue;
            }
            sources.push(InboundLeaseSource::from_parts(
                slot,
                routing.first_hop_router(),
                routing.first_hop_receive_tunnel().get(),
                tunnel_expires,
                advertised,
            ));
        }
        if let Some((slot, entry)) = &self.zero_hop_inbound
            && entry.is_usable(now_seconds)
        {
            let tunnel_expires = entry.expires_seconds();
            if tunnel_expires > now_seconds {
                let advertised = tunnel_expires.saturating_sub(margin);
                if advertised > now_seconds {
                    sources.push(InboundLeaseSource::from_parts(
                        *slot,
                        entry.gateway(),
                        entry.receive_tunnel().get(),
                        tunnel_expires,
                        advertised,
                    ));
                }
            }
        }
        sources.sort_by_key(|source| source.slot.get());
        sources
    }

    /// Number of inbound tunnels whose advertised lease still outlives the
    /// rotation horizon at `now_seconds`.
    ///
    /// A tunnel whose advertised lease ends inside the rotation window
    /// cannot carry the lease the destination keeps advertising for the
    /// next cycle: the advertised lease would die before the replacement
    /// exists. The replenishment counts only the tunnels that still
    /// cover the rotation horizon, so the replacement is built while the
    /// old tunnel is still alive and the destination never has an
    /// unresolvable gap.
    ///
    /// The count is bounded by the pool's own inbound registrations; the
    /// zero-hop local route counts when its own advertised lease covers
    /// the horizon.
    pub fn inbound_lease_covering_count(&self, now_seconds: u64) -> usize {
        let lifetime = u64::from(self.config.tunnel_lifetime_seconds());
        let margin = u64::from(self.config.lease_publication_margin_seconds());
        let horizon =
            now_seconds.saturating_add(u64::from(self.config.lease_rotation_margin_seconds()));
        let mut covering = 0usize;
        for registration in self.inner.inbound_registrations() {
            if registration.state() != TunnelState::Established {
                continue;
            }
            let tunnel_expires = registration.created_at_seconds().saturating_add(lifetime);
            if tunnel_expires.saturating_sub(margin) > horizon {
                covering = covering.saturating_add(1);
            }
        }
        if let Some((_, entry)) = &self.zero_hop_inbound
            && entry.is_usable(now_seconds)
            && entry.expires_seconds().saturating_sub(margin) > horizon
        {
            covering = covering.saturating_add(1);
        }
        covering
    }

    /// How many more inbound tunnels the pool can still admit.
    ///
    /// The replenishment is bounded by this: a build whose registration
    /// the pool must reject as "pool full" is a wasted tunnel build.
    pub fn inbound_free_capacity(&self) -> usize {
        let capacity = usize::from(self.config.pool_inbound_capacity());
        let established = self
            .inner
            .inbound_registrations()
            .iter()
            .filter(|registration| registration.state() == TunnelState::Established)
            .count();
        capacity.saturating_sub(established)
    }

    /// Returns the active remote outbound registrations in stable slot order.
    pub fn outbound_registrations(&self) -> Vec<i2pr_tunnel::TunnelRegistration> {
        self.inner.outbound_registrations()
    }

    /// Returns active remote inbound registrations in stable slot order.
    pub fn inbound_registrations(&self) -> Vec<i2pr_tunnel::TunnelRegistration> {
        self.inner.inbound_registrations()
    }

    /// Returns one remote pool registration by slot.
    pub fn registration(&self, slot: TunnelSlot) -> Option<&i2pr_tunnel::TunnelRegistration> {
        self.inner.registration(slot)
    }

    /// Returns established material until it has been transferred to the
    /// data-plane role owner.
    pub fn established(&self, slot: TunnelSlot) -> Option<&EstablishedMaterial> {
        self.inner.established(slot)
    }

    /// Returns public routing metadata for one registered remote slot.
    pub fn routing(&self, slot: TunnelSlot) -> Option<&i2pr_tunnel::pool::PublicTunnelRouting> {
        self.inner.routing(slot)
    }

    /// Transfers one registered tunnel's secret material to its data-plane
    /// role owner while retaining this pool's registration and routing facts.
    /// The slot remains the authoritative capacity, expiry, and LeaseSet owner.
    pub fn activate(&mut self, slot: TunnelSlot) -> Result<EstablishedTunnel, ActivationError> {
        self.inner.activate(slot)
    }

    /// Releases every pool registration, returning the number of slots
    /// dropped. Established material is zeroized by its own `Drop` impl.
    /// Zero-hop entries return to baseline.
    pub fn release_all(&mut self) -> usize {
        let mut slots: Vec<TunnelSlot> = self
            .inner
            .inbound_registrations()
            .into_iter()
            .map(|registration| registration.slot())
            .collect();
        slots.extend(
            self.inner
                .outbound_registrations()
                .into_iter()
                .map(|registration| registration.slot()),
        );
        let mut released = 0;
        for slot in slots {
            if self.inner.remove(slot).is_some() {
                released += 1;
            }
        }
        if self.zero_hop_inbound.take().is_some() {
            released += 1;
        }
        if self.zero_hop_outbound.take().is_some() {
            released += 1;
        }
        self.inbound_local_receive.clear();
        self.consecutive_failures = 0;
        self.standby_promotions = 0;
        released
    }

    /// Returns the local inbound endpoint receive tunnel id bound to
    /// the supplied pool slot, when the slot holds a live remote or
    /// zero-hop inbound registration. The shared pool registrations
    /// key on the creator tunnel id; this is the durable
    /// translation to the id the data plane, the owner table, and
    /// the bridge key on. Returns `None` for unknown,
    /// outbound, or already-removed slots.
    pub fn inbound_local_receive(&self, slot: TunnelSlot) -> Option<TunnelId> {
        self.inbound_local_receive.get(&slot).copied()
    }
}

/// Rejection detail surfaced through [`DestinationPoolError::Register`].
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum DestinationPoolRegisterError {
    /// Pool-specific ad hoc rejection text.
    #[error("{0}")]
    Message(String),
    /// Zero-hop construction rejected the entry.
    #[error("{0}")]
    ZeroHop(#[from] ZeroHopError),
    /// The shared pool is at capacity for the requested direction.
    #[error("{0}")]
    PoolFull(#[from] PoolFullError),
    /// The registration failed validation before the pool accepted it.
    #[error("{0}")]
    InvalidRegistration(#[from] RegistrationError),
}

impl From<RegisterError> for DestinationPoolRegisterError {
    fn from(error: RegisterError) -> Self {
        match error {
            RegisterError::Full { kind, .. } => Self::PoolFull(kind),
            RegisterError::Invalid(inner) => Self::InvalidRegistration(inner),
        }
    }
}

impl From<&'static str> for DestinationPoolRegisterError {
    fn from(message: &'static str) -> Self {
        Self::Message(message.to_owned())
    }
}

impl From<String> for DestinationPoolRegisterError {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

/// Typed destination pool failures.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DestinationPoolError {
    /// The destination policy could not be projected onto the shared bounded
    /// pool configuration.
    #[error("destination pool configuration rejected: {0}")]
    Configuration(Box<i2pr_tunnel::ExploratoryConfigError>),
    /// The destination policy itself was rejected.
    #[error("destination configuration rejected: {0}")]
    Policy(#[from] DestinationConfigError),
    /// Material for the wrong direction was offered.
    #[error("established material direction mismatch, expected {expected:?}")]
    DirectionMismatch {
        /// The direction the call site required.
        expected: TunnelDirection,
    },
    /// The bounded pool rejected the registration.
    #[error("destination pool registration rejected: {0}")]
    Register(#[from] DestinationPoolRegisterError),
}

impl From<RegisterError> for DestinationPoolError {
    fn from(error: RegisterError) -> Self {
        Self::Register(error.into())
    }
}

/// Convenience accessor that mirrors [`RegisterOutcome::slot`] for callers that
/// only need the slot identifier.
pub const fn outcome_slot(outcome: &RegisterOutcome) -> TunnelSlot {
    match outcome {
        RegisterOutcome::Inserted { slot, .. } | RegisterOutcome::Duplicate { slot } => *slot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{established_inbound, established_outbound};

    fn pool() -> DestinationTunnelPool {
        DestinationTunnelPool::new(DestinationConfig::balanced()).expect("pool")
    }

    #[test]
    fn inbound_material_yields_gateway_and_receive_tunnel_id() {
        let mut pool = pool();
        let material = established_inbound(11).expect("established material");
        let expected_gateway = material.inbound_gateway().0.hash();
        let expected_tunnel = material.inbound_gateway().1.get();
        pool.register_inbound(material, 1_000).expect("register");
        let sources = pool.inbound_lease_sources(1_000);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].gateway(), expected_gateway);
        assert_eq!(sources[0].gateway_receive_tunnel_id(), expected_tunnel);
    }

    #[test]
    fn advertised_expiry_never_exceeds_tunnel_expiry() {
        let mut pool = pool();
        pool.register_inbound(
            established_inbound(12).expect("established material"),
            1_000,
        )
        .expect("register");
        let source = pool.inbound_lease_sources(1_000)[0];
        let lifetime = u64::from(DestinationConfig::balanced().tunnel_lifetime_seconds());
        assert_eq!(source.tunnel_expires_seconds(), 1_000 + lifetime);
        assert!(source.advertised_expires_seconds() < source.tunnel_expires_seconds());
        assert_eq!(
            source.advertised_expires_seconds(),
            source.tunnel_expires_seconds()
                - u64::from(DestinationConfig::balanced().lease_publication_margin_seconds())
        );
    }

    #[test]
    fn expired_or_failed_tunnel_is_not_advertised() {
        let mut pool = pool();
        let slot = pool
            .register_inbound(established_inbound(13).expect("established material"), 0)
            .expect("register");
        assert_eq!(pool.inbound_lease_sources(0).len(), 1);
        let lifetime = u64::from(DestinationConfig::balanced().tunnel_lifetime_seconds());
        // Inside the publication margin the lease is already withheld.
        assert!(pool.inbound_lease_sources(lifetime - 1).is_empty());
        assert_eq!(pool.advance_time(lifetime), vec![slot]);
        assert!(pool.inbound_lease_sources(lifetime).is_empty());

        let mut second = pool_with_one_inbound(14);
        let slot = second.inbound_lease_sources(0)[0].slot();
        assert!(second.mark_failed(slot));
        assert!(second.inbound_lease_sources(0).is_empty());
        assert_eq!(second.consecutive_failures(), 1);
    }

    fn pool_with_one_inbound(seed: u64) -> DestinationTunnelPool {
        let mut pool = pool();
        pool.register_inbound(established_inbound(seed).expect("established material"), 0)
            .expect("register");
        pool
    }

    #[test]
    fn inbound_covering_count_withdraws_a_tunnel_inside_the_rotation_window() {
        // Regression: the replenishment must count the
        // tunnels whose advertised lease still outlives the rotation
        // horizon, so the replacement is built while the old tunnel is
        // still alive. Counting the raw registration instead left the
        // advertised lease to die before the replacement existed, and the
        // rotation had nothing better to publish.
        let mut pool = pool();
        pool.register_inbound(established_inbound(31).expect("established material"), 0)
            .expect("register");
        let lifetime = u64::from(DestinationConfig::balanced().tunnel_lifetime_seconds());
        let publication =
            u64::from(DestinationConfig::balanced().lease_publication_margin_seconds());
        let rotation = u64::from(DestinationConfig::balanced().lease_rotation_margin_seconds());
        // The advertised lease ends at `lifetime - publication`. The
        // tunnel stops covering the horizon `rotation` seconds earlier.
        assert_eq!(pool.inbound_lease_covering_count(0), 1);
        let horizon_start = lifetime - publication - rotation;
        assert_eq!(pool.inbound_lease_covering_count(horizon_start - 1), 1);
        assert_eq!(
            pool.inbound_lease_covering_count(horizon_start),
            0,
            "a tunnel inside the rotation window no longer covers the target"
        );
        assert_eq!(pool.inbound_lease_covering_count(horizon_start + 1), 0);
        // The tunnel is still registered and still usable while its
        // advertised lease lives: the withdrawal is a *replenishment*
        // signal, not an eviction.
        assert_eq!(pool.inbound_registrations().len(), 1);
        assert_eq!(pool.inbound_lease_sources(horizon_start).len(), 1);
    }

    #[test]
    fn inbound_covering_count_ignores_withdrawn_and_failed_tunnels() {
        let mut pool = pool();
        pool.register_inbound(established_inbound(32).expect("established material"), 0)
            .expect("register");
        let slot = pool.inbound_lease_sources(0)[0].slot();
        assert!(pool.mark_failed(slot));
        assert_eq!(pool.inbound_lease_covering_count(0), 0);
    }

    #[test]
    fn destination_pool_register_error_variants_are_typed() {
        assert!(matches!(
            DestinationPoolRegisterError::from(ZeroHopError::ZeroTunnelId),
            DestinationPoolRegisterError::ZeroHop(ZeroHopError::ZeroTunnelId)
        ));
    }

    #[test]
    fn direction_mismatch_is_rejected() {
        let mut pool = pool();
        let error = pool
            .register_inbound(established_outbound(15).expect("established material"), 0)
            .expect_err("mismatch");
        assert!(matches!(
            error,
            DestinationPoolError::DirectionMismatch {
                expected: TunnelDirection::Inbound
            }
        ));
        let error = pool
            .register_outbound(established_inbound(16).expect("established material"), 0)
            .expect_err("mismatch");
        assert!(matches!(
            error,
            DestinationPoolError::DirectionMismatch {
                expected: TunnelDirection::Outbound
            }
        ));
    }

    #[test]
    fn build_failures_are_bounded_and_reset_on_success() {
        let config =
            DestinationConfig::try_new(2, 2, 1, 2, 0, 0, false, 600, 2, 2, 64, 1024, 60, 120)
                .expect("config");
        let mut pool = DestinationTunnelPool::new(config).expect("pool");
        assert_eq!(
            pool.note_build_failure(),
            BuildFailureDisposition::RetryPermitted {
                consecutive_failures: 1
            }
        );
        assert_eq!(
            pool.note_build_failure(),
            BuildFailureDisposition::Exhausted {
                consecutive_failures: 2
            }
        );
        assert!(pool.replacement_paused());
        pool.register_inbound(established_inbound(17).expect("established material"), 0)
            .expect("register");
        assert_eq!(pool.consecutive_failures(), 0);
        assert!(!pool.replacement_paused());
    }

    #[test]
    fn usability_requires_minimum_inbound_and_one_outbound() {
        let mut pool = pool();
        assert!(!pool.is_usable(0));
        pool.register_inbound(established_inbound(18).expect("established material"), 0)
            .expect("register");
        assert!(!pool.is_usable(0));
        pool.register_outbound(established_outbound(19).expect("established material"), 0)
            .expect("register");
        assert!(pool.is_usable(0));
    }

    #[test]
    fn standby_tunnels_promote_on_primary_failure() {
        // Base target 2 plus backup 2 holds two standby
        // inbound tunnels; failing base tunnels promotes standby
        // (usability on the base target preserved) while failures
        // still count toward the replacement threshold. One replacement
        // headroom slot past base plus backup exists because the
        // tunnel that replaces an expiring lease has to be admissible
        // while that lease's tunnel is still alive.
        let config =
            DestinationConfig::try_new(2, 2, 1, 2, 2, 0, false, 600, 2, 8, 64, 1024, 60, 120)
                .expect("config");
        let mut pool = DestinationTunnelPool::new(config).expect("pool");
        for seed in [31, 32, 33, 34] {
            pool.register_inbound(established_inbound(seed).expect("established material"), 0)
                .expect("register");
        }
        for seed in [35, 36] {
            pool.register_outbound(established_outbound(seed).expect("established material"), 0)
                .expect("register");
        }
        assert_eq!(pool.standby_inbound(), 2);
        assert_eq!(pool.standby_outbound(), 0);
        assert_eq!(pool.standby_promotions(), 0);
        assert!(pool.is_usable(0));
        // The effective target plus the replacement headroom
        // bounds registration: one more inbound tunnel stands by, and
        // the next has nowhere to stand by.
        assert!(
            pool.register_inbound(established_inbound(37).expect("established material"), 0)
                .is_ok(),
            "the replacement headroom admits one tunnel past base plus backup"
        );
        assert!(
            pool.register_inbound(established_inbound(38).expect("established material"), 0)
                .is_err(),
            "registration past base plus backup plus the replacement headroom must fail"
        );
        // Fail two base tunnels: both promote, usability holds,
        // and both failures count toward the threshold.
        for _ in 0..2 {
            let slot = pool.inbound_lease_sources(0)[0].slot();
            assert!(pool.mark_failed(slot));
        }
        assert_eq!(pool.standby_promotions(), 2);
        assert_eq!(pool.standby_inbound(), 1);
        assert!(pool.is_usable(0));
        assert_eq!(pool.consecutive_failures(), 2);
        assert!(!pool.replacement_paused());
        // Fail the remaining inbound tunnels: no standby left, so no
        // further promotion beyond the one the headroom slot still
        // covered, and usability is lost.
        while !pool.inbound_lease_sources(0).is_empty() {
            let slot = pool.inbound_lease_sources(0)[0].slot();
            assert!(pool.mark_failed(slot));
        }
        assert_eq!(pool.standby_promotions(), 3);
        assert!(!pool.is_usable(0));
    }

    #[test]
    fn standby_expiry_promotes_and_release_resets() {
        // Expiry promotes like failure; release_all
        // returns the pool (and the promotion counter) to baseline.
        let config =
            DestinationConfig::try_new(2, 2, 1, 2, 1, 0, false, 600, 2, 8, 64, 1024, 60, 120)
                .expect("config");
        let mut pool = DestinationTunnelPool::new(config).expect("pool");
        for seed in [41, 42, 43] {
            pool.register_inbound(established_inbound(seed).expect("established material"), 0)
                .expect("register");
        }
        pool.register_outbound(established_outbound(44).expect("established material"), 0)
            .expect("register");
        assert_eq!(pool.standby_inbound(), 1);
        let lifetime = u64::from(DestinationConfig::balanced().tunnel_lifetime_seconds());
        // All three inbound tunnels plus the outbound tunnel expire
        // together; the single held standby promotes once.
        assert_eq!(pool.advance_time(lifetime).len(), 4);
        assert_eq!(pool.standby_promotions(), 1);
        // Every slot already expired, so release drops nothing but
        // still returns the promotion counter to baseline.
        assert_eq!(pool.release_all(), 0);
        assert_eq!(pool.standby_promotions(), 0);
        assert_eq!(pool.standby_inbound(), 0);
    }

    #[test]
    fn release_all_drops_every_slot() {
        let mut pool = pool();
        pool.register_inbound(established_inbound(20).expect("established material"), 0)
            .expect("register");
        pool.register_outbound(established_outbound(21).expect("established material"), 0)
            .expect("register");
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.release_all(), 2);
        assert!(pool.is_empty());
    }

    #[test]
    fn replacement_tunnel_replaces_the_advertised_lease_source() {
        let mut pool = pool();
        let first = pool
            .register_inbound(established_inbound(22).expect("established material"), 0)
            .expect("register");
        let original = pool.inbound_lease_sources(0)[0];
        assert!(pool.remove(first));
        pool.register_inbound(established_inbound(23).expect("established material"), 10)
            .expect("register");
        let replacement = pool.inbound_lease_sources(10)[0];
        assert_ne!(replacement.slot(), original.slot());
        assert_ne!(replacement.gateway(), original.gateway());
    }

    #[test]
    fn group_pool_holds_two_inbound_and_outbound_paths_then_expires_them() {
        let mut pool = pool();
        for seed in 31..33 {
            pool.register_inbound(established_inbound(seed).expect("established material"), 0)
                .expect("register inbound target slot");
            pool.register_outbound(
                established_outbound(seed + 10).expect("established material"),
                0,
            )
            .expect("register outbound target slot");
        }
        assert_eq!(pool.inbound_registrations().len(), 2);
        assert_eq!(pool.outbound_registrations().len(), 2);
        assert_eq!(pool.inbound_lease_sources(0).len(), 2);

        // The inbound pool carries one replacement headroom
        // so the tunnel that replaces an expiring lease can be admitted
        // while that tunnel is still alive. The outbound pool keeps its
        // plain target bound.
        assert!(
            pool.register_inbound(established_inbound(99).expect("established material"), 0)
                .is_ok()
        );
        assert!(
            pool.register_inbound(established_inbound(98).expect("established material"), 0)
                .is_err(),
            "the replacement headroom admits exactly one tunnel"
        );
        assert!(
            pool.register_outbound(established_outbound(100).expect("established material"), 0)
                .is_err()
        );

        let evicted = pool.advance_time(u64::from(pool.config().tunnel_lifetime_seconds()));
        assert_eq!(evicted.len(), 5);
        assert!(pool.inbound_registrations().is_empty());
        assert!(pool.outbound_registrations().is_empty());
        assert!(pool.inbound_lease_sources(u64::MAX).is_empty());
    }

    /// The pool records the local endpoint receive id
    /// per inbound slot, distinct from the creator id the shared
    /// registrations key on. The data plane, the owner table, and
    /// the bridge all key on the local id; this translation is what
    /// keeps refresh/eviction in the right namespace.
    #[test]
    fn inbound_slot_maps_to_local_endpoint_receive_id() {
        let mut pool = pool();
        let material = established_inbound(40).expect("established material");
        let creator = material.creator_tunnel_id();
        let local = material.local_inbound_receive();
        assert_ne!(creator, local, "fixture must exercise distinct namespaces");
        let slot = pool.register_inbound(material, 0).expect("register");
        assert_eq!(pool.inbound_local_receive(slot), Some(local));
        // The shared registration still keys on the creator id.
        let registration = pool
            .inbound_registrations()
            .into_iter()
            .find(|registration| registration.slot() == slot)
            .expect("registration");
        assert_eq!(registration.tunnel_id(), creator);
    }

    /// Every removal path drops the local translation:
    /// expiry eviction, explicit failure, unconditional removal,
    /// and full release. A stale translation would resurrect a
    /// dead endpoint id into a later refresh.
    #[test]
    fn inbound_local_translation_cleared_on_every_removal_path() {
        let mut pool = pool();
        let first = pool
            .register_inbound(established_inbound(41).expect("established material"), 0)
            .expect("register");
        let second = pool
            .register_inbound(established_inbound(42).expect("established material"), 0)
            .expect("register");
        assert!(pool.inbound_local_receive(first).is_some());
        assert!(pool.inbound_local_receive(second).is_some());

        assert!(pool.mark_failed(first));
        assert_eq!(pool.inbound_local_receive(first), None);
        assert!(pool.inbound_local_receive(second).is_some());

        assert!(pool.remove(second));
        assert_eq!(pool.inbound_local_receive(second), None);

        let third = pool
            .register_inbound(established_inbound(43).expect("established material"), 0)
            .expect("register");
        assert!(pool.inbound_local_receive(third).is_some());
        let lifetime = u64::from(pool.config().tunnel_lifetime_seconds());
        let evicted = pool.advance_time(lifetime);
        assert!(evicted.contains(&third));
        assert_eq!(pool.inbound_local_receive(third), None);

        let fourth = pool
            .register_inbound(established_inbound(44).expect("established material"), 0)
            .expect("register");
        assert!(pool.inbound_local_receive(fourth).is_some());
        pool.release_all();
        assert_eq!(pool.inbound_local_receive(fourth), None);
    }
}
