//! `pages`: every page a live index names (with `--all`, every one the
//! headers in the files name), one row a page, by storage shard then
//! address, file order.
//!
//! A pack is one row whose `slot` lists its sections' slots.

use std::collections::BTreeSet;

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{PageInfo, PageKind, PageState};

use super::{Output, fill};
use crate::cli::KindArg;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::node::{Cell, Table};
use crate::value::key_of;

pub const fn kind_name(k: PageKind) -> &'static str {
    match k {
        PageKind::Page => "page",
        PageKind::Pack => "pack",
        PageKind::Delta => "delta",
        PageKind::Header => "header",
        PageKind::Roots => "roots",
    }
}

pub const fn state_name(s: PageState) -> &'static str {
    match s {
        PageState::Live => "live",
        PageState::Dead => "dead",
        PageState::Incomplete => "incomplete",
    }
}

const fn kind_of(k: KindArg) -> PageKind {
    match k {
        KindArg::Page => PageKind::Page,
        KindArg::Pack => PageKind::Pack,
        KindArg::Delta => PageKind::Delta,
        KindArg::Header => PageKind::Header,
        KindArg::Roots => PageKind::Roots,
    }
}

/// The slots a row holds: its own, or its sections'.
fn slots_of(p: &PageInfo) -> Vec<u64> {
    if p.sections.is_empty() {
        p.slot.into_iter().collect()
    } else {
        p.sections.iter().filter_map(|s| s.slot).collect()
    }
}

fn row<R: Registry>(
    ctx: &Ctx<'_, R>,
    sshard: usize,
    p: &PageInfo,
) -> Vec<Cell> {
    let slots = slots_of(p);
    let label = if slots.is_empty() {
        Cell::none()
    } else {
        Cell::text(
            slots
                .iter()
                .map(|&h| ctx.slots.label(h))
                .collect::<Vec<_>>()
                .join(","),
        )
    };
    let records = p.records.or_else(|| {
        (!p.sections.is_empty())
            .then(|| p.sections.iter().map(|s| s.records).sum())
    });
    let key =
        |bytes: &Option<Vec<u8>>| {
            Cell::opt(bytes.as_deref().map(|b| {
                key_of(p.slot.and_then(|h| ctx.slots.get(h)), b).cell()
            }))
        };
    vec![
        Cell::count(sshard),
        Cell::addr(p.addr),
        Cell::num(p.blocks),
        Cell::text(kind_name(p.kind)),
        Cell::text(state_name(p.state)),
        Cell::opt(p.data_shard.map(Cell::count)),
        label,
        Cell::opt(records.map(Cell::num)),
        key(&p.first_key),
        key(&p.last_key),
    ]
}

pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    all: bool,
    ty: Option<&str>,
    kind: Option<KindArg>,
) -> Result<Output, Error> {
    let wanted: Option<BTreeSet<u64>> = ty
        .map(|t| ctx.slots.select(t))
        .transpose()
        .map_err(Error::Usage)?;
    let mut table = Table::new(&[
        "sshard",
        "addr",
        "blocks",
        "kind",
        "state",
        "dshard",
        "slot",
        "records",
        "first_key",
        "last_key",
    ]);
    let mut rows = Vec::new();
    for shard in ctx.shards() {
        for p in shard.pages() {
            if !all && p.state != PageState::Live {
                continue;
            }
            if kind.is_some_and(|k| kind_of(k) != p.kind) {
                continue;
            }
            if ctx.data.is_some() && p.data_shard != ctx.data {
                continue;
            }
            if let Some(w) = &wanted
                && !slots_of(&p).iter().any(|h| w.contains(h))
            {
                continue;
            }
            rows.push(((shard.index, p.addr), row(ctx, shard.index, &p)));
        }
    }
    fill(&mut table, rows);
    Ok(Output::Table(table))
}
