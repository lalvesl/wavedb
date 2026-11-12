//! The checked encoding — feature `validation`: the plain encoding framed
//! with a CRC32 of its bytes, `[crc32 (4 B LE)][stack][heap]`, for every
//! disk and transport boundary. Reached through the pipelines' `checked()`
//! stage (RFC 0092); the framing of raw bytes is the stage's own, not an
//! API: no caller frames bytes that are not a value.

use tools::ThinSlice;

use crate::{Error, Result};

/// Framing bytes the `checked` stage prepends: one little-endian `u32`
/// CRC32 of the `[stack][heap]` payload that follows.
pub const CRC_PREFIX_LEN: usize = 4;

/// `payload` framed: `[crc32 (4 B LE)][payload]` — the CRC32 of bytes
/// already encoded (a compressed frame, say), in one block.
pub fn seal(payload: &[u8]) -> ThinSlice<u8> {
    let mut buf = ThinSlice::filled(CRC_PREFIX_LEN + payload.len(), 0);
    if let Some((prefix, to)) = buf.split_first_chunk_mut::<CRC_PREFIX_LEN>() {
        *prefix = crc32fast::hash(payload).to_le_bytes();
        to.copy_from_slice(payload);
    }
    buf
}

/// The payload of a framed buffer, its CRC32 checked.
///
/// # Errors
/// [`Error::UnexpectedEof`] for a buffer shorter than the prefix,
/// [`Error::CrcMismatch`] for a prefix that does not match the payload.
pub fn unseal(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.len() < CRC_PREFIX_LEN {
        return Err(Error::UnexpectedEof);
    }
    let (prefix, payload) = bytes.split_at(CRC_PREFIX_LEN);
    let mut stored = [0; CRC_PREFIX_LEN];
    stored.copy_from_slice(prefix);
    let stored = u32::from_le_bytes(stored);
    let computed = crc32fast::hash(payload);
    if stored != computed {
        return Err(Error::CrcMismatch { stored, computed });
    }
    Ok(payload)
}
