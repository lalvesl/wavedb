//! Groups worth gathering ([RFC 0081] §3, [RFC 0082] §4): a page rewritten
//! past its group's reach — a span over a cold page — starts a group, and
//! leaves the group either side as large as it was. Rewritten side by side,
//! a run of such groups is one group again.
//!
//! [RFC 0081]: ../../../../rfcs/0081-commit-blocks-slices-and-the-cleaner-PLANNED.md
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use super::index::PageIndex;
use super::leaf::{Group, LeafNode};
use super::tree::Place;

/// Pages a group holds from which it is not scattered: its 10 bytes cost
/// about what two entries do, and a regroup moves every page of a run.
pub const SCATTERED: usize = 8;

/// A run of scattered groups: its pages' keys, and how many groups it
/// holds — all but one go once its pages lie side by side.
pub struct Scattered {
    pub keys: Vec<Vec<u8>>,
    pub groups: usize,
}

/// A run of groups being gathered.
#[derive(Default)]
struct Stretch {
    group: Option<Group>,
    /// Its last group holds fewer than [`SCATTERED`] pages.
    small: bool,
    groups: usize,
    blocks: u64,
    keys: Vec<Vec<u8>>,
}

impl Stretch {
    /// Hand the run over if it folds two groups or more, and start afresh.
    fn close(&mut self, out: &mut Vec<Scattered>) {
        let run = std::mem::take(self);
        if run.groups >= 2 && !run.keys.is_empty() {
            out.push(Scattered {
                keys: run.keys,
                groups: run.groups,
            });
        }
    }
}

/// The first key of entry `i` of `leaf`, placed at `place`.
fn key_in(leaf: &LeafNode, place: &Place, i: usize) -> Option<Vec<u8>> {
    if let Some(tail) = leaf.tail(i) {
        return Some(tail.to_vec());
    }
    let start = place.start.plus(place.bits, u32::from(leaf.q(i)))?;
    let len = place.bits.max(start.precision()).div_ceil(8);
    Some(start.bytes()[..len].to_vec())
}

impl PageIndex {
    /// Runs of neighbouring groups worth rewriting side by side, so they
    /// merge into one: consecutive groups of one leaf and one shape, as
    /// many as one group can address — its blocks and `most` pages — and at
    /// least two, every two neighbours in it one of them holding fewer than
    /// [`SCATTERED`] pages. Two large neighbours are not worth a move. Each
    /// run named by its pages' keys, in key order.
    #[must_use]
    pub fn scattered(&self, most: usize) -> Vec<Vec<Vec<u8>>> {
        self.scattered_runs(most)
            .into_iter()
            .map(|r| r.keys)
            .collect()
    }

    /// [`scattered`](Self::scattered), each run with how many groups it
    /// would merge into one — what the index budget counts.
    #[must_use]
    pub fn scattered_runs(&self, most: usize) -> Vec<Scattered> {
        let mut out = Vec::new();
        for (_, leaf, place) in self.leaves() {
            let mut run = Stretch::default();
            for g in 0..leaf.groups() {
                let group = leaf.group(g);
                let pages: Vec<(Vec<u8>, u64)> = (usize::from(group.first)
                    ..leaf.group_end(g))
                    .filter_map(|i| {
                        let (_, blocks) = leaf.page(i)?;
                        Some((key_in(leaf, &place, i)?, blocks))
                    })
                    .collect();
                let small = pages.len() < SCATTERED;
                let blocks: u64 = pages.iter().map(|p| p.1).sum();
                let joins = run.group.is_some_and(|h| {
                    let (a, b) = (h.shape, group.shape);
                    (small || run.small)
                        && a.size_bits() == b.size_bits()
                        && a.address_factor() == b.address_factor()
                        && run.blocks + blocks <= a.window(self.layout)
                        && run.keys.len() + pages.len() <= most
                });
                if !joins {
                    run.close(&mut out);
                }
                run.group = Some(group);
                run.small = small;
                run.groups += 1;
                run.blocks += blocks;
                run.keys.extend(pages.into_iter().map(|p| p.0));
            }
            run.close(&mut out);
        }
        out
    }
}
