//! `index --tree`: each slot's page index drawn as its tree (RFC 0089 §7) —
//! inner nodes, leaves, groups and entries, in key order — as indented text,
//! or with `--json` one nested document a slot index.
//!
//! The snapshot lists the leaves in key order and each inner node says how
//! many leaves hang under it, so one walk down the nodes takes the leaves
//! as it meets them.

use std::slice::Iter;

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{
    EntryInfo, GroupInfo, IndexChildren, IndexNode, LeafInfo,
};

use super::Output;
use super::index::{
    Scope, flags_text, keeps, key_text, page_text, scopes, start_text, wanted,
};
use crate::cli::DepthArg;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::fmt::{addr, hex};
use crate::node::Node;

/// What is kept of a node: itself, and under it nodes or leaves.
struct Kept<'a> {
    node: &'a IndexNode,
    below: Below<'a>,
}

enum Below<'a> {
    Nodes(Vec<Kept<'a>>),
    Leaves(Vec<&'a LeafInfo>),
}

/// The nodes above the leaves `filter` keeps, taking the leaves in key
/// order; `None` when nothing under `node` is kept.
fn build<'a>(
    node: &'a IndexNode,
    leaves: &mut Iter<'a, LeafInfo>,
    filter: Option<&str>,
) -> Option<Kept<'a>> {
    match &node.children {
        IndexChildren::Nodes(children) => {
            // Every child consumes its leaves, kept or not.
            let below: Vec<Kept<'a>> = children
                .iter()
                .filter_map(|c| build(c, leaves, filter))
                .collect();
            (!below.is_empty()).then_some(Kept {
                node,
                below: Below::Nodes(below),
            })
        }
        IndexChildren::Leaves(n) => {
            let kept: Vec<&LeafInfo> = leaves
                .by_ref()
                .take(*n)
                .filter(|l| keeps(l, filter))
                .collect();
            (!kept.is_empty()).then_some(Kept {
                node,
                below: Below::Leaves(kept),
            })
        }
    }
}

#[derive(Default)]
struct Totals {
    nodes: usize,
    node_bytes: u64,
    leaves: usize,
    leaf_bytes: usize,
    entries: usize,
}

fn count(kept: &Kept<'_>, t: &mut Totals) {
    t.nodes += 1;
    t.node_bytes += kept.node.ram_bytes;
    match &kept.below {
        Below::Nodes(children) => {
            for c in children {
                count(c, t);
            }
        }
        Below::Leaves(leaves) => {
            for leaf in leaves {
                t.leaves += 1;
                t.leaf_bytes += leaf.bytes;
                t.entries += leaf.entries.len();
            }
        }
    }
}

#[allow(clippy::cast_precision_loss)]
/// `1234` as `1.2 KiB`, small sizes as `48 B`.
fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    }
}

fn heading(s: &Scope<'_>, t: &Totals) -> String {
    format!(
        "{}  sshard {}  dshard {}  nodes {} ({})  leaves {} ({})  entries {}",
        s.slot,
        s.sshard,
        s.dshard,
        t.nodes,
        size(t.node_bytes),
        t.leaves,
        size(t.leaf_bytes as u64),
        t.entries
    )
}

fn node_text(node: &IndexNode, root: bool) -> String {
    let window = format!("bits {}..{}", node.offset, node.offset + node.cons);
    if root {
        format!("node  {window}")
    } else {
        format!("node  {window}  prefix {:#x}", node.prefix)
    }
}

fn leaf_text(leaf: &LeafInfo) -> String {
    let counted = if leaf.counted { "  counted" } else { "" };
    format!(
        "leaf {}  bits {}  entries {}  groups {}  {} B{counted}",
        start_text(&leaf.start),
        leaf.bits,
        leaf.entries.len(),
        leaf.groups.len(),
        leaf.bytes
    )
}

fn group_text(i: usize, g: &GroupInfo) -> String {
    format!(
        "group {i}  first {}  base {}  addr ×{}  size ×{}",
        g.first,
        addr(g.base_block),
        g.address_factor,
        g.size_factor
    )
}

fn entry_text(i: usize, e: &EntryInfo, key: &[u8]) -> String {
    let page = e
        .page
        .map_or_else(|| "hole".to_owned(), |(a, b)| page_text(a, b));
    let mut text = format!(
        "entry {i}  q {}  key {}  → {page}  group {}",
        e.quantum,
        key_text(key),
        e.group
    );
    let flags = flags_text(e);
    let extras = [
        (flags != "-").then(|| format!("flags {flags}")),
        e.count.map(|c| format!("count {c}")),
        e.tail.as_deref().map(|t| format!("tail {}", hex(t))),
    ];
    for extra in extras.into_iter().flatten() {
        text.push_str("  ");
        text.push_str(&extra);
    }
    text
}

/// Lines of a tree: `text` under `prefix`, its children under the prefix it
/// returns.
struct Drawing {
    lines: Vec<String>,
    depth: DepthArg,
}

impl Drawing {
    fn branch(&mut self, prefix: &str, last: bool, text: &str) -> String {
        let (glyph, rest) = if last {
            ("└─ ", "   ")
        } else {
            ("├─ ", "│  ")
        };
        self.lines.push(format!("{prefix}{glyph}{text}"));
        format!("{prefix}{rest}")
    }

    fn node(&mut self, kept: &Kept<'_>, prefix: &str, last: bool, root: bool) {
        let inner = self.branch(prefix, last, &node_text(kept.node, root));
        match &kept.below {
            Below::Nodes(children) => {
                for (i, c) in children.iter().enumerate() {
                    self.node(c, &inner, i + 1 == children.len(), false);
                }
            }
            Below::Leaves(leaves) if self.depth >= DepthArg::Leaves => {
                for (i, leaf) in leaves.iter().enumerate() {
                    self.leaf(leaf, &inner, i + 1 == leaves.len());
                }
            }
            Below::Leaves(_) => {}
        }
    }

    fn leaf(&mut self, leaf: &LeafInfo, prefix: &str, last: bool) {
        let inner = self.branch(prefix, last, &leaf_text(leaf));
        if self.depth < DepthArg::Groups {
            return;
        }
        let entries = self.depth >= DepthArg::Entries;
        let total =
            leaf.groups.len() + if entries { leaf.entries.len() } else { 0 };
        let mut n = 0;
        for (i, g) in leaf.groups.iter().enumerate() {
            n += 1;
            self.branch(&inner, n == total, &group_text(i, g));
        }
        if entries {
            for (i, e) in leaf.entries.iter().enumerate() {
                n += 1;
                let key = leaf.keys.get(i).map_or(&[][..], Vec::as_slice);
                self.branch(&inner, n == total, &entry_text(i, e, key));
            }
        }
    }
}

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

fn tree_node(kept: &Kept<'_>, depth: DepthArg, root: bool) -> Node {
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

fn document(s: &Scope<'_>, t: &Totals, root: Node) -> Node {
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

/// The tree of every selected slot index.
///
/// # Errors
/// `--type` names no slot.
pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    ty: Option<&str>,
    leaf: Option<&str>,
    depth: DepthArg,
) -> Result<Output, Error> {
    let filter = leaf.map(wanted);
    let (mut lines, mut docs) = (Vec::new(), Vec::new());
    for s in scopes(ctx, ty)? {
        if let Some((mut drawn, doc)) = render(&s, filter.as_deref(), depth) {
            lines.append(&mut drawn);
            docs.push(doc);
        }
    }
    Ok(Output::Tree { lines, docs })
}

/// One slot index drawn: its heading and tree as lines, and its document;
/// `None` when `filter` keeps no leaf of it.
fn render(
    s: &Scope<'_>,
    filter: Option<&str>,
    depth: DepthArg,
) -> Option<(Vec<String>, Node)> {
    let mut leaves = s.index.leaves.iter();
    let kept = build(&s.index.root, &mut leaves, filter)?;
    let mut totals = Totals::default();
    count(&kept, &mut totals);
    let mut drawing = Drawing {
        lines: vec![heading(s, &totals)],
        depth,
    };
    drawing.node(&kept, "", true, true);
    let doc = document(s, &totals, tree_node(&kept, depth, true));
    Some((drawing.lines, doc))
}

#[cfg(test)]
mod tests {
    use wavedb_storage::inspection::SlotIndex;

    use super::*;

    fn entry(q: u16, page: Option<(u64, u64)>) -> EntryInfo {
        EntryInfo {
            quantum: q,
            flags: 0,
            run: false,
            pending: false,
            evicted: false,
            count: None,
            group: 0,
            page,
            tail: None,
        }
    }

    fn leaf(start: &[u8], bits: usize, entries: Vec<EntryInfo>) -> LeafInfo {
        let keys = entries
            .iter()
            .map(|e| vec![start[0], u8::try_from(e.quantum).unwrap()])
            .collect();
        LeafInfo {
            start: start.to_vec(),
            bits,
            parent_offset: 8,
            parent_cons: 8,
            counted: false,
            bytes: 20,
            groups: vec![GroupInfo {
                first: 0,
                base_block: 0x40,
                address_factor: 1,
                size_factor: 1,
            }],
            entries,
            keys,
        }
    }

    fn node(
        offset: usize,
        cons: usize,
        prefix: u64,
        children: IndexChildren,
    ) -> IndexNode {
        IndexNode {
            offset,
            cons,
            prefix,
            ram_bytes: 32,
            children,
        }
    }

    /// A root over two inner nodes, the first over two leaves and the second
    /// over one: three leaves, five entries.
    fn nested() -> SlotIndex {
        let a = node(8, 8, 0x18, IndexChildren::Leaves(2));
        let b = node(8, 8, 0x19, IndexChildren::Leaves(1));
        SlotIndex {
            struct_hash: 1,
            delta_of: None,
            counted: false,
            root: node(0, 8, 0, IndexChildren::Nodes(vec![a, b])),
            leaves: vec![
                leaf(&[0x18, 0xed], 40, vec![entry(0, Some((0x61, 5)))]),
                leaf(
                    &[0x18, 0xee],
                    44,
                    vec![entry(0, Some((0x70, 2))), entry(9, None)],
                ),
                leaf(
                    &[0x19],
                    48,
                    vec![entry(0, Some((0x80, 1))), entry(3, Some((0x90, 1)))],
                ),
            ],
        }
    }

    fn draw(filter: Option<&str>, depth: DepthArg) -> Option<Vec<String>> {
        let index = nested();
        let scope = Scope {
            sshard: 0,
            dshard: 1,
            slot: "Thing".into(),
            index: &index,
        };
        render(&scope, filter, depth).map(|(lines, _)| lines)
    }

    #[test]
    fn a_tree_draws_nodes_leaves_groups_and_entries_in_key_order() {
        let lines = draw(None, DepthArg::Entries).unwrap();
        assert_eq!(
            lines[0],
            "Thing  sshard 0  dshard 1  nodes 3 (96 B)  leaves 3 (60 B)  entries 5"
        );
        assert_eq!(lines[1], "└─ node  bits 0..8");
        assert_eq!(lines[2], "   ├─ node  bits 8..16  prefix 0x18");
        assert_eq!(
            lines[3],
            "   │  ├─ leaf 18ed  bits 40  entries 1  groups 1  20 B"
        );
        assert_eq!(
            lines[4],
            "   │  │  ├─ group 0  first 0  base 0x40  addr ×1  size ×1"
        );
        assert_eq!(
            lines[5],
            "   │  │  └─ entry 0  q 0  key 1800  → 0x61 (5 blocks)  group 0"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("entry 1  q 9") && l.contains("→ hole"))
        );
        assert_eq!(
            lines.last().unwrap(),
            "         └─ entry 1  q 3  key 1903  → 0x90 (1 blocks)  group 0"
        );
    }

    #[test]
    fn depth_stops_the_drawing_at_its_level() {
        let count = |lines: &[String], what: &str| {
            lines.iter().filter(|l| l.contains(what)).count()
        };
        let nodes = draw(None, DepthArg::Nodes).unwrap();
        assert_eq!((count(&nodes, "node "), count(&nodes, "leaf ")), (3, 0));
        let leaves = draw(None, DepthArg::Leaves).unwrap();
        assert_eq!((count(&leaves, "leaf "), count(&leaves, "group ")), (3, 0));
        let groups = draw(None, DepthArg::Groups).unwrap();
        assert_eq!(
            (count(&groups, "group "), count(&groups, "entry ")),
            (3, 0)
        );
        let entries = draw(None, DepthArg::Entries).unwrap();
        assert_eq!(count(&entries, "entry "), 5);
    }

    #[test]
    fn leaf_keeps_the_matching_leaves_and_the_nodes_above_them() {
        let lines = draw(Some("19"), DepthArg::Leaves).unwrap();
        assert_eq!(
            lines,
            [
                "Thing  sshard 0  dshard 1  nodes 2 (64 B)  leaves 1 (20 B)  entries 2",
                "└─ node  bits 0..8",
                "   └─ node  bits 8..16  prefix 0x19",
                "      └─ leaf 19  bits 48  entries 2  groups 1  20 B",
            ]
        );
        let both = draw(Some("18e"), DepthArg::Leaves).unwrap();
        assert_eq!(both.iter().filter(|l| l.contains("leaf ")).count(), 2);
        assert!(draw(Some("ff"), DepthArg::Leaves).is_none());
    }

    #[test]
    fn the_json_document_nests_node_children_leaves_groups_and_entries() {
        let index = nested();
        let scope = Scope {
            sshard: 0,
            dshard: 1,
            slot: "Thing".into(),
            index: &index,
        };
        let (_, doc) = render(&scope, None, DepthArg::Entries).unwrap();
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["leaves"], 3);
        assert_eq!(json["entries"], 5);
        let first = &json["root"]["children"][0]["children"][0];
        assert_eq!(first["kind"], "leaf");
        assert_eq!(first["groups"][0]["base"], "0x40");
        assert_eq!(first["entries"][0]["page"], "0x61");
        assert_eq!(json["root"]["children"][0]["prefix"], "0x18");
        // A shallower depth leaves the deeper levels out.
        let (_, doc) = render(&scope, None, DepthArg::Nodes).unwrap();
        let json = serde_json::to_value(&doc).unwrap();
        assert!(json["root"]["children"][0].get("children").is_none());
    }
    Ok(Output::Tree { lines, docs })
}
