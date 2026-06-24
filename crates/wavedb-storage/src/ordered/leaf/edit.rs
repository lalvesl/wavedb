//! A leaf's block changed in place: one `resize` and one `copy_within`
//! for each insert or removal.

use super::super::bits::Wide;
use super::{GROUP_BYTES, Group, LeafNode, RUN};

impl LeafNode {
    /// Replace `cut` bytes at `at` with `put`.
    fn splice(&mut self, at: usize, cut: usize, put: &[u8]) {
        let len = self.block.len();
        let after = at + cut;
        if put.len() > cut {
            self.block.resize(len + put.len() - cut, 0);
            self.block.copy_within(after..len, at + put.len());
        } else {
            self.block.copy_within(after..len, at + put.len());
            self.block.resize(len - (cut - put.len()), 0);
        }
        self.block[at..at + put.len()].copy_from_slice(put);
    }

    /// Entry `i` is now `word`.
    pub fn set_entry(&mut self, i: usize, word: u64) {
        let layout = self.layout();
        let at = self.entries_at() + layout.bytes() * i;
        layout.write(word, &mut self.block[at..at + layout.bytes()]);
    }

    /// A new entry at `i`, in the group of the entry before it (the first
    /// group's at 0); a run's later page with its first key `tail`.
    pub fn insert_entry(&mut self, i: usize, word: u64, tail: Option<&[u8]>) {
        let layout = self.layout();
        let mut bytes = [0u8; 8];
        layout.write(word, &mut bytes);
        let at = self.entries_at() + layout.bytes() * i;
        self.splice(at, 0, &bytes[..layout.bytes()]);
        self.block.head_mut().entries += 1;
        for g in 1..self.groups() {
            let mut group = self.group(g);
            if usize::from(group.first) >= i.max(1) {
                group.first += 1;
                self.set_group(g, group);
            }
        }
        if layout.flags(word) & RUN != 0 {
            let k = (0..i).filter(|&j| self.flags(j) & RUN != 0).count();
            self.insert_tail(k, tail.unwrap_or_default());
        }
    }

    /// Drop entry `i`, its run's first key with it; a group left empty
    /// goes.
    pub fn remove_entry(&mut self, i: usize) {
        if self.flags(i) & RUN != 0 {
            let k = (0..i).filter(|&j| self.flags(j) & RUN != 0).count();
            self.remove_tail(k);
        }
        let eb = self.layout().bytes();
        let at = self.entries_at() + eb * i;
        self.splice(at, eb, &[]);
        self.block.head_mut().entries -= 1;
        for g in 1..self.groups() {
            let mut group = self.group(g);
            if usize::from(group.first) > i {
                group.first -= 1;
                self.set_group(g, group);
            }
        }
        self.drop_empty_groups();
    }

    /// Entry `i`, a run's later page, made the first of its quantum: its
    /// flag and its kept first key dropped.
    pub fn unrun(&mut self, i: usize) {
        if self.flags(i) & RUN == 0 {
            return;
        }
        let k = (0..i).filter(|&j| self.flags(j) & RUN != 0).count();
        self.remove_tail(k);
        let layout = self.layout();
        let word = self.entry(i);
        self.set_entry(i, layout.with_flags(word, layout.flags(word) & !RUN));
    }

    /// Entry `i`, the first of its quantum, made a run's later page with
    /// the first key `tail`: its flag set and the key kept.
    pub fn make_run(&mut self, i: usize, tail: &[u8]) {
        if self.flags(i) & RUN != 0 {
            return;
        }
        let k = (0..i).filter(|&j| self.flags(j) & RUN != 0).count();
        self.insert_tail(k, tail);
        let layout = self.layout();
        let word = self.entry(i);
        self.set_entry(i, layout.with_flags(word, layout.flags(word) | RUN));
    }

    /// Groups holding no entry gone; the first group starts at entry 0.
    pub(super) fn drop_empty_groups(&mut self) {
        let mut g = 0;
        while g < self.groups() && self.groups() > 1 {
            let end = if g + 1 < self.groups() {
                usize::from(self.group(g + 1).first)
            } else {
                self.len()
            };
            if usize::from(self.group(g).first) >= end {
                self.remove_group(g);
            } else {
                g += 1;
            }
        }
        let mut first = self.group(0);
        if first.first != 0 {
            first.first = 0;
            self.set_group(0, first);
        }
    }

    pub fn set_group(&mut self, g: usize, group: Group) {
        let at = self.groups_at() + GROUP_BYTES * g;
        group.write(&mut self.block[at..at + GROUP_BYTES]);
    }

    pub fn insert_group(&mut self, g: usize, group: Group) {
        let mut bytes = [0u8; GROUP_BYTES];
        group.write(&mut bytes);
        let at = self.groups_at() + GROUP_BYTES * g;
        self.splice(at, 0, &bytes);
        self.block.head_mut().groups += 1;
    }

    pub fn remove_group(&mut self, g: usize) {
        let at = self.groups_at() + GROUP_BYTES * g;
        self.splice(at, GROUP_BYTES, &[]);
        self.block.head_mut().groups -= 1;
    }

    /// The `k`th run key, inserted.
    fn insert_tail(&mut self, k: usize, tail: &[u8]) {
        let at = self.tail_offset(k);
        let n = u16::try_from(tail.len()).unwrap_or(u16::MAX);
        let mut put = n.to_le_bytes().to_vec();
        put.extend_from_slice(&tail[..usize::from(n)]);
        self.splice(at, 0, &put);
    }

    fn remove_tail(&mut self, k: usize) {
        let at = self.tail_offset(k);
        let n = self.tails().nth(k).map_or(0, <[u8]>::len);
        self.splice(at, 2 + n, &[]);
    }

    /// Where the `k`th run key starts in the block.
    fn tail_offset(&self, k: usize) -> usize {
        self.tails_at()
            + self.tails().take(k).map(|t| 2 + t.len()).sum::<usize>()
    }

    /// Put the leaf under a parent at a new place: its start's first 64
    /// bits `word` from the node's offset, and its `residue` below the
    /// node's window.
    pub fn set_position(&mut self, word: u64, residue: &Wide) {
        let outline = self.outline();
        self.splice(0, outline, residue.be());
        self.block.head_mut().width = residue.width() as u16;
        self.word = word;
    }
}
