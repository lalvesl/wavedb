//! The reading half of the pipelines: [`decode`], the stages the bytes were
//! written with, then `value`, `view`, `wire` or `bytes`.

use core::marker::PhantomData;

#[cfg(any(feature = "compress", feature = "compress-gzip"))]
use super::Codec;
#[cfg(feature = "compress-gzip")]
use super::Gzip;
#[cfg(feature = "compress")]
use super::On;
#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
use super::{Cipher, EncryptionKey};
use super::{Framing, Off};
use tools::ThinSlice;

use crate::view::{value_of, view_of};
use crate::{Result, WaveWire, Wire};

/// Bytes on their way to a value: [`decode`], the stages they were
/// written with, then `value`, `view` or `wire`.
#[must_use = "a pipeline does nothing until `value`, `view` or `wire`"]
pub struct Decode<'a, Crc = Off, Zip = Off, Enc = Off> {
    bytes: &'a [u8],
    // Set by the decrypt stage, read by the terminals when `Enc` is `On`.
    #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
    key: Option<&'a EncryptionKey>,
    stages: PhantomData<(Crc, Zip, Enc)>,
}

/// Start decoding `bytes`: plain `[stack][heap]` until a stage is added.
pub const fn decode(bytes: &[u8]) -> Decode<'_> {
    Decode {
        bytes,
        #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
        key: None,
        stages: PhantomData,
    }
}

#[cfg(any(
    feature = "validation",
    feature = "compress",
    feature = "compress-gzip",
    feature = "encrypt",
    feature = "encrypt-gcm"
))]
impl<'a, Crc, Zip, Enc> Decode<'a, Crc, Zip, Enc> {
    const fn stage<C, Z, E>(self) -> Decode<'a, C, Z, E> {
        Decode {
            bytes: self.bytes,
            #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
            key: self.key,
            stages: PhantomData,
        }
    }
}

#[cfg(feature = "validation")]
impl<'a, Zip, Enc> Decode<'a, Off, Zip, Enc> {
    /// The bytes are framed with a CRC32, checked before anything else.
    pub const fn checked(self) -> Decode<'a, super::On, Zip, Enc> {
        self.stage()
    }
}

#[cfg(feature = "compress")]
impl<'a, Crc, Enc> Decode<'a, Crc, Off, Enc> {
    /// The encoding is one zstd frame.
    pub const fn decompress(self) -> Decode<'a, Crc, On, Enc> {
        self.stage()
    }
}

#[cfg(feature = "compress-gzip")]
impl<'a, Crc, Enc> Decode<'a, Crc, Off, Enc> {
    /// The encoding is one gzip member (RFC 1952). A pipeline has one
    /// codec: this and [`decompress`](Self::decompress) do not both
    /// compile.
    pub const fn decompress_gzip(self) -> Decode<'a, Crc, Gzip, Enc> {
        self.stage()
    }
}

#[cfg(feature = "encrypt-gcm")]
impl<'a, Crc, Zip> Decode<'a, Crc, Zip, Off> {
    /// The encoding is `[nonce][ciphertext][tag]` of AES-256-GCM (the
    /// browser's cipher), authenticated and decrypted under `key` after
    /// the CRC32 and before the decompression. A pipeline has one cipher:
    /// this and [`decrypt`](Self::decrypt) do not both compile.
    pub const fn decrypt_gcm(
        self,
        key: &'a EncryptionKey,
    ) -> Decode<'a, Crc, Zip, super::Gcm> {
        let mut staged = self.stage();
        staged.key = Some(key);
        staged
    }
}

#[cfg(feature = "encrypt")]
impl<'a, Crc, Zip> Decode<'a, Crc, Zip, Off> {
    /// The encoding is `[nonce][ciphertext][tag]`, authenticated and
    /// decrypted under `key` after the CRC32 and before the decompression.
    pub const fn decrypt(
        self,
        key: &'a EncryptionKey,
    ) -> Decode<'a, Crc, Zip, super::On> {
        let mut staged = self.stage();
        staged.key = Some(key);
        staged
    }
}

impl<'a, Crc: Framing> Decode<'a, Crc, Off, Off> {
    /// The value, owned.
    ///
    /// # Errors
    /// The frame's check, then every error a decode raises.
    pub fn value<T: WaveWire>(self) -> Result<T> {
        value_of(Crc::payload(self.bytes)?)
    }

    /// The value, borrowed from the bytes.
    ///
    /// # Errors
    /// As [`value`](Self::value).
    pub fn view<T: WaveWire>(self) -> Result<T::Ref<'a>> {
        view_of::<T>(Crc::payload(self.bytes)?)
    }

    /// The value's encoding in a buffer of its own, checked.
    ///
    /// # Errors
    /// As [`value`](Self::value).
    pub fn wire<T: WaveWire>(self) -> Result<Wire<T>> {
        let payload = Crc::payload(self.bytes)?;
        view_of::<T>(payload)?;
        Ok(Wire::new(ThinSlice::from_slice(payload), 0))
    }
}

/// `value` and `wire` over a `bytes` that owns what it returns.
#[cfg(any(
    feature = "compress",
    feature = "compress-gzip",
    feature = "encrypt",
    feature = "encrypt-gcm"
))]
macro_rules! owned_terminals {
    () => {
        /// The value, owned.
        ///
        /// # Errors
        /// As [`bytes`](Self::bytes), then every error a decode
        /// raises.
        pub fn value<T: WaveWire>(self) -> Result<T> {
            value_of(&self.bytes()?)
        }

        /// The value's encoding in a buffer of its own, checked: its views
        /// borrow from it.
        ///
        /// # Errors
        /// As [`value`](Self::value).
        pub fn wire<T: WaveWire>(self) -> Result<Wire<T>> {
            let raw = self.bytes()?;
            view_of::<T>(&raw)?;
            Ok(Wire::new(raw, 0))
        }
    };
}

#[cfg(any(feature = "compress", feature = "compress-gzip"))]
impl<Crc: Framing, Z: Codec> Decode<'_, Crc, Z, Off> {
    /// The encoding, decompressed: what a caller keeps as its buffer.
    ///
    /// # Errors
    /// The frame's check, then
    /// [`Error::Decompress`](crate::Error::Decompress) for bytes that are
    /// not one frame of the codec's, of a known size, or do not decompress
    /// to it.
    pub fn bytes(self) -> Result<ThinSlice<u8>> {
        Z::decompress(Crc::payload(self.bytes)?).map(ThinSlice::from_vec)
    }

    owned_terminals!();
}

#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
impl<Crc: Framing, E: Cipher> Decode<'_, Crc, Off, E> {
    /// The encoding, decrypted: what a caller keeps as its buffer.
    ///
    /// # Errors
    /// The frame's check, then [`Error::Decrypt`](crate::Error::Decrypt)
    /// for a frame that does not authenticate under the key.
    pub fn bytes(self) -> Result<ThinSlice<u8>> {
        E::decrypt(Crc::payload(self.bytes)?, self.key()?)
            .map(ThinSlice::from_vec)
    }

    owned_terminals!();
}

#[cfg(all(
    any(feature = "compress", feature = "compress-gzip"),
    any(feature = "encrypt", feature = "encrypt-gcm")
))]
impl<Crc: Framing, Z: Codec, E: Cipher> Decode<'_, Crc, Z, E> {
    /// The encoding, decrypted and decompressed: what a caller keeps as
    /// its buffer.
    ///
    /// # Errors
    /// The frame's check, [`Error::Decrypt`](crate::Error::Decrypt) for a
    /// frame that does not authenticate under the key, then
    /// [`Error::Decompress`](crate::Error::Decompress).
    pub fn bytes(self) -> Result<ThinSlice<u8>> {
        let frame = E::decrypt(Crc::payload(self.bytes)?, self.key()?)?;
        Z::decompress(&frame).map(ThinSlice::from_vec)
    }

    owned_terminals!();
}

#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
impl<Crc, Zip, E: Cipher> Decode<'_, Crc, Zip, E> {
    fn key(&self) -> Result<&EncryptionKey> {
        self.key.ok_or(crate::Error::Decrypt)
    }
}

#[cfg(feature = "validation")]
impl<Zip, Enc> Decode<'_, super::On, Zip, Enc> {
    /// The scrub's read: whether the CRC32 matches the frame as stored,
    /// and nothing else. It needs no key and decrypts, decompresses and
    /// decodes nothing, so whichever stages the chain names, they are
    /// ignored.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`](crate::Error::UnexpectedEof) for bytes too
    /// short to hold a CRC32, [`Error::CrcMismatch`](crate::Error::CrcMismatch)
    /// for a frame that does not match it.
    pub fn verify(self) -> Result<()> {
        super::On::payload(self.bytes).map(|_| ())
    }
}
