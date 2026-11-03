//! A page read by its address: its envelope, and its records — or a pack's
//! sections, each the same. A page that fails its checks is shown as that,
//! not as an error that ends the look.

use super::page_list::PageKind;
use super::source::Source;
use crate::block::{BLOCK_SIZE, MAX_PAGE_BYTES, Run};
use crate::error::{StorageError, StorageResult};
use crate::pack;
use crate::page::SlotPage;
use crate::roots::Mark;
use crate::trailer;

/// How a page's body is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Raw,
    Zstd,
}

/// One record of a page, where it lies in the page's decoded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordView {
    /// Its offset in the decoded body's bytes.
    pub at: usize,
    /// Its length.
    pub len: usize,
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

/// One page's envelope and records: a page alone, or a section of a pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionView {
    /// The slot whose page it is, when its envelope could be read.
    pub slot: Option<u64>,
    pub crc_ok: bool,
    pub codec: Option<Codec>,
    /// The envelope's bytes as stored (what its length prefix says).
    pub stored_bytes: usize,
    /// The body's bytes decoded.
    pub body_bytes: Option<usize>,
    pub records: Vec<RecordView>,
    /// Why it could not be read whole, if it could not.
    pub error: Option<String>,
}

/// What lies at a block address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageView {
    pub addr: u64,
    pub blocks: u64,
    pub kind: PageKind,
    /// A page: one section. A pack: one per slot. A header or a roots
    /// block: none.
    pub sections: Vec<SectionView>,
}

/// The section a page image is.
pub(super) fn section(image: &[u8]) -> SectionView {
    let stored = image
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, |b| u32::from_le_bytes(b) as usize);
    let failed =
        |e: &StorageError, slot: Option<u64>, crc_ok: bool| SectionView {
            slot,
            crc_ok,
            codec: None,
            stored_bytes: stored,
            body_bytes: None,
            records: Vec::new(),
            error: Some(e.to_string()),
        };
    let info = match SlotPage::envelope_info(image) {
        Ok(info) => info,
        Err(e) => return failed(&e, None, false),
    };
    let page = match SlotPage::from_bytes(image) {
        Ok(page) => page,
        Err(e) => return failed(&e, Some(info.struct_hash), true),
    };
    SectionView {
        slot: Some(info.struct_hash),
        crc_ok: true,
        codec: Some(if info.zstd { Codec::Zstd } else { Codec::Raw }),
        stored_bytes: info.stored_bytes,
        body_bytes: Some(info.body_bytes),
        records: page
            .records_at()
            .into_iter()
            .map(|(at, len, key, value)| RecordView {
                at,
                len,
                key: key.to_vec(),
                value: value.to_vec(),
            })
            .collect(),
        error: None,
    }
}

/// The pack `bytes` hold, its sections read; one failed section standing
/// for a pack that cannot be opened.
pub(super) fn pack_sections(bytes: &[u8]) -> Vec<SectionView> {
    match pack::sections_of(bytes) {
        Ok(sections) => sections
            .iter()
            .map(|(slot, image)| {
                let mut s = section(image);
                s.slot = s.slot.or(Some(*slot));
                s
            })
            .collect(),
        Err(e) => vec![SectionView {
            slot: None,
            crc_ok: false,
            codec: None,
            stored_bytes: 0,
            body_bytes: None,
            records: Vec::new(),
            error: Some(e.to_string()),
        }],
    }
}

/// What kind of thing `bytes`, read at block `addr`, are — a delta slot's
/// page told from a page's by `is_delta`.
pub(super) fn kind_of(
    bytes: &[u8],
    addr: u64,
    is_delta: impl Fn(u64) -> bool,
) -> PageKind {
    if pack::is_pack(bytes) {
        return PageKind::Pack;
    }
    let first = bytes.get(..BLOCK_SIZE).unwrap_or(bytes);
    // A header sharing its block with a page leaves the page first.
    if trailer::offset_of(first) == 0 {
        match Mark::at(bytes, addr) {
            Some(Mark::Header(_)) => return PageKind::Header,
            Some(Mark::Roots(_)) => return PageKind::Roots,
            None => {}
        }
    }
    match SlotPage::envelope_info(bytes) {
        Ok(info) if is_delta(info.struct_hash) => PageKind::Delta,
        _ => PageKind::Page,
    }
}

/// How many blocks the stored thing at the start of `bytes` takes, by its
/// own length prefix.
fn blocks_by_prefix(bytes: &[u8]) -> StorageResult<u64> {
    let len = bytes
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map(u32::from_le_bytes)
        .ok_or(StorageError::Corrupt("page length truncated"))?;
    let total = if pack::is_pack(bytes) {
        let packed = bytes
            .get(4..8)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
            .ok_or(StorageError::Corrupt("a pack's length truncated"))?;
        8 + u64::from(packed)
    } else {
        4 + u64::from(len)
    };
    if total > MAX_PAGE_BYTES {
        return Err(StorageError::Corrupt("page length out of range"));
    }
    Ok(total.div_ceil(BLOCK_SIZE as u64).max(1))
}

/// Read what lies at block `addr`: `blocks` of it, or as many as its own
/// length says.
///
/// # Errors
/// A run past its file, or a read fault.
pub(super) fn read(
    source: &Source,
    addr: u64,
    blocks: Option<u64>,
    is_delta: impl Fn(u64) -> bool,
) -> StorageResult<PageView> {
    let blocks = match blocks {
        Some(blocks) => blocks.max(1),
        None => blocks_by_prefix(&source.read_run(Run::new(addr, 1))?)?,
    };
    let bytes = source.read_run(Run::new(addr, blocks))?;
    let kind = kind_of(&bytes, addr, is_delta);
    let sections = match kind {
        PageKind::Pack => pack_sections(&bytes),
        PageKind::Header | PageKind::Roots => Vec::new(),
        PageKind::Page | PageKind::Delta => vec![section(&bytes)],
    };
    Ok(PageView {
        addr,
        blocks,
        kind,
        sections,
    })
}
