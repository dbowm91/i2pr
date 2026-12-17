//! Post-load NetDB baseline and exploration growth accounting.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use i2pr_netdb::{RouterHash, RouterInfoStore, ValidatedRouterInfo};
use i2pr_proto::Hash;
use i2pr_storage::cache_seam::ByteCache;

use crate::ntcp2_inbound_log;

/// Router hashes present immediately after the on-disk cache load, before
/// exploration stores anything.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PostLoadBaseline {
    hashes: BTreeSet<[u8; 32]>,
}

impl PostLoadBaseline {
    /// Records every validated RouterInfo hash currently in the store.
    pub fn capture(store: &RouterInfoStore) -> Self {
        let mut hashes = BTreeSet::new();
        for (key, _) in store.iter() {
            hashes.insert(*key.as_bytes());
        }
        Self { hashes }
    }

    /// Returns the number of hashes in the baseline.
    pub fn len(&self) -> usize {
        self.hashes.len()
    }

    /// Returns whether the baseline recorded no router hashes.
    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    /// Returns whether one router hash was present at the post-load snapshot.
    pub fn contains(&self, hash: &RouterHash) -> bool {
        self.hashes.contains(hash.as_bytes())
    }
}

/// Tracks exploration floodfill growth relative to the post-load baseline.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NetDbIntegrationTracker {
    baseline: PostLoadBaseline,
    post_load_cache_count: usize,
    baseline_recorded: bool,
    new_floodfill_growth_count: u32,
    growth_hashes: BTreeSet<[u8; 32]>,
}

impl NetDbIntegrationTracker {
    /// Captures the baseline and post-load cache count after ByteCache load.
    pub fn record_post_cache_load(&mut self, store: &RouterInfoStore) {
        self.post_load_cache_count = store.stats().record_count;
        self.baseline = PostLoadBaseline::capture(store);
        self.baseline_recorded = true;
    }

    pub fn baseline_recorded(&self) -> bool {
        self.baseline_recorded
    }

    pub fn post_load_cache_count(&self) -> usize {
        self.post_load_cache_count
    }

    pub fn new_floodfill_growth_count(&self) -> u32 {
        self.new_floodfill_growth_count
    }

    pub fn baseline(&self) -> &PostLoadBaseline {
        &self.baseline
    }

    /// Accounts for one newly stored floodfill RouterInfo after the baseline.
    ///
    /// Returns the updated growth count when this hash is new, advertises
    /// floodfill, and was absent from the post-load snapshot.
    pub fn note_stored_floodfill(&mut self, hash: &RouterHash, is_floodfill: bool) -> Option<u32> {
        if !is_floodfill || self.baseline.contains(hash) {
            return None;
        }
        if !self.growth_hashes.insert(*hash.as_bytes()) {
            return None;
        }
        self.new_floodfill_growth_count = self
            .new_floodfill_growth_count
            .checked_add(1)
            .expect("floodfill growth count overflow");
        Some(self.new_floodfill_growth_count)
    }
}

/// Persists one validated RouterInfo into the on-disk cache.
///
/// Replaces an existing file. A stale occupant under the same name must not
/// hide the record the store just accepted from the next load.
pub fn persist_validated_router_info(
    data_dir: &std::path::Path,
    validated: &ValidatedRouterInfo,
) -> Result<(), String> {
    let encoded = validated
        .encoded(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .map_err(|error| error.to_string())?;
    let hex = router_hash_hex_lower(validated.key());
    let cache = ByteCache::in_data_dir(data_dir);
    cache
        .replace(&hex, &encoded)
        .map_err(|error| error.to_string())
}

fn router_hash_hex_lower(hash: RouterHash) -> String {
    let mut hex = String::with_capacity(64);
    for byte in hash.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

pub fn router_prefix_from_hash(hash: &Hash) -> String {
    let bytes: [u8; 32] = *hash.as_bytes();
    ntcp2_inbound_log::peer_hash_prefix(&bytes)
}

pub fn router_prefix_from_router_hash(hash: &RouterHash) -> String {
    ntcp2_inbound_log::peer_hash_prefix(hash.as_bytes())
}

#[cfg(test)]
mod integration_snapshot_tests {
    use super::*;
    use i2pr_crypto::RouterIdentityBundle;
    use i2pr_netdb::{RouterInfoStoreConfig, ValidationContext};
    use i2pr_netdb_persist::CacheLoader;
    use i2pr_proto::{Date, Mapping};
    use i2pr_storage::IdentityStore;
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn secured_data_dir(directory: &tempfile::TempDir) -> std::path::PathBuf {
        let data_dir = directory.path().join("state");
        IdentityStore::prepare_directory(&data_dir).expect("private directory");
        for sub in ["netdb", "netdb/routers"] {
            let path = data_dir.join(sub);
            std::fs::create_dir_all(&path).expect("intermediate directory");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                    .expect("private permissions");
            }
        }
        data_dir
    }

    fn validated_router(seed: u64, floodfill: bool) -> ValidatedRouterInfo {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let options = if floodfill {
            Mapping::from_entries(vec![("caps".to_owned(), "f".to_owned())]).expect("caps")
        } else {
            Mapping::empty()
        };
        let info = bundle
            .sign_router_info(Date::from_millis(1), Vec::new(), Vec::new(), options)
            .expect("signed RouterInfo");
        ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(1)),
        )
        .expect("validated RouterInfo")
    }

    #[test]
    fn integration_snapshot_identity_reload_yields_same_router_prefix() {
        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = directory.path().join("state");
        IdentityStore::prepare_directory(&data_dir).expect("prepare directory");
        let bundle = RouterIdentityBundle::generate(&mut ChaCha8Rng::seed_from_u64(0x589))
            .expect("identity");
        let hash = i2pr_crypto::router_identity_hash(bundle.identity()).expect("router hash");
        let expected_prefix = router_prefix_from_hash(&hash);
        IdentityStore::in_data_dir(&data_dir)
            .save_new(&bundle)
            .expect("save identity");

        let first = IdentityStore::in_data_dir(&data_dir)
            .load()
            .expect("load identity");
        let first_hash = i2pr_crypto::router_identity_hash(first.identity()).expect("first hash");
        let first_prefix = router_prefix_from_hash(&first_hash);

        let second = IdentityStore::in_data_dir(&data_dir)
            .load()
            .expect("reload identity");
        let second_hash =
            i2pr_crypto::router_identity_hash(second.identity()).expect("second hash");
        let second_prefix = router_prefix_from_hash(&second_hash);

        assert_eq!(first_prefix, expected_prefix);
        assert_eq!(second_prefix, expected_prefix);
        assert_eq!(first_prefix, second_prefix);
        assert_eq!(first_prefix.len(), 8);
        assert!(first_prefix.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn integration_snapshot_cache_reload_excludes_baseline_from_growth() {
        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = secured_data_dir(&directory);
        let validated = validated_router(0x5890, true);
        let key = validated.key();
        persist_validated_router_info(&data_dir, &validated).expect("persist to cache");

        let mut store =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        let loader = CacheLoader::new(ByteCache::in_data_dir(&data_dir));
        loader
            .load_into(&mut store, ValidationContext::new(Date::from_millis(1)))
            .expect("load cache");
        assert!(store.get(&key).is_some(), "cached RouterInfo must reload");

        let mut tracker = NetDbIntegrationTracker::default();
        tracker.record_post_cache_load(&store);
        assert_eq!(tracker.post_load_cache_count(), 1);
        assert!(tracker.baseline().contains(&key));

        let growth = tracker.note_stored_floodfill(&key, true);
        assert_eq!(growth, None, "baseline hash must not increment growth");
        assert_eq!(tracker.new_floodfill_growth_count(), 0);

        let fresh = validated_router(0x5891, true);
        let fresh_key = fresh.key();
        store.insert(fresh.clone());
        let growth = tracker.note_stored_floodfill(&fresh_key, fresh.advertises_floodfill());
        assert_eq!(growth, Some(1));
        persist_validated_router_info(&data_dir, &fresh).expect("persist explored record");

        let mut reloaded =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        loader
            .load_into(&mut reloaded, ValidationContext::new(Date::from_millis(1)))
            .expect("reload cache after persist");
        assert!(reloaded.get(&fresh_key).is_some());
    }

    #[test]
    fn integration_snapshot_persist_replaces_existing_cache_entry() {
        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = secured_data_dir(&directory);
        let fresh = validated_router(0x5892, true);
        let key = fresh.key();
        let hex = router_hash_hex_lower(key);
        let cache = ByteCache::in_data_dir(&data_dir);
        cache
            .write(&hex, b"stale-not-a-router-info")
            .expect("occupy the cache name");

        persist_validated_router_info(&data_dir, &fresh).expect("replace stale entry");

        let mut store =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        CacheLoader::new(ByteCache::in_data_dir(&data_dir))
            .load_into(&mut store, ValidationContext::new(Date::from_millis(1)))
            .expect("load replaced cache");
        assert!(store.get(&key).is_some(), "replaced RouterInfo must reload");
    }
}
