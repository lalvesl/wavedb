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

/// A level of the index tree, for `index --tree --depth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum DepthArg {
    Nodes,
    Leaves,
    Groups,
    Entries,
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

    /// Where each part of a record lies in its bytes: one line a part.
    ///
    /// Over the same page as `page` (ADDR and --blocks as it takes them): every
    /// record of it, a pack's sections in order, or the one --record names.
    /// Offsets are bytes from the start of the record's value (what `page`
    /// delimits by `at` and `len`), one frame a record: a nested field does not
    /// restart at zero. A heap offset counts the value's stack before it.
    ///
    /// Columns:
    ///   slot       the slot, as `pages` names it (`Thing`, `Thing.list`, `Thing.recency.delta`)
    ///   record     the record's `at` in the page's body, as `page` prints it
    ///   path       the part: `struct_hash`, `meta_len`, `metadata` and its fields,
    ///              `body` and its fields (`body.emails[0].address`, a tuple's `.0`,
    ///              an Option's `.some`, an enum's variant by name, a map's
    ///              `.keys` and `.values`, a list's `.ends`, and `path[16..n]` for
    ///              the elements left out); a list entry's `len` and a delta's `op`
    ///              come first; a part that does not decode ends the record with a
    ///              line `path error: why`
    ///   stack_at   where the part's stack bytes start (decimal); - when it has none
    ///   stack_len  how many; a list's count slot, an Option's flag, an enum's tag
    ///              and payload length are stack
    ///   heap_at    where the part's heap bytes start; - when it has none
    ///   heap_len   how many; a list's whole region, an Option's whole value
    ///
    /// A part with parts under it keeps its own slot in its ranges, and the parts
    /// under it lie inside them. With every element listed (--elements all), the
    /// parts with nothing under them cover the value's bytes exactly. A list of
    /// bytes, a string or fixed-width elements is one line. --json: one object a
    /// part, absent ranges null, and an `error` field.
    #[command(verbatim_doc_comment)]
    Layout {
        /// A block, absolute, decimal or 0x….
        #[arg(value_name = "ADDR", value_parser = crate::parse::address)]
        addr: u64,
        /// Decode this many blocks from ADDR, whatever names them.
        #[arg(long, value_name = "N")]
        blocks: Option<u64>,
        /// Only the record at this `at` (what `page` prints), decimal or 0x….
        #[arg(long, value_name = "AT", value_parser = crate::parse::address)]
        record: Option<u64>,
        /// How many elements of each list to list: a count, or `all`.
        #[arg(
            long,
            value_name = "N",
            default_value = "16",
            value_parser = crate::parse::elements
        )]
        elements: crate::parse::Elements,
    },

    /// The page index of each slot: its leaves and what they name.
    ///
    /// Three forms of the same snapshot; --leaf START keeps the leaves whose
    /// printed start begins with START (hex), and with --tree and --entries
    /// the nodes above them, and counts what is kept.
    ///
    /// Columns of the default form (one row a leaf):
    ///   sshard   storage shard
    ///   dshard   data shard
    ///   slot     the slot (page index) the leaf belongs to
    ///   start    the leaf's key prefix (hex; 0 when all its bits are zero)
    ///   bits     bits of that prefix: the leaf's resolution
    ///   entries  entries in the leaf
    ///   pages    entries that name a page
    ///   groups   groups the leaf reaches its pages through
    ///   bytes    the leaf's size in bytes
    ///   counted  yes when its entries carry counts (a declared list)
    ///
    /// --tree draws each slot's index of each data shard, levels in key order:
    ///   heading  the slot, its shards, then `nodes N (B)` inner nodes and the
    ///            bytes they take in RAM, `leaves N (B)` and `entries N`
    ///   node     `bits a..b` the window of key bits it reads, `prefix 0x..`
    ///            its value of its parent's window (not the root's)
    ///   leaf     its start, `bits` its resolution (a quantum is one unit of
    ///            the bit before it), entries, groups, bytes, and `counted`
    ///            in a list's lane
    ///   group    `first` its first entry, `base` the block its addresses
    ///            count from, `addr ×` and `size ×` the blocks an address and
    ///            a size unit are
    ///   entry    `q` its quantum, `key` the key the quantum stands for (the
    ///            leaf's start plus q at the leaf's resolution), `→` the page
    ///            it names (address, blocks) or `hole`, `group`, and when set
    ///            `flags` (run, pending, evicted), `count` (a counted lane),
    ///            `tail` (a run's later page's first key)
    /// --depth stops at nodes, leaves, groups or entries (the default).
    ///
    /// --entries is one row an entry (TSV):
    ///   sshard dshard slot  as above
    ///   leaf     the leaf's start
    ///   entry    its index in the leaf
    ///   quantum  its quantum
    ///   key      the key the quantum stands for (hex)
    ///   flags    run, pending, evicted joined by `,`; - for none
    ///   count    records its page holds in a counted lane; - elsewhere
    ///   group    the group it counts through
    ///   base     that group's base block (hex)
    ///   page     the page's first block (hex); - for a hole
    ///   blocks   its length in blocks; - for a hole
    ///   tail     a run's later page's first key (hex); - for none
    ///
    /// --json: JSON Lines of the rows; with --tree one nested document a slot
    /// index (node, children, leaves, groups and entries).
    #[command(verbatim_doc_comment)]
    Index {
        /// A type's name or STRUCT_HASH, as for `pages`.
        #[arg(long = "type", value_name = "T")]
        ty: Option<String>,
        /// Draw each slot's index as a tree.
        #[arg(long, conflicts_with = "entries")]
        tree: bool,
        /// One row an entry instead of one a leaf.
        #[arg(long)]
        entries: bool,
        /// Only the leaves whose printed start begins with START (hex).
        #[arg(long, value_name = "START")]
        leaf: Option<String>,
        /// With --tree, the deepest level drawn.
        #[arg(long, value_enum, default_value = "entries", requires = "tree")]
        depth: DepthArg,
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
