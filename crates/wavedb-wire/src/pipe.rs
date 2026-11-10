//! Pipelines over the encoding: a value's bytes, framed with a CRC32
//! (`checked`, feature `validation`), zstd-compressed (`compress`, feature
//! `compress`) and encrypted (`encrypt`, feature `encrypt`), the stages
//! chained like an iterator's adapters.
//!
//! ```text
//! encode(&v).to_bytes()                        [stack][heap]
//! encode(&v).checked().to_bytes()              [crc32][stack][heap]
//! encode(&v).compress().to_bytes()?            zstd([stack][heap])
//! encode(&v).encrypt(&k, n).to_bytes()?        [nonce][aead([stack][heap])][tag]
//! encode(&v).compress().encrypt(&k, n).checked().to_bytes()?
//!                                              [crc32][nonce][aead(zstd(..))][tag]
//! ```
//!
//! - **The order of the calls does not matter.** The stages always apply
//!   compress, then encrypt, then crc32, whatever order they are named in:
//!   `.compress().checked()` makes the same bytes as `.checked().compress()`.
//!   The CRC32 is outermost, so a reader checks the bytes before anything
//!   decodes them (the decompressor never reads unchecked input) and a
//!   scrub can verify an encrypted frame without the key. Ciphertext does
//!   not compress, so the compression comes first.
//! - **The bytes say nothing of their stages.** No flag says whether they
//!   are checked, compressed or encrypted, nor by what algorithm: the
//!   reader names the stages, `decode(&bytes).checked().decrypt(&k)
//!   .decompress()`, as the writer did, in any order.
//! - **The frame keeps its own length.** zstd's frame header holds the
//!   decompressed size, and an encrypted frame is its plaintext plus 28
//!   bytes (nonce 12, tag 16). The CRC32 is the check of the frame, the
//!   tag the authentication of what it holds.
//! - **The stages are types.** A stage applies once (a second `.checked()`
//!   does not compile), a pipeline with compression or encryption is the
//!   only one whose `to_bytes` can fail, and `view` exists only without
//!   either, since decompressed or decrypted bytes have nothing to borrow
//!   from.

use core::marker::PhantomData;

use crate::{Result, WaveWire, to_wire};

#[cfg(feature = "encrypt")]
mod crypt;
#[cfg(feature = "encrypt")]
pub use crypt::{EncryptionKey, KEY_LEN, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN};
mod decode;
pub use decode::{Decode, decode};
#[cfg(feature = "compress")]
mod zip;
#[cfg(feature = "compress")]
pub use zip::LEVEL;

#[cfg(test)]
mod tests;

/// A stage the pipeline does not apply.
#[derive(Debug, Clone, Copy)]
pub struct Off;

/// A stage the pipeline applies.
#[derive(Debug, Clone, Copy)]
pub struct On;

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Off {}
    impl Sealed for super::On {}
}

/// Whether a pipeline frames its bytes with a CRC32: [`Off`], or [`On`]
/// (feature `validation`).
pub trait Framing: sealed::Sealed {
    /// `value`'s encoding, framed.
    #[doc(hidden)]
    fn encode<T: WaveWire>(value: &T) -> Vec<u8>;
    /// `payload` (already encoded), framed.
    #[doc(hidden)]
    fn seal(payload: Vec<u8>) -> Vec<u8>;
    /// The payload inside `bytes`, checked.
    ///
    /// # Errors
    /// A frame too short, or whose CRC32 does not match.
    #[doc(hidden)]
    fn payload(bytes: &[u8]) -> Result<&[u8]>;
}

impl Framing for Off {
    fn encode<T: WaveWire>(value: &T) -> Vec<u8> {
        to_wire(value)
    }

    fn seal(payload: Vec<u8>) -> Vec<u8> {
        payload
    }

    fn payload(bytes: &[u8]) -> Result<&[u8]> {
        Ok(bytes)
    }
}

#[cfg(feature = "validation")]
impl Framing for On {
    fn encode<T: WaveWire>(value: &T) -> Vec<u8> {
        crate::to_wire_checked(value)
    }

    fn seal(payload: Vec<u8>) -> Vec<u8> {
        crate::checked::seal(&payload)
    }

    fn payload(bytes: &[u8]) -> Result<&[u8]> {
        crate::checked::unseal(bytes)
    }
}

/// A value on its way to bytes: [`encode`], its stages, then `to_bytes`.
#[must_use = "a pipeline does nothing until `to_bytes`"]
pub struct Encode<'a, T, Crc = Off, Zip = Off, Enc = Off> {
    value: &'a T,
    // Read by the compress stage alone: a build without `compress` (the
    // browser's) only carries it.
    #[cfg_attr(not(feature = "compress"), allow(dead_code))]
    level: i32,
    // Set by the encrypt stage, read by `to_bytes` when `Enc` is `On`.
    #[cfg(feature = "encrypt")]
    secret: Option<(&'a EncryptionKey, Nonce)>,
    stages: PhantomData<(Crc, Zip, Enc)>,
}

/// Start encoding `value`: its plain `[stack][heap]` until a stage is
/// added.
pub const fn encode<T: WaveWire>(value: &T) -> Encode<'_, T> {
    Encode {
        value,
        level: 0,
        #[cfg(feature = "encrypt")]
        secret: None,
        stages: PhantomData,
    }
}

#[cfg(any(feature = "validation", feature = "compress", feature = "encrypt"))]
impl<'a, T, Crc, Zip, Enc> Encode<'a, T, Crc, Zip, Enc> {
    const fn stage<C, Z, E>(self) -> Encode<'a, T, C, Z, E> {
        Encode {
            value: self.value,
            level: self.level,
            #[cfg(feature = "encrypt")]
            secret: self.secret,
            stages: PhantomData,
        }
    }
}

#[cfg(feature = "validation")]
impl<'a, T, Zip, Enc> Encode<'a, T, Off, Zip, Enc> {
    /// Frame the bytes with a CRC32 of what follows it — outside the
    /// compression and the encryption, whatever the order of the calls.
    pub const fn checked(self) -> Encode<'a, T, On, Zip, Enc> {
        self.stage()
    }
}

#[cfg(feature = "compress")]
impl<'a, T, Crc, Enc> Encode<'a, T, Crc, Off, Enc> {
    /// Compress the encoding with zstd at [`LEVEL`].
    pub const fn compress(self) -> Encode<'a, T, Crc, On, Enc> {
        self.compress_at(LEVEL)
    }

    /// Compress the encoding with zstd at `level`.
    pub const fn compress_at(self, level: i32) -> Encode<'a, T, Crc, On, Enc> {
        let mut staged = self.stage();
        staged.level = level;
        staged
    }
}

#[cfg(feature = "encrypt")]
impl<'a, T, Crc, Zip> Encode<'a, T, Crc, Zip, Off> {
    /// Encrypt with AES-256-GCM-SIV under `key` and `nonce`, after the
    /// compression and inside the CRC32, whatever the order of the calls.
    /// The nonce is the caller's to draw; it travels in the frame.
    pub const fn encrypt(
        self,
        key: &'a EncryptionKey,
        nonce: Nonce,
    ) -> Encode<'a, T, Crc, Zip, On> {
        let mut staged = self.stage();
        staged.secret = Some((key, nonce));
        staged
    }
}

impl<T: WaveWire, Crc: Framing> Encode<'_, T, Crc, Off, Off> {
    /// The bytes.
    #[must_use]
    pub fn to_bytes(self) -> Vec<u8> {
        Crc::encode(self.value)
    }
}

#[cfg(feature = "compress")]
impl<T: WaveWire, Crc: Framing> Encode<'_, T, Crc, On, Off> {
    /// The bytes.
    ///
    /// # Errors
    /// [`Error::Compress`](crate::Error::Compress) when zstd fails, which
    /// only an allocation can make it do.
    pub fn to_bytes(self) -> Result<Vec<u8>> {
        let compressed = zip::compress(&to_wire(self.value), self.level)?;
        Ok(Crc::seal(compressed))
    }
}

#[cfg(feature = "encrypt")]
impl<T: WaveWire, Crc: Framing, Zip> Encode<'_, T, Crc, Zip, On> {
    fn encrypted(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let (key, nonce) = self.secret.ok_or(crate::Error::Encrypt)?;
        crypt::encrypt(plain, key, nonce).map(Crc::seal)
    }
}

impl<'a, Crc: Framing> Decode<'a, Crc, Off> {
    /// The value, owned.
    ///
    /// # Errors
    /// The frame's check, then every error [`from_wire`] raises.
    pub fn value<T: WaveWire>(self) -> Result<T> {
        from_wire(Crc::payload(self.bytes)?)
    }

    /// The value, borrowed from the bytes.
    ///
    /// # Errors
    /// As [`value`](Self::value).
    pub fn view<T: WaveWire>(self) -> Result<T::Ref<'a>> {
        view_wire::<T>(Crc::payload(self.bytes)?)
    }

    /// The value's encoding in a buffer of its own, checked.
    ///
    /// # Errors
    /// As [`value`](Self::value).
    pub fn wire<T: WaveWire>(self) -> Result<Wire<T>> {
        let payload = Crc::payload(self.bytes)?;
        view_wire::<T>(payload)?;
        Ok(Wire::new(payload.into(), 0))
    }
}

#[cfg(feature = "compress")]
impl<Crc: Framing> Decode<'_, Crc, On> {
    /// The encoding, decompressed: what a caller keeps as its buffer.
    ///
    /// # Errors
    /// The frame's check, then
    /// [`Error::Decompress`](crate::Error::Decompress) for bytes that are
    /// not one zstd frame of a known size, or do not decompress to it.
    pub fn bytes(self) -> Result<Vec<u8>> {
        zip::decompress(Crc::payload(self.bytes)?)
    }

    /// The value, owned.
    ///
    /// # Errors
    /// As [`bytes`](Self::bytes), then every error [`from_wire`] raises.
    pub fn value<T: WaveWire>(self) -> Result<T> {
        from_wire(&self.bytes()?)
    }

    /// The value's encoding in a buffer of its own, checked: its views
    /// borrow from it.
    ///
    /// # Errors
    /// As [`value`](Self::value).
    pub fn wire<T: WaveWire>(self) -> Result<Wire<T>> {
        let raw = self.bytes()?;
        view_wire::<T>(&raw)?;
        Ok(Wire::new(raw.into_boxed_slice(), 0))
    }
}
