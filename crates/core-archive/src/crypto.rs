use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::error::{ArchiveError, Result};
use crate::manifest::to_hex_lower;

pub const DEFAULT_PBKDF2_ITERATIONS: u32 = 100_000;
pub const AES_GCM_TAG_LEN: usize = 16;

/// Serializable encryption parameters stored inside [`crate::manifest::ArchiveManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEncryptionMeta {
    pub algorithm: String,
    pub kdf: String,
    pub iterations: u32,
    /// 16-byte random salt encoded as lowercase hex (32 chars).
    pub salt_hex: String,
    /// 8-byte random nonce prefix encoded as lowercase hex (16 chars).
    /// Each segment `index` uses a unique 12-byte nonce: `[nonce_prefix(8B) || index_be(4B)]`.
    pub nonce_prefix_hex: String,
}

/// Optional per-segment AES-256-GCM authenticated encryption engine.
///
/// Key is derived once via PBKDF2-HMAC-SHA256 from a user passphrase and random 16-byte salt.
/// Each segment is authenticated with AAD = `segment_index.to_le_bytes()` so segments cannot
/// be tampered with or reordered undetected.
#[derive(Clone)]
pub struct SegmentCrypto {
    key: [u8; 32],
    nonce_prefix: [u8; 8],
    meta: ArchiveEncryptionMeta,
}

impl SegmentCrypto {
    /// Generate fresh random salt & nonce prefix and derive an AES-256 key from `passphrase`.
    pub fn generate(passphrase: &str) -> Result<Self> {
        if passphrase.is_empty() {
            return Err(ArchiveError::InvalidConfig(
                "encryption passphrase cannot be empty".into(),
            ));
        }
        let mut salt = [0u8; 16];
        let mut nonce_prefix = [0u8; 8];
        getrandom::getrandom(&mut salt)
            .map_err(|e| ArchiveError::Crypto(format!("RNG failed for salt: {e}")))?;
        getrandom::getrandom(&mut nonce_prefix)
            .map_err(|e| ArchiveError::Crypto(format!("RNG failed for nonce prefix: {e}")))?;

        let meta = ArchiveEncryptionMeta {
            algorithm: "aes-256-gcm".into(),
            kdf: "pbkdf2-hmac-sha256".into(),
            iterations: DEFAULT_PBKDF2_ITERATIONS,
            salt_hex: to_hex_lower(&salt),
            nonce_prefix_hex: to_hex_lower(&nonce_prefix),
        };
        Self::from_meta(passphrase, &meta)
    }

    /// Reconstruct decryption/encryption context from stored manifest encryption metadata.
    pub fn from_meta(passphrase: &str, meta: &ArchiveEncryptionMeta) -> Result<Self> {
        if meta.algorithm != "aes-256-gcm" {
            return Err(ArchiveError::Crypto(format!(
                "unsupported encryption algorithm '{}'",
                meta.algorithm
            )));
        }
        let salt = decode_hex(&meta.salt_hex)?;
        let prefix_vec = decode_hex(&meta.nonce_prefix_hex)?;
        if salt.len() != 16 || prefix_vec.len() != 8 {
            return Err(ArchiveError::Crypto(
                "invalid salt or nonce prefix length in encryption metadata".into(),
            ));
        }
        let mut nonce_prefix = [0u8; 8];
        nonce_prefix.copy_from_slice(&prefix_vec);

        let mut key = [0u8; 32];
        pbkdf2::<Hmac<Sha256>>(passphrase.as_bytes(), &salt, meta.iterations, &mut key)
            .map_err(|e| ArchiveError::Crypto(format!("PBKDF2 failed: {e}")))?;

        Ok(Self {
            key,
            nonce_prefix,
            meta: meta.clone(),
        })
    }

    pub fn meta(&self) -> &ArchiveEncryptionMeta {
        &self.meta
    }

    /// Non-reversible verification fingerprint for validating a resume passphrase against
    /// a saved checkpoint before re-packing or uploading new segments.
    pub fn passphrase_verifier(&self) -> String {
        use sha2::Digest;
        let mut hasher = Sha256::new();
        hasher.update(b"streamvault-e2ee-check-v1:");
        hasher.update(self.key);
        to_hex_lower(&hasher.finalize())
    }

    fn nonce_for_segment(&self, segment_index: u32) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[0..8].copy_from_slice(&self.nonce_prefix);
        nonce[8..12].copy_from_slice(&segment_index.to_be_bytes());
        nonce
    }

    /// Encrypt one segment plaintext buffer (`output.len() == plaintext.len() + 16`).
    pub fn encrypt_segment(&self, segment_index: u32, plaintext: &[u8]) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| ArchiveError::Crypto(format!("AES key init failed: {e}")))?;
        let nonce_bytes = self.nonce_for_segment(segment_index);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = segment_index.to_le_bytes();
        cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|e| ArchiveError::Crypto(format!("AES-256-GCM encrypt failed: {e}")))
    }

    /// Decrypt and authenticate one segment buffer. Fails if passphrase is wrong or data tampered.
    pub fn decrypt_segment(&self, segment_index: u32, ciphertext: &[u8]) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| ArchiveError::Crypto(format!("AES key init failed: {e}")))?;
        let nonce_bytes = self.nonce_for_segment(segment_index);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = segment_index.to_le_bytes();
        cipher
            .decrypt(
                nonce,
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                ArchiveError::Crypto(format!(
                    "AES-256-GCM authentication failed on segment #{segment_index} (wrong passphrase or corrupted data)"
                ))
            })
    }
}

pub fn decode_hex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return Err(ArchiveError::Crypto("invalid hex length".into()));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let (pairs, _) = bytes.as_chunks::<2>();
    for &[hi_b, lo_b] in pairs {
        let hi = hex_nibble(hi_b)?;
        let lo = hex_nibble(lo_b)?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(ArchiveError::Crypto(format!(
            "invalid hex character '{}'",
            b as char
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_256_gcm_segment_roundtrip_and_tamper_detection() {
        let crypto = SegmentCrypto::generate("super-secret-passphrase").unwrap();
        let plain = b"StreamVault encrypted ZIP64 segment payload".repeat(128);
        let ct = crypto.encrypt_segment(1, &plain).unwrap();
        assert_eq!(ct.len(), plain.len() + AES_GCM_TAG_LEN);

        // Correct passphrase + index decrypts cleanly
        let dec = SegmentCrypto::from_meta("super-secret-passphrase", crypto.meta())
            .unwrap()
            .decrypt_segment(1, &ct)
            .unwrap();
        assert_eq!(dec, plain);

        // Wrong segment index fails AAD authentication
        assert!(crypto.decrypt_segment(2, &ct).is_err());

        // Wrong passphrase fails authentication
        let wrong = SegmentCrypto::from_meta("wrong-passphrase", crypto.meta()).unwrap();
        assert!(wrong.decrypt_segment(1, &ct).is_err());
    }
}
