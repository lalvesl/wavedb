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
    Ok(Output::Table(table))
}
