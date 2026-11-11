//! The gzip compression stage (RFC 0091): one plain gzip member (RFC 1952,
//! what the browser's `CompressionStream("gzip")` writes), its size mod 2^32
//! in its own trailer, no dictionary. Pure Rust (`flate2`'s `miniz_oxide`).

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::{Error, Result};

/// The level [`Encode::compress_gzip`](super::Encode::compress_gzip) uses:
/// gzip's own default.
pub const GZIP_LEVEL: i32 = 6;

/// The highest level gzip has.
const MAX_LEVEL: i32 = 9;

/// A gzip member without a byte of data: the 10 byte header, an empty
/// deflate block, the 8 byte trailer.
const MIN_FRAME: usize = 18;

/// Deflate cannot expand a byte into more than this many: a trailer that
/// claims more than the frame could hold is a lie.
const MAX_RATIO: usize = 1032;

/// `raw` as one gzip member at `level` (clamped to 0 through 9).
pub(super) fn compress(raw: &[u8], level: i32) -> Result<Vec<u8>> {
    let level = u32::try_from(level.clamp(0, MAX_LEVEL))
        .map_err(|_| Error::Compress)?;
    let mut encoder = GzEncoder::new(
        Vec::with_capacity(raw.len() / 2 + MIN_FRAME),
        Compression::new(level),
    );
    encoder.write_all(raw).map_err(|_| Error::Compress)?;
    encoder.finish().map_err(|_| Error::Compress)
}

/// The bytes the gzip member `frame` holds: as many as its trailer says (a
/// `u32` by construction), allocated once, then checked against the length
/// that came out and the member's own CRC32.
pub(super) fn decompress(frame: &[u8]) -> Result<Vec<u8>> {
    let tail = frame
        .last_chunk::<4>()
        .filter(|_| frame.len() >= MIN_FRAME)
        .ok_or(Error::Decompress)?;
    let size = usize::try_from(u32::from_le_bytes(*tail))
        .map_err(|_| Error::Decompress)?;
    if size > frame.len().saturating_mul(MAX_RATIO) {
        return Err(Error::Decompress);
    }
    let room = u64::try_from(size).map_err(|_| Error::Decompress)?;
    let mut raw = Vec::with_capacity(size);
    GzDecoder::new(frame)
        .take(room.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|_| Error::Decompress)?;
    if raw.len() == size {
        Ok(raw)
    } else {
        Err(Error::Decompress)
    }
}
