//! `alloc`: the allocator's survey of each storage shard, per file or, with
//! `--ranges`, per range.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::RangeState;

use super::Output;
use crate::ctx::Ctx;
use crate::node::{Cell, Table};

pub fn view<R: Registry>(ctx: &Ctx<'_, R>, ranges: bool) -> Output {
    let mut table = if ranges {
        Table::new(&["sshard", "addr", "blocks", "state", "dshard"])
    } else {
        Table::new(&[
            "sshard",
            "file",
            "blocks",
            "live",
            "holes",
            "free_tail",
            "free",
            "deferred",
        ])
    };
    for shard in ctx.shards() {
        let alloc = &shard.allocator;
        if !ranges {
            for f in &alloc.files {
                table.push(vec![
                    Cell::count(shard.index),
                    Cell::addr(f.start),
                    Cell::num(f.blocks),
                    Cell::num(f.live),
                    Cell::num(f.holes),
                    Cell::num(f.free_tail),
                    Cell::num(f.free),
                    Cell::num(f.deferred),
                ]);
            }
            continue;
        }
        for r in &alloc.ranges {
            let (state, dshard) = match r.state {
                RangeState::Live { data_shard } => ("live", data_shard),
                RangeState::Hole => ("hole", None),
                RangeState::FreeTail => ("free_tail", None),
                RangeState::Deferred => ("deferred", None),
            };
            if ctx.data.is_some() && dshard != ctx.data {
                continue;
            }
            table.push(vec![
                Cell::count(shard.index),
                Cell::addr(r.addr),
                Cell::num(r.blocks),
                Cell::text(state),
                Cell::opt(dshard.map(Cell::count)),
            ]);
        }
    }
    Output::Table(table)
}
