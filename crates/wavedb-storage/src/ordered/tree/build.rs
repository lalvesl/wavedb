//! The tree's shape: built from its leaves, bottom-up in effect and
//! top-down in code ([RFC 0082] §2, §8).
//!
//! A node takes leaves sharing the bits above its offset `o`, and reads
//! the widest window under which no leaf's entries straddle two values —
//! a leaf's **reach**, the bits its entries' starts share — so a key past
//! a child's value is past every entry under it. Where its leaves are few
//! (at most [`FANOUT`]) it holds them itself; else it holds inner nodes, one
//! per value of a window wide enough to part them in at most [`FANOUT`]. A
//! leaf whose reach ends at the node's offset — its entries straddle the
//! very next bit — makes the node hold leaves, however many.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;

use tools::Either;

use super::super::bits::{Bits, Wide, window};
use super::super::key::cmp_padded;
use super::super::leaf::LeafNode;
use super::super::persist::name_of;
use super::node::{FANOUT, INNER_CONS, Inner, LEAF_CONS, MAX_DEPTH, Slot};
use super::{Tree, starts_by};

/// A leaf out of the tree, with what placing it takes.
#[derive(Debug)]
pub struct Built {
    pub start: Bits,
    /// Its resolution.
    pub bits: usize,
    /// The bits its entries' starts share.
    pub reach: usize,
    pub leaf: LeafNode,
}

impl Built {
    /// `leaf`, starting at `start`, its quanta units of bit `bits`.
    ///
    /// The reach is measured to the **end** of the last quantum, not its
    /// start: a quantum is a difference from the leaf's start, which need
    /// not sit on a window's boundary, so the last one can straddle a value
    /// of a window its first key does not. Every key from the start to that
    /// end shares the bits the two share, so the reach is theirs. An end
    /// past the last key there is shares nothing that can be relied on: no
    /// reach, and the node over it holds its leaves.
    #[must_use]
    pub fn new(start: Bits, bits: usize, mut leaf: LeafNode) -> Self {
        leaf.set_resolution(bits);
        let last = leaf.len().checked_sub(1).map_or(0, |i| leaf.q(i));
        let reach = start.plus(bits, u32::from(last) + 1).map_or(0, |end| {
            end.first_difference(&start).map_or(bits, |d| d.min(bits))
        });
        Self {
            start,
            bits,
            reach,
            leaf,
        }
    }
}

impl Built {
    /// A key the tree routes the leaf by: its first tail when it begins
    /// inside a run, else its start — a real key of its first page, so
    /// the leaves before it start by it and the leaves after it do not.
    #[must_use]
    pub fn route_key(&self) -> &[u8] {
        self.leaf
            .first_tail()
            .unwrap_or_else(|| &self.start.bytes()[..])
    }

    /// The name records know it by: its start and first tail.
    #[must_use]
    pub fn name(&self) -> Vec<u8> {
        name_of(&self.start.trimmed(), self.leaf.first_tail())
    }

    /// Where it comes among leaves: by start, and leaves of one run that
    /// share it by first tail, a leaf with none first.
    #[must_use]
    pub fn order(&self, other: &Self) -> Ordering {
        let (a, b) = (self.leaf.first_tail(), other.leaf.first_tail());
        self.start.cmp(&other.start).then_with(|| match (a, b) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(a), Some(b)) => cmp_padded(a, b),
        })
    }

    /// The width of its residue below `base`: its start's bits there, or its
    /// resolution's, whichever reach further.
    #[must_use]
    pub fn width_at(&self, base: usize) -> usize {
        self.start.precision().max(self.bits).saturating_sub(base)
    }
}

/// Whether every leaf starts where the first does: leaves of one run, which
/// no window parts, so their node holds them as leaves (RFC 0088 §2).
fn tied(leaves: &[Built]) -> bool {
    leaves
        .first()
        .is_some_and(|f| leaves.iter().all(|b| b.start == f.start))
}

/// How many values of the `c`-bit window at `o` `leaves` (sorted) take.
fn distinct(leaves: &[Built], o: usize, c: usize) -> usize {
    let mut n = 0;
    let mut last = None;
    for b in leaves {
        let w = b.start.window(o, c as u32);
        if last != Some(w) {
            n += 1;
            last = Some(w);
        }
    }
    n
}

/// The node at offset `o`, `depth` inner levels down, over `leaves`
/// (sorted by start, sharing the bits above `o`); its prefix is left 0.
pub(super) fn build(leaves: Vec<Built>, o: usize, depth: usize) -> Inner {
    let Some(reach) = leaves.iter().map(|b| b.reach).min() else {
        return Inner::over_leaves(0, 0, Vec::new());
    };
    let fit = reach.saturating_sub(o);
    let cons = fit.min(LEAF_CONS);
    if depth >= MAX_DEPTH || fit == 0 || leaves.len() <= FANOUT || tied(&leaves)
    {
        return over_leaves(leaves, o, cons);
    }
    // The widest window parting the leaves in at most FANOUT values.
    let (mut lo, mut hi) = (1, fit.min(INNER_CONS));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if distinct(&leaves, o, mid) <= FANOUT {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let c = lo;
    let mut children = Vec::new();
    let mut group: Vec<Built> = Vec::new();
    let mut value = None;
    for b in leaves {
        let w = b.start.window(o, c as u32);
        if value.is_some_and(|v| v != w) {
            children.push(child(
                std::mem::take(&mut group),
                value,
                o + c,
                depth,
            ));
        }
        value = Some(w);
        group.push(b);
    }
    children.push(child(group, value, o + c, depth));
    Inner::over_inners(0, c, children)
}

/// The child of value `value` over `group`.
fn child(
    group: Vec<Built>,
    value: Option<u64>,
    o: usize,
    depth: usize,
) -> Inner {
    let mut node = build(group, o, depth + 1);
    node.set_prefix(value.unwrap_or(0));
    node
}

/// A node at `o` over `leaves` themselves, its window `cons` bits.
fn over_leaves(leaves: Vec<Built>, o: usize, cons: usize) -> Inner {
    let base = o + cons;
    let nodes = leaves
        .into_iter()
        .map(|mut b| {
            let word = b.start.window(o, 64);
            let residue = b.start.wide(base, b.width_at(base));
            b.leaf.set_position(word, &residue);
            b.leaf
        })
        .collect();
    Inner::over_leaves(0, cons, nodes)
}

impl Tree {
    /// The tree over `leaves`, sorted by start and disjoint.
    #[must_use]
    pub fn from_leaves(leaves: Vec<Built>) -> Self {
        Self {
            root: build(leaves, 0, 0),
        }
    }

    /// The bits a node's path says, and the node's offset.
    fn path_start(&self, path: &[u8]) -> Option<(Bits, usize)> {
        let (mut node, mut o) = (&self.root, 0);
        let mut start = Bits::of(&[], 0);
        for &i in path {
            let c = node.cons();
            let Either::Left(inners) = node.children() else {
                return None;
            };
            node = inners.get(usize::from(i))?;
            start.put(o, &Wide::small(node.prefix(), c));
            o += c;
        }
        Some((start, o))
    }

    /// Put `built` in the tree, where its start says.
    pub fn insert(&mut self, mut built: Built) {
        let mut path = Vec::new();
        let mut offset = 0;
        loop {
            let Some(node) = self.node_mut(&path) else {
                return;
            };
            let c = node.cons();
            if built.reach < offset + c {
                self.rebuild(&path, Some(built));
                return;
            }
            let value = built.start.window(offset, c as u32);
            let i = match node.children() {
                Either::Left(inners) => {
                    let i = inners.partition_point(|n| n.prefix() < value);
                    if inners.get(i).is_some_and(|n| n.prefix() == value) {
                        path.push(i as u8);
                        offset += c;
                        continue;
                    }
                    i
                }
                Either::Right(leaves) => {
                    let key = built.route_key();
                    let w = window(key, offset, 64);
                    leaves.partition_point(|l| starts_by(l, w, key, offset + c))
                }
            };
            let full = node.len() >= FANOUT;
            node.edit(|side| match side {
                Either::Left(inners) => {
                    let mut child =
                        build(vec![built], offset + c, path.len() + 1);
                    child.set_prefix(value);
                    let _ = inners.insert(i, child);
                }
                Either::Right(leaves) => {
                    let base = offset + c;
                    let residue = built.start.wide(base, built.width_at(base));
                    let word = built.start.window(offset, 64);
                    built.leaf.set_position(word, &residue);
                    let _ = leaves.insert(i, built.leaf);
                }
            });
            if full {
                self.rebuild(&path, None);
            }
            return;
        }
    }

    /// Take leaf `at` out; nodes left empty go.
    pub fn remove(&mut self, at: Slot) -> Option<LeafNode> {
        let node = self.node_mut(at.path())?;
        let leaf = usize::from(at.leaf);
        let taken = node.edit(|side| match side {
            Either::Right(leaves) => leaves.remove(leaf),
            Either::Left(_) => None,
        })?;
        let path = at.path();
        for depth in (0..path.len()).rev() {
            if !self.node(&path[..=depth]).is_some_and(Inner::is_empty) {
                break;
            }
            let i = usize::from(path[depth]);
            if let Some(parent) = self.node_mut(&path[..depth]) {
                parent.edit(|side| {
                    if let Either::Left(inners) = side {
                        drop(inners.remove(i));
                    }
                });
            }
        }
        if self.root.is_empty() {
            self.root = Inner::over_leaves(0, 0, Vec::new());
        }
        Some(taken)
    }

    /// Rebuild the subtree at `path`, `extra` among its leaves.
    fn rebuild(&mut self, path: &[u8], extra: Option<Built>) {
        let Some((start, o)) = self.path_start(path) else {
            return;
        };
        let Some(node) = self.node_mut(path) else {
            return;
        };
        let prefix = node.prefix();
        let mut leaves = Vec::new();
        collect(node, o, start, &mut leaves);
        leaves.extend(extra);
        leaves.sort_by(Built::order);
        let mut built = build(leaves, o, path.len());
        built.set_prefix(prefix);
        *node = built;
    }

    /// Every leaf, out of the tree, in key order.
    pub fn into_leaves(mut self) -> Vec<Built> {
        let mut out = Vec::new();
        collect(&mut self.root, 0, Bits::of(&[], 0), &mut out);
        out
    }
}

/// The leaves under `node`, at `o` below the bits `start` says, out of it.
fn collect(node: &mut Inner, o: usize, start: Bits, out: &mut Vec<Built>) {
    let c = node.cons();
    match node.take() {
        Either::Left(inners) => {
            for mut n in inners {
                let mut s = start;
                s.put(o, &Wide::small(n.prefix(), c));
                collect(&mut n, o + c, s, out);
            }
        }
        Either::Right(leaves) => {
            for leaf in leaves {
                let mut s = start;
                s.put(o, &Wide::small(leaf.value(c), c));
                s.put(o + c, &leaf.residue());
                let bits = leaf.resolution();
                out.push(Built::new(s, bits, leaf));
            }
        }
    }
}
