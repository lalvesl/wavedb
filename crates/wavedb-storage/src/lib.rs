//! `wavedb-storage` — the per-node engine: block manager, per-`STRUCT_HASH`
//! page index (RFC 0078), page format, and the settle
//! pipeline whose batches are the durability point (RFC 0072). See
//! `crates/wavedb-storage/README.md` for the design.

// No unsafe code in this crate (`unsafe` lives in `crates/tools`), but for
// the probe's counting allocator (`probe_memory`): a build without the
// `probe` feature forbids it outright, and a probe build allows it in that
// module alone.
#![cfg_attr(not(feature = "probe"), forbid(unsafe_code))]
#![cfg_attr(feature = "probe", deny(unsafe_code))]
// Byte-precise packing/hashing code casts deliberately between integer widths.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_lossless,
    clippy::cast_sign_loss
)]
// The engine is used from one thread and its futures borrow it, so they are
// not `Send` (see `thread_safety` below).
#![allow(clippy::future_not_send)]

pub mod alloc;
mod apply;
mod backing;
pub mod barrier;
pub mod block;
pub mod block_file;
mod census;
mod checkpoint;
mod compact;
mod compact_reclaim;
mod consolidate;
mod convert;
mod cut;
mod cycle;
mod data_file;
mod defrag;
mod delta;
mod delta_edge;
mod delta_fold;
mod delta_plan;
mod delta_walk;
mod disk_chain;
mod disk_header;
pub mod error;
mod evict;
mod file_space;
mod header;
mod header_room;
#[cfg(feature = "inspection")]
pub mod inspection;
mod lane_edge;
mod lane_merge;
mod lane_read;
mod lane_walk;
mod link;
pub mod manifest;
mod merge_runs;
mod object_mode;
pub mod ordered;
mod pack;
pub mod page;
pub mod page_cache;
mod page_read;
pub mod page_store;
pub mod pages;
mod partial;
mod placing;
mod plan;
#[cfg(debug_assertions)]
mod presence;
mod priors;
#[cfg(feature = "probe")]
mod probe;
#[cfg(feature = "probe")]
#[allow(unsafe_code)] // the counting allocator
mod probe_memory;
mod read_through;
mod reader;
mod record_cache;
mod record_compact;
mod record_index;
mod record_keys;
mod record_log;
mod record_round;
mod record_scan;
mod record_segment;
mod recover;
mod recover_headers;
mod regroup;
mod regroup_merge;
pub mod remote;
mod remote_compact;
mod remote_link;
mod remote_live;
mod remote_put;
mod remote_shard;
mod remote_shard_compact;
mod reopen;
mod restate;
mod roots;
mod roots_find;
mod settle;
mod shape;
pub mod shard_set;
mod shares;
pub mod size_code;
mod storage_compact;
mod storage_open;
mod storage_shard;
mod storage_write;
mod store_options;
pub mod struct_storage;
mod trailer;
mod upload;
mod upload_file;
mod upload_header;
mod upload_pack;
mod upload_plan;
mod upload_publish;
mod wait;
mod walk;
mod window;
mod window_pack;

pub use alloc::{Cut, DEFAULT_FILE_BYTES, FileUse};
pub use barrier::{Barrier, Durable};
pub use block::{BLOCK_SIZE, BlockAllocator, BlockDescriptor, Run};
pub use block_file::{BlockFile, IoCounts};
pub use census::SlotCensus;
pub use compact::{Compacted, Compacting, Space};
pub use convert::{Backend, convert};
pub use cycle::ROUND_RECORDS;

pub use error::{StorageError, StorageResult};
pub use manifest::{MANIFEST, Manifest};
pub use page::{Compression, SlotPage};
pub use page_store::{
    DEFAULT_INDEX_BUDGET_BYTES, DEFAULT_RECORD_CACHE_BYTES, PageStore,
    StoreOptions,
};
pub use remote::Remote;
pub use remote_compact::{MOVE_BLOCKS, RemoteCompacted};
pub use settle::Progress;
pub use shard_set::{open_object_shards, open_shards, open_shards_with};
pub use struct_storage::{StorageRegistry, StructStorage};
pub use upload::Uploaded;

/// The engine's threading contract, **asserted rather than described**.
///
/// A store is used from **one thread**. Its state lives in plain cells
/// (`RefCell`, `Cell`) — no lock, no atomic — because nothing reaches it from
/// two threads at once: a node moves each store onto the worker that owns it
/// (RFC 0067), a benchmark consumer builds its driver on its own thread, and
/// the one other thread the engine runs, the barrier helper, shares nothing
/// with it — each request carries its own file descriptor and a channel to
/// answer on (`crate::barrier`).
///
/// So `PageStore` is `Send` — it must move to its owner's thread once, at
/// startup, and the parallel open builds stores on scoped threads — and is
/// deliberately **not** `Sync`, which is what makes the cells sound without
/// a lock. Its futures borrow it, so they are not `Send` either, the stance
/// `#![allow(clippy::future_not_send)]` above records.
///
/// A non-`Send` field would take the first property away silently, so it is
/// a compile error instead. It costs nothing at runtime — a `const` closure
/// is type-checked and never called.
mod thread_safety {
    use super::PageStore;

    const _: fn() = || {
        const fn assert_send<T: Send>() {}
        assert_send::<PageStore>();
    };
}
