/// Encrypted ML-KEM-768 encapsulation-key section length, including the MAC.
const HYBRID_ENCAP_SECTION_LEN: usize = crate::mlkem::MLKEM768_ENCAP_KEY_LEN + AEAD_TAG_LEN;
/// Encrypted ML-KEM-768 ciphertext section length, including the MAC.
const HYBRID_CIPHERTEXT_SECTION_LEN: usize = crate::mlkem::MLKEM768_CIPHERTEXT_LEN + AEAD_TAG_LEN;

fn kem_rejected(error: crate::mlkem::MlKemError) -> EciesError {
    match error {
        crate::mlkem::MlKemError::RandomnessUnavailable => EciesError::RandomnessUnavailable,
        crate::mlkem::MlKemError::RejectedKey | crate::mlkem::MlKemError::Length => {
            EciesError::KemRejected
        }
    }
}

/// Wire form of a hybrid ML-KEM-768 bound New Session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HybridBoundNewSessionMessage {
    /// Elligator2 representative of Alice's ephemeral X25519 key.
    pub representative: EciesEphemeralRepresentative,
    /// Encrypted encapsulation key plus its MAC (`1184 + 16`).
    pub encrypted_encap_section: Vec<u8>,
    /// Encrypted static X25519 key plus its MAC (48 bytes).
    pub encrypted_static_section: Vec<u8>,
    /// Encrypted payload plus its MAC.
    pub encrypted_payload_section: Vec<u8>,
}

impl HybridBoundNewSessionMessage {
    /// Validates section lengths.
    pub fn new(
        representative: EciesEphemeralRepresentative,
        encrypted_encap_section: Vec<u8>,
        encrypted_static_section: Vec<u8>,
        encrypted_payload_section: Vec<u8>,
    ) -> Result<Self, EciesError> {
        if encrypted_encap_section.len() != HYBRID_ENCAP_SECTION_LEN {
            return Err(EciesError::CiphertextTooShort {
                actual: encrypted_encap_section.len(),
                minimum: HYBRID_ENCAP_SECTION_LEN,
            });
        }
        if encrypted_static_section.len() != STATIC_PUBLIC_LENGTH + AEAD_TAG_LEN {
            return Err(EciesError::CiphertextTooShort {
                actual: encrypted_static_section.len(),
                minimum: STATIC_PUBLIC_LENGTH + AEAD_TAG_LEN,
            });
        }
        if encrypted_payload_section.len() < AEAD_TAG_LEN {
            return Err(EciesError::CiphertextTooShort {
                actual: encrypted_payload_section.len(),
                minimum: AEAD_TAG_LEN,
            });
        }
        Ok(Self {
            representative,
            encrypted_encap_section,
            encrypted_static_section,
            encrypted_payload_section,
        })
    }

    /// Encodes the message under `maximum`.
    pub fn encode_to_vec(&self, maximum: usize) -> Result<Vec<u8>, EciesError> {
        let total = REPRESENTATIVE_LENGTH
            + self.encrypted_encap_section.len()
            + self.encrypted_static_section.len()
            + self.encrypted_payload_section.len();
        if total > maximum {
            return Err(EciesError::CiphertextTooLarge {
                actual: total,
                maximum,
            });
        }
        let mut output = Vec::with_capacity(total);
        output.extend_from_slice(self.representative.as_bytes());
        output.extend_from_slice(&self.encrypted_encap_section);
        output.extend_from_slice(&self.encrypted_static_section);
        output.extend_from_slice(&self.encrypted_payload_section);
        Ok(output)
    }

    /// Decodes a hybrid New Session. Messages under the hybrid minimum
    /// fail before any KEM operation.
    pub fn decode(input: &[u8], maximum: usize) -> Result<Self, EciesError> {
        if input.len() < HYBRID_NEW_SESSION_MIN_LENGTH {
            return Err(EciesError::CiphertextTooShort {
                actual: input.len(),
                minimum: HYBRID_NEW_SESSION_MIN_LENGTH,
            });
        }
        if input.len() > maximum {
            return Err(EciesError::CiphertextTooLarge {
                actual: input.len(),
                maximum,
            });
        }
        let mut representative = [0_u8; REPRESENTATIVE_LENGTH];
        representative.copy_from_slice(&input[..REPRESENTATIVE_LENGTH]);
        let encap_end = REPRESENTATIVE_LENGTH + HYBRID_ENCAP_SECTION_LEN;
        let static_end = encap_end + STATIC_PUBLIC_LENGTH + AEAD_TAG_LEN;
        Self::new(
            EciesEphemeralRepresentative::from_bytes(representative),
            input[REPRESENTATIVE_LENGTH..encap_end].to_vec(),
            input[encap_end..static_end].to_vec(),
            input[static_end..].to_vec(),
        )
    }
}

/// Alice's hybrid handshake state, including the decapsulation key.
pub struct HybridBoundNewSessionSender {
    chaining_key: [u8; HKDF_OUTPUT_LEN],
    transcript_hash: [u8; HKDF_OUTPUT_LEN],
    ephemeral_secret: EciesEphemeralSecret,
    bob_static_public: [u8; STATIC_PUBLIC_LENGTH],
    decapsulation_key: crate::mlkem::MlKem768DecapsulationKey,
}

impl fmt::Debug for HybridBoundNewSessionSender {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HybridBoundNewSessionSender")
            .finish_non_exhaustive()
    }
}

impl HybridBoundNewSessionSender {
    /// Returns Bob's static public key.
    pub const fn bob_static_public(&self) -> &[u8; STATIC_PUBLIC_LENGTH] {
        &self.bob_static_public
    }

    /// Builds the receive-side New Session Reply tag set.
    pub fn reply_tag_set(&self) -> Result<EciesTagSet, EciesError> {
        let mut tag_set = EciesTagSet::new_session_reply_tag_set(&self.chaining_key)?;
        tag_set.begin_tag_ratchet()?;
        Ok(tag_set)
    }
}

/// Bob's hybrid responder state. Holds Alice's encapsulation key
/// until the New Session Reply is sealed.
pub struct HybridNewSessionResponder {
    chaining_key: [u8; HKDF_OUTPUT_LEN],
    transcript_hash: [u8; HKDF_OUTPUT_LEN],
    alice_ephemeral_public: [u8; REPRESENTATIVE_LENGTH],
    /// Authenticated Alice static X25519 public key.
    pub alice_static_public: [u8; STATIC_PUBLIC_LENGTH],
    encapsulation_key: [u8; crate::mlkem::MLKEM768_ENCAP_KEY_LEN],
}

impl fmt::Debug for HybridNewSessionResponder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HybridNewSessionResponder")
            .finish_non_exhaustive()
    }
}

impl Drop for HybridNewSessionResponder {
    fn drop(&mut self) {
        self.chaining_key.zeroize();
        self.transcript_hash.zeroize();
        self.alice_ephemeral_public.zeroize();
        self.alice_static_public.zeroize();
        self.encapsulation_key.zeroize();
    }
}

/// Opened hybrid New Session.
pub struct OpenedHybridBoundNewSession {
    /// Decrypted Garlic payload.
    pub payload: Vec<u8>,
    /// Responder context for the hybrid New Session Reply.
    pub responder: HybridNewSessionResponder,
}

/// Seals a hybrid ML-KEM-768 bound New Session.
///
/// After `es`, the encapsulation key and the static key share one
/// AEAD key. The encapsulation key uses nonce 0 and the static key
/// uses nonce 1. `ss` then encrypts the payload at nonce 0.
pub fn seal_bound_new_session_hybrid<R: TryCryptoRng + ?Sized>(
    alice_static_secret: &[u8; STATIC_PUBLIC_LENGTH],
    alice_ephemeral: &EciesEphemeralKeypair,
    bob_static_public: &[u8; STATIC_PUBLIC_LENGTH],
    payload: &[u8],
    rng: &mut R,
) -> Result<(HybridBoundNewSessionMessage, HybridBoundNewSessionSender), EciesError> {
    if alice_static_secret.iter().all(|byte| *byte == 0)
        || bob_static_public.iter().all(|byte| *byte == 0)
    {
        return Err(EciesError::AllZeroKey);
    }
    if payload.len() > MAX_NEW_SESSION_CIPHERTEXT {
        return Err(EciesError::CiphertextTooLarge {
            actual: payload.len(),
            maximum: MAX_NEW_SESSION_CIPHERTEXT,
        });
    }
    let kem = crate::mlkem::generate_mlkem768(rng).map_err(kem_rejected)?;
    let alice_ephemeral_public = decode_representative(&alice_ephemeral.representative())?;
    let mut state = EciesNoiseState::from_protocol_name(ECIES_HYBRID_MLKEM768_PROTOCOL_NAME);
    state.mix_hash(bob_static_public);
    state.mix_hash(&alice_ephemeral_public);

    let es_shared = diffie_hellman_checked(alice_ephemeral.secret().as_bytes(), bob_static_public)?;
    let mut section_key = state.mix_key(es_shared.as_ref())?;
    let encrypted_encap_section = aead_encrypt(
        &section_key,
        0,
        &kem.encapsulation_key,
        &state.transcript_hash(),
    )?;
    state.mix_hash(&encrypted_encap_section);

    let alice_static_public =
        X25519PublicKey::from(&StaticSecret::from(*alice_static_secret)).to_bytes();
    let encrypted_static_section = aead_encrypt(
        &section_key,
        1,
        &alice_static_public,
        &state.transcript_hash(),
    )?;
    section_key.zeroize();
    state.mix_hash(&encrypted_static_section);

    let ss_shared = diffie_hellman_checked(alice_static_secret, bob_static_public)?;
    let mut payload_key = state.mix_key(ss_shared.as_ref())?;
    let encrypted_payload_section =
        aead_encrypt(&payload_key, 0, payload, &state.transcript_hash())?;
    payload_key.zeroize();
    state.mix_hash(&encrypted_payload_section);

    let message = HybridBoundNewSessionMessage::new(
        alice_ephemeral.representative(),
        encrypted_encap_section,
        encrypted_static_section,
        encrypted_payload_section,
    )?;
    let sender = HybridBoundNewSessionSender {
        chaining_key: state.chaining_key(),
        transcript_hash: state.transcript_hash(),
        ephemeral_secret: EciesEphemeralSecret::from_bytes(*alice_ephemeral.secret().as_bytes()),
        bob_static_public: *bob_static_public,
        decapsulation_key: kem.decapsulation_key,
    };
    Ok((message, sender))
}

/// Opens a hybrid ML-KEM-768 bound New Session.
pub fn open_bound_new_session_hybrid(
    bob_static_secret: &[u8; STATIC_PUBLIC_LENGTH],
    bob_static_public: &[u8; STATIC_PUBLIC_LENGTH],
    message: &HybridBoundNewSessionMessage,
) -> Result<OpenedHybridBoundNewSession, EciesError> {
    if bob_static_secret.iter().all(|byte| *byte == 0)
        || bob_static_public.iter().all(|byte| *byte == 0)
    {
        return Err(EciesError::AllZeroKey);
    }
    let alice_ephemeral_public = decode_representative(&message.representative)?;
    let mut state = EciesNoiseState::from_protocol_name(ECIES_HYBRID_MLKEM768_PROTOCOL_NAME);
    state.mix_hash(bob_static_public);
    state.mix_hash(&alice_ephemeral_public);

    let es_shared = diffie_hellman_checked(bob_static_secret, &alice_ephemeral_public)?;
    let mut section_key = state.mix_key(es_shared.as_ref())?;
    let encap_plain = aead_decrypt(
        &section_key,
        0,
        &message.encrypted_encap_section,
        &state.transcript_hash(),
    )?;
    state.mix_hash(&message.encrypted_encap_section);
    let static_plain = aead_decrypt(
        &section_key,
        1,
        &message.encrypted_static_section,
        &state.transcript_hash(),
    )?;
    section_key.zeroize();
    state.mix_hash(&message.encrypted_static_section);
    if static_plain.iter().all(|byte| *byte == 0) {
        return Err(EciesError::UnboundNewSessionNotSupported);
    }
    if encap_plain.len() != crate::mlkem::MLKEM768_ENCAP_KEY_LEN
        || static_plain.len() != STATIC_PUBLIC_LENGTH
    {
        return Err(EciesError::KemRejected);
    }
    let mut encapsulation_key = [0_u8; crate::mlkem::MLKEM768_ENCAP_KEY_LEN];
    encapsulation_key.copy_from_slice(&encap_plain);
    let mut alice_static_public = [0_u8; STATIC_PUBLIC_LENGTH];
    alice_static_public.copy_from_slice(&static_plain);

    let ss_shared = diffie_hellman_checked(bob_static_secret, &alice_static_public)?;
    let mut payload_key = state.mix_key(ss_shared.as_ref())?;
    let payload = aead_decrypt(
        &payload_key,
        0,
        &message.encrypted_payload_section,
        &state.transcript_hash(),
    )?;
    payload_key.zeroize();
    state.mix_hash(&message.encrypted_payload_section);

    Ok(OpenedHybridBoundNewSession {
        payload,
        responder: HybridNewSessionResponder {
            chaining_key: state.chaining_key(),
            transcript_hash: state.transcript_hash(),
            alice_ephemeral_public,
            alice_static_public,
            encapsulation_key,
        },
    })
}

/// Wire form of a hybrid ML-KEM-768 New Session Reply.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HybridNewSessionReplyMessage {
    /// Reply session tag.
    pub tag: [u8; SESSION_TAG_LENGTH],
    /// Elligator2 representative of Bob's ephemeral key.
    pub representative: EciesEphemeralRepresentative,
    /// Encrypted KEM ciphertext plus its MAC (`1088 + 16`).
    pub encrypted_ciphertext_section: Vec<u8>,
    /// MAC over the empty static section.
    pub key_section_mac: [u8; AEAD_TAG_LEN],
    /// Encrypted payload plus its MAC.
    pub encrypted_payload_section: Vec<u8>,
}

impl HybridNewSessionReplyMessage {
    /// Validates section lengths.
    pub fn new(
        tag: [u8; SESSION_TAG_LENGTH],
        representative: EciesEphemeralRepresentative,
        encrypted_ciphertext_section: Vec<u8>,
        key_section_mac: [u8; AEAD_TAG_LEN],
        encrypted_payload_section: Vec<u8>,
    ) -> Result<Self, EciesError> {
        if encrypted_ciphertext_section.len() != HYBRID_CIPHERTEXT_SECTION_LEN {
            return Err(EciesError::CiphertextTooShort {
                actual: encrypted_ciphertext_section.len(),
                minimum: HYBRID_CIPHERTEXT_SECTION_LEN,
            });
        }
        if encrypted_payload_section.len() < AEAD_TAG_LEN {
            return Err(EciesError::CiphertextTooShort {
                actual: encrypted_payload_section.len(),
                minimum: AEAD_TAG_LEN,
            });
        }
        Ok(Self {
            tag,
            representative,
            encrypted_ciphertext_section,
            key_section_mac,
            encrypted_payload_section,
        })
    }

    /// Encodes the reply under `maximum`.
    pub fn encode_to_vec(&self, maximum: usize) -> Result<Vec<u8>, EciesError> {
        let total = SESSION_TAG_LENGTH
            + REPRESENTATIVE_LENGTH
            + self.encrypted_ciphertext_section.len()
            + AEAD_TAG_LEN
            + self.encrypted_payload_section.len();
        if total > maximum {
            return Err(EciesError::CiphertextTooLarge {
                actual: total,
                maximum,
            });
        }
        let mut output = Vec::with_capacity(total);
        output.extend_from_slice(&self.tag);
        output.extend_from_slice(self.representative.as_bytes());
        output.extend_from_slice(&self.encrypted_ciphertext_section);
        output.extend_from_slice(&self.key_section_mac);
        output.extend_from_slice(&self.encrypted_payload_section);
        Ok(output)
    }

    /// Decodes a hybrid New Session Reply.
    pub fn decode(input: &[u8], maximum: usize) -> Result<Self, EciesError> {
        if input.len() < HYBRID_NEW_SESSION_REPLY_MIN_LENGTH {
            return Err(EciesError::CiphertextTooShort {
                actual: input.len(),
                minimum: HYBRID_NEW_SESSION_REPLY_MIN_LENGTH,
            });
        }
        if input.len() > maximum {
            return Err(EciesError::CiphertextTooLarge {
                actual: input.len(),
                maximum,
            });
        }
        let mut tag = [0_u8; SESSION_TAG_LENGTH];
        tag.copy_from_slice(&input[..SESSION_TAG_LENGTH]);
        let rep_at = SESSION_TAG_LENGTH;
        let mut representative = [0_u8; REPRESENTATIVE_LENGTH];
        representative.copy_from_slice(&input[rep_at..rep_at + REPRESENTATIVE_LENGTH]);
        let ct_at = rep_at + REPRESENTATIVE_LENGTH;
        let ct_end = ct_at + HYBRID_CIPHERTEXT_SECTION_LEN;
        let mac_end = ct_end + AEAD_TAG_LEN;
        let mut key_section_mac = [0_u8; AEAD_TAG_LEN];
        key_section_mac.copy_from_slice(&input[ct_end..mac_end]);
        Self::new(
            tag,
            EciesEphemeralRepresentative::from_bytes(representative),
            input[ct_at..ct_end].to_vec(),
            key_section_mac,
            input[mac_end..].to_vec(),
        )
    }
}

/// Hybrid New Session Reply plus the post-split tag sets.
///
/// `outbound_tag_set` is Bob to Alice. `inbound_tag_set` is Alice to Bob.
pub struct SealedHybridNewSessionReply {
    /// Wire reply.
    pub message: HybridNewSessionReplyMessage,
    /// Bob-to-Alice tag set.
    pub outbound_tag_set: EciesTagSet,
    /// Alice-to-Bob tag set.
    pub inbound_tag_set: EciesTagSet,
}

impl fmt::Debug for SealedHybridNewSessionReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SealedHybridNewSessionReply")
            .finish_non_exhaustive()
    }
}

/// Opened hybrid New Session Reply.
///
/// `outbound_tag_set` is Alice to Bob. `inbound_tag_set` is Bob to Alice.
pub struct OpenedHybridNewSessionReply {
    /// Decrypted payload.
    pub payload: Vec<u8>,
    /// Alice-to-Bob tag set.
    pub outbound_tag_set: EciesTagSet,
    /// Bob-to-Alice tag set.
    pub inbound_tag_set: EciesTagSet,
}

fn hybrid_reply_keys(
    state: &EciesNoiseState,
) -> Result<(EciesTagSet, EciesTagSet, [u8; HKDF_OUTPUT_LEN]), EciesError> {
    let split = crate::hkdf_sha256_extract_and_expand(&state.chaining_key(), b"", b"", 64)
        .map_err(EciesError::Hkdf)?;
    let mut k_ab = [0_u8; HKDF_OUTPUT_LEN];
    k_ab.copy_from_slice(&split[..HKDF_OUTPUT_LEN]);
    let mut k_ba = [0_u8; HKDF_OUTPUT_LEN];
    k_ba.copy_from_slice(&split[HKDF_OUTPUT_LEN..]);
    let mut alice_to_bob = EciesTagSet::dh_initialize(&state.chaining_key(), &k_ab)?;
    alice_to_bob.begin_tag_ratchet()?;
    let mut bob_to_alice = EciesTagSet::dh_initialize(&state.chaining_key(), &k_ba)?;
    bob_to_alice.begin_tag_ratchet()?;
    k_ab.zeroize();
    let attach =
        crate::hkdf_sha256_extract_and_expand(&k_ba, b"", b"AttachPayloadKDF", HKDF_OUTPUT_LEN)
            .map_err(EciesError::Hkdf)?;
    k_ba.zeroize();
    let mut payload_key = [0_u8; HKDF_OUTPUT_LEN];
    payload_key.copy_from_slice(&attach);
    Ok((bob_to_alice, alice_to_bob, payload_key))
}

/// Seals a hybrid New Session Reply.
///
/// `ekem1` encrypts the KEM ciphertext under the `ee` key, then
/// `MixKey` consumes the shared secret before `se`.
pub fn seal_new_session_reply_hybrid<R: TryCryptoRng + ?Sized>(
    responder: &HybridNewSessionResponder,
    bob_static_secret: &[u8; STATIC_PUBLIC_LENGTH],
    payload: &[u8],
    rng: &mut R,
) -> Result<SealedHybridNewSessionReply, EciesError> {
    if bob_static_secret.iter().all(|byte| *byte == 0) {
        return Err(EciesError::AllZeroKey);
    }
    if payload.len() > MAX_NEW_SESSION_CIPHERTEXT {
        return Err(EciesError::CiphertextTooLarge {
            actual: payload.len(),
            maximum: MAX_NEW_SESSION_CIPHERTEXT,
        });
    }
    let mut nsr_tag_set = EciesTagSet::new_session_reply_tag_set(&responder.chaining_key)?;
    nsr_tag_set.begin_tag_ratchet()?;
    let reply_entry = nsr_tag_set.next_entry()?;
    let bob_ephemeral = EciesEphemeralKeypair::generate(rng)?;
    let bob_ephemeral_public = decode_representative(&bob_ephemeral.representative())?;
    let encapsulated = crate::mlkem::encapsulate_mlkem768(&responder.encapsulation_key, rng)
        .map_err(kem_rejected)?;

    let mut state = EciesNoiseState::from_protocol_name(ECIES_HYBRID_MLKEM768_PROTOCOL_NAME);
    state.set_from(&responder.chaining_key, &responder.transcript_hash);
    state.mix_hash(&reply_entry.tag);
    state.mix_hash(&bob_ephemeral_public);
    let ee_shared = diffie_hellman_checked(
        bob_ephemeral.secret().as_bytes(),
        &responder.alice_ephemeral_public,
    )?;
    let mut ee_key = state.mix_key(ee_shared.as_ref())?;
    let encrypted_ciphertext_section = aead_encrypt(
        &ee_key,
        0,
        &encapsulated.ciphertext,
        &state.transcript_hash(),
    )?;
    ee_key.zeroize();
    state.mix_hash(&encrypted_ciphertext_section);
    let mut shared = *encapsulated.shared_secret;
    let mut kem_key = state.mix_key(&shared)?;
    shared.zeroize();
    kem_key.zeroize();

    let se_shared = diffie_hellman_checked(
        bob_ephemeral.secret().as_bytes(),
        &responder.alice_static_public,
    )?;
    let mut se_key = state.mix_key(se_shared.as_ref())?;
    let key_section_mac = aead_encrypt(&se_key, 0, b"", &state.transcript_hash())?;
    se_key.zeroize();
    let mut key_section_mac_array = [0_u8; AEAD_TAG_LEN];
    key_section_mac_array.copy_from_slice(&key_section_mac);
    state.mix_hash(&key_section_mac);

    let (outbound_tag_set, inbound_tag_set, mut payload_key) = hybrid_reply_keys(&state)?;
    let encrypted_payload_section =
        aead_encrypt(&payload_key, 0, payload, &state.transcript_hash())?;
    payload_key.zeroize();
    let message = HybridNewSessionReplyMessage::new(
        reply_entry.tag,
        bob_ephemeral.representative(),
        encrypted_ciphertext_section,
        key_section_mac_array,
        encrypted_payload_section,
    )?;
    Ok(SealedHybridNewSessionReply {
        message,
        outbound_tag_set,
        inbound_tag_set,
    })
}

/// Opens a hybrid New Session Reply.
pub fn open_new_session_reply_hybrid(
    sender: &HybridBoundNewSessionSender,
    alice_static_secret: &[u8; STATIC_PUBLIC_LENGTH],
    reply: &HybridNewSessionReplyMessage,
) -> Result<OpenedHybridNewSessionReply, EciesError> {
    if alice_static_secret.iter().all(|byte| *byte == 0) {
        return Err(EciesError::AllZeroKey);
    }
    let bob_ephemeral_public = decode_representative(&reply.representative)?;
    let mut state = EciesNoiseState::from_protocol_name(ECIES_HYBRID_MLKEM768_PROTOCOL_NAME);
    state.set_from(&sender.chaining_key, &sender.transcript_hash);
    state.mix_hash(&reply.tag);
    state.mix_hash(&bob_ephemeral_public);
    let ee_shared =
        diffie_hellman_checked(sender.ephemeral_secret.as_bytes(), &bob_ephemeral_public)?;
    let mut ee_key = state.mix_key(ee_shared.as_ref())?;
    let ciphertext = aead_decrypt(
        &ee_key,
        0,
        &reply.encrypted_ciphertext_section,
        &state.transcript_hash(),
    )?;
    ee_key.zeroize();
    state.mix_hash(&reply.encrypted_ciphertext_section);
    if ciphertext.len() != crate::mlkem::MLKEM768_CIPHERTEXT_LEN {
        return Err(EciesError::KemRejected);
    }
    let mut ciphertext_bytes = [0_u8; crate::mlkem::MLKEM768_CIPHERTEXT_LEN];
    ciphertext_bytes.copy_from_slice(&ciphertext);
    let mut shared =
        crate::mlkem::decapsulate_mlkem768(&sender.decapsulation_key, &ciphertext_bytes)
            .map_err(kem_rejected)?;
    let mut kem_key = state.mix_key(shared.as_ref())?;
    shared.zeroize();
    kem_key.zeroize();

    let se_shared = diffie_hellman_checked(alice_static_secret, &bob_ephemeral_public)?;
    let mut se_key = state.mix_key(se_shared.as_ref())?;
    let key_section = aead_decrypt(&se_key, 0, &reply.key_section_mac, &state.transcript_hash())?;
    se_key.zeroize();
    if !key_section.is_empty() {
        return Err(EciesError::AuthenticationFailed);
    }
    state.mix_hash(&reply.key_section_mac);

    let (inbound_tag_set, outbound_tag_set, mut payload_key) = hybrid_reply_keys(&state)?;
    let payload = aead_decrypt(
        &payload_key,
        0,
        &reply.encrypted_payload_section,
        &state.transcript_hash(),
    )?;
    payload_key.zeroize();
    Ok(OpenedHybridNewSessionReply {
        payload,
        outbound_tag_set,
        inbound_tag_set,
    })
}

#[cfg(test)]
mod hybrid_tests {
    use super::*;
    use rand_core::{OsRng, TryRngCore};

    fn static_pair() -> ([u8; 32], [u8; 32]) {
        let mut seed = [0_u8; 32];
        OsRng.try_fill_bytes(&mut seed).expect("rng");
        let public = X25519PublicKey::from(&StaticSecret::from(seed)).to_bytes();
        (seed, public)
    }

    #[test]
    fn hybrid_new_session_round_trip_uses_mlkem768_lengths() {
        let (alice_secret, _) = static_pair();
        let (bob_secret, bob_public) = static_pair();
        let mut rng = OsRng;
        let ephemeral = EciesEphemeralKeypair::generate(&mut rng).expect("ephemeral");
        let payload = b"datetime";
        let (message, sender) = seal_bound_new_session_hybrid(
            &alice_secret,
            &ephemeral,
            &bob_public,
            payload,
            &mut rng,
        )
        .expect("seal ns");
        let encoded = message.encode_to_vec(MAX_NEW_SESSION_CIPHERTEXT).expect("encode");
        assert!(encoded.len() >= HYBRID_NEW_SESSION_MIN_LENGTH + payload.len());
        assert_eq!(message.encrypted_encap_section.len(), 1184 + 16);
        assert!(!hybrid_new_session_candidate(HYBRID_NEW_SESSION_MIN_LENGTH));
        assert!(hybrid_new_session_candidate(
            HYBRID_NEW_SESSION_CLASSIFY_MIN
        ));
        assert!(hybrid_new_session_candidate(encoded.len()));
        let short = HybridBoundNewSessionMessage::decode(
            &encoded[..HYBRID_NEW_SESSION_MIN_LENGTH - 1],
            MAX_NEW_SESSION_CIPHERTEXT,
        );
        assert!(matches!(short, Err(EciesError::CiphertextTooShort { .. })));

        let opened = open_bound_new_session_hybrid(&bob_secret, &bob_public, &message).expect("open");
        assert_eq!(opened.payload, payload);
        let sealed = seal_new_session_reply_hybrid(&opened.responder, &bob_secret, b"reply", &mut rng)
            .expect("seal nsr");
        assert_eq!(sealed.message.encrypted_ciphertext_section.len(), 1088 + 16);
        let reply_bytes = sealed
            .message
            .encode_to_vec(MAX_NEW_SESSION_CIPHERTEXT)
            .expect("encode nsr");
        assert!(reply_bytes.len() >= HYBRID_NEW_SESSION_REPLY_MIN_LENGTH);
        let parsed = HybridNewSessionReplyMessage::decode(&reply_bytes, MAX_NEW_SESSION_CIPHERTEXT)
            .expect("decode nsr");
        let opened_reply =
            open_new_session_reply_hybrid(&sender, &alice_secret, &parsed).expect("open nsr");
        assert_eq!(opened_reply.payload, b"reply");
    }
}
