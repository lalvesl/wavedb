//! `index`: each slot's page index as the headers rebuild it — one row a
//! leaf (a one-block run of entries naming pages), or with `--entries` one
//! row an entry, or with `--tree` the tree itself (`index_tree`).
//!
//! `--leaf START` keeps the leaves whose printed start begins with `START`.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{LeafInfo, SlotIndex};

use super::Output;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::fmt::{addr, hex};
use crate::node::{Cell, Table};

/// One slot's index in one data shard, as a view walks it.
pub struct Scope<'a> {
    pub sshard: usize,
    pub dshard: usize,
    pub slot: String,
    pub index: &'a SlotIndex,
}

/// A leaf's start as printed: hex, `0` for a start of all zero bits.
#[must_use]
pub fn start_text(start: &[u8]) -> String {
    if start.is_empty() {
        "0".to_owned()
    } else {
        hex(start)
    }
}

/// A key as printed, as a start is.
#[must_use]
pub fn key_text(key: &[u8]) -> String {
    start_text(key)
}

/// Whether `--leaf` keeps `leaf`: its printed start begins with `wanted`.
#[must_use]
pub fn keeps(leaf: &LeafInfo, wanted: Option<&str>) -> bool {
    wanted.is_none_or(|w| start_text(&leaf.start).starts_with(w))
}

/// The leaf filter as the command line gives it: lowercase hex, no `0x`.
#[must_use]
pub fn wanted(leaf: &str) -> String {
    leaf.trim_start_matches("0x").to_ascii_lowercase()
}

/// The slot indexes `--type` selects, by storage shard, data shard, slot.
///
/// # Errors
/// `--type` names no slot.
pub fn scopes<'a, R: Registry>(
    ctx: &'a Ctx<'_, R>,
    ty: Option<&str>,
) -> Result<Vec<Scope<'a>>, Error> {
    let chosen = ty
        .map(|t| ctx.slots.select(t))
        .transpose()
        .map_err(Error::Usage)?;
    let mut out = Vec::new();
    for shard in ctx.shards() {
        for ds in shard.data_shards.iter().filter(|d| ctx.wants_data(d.shard)) {
            for index in &ds.indexes {
                if chosen
                    .as_ref()
                    .is_some_and(|w| !w.contains(&index.struct_hash))
                {
                    continue;
                }
                out.push(Scope {
                    sshard: shard.index,
                    dshard: ds.shard,
                    slot: ctx.slots.label(index.struct_hash),
                    index,
                });
            }
        }
    }
    Ok(out)
}

const LEAF_COLUMNS: &[&str] = &[
    "sshard", "dshard", "slot", "start", "bits", "entries", "pages", "groups",
    "bytes", "counted",
];

const ENTRY_COLUMNS: &[&str] = &[
    "sshard", "dshard", "slot", "leaf", "entry", "quantum", "key", "flags",
    "count", "group", "base", "page", "blocks", "tail",
];

fn leaf_rows(scopes: &[Scope<'_>], filter: Option<&str>) -> Table {
    let mut table = Table::new(LEAF_COLUMNS);
    for s in scopes {
        for leaf in s.index.leaves.iter().filter(|l| keeps(l, filter)) {
            let pages =
                leaf.entries.iter().filter(|e| e.page.is_some()).count();
            table.push(vec![
                Cell::count(s.sshard),
                Cell::count(s.dshard),
                Cell::text(&s.slot),
                Cell::text(start_text(&leaf.start)),
                Cell::count(leaf.bits),
                Cell::count(leaf.entries.len()),
                Cell::count(pages),
                Cell::count(leaf.groups.len()),
                Cell::count(leaf.bytes),
                Cell::flag(leaf.counted),
            ]);
        }
    }
    table
}

/// The flags of an entry joined by `,`, `-` for none.
#[must_use]
pub fn flags_text(e: &wavedb_storage::inspection::EntryInfo) -> String {
    let names: Vec<&str> = [
        (e.run, "run"),
        (e.pending, "pending"),
        (e.evicted, "evicted"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if names.is_empty() {
        "-".to_owned()
    } else {
        names.join(",")
    }
}

fn entry_rows(scopes: &[Scope<'_>], filter: Option<&str>) -> Table {
    let mut table = Table::new(ENTRY_COLUMNS);
    for s in scopes {
        for leaf in s.index.leaves.iter().filter(|l| keeps(l, filter)) {
            for (i, e) in leaf.entries.iter().enumerate() {
                let key =
                    leaf.keys.get(i).map_or_else(String::new, |k| key_text(k));
                let base = leaf.groups.get(e.group).map(|g| g.base_block);
                table.push(vec![
                    Cell::count(s.sshard),
                    Cell::count(s.dshard),
                    Cell::text(&s.slot),
                    Cell::text(start_text(&leaf.start)),
                    Cell::count(i),
                    Cell::num(u64::from(e.quantum)),
                    Cell::text(key),
                    Cell::both(
                        &flags_text(e),
                        crate::node::Node::str(flags_text(e)),
                    ),
                    Cell::opt(e.count.map(|c| Cell::num(u64::from(c)))),
                    Cell::count(e.group),
                    Cell::opt(base.map(Cell::addr)),
                    Cell::opt(e.page.map(|(a, _)| Cell::addr(a))),
                    Cell::opt(e.page.map(|(_, b)| Cell::num(b))),
                    Cell::opt(e.tail.as_deref().map(|t| Cell::text(hex(t)))),
                ]);
            }
        }
    }
    table
}

/// Show `addr` through this module's own spelling (hex, no leading zeros).
#[must_use]
pub fn page_text(address: u64, blocks: u64) -> String {
    format!("{} ({blocks} blocks)", addr(address))
}

/// The `index` view.
///
/// # Errors
/// `--type` names no slot.
pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    ty: Option<&str>,
    entries: bool,
    leaf: Option<&str>,
) -> Result<Output, Error> {
    let scopes = scopes(ctx, ty)?;
    let filter = leaf.map(wanted);
    let table = if entries {
        entry_rows(&scopes, filter.as_deref())
    } else {
        leaf_rows(&scopes, filter.as_deref())
    };
    Ok(Output::Table(table))
}
