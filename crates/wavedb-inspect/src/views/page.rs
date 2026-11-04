//! `page ADDR`: one page, decoded, as a JSON document.
//!
//! `at` and `len` of a record are relative to the page's body as decoded;
//! the address is absolute, in blocks. A pack carries its `sections`, each
//! with its slot, envelope and records.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{Codec, PageInfo, PageKind, SectionView};

use super::Output;
use super::pages::{kind_name, state_name};
use crate::ctx::Ctx;
use crate::error::Error;
use crate::fmt::addr;
use crate::node::Node;
use crate::slots::Slots;
use crate::value::{key_of, value_of};

fn slot_node(slots: &Slots, hash: Option<u64>) -> Node {
    let Some(hash) = hash else { return Node::Null };
    let slot = slots.get(hash);
    Node::obj(vec![
        ("name", Node::str(slots.label(hash))),
        ("type", slot.map_or(Node::Null, |s| Node::str(s.info.name))),
        (
            "lane",
            slot.map_or(Node::Null, |s| Node::str(s.kind.lane())),
        ),
        ("delta", slot.map_or(Node::Null, |s| Node::Bool(s.delta))),
        ("struct_hash", Node::str(addr(hash))),
    ])
}

fn envelope(s: &SectionView) -> Node {
    let codec = match s.codec {
        Some(Codec::Raw) => Node::str("raw"),
        Some(Codec::Zstd) => Node::str("zstd"),
        None => Node::Null,
    };
    Node::obj(vec![
        ("crc", Node::str(if s.crc_ok { "ok" } else { "bad" })),
        ("codec", codec),
        ("stored_bytes", Node::Num(s.stored_bytes as u64)),
        (
            "body_bytes",
            s.body_bytes.map_or(Node::Null, |n| Node::Num(n as u64)),
        ),
    ])
}

fn records<R: Registry>(ctx: &Ctx<'_, R>, s: &SectionView) -> Node {
    let slot = s.slot.and_then(|h| ctx.slots.get(h));
    Node::Arr(
        s.records
            .iter()
            .map(|r| {
                let key = key_of(slot, &r.key);
                let decoded = value_of(ctx.registry, slot, &r.value);
                let mut fields = vec![
                    ("at", Node::Num(r.at as u64)),
                    ("len", Node::Num(r.len as u64)),
                    ("key", key.node()),
                ];
                if let (Some(slot), crate::fmt::Key::Lane { decl, .. }) =
                    (slot, &key)
                {
                    fields.push((
                        "declaration",
                        slot.declaration(*decl).map_or(Node::Null, Node::Str),
                    ));
                }
                fields.push(("value", decoded.value));
                if let Some(e) = decoded.error {
                    fields.push(("error", Node::Str(e)));
                }
                Node::obj(fields)
            })
            .collect(),
    )
}

fn section<R: Registry>(
    ctx: &Ctx<'_, R>,
    s: &SectionView,
) -> Vec<(&'static str, Node)> {
    let mut fields = vec![
        ("slot", slot_node(&ctx.slots, s.slot)),
        ("envelope", envelope(s)),
    ];
    if let Some(e) = &s.error {
        fields.push(("error", Node::str(e.clone())));
    }
    fields.push(("records", records(ctx, s)));
    fields
}

pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    at: u64,
    blocks: Option<u64>,
) -> Result<Output, Error> {
    let shard = ctx.one_shard()?;
    let view = shard.page(at, blocks)?;
    let named: Option<PageInfo> =
        shard.pages().into_iter().find(|p| p.addr == at);
    let mut doc = vec![
        ("addr", Node::str(addr(view.addr))),
        ("blocks", Node::Num(view.blocks)),
        ("kind", Node::str(kind_name(view.kind))),
        (
            "state",
            Node::str(
                named.as_ref().map_or("unnamed", |p| state_name(p.state)),
            ),
        ),
        (
            "dshard",
            named
                .as_ref()
                .and_then(|p| p.data_shard)
                .map_or(Node::Null, |d| Node::Num(d as u64)),
        ),
    ];
    match (view.kind, view.sections.as_slice()) {
        (PageKind::Pack, sections) => doc.push((
            "sections",
            Node::Arr(
                sections
                    .iter()
                    .map(|s| Node::obj(section(ctx, s)))
                    .collect(),
            ),
        )),
        (_, [only]) => doc.extend(section(ctx, only)),
        _ => {}
    }
    Ok(Output::Document(Node::obj(doc)))
}
