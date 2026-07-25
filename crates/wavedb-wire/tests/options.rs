//! An `Option` is a flag byte in the stack and, when `Some`, the value's
//! whole encoding in the heap, whatever the value is; and the `NonZero`
//! numbers are plain fixed-width types.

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

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn an_option_has_heap_whatever_its_type_is() {
    assert!(heap::<Option<u64>>());
    assert!(heap::<Option<(u8, u16)>>());
    assert!(heap::<Option<NonZeroU64>>());
    assert!(heap::<Option<String>>());
    assert!(heap::<Option<Vec<u8>>>());
    assert_eq!(<Option<u64> as WaveWire>::STACK_SIZE, 1);
    assert_eq!(<Option<String> as WaveWire>::STACK_SIZE, 1);
}

#[test]
fn an_option_is_a_flag_and_the_values_encoding_in_the_heap() {
    assert_eq!(to_wire(&None::<u64>), [0]);
    assert_eq!(to_wire(&Some(5u64)), concat(&[&[1], &le64(5)]));
    assert_eq!(
        to_wire(&Some("hi".to_string())),
        concat(&[&[1], &le32(2), b"hi"])
    );
    assert_eq!(to_wire(&None::<String>), [0]);
}

/// A list of options keeps an ends column, and reads any element in O(1).
#[test]
fn a_list_of_options_has_ends_and_reads_by_index() {
    let list = vec![Some(1u64), None, Some(3)];
    let bytes = to_wire(&list);
    assert_eq!(
        bytes,
        concat(&[
            &le32(3),
            &[1, 0, 1], // the flags, side by side
            &le32(8),
            &le32(8),
            &le32(16), // the ends
            &le64(1),
            &le64(3), // the heaps
        ])
    );
    assert_eq!(from_wire::<Vec<Option<u64>>>(&bytes), Ok(list));
    let view = view_wire::<Vec<Option<u64>>>(&bytes).expect("view");
    assert_eq!(
        (view.get(2), view.get(1), view.get(0)),
        (Some(Some(3)), Some(None), Some(Some(1)))
    );
    let strings = vec![Some("a".to_string()), None, Some(String::new())];
    assert_eq!(
        from_wire::<Vec<Option<String>>>(&to_wire(&strings)),
        Ok(strings)
    );
}

#[test]
fn an_option_of_a_non_zero_follows_the_general_rule() {
    let five = NonZeroU64::new(5);
    assert_eq!(to_wire(&five), concat(&[&[1], &le64(5)]));
    assert_eq!(to_wire(&None::<NonZeroU64>), [0]);
    assert_eq!(from_wire::<Option<NonZeroU64>>(&[0]), Ok(None));
    assert_eq!(
        from_wire::<Option<NonZeroU64>>(&concat(&[&[1], &le64(5)])),
        Ok(five)
    );
    // A zero under a `Some` flag is the number's fault.
    assert_eq!(
        from_wire::<Option<NonZeroU64>>(&concat(&[&[1], &[0; 8]])),
        Err(Error::Zero)
    );
}

#[test]
fn a_non_zero_is_a_fixed_width_number() {
    assert!(!heap::<NonZeroU64>());
    assert_eq!(<NonZeroU64 as WaveWire>::STACK_SIZE, 8);
    assert_eq!(to_wire(&NonZeroU64::new(9)), concat(&[&[1], &le64(9)]));
    let nine = NonZeroU64::new(9).expect("9");
    assert_eq!(to_wire(&nine), le64(9));
    assert_eq!(from_wire::<NonZeroU64>(&le64(9)), Ok(nine));
}

#[test]
fn a_zero_non_zero_is_zero_fault() {
    assert_eq!(from_wire::<NonZeroU64>(&[0; 8]), Err(Error::Zero));
    assert_eq!(view_wire::<NonZeroU64>(&[0; 8]), Err(Error::Zero));
    assert_eq!(
        from_wire::<Vec<NonZeroU64>>(&concat(&[&le32(1), &[0; 8]])),
        Err(Error::Zero)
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
