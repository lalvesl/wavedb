//! `index`: each slot's page index as the headers rebuild it — one row a
//! leaf (a one-block run of entries naming pages).

use wavedb_core::inspect::Registry;

use super::Output;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::fmt::hex;
use crate::node::{Cell, Table};

pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    ty: Option<&str>,
) -> Result<Output, Error> {
    let wanted = ty
        .map(|t| ctx.slots.select(t))
        .transpose()
        .map_err(Error::Usage)?;
    let mut table = Table::new(&[
        "sshard", "dshard", "slot", "start", "bits", "entries", "pages",
        "groups", "bytes", "counted",
    ]);
    for shard in ctx.shards() {
        for ds in shard.data_shards.iter().filter(|d| ctx.wants_data(d.shard)) {
            for index in &ds.indexes {
                if wanted
                    .as_ref()
                    .is_some_and(|w| !w.contains(&index.struct_hash))
                {
                    continue;
                }
                for leaf in &index.leaves {
                    let pages = leaf
                        .entries
                        .iter()
                        .filter(|e| e.page.is_some())
                        .count();
                    table.push(vec![
                        Cell::count(shard.index),
                        Cell::count(ds.shard),
                        Cell::text(ctx.slots.label(index.struct_hash)),
                        Cell::text(hex(&leaf.start)),
                        Cell::count(leaf.bits),
                        Cell::count(leaf.entries.len()),
                        Cell::count(pages),
                        Cell::count(leaf.groups.len()),
                        Cell::count(leaf.bytes),
                        Cell::flag(leaf.counted),
                    ]);
                }
            }
        }
    }
    Ok(Output::Table(table))
}
