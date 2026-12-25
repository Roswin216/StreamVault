use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::sync::atomic::{compiler_fence, Ordering};

use crate::error::{ArchiveError, Result};
use crate::manifest::to_hex_lower;

/// OWASP 2025 PBKDF2-HMAC-SHA256 recommended work factor (legacy 100,000 manifests still decrypt seamlessly).
pub const DEFAULT_PBKDF2_ITERATIONS: u32 = 600_000;
pub const AES_GCM_TAG_LEN: usize = 16;

/// Self-describing streaming file encryption format (`SVEF01`) for Direct Uncompressed Uploads.
pub const SVEF_MAGIC: &[u8; 6] = b"SVEF01";
pub const SVEF_HEADER_LEN: usize = 36;
/// Default chunk size for direct-file streaming E2EE (4 MiB -> ~4 MiB RAM, zero temp disk).
pub const SVEF_DEFAULT_CHUNK_KIB: u16 = 4096;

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

impl Drop for SegmentCrypto {
    fn drop(&mut self) {
        for b in &mut self.key {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        for b in &mut self.nonce_prefix {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Generate a deterministic, zero-knowledge opaque filename (`sv_<12-hex>_<index:03>.bin`)
/// so Telegram chat history never reveals real folder or file names when E2EE is enabled.
pub fn blinded_blob_name(seed: &str, index: u32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"streamvault-blind-name-v1:");
    hasher.update(seed.as_bytes());
    hasher.update(b":");
    hasher.update(index.to_le_bytes());
    let hex = to_hex_lower(&hasher.finalize());
    format!("sv_{}_{index:03}.bin", &hex[..12])
}

/// Exact byte length of an `SVEF01` encrypted stream for a given plaintext length and chunk size.
pub fn svef_encrypted_size(plain_size: u64, chunk_kib: u16) -> u64 {
    let chunk_size = (chunk_kib.max(1) as u64) * 1024;
    let num_chunks = if plain_size == 0 {
        1
    } else {
        plain_size.div_ceil(chunk_size)
    };
    SVEF_HEADER_LEN as u64 + num_chunks * (4 + AES_GCM_TAG_LEN as u64) + plain_size
}

/// Returns `true` if `data` starts with the `SVEF01` streaming file E2EE header.
pub fn is_svef_encrypted(data: &[u8]) -> bool {
    data.len() >= SVEF_HEADER_LEN && &data[..6] == SVEF_MAGIC
}

/// Streaming authenticated encryption (`SVEF01`) for an arbitrary file reader into a writer.
///
/// Format:
/// - 36-byte header: `b"SVEF01"[6] || chunk_kib_le[2] || iterations_le[4] || salt[16] || nonce_prefix[8]`
/// - Sequence of chunks `0..N`: `plain_len_le[4] || AES-256-GCM(chunk, nonce=prefix||idx_be, aad=b"SVEF01"||idx_le||is_final)`
///
/// The final chunk is always marked with `is_final = 1` in AAD, preventing truncation attacks
/// even on 0-byte files (which emit a single authenticated 0-byte final chunk).
pub fn encrypt_svef_stream<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    passphrase: &str,
) -> Result<u64> {
    encrypt_svef_stream_with_params(
        &mut reader,
        &mut writer,
        passphrase,
        SVEF_DEFAULT_CHUNK_KIB,
        DEFAULT_PBKDF2_ITERATIONS,
    )
}

pub fn encrypt_svef_stream_with_params<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    passphrase: &str,
    chunk_kib: u16,
    iterations: u32,
) -> Result<u64> {
    if passphrase.is_empty() {
        return Err(ArchiveError::InvalidConfig(
            "encryption passphrase cannot be empty".into(),
        ));
    }
    let chunk_size = (chunk_kib.max(1) as usize) * 1024;
    let mut salt = [0u8; 16];
    let mut nonce_prefix = [0u8; 8];
    getrandom::getrandom(&mut salt)
        .map_err(|e| ArchiveError::Crypto(format!("RNG failed for salt: {e}")))?;
    getrandom::getrandom(&mut nonce_prefix)
        .map_err(|e| ArchiveError::Crypto(format!("RNG failed for nonce prefix: {e}")))?;

    let mut key = [0u8; 32];
    pbkdf2::<Hmac<Sha256>>(passphrase.as_bytes(), &salt, iterations, &mut key)
        .map_err(|e| ArchiveError::Crypto(format!("PBKDF2 failed: {e}")))?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| ArchiveError::Crypto(format!("AES key init failed: {e}")))?;

    let mut header = [0u8; SVEF_HEADER_LEN];
    header[0..6].copy_from_slice(SVEF_MAGIC);
    header[6..8].copy_from_slice(&chunk_kib.max(1).to_le_bytes());
    header[8..12].copy_from_slice(&iterations.to_le_bytes());
    header[12..28].copy_from_slice(&salt);
    header[28..36].copy_from_slice(&nonce_prefix);
    writer.write_all(&header)?;
    let mut written = SVEF_HEADER_LEN as u64;

    let mut cur_buf = vec![0u8; chunk_size];
    let mut next_buf = vec![0u8; chunk_size];
    let mut cur_len = read_full_chunk(reader, &mut cur_buf)?;
    let mut chunk_idx: u32 = 0;

    loop {
        let next_len = if cur_len == chunk_size {
            read_full_chunk(reader, &mut next_buf)?
        } else {
            0
        };
        let is_final: u8 = if next_len == 0 { 1 } else { 0 };

        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[0..8].copy_from_slice(&nonce_prefix);
        nonce_bytes[8..12].copy_from_slice(&chunk_idx.to_be_bytes());
        let mut aad = [0u8; 11];
        aad[0..6].copy_from_slice(SVEF_MAGIC);
        aad[6..10].copy_from_slice(&chunk_idx.to_le_bytes());
        aad[10] = is_final;

        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &cur_buf[..cur_len],
                    aad: &aad,
                },
            )
            .map_err(|e| ArchiveError::Crypto(format!("SVEF encrypt failed: {e}")))?;

        writer.write_all(&(cur_len as u32).to_le_bytes())?;
        writer.write_all(&ct)?;
        written += 4 + ct.len() as u64;

        if is_final == 1 {
            break;
        }
        std::mem::swap(&mut cur_buf, &mut next_buf);
        cur_len = next_len;
        chunk_idx = chunk_idx
            .checked_add(1)
            .ok_or_else(|| ArchiveError::Crypto("SVEF chunk index overflow".into()))?;
    }

    for b in &mut key {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
    Ok(written)
}

fn read_full_chunk<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = reader.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

/// Decrypt an entire `SVEF01` encrypted file payload in memory with full chunk-level
/// AES-256-GCM authentication and anti-truncation verification.
pub fn decrypt_svef_bytes(ciphertext: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    if !is_svef_encrypted(ciphertext) {
        return Err(ArchiveError::Crypto(
            "payload is not a valid SVEF01 encrypted file".into(),
        ));
    }
    if passphrase.is_empty() {
        return Err(ArchiveError::Crypto(
            "passphrase required to decrypt E2EE file".into(),
        ));
    }
    let chunk_kib = u16::from_le_bytes([ciphertext[6], ciphertext[7]]).max(1);
    let iterations =
        u32::from_le_bytes([ciphertext[8], ciphertext[9], ciphertext[10], ciphertext[11]]);
    if iterations == 0 || iterations > 5_000_000 {
        return Err(ArchiveError::Crypto(
            "invalid PBKDF2 iteration count in SVEF header".into(),
        ));
    }
    let salt = &ciphertext[12..28];
    let nonce_prefix = &ciphertext[28..36];

    let mut key = [0u8; 32];
    pbkdf2::<Hmac<Sha256>>(passphrase.as_bytes(), salt, iterations, &mut key)
        .map_err(|e| ArchiveError::Crypto(format!("PBKDF2 failed: {e}")))?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| ArchiveError::Crypto(format!("AES key init failed: {e}")))?;

    let max_chunk_plain = (chunk_kib as usize) * 1024;
    let mut pos = SVEF_HEADER_LEN;
    let mut chunk_idx: u32 = 0;
    let mut out = Vec::with_capacity(ciphertext.len().saturating_sub(SVEF_HEADER_LEN));
    let mut saw_final = false;

    while pos < ciphertext.len() {
        if pos + 4 > ciphertext.len() {
            return Err(ArchiveError::Crypto(
                "truncated SVEF chunk length header".into(),
            ));
        }
        let plain_len = u32::from_le_bytes([
            ciphertext[pos],
            ciphertext[pos + 1],
            ciphertext[pos + 2],
            ciphertext[pos + 3],
        ]) as usize;
        pos += 4;
        if plain_len > max_chunk_plain {
            return Err(ArchiveError::Crypto(
                "SVEF chunk exceeds declared max chunk size".into(),
            ));
        }
        let ct_len = plain_len + AES_GCM_TAG_LEN;
        if pos + ct_len > ciphertext.len() {
            return Err(ArchiveError::Crypto(
                "truncated SVEF chunk ciphertext".into(),
            ));
        }
        let ct_slice = &ciphertext[pos..pos + ct_len];
        pos += ct_len;
        let is_final: u8 = if pos == ciphertext.len() { 1 } else { 0 };

        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[0..8].copy_from_slice(nonce_prefix);
        nonce_bytes[8..12].copy_from_slice(&chunk_idx.to_be_bytes());
        let mut aad = [0u8; 11];
        aad[0..6].copy_from_slice(SVEF_MAGIC);
        aad[6..10].copy_from_slice(&chunk_idx.to_le_bytes());
        aad[10] = is_final;

        let plain = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: ct_slice,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                ArchiveError::Crypto(format!(
                    "E2EE decryption failed at chunk #{chunk_idx} (wrong passphrase or tampered data)"
                ))
            })?;
        out.extend_from_slice(&plain);
        if is_final == 1 {
            saw_final = true;
            break;
        }
        chunk_idx = chunk_idx
            .checked_add(1)
            .ok_or_else(|| ArchiveError::Crypto("SVEF chunk index overflow".into()))?;
    }

    for b in &mut key {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);

    if !saw_final {
        return Err(ArchiveError::Crypto(
            "SVEF stream truncated before final chunk".into(),
        ));
    }
    Ok(out)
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

    #[test]
    fn svef01_streaming_file_encryption_roundtrip_and_anti_tamper() {
        let payload = b"Zero-knowledge StreamVault file encryption test! ".repeat(500);
        let mut enc = Vec::new();
        encrypt_svef_stream_with_params(
            &mut payload.as_slice(),
            &mut enc,
            "my-secret-key",
            4,
            1_000,
        )
        .unwrap();
        assert_eq!(
            enc.len() as u64,
            svef_encrypted_size(payload.len() as u64, 4)
        );
        assert!(is_svef_encrypted(&enc));

        let dec = decrypt_svef_bytes(&enc, "my-secret-key").unwrap();
        assert_eq!(dec, payload);

        assert!(decrypt_svef_bytes(&enc, "wrong-key").is_err());

        let mut tampered = enc.clone();
        tampered[SVEF_HEADER_LEN + 10] ^= 0x01;
        assert!(decrypt_svef_bytes(&tampered, "my-secret-key").is_err());

        let truncated = &enc[..enc.len() - 20];
        assert!(decrypt_svef_bytes(truncated, "my-secret-key").is_err());

        let mut empty_enc = Vec::new();
        encrypt_svef_stream_with_params(&mut &[][..], &mut empty_enc, "k", 4, 1_000).unwrap();
        assert_eq!(
            decrypt_svef_bytes(&empty_enc, "k").unwrap(),
            Vec::<u8>::new()
        );

        let b1 = blinded_blob_name("secret-job", 1);
        let b2 = blinded_blob_name("secret-job", 1);
        let b3 = blinded_blob_name("secret-job", 2);
        assert_eq!(b1, b2);
        assert_ne!(b1, b3);
        assert!(b1.starts_with("sv_") && b1.ends_with("_001.bin"));
    }
}
