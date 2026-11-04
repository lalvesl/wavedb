//! `roots`: the roots blocks, one row a data shard's root in each.
//!
//! A storage shard shared by several data shards writes a roots block naming
//! each one's newest header; one writing its own files has none, and its
//! root is the newest header itself (`state` is `own`).

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::Link;

use super::Output;
use crate::ctx::Ctx;
use crate::node::{Cell, Table};

fn link(l: Option<Link>) -> (Cell, Cell) {
    l.map_or_else(
        || (Cell::none(), Cell::none()),
        |l| (Cell::addr(l.addr), Cell::num(u64::from(l.blocks))),
    )
}

pub fn view<R: Registry>(ctx: &Ctx<'_, R>, all: bool) -> Output {
    let mut table = Table::new(&[
        "sshard", "addr", "state", "dshard", "header", "blocks", "prev",
    ]);
    for shard in ctx.shards() {
        let per = shard.data_shards.len().max(1);
        if shard.roots.is_empty() {
            for ds in &shard.data_shards {
                if ctx.wants_data(ds.shard) {
                    let (header, blocks) = link(ds.root);
                    table.push(vec![
                        Cell::count(shard.index),
                        Cell::none(),
                        Cell::text("own"),
                        Cell::count(ds.shard),
                        header,
                        blocks,
                        Cell::none(),
                    ]);
                }
            }
        }
        for block in &shard.roots {
            let state = if block.incomplete {
                "incomplete"
            } else if block.live {
                "live"
            } else {
                "dead"
            };
            if !all && state != "live" {
                continue;
            }
            for (i, root) in block.roots.iter().enumerate() {
                let dshard = shard.index * per + i;
                if !ctx.wants_data(dshard) {
                    continue;
                }
                let (header, blocks) = link(*root);
                table.push(vec![
                    Cell::count(shard.index),
                    Cell::addr(block.addr),
                    Cell::text(state),
                    Cell::count(dshard),
                    header,
                    blocks,
                    Cell::opt(block.prev.map(Cell::addr)),
                ]);
            }
        }
    }
    Output::Table(table)
}
