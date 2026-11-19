//! `index --tree --json`: one nested document a slot index (RFC 0089 §7) —
//! node, its children (nodes or leaves), a leaf's groups and entries.

use wavedb_storage::inspection::{EntryInfo, LeafInfo};

use super::index::{Scope, flags_text, key_text, start_text};
use super::index_tree::{Below, Kept, Totals};
use crate::cli::DepthArg;
use crate::fmt::{addr, hex};
use crate::node::Node;

const fn num(n: usize) -> Node {
    Node::Num(n as u64)
}

fn leaf_node(leaf: &LeafInfo, depth: DepthArg) -> Node {
    let mut fields = vec![
        ("kind", Node::str("leaf")),
        ("start", Node::str(start_text(&leaf.start))),
        ("bits", num(leaf.bits)),
        ("n_entries", num(leaf.entries.len())),
        ("n_groups", num(leaf.groups.len())),
        ("bytes", num(leaf.bytes)),
        ("counted", Node::Bool(leaf.counted)),
    ];
    if depth >= DepthArg::Groups {
        let groups = leaf.groups.iter().enumerate().map(|(i, g)| {
            Node::obj(vec![
                ("kind", Node::str("group")),
                ("index", num(i)),
                ("first", Node::Num(u64::from(g.first))),
                ("base", Node::str(addr(g.base_block))),
                ("address_factor", Node::Num(u64::from(g.address_factor))),
                ("size_factor", Node::Num(u64::from(g.size_factor))),
            ])
        });
        fields.push(("groups", Node::Arr(groups.collect())));
    }
    if depth >= DepthArg::Entries {
        let entries = leaf.entries.iter().enumerate().map(|(i, e)| {
            let key = leaf.keys.get(i).map_or(&[][..], Vec::as_slice);
            entry_node(i, e, key)
        });
        fields.push(("entries", Node::Arr(entries.collect())));
    }
    Node::obj(fields)
}

fn entry_node(i: usize, e: &EntryInfo, key: &[u8]) -> Node {
    let page = |f: fn((u64, u64)) -> Node| e.page.map_or(Node::Null, f);
    Node::obj(vec![
        ("kind", Node::str("entry")),
        ("index", num(i)),
        ("quantum", Node::Num(u64::from(e.quantum))),
        ("key", Node::str(key_text(key))),
        ("flags", Node::str(flags_text(e))),
        (
            "count",
            e.count.map_or(Node::Null, |c| Node::Num(u64::from(c))),
        ),
        ("group", num(e.group)),
        ("page", page(|(a, _)| Node::str(addr(a)))),
        ("blocks", page(|(_, b)| Node::Num(b))),
        (
            "tail",
            e.tail.as_deref().map_or(Node::Null, |t| Node::str(hex(t))),
        ),
    ])
}

pub fn tree_node(kept: &Kept<'_>, depth: DepthArg, root: bool) -> Node {
    let mut fields = vec![
        ("kind", Node::str("node")),
        ("offset", num(kept.node.offset)),
        ("cons", num(kept.node.cons)),
    ];
    if !root {
        fields.push(("prefix", Node::str(format!("{:#x}", kept.node.prefix))));
    }
    match &kept.below {
        Below::Nodes(children) => fields.push((
            "children",
            Node::Arr(
                children
                    .iter()
                    .map(|c| tree_node(c, depth, false))
                    .collect(),
            ),
        )),
        Below::Leaves(leaves) if depth >= DepthArg::Leaves => fields.push((
            "children",
            Node::Arr(leaves.iter().map(|l| leaf_node(l, depth)).collect()),
        )),
        Below::Leaves(_) => {}
    }
    Node::obj(fields)
}

pub fn document(s: &Scope<'_>, t: &Totals, root: Node) -> Node {
    Node::obj(vec![
        ("slot", Node::str(&s.slot)),
        ("sshard", num(s.sshard)),
        ("dshard", num(s.dshard)),
        ("nodes", num(t.nodes)),
        ("node_bytes", Node::Num(t.node_bytes)),
        ("leaves", num(t.leaves)),
        ("leaf_bytes", num(t.leaf_bytes)),
        ("entries", num(t.entries)),
        ("root", root),
    ])
}
