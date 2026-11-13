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
//! - **One codec a pipeline.** `compress_gzip()` (feature `compress-gzip`,
//!   RFC 0091) takes zstd's place with one plain gzip member, the browser's
//!   codec; the compression's type-state names the codec, so the two on one
//!   chain do not compile, and the reader names the one the writer used.
//! - **Bytes out are a `ThinSlice<u8>`, allocated once (RFC 0092).** A plain
//!   (or only checked) encoding knows its length before it is written,
//!   `STACK_SIZE` plus `heap_size()` (plus the 4-byte CRC): it is written
//!   straight into a block of that length by [`Out`](crate::Out), the
//!   `ThinSlice` the caller keeps, with no `Vec` in between. A compressed or
//!   encrypted output learns its length at the end, and costs **one copy**
//!   (the codec's own `Vec` moved into the block, or framed into it by the
//!   CRC stage), not a buffer at the codec's bound (zstd's `compress_bound`,
//!   deflate's, the AEAD's 28 bytes) shrunk after. Why: the codec crates
//!   write into a `Vec` they grow, so a bound buffer would have to be
//!   handed to them as a slice and shrunk by a reallocation, which the
//!   allocator may answer with a copy anyway; the one copy is a `memcpy`
//!   of the already-smaller output, beside the compression or the cipher
//!   it follows. `encode(&v).wire()` exists on the plain chain alone: a
//!   `Wire<T>` holds `[stack][heap]`, and a stage's frame has no view to
//!   borrow.
//! - **The stages are types.** A stage applies once (a second `.checked()`
//!   does not compile), a pipeline with compression or encryption is the
//!   only one whose `to_bytes` can fail, and `view` exists only without
//!   either, since decompressed or decrypted bytes have nothing to borrow
//!   from.

use core::marker::PhantomData;

use tools::ThinSlice;

use crate::out::plain;
use crate::{Result, WaveWire, Wire};

#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
mod crypt;
#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
pub use crypt::{EncryptionKey, KEY_LEN, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN};
mod decode;
pub use decode::{Decode, decode};
#[cfg(feature = "encrypt-gcm")]
mod gcm;
#[cfg(feature = "compress-gzip")]
mod gzip;
#[cfg(feature = "encrypt")]
mod siv;
#[cfg(feature = "compress-gzip")]
pub use gzip::GZIP_LEVEL;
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

/// The compression type-state of a gzip pipeline (feature `compress-gzip`):
/// where [`On`] means zstd.
#[cfg(feature = "compress-gzip")]
#[derive(Debug, Clone, Copy)]
pub struct Gzip;

/// The encryption type-state of an AES-256-GCM pipeline (feature
/// `encrypt-gcm`): where [`On`] means AES-256-GCM-SIV.
#[cfg(feature = "encrypt-gcm")]
#[derive(Debug, Clone, Copy)]
pub struct Gcm;

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Off {}
    impl Sealed for super::On {}
    #[cfg(feature = "compress-gzip")]
    impl Sealed for super::Gzip {}
    #[cfg(feature = "encrypt-gcm")]
    impl Sealed for super::Gcm {}
}

/// A pipeline's cipher, named by its type-state.
///
/// [`On`] is AES-256-GCM-SIV
/// (feature `encrypt`, the node's), [`Gcm`] is AES-256-GCM (feature
/// `encrypt-gcm`, the browser's: the WebCrypto has no GCM-SIV). Both frame
/// `[nonce 12][ciphertext][tag 16]`. A pipeline has one cipher, so two on
/// one chain do not compile.
///
/// **GCM is not nonce-misuse resistant**: draw a fresh random 96-bit nonce
/// for every write under `encrypt_gcm`.
#[cfg_attr(
    all(feature = "encrypt", feature = "encrypt-gcm"),
    doc = "
```compile_fail
use wavedb_wire::{EncryptionKey, Nonce, encode};
let (k, n) = (EncryptionKey::new([0; 32]), Nonce::new([0; 12]));
let _ = encode(&1u32).encrypt(&k, n).encrypt_gcm(&k, n);
```

```compile_fail
use wavedb_wire::{EncryptionKey, Nonce, encode};
let (k, n) = (EncryptionKey::new([0; 32]), Nonce::new([0; 12]));
let _ = encode(&1u32).encrypt_gcm(&k, n).encrypt(&k, n);
```

```compile_fail
use wavedb_wire::{EncryptionKey, decode};
let k = EncryptionKey::new([0; 32]);
let _ = decode(&[]).decrypt(&k).decrypt_gcm(&k);
```

```compile_fail
use wavedb_wire::{EncryptionKey, decode};
let k = EncryptionKey::new([0; 32]);
let _ = decode(&[]).decrypt_gcm(&k).decrypt(&k);
```"
)]
#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
pub trait Cipher: sealed::Sealed {
    /// `raw` as `[nonce][ciphertext][tag]`.
    ///
    /// # Errors
    /// [`Error::Encrypt`](crate::Error::Encrypt).
    #[doc(hidden)]
    fn encrypt(
        raw: &[u8],
        key: &EncryptionKey,
        nonce: Nonce,
    ) -> Result<Vec<u8>>;
    /// The bytes inside `frame`, authenticated and decrypted.
    ///
    /// # Errors
    /// [`Error::Decrypt`](crate::Error::Decrypt).
    #[doc(hidden)]
    fn decrypt(frame: &[u8], key: &EncryptionKey) -> Result<Vec<u8>>;
}

#[cfg(feature = "encrypt")]
impl Cipher for On {
    fn encrypt(
        raw: &[u8],
        key: &EncryptionKey,
        nonce: Nonce,
    ) -> Result<Vec<u8>> {
        siv::encrypt(raw, key, nonce)
    }

    fn decrypt(frame: &[u8], key: &EncryptionKey) -> Result<Vec<u8>> {
        siv::decrypt(frame, key)
    }
}

#[cfg(feature = "encrypt-gcm")]
impl Cipher for Gcm {
    fn encrypt(
        raw: &[u8],
        key: &EncryptionKey,
        nonce: Nonce,
    ) -> Result<Vec<u8>> {
        gcm::encrypt(raw, key, nonce)
    }

    fn decrypt(frame: &[u8], key: &EncryptionKey) -> Result<Vec<u8>> {
        gcm::decrypt(frame, key)
    }
}

/// A pipeline's compression, named by its type-state: [`On`] is zstd
/// (feature `compress`), [`Gzip`] is gzip (feature `compress-gzip`). A
/// pipeline has one codec, so two on one chain do not compile:
///
/// (The examples below are there when both codecs are built.)
#[cfg_attr(
    all(feature = "compress", feature = "compress-gzip"),
    doc = "
```compile_fail
use wavedb_wire::encode;
let _ = encode(&1u32).compress().compress_gzip();
```

```compile_fail
use wavedb_wire::encode;
let _ = encode(&1u32).compress_gzip().compress();
```

```compile_fail
use wavedb_wire::decode;
let _ = decode(&[]).decompress_gzip().decompress();
```

```compile_fail
use wavedb_wire::decode;
let _ = decode(&[]).decompress().decompress_gzip();
```"
)]
#[cfg(any(feature = "compress", feature = "compress-gzip"))]
pub trait Codec: sealed::Sealed {
    /// `raw` compressed at `level`.
    ///
    /// # Errors
    /// [`Error::Compress`](crate::Error::Compress).
    #[doc(hidden)]
    fn compress(raw: &[u8], level: i32) -> Result<Vec<u8>>;
    /// The bytes `frame` holds.
    ///
    /// # Errors
    /// [`Error::Decompress`](crate::Error::Decompress).
    #[doc(hidden)]
    fn decompress(frame: &[u8]) -> Result<Vec<u8>>;
}

#[cfg(feature = "compress")]
impl Codec for On {
    fn compress(raw: &[u8], level: i32) -> Result<Vec<u8>> {
        zip::compress(raw, level)
    }

    fn decompress(frame: &[u8]) -> Result<Vec<u8>> {
        zip::decompress(frame)
    }
}

#[cfg(feature = "compress-gzip")]
impl Codec for Gzip {
    fn compress(raw: &[u8], level: i32) -> Result<Vec<u8>> {
        gzip::compress(raw, level)
    }

    fn decompress(frame: &[u8]) -> Result<Vec<u8>> {
        gzip::decompress(frame)
    }
}

/// Whether a pipeline frames its bytes with a CRC32: [`Off`], or [`On`]
/// (feature `validation`).
pub trait Framing: sealed::Sealed {
    /// `value`'s encoding, framed.
    #[doc(hidden)]
    fn encode<T: WaveWire>(value: &T) -> ThinSlice<u8>;
    /// `payload` (already encoded), framed.
    #[doc(hidden)]
    fn seal(payload: Vec<u8>) -> ThinSlice<u8>;
    /// The payload inside `bytes`, checked.
    ///
    /// # Errors
    /// A frame too short, or whose CRC32 does not match.
    #[doc(hidden)]
    fn payload(bytes: &[u8]) -> Result<&[u8]>;
}

impl Framing for Off {
    fn encode<T: WaveWire>(value: &T) -> ThinSlice<u8> {
        plain(value)
    }

    fn seal(payload: Vec<u8>) -> ThinSlice<u8> {
        ThinSlice::from_vec(payload)
    }

    fn payload(bytes: &[u8]) -> Result<&[u8]> {
        Ok(bytes)
    }
}

#[cfg(feature = "validation")]
impl Framing for On {
    fn encode<T: WaveWire>(value: &T) -> ThinSlice<u8> {
        let mut out = crate::Out::with_len(
            crate::CRC_PREFIX_LEN + T::STACK_SIZE + value.heap_size(),
        );
        out.resize(crate::CRC_PREFIX_LEN, 0); // the slot, patched below
        value.encode_stack(&mut out);
        value.encode_heap(&mut out);
        let crc = crc32fast::hash(
            out.written()
                .get(crate::CRC_PREFIX_LEN..)
                .unwrap_or_default(),
        );
        out.patch(0, &crc.to_le_bytes());
        out.finish()
    }

    fn seal(payload: Vec<u8>) -> ThinSlice<u8> {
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
    // Read by the compress stages alone: a build without one only carries
    // it.
    #[cfg_attr(
        not(any(feature = "compress", feature = "compress-gzip")),
        allow(dead_code)
    )]
    level: i32,
    // Set by the encrypt stage, read by `to_bytes` when `Enc` is `On`.
    #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
    secret: Option<(&'a EncryptionKey, Nonce)>,
    stages: PhantomData<(Crc, Zip, Enc)>,
}

/// Start encoding `value`: its plain `[stack][heap]` until a stage is
/// added.
pub const fn encode<T: WaveWire>(value: &T) -> Encode<'_, T> {
    Encode {
        value,
        level: 0,
        #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
        secret: None,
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
impl<'a, T, Crc, Zip, Enc> Encode<'a, T, Crc, Zip, Enc> {
    const fn stage<C, Z, E>(self) -> Encode<'a, T, C, Z, E> {
        Encode {
            value: self.value,
            level: self.level,
            #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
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

#[cfg(feature = "compress-gzip")]
impl<'a, T, Crc, Enc> Encode<'a, T, Crc, Off, Enc> {
    /// Compress the encoding with gzip at [`GZIP_LEVEL`]: one plain gzip
    /// member (RFC 1952), the codec of the browser. A pipeline has one
    /// codec: this and [`compress`](Self::compress) do not both compile.
    pub const fn compress_gzip(self) -> Encode<'a, T, Crc, Gzip, Enc> {
        self.compress_gzip_at(GZIP_LEVEL)
    }

    /// Compress the encoding with gzip at `level`, 0 through 9 (a level
    /// outside them is clamped).
    pub const fn compress_gzip_at(
        self,
        level: i32,
    ) -> Encode<'a, T, Crc, Gzip, Enc> {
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

#[cfg(feature = "encrypt-gcm")]
impl<'a, T, Crc, Zip> Encode<'a, T, Crc, Zip, Off> {
    /// Encrypt with AES-256-GCM (the cipher of the browser's WebCrypto)
    /// under `key` and `nonce`, after the compression and inside the
    /// CRC32, whatever the order of the calls; the frame is the same as
    /// [`encrypt`](Self::encrypt)'s. A pipeline has one cipher.
    ///
    /// **GCM is not nonce-misuse resistant**: a nonce repeated under one
    /// key leaks the keystream and lets an attacker forge. Draw a fresh
    /// random 96-bit nonce for every write (the browser's
    /// `crypto.getRandomValues`).
    pub const fn encrypt_gcm(
        self,
        key: &'a EncryptionKey,
        nonce: Nonce,
    ) -> Encode<'a, T, Crc, Zip, Gcm> {
        let mut staged = self.stage();
        staged.secret = Some((key, nonce));
        staged
    }
}

impl<T: WaveWire, Crc: Framing> Encode<'_, T, Crc, Off, Off> {
    /// The bytes.
    #[must_use]
    pub fn to_bytes(self) -> ThinSlice<u8> {
        Crc::encode(self.value)
    }
}

impl<T: WaveWire> Encode<'_, T, Off, Off, Off> {
    /// The plain encoding in a [`Wire`]: its buffer is the `[stack][heap]`
    /// and nothing else, so this exists on a plain chain alone (a stage
    /// frames, compresses or encrypts the bytes, which a `Wire`'s views
    /// could not borrow from).
    #[must_use]
    pub fn wire(self) -> Wire<T> {
        Wire::new(plain(self.value), 0)
    }
}

#[cfg(any(feature = "compress", feature = "compress-gzip"))]
impl<T: WaveWire, Crc: Framing, Z: Codec> Encode<'_, T, Crc, Z, Off> {
    /// The bytes.
    ///
    /// # Errors
    /// [`Error::Compress`](crate::Error::Compress) when the codec fails,
    /// which only an allocation can make it do.
    pub fn to_bytes(self) -> Result<ThinSlice<u8>> {
        let compressed = Z::compress(&plain(self.value), self.level)?;
        Ok(Crc::seal(compressed))
    }
}

#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
impl<T: WaveWire, Crc: Framing, Zip, E: Cipher> Encode<'_, T, Crc, Zip, E> {
    fn encrypted(&self, raw: &[u8]) -> Result<ThinSlice<u8>> {
        let (key, nonce) = self.secret.ok_or(crate::Error::Encrypt)?;
        E::encrypt(raw, key, nonce).map(Crc::seal)
    }
}

#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
impl<T: WaveWire, Crc: Framing, E: Cipher> Encode<'_, T, Crc, Off, E> {
    /// The bytes.
    ///
    /// # Errors
    /// [`Error::Encrypt`](crate::Error::Encrypt) for a plaintext too long
    /// for the cipher.
    pub fn to_bytes(self) -> Result<ThinSlice<u8>> {
        self.encrypted(&plain(self.value))
    }
}

#[cfg(all(
    any(feature = "compress", feature = "compress-gzip"),
    any(feature = "encrypt", feature = "encrypt-gcm")
))]
impl<T: WaveWire, Crc: Framing, Z: Codec, E: Cipher> Encode<'_, T, Crc, Z, E> {
    /// The bytes.
    ///
    /// # Errors
    /// [`Error::Compress`](crate::Error::Compress), or
    /// [`Error::Encrypt`](crate::Error::Encrypt) for a plaintext too long
    /// for the cipher.
    pub fn to_bytes(self) -> Result<ThinSlice<u8>> {
        let compressed = Z::compress(&plain(self.value), self.level)?;
        self.encrypted(&compressed)
    }
}
