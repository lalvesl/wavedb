use super::*;
use std::cell::Cell;
use std::rc::Rc;
use std::string::{String, ToString};
use std::vec;

#[cfg(target_pointer_width = "64")]
#[test]
fn it_is_one_word_and_so_is_its_option() {
    use core::mem::size_of;
    assert_eq!(size_of::<ThinSlice<u64>>(), size_of::<usize>());
    assert_eq!(size_of::<Option<ThinSlice<u64>>>(), size_of::<usize>());
}

#[test]
fn the_items_read_back_at_every_length() {
    for len in [0_usize, 1, 2, 7, 1000] {
        let items: Vec<u64> = (0..len as u64).map(|i| i * 31).collect();
        let thin = ThinSlice::from_vec(items.clone());
        assert_eq!(thin.len(), len);
        assert_eq!(thin.is_empty(), len == 0);
        assert_eq!(&*thin, &items[..]);
        assert_eq!(thin.into_vec(), items);
    }
}

#[test]
fn every_tag_reads_back_and_survives_a_reallocation() {
    for tag in 0..=u8::MAX {
        let mut thin: ThinSlice<u32> = (0..4).collect();
        thin.set_tag(tag);
        assert_eq!(thin.tag(), tag);
        assert_eq!(thin.insert(2, 99), Ok(()));
        assert_eq!(thin.remove(0), Some(0));
        assert_eq!((thin.tag(), &*thin), (tag, &[1, 99, 2, 3][..]));
    }
}

#[test]
fn every_tag_lives_beside_the_option_s_none() {
    for tag in 0..=u8::MAX {
        let mut thin = ThinSlice::from_vec(vec![tag; 3]);
        thin.set_tag(tag);
        let mut slot = Some(thin);
        assert!(slot.is_some(), "tag {tag} is no None");
        if let Some(thin) = slot.as_mut() {
            assert_eq!(thin.insert(0, 0), Ok(()));
        }
        let taken = slot.take();
        assert!(slot.is_none());
        assert_eq!(
            taken.map(|t| (t.tag(), t.into_vec())),
            Some((tag, vec![0, tag, tag, tag]))
        );
    }
    let none: Option<ThinSlice<u8>> = None;
    assert!(none.is_none());
}

#[test]
fn an_insert_lands_at_its_index() {
    let mut thin: ThinSlice<String> = ThinSlice::default();
    for (at, s) in [(0, "b"), (0, "a"), (2, "d"), (2, "c"), (4, "e")] {
        assert_eq!(thin.insert(at, s.to_string()), Ok(()));
    }
    assert_eq!(&*thin, ["a", "b", "c", "d", "e"]);
    assert_eq!(thin.insert(6, "x".to_string()), Err("x".to_string()));
    assert_eq!(thin.len(), 5, "an insert past the end changes nothing");
}

#[test]
fn a_removal_takes_its_item_and_closes_the_gap() {
    let mut thin = ThinSlice::from_vec(vec![10, 20, 30, 40]);
    assert_eq!(thin.remove(4), None);
    assert_eq!(thin.remove(1), Some(20));
    assert_eq!(thin.remove(2), Some(40));
    assert_eq!(&*thin, [10, 30]);
    assert_eq!(thin.remove(0), Some(10));
    assert_eq!(thin.remove(0), Some(30));
    assert!(thin.is_empty());
    assert_eq!(thin.remove(0), None);
}

/// Counts its drops.
#[derive(Debug)]
struct Drops(Rc<Cell<u32>>);

impl Drop for Drops {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn each_item_is_dropped_once_whichever_way_it_goes() {
    let count = Rc::new(Cell::new(0));
    let some = |n| (0..n).map(|_| Drops(Rc::clone(&count))).collect::<Vec<_>>();

    drop(ThinSlice::from_vec(some(3)));
    assert_eq!(count.get(), 3);

    let back = ThinSlice::from_vec(some(2)).into_vec();
    assert_eq!(count.get(), 3, "into_vec hands them over, undropped");
    drop(back);
    assert_eq!(count.get(), 5);

    let mut thin = ThinSlice::from_vec(some(2));
    assert!(thin.insert(1, Drops(Rc::clone(&count))).is_ok());
    let taken = thin.remove(0);
    assert_eq!(count.get(), 5);
    drop(taken);
    assert_eq!(count.get(), 6);
    drop(thin);
    assert_eq!(count.get(), 8);
}

#[test]
fn zero_sized_items_are_counted_too() {
    let mut thin = ThinSlice::from_vec(vec![(); 3]);
    assert_eq!(thin.insert(3, ()), Ok(()));
    assert_eq!(thin.remove(0), Some(()));
    assert_eq!(thin.len(), 3);
}

#[repr(align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line(u8);

#[test]
fn over_aligned_items_keep_their_alignment() {
    let mut thin: ThinSlice<Line> = (0..5).map(Line).collect();
    assert!(thin.insert(5, Line(5)).is_ok());
    for (i, line) in thin.iter().enumerate() {
        assert!((&raw const *line).addr().is_multiple_of(64));
        assert_eq!(usize::from(line.0), i);
    }
}

#[test]
fn the_items_change_in_place_through_it() {
    let mut thin = ThinSlice::from_vec(vec![3, 1, 2]);
    thin.set_tag(0x80);
    thin.sort_unstable();
    thin[0] = 7;
    assert_eq!((&*thin, thin.tag()), (&[7, 2, 3][..], 0x80));
}

#[test]
fn a_clone_is_its_own_block_with_the_same_tag() {
    let mut a = ThinSlice::from_vec(vec!["x".to_string()]);
    a.set_tag(0xFF);
    let mut b = a.clone();
    assert_eq!(a, b);
    b[0].push('y');
    assert_ne!(a, b);
    b[0].truncate(1);
    b.set_tag(0xFE);
    assert_ne!(a, b, "the tag takes part in equality");
}
