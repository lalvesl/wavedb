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
    Roots {
        /// Every roots block the files hold, not only the live one.
        #[arg(long)]
        all: bool,
    },

    /// The header chain of each data shard.
    Headers {
        /// One line a changed leaf instead of one a header.
        #[arg(long)]
        diffs: bool,
    },

    /// Every page a live index names, with its address and size.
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
    Index {
        /// A type's name or STRUCT_HASH, as for `pages`.
        #[arg(long = "type", value_name = "T")]
        ty: Option<String>,
    },

    /// The allocator: per file, or per range.
    Alloc {
        /// One line a range (live, hole, free tail) instead of one a file.
        #[arg(long)]
        ranges: bool,
    },
}
