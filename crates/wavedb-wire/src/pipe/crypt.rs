//! What the encryption stages share: the key, the nonce and the frame's
//! sizes, `[nonce 12 B][ciphertext][tag 16 B]` for AES-256-GCM-SIV
//! (`siv.rs`, feature `encrypt`) and AES-256-GCM (`gcm.rs`, feature
//! `encrypt-gcm`) alike. The key and the nonce come from the caller, the
//! wire draws no entropy of its own (RFC 0090 section 4).

use zeroize::Zeroize;

/// The bytes of an [`EncryptionKey`].
pub const KEY_LEN: usize = 32;
/// The bytes of a [`Nonce`], the front of an encrypted frame.
pub const NONCE_LEN: usize = 12;
/// The bytes of the authentication tag, the end of an encrypted frame.
pub const TAG_LEN: usize = 16;
/// What an encrypted frame adds to the bytes it holds: nonce and tag.
pub const OVERHEAD: usize = NONCE_LEN + TAG_LEN;

/// A key of 32 bytes for AES-256-GCM-SIV or AES-256-GCM. Zeroed when it
/// drops; its `Debug` shows nothing of it.
#[derive(Clone)]
pub struct EncryptionKey([u8; KEY_LEN]);

impl EncryptionKey {
    /// The key made of `bytes`.
    #[must_use]
    pub const fn new(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Its bytes, for the ciphers.
    pub(super) const fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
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

/// A nonce of 12 bytes, the caller's to draw.
///
/// AES-256-GCM-SIV makes a
/// repeat under one key reveal only that two plaintexts were equal, but a
/// repeat is still not wanted. **AES-256-GCM (`encrypt_gcm`) is not
/// misuse-resistant**: a repeat under one key is catastrophic (the
/// keystream leaks and forgeries follow), so draw a fresh random 96-bit
/// nonce for every write (the browser's `crypto.getRandomValues`).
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
