//! The AES-256-GCM cipher (feature `encrypt-gcm`, RFC 0091 section 3): the
//! browser's WebCrypto has GCM and not GCM-SIV. The frame is the same,
//! `[nonce 12 B][ciphertext][tag 16 B]`, no associated data.
//!
//! GCM is **not** nonce-misuse resistant: a nonce repeated under one key
//! leaks the keystream and lets an attacker forge. The caller draws a fresh
//! random 96-bit nonce for every write.

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Tag};

use super::crypt::{EncryptionKey, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN};
use crate::{Error, Result};

fn cipher(key: &EncryptionKey) -> Aes256Gcm {
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key.as_bytes()))
}

/// `raw` as `[nonce][ciphertext][tag]`.
pub(super) fn encrypt(
    raw: &[u8],
    key: &EncryptionKey,
    nonce: Nonce,
) -> Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(raw.len() + OVERHEAD);
    frame.extend_from_slice(nonce.as_bytes());
    frame.extend_from_slice(raw);
    let tag = cipher(key)
        .encrypt_inout_detached(
            &(*nonce.as_bytes()).into(),
            &[],
            frame[NONCE_LEN..].as_mut().into(),
        )
        .map_err(|_| Error::Encrypt)?;
    frame.extend_from_slice(&tag);
    Ok(frame)
}

/// The bytes inside `frame`, authenticated and decrypted.
pub(super) fn decrypt(frame: &[u8], key: &EncryptionKey) -> Result<Vec<u8>> {
    let body = frame.len().checked_sub(OVERHEAD).ok_or(Error::Decrypt)?;
    let (nonce, rest) = frame.split_at(NONCE_LEN);
    let (cipher_text, tag) = rest.split_at(body);
    let nonce: [u8; NONCE_LEN] =
        nonce.try_into().map_err(|_| Error::Decrypt)?;
    let tag: [u8; TAG_LEN] = tag.try_into().map_err(|_| Error::Decrypt)?;
    let mut raw = cipher_text.to_vec();
    cipher(key)
        .decrypt_inout_detached(
            &nonce.into(),
            &[],
            raw.as_mut_slice().into(),
            &Tag::from(tag),
        )
        .map_err(|_| Error::Decrypt)?;
    Ok(raw)
}
