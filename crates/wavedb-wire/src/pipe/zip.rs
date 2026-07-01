//! The compression stage: one zstd frame, its content size in its own
//! header, no checksum (the CRC32 outside it is the check), no dictionary.

use crate::{Error, Result};

/// The level [`Encode::compress`](super::Encode::compress) uses: zstd's
/// default, fast enough for a write path.
pub const LEVEL: i32 = 3;

/// `raw` as one zstd frame at `level`.
pub(super) fn compress(raw: &[u8], level: i32) -> Result<Vec<u8>> {
    zstd::bulk::compress(raw, level).map_err(|_| Error::Compress)
}

/// The bytes the zstd frame `frame` holds: as many as its header says, and
/// at most a wire buffer's `u32` of them.
pub(super) fn decompress(frame: &[u8]) -> Result<Vec<u8>> {
    let size = zstd::zstd_safe::get_frame_content_size(frame)
        .ok()
        .flatten()
        .and_then(|size| u32::try_from(size).ok())
        .ok_or(Error::Decompress)? as usize;
    let raw =
        zstd::bulk::decompress(frame, size).map_err(|_| Error::Decompress)?;
    if raw.len() == size {
        Ok(raw)
    } else {
        Err(Error::Decompress)
    }
}
