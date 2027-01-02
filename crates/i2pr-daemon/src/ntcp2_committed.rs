//! NTCP2's read-only view of the SSU2 runtime's committed RouterInfo.

use std::net::SocketAddr;
use std::sync::Arc;

use i2pr_runtime::{Ntcp2RouterAddress, Ssu2CommittedRouterInfo};
use tokio::sync::watch;

pub(crate) type CommittedOwnerSlot =
    watch::Receiver<Option<watch::Receiver<Ssu2CommittedRouterInfo>>>;

/// The NTCP2 owner supplies identity-bound material independently of the
/// candidate/committed record.
#[derive(Clone)]
pub(crate) struct CommittedNtcp2Reader {
    pub(crate) owner: CommittedOwnerSlot,
    pub(crate) router_hash: [u8; 32],
    pub(crate) static_public: [u8; 32],
    pub(crate) endpoint: Option<SocketAddr>,
    pub(crate) iv: Option<[u8; 16]>,
}

pub(crate) struct CommittedNtcp2Record {
    pub(crate) encoded: Arc<Vec<u8>>,
    generation: u64,
    source: watch::Receiver<Ssu2CommittedRouterInfo>,
}

impl CommittedNtcp2Reader {
    pub(crate) fn current(&self) -> Option<CommittedNtcp2Record> {
        if self.owner.has_changed().is_err() {
            return None;
        }
        let source = self.owner.borrow().as_ref()?.clone();
        if source.has_changed().is_err() {
            return None;
        }
        let snapshot = source.borrow().clone();
        let encoded = snapshot.encoded?;
        let info = i2pr_proto::RouterInfo::decode(
            encoded.as_ref(),
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .ok()?;
        if info.router_identity().hash().ok()?.as_bytes() != &self.router_hash
            || info.addresses().len() != 2
            || info
                .addresses()
                .iter()
                .filter(|a| a.transport_style() == "SSU2")
                .count()
                != 1
        {
            return None;
        }
        let address = info
            .addresses()
            .iter()
            .find(|a| a.transport_style() == "NTCP2")?;
        let parsed = Ntcp2RouterAddress::parse(address).ok()?;
        if parsed.static_public_key().as_bytes() != &self.static_public
            || parsed.endpoint().map(|ep| ep.socket_addr()) != self.endpoint
            || parsed.obfuscation_iv().map(|iv| *iv.as_bytes()) != self.iv
        {
            return None;
        }
        let record = CommittedNtcp2Record {
            encoded,
            generation: snapshot.generation,
            source,
        };
        self.still_current(&record).then_some(record)
    }

    /// Fence a handoff against replacement or withdrawal of the exact owner
    /// generation observed before authentication.
    pub(crate) fn still_current(&self, record: &CommittedNtcp2Record) -> bool {
        if self.owner.has_changed().is_err() {
            return false;
        }
        let owner = self.owner.borrow();
        let Some(source) = owner.as_ref() else {
            return false;
        };
        if !source.same_channel(&record.source) || source.has_changed().is_err() {
            return false;
        }
        let current = source.borrow();
        current.generation == record.generation
            && current
                .encoded
                .as_ref()
                .is_some_and(|bytes| Arc::ptr_eq(bytes, &record.encoded))
    }
}

/// The already-bound SSU2 owner may use its committed dual record for an
/// existing controlled lookup probe. No candidate channel participates.
pub(crate) fn current_dual_bytes(
    source: &watch::Receiver<Ssu2CommittedRouterInfo>,
) -> Option<Arc<Vec<u8>>> {
    if source.has_changed().is_err() {
        return None;
    }
    let encoded = source.borrow().encoded.clone()?;
    let info = i2pr_proto::RouterInfo::decode(
        encoded.as_ref(),
        i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
    )
    .ok()?;
    (info.addresses().len() == 2
        && info
            .addresses()
            .iter()
            .filter(|a| a.transport_style() == "SSU2")
            .count()
            == 1
        && info
            .addresses()
            .iter()
            .filter(|a| a.transport_style() == "NTCP2")
            .count()
            == 1)
        .then_some(encoded)
}
