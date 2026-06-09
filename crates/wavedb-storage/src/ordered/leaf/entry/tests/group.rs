//! Groups: encoding pages, holes and refusals.

use super::*;

#[test]
fn a_group_round_trips_through_its_ten_bytes() {
    let shapes = [
        Shape::DISK,
        Shape::REMOTE,
        Shape::new(16, 255, 200).unwrap(),
    ];
    for shape in shapes {
        for base_block in [0, 1, 4096, (1 << 43) - 1] {
            for first in [0, 1, 300, u16::MAX] {
                let g = Group {
                    first,
                    base_block,
                    shape,
                };
                let mut out = [0xEEu8; GROUP_BYTES + 2];
                g.write(&mut out);
                assert_eq!(out[GROUP_BYTES..], [0xEE, 0xEE]);
                assert_eq!(Group::read(&out), g);
            }
        }
    }
}

#[test]
fn a_base_holds_below_two_to_the_forty_third() {
    assert!(Group::holds_base(0));
    assert!(Group::holds_base((1 << 43) - 1));
    assert!(!Group::holds_base(1 << 43));
    assert!(!Group::holds_base(u64::MAX));
}

#[test]
fn a_page_in_reach_round_trips_through_encode_and_decode() {
    for layout in LAYOUTS {
        let g = group(5000, Shape::DISK);
        for (address, blocks) in [(5000, 1), (5123, 7), (5000, 32), (9000, 32)]
        {
            let field = g.encode(layout, address, blocks).unwrap();
            assert_eq!(g.decode(layout, field), Some((address, blocks)));
        }
    }
}

#[test]
fn a_page_round_trips_through_a_group_of_larger_units() {
    for layout in LAYOUTS {
        let shape = Shape::new(5, 4, 3).unwrap();
        let g = group(1000, shape);
        let field = g.encode(layout, 1040, 27).unwrap();
        assert_eq!(g.decode(layout, field), Some((1040, 27)));
        let field = g.encode(layout, 1000, 96).unwrap();
        assert_eq!(g.decode(layout, field), Some((1000, 96)));
    }
}

#[test]
fn a_page_below_the_base_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 99, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 0, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 100, 1).is_some());
}

#[test]
fn a_page_off_the_address_factor_is_refused() {
    let g = group(100, Shape::new(5, 4, 1).unwrap());
    assert!(g.encode(Layout::PLAIN, 102, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 104, 1).is_some());
}

#[test]
fn a_page_of_blocks_that_are_not_whole_size_units_is_refused() {
    let g = group(100, Shape::new(5, 1, 2).unwrap());
    assert!(g.encode(Layout::PLAIN, 100, 3).is_none());
    assert!(g.encode(Layout::PLAIN, 100, 4).is_some());
}

#[test]
fn a_page_of_no_blocks_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 100, 0).is_none());
}

#[test]
fn a_page_at_the_hole_marker_unit_is_refused() {
    for layout in LAYOUTS {
        let g = group(100, Shape::DISK);
        let marker = Shape::DISK.window(layout);
        assert!(g.encode(layout, 100 + marker, 1).is_none());
        assert!(g.encode(layout, 100 + marker + 50, 1).is_none());
        let field = g.encode(layout, 100 + marker - 1, 1).unwrap();
        assert_eq!(g.decode(layout, field), Some((100 + marker - 1, 1)));
    }
}

#[test]
fn a_page_of_more_size_units_than_the_size_field_counts_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 100, 32).is_some());
    assert!(g.encode(Layout::PLAIN, 100, 33).is_none());
    let g = group(100, Shape::new(5, 1, 2).unwrap());
    assert!(g.encode(Layout::PLAIN, 100, 64).is_some());
    assert!(g.encode(Layout::PLAIN, 100, 66).is_none());
}

#[test]
fn a_hole_decodes_to_no_page() {
    for layout in LAYOUTS {
        for shape in [Shape::DISK, Shape::REMOTE, Shape::new(8, 2, 3).unwrap()]
        {
            let g = group(77, shape);
            assert_eq!(g.decode(layout, g.hole(layout)), None);
            assert!(g.hole(layout) < 1 << layout.field_bits());
        }
    }
}

#[test]
fn a_hole_fits_the_field_of_its_layout() {
    for layout in LAYOUTS {
        let g = group(0, Shape::DISK);
        let word = layout.with_field(layout.word(3, 1, 0, 0), g.hole(layout));
        assert_eq!(layout.field(word), g.hole(layout));
        assert_eq!(g.decode(layout, layout.field(word)), None);
    }
}

#[test]
fn a_stand_in_is_always_encodable() {
    let shapes = [
        Shape::DISK,
        Shape::REMOTE,
        Shape::new(5, 3, 7).unwrap(),
        Shape::new(16, 255, 255).unwrap(),
        Shape::new(1, 1, 1).unwrap(),
    ];
    for layout in LAYOUTS {
        for shape in shapes {
            for base_block in [0, 1, 123_456, (1 << 43) - 1] {
                let g = group(base_block, shape);
                let (address, blocks) = g.stand_in();
                assert_eq!(blocks, u64::from(shape.size_factor()));
                let field = g.encode(layout, address, blocks).unwrap();
                assert_eq!(g.decode(layout, field), Some((address, blocks)));
            }
        }
    }
}
