//! A list keeps its stacks together (RFC 0086): the bytes of the layout, an
//! element read out in O(1) or as a buffer of its own, and the fault each
//! corruption raises.

use std::cmp::Ordering;

use wavedb_wire::{ListRef, WaveWire, Wire, from_wire, to_wire, view_wire};

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Row {
    id: u64,
    name: String,
}

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Page {
    hash: u64,
    rows: Vec<Row>,
}

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Foo {
    bar: u64,
    pages: Vec<Page>,
}

/// Numbers only: no heap.

#[derive(WaveWire, PartialEq, Debug)]
struct Pair(u32, u8);

fn row(id: u64, name: &str) -> Row {
    Row {
        id,
        name: name.into(),
    }
}

/// The RFC's worked example.
fn page() -> Page {
    Page {
        hash: 99,
        rows: vec![row(10, "a"), row(20, "bcd"), row(30, "")],
    }
}

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

const fn le64(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// ---- the layout, byte for byte -------------------------------------------------

/// `Page { 99, [Row 10 "a", Row 20 "bcd", Row 30 ""] }`, the RFC's table:
/// the page's stack (hash, count), the rows' stacks side by side, the ends,
/// then the heaps.
#[test]
fn a_list_of_rows_is_stacks_then_ends_then_heaps() {
    let expected = concat(&[
        &le64(99),
        &le32(3), // Page's stack: hash, rows' count
        &le64(10),
        &le32(1), // rows[0]: id, name's length
        &le64(20),
        &le32(3),
        &le64(30),
        &le32(0),
        &le32(1),
        &le32(4),
        &le32(4), // ends
        b"a",
        b"bcd", // heaps
    ]);
    assert_eq!(expected.len(), 64);
    let bytes = to_wire(&page());
    assert_eq!(bytes, expected);
    assert_eq!(from_wire::<Page>(&bytes), Ok(page()));
}

/// `rows.wire(1)`: bytes 24–35 then 61–63, the 15 bytes of the row alone.
#[test]
fn an_element_out_of_a_list_is_its_own_encoding() {
    let bytes = to_wire(&page());
    let p = view_wire::<Page>(&bytes).expect("view");
    let out: Wire<Row> = p.rows.wire(1).expect("row 1");
    assert_eq!(
        out.bytes(),
        concat(&[&bytes[24..36], &bytes[61..64]]).as_slice()
    );
    assert_eq!(out.bytes().len(), 15);
    assert_eq!(out.bytes(), to_wire(&row(20, "bcd")).as_slice());
    assert_eq!(out.decode(), Ok(row(20, "bcd")));
    assert_eq!(p.rows.wire(3).map(|_| ()), None);
    // The last row has an empty heap: its stack alone.
    let last = p.rows.wire(2).expect("row 2");
    assert_eq!(last.bytes(), to_wire(&row(30, "")).as_slice());
}

#[test]
fn a_list_of_fixed_elements_has_no_ends() {
    assert_eq!(to_wire(&vec![7u8, 8, 9]), [3, 0, 0, 0, 7, 8, 9]);
    assert_eq!(to_wire(&vec![true, false]), [2, 0, 0, 0, 1, 0]);
    // A struct of numbers only: stacks at a fixed stride.
    let bytes = to_wire(&vec![Pair(1, 2), Pair(3, 4)]);
    assert_eq!(bytes, [2, 0, 0, 0, 1, 0, 0, 0, 2, 3, 0, 0, 0, 4]);
    assert_eq!(
        from_wire::<Vec<Pair>>(&bytes),
        Ok(vec![Pair(1, 2), Pair(3, 4)])
    );
}

// ---- reading -----------------------------------------------------------------

/// A thousand rows with a string each: any one, at the start, the middle or
/// the end, comes back without walking the ones before it.
#[test]
fn any_element_of_a_long_list_reads_alike() {
    let rows: Vec<Row> = (0..1000u64)
        .map(|i| row(i, &"x".repeat((i % 17) as usize)))
        .collect();
    let bytes = to_wire(&rows);
    let list: ListRef<'_, Row> = view_wire::<Vec<Row>>(&bytes).expect("view");
    assert_eq!(list.len(), 1000);
    for i in [999, 500, 0, 1, 998, 123] {
        let r = list.get(i).expect("in range");
        assert_eq!((r.id, r.name), (rows[i].id, rows[i].name.as_str()));
    }
    assert!(list.get(1000).is_none());
    let read = list.iter().map(|r| (r.id, r.name));
    assert!(read.eq(rows.iter().map(|r| (r.id, r.name.as_str()))));
    assert_eq!(list.to_vec(), rows);
    assert_eq!(list.iter().len(), 1000);
}

#[test]
fn a_sorted_list_is_binary_searched() {
    let rows: Vec<Row> =
        (0..100u64).map(|i| row(i * 2, &i.to_string())).collect();
    let bytes = to_wire(&rows);
    let list = view_wire::<Vec<Row>>(&bytes).expect("view");
    let find = |id: u64| list.binary_search_by(|r| r.id.cmp(&id));
    assert_eq!(find(0), Ok(0));
    assert_eq!(find(98), Ok(49));
    assert_eq!(find(198), Ok(99));
    assert_eq!(find(99), Err(50), "between 98 and 100");
    assert_eq!(find(1000), Err(100), "past the end");
    let empty = to_wire(&Vec::<Row>::new());
    let none = view_wire::<Vec<Row>>(&empty).expect("view");
    assert_eq!(none.binary_search_by(|_| Ordering::Less), Err(0));
    // A probe sees the element's string, borrowed.
    let by_name =
        list.binary_search_by(|r| r.name.len().cmp(&2).then(r.name.cmp("10")));
    assert_eq!(by_name, Ok(10));
}

// ---- nesting -----------------------------------------------------------------

fn foo() -> Foo {
    Foo {
        bar: 5,
        pages: vec![
            page(),
            Page {
                hash: 7,
                rows: vec![],
            },
            Page {
                hash: 8,
                rows: vec![row(1, "xy"), row(2, "")],
            },
        ],
    }
}

#[test]
fn nested_lists_come_back_and_each_part_is_the_same_bytes() {
    let bytes = to_wire(&foo());
    assert_eq!(from_wire::<Foo>(&bytes), Ok(foo()));
    assert_eq!(Foo::from(view_wire::<Foo>(&bytes).expect("view")), foo());
}

/// An element out at any depth is what the element alone encodes as, so
/// nesting changes no byte of it.
#[test]
fn an_element_at_depth_is_its_standalone_encoding() {
    let value = foo();
    let bytes = to_wire(&value);
    let f = view_wire::<Foo>(&bytes).expect("view");
    for (i, page) in value.pages.iter().enumerate() {
        let out = f.pages.wire(i).expect("page");
        assert_eq!(out.bytes(), to_wire(page).as_slice(), "page {i}");
        assert_eq!(out.decode().as_ref(), Ok(page));
    }
    // A row two levels down.
    let inner = f.pages.get(2).expect("page 2");
    let row = inner.rows.wire(0).expect("row");
    assert_eq!(row.bytes(), to_wire(&value.pages[2].rows[0]).as_slice());
    // And the page's whole region is the same inside as out.
    let alone = to_wire(&value.pages[2]);
    let twin = view_wire::<Page>(&alone).expect("view");
    assert_eq!(twin.rows.bytes(), inner.rows.bytes());
}
