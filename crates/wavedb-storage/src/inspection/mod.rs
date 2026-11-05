//! A read-only snapshot of a database directory (RFC 0089 §3).
//!
//! [`Snapshot::open`] reads what a reopen reads — the `MANIFEST`, each
//! storage shard's newest roots block, each data shard's header chain, the
//! page indexes the headers rebuild — with the engine's own readers, and
//! then more: every page the headers in the files ever named, live or dead,
//! and the allocator's survey. It takes **no lock** (the data files are
//! opened read-only, [`BlockFile::open_read_only`](crate::BlockFile)), so a
//! store or a node may hold the directory meanwhile; it writes nothing and
//! repairs nothing. A window cut mid-write — a live database, a crash — does
//! not stop it: like a reopen it roots in the newest whole batch, and what
//! lies above it is reported as [`Incomplete`].
//!
//! Everything here is plain data with public fields: no serde, no printing.
//! Where the bytes of a run are read from is one place, [`Source`], an enum,
//! so an object store can become a second variant (RFC 0089 phase 4).
//!
//! - [`Snapshot`]: the directory; its [`Snapshot::manifest`] and
//!   [`Snapshot::storage_shards`].
//! - [`StorageShard`]: files, roots blocks, [`DataShard`]s, the
//!   [`Allocator`] survey, [`StorageShard::pages`] and
//!   [`StorageShard::page`].
//! - [`DataShard`]: its header chain ([`HeaderInfo`]) and its page indexes
//!   ([`SlotIndex`]).

mod alloc_view;
mod data_shard;
mod header_view;
mod index_view;
mod page_list;
mod page_view;
mod remote_alloc;
mod remote_data;
mod remote_open;
mod remote_scan;
mod remote_shard;
mod remote_source;
mod shard;
mod snapshot;
mod source;
mod tail;

pub use alloc_view::{Allocator, FileUsage, Range, RangeState};
pub use data_shard::DataShard;
pub use header_view::{
    DiffKind, EntryInfo, GroupInfo, HeaderInfo, HeaderState, HeaderType,
    LeafDiff, Link,
};
pub use index_view::{IndexChildren, IndexNode, LeafInfo, SlotIndex};
pub use page_list::{PageInfo, PageKind, PageState, SectionInfo};
pub use page_view::{Codec, PageView, RecordView, SectionView};
pub use remote_source::RemoteSource;
pub use shard::{DataFileInfo, RootsBlock, StorageShard};
pub use snapshot::{ManifestInfo, ManifestOrigin, Snapshot};
pub use source::Source;
pub use tail::Incomplete;
