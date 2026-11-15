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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Head {
    name: String,
    count: u16,
}

#[test]
fn the_head_lives_beside_the_items_and_changes_in_place() {
    let head = Head {
        name: "leaf".to_string(),
        count: 3,
    };
    let mut thin = ThinSlice::with_head(head.clone(), vec![1_u8, 2, 3]);
    assert_eq!(thin.head(), &head);
    thin.head_mut().count = 9;
    assert_eq!(thin.insert(0, 0), Ok(()));
    assert_eq!(thin.remove(3), Some(3));
    assert_eq!((thin.head().count, &*thin), (9, &[0, 1, 2][..]));
    let (back, items) = thin.into_parts();
    assert_eq!(
        (back.name.as_str(), back.count, items),
        ("leaf", 9, vec![0, 1, 2])
    );
}

#[test]
fn a_resize_cuts_or_fills_and_keeps_the_rest() {
    let mut thin: ThinSlice<u8, Head> = ThinSlice::with_head(
        Head {
            name: "h".to_string(),
            count: 1,
        },
        vec![1, 2, 3],
    );
    thin.set_tag(0xA5);
    for (len, want) in [
        (3, &[1, 2, 3][..]),
        (6, &[1, 2, 3, 7, 7, 7][..]),
        (2, &[1, 2][..]),
        (0, &[][..]),
        (1000, &[7; 1000][..]),
    ] {
        thin.resize(len, 7);
        assert_eq!(&*thin, want);
        assert_eq!(thin.tag(), 0xA5);
        assert_eq!(thin.head().name, "h");
    }
}

#[test]
fn a_resize_then_a_copy_within_is_an_insert_of_many() {
    let mut thin = ThinSlice::from_vec(vec![1_u8, 2, 5, 6]);
    thin.resize(6, 0);
    thin.copy_within(2..4, 4);
    thin[2..4].copy_from_slice(&[3, 4]);
    assert_eq!(&*thin, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn the_head_is_dropped_once_whichever_way_it_goes() {
    let count = Rc::new(Cell::new(0));
    drop(ThinSlice::with_head(
        Drops(Rc::clone(&count)),
        vec![Drops(Rc::clone(&count))],
    ));
    assert_eq!(count.get(), 2);

    let (head, items) =
        ThinSlice::with_head(Drops(Rc::clone(&count)), vec![1, 2]).into_parts();
    assert_eq!(count.get(), 2, "into_parts hands the head over");
    drop(head);
    assert_eq!((count.get(), items), (3, vec![1, 2]));

    let thin = ThinSlice::with_head(Drops(Rc::clone(&count)), vec![1_u8]);
    let items = thin.into_vec();
    assert_eq!(
        (count.get(), items),
        (4, vec![1]),
        "into_vec drops the head"
    );
}

#[test]
fn a_clone_copies_the_head_too() {
    let a = ThinSlice::with_head(
        Head {
            name: "a".to_string(),
            count: 1,
        },
        vec![1_u32],
    );
    let mut b = a.clone();
    assert_eq!(a, b);
    b.head_mut().count = 2;
    assert_ne!(a, b, "the head takes part in equality");
}

#[repr(align(64))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WideHead(u8);

#[test]
fn an_over_aligned_head_keeps_the_items_after_it() {
    let mut thin = ThinSlice::with_head(WideHead(1), vec![9_u8; 3]);
    thin.resize(70, 4);
    assert!((&raw const *thin.head()).addr().is_multiple_of(64));
    assert_eq!(
        (thin.head().0, thin[0], thin[69], thin.len()),
        (1, 9, 4, 70)
    );
}

#[test]
fn filled_and_from_slice_build_at_their_length() {
    for len in [0_usize, 1, 5, 4096] {
        let filled = ThinSlice::filled(len, 7u8);
        assert_eq!(&*filled, &vec![7u8; len][..]);
        let items: Vec<u32> = (0..len)
            .map(|i| u32::try_from(i).unwrap_or(0) ^ 5)
            .collect();
        let copy = ThinSlice::from_slice(&items);
        assert_eq!(&*copy, &items[..]);
        assert_eq!(copy.tag(), 0);
    }
}

#[test]
fn a_filled_slice_is_written_in_place_and_shrinks_exactly() {
    let mut thin = ThinSlice::filled(8, 0u8);
    thin[..4].copy_from_slice(&[1, 2, 3, 4]);
    thin.resize(4, 0);
    assert_eq!(&*thin, &[1, 2, 3, 4]);
}

#[test]
fn it_compares_to_vectors_slices_and_arrays() {
    let thin = ThinSlice::from_slice(&[1u8, 2, 3]);
    assert_eq!(thin, vec![1u8, 2, 3]);
    assert_eq!(thin, [1, 2, 3]);
    assert_eq!(thin, &[1, 2, 3]);
    assert_eq!(thin, [1u8, 2, 3][..]);
    assert_ne!(thin, [1, 2]);
    assert_eq!(AsRef::<[u8]>::as_ref(&thin), &[1, 2, 3]);
}
