//! `headers`: every header, by storage shard then address, newest first (an
//! address is an age), and with `--diffs` the leaves each header changed.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{DiffKind, HeaderInfo, HeaderState, Link};

use std::cmp::Reverse;

use super::{Output, fill};
use crate::ctx::Ctx;
use crate::fmt::hex;
use crate::node::{Cell, Table};

const fn state(s: HeaderState) -> &'static str {
    match s {
        HeaderState::Live => "live",
        HeaderState::Dead => "dead",
        HeaderState::Incomplete => "incomplete",
    }
}

const fn kind(k: DiffKind) -> &'static str {
    match k {
        DiffKind::Whole => "whole",
        DiffKind::Entries => "part",
        DiffKind::Gone => "gone",
    }
}

fn prev(link: Option<Link>) -> Cell {
    Cell::opt(link.map(|l| Cell::addr(l.addr)))
}

fn summary(sshard: usize, h: &HeaderInfo) -> Vec<Cell> {
    let diffs = || h.types.iter().flat_map(|t| &t.changed);
    let count = |k: DiffKind| diffs().filter(|d| d.kind == k).count();
    vec![
        Cell::count(sshard),
        Cell::addr(h.addr),
        Cell::num(u64::from(h.blocks)),
        Cell::count(h.data_shard),
        Cell::flag(h.end_of_batch),
        prev(h.prev),
        Cell::count(h.types.len()),
        Cell::count(count(DiffKind::Whole)),
        Cell::count(count(DiffKind::Entries)),
        Cell::count(count(DiffKind::Gone)),
        Cell::text(state(h.state)),
    ]
}

pub fn view<R: Registry>(ctx: &Ctx<'_, R>, diffs: bool) -> Output {
    let mut table = if diffs {
        Table::new(&[
            "sshard", "addr", "dshard", "slot", "kind", "name", "start",
            "bits", "entries", "groups", "tails",
        ])
    } else {
        Table::new(&[
            "sshard",
            "addr",
            "blocks",
            "dshard",
            "batch_end",
            "prev",
            "slots",
            "leaves_whole",
            "leaves_part",
            "leaves_gone",
            "state",
        ])
    };
    let mut rows = Vec::new();
    for shard in ctx.shards() {
        for ds in shard.data_shards.iter().filter(|d| ctx.wants_data(d.shard)) {
            for h in &ds.headers {
                let key = (shard.index, Reverse(h.addr));
                if !diffs {
                    rows.push((key, summary(shard.index, h)));
                    continue;
                }
                for t in &h.types {
                    for d in &t.changed {
                        rows.push((
                            key,
                            vec![
                                Cell::count(shard.index),
                                Cell::addr(h.addr),
                                Cell::count(h.data_shard),
                                Cell::text(ctx.slots.label(t.struct_hash)),
                                Cell::text(kind(d.kind)),
                                Cell::text(hex(&d.name)),
                                Cell::opt(
                                    d.start
                                        .as_deref()
                                        .map(|s| Cell::text(hex(s))),
                                ),
                                Cell::opt(
                                    d.bits.map(|b| Cell::num(u64::from(b))),
                                ),
                                Cell::count(d.entries.len()),
                                Cell::count(d.groups.len()),
                                Cell::count(d.tails.len()),
                            ],
                        ));
                    }
                }
            }
        }
    }
    fill(&mut table, rows);
    Output::Table(table)
}
