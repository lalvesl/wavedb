//! Pointing an entry at a page through its group, and the groups that
//! takes ([RFC 0082] §4): a page its group cannot reach starts a group of
//! its own, the entries after it a group at the base they had; two groups
//! side by side merge when one base and shape reach both.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-PLANNED.md

use super::{Group, LeafNode, Shape};

/// What pointing an entry at a page did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointed {
    /// Its group reaches the page: the entry alone changed.
    InPlace,
    /// The groups changed: the leaf is restated whole.
    Regrouped,
}

impl LeafNode {
    /// Point entry `i` at `page` — `(address, blocks)`, or a hole — its
    /// quantum, flags and count kept. `None` when no group can name the
    /// page: past a size unit's reach, or a base past 2^43.
    pub fn point(
        &mut self,
        i: usize,
        page: Option<(u64, u64)>,
    ) -> Option<Pointed> {
        let layout = self.layout();
        let word = self.entry(i);
        let g = self.group_of(i);
        let group = self.group(g);
        let Some((address, blocks)) = page else {
            self.set_entry(i, layout.with_field(word, group.hole(layout)));
            return Some(Pointed::InPlace);
        };
        if let Some(field) = group.encode(layout, address, blocks) {
            self.set_entry(i, layout.with_field(word, field));
            return Some(Pointed::InPlace);
        }
        let own = Group {
            first: u16::try_from(i).ok()?,
            base_block: address,
            shape: group.shape.sized_for(blocks)?,
        };
        if !Group::holds_base(address) {
            return None;
        }
        let field = own.encode(layout, address, blocks)?;
        let end = self.group_end(g);
        let mut at = g;
        if i > usize::from(group.first) {
            at += 1;
            self.insert_group(at, own);
        } else {
            self.set_group(at, own);
        }
        if i + 1 < end {
            let after = Group {
                first: own.first + 1,
                ..group
            };
            self.insert_group(at + 1, after);
        }
        self.set_entry(i, layout.with_field(word, field));
        // Merge with whichever neighbour reaches it, then the next one.
        let at = if at > 0 && self.merge(at - 1) {
            at - 1
        } else {
            at
        };
        if at + 1 < self.groups() {
            self.merge(at);
        }
        Some(Pointed::Regrouped)
    }

    /// Where group `g`'s entries end: the next group's first.
    #[must_use]
    pub fn group_end(&self, g: usize) -> usize {
        if g + 1 < self.groups() {
            usize::from(self.group(g + 1).first)
        } else {
            self.len()
        }
    }

    /// Merge groups `a` and `a + 1` if one group reaches every page of
    /// both: the same size field and address unit, based at their lowest
    /// page, the larger size unit. Whether they merged.
    pub fn merge(&mut self, a: usize) -> bool {
        let layout = self.layout();
        if a + 1 >= self.groups() {
            return false;
        }
        let (ga, gb) = (self.group(a), self.group(a + 1));
        let (sa, sb) = (ga.shape, gb.shape);
        if sa.size_bits() != sb.size_bits()
            || sa.address_factor() != sb.address_factor()
        {
            return false;
        }
        let range = usize::from(ga.first)..self.group_end(a + 1);
        let pages: Vec<Option<(u64, u64)>> =
            range.clone().map(|i| self.page(i)).collect();
        let base = pages
            .iter()
            .flatten()
            .map(|p| p.0)
            .min()
            .unwrap_or(ga.base_block);
        let Some(shape) = Shape::new(
            sa.size_bits(),
            sa.address_factor(),
            sa.size_factor().max(sb.size_factor()),
        ) else {
            return false;
        };
        let merged = Group {
            first: ga.first,
            base_block: base,
            shape,
        };
        let mut fields = Vec::with_capacity(pages.len());
        for page in &pages {
            let field = match page {
                Some((address, blocks)) => {
                    merged.encode(layout, *address, *blocks)
                }
                None => Some(merged.hole(layout)),
            };
            let Some(field) = field else { return false };
            fields.push(field);
        }
        for (i, field) in range.zip(fields) {
            let word = self.entry(i);
            self.set_entry(i, layout.with_field(word, field));
        }
        self.set_group(a, merged);
        self.remove_group(a + 1);
        true
    }
}
