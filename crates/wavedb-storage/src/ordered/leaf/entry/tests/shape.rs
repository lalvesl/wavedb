//! Shapes and their size units.

use super::*;

#[test]
fn a_shape_with_zero_or_too_many_size_bits_is_refused() {
    assert!(Shape::new(0, 1, 1).is_none());
    assert!(Shape::new(17, 1, 1).is_none());
    assert!(Shape::new(1, 1, 1).is_some());
    assert!(Shape::new(16, 1, 1).is_some());
}

#[test]
fn a_shape_with_a_zero_factor_is_refused() {
    assert!(Shape::new(5, 0, 1).is_none());
    assert!(Shape::new(5, 1, 0).is_none());
    assert!(Shape::new(5, 255, 255).is_some());
}

#[test]
fn a_shape_keeps_what_it_was_given() {
    let s = Shape::new(7, 3, 9).unwrap();
    assert_eq!(
        (s.size_bits(), s.address_factor(), s.size_factor()),
        (7, 3, 9)
    );
}

#[test]
fn a_shape_round_trips_through_its_bytes() {
    for s in [Shape::DISK, Shape::REMOTE, Shape::new(16, 255, 3).unwrap()] {
        assert_eq!(Shape::from_bytes(s.to_bytes()), Some(s));
    }
    assert_eq!(Shape::DISK.to_bytes(), [5, 1, 1]);
}

#[test]
fn bytes_that_are_not_a_shape_are_refused() {
    assert!(Shape::from_bytes([0, 1, 1]).is_none());
    assert!(Shape::from_bytes([17, 1, 1]).is_none());
    assert!(Shape::from_bytes([5, 0, 1]).is_none());
    assert!(Shape::from_bytes([5, 1, 0]).is_none());
}

#[test]
fn a_size_unit_is_one_block_while_the_size_field_counts_the_page() {
    let s = Shape::DISK;
    assert_eq!(s.unit_for(0), 1);
    assert_eq!(s.unit_for(1), 1);
    assert_eq!(s.unit_for(32), 1);
}

#[test]
fn a_size_unit_grows_to_bring_a_larger_page_within_the_size_field() {
    let s = Shape::DISK;
    assert_eq!(s.unit_for(33), 2);
    assert_eq!(s.unit_for(64), 2);
    assert_eq!(s.unit_for(65), 3);
    assert_eq!(s.unit_for(32 * 255), 255);
    assert_eq!(Shape::REMOTE.unit_for(64), 1);
    assert_eq!(Shape::REMOTE.unit_for(65), 2);
}

#[test]
fn a_page_is_given_whole_size_units() {
    let s = Shape::DISK;
    assert_eq!(s.canonical(1), 1);
    assert_eq!(s.canonical(32), 32);
    assert_eq!(s.canonical(33), 34);
    assert_eq!(s.canonical(64), 64);
    assert_eq!(s.canonical(65), 66);
    assert_eq!(s.canonical(97), 100);
    for blocks in 1..2000 {
        let c = s.canonical(blocks);
        assert!(c >= blocks);
        assert_eq!(c % s.unit_for(blocks), 0);
        assert_eq!(s.canonical(c), c);
    }
}

#[test]
fn a_shape_sized_for_a_page_takes_its_unit_and_keeps_the_rest() {
    let s = Shape::new(5, 3, 1).unwrap().sized_for(100).unwrap();
    assert_eq!(s.size_factor(), 4);
    assert_eq!(s.size_bits(), 5);
    assert_eq!(s.address_factor(), 3);
    assert_eq!(Shape::DISK.sized_for(10), Some(Shape::DISK));
}

#[test]
fn a_page_needing_a_unit_past_a_byte_has_no_shape() {
    assert!(Shape::DISK.sized_for(32 * 255).is_some());
    assert!(Shape::DISK.sized_for(32 * 255 + 1).is_none());
}

#[test]
fn a_disk_group_reaches_65535_blocks_plain_and_4095_counted() {
    assert_eq!(Shape::DISK.window(Layout::PLAIN), (1 << 16) - 1);
    assert_eq!(Shape::DISK.window(Layout::COUNTED), (1 << 12) - 1);
    let s = Shape::new(5, 4, 1).unwrap();
    assert_eq!(s.window(Layout::PLAIN), ((1 << 16) - 1) * 4);
}
