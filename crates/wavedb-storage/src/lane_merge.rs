//! The merge of a lane walk ([RFC 0078] §7) — an entry's page, with its
//! deltas already over it ([`crate::delta_walk`]), and the record cache's
//! newest keys over that. Split from [`lane_walk`](crate::lane_walk) for the
//! file budget.
//!
//! [RFC 0078]: ../../../rfcs/0078-ordered-lanes-over-a-quantized-page-index-WIP.md

use std::cmp::Ordering;

use crate::record_cache::Lookup;

/// An entry's bytes, as the merge found them.
pub enum Value<'a> {
    /// Its page's, borrowed.
    Page(&'a [u8]),
    /// The cache's newest.
    Cached(Vec<u8>),
}

/// A page's entries with the cache's over them, both in the walk's order:
/// a hit replaces or adds, a removal drops — lazily, one entry a step.
pub struct Merge<'a, P, O>
where
    P: Iterator<Item = (&'a [u8], &'a [u8])>,
    O: Iterator<Item = (&'a [u8], Lookup)>,
{
    page: std::iter::Peekable<P>,
    over: O,
    /// How a key ahead of another compares to it: `Less` ascending.
    ahead: Ordering,
    /// The cache's next key, not yet passed.
    held: Option<(&'a [u8], Lookup)>,
}

impl<'a, P, O> Merge<'a, P, O>
where
    P: Iterator<Item = (&'a [u8], &'a [u8])>,
    O: Iterator<Item = (&'a [u8], Lookup)>,
{
    pub fn new(page: P, over: O, ahead: Ordering) -> Self {
        Self {
            page: page.peekable(),
            over,
            ahead,
            held: None,
        }
    }
}

impl<'a, P, O> Iterator for Merge<'a, P, O>
where
    P: Iterator<Item = (&'a [u8], &'a [u8])>,
    O: Iterator<Item = (&'a [u8], Lookup)>,
{
    type Item = (&'a [u8], Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.held.is_none() {
                // Not cached after all: the page is the truth for it.
                self.held =
                    self.over.by_ref().find(|(_, l)| *l != Lookup::Miss);
            }
            let Some(&(key, _)) = self.held.as_ref() else {
                return self.page.next().map(|(k, v)| (k, Value::Page(v)));
            };
            match self.page.peek().map(|&(k, _)| k.cmp(key)) {
                Some(order) if order == self.ahead => {
                    return self.page.next().map(|(k, v)| (k, Value::Page(v)));
                }
                Some(Ordering::Equal) => {
                    self.page.next();
                }
                _ => {}
            }
            if let Some((key, Lookup::Hit(bytes))) = self.held.take() {
                return Some((key, Value::Cached(bytes)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::{Merge, Value};
    use crate::record_cache::Lookup;

    fn run(rev: bool) -> Vec<(Vec<u8>, Vec<u8>)> {
        let page: Vec<(&[u8], &[u8])> =
            vec![(b"a", b"1"), (b"b", b"1"), (b"c", b"1"), (b"e", b"1")];
        let over: Vec<(&[u8], Lookup)> = vec![
            (b"b", Lookup::Removed),
            (b"c", Lookup::Hit(b"2".to_vec())),
            (b"d", Lookup::Hit(b"2".to_vec())),
            (b"e", Lookup::Miss),
        ];
        let take = |(k, v): (&[u8], Value<'_>)| {
            let v = match v {
                Value::Page(b) => b.to_vec(),
                Value::Cached(b) => b,
            };
            (k.to_vec(), v)
        };
        if rev {
            let it = page.into_iter().rev();
            Merge::new(it, over.into_iter().rev(), Ordering::Greater)
                .map(take)
                .collect()
        } else {
            Merge::new(page.into_iter(), over.into_iter(), Ordering::Less)
                .map(take)
                .collect()
        }
    }

    fn entry(k: &[u8], v: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (k.to_vec(), v.to_vec())
    }

    #[test]
    fn the_cache_replaces_adds_and_removes_over_the_page_either_way() {
        let forth = vec![
            entry(b"a", b"1"),
            entry(b"c", b"2"),
            entry(b"d", b"2"),
            entry(b"e", b"1"),
        ];
        assert_eq!(run(false), forth);
        let mut back = forth;
        back.reverse();
        assert_eq!(run(true), back);
    }
}
