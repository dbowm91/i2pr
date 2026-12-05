//! Plan 554: the LOCAL consumer for an OBEP delivery action.
//!
//! A transit OBEP can be told to deliver a reconstructed I2NP message
//! **locally**. Until this plan the production composition installed no sink,
//! so every such action fell through to `TransitLiveError::NoLocalConsumer`:
//! one opaque refusal, no counter, and no statement about *why* there was no
//! consumer.
//!
//! This module is the daemon's consumer for the one class of local delivery
//! this tree can actually complete today: a `DatabaseStore` carrying a
//! `RouterInfo`, validated through the same fail-closed netdb rule the reseed
//! and floodfill paths use, and inserted into the router's **own** validated
//! store. That is a real delivery to a locally owned store, not a counter that
//! pretends.
//!
//! Everything else is refused with a **distinct, counted** reason:
//!
//! | Reason | What it means |
//! | --- | --- |
//! | `malformed-message` | the envelope or its RouterInfo failed a bounded decode or the netdb validation |
//! | `unsupported-body` | the body has no local owner in this composition (`LeaseSet*`, `Garlic`, control traffic, …) |
//! | `store-unavailable` | the router's own store could not be reached |
//!
//! Refusals are **counted, never logged per delivery**: a LOCAL action can be
//! produced by any peer that reaches this router's OBEP, so a per-delivery log
//! line would be an amplification surface. The counters are the observation
//! seam.
//!
//! What this cannot deliver is stated in `plans/closure/transit-tunnels/554-status.md`:
//! a **destination**-addressed delivery (Garlic to a locally owned client
//! destination) has no router-owned dispatcher in this composition, and
//! building one is a new owner — Plan 554 §14's stop condition.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use i2pr_netdb::{
    MAX_DECOMPRESSED_ROUTER_INFO_BYTES, ValidatedRouterInfo, ValidationContext,
    decompress_router_info,
};
use i2pr_proto::{Date, I2npBody, I2npMessage, MAX_I2NP_PAYLOAD_SIZE, RouterInfo};
use i2pr_tunnel::RouterDeliveryAction;

use crate::bootstrap::Bootstrap;
use crate::transit_owner::TransitLiveError;

/// Why a LOCAL action was not delivered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalRefusal {
    /// The envelope, its compressed payload, or its RouterInfo failed a
    /// bounded decode, or the netdb validation rejected the record.
    MalformedMessage,
    /// The body is well formed but has no local owner in this composition.
    UnsupportedBody,
    /// The router's own store could not be reached.
    StoreUnavailable,
}

impl LocalRefusal {
    /// Stable label, safe to log and to assert on.
    pub const fn label(self) -> &'static str {
        match self {
            Self::MalformedMessage => "malformed-message",
            Self::UnsupportedBody => "unsupported-body",
            Self::StoreUnavailable => "store-unavailable",
        }
    }
}

/// What one local delivery did to the router's own store.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocalConsumerCounts {
    /// Local actions delivered into the router's own validated store.
    pub delivered: u64,
    /// Of those, inserted as a new record.
    pub inserted: u64,
    /// Of those, replaced a strictly older record.
    pub replaced: u64,
    /// Of those, byte-identical to a record already held.
    pub idempotent: u64,
    /// Of those, refused by the store as a conflict, a stale record or over
    /// capacity. The store refused; the consumer did not lie about it.
    pub store_refused: u64,
    /// Refused: `malformed-message`.
    pub refused_malformed: u64,
    /// Refused: `unsupported-body`.
    pub refused_unsupported: u64,
    /// Refused: `store-unavailable`.
    pub refused_store_unavailable: u64,
}

impl LocalConsumerCounts {
    /// Total refusals, across every reason.
    pub const fn refusals(&self) -> u64 {
        self.refused_malformed + self.refused_unsupported + self.refused_store_unavailable
    }
}

/// The shared counter cell the composition keeps a handle to.
#[derive(Debug, Default)]
pub struct LocalConsumerCounters {
    delivered: AtomicU64,
    inserted: AtomicU64,
    replaced: AtomicU64,
    idempotent: AtomicU64,
    store_refused: AtomicU64,
    refused_malformed: AtomicU64,
    refused_unsupported: AtomicU64,
    refused_store_unavailable: AtomicU64,
}

impl LocalConsumerCounters {
    /// Reads every counter. Counts only; no record, peer or payload.
    pub fn snapshot(&self) -> LocalConsumerCounts {
        LocalConsumerCounts {
            delivered: self.delivered.load(Ordering::Relaxed),
            inserted: self.inserted.load(Ordering::Relaxed),
            replaced: self.replaced.load(Ordering::Relaxed),
            idempotent: self.idempotent.load(Ordering::Relaxed),
            store_refused: self.store_refused.load(Ordering::Relaxed),
            refused_malformed: self.refused_malformed.load(Ordering::Relaxed),
            refused_unsupported: self.refused_unsupported.load(Ordering::Relaxed),
            refused_store_unavailable: self.refused_store_unavailable.load(Ordering::Relaxed),
        }
    }

    fn refuse(&self, refusal: LocalRefusal) {
        let counter = match refusal {
            LocalRefusal::MalformedMessage => &self.refused_malformed,
            LocalRefusal::UnsupportedBody => &self.refused_unsupported,
            LocalRefusal::StoreUnavailable => &self.refused_store_unavailable,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// The daemon's LOCAL consumer.
///
/// Holds the router's own bootstrap handle, so the store it writes is the
/// store every other participation claim reads. The lock is taken for the
/// duration of one insert and released; there is no await to hold it across
/// because this type has no async surface.
pub struct TransitLocalConsumer {
    bootstrap: Arc<Mutex<Bootstrap>>,
    counters: Arc<LocalConsumerCounters>,
}

impl TransitLocalConsumer {
    /// Builds a consumer over the router's own bootstrap handle.
    pub fn new(bootstrap: Arc<Mutex<Bootstrap>>, counters: Arc<LocalConsumerCounters>) -> Self {
        Self {
            bootstrap,
            counters,
        }
    }

    /// Delivers one LOCAL action, or refuses it with a counted reason.
    ///
    /// `Ok(())` means the record reached the router's own validated store.
    /// A store-level refusal (conflict, stale, capacity) still counts as a
    /// delivery: the consumer did its job and the store made a decision the
    /// counters record separately.
    pub fn deliver(&mut self, action: &RouterDeliveryAction) -> Result<(), TransitLiveError> {
        let now_ms = unix_now_ms();
        let record = match decode_local_router_info(&action.message, now_ms) {
            Ok(record) => record,
            Err(refusal) => {
                self.counters.refuse(refusal);
                return Err(TransitLiveError::LocalDeliveryFailed);
            }
        };
        let outcome = {
            let mut bootstrap = match self.bootstrap.lock() {
                Ok(bootstrap) => bootstrap,
                Err(_) => {
                    self.counters.refuse(LocalRefusal::StoreUnavailable);
                    return Err(TransitLiveError::LocalDeliveryFailed);
                }
            };
            bootstrap.store_mut().insert(record)
        };
        self.counters.delivered.fetch_add(1, Ordering::Relaxed);
        use i2pr_netdb::InsertOutcome;
        match outcome {
            InsertOutcome::Inserted => {
                self.counters.inserted.fetch_add(1, Ordering::Relaxed);
            }
            InsertOutcome::Replaced => {
                self.counters.replaced.fetch_add(1, Ordering::Relaxed);
            }
            InsertOutcome::Idempotent => {
                self.counters.idempotent.fetch_add(1, Ordering::Relaxed);
            }
            InsertOutcome::Conflict
            | InsertOutcome::StaleReplacement
            | InsertOutcome::CapacityExceeded => {
                self.counters.store_refused.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    /// The counter cell, so the composition can report it.
    pub fn counters(&self) -> Arc<LocalConsumerCounters> {
        Arc::clone(&self.counters)
    }
}

/// Decodes one reconstructed standard I2NP message into a validated record.
///
/// This is the **same** fail-closed netdb rule the reseed ingestor and the
/// floodfill record loader use: bounded decompression, a bounded `RouterInfo`
/// decode, then `ValidatedRouterInfo::from_router_info` (length → key →
/// algorithm → signature → publication policy). No second validator exists.
pub fn decode_local_router_info(
    message: &[u8],
    now_ms: u64,
) -> Result<ValidatedRouterInfo, LocalRefusal> {
    let decoded = I2npMessage::decode_standard(message, MAX_I2NP_PAYLOAD_SIZE)
        .map_err(|_| LocalRefusal::MalformedMessage)?;
    let I2npBody::DatabaseStore(store_message) = decoded.body() else {
        return Err(LocalRefusal::UnsupportedBody);
    };
    let i2pr_proto::DatabaseStoreData::RouterInfoCompressed(payload) = &store_message.data else {
        // LeaseSet/LeaseSet2/ELS2/MetaLeaseSet/deferred: a client-owned
        // record class. This composition has no local client destination
        // owner, so the honest answer is a distinct refusal, not a store.
        return Err(LocalRefusal::UnsupportedBody);
    };
    let decompressed =
        decompress_router_info(payload.as_bytes()).map_err(|_| LocalRefusal::MalformedMessage)?;
    if decompressed.len() > MAX_DECOMPRESSED_ROUTER_INFO_BYTES {
        return Err(LocalRefusal::MalformedMessage);
    }
    let router_info = RouterInfo::decode(&decompressed, decompressed.len())
        .map_err(|_| LocalRefusal::MalformedMessage)?;
    ValidatedRouterInfo::from_router_info(
        router_info,
        None,
        ValidationContext::new(Date::from_millis(now_ms)),
    )
    .map_err(|_| LocalRefusal::MalformedMessage)
}

/// Wall-clock milliseconds since the Unix epoch; `0` when the clock is before
/// it, which the netdb validation then treats as "everything is future".
fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes one well-formed standard I2NP message with the given body.
    fn standard_message(body: I2npBody) -> Vec<u8> {
        I2npMessage::new_standard(7, Date::from_millis(1), body)
            .expect("body fits the standard envelope")
            .encode_standard_to_vec(MAX_I2NP_PAYLOAD_SIZE)
            .expect("standard envelope encodes")
    }

    #[test]
    fn a_non_databasestore_body_is_a_distinct_refusal() {
        // A well-formed `DeliveryStatus` is not a store: the consumer must not
        // silently drop it and must not pretend to deliver it.
        let message = standard_message(I2npBody::DeliveryStatus(
            i2pr_proto::DeliveryStatusMessage::new(7, Date::from_millis(1)),
        ));
        assert_eq!(
            decode_local_router_info(&message, 1),
            Err(LocalRefusal::UnsupportedBody)
        );
    }

    /// Wraps `data` in a syntactically complete `DatabaseStore` envelope.
    fn database_store(data: i2pr_proto::DatabaseStoreData) -> Vec<u8> {
        standard_message(I2npBody::DatabaseStore(Box::new(
            i2pr_proto::DatabaseStoreMessage {
                key: i2pr_proto::Hash::from_bytes([0x41; 32]),
                reply_token: 0,
                reply_tunnel_id: None,
                reply_gateway: None,
                data,
            },
        )))
    }

    #[test]
    fn a_routerinfo_that_is_not_gzip_is_malformed_not_unsupported() {
        // The *record class* is one this consumer owns; the *bytes* are bad.
        // Those are different facts and the counters keep them apart.
        let payload =
            i2pr_proto::DeferredPayload::new(vec![7_u8; 32], 4096).expect("payload fits the cap");
        let message = database_store(i2pr_proto::DatabaseStoreData::RouterInfoCompressed(payload));
        assert_eq!(
            decode_local_router_info(&message, 1),
            Err(LocalRefusal::MalformedMessage)
        );
    }

    #[test]
    fn a_truncated_envelope_is_malformed_not_unsupported() {
        let truncated = [0_u8; 4];
        assert_eq!(
            decode_local_router_info(&truncated, 1),
            Err(LocalRefusal::MalformedMessage)
        );
    }

    #[test]
    fn refusal_labels_are_distinct_and_stable() {
        let labels = [
            LocalRefusal::MalformedMessage.label(),
            LocalRefusal::UnsupportedBody.label(),
            LocalRefusal::StoreUnavailable.label(),
        ];
        assert_eq!(labels.len(), 3);
        for (index, label) in labels.iter().enumerate() {
            assert!(!label.is_empty());
            for other in labels.iter().skip(index + 1) {
                assert_ne!(label, other);
            }
        }
    }
}
