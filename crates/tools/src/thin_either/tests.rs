use super::*;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

type Node = ThinEither<ThinSlice<u64>, ThinSlice<u8, u32>>;

#[cfg(target_arch = "x86_64")]
#[test]
fn it_is_one_word_and_so_is_its_option() {
    use core::mem::size_of;
    assert_eq!(size_of::<Node>(), size_of::<usize>());
    assert_eq!(size_of::<Option<Node>>(), size_of::<usize>());
    assert_eq!(size_of::<(Node, u64)>(), 16, "an index node");
}

fn left(items: &[u64], tag: u8) -> Node {
    ThinEither::new_left(ThinSlice::from_vec(items.to_vec()), tag)
}

fn right(head: u32, items: &[u8], tag: u8) -> Node {
    ThinEither::new_right(ThinSlice::with_head(head, items.to_vec()), tag)
}

/// The side and what it holds.
type Seen = (u8, Either<Vec<u64>, (u32, Vec<u8>)>);

fn seen(node: &Node) -> Seen {
    let side = match node.get() {
        Either::Left(l) => Either::Left(l.to_vec()),
        Either::Right(r) => Either::Right((*r.head(), r.to_vec())),
    };
    (node.tag(), side)
}

#[test]
fn every_tag_reads_back_on_either_side() {
    for tag in 0..=u8::MAX {
        let l = left(&[u64::from(tag), 1], tag);
        let r = right(u32::from(tag), &[tag], tag);
        assert!(l.is_left() && !r.is_left());
        assert_eq!(seen(&l), (tag, Either::Left(vec![u64::from(tag), 1])));
        assert_eq!(seen(&r), (tag, Either::Right((u32::from(tag), vec![tag]))));
        assert!(l.left().is_some() && l.right().is_none());
        assert!(r.right().is_some() && r.left().is_none());
    }
}

#[test]
fn a_slice_s_own_tag_gives_way_to_the_either_s() {
    let mut slice = ThinSlice::from_vec(vec![1_u64]);
    slice.set_tag(0x77);
    let node: Node = ThinEither::new_left(slice, 0x11);
    assert_eq!(node.tag(), 0x11);
    match node.into_inner() {
        Either::Left(slice) => {
            assert_eq!((slice.tag(), &*slice), (0, &[1][..]));
        }
        Either::Right(_) => unreachable!("a left stays left"),
    }
}

#[test]
fn a_new_tag_leaves_the_side_and_its_block_where_they_are() {
    let mut node = right(5, &[1, 2], 0);
    let at = node.right().map(|r| r.as_ptr().addr());
    for tag in [1, 0x7F, 0x80, 0xFF, 0] {
        node.set_tag(tag);
        assert_eq!(seen(&node), (tag, Either::Right((5, vec![1, 2]))));
        assert_eq!(node.right().map(|r| r.as_ptr().addr()), at);
    }
}

#[test]
fn a_block_that_moves_under_with_mut_is_kept() {
    let mut node = right(1, &[1], 0xC3);
    for (round, len) in (2_u32..).zip([2, 4096, 3, 100_000, 1]) {
        node.with_mut(|side| match side {
            Either::Right(r) => {
                r.resize(len, 9);
                *r.head_mut() += 1;
            }
            Either::Left(_) => unreachable!("a right stays right"),
        });
        let (tag, side) = seen(&node);
        assert_eq!(tag, 0xC3);
        let Either::Right((head, items)) = side else {
            unreachable!("a right stays right")
        };
        assert_eq!((head, items.len(), items[0]), (round, len, 1));
    }
    let mut node = left(&[1, 2, 3], 0x01);
    let removed = node.with_mut(|side| match side {
        Either::Left(l) => l.remove(1),
        Either::Right(_) => None,
    });
    assert_eq!(removed, Some(2));
    assert_eq!(seen(&node), (0x01, Either::Left(vec![1, 3])));
}

#[test]
fn a_side_replaced_under_with_mut_is_the_one_kept() {
    let mut node = left(&[1], 2);
    let old = node.with_mut(|side| match side {
        Either::Left(l) => {
            Some(core::mem::replace(l, ThinSlice::from_vec(vec![8, 9])))
        }
        Either::Right(_) => None,
    });
    assert_eq!(old.map(ThinSlice::into_vec), Some(vec![1]));
    assert_eq!(seen(&node), (2, Either::Left(vec![8, 9])));
}

#[test]
fn a_panic_under_with_mut_keeps_the_moved_block() {
    let mut node = right(0, &[1], 0x42);
    let caught = catch_unwind(AssertUnwindSafe(|| {
        node.with_mut(|side| {
            if let Either::Right(r) = side {
                r.resize(50_000, 3);
            }
            panic!("after the move");
        })
    }));
    assert!(caught.is_err());
    let (tag, side) = seen(&node);
    let Either::Right((_, items)) = side else {
        unreachable!("a right stays right")
    };
    assert_eq!((tag, items.len(), items[49_999]), (0x42, 50_000, 3));
}

/// Counts its drops.
#[derive(Debug, Clone)]
struct Drops(Rc<Cell<u32>>);

impl Drop for Drops {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

type Counted = ThinEither<ThinSlice<Drops>, ThinSlice<String, Drops>>;

#[test]
fn what_it_holds_is_dropped_once_whichever_way_it_goes() {
    let count = Rc::new(Cell::new(0));
    let some = |n| (0..n).map(|_| Drops(Rc::clone(&count))).collect::<Vec<_>>();

    drop(Counted::new_left(ThinSlice::from_vec(some(3)), 0));
    assert_eq!(count.get(), 3);

    let r = Counted::new_right(
        ThinSlice::with_head(Drops(Rc::clone(&count)), vec!["s".to_string()]),
        9,
    );
    {
        let (_seen, _again) = (r.get(), r.get());
    }
    assert_eq!(count.get(), 3, "a borrow drops nothing");
    let back = r.into_inner();
    assert_eq!(count.get(), 3, "into_inner hands it over");
    drop(back);
    assert_eq!(count.get(), 4);

    let mut l = Counted::new_left(ThinSlice::from_vec(some(1)), 0);
    l.with_mut(|side| {
        if let Either::Left(l) = side {
            assert!(l.insert(0, Drops(Rc::clone(&count))).is_ok());
        }
    });
    assert_eq!(count.get(), 4);
    drop(l);
    assert_eq!(count.get(), 6);
}

#[test]
fn a_clone_is_its_own_block_on_the_same_side_with_the_same_tag() {
    let a = right(7, &[1, 2], 0xEE);
    let mut b = a.clone();
    assert_eq!(a, b);
    b.with_mut(|side| {
        if let Either::Right(r) = side {
            r[0] = 5;
        }
    });
    assert_ne!(a, b);
    assert_eq!(seen(&a), (0xEE, Either::Right((7, vec![1, 2]))));
    assert_ne!(left(&[1], 0), right(0, &[1], 0), "the side takes part");
    let mut c = a.clone();
    c.set_tag(0);
    assert_ne!(a, c, "the tag takes part");
    assert!(std::format!("{a:?}").contains("right"));
}

#[test]
fn every_tag_lives_beside_the_option_s_none() {
    for tag in 0..=u8::MAX {
        let mut slot = Some(left(&[], tag));
        assert!(slot.is_some(), "tag {tag} is no None");
        assert_eq!(slot.take().map(|n| n.tag()), Some(tag));
        assert!(slot.is_none());
    }
}

#[test]
fn the_slices_borrow_and_change_the_items_in_place() {
    let mut node = left(&[1, 2, 3], 7);
    let outlives_a_guard: &[u64] = match node.slices() {
        Either::Left(items) => items,
        Either::Right(_) => &[],
    };
    assert_eq!(outlives_a_guard, [1, 2, 3]);
    if let Either::Left(items) = node.slices_mut() {
        items[1] = 20;
        items.reverse();
    }
    assert_eq!(seen(&node), (7, Either::Left(vec![3, 20, 1])));
    let mut node = right(4, &[9], 1);
    if let Either::Right(items) = node.slices_mut() {
        items[0] = 8;
    }
    assert_eq!(seen(&node), (1, Either::Right((4, vec![8]))));
}
