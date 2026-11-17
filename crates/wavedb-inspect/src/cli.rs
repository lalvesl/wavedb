//! The command line (RFC 0089 §4): a source, a scope, one view.

use std::path::PathBuf;

use clap::{ArgGroup, Parser, Subcommand, ValueEnum};

/// Read-only view of a WaveDB database, as the engine sees it on disk.
///
/// Listings are text (one line an item, columns separated by tabs, a header
/// line first); `page` is indented JSON; `--json` makes any view JSON Lines.
/// Addresses are blocks (4 KiB) in hex; on an object store the engine's
/// remote blocks (file = address / 2048). Nothing is written and no lock is
/// taken, so a live database can be read.
#[derive(Debug, Parser)]
#[command(
    name = "wavedb-inspect",
    version,
    propagate_version = true,
    group(ArgGroup::new("source").required(true).multiple(false).args(["dir", "s3"]))
)]
pub struct Cli {
    /// A database directory (MANIFEST + storage/NN/).
    #[arg(long, global = true, value_name = "PATH")]
    pub dir: Option<PathBuf>,

    /// An object store, s3://bucket/prefix (path-style; needs --endpoint).
    /// Everything after the first `/` is the key prefix, verbatim, as the
    /// engine uses it: `db` and `db/` are different databases.
    /// Credentials come from the environment only: WAVEDB_S3_ACCESS_KEY,
    /// WAVEDB_S3_SECRET_KEY, WAVEDB_S3_REGION. Only GETs and LISTs are sent.
    #[arg(long, global = true, value_name = "URL", requires = "endpoint")]
    pub s3: Option<String>,

    /// The object store's endpoint: https://host[:port], or http://host[:port]
    /// for plain HTTP.
    #[arg(long, global = true, value_name = "URL", requires = "s3")]
    pub endpoint: Option<String>,

    /// A root certificate (DER) to trust besides Mozilla's; repeatable.
    #[arg(long, global = true, value_name = "FILE", requires = "s3")]
    pub ca: Vec<PathBuf>,

    /// Only this storage shard (default: all).
    #[arg(long, global = true, value_name = "S")]
    pub storage_shard: Option<usize>,

    /// Only this data shard (default: all).
    #[arg(long, global = true, value_name = "P")]
    pub data_shard: Option<usize>,

    /// JSON Lines, one object a line, whatever the view.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub view: View,
}

/// A kind of page, for `pages --kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum KindArg {
    Page,
    Pack,
    Delta,
    Header,
    Roots,
}

#[derive(Debug, Subcommand)]
pub enum View {
    /// The MANIFEST: shard counts, seed, mode.
    Manifest,

    /// The roots blocks: where each data shard's newest header is.
    ///
    /// Columns:
    ///   sshard  storage shard
    ///   addr    the roots block (absolute, hex); - when the shard writes its own files
    ///   state   live (the newest whole one), dead, incomplete; own = no roots block
    ///   dshard  the data shard the root belongs to
    ///   header  address of the header the root names
    ///   blocks  that header's length in blocks
    ///   prev    the roots block before this one
    #[command(verbatim_doc_comment)]
    Roots {
        /// Every roots block the files hold, not only the live one.
        #[arg(long)]
        all: bool,
    },

    /// The header chain of each data shard.
    ///
    /// Columns:
    ///   sshard        storage shard
    ///   addr          the header's first block (absolute, hex)
    ///   blocks        its length in blocks
    ///   dshard        the data shard whose chain it belongs to
    ///   batch_end     yes when this header closes a batch (the round a reopen
    ///                 roots in; no = an earlier round of a batch)
    ///   prev          the header before it in its data shard's chain
    ///   slots         page indexes this header names (changed in its window, or
    ///                 restated in its spare room)
    ///   leaves_whole  index leaves it records whole, over all its slots
    ///   leaves_part   index leaves it records in part: only their changed entries
    ///   leaves_gone   index leaves it records as removed
    ///   state         live (in the chain a reopen reads), dead (below the root,
    ///                 still in the files, read by no reopen), incomplete (above
    ///                 the newest whole batch: cut, or being written)
    ///
    /// With --diffs, one line a changed leaf: kind is whole, part or gone;
    /// entries, groups, tails count what the leaf records.
    #[command(verbatim_doc_comment)]
    Headers {
        /// One line a changed leaf instead of one a header.
        #[arg(long)]
        diffs: bool,
    },

    /// Every page a live index names, with its address and size.
    ///
    /// Columns:
    ///   sshard     storage shard
    ///   addr       the page's first block (absolute, hex)
    ///   blocks     its length in blocks
    ///   kind       page, pack, delta, header or roots
    ///   state      live, dead or incomplete
    ///   dshard     the data shard that owns it
    ///   slot       the slot it holds; a pack lists its sections' slots
    ///   records    records in it
    ///   first_key  its first key (hex)
    ///   last_key   its last key (hex)
    #[command(verbatim_doc_comment)]
    Pages {
        /// Also the dead pages every header still in the files names.
        #[arg(long)]
        all: bool,
        /// A type's name or STRUCT_HASH (0x…); `Type.recency`,
        /// `Type.list(field)`, `Type.recency.delta` pick a slot.
        #[arg(long = "type", value_name = "T")]
        ty: Option<String>,
        /// Only pages of this kind.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
    },

    /// One page, its records decoded, as indented JSON.
    Page {
        /// A block, absolute, decimal or 0x….
        #[arg(value_name = "ADDR", value_parser = crate::parse::address)]
        addr: u64,
        /// Decode this many blocks from ADDR, whatever names them.
        #[arg(long, value_name = "N")]
        blocks: Option<u64>,
    },

    /// The page index of each slot: its leaves and what they name.
    ///
    /// Columns (one row a leaf):
    ///   sshard   storage shard
    ///   dshard   data shard
    ///   slot     the slot (page index) the leaf belongs to
    ///   start    the leaf's key prefix (hex)
    ///   bits     bits of that prefix
    ///   entries  entries in the leaf
    ///   pages    entries that name a page
    ///   groups   groups the leaf reaches its pages through
    ///   bytes    the leaf's size in bytes
    ///   counted  yes when its entries carry counts (a declared list)
    #[command(verbatim_doc_comment)]
    Index {
        /// A type's name or STRUCT_HASH, as for `pages`.
        #[arg(long = "type", value_name = "T")]
        ty: Option<String>,
    },

    /// The allocator: per file, or per range.
    ///
    /// Columns, per file:
    ///   sshard     storage shard
    ///   file       the file's first block (absolute, hex)
    ///   blocks     blocks it holds
    ///   live       blocks some run names (a page, a header, a roots block)
    ///   holes      free blocks inside it, below a live one
    ///   free_tail  free blocks at its end
    ///   free       holes + free_tail
    ///   deferred   blocks freed but held for the next durable batch
    ///              (0 in a snapshot)
    ///
    /// With --ranges: sshard, addr, blocks, state (live, hole, free_tail,
    /// deferred), dshard (the owner of a live range).
    #[command(verbatim_doc_comment)]
    Alloc {
        /// One line a range (live, hole, free tail) instead of one a file.
        #[arg(long)]
        ranges: bool,
    },
}
