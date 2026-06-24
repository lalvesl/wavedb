//! An index rebuilt from its records, newest header first, and its tree
//! built from the leaves once all are known.

use std::collections::BTreeMap;

use super::super::bits::{Bits, DEPTH, Wide};
use super::super::index::PageIndex;
use super::super::journal::Journal;
use super::super::leaf::{Group, LeafNode, RUN, Shape};
use super::super::tree::{Built, Tree};
use super::{LeafRecord, WholeLeaf, layout};
use crate::error::{StorageError, StorageResult};

/// An entry being gathered: its word and its group's label.
type Labelled = (u64, u8);

/// One leaf being gathered.
enum Building {
    /// Entries newer than any `Whole` met, by quantum and place.
    Open(BTreeMap<(u16, u16), Labelled>),
    /// Known whole.
    Closed(Built),
    /// Known gone.
    Gone,
}

/// One index being rebuilt from its records, newest header first.
#[derive(Default)]
pub struct Rebuild {
    /// By name, so in the order of the leaves.
    leaves: BTreeMap<Vec<u8>, Building>,
    /// Leaves the newest header says the index holds.
    live: usize,
    closed: usize,
    open: usize,
    counted: bool,
}

impl Rebuild {
    /// An index the newest header says holds `live` leaves.
    #[must_use]
    pub fn new(live: u32) -> Self {
        Self {
            live: live as usize,
            ..Self::default()
        }
    }

    /// Whether every leaf is known.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.open == 0 && self.closed >= self.live
    }

    /// Take one header's records, which are older than every one taken
    /// before.
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] for a record that is not a leaf, or a leaf
    /// newer records still change that an older one says is gone.
    pub fn take(&mut self, records: &[LeafRecord]) -> StorageResult<()> {
        for record in records {
            let name = record.name();
            let state = self.leaves.remove(&name);
            let next = match (state, record) {
                (Some(done @ (Building::Closed(_) | Building::Gone)), _) => {
                    done
                }
                (open, LeafRecord::Whole(whole)) => {
                    let newer = match open {
                        Some(Building::Open(newer)) => {
                            self.open -= 1;
                            newer
                        }
                        _ => BTreeMap::new(),
                    };
                    self.closed += 1;
                    self.counted = whole.counted;
                    Building::Closed(leaf_of(whole, &newer)?)
                }
                (open, LeafRecord::Entries { entries, .. }) => {
                    let mut known = if let Some(Building::Open(known)) = open {
                        known
                    } else {
                        self.open += 1;
                        BTreeMap::new()
                    };
                    for e in entries {
                        known.entry((e.q, e.run)).or_insert((e.word, e.group));
                    }
                    Building::Open(known)
                }
                (Some(Building::Open(_)), LeafRecord::Gone { .. }) => {
                    return Err(StorageError::Corrupt(
                        "a leaf changed after it was gone",
                    ));
                }
                (None, LeafRecord::Gone { .. }) => Building::Gone,
            };
            self.leaves.insert(name, next);
        }
        Ok(())
    }

    /// The index rebuilt, its new groups shaped by `seed`.
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] when a leaf is still partly unknown, or
    /// the leaves known are not the count the newest header gave.
    pub fn finish(self, seed: Shape) -> StorageResult<PageIndex> {
        if !self.is_done() || self.closed != self.live {
            return Err(StorageError::Corrupt("an index rebuilt in part"));
        }
        let leaves: Vec<Built> = self
            .leaves
            .into_values()
            .filter_map(|b| match b {
                Building::Closed(built) => Some(built),
                _ => None,
            })
            .collect();
        let mut index = PageIndex::new(seed);
        if self.counted {
            index = index.counting();
        }
        index.leaves = leaves.len();
        index.tree = Tree::from_leaves(leaves);
        index.journal = Journal::new();
        Ok(index)
    }
}

/// The leaf `whole` names, with the `newer` entries over its own.
fn leaf_of(
    whole: &WholeLeaf,
    newer: &BTreeMap<(u16, u16), Labelled>,
) -> StorageResult<Built> {
    let corrupt = |what| StorageError::Corrupt(what);
    let layout = layout(whole.counted);
    let bits = usize::from(whole.bits);
    let groups = whole
        .groups
        .iter()
        .map(|g| g.group())
        .collect::<StorageResult<Vec<Group>>>()?;
    let words = whole.words().unwrap_or_default();
    if bits > DEPTH || groups.is_empty() || words.is_empty() {
        return Err(corrupt("a leaf's shape"));
    }
    // The leaf's entries by quantum and place, labelled by group; the
    // newer over them, and a newer one at a place the leaf did not have is
    // an entry added since — a cut — which changed no group.
    let firsts: Vec<usize> =
        groups.iter().map(|g| usize::from(g.first)).collect();
    let mut by_place: BTreeMap<(u16, u16), Labelled> = BTreeMap::new();
    let mut run = (u16::MAX, 0u16);
    for (i, &word) in words.iter().enumerate() {
        let q = layout.q(word);
        run = if run.0 == q { (q, run.1 + 1) } else { (q, 0) };
        let label = firsts.partition_point(|&f| f <= i).saturating_sub(1);
        by_place.insert(run, (word, label as u8));
    }
    for (place, &labelled) in newer {
        by_place.insert(*place, labelled);
    }
    let entries: Vec<u64> = by_place.values().map(|e| e.0).collect();
    let labels: Vec<u8> = by_place.values().map(|e| e.1).collect();
    if layout.q(entries[0]) != 0 || !labels.windows(2).all(|w| w[0] <= w[1]) {
        return Err(corrupt("a leaf's entries"));
    }
    let mut regrouped = Vec::with_capacity(groups.len());
    for (g, group) in groups.iter().enumerate() {
        if let Some(first) = labels.iter().position(|&l| usize::from(l) == g) {
            regrouped.push(Group {
                first: first as u16,
                ..*group
            });
        }
    }
    let runs = entries
        .iter()
        .filter(|&&e| layout.flags(e) & RUN != 0)
        .count();
    if regrouped.first().is_none_or(|g| g.first != 0)
        || runs != whole.tails.len()
    {
        return Err(corrupt("a leaf's groups"));
    }
    let leaf = LeafNode::new(
        layout,
        0,
        &Wide::small(0, 0),
        &regrouped,
        &entries,
        &whole.tails,
    );
    Ok(Built::new(Bits::of(&whole.start, DEPTH), bits, leaf))
}
