//! A page's records in a key range, either way — found by a binary search
//! over the key column, so a read of the range's edge touches that edge and
//! not the page (RFC 0087 §3: a scan for a lane's last key meets a page of
//! hundreds of records and wants one).

use std::cmp::Ordering;

use super::SlotPage;
use super::body::Columns;
use crate::ordered::key::cmp_padded;

/// `[lo, hi)`'s records of a page, in key order and back, the keys compared
/// as the page index compares them (padded with zeros).
pub struct Window<'p> {
    source: Source<'p>,
}

enum Source<'p> {
    /// The body's records `at..end`.
    Body {
        cols: Columns<'p>,
        at: usize,
        end: usize,
    },
    /// A page with changes over its body: the records, merged once.
    Held(std::vec::IntoIter<(&'p [u8], &'p [u8])>),
}

impl SlotPage {
    /// The records with keys in `[lo, hi)`, `None` being past every key.
    #[must_use]
    pub fn window(&self, lo: &[u8], hi: Option<&[u8]>) -> Window<'_> {
        let inside = |key: &[u8]| {
            cmp_padded(key, lo) != Ordering::Less
                && hi.is_none_or(|hi| cmp_padded(key, hi) == Ordering::Less)
        };
        if !self.changes.is_empty() {
            let mut held = Vec::new();
            held.extend(self.iter().filter(|&(k, _)| inside(k)));
            return Window {
                source: Source::Held(held.into_iter()),
            };
        }
        let Some(cols) = self.columns() else {
            return Window {
                source: Source::Held(Vec::new().into_iter()),
            };
        };
        // The keys below `lo` are a prefix of the column, and so are the
        // keys below `hi`: each edge is one search.
        let first = |below: &dyn Fn(&[u8]) -> bool| {
            let (mut a, mut b) = (0, cols.len());
            while a < b {
                let mid = a + (b - a) / 2;
                if cols.key(mid).is_some_and(below) {
                    a = mid + 1;
                } else {
                    b = mid;
                }
            }
            a
        };
        let at = first(&|k| cmp_padded(k, lo) == Ordering::Less);
        let end = hi.map_or(cols.len(), |hi| {
            first(&|k| cmp_padded(k, hi) == Ordering::Less)
        });
        Window {
            source: Source::Body {
                cols,
                at,
                end: end.max(at),
            },
        }
    }
}

impl<'p> Iterator for Window<'p> {
    type Item = (&'p [u8], &'p [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            Source::Body { cols, at, end } => {
                if at >= end {
                    return None;
                }
                let entry = (cols.key(*at)?, cols.record(*at)?);
                *at += 1;
                Some(entry)
            }
            Source::Held(held) => held.next(),
        }
    }
}

impl DoubleEndedIterator for Window<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            Source::Body { cols, at, end } => {
                if at >= end {
                    return None;
                }
                *end -= 1;
                Some((cols.key(*end)?, cols.record(*end)?))
            }
            Source::Held(held) => held.next_back(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::page::SlotPage;

    fn page(changed: bool) -> SlotPage {
        let mut page = SlotPage::new(1);
        for k in [1u8, 3, 5, 7, 9] {
            page.upsert(&[k], vec![k, k]);
        }
        if !changed {
            // Sealed into a body, the page as read has no changes.
            let bytes = page.to_bytes().unwrap();
            return SlotPage::from_bytes(&bytes).unwrap();
        }
        page
    }

    #[test]
    fn a_window_reads_its_range_forth_and_back() {
        for changed in [false, true] {
            let page = page(changed);
            let forth: Vec<u8> =
                page.window(&[2], Some(&[8])).map(|(k, _)| k[0]).collect();
            assert_eq!(forth, [3, 5, 7], "changed={changed}");
            let back: Vec<u8> = page
                .window(&[2], Some(&[8]))
                .rev()
                .map(|(k, _)| k[0])
                .collect();
            assert_eq!(back, [7, 5, 3], "changed={changed}");
            let all: Vec<u8> =
                page.window(&[], None).rev().map(|(k, _)| k[0]).collect();
            assert_eq!(all, [9, 7, 5, 3, 1]);
            assert_eq!(page.window(&[3], Some(&[3])).count(), 0);
            assert_eq!(page.window(&[10], None).count(), 0);
        }
    }

    #[test]
    fn a_window_meets_in_the_middle() {
        let page = page(false);
        let mut window = page.window(&[], None);
        assert_eq!(window.next().map(|(k, _)| k[0]), Some(1));
        assert_eq!(window.next_back().map(|(k, _)| k[0]), Some(9));
        assert_eq!(window.count(), 3);
    }
}
