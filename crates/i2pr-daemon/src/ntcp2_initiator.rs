//! The prepared outbound-only NTCP2 owner and its SSU2 canonical pin.

use std::path::Path;
use std::sync::Arc;

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_proto::{Date, Hash, RouterInfo};
use i2pr_runtime::{
    CancellationReason, CancellationToken, Ssu2PublicationUnavailable, Ssu2RuntimeService,
};
use i2pr_storage::{Ntcp2TransportIdentityMaterial, Ntcp2TransportIdentityStore};
use tokio::sync::watch;

pub(crate) type InitiatorOfferSender = watch::Sender<Option<Arc<InitiatorOffer>>>;
pub(crate) type InitiatorOfferReceiver = watch::Receiver<Option<Arc<InitiatorOffer>>>;

/// An independently prepared NTCP2 owner. The private key stays in its
/// identity-bound store; the SSU2 composition owner loads and checks it.
pub(crate) struct InitiatorOffer {
    router_hash: [u8; 32],
    static_public: [u8; 32],
    lifetime: CancellationToken,
}

/// Only the service that prepared the runtime retains this registration.
pub(crate) struct InitiatorRegistration {
    offer: Arc<InitiatorOffer>,
    sender: InitiatorOfferSender,
    runtime: i2pr_runtime::Ntcp2RuntimeService,
}

impl InitiatorRegistration {
    pub(crate) fn prepare(
        sender: InitiatorOfferSender,
        runtime: &i2pr_runtime::Ntcp2RuntimeService,
        material: &Ntcp2TransportIdentityMaterial,
    ) -> Option<Self> {
        let offer = Arc::new(InitiatorOffer {
            router_hash: *material.router_hash(),
            static_public: material.transport().key().public_bytes(),
            lifetime: CancellationToken::new(),
        });
        if !sender.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(Arc::clone(&offer));
            true
        }) {
            return None;
        }
        Some(Self {
            offer,
            sender,
            runtime: runtime.clone(),
        })
    }
    pub(crate) fn runtime(&self) -> &i2pr_runtime::Ntcp2RuntimeService {
        &self.runtime
    }

    pub(crate) fn worker_guard(&self) -> InitiatorWorkerGuard {
        InitiatorWorkerGuard(self.offer.lifetime.clone())
    }
    pub(crate) fn lifetime(&self) -> CancellationToken {
        self.offer.lifetime.clone()
    }
}

pub(crate) struct InitiatorWorkerGuard(CancellationToken);
impl Drop for InitiatorWorkerGuard {
    fn drop(&mut self) {
        self.0.cancel(CancellationReason::ParentScope);
    }
}

impl Drop for InitiatorRegistration {
    fn drop(&mut self) {
        self.offer.lifetime.cancel(CancellationReason::ParentScope);
        self.sender.send_if_modified(|current| {
            if current
                .as_ref()
                .is_some_and(|owner| Arc::ptr_eq(owner, &self.offer))
            {
                *current = None;
                true
            } else {
                false
            }
        });
    }
}

/// Canonical composition authority, retained only by the real bound SSU2
/// owner and its existing publication task after successful initial commit.
pub(crate) struct InitiatorPin {
    offer: Arc<InitiatorOffer>,
    material: Ntcp2TransportIdentityMaterial,
}

impl InitiatorPin {
    pub(crate) fn bind(
        receiver: &InitiatorOfferReceiver,
        bundle: &RouterIdentityBundle,
        handle: &mut crate::router_i2np::Ssu2DaemonHandle,
        data_dir: &Path,
        now_ms: u64,
    ) -> Result<Arc<Self>, Ssu2PublicationUnavailable> {
        let service = handle.service();
        let invalid = Ssu2PublicationUnavailable::InvalidPublication;
        if receiver.has_changed().is_err() {
            return Err(invalid);
        }
        let offer = receiver.borrow().as_ref().cloned().ok_or(invalid)?;
        let hash = bundle.identity().hash().map_err(|_| invalid)?;
        let material = Ntcp2TransportIdentityStore::in_data_dir(data_dir)
            .load(*hash.as_bytes())
            .map_err(|_| invalid)?;
        if offer.lifetime.is_cancelled()
            || offer.router_hash != *hash.as_bytes()
            || material.router_hash() != hash.as_bytes()
            || material.transport().key().public_bytes() != offer.static_public
        {
            return Err(invalid);
        }
        let pin = Arc::new(Self { offer, material });
        let snapshot = service.committed_router_info().borrow().clone();
        let base = snapshot.encoded.ok_or(invalid)?;
        let info = RouterInfo::decode(
            base.as_ref(),
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .map_err(|_| invalid)?;
        i2pr_crypto::verify_router_info(&info).map_err(|_| invalid)?;
        if info.router_identity().hash().map_err(|_| invalid)? != hash
            || info.addresses().len() != 1
            || info.addresses()[0].transport_style() != "SSU2"
        {
            return Err(invalid);
        }
        let mut addresses = info.addresses().to_vec();
        addresses.push(
            crate::router_i2np::static_only_ntcp2_address(&pin.material, now_ms)
                .map_err(|_| invalid)?,
        );
        let signed = bundle
            .sign_router_info(
                Date::from_millis(now_ms.max(info.published().as_millis())),
                addresses,
                info.peers().to_vec(),
                info.options().clone(),
            )
            .map_err(|_| invalid)?
            .encode_to_vec(i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| invalid)?;
        pin.install(service, signed, snapshot.generation, now_ms)?;
        Ok(pin)
    }

    fn install(
        &self,
        service: &Ssu2RuntimeService,
        signed: Vec<u8>,
        generation: u64,
        now_ms: u64,
    ) -> Result<Vec<u8>, Ssu2PublicationUnavailable> {
        if self.offer.lifetime.is_cancelled() {
            service.shutdown();
            return Err(Ssu2PublicationUnavailable::Closed);
        }
        let key = X25519PrivateKey::from_bytes(*self.material.transport().key().secret_bytes());
        service.install_unpublished_ntcp2_router_info(
            signed.clone(),
            now_ms,
            Hash::from_bytes(self.offer.router_hash),
            &key,
            generation,
        )?;
        if self.offer.lifetime.is_cancelled() {
            service.shutdown();
            return Err(Ssu2PublicationUnavailable::Closed);
        }
        Ok(signed)
    }

    pub(crate) fn redate(
        &self,
        service: &Ssu2RuntimeService,
        bundle: &RouterIdentityBundle,
        now_ms: u64,
    ) -> Option<Vec<u8>> {
        let snapshot = service.committed_router_info().borrow().clone();
        let current = snapshot.encoded?;
        let signed = i2pr_crypto::resign_router_info_with_published(
            bundle,
            current.as_ref(),
            Date::from_millis(now_ms),
        )
        .ok()?;
        self.install(service, signed, snapshot.generation, now_ms)
            .ok()
    }

    /// This profile deliberately retires the entire canonical owner on
    /// initiator loss; it never removes an admitted pin through a plain install.
    pub(crate) fn arm_loss_fence(
        &self,
        children: &i2pr_runtime::ChildScope,
        handle: &crate::router_i2np::Ssu2DaemonHandle,
    ) -> Result<(), i2pr_runtime::ChildScopeError> {
        let lifetime = self.offer.lifetime.clone();
        let service = handle.service().clone();
        children.spawn(move |child| async move {
            tokio::select! {
                _ = child.cancelled() => {}
                _ = lifetime.cancelled() => service.shutdown(),
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_runtime::{ChildFailurePolicy, ChildScope, Ntcp2RuntimeConfig, Ntcp2RuntimeService};
    use i2pr_storage::IdentityStore;
    use std::time::Duration;

    #[tokio::test]
    async fn actual_initiator_worker_loss_retires_bound_ssu2_commit() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("router");
        IdentityStore::prepare_directory(&root).unwrap();
        let bundle = RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        IdentityStore::in_data_dir(&root).save(&bundle).unwrap();
        let hash = *bundle.identity().hash().unwrap().as_bytes();
        let keys = Ntcp2TransportIdentityStore::in_data_dir(&root)
            .load_or_generate(hash, &mut i2pr_crypto::OsRng)
            .unwrap();
        let config = crate::config::Config::parse(&format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"initiator_only\"\n",
            root.to_string_lossy(),
        )).unwrap();
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).unwrap();
        let ntcp_token = CancellationToken::new();
        let ntcp_scope = runtime.child_scope(&ntcp_token);
        let (tx, rx) = watch::channel(None);
        let registration = InitiatorRegistration::prepare(tx, &runtime, &keys).unwrap();
        let worker_guard = registration.worker_guard();
        ntcp_scope
            .spawn(move |child| async move {
                let _guard = worker_guard;
                child.cancelled().await;
                Ok(())
            })
            .unwrap();

        let token = CancellationToken::new();
        let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
        let inspection =
            Arc::new(crate::i2pcontrol_inspection::InspectionHandles::from_config(&config));
        let mut bound = crate::ssu2_bind::bind_ssu2_service(crate::ssu2_bind::Ssu2BindInputs {
            ssu2_config: config.ssu2,
            data_dir: root.clone(),
            controlled_floodfill: false,
            bandwidth: None,
            children: &scope,
            inspection: &inspection,
        })
        .await
        .expect("actual production SSU2 bind");
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let pin = InitiatorPin::bind(&rx, &bound.bundle, &mut bound.handle, &root, now_ms).unwrap();
        pin.arm_loss_fence(&scope, &bound.handle).unwrap();
        let service = bound.handle.service();
        let mut committed = service.committed_router_info();
        let initial = committed.borrow_and_update().clone();
        assert!(initial.encoded.is_some());
        assert!(service.local_bound_endpoint().is_some());
        // Retire the actual initiator child scope independently of the bound
        // SSU2 owner. The production lifetime guard must cancel the pin owner.
        assert_eq!(ntcp_scope.shutdown().await.joined(), 1);
        tokio::time::timeout(Duration::from_secs(2), async {
            while committed.borrow_and_update().encoded.is_some() {
                committed.changed().await.unwrap();
            }
        })
        .await
        .expect("owner-loss terminal commit");
        assert_eq!(committed.borrow().generation, initial.generation + 1);
        assert!(pin.redate(service, &bound.bundle, now_ms + 1).is_none());
        drop(registration);
        scope.shutdown().await;
        assert!(service.local_bound_endpoint().is_none());
        assert!(service.installed_local_router_info().is_none());
        assert_eq!(
            service.local_router_info_generation(),
            initial.generation + 1
        );
    }
}
