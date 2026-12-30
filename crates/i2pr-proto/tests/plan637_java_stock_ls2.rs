//! Signed stock Java LeaseSet2 wire oracle (no router process).
use std::io::Read;
use std::path::PathBuf;

use i2pr_crypto::verify_lease_set2;
use i2pr_proto::{CryptoKeyType, LeaseSet2};

#[test]
#[ignore = "requires exact pinned Java stock LeaseSet2 fixture directory"]
fn pinned_java_stock_signed_ls2_key_selection() {
    const MAX: usize = 4096;
    let fixture_dir = PathBuf::from(
        std::env::var_os("I2PR_PLAN637_JAVA_LS2_DIRECTORY").expect("stock fixture directory"),
    );
    let cases: [(&str, &[CryptoKeyType], CryptoKeyType); 3] = [
        (
            "hybrid-only",
            &[CryptoKeyType::MlKem768X25519],
            CryptoKeyType::MlKem768X25519,
        ),
        (
            "dual",
            &[CryptoKeyType::MlKem768X25519, CryptoKeyType::X25519],
            CryptoKeyType::MlKem768X25519,
        ),
        ("classical", &[CryptoKeyType::X25519], CryptoKeyType::X25519),
    ];
    let mut shared_key: Option<Vec<u8>> = None;
    for (shape, expected_types, expected_selection) in cases {
        let mut bytes = Vec::new();
        std::fs::File::open(fixture_dir.join(format!("{shape}.ls2")))
            .expect("stock-signed fixture")
            .take((MAX + 1) as u64)
            .read_to_end(&mut bytes)
            .expect("read bounded fixture");
        assert!(!bytes.is_empty() && bytes.len() <= MAX, "fixture size");
        let record = LeaseSet2::decode(&bytes, MAX).expect("stock LeaseSet2 decodes");
        verify_lease_set2(&record).expect("stock signature verifies");
        assert!(
            record.encode_to_vec(MAX).expect("encode") == bytes,
            "stock LeaseSet2 round trips exactly"
        );
        assert_eq!(
            record.destination().public_key().key_type(),
            CryptoKeyType::X25519
        );
        let types = record
            .encryption_keys()
            .iter()
            .map(|key| key.key_type())
            .collect::<Vec<_>>();
        assert_eq!(types, expected_types);
        let selected = record
            .usable_x25519_key()
            .expect("usable stock encryption key");
        assert_eq!(selected.key_type(), expected_selection);
        assert_eq!(selected.as_bytes().len(), 32);
        if let Some(expected) = &shared_key {
            assert!(
                selected.as_bytes() == expected,
                "stock static key unchanged"
            );
        } else {
            shared_key = Some(selected.as_bytes().to_vec());
        }
        assert!(
            record
                .encryption_keys()
                .iter()
                .all(|key| key.as_bytes() == selected.as_bytes())
        );
        let last = bytes.last_mut().expect("signed bytes");
        *last ^= 1;
        let tampered = LeaseSet2::decode(&bytes, MAX).expect("tampered structure parses");
        assert!(
            verify_lease_set2(&tampered).is_err(),
            "tampered signature refused"
        );
        println!(
            "stock-ls2-selected={shape} type={}",
            selected.key_type().code()
        );
    }
}
