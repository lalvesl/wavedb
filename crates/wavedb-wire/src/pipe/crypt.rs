//! The encryption stage: AES-256-GCM-SIV over the bytes, framed
//! `[nonce 12 B][ciphertext][tag 16 B]`. The key and the nonce come from
//! the caller, the wire draws no entropy of its own (RFC 0090 section 4).

use aes_gcm_siv::aead::{AeadInOut, KeyInit};
use aes_gcm_siv::{Aes256GcmSiv, Key, Tag};
use zeroize::Zeroize;

use crate::{Error, Result};

/// The bytes of an [`EncryptionKey`].
pub const KEY_LEN: usize = 32;
/// The bytes of a [`Nonce`], the front of an encrypted frame.
pub const NONCE_LEN: usize = 12;
/// The bytes of the authentication tag, the end of an encrypted frame.
pub const TAG_LEN: usize = 16;
/// What an encrypted frame adds to the bytes it holds: nonce and tag.
pub const OVERHEAD: usize = NONCE_LEN + TAG_LEN;

/// A key of 32 bytes for AES-256-GCM-SIV. Zeroed when it drops; its
/// `Debug` shows nothing of it.
#[derive(Clone)]
pub struct EncryptionKey([u8; KEY_LEN]);

impl EncryptionKey {
    /// The key made of `bytes`.
    #[must_use]
    pub const fn new(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }
}

impl From<[u8; KEY_LEN]> for EncryptionKey {
    fn from(bytes: [u8; KEY_LEN]) -> Self {
        Self::new(bytes)
    }
}

impl Drop for EncryptionKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl core::fmt::Debug for EncryptionKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("EncryptionKey(..)")
    }
}

/// A nonce of 12 bytes, the caller's to draw: AES-256-GCM-SIV makes a
/// repeat under one key reveal only that two plaintexts were equal, but a
/// repeat is still not wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nonce([u8; NONCE_LEN]);

impl Nonce {
    /// The nonce made of `bytes`.
    #[must_use]
    pub const fn new(bytes: [u8; NONCE_LEN]) -> Self {
        Self(bytes)
    }

    /// Its bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; NONCE_LEN] {
        &self.0
    }
}

impl From<[u8; NONCE_LEN]> for Nonce {
    fn from(bytes: [u8; NONCE_LEN]) -> Self {
        Self::new(bytes)
    }
}

fn cipher(key: &EncryptionKey) -> Aes256GcmSiv {
    Aes256GcmSiv::new(&Key::<Aes256GcmSiv>::from(key.0))
}

/// `raw` as `[nonce][ciphertext][tag]`.
pub(super) fn encrypt(
    raw: &[u8],
    key: &EncryptionKey,
    nonce: Nonce,
) -> Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(raw.len() + OVERHEAD);
    frame.extend_from_slice(&nonce.0);
    frame.extend_from_slice(raw);
    let tag = cipher(key)
        .encrypt_inout_detached(
            &nonce.0.into(),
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
