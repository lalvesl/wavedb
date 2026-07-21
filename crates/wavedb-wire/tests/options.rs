//! `Option` of a type without heap bytes is fixed, of a niche is the number
//! alone (RFC 0086 §4).

use std::num::NonZeroU64;

use wavedb_wire::{Error, WaveWire, from_wire, to_wire, view_wire};

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

const fn le64(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

/// Whether `T` has heap bytes (the constant, read at run time).
const fn heap<T: WaveWire>() -> bool {
    T::HEAP
}

/// Whether `T` is a niche.
const fn niche<T: WaveWire>() -> bool {
    T::NICHE
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn an_option_has_heap_only_when_its_type_does() {
    assert!(!heap::<Option<u64>>());
    assert!(!heap::<Option<(u8, u16)>>());
    assert!(!heap::<Option<NonZeroU64>>());
    assert!(heap::<Option<String>>());
    assert!(heap::<Option<Vec<u8>>>());
}

#[test]
fn an_option_of_a_fixed_type_is_fixed() {
    assert_eq!(<Option<u64> as WaveWire>::STACK_SIZE, 9);
    assert_eq!(to_wire(&Some(5u64)), concat(&[&[1], &le64(5)]));
    assert_eq!(to_wire(&None::<u64>), [0; 9]);
    // In a list: fixed stride, no ends, no heap.
    let list = vec![Some(1u64), None, Some(3)];
    let bytes = to_wire(&list);
    assert_eq!(bytes.len(), 4 + 3 * 9);
    assert_eq!(&bytes[..4], le32(3));
    assert_eq!(from_wire::<Vec<Option<u64>>>(&bytes), Ok(list));
    let view = view_wire::<Vec<Option<u64>>>(&bytes).expect("view");
    assert_eq!(
        (view.get(0), view.get(1), view.get(2)),
        (Some(Some(1)), Some(None), Some(Some(3)))
    );
    // A struct of an option of a struct of numbers is fixed too.
    assert!(!heap::<Option<(u8, u16)>>());
    assert_eq!(<Option<(u8, u16)> as WaveWire>::STACK_SIZE, 4);
}

#[test]
fn an_option_of_a_type_with_heap_keeps_its_flag_and_its_heap() {
    assert_eq!(<Option<String> as WaveWire>::STACK_SIZE, 1);
    assert_eq!(to_wire(&None::<String>), [0]);
    assert_eq!(
        to_wire(&Some("hi".to_string())),
        concat(&[&[1], &le32(2), b"hi"])
    );
    let list = vec![Some("a".to_string()), None, Some(String::new())];
    assert_eq!(from_wire::<Vec<Option<String>>>(&to_wire(&list)), Ok(list));
}

#[test]
fn an_option_of_a_niche_is_the_number_and_none_is_zeros() {
    assert_eq!(<Option<NonZeroU64> as WaveWire>::STACK_SIZE, 8);
    assert!(!heap::<Option<NonZeroU64>>());
    assert_eq!(to_wire(&None::<NonZeroU64>), [0; 8]);
    let five = NonZeroU64::new(5);
    assert_eq!(to_wire(&five), le64(5));
    assert_eq!(from_wire::<Option<NonZeroU64>>(&[0; 8]), Ok(None));
    assert_eq!(from_wire::<Option<NonZeroU64>>(&le64(5)), Ok(five));
    let list = vec![five, None, NonZeroU64::new(u64::MAX)];
    let bytes = to_wire(&list);
    assert_eq!(bytes.len(), 4 + 24);
    assert_eq!(from_wire::<Vec<Option<NonZeroU64>>>(&bytes), Ok(list));
    assert!(niche::<NonZeroU64>());
    assert!(!niche::<u64>());
    assert!(!niche::<Option<NonZeroU64>>());
}

#[test]
fn a_zero_non_zero_alone_is_zero_fault() {
    assert_eq!(from_wire::<NonZeroU64>(&[0; 8]), Err(Error::Zero));
    assert_eq!(view_wire::<NonZeroU64>(&[0; 8]), Err(Error::Zero));
    assert_eq!(
        from_wire::<Vec<NonZeroU64>>(&concat(&[&le32(1), &[0; 8]])),
        Err(Error::Zero)
    );
    assert_eq!(
        from_wire::<NonZeroU64>(&le64(9)),
        Ok(NonZeroU64::new(9).expect("9"))
    );
}

#[test]
fn a_flag_that_is_neither_zero_nor_one_is_an_invalid_bool() {
    assert_eq!(from_wire::<Option<u8>>(&[2, 7]), Err(Error::InvalidBool(2)));
    assert_eq!(
        view_wire::<Option<String>>(&[9]),
        Err(Error::InvalidBool(9))
    );
}
