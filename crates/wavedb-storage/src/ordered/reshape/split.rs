//! A long leaf split in two ([RFC 0082] §5, [RFC 0088] §3).
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
//! [RFC 0088]: ../../../../../rfcs/0088-a-leaf-splits-inside-a-run.md

use super::parts;
use crate::ordered::index::{MAX_LEAF_BYTES, MAX_LEAF_ENTRIES, PageIndex};
use crate::ordered::tree::{Built, Slot};

impl PageIndex {
    /// Split `at`'s leaf before entry `m`: the right half starts at that
    /// entry's quantum, its quanta less it. An `m` inside a run cuts the run
    /// there: the right half begins with `m`, a run's later page, and its
    /// first key as the leaf's first tail ([RFC 0088] §3).
    ///
    /// [RFC 0088]: ../../../../../rfcs/0088-a-leaf-splits-inside-a-run.md
    pub(in crate::ordered) fn split(&mut self, at: Slot, m: usize) {
        let first = at.with_entry(0);
        let Some((leaf, place)) = self.tree.place(first) else {
            return;
        };
        let m = m.min(leaf.len() - 1);
        if m == 0 {
            return;
        }
        let at_q = leaf.q(m);
        let (groups, entries, tails) = parts(leaf, 0..m, 0, 0);
        let left = self.leaf_of(&groups, &entries, &tails);
        let (groups, entries, tails) = parts(leaf, m..leaf.len(), at_q, 0);
        let right = self.leaf_of(&groups, &entries, &tails);
        let Some(from) = place.start.plus(place.bits, u32::from(at_q)) else {
            return;
        };
        let (start, bits) = (place.start, place.bits);
        self.note_whole(first);
        if self.tree.remove(first).is_none() {
            return;
        }
        self.leaves -= 1;
        self.add_leaf(Built::new(start, bits, left));
        self.add_leaf(Built::new(from, bits, right));
    }

    /// Split every leaf over [`MAX_LEAF_ENTRIES`] entries, or whose block
    /// passes [`MAX_LEAF_BYTES`] — its runs' keys — in two at its middle,
    /// inside a run if it must ([RFC 0088]), until none is.
    ///
    /// [RFC 0088]: ../../../../../rfcs/0088-a-leaf-splits-inside-a-run.md
    pub fn split_long(&mut self) {
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            let past =
                |start: &[u8]| cursor.as_deref().is_none_or(|c| start > c);
            let long = self
                .leaves()
                .filter(|(_, _, place)| past(&place.start.trimmed()))
                .find(|(_, leaf, _)| {
                    leaf.len() > MAX_LEAF_ENTRIES
                        || leaf.bytes() > MAX_LEAF_BYTES
                })
                .map(|(at, leaf, place)| (at, leaf.len(), place.start));
            let Some((at, len, start)) = long else { return };
            let before = self.leaves;
            self.split(at, len / 2);
            if self.leaves == before {
                // One run fills it: nothing to part it at, so the next.
                cursor = Some(start.trimmed());
            }
        }
    }
}
