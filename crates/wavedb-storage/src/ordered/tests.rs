//! The index against a model lane: random inserts, cuts and removals with
//! every key looked up again, and the index rebuilt from its headers.

#![allow(clippy::cast_possible_truncation)]

mod extra;
mod fold;
mod lane;
mod records;

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::key::cmp_padded;
use super::leaf::RUN;
use super::{
    Cut, CutOutcome, Found, LeafRecord, MAX_LEAF_BYTES, MAX_LEAF_ENTRIES,
    PageIndex, Placed, Rebuild, Shape, Slot,
};

/// A page the way the model flags it: by its address.
fn page(address: u64) -> Placed {
    Placed {
        address,
        blocks: 1,
        flags: (address % 4) as u8,
    }
}

/// Leaves in increasing start order, those of one run that share a start by
/// first tail; in each, entries' quanta ascending (equal only inside a run),
/// groups tiling it, and every entry found by its own key.
fn check(ix: &PageIndex) {
    let mut leaves = 0;
    let mut before: Option<(Vec<u8>, Option<Vec<u8>>)> = None;
    let mut last_key: Option<Vec<u8>> = None;
    for (at, leaf, place) in ix.leaves() {
        leaves += 1;
        let start = place.start.trimmed();
        let first = leaf.first_tail().map(<[u8]>::to_vec);
        if let Some((b, bt)) = &before {
            let order =
                cmp_padded(b, &start).then_with(|| match (bt, &first) {
                    (None, Some(_)) => Ordering::Less,
                    (Some(a), Some(c)) => cmp_padded(a, c),
                    _ => Ordering::Equal,
                });
            assert_eq!(
                order,
                Ordering::Less,
                "leaves out of order: {b:?} then {start:?}"
            );
        }
        before = Some((start, first));
        assert!(!leaf.is_empty(), "a leaf holds an entry");
        assert_eq!(leaf.q(0), 0, "a leaf's first entry is at its start");
        assert!(
            leaf.flags(0) & RUN == 0 || leaf.first_tail().is_some(),
            "a leaf's first entry is no run, or a run's page with its tail"
        );
        for i in 1..leaf.len() {
            let (a, b) = (leaf.q(i - 1), leaf.q(i));
            assert!(a <= b, "quanta ascend");
            if a == b {
                assert_ne!(leaf.flags(i) & RUN, 0, "equal quanta are a run");
            } else {
                assert_eq!(leaf.flags(i) & RUN, 0, "a run repeats its quantum");
            }
        }
        let groups = leaf.all_groups();
        assert_eq!(groups[0].first, 0, "the first group starts the leaf");
        assert!(
            groups.windows(2).all(|w| w[0].first < w[1].first),
            "groups strictly increase"
        );
        assert!(
            groups.iter().all(|g| usize::from(g.first) < leaf.len()),
            "no group is empty"
        );
        for i in 0..leaf.len() {
            let slot = at.with_entry(i);
            let key = ix.key_of(slot).expect("an entry has a key");
            assert_eq!(ix.tree.locate(&key), Some(slot), "key_of finds {i}");
            if let Some(prev) = &last_key {
                assert_eq!(
                    cmp_padded(prev, &key),
                    Ordering::Less,
                    "keys ascend across entries"
                );
            }
            last_key = Some(key);
        }
    }
    assert_eq!(ix.leaf_count(), leaves, "leaves are counted");
    assert_eq!(ix.entries(), ix.entries_all().count());
}

/// xorshift64: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// A lane over the index: its pages' keys by address.
struct Lane {
    ix: PageIndex,
    pages: BTreeMap<u64, Vec<Vec<u8>>>,
    next: u64,
    cap: usize,
    max_blocks: u64,
    rng: Rng,
}

impl Lane {
    fn new(seed: Shape, cap: usize, max_blocks: u64) -> Self {
        Self::with(PageIndex::new(seed), cap, max_blocks)
    }

    /// A lane whose index counts each page's keys.
    fn counted(seed: Shape, cap: usize, max_blocks: u64) -> Self {
        Self::with(PageIndex::new(seed).counting(), cap, max_blocks)
    }

    fn with(ix: PageIndex, cap: usize, max_blocks: u64) -> Self {
        Self {
            ix,
            pages: BTreeMap::new(),
            next: 0,
            cap,
            max_blocks,
            rng: Rng(0x9E37_79B9_7F4A_7C15),
        }
    }

    /// A fresh address, now and then far from the last one.
    fn alloc(&mut self) -> Placed {
        let blocks = self.ix.canonical(1 + self.rng.below(self.max_blocks));
        if self.rng.below(10) == 0 {
            self.next += 100_000;
        }
        let address = self.next;
        self.next += blocks;
        Placed {
            address,
            blocks,
            flags: (address % 4) as u8,
        }
    }

    /// The page starting with `first` holds `n` keys — counted, as a round
    /// counts the pages it writes.
    fn count(&mut self, first: &[u8], n: usize) {
        let Found::Page { at, .. } = self.ix.find(first) else {
            panic!("a written page has an entry");
        };
        let counted = self.ix.set_count(at, n);
        assert_eq!(counted.is_some(), self.ix.is_counted());
    }

    fn insert(&mut self, key: Vec<u8>) {
        match self.ix.find(&key) {
            Found::Uncovered => {
                let page = self.alloc();
                self.ix.place(&key, page).unwrap();
                self.count(&key, 1);
                self.pages.insert(page.address, vec![key]);
            }
            Found::Hole(at) => {
                let page = self.alloc();
                self.ix.retarget(at, page).unwrap();
                self.count(&key, 1);
                self.pages.insert(page.address, vec![key]);
            }
            Found::Page { at, page } => {
                let mut keys = self.pages.remove(&page.address).unwrap();
                if let Err(i) = keys.binary_search_by(|k| cmp_padded(k, &key)) {
                    keys.insert(i, key);
                }
                let left = self.alloc();
                let at = self.ix.retarget(at, left).unwrap();
                if keys.len() > self.cap {
                    self.split(at, left, &keys);
                } else {
                    self.count(&keys[0], keys.len());
                    self.pages.insert(left.address, keys);
                }
            }
        }
    }

    fn split(&mut self, at: Slot, left: Placed, keys: &[Vec<u8>]) {
        let right = self.alloc();
        let cut = |i: usize| Cut {
            first: &keys[0],
            left_last: &keys[i - 1],
            right_first: &keys[i],
            last: &keys[keys.len() - 1],
        };
        let mid = keys.len() / 2;
        let i = match self.ix.cut(at, &cut(mid), right) {
            CutOutcome::Cut(_) => mid,
            CutOutcome::Elsewhere(at) => {
                let q = |k: &[u8]| self.ix.quantum_of(at, k).unwrap();
                let parts = |i: &usize| q(&keys[i - 1]) < q(&keys[*i]);
                let i = (1..keys.len())
                    .filter(parts)
                    .min_by_key(|i| i.abs_diff(mid))
                    .unwrap();
                assert!(matches!(
                    self.ix.cut(at, &cut(i), right),
                    CutOutcome::Cut(_)
                ));
                i
            }
            CutOutcome::Inseparable => {
                panic!("distinct keys are separable")
            }
        };
        self.count(&keys[0], i);
        self.count(&keys[i], keys.len() - i);
        self.pages.insert(left.address, keys[..i].to_vec());
        self.pages.insert(right.address, keys[i..].to_vec());
    }

    fn remove(&mut self, key: &[u8]) {
        let Found::Page { at, page } = self.ix.find(key) else {
            panic!("a stored key has a page");
        };
        let mut keys = self.pages.remove(&page.address).unwrap();
        keys.retain(|k| cmp_padded(k, key) != Ordering::Equal);
        if keys.is_empty() {
            self.ix.remove(at).unwrap();
        } else {
            let moved = self.alloc();
            self.ix.retarget(at, moved).unwrap();
            self.count(&keys[0], keys.len());
            self.pages.insert(moved.address, keys);
        }
    }

    /// Every stored key is found in the page holding it, and every page is
    /// named by exactly one entry.
    fn verify(&self) {
        check(&self.ix);
        for (address, keys) in &self.pages {
            for key in keys {
                match self.ix.find(key) {
                    Found::Page { page, at } => {
                        assert_eq!(page.address, *address);
                        assert_eq!(page.flags, (address % 4) as u8);
                        let held = self.ix.count_at(at);
                        if self.ix.is_counted() {
                            assert_eq!(held, Some(keys.len() as u64));
                        } else {
                            assert_eq!(held, None);
                        }
                    }
                    other => panic!("key lost: {other:?}"),
                }
            }
        }
        assert_eq!(self.ix.pages().count(), self.pages.len(), "a page each");
    }

    fn run(&mut self, keys: &[Vec<u8>], removals: usize) {
        for (n, key) in keys.iter().enumerate() {
            self.insert(key.clone());
            if n % 97 == 0 {
                self.verify();
            }
        }
        self.verify();
        for key in keys.iter().take(removals) {
            self.remove(key);
        }
        self.verify();
        for key in keys.iter().take(removals) {
            assert!(!matches!(
                self.ix.find(key),
                Found::Page { page, .. } if self.pages[&page.address].contains(key)
            ));
        }
    }
}

fn time_keys(rng: &mut Rng, n: usize) -> Vec<Vec<u8>> {
    let mut t = 1_700_000_000_000_000_000u64;
    (0..n)
        .map(|_| {
            t += rng.below(2_000_000);
            let mut k = t.to_be_bytes().to_vec();
            k.extend(rng.bytes(10));
            k
        })
        .collect()
}

fn shape(size_bits: u8) -> Shape {
    Shape::new(size_bits, 1, 1).unwrap()
}
