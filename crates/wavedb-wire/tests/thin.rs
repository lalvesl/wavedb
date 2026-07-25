//! `tools::ThinSlice` is a `Vec` on the wire (RFC 0086 §6).

use tools::ThinSlice;
use wavedb_wire::{WaveWire, from_wire, to_wire, view_wire};

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Row {
    id: u64,
    name: String,
}

fn row(id: u64, name: &str) -> Row {
    Row {
        id,
        name: name.into(),
    }
}

#[derive(WaveWire, PartialEq, Debug)]
struct Holder {
    a: u8,
    rows: ThinSlice<Row>,
}

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

#[test]
fn a_thin_slice_is_a_vec_on_the_wire() {
    let rows = vec![row(1, "x"), row(2, "yz")];
    let thin: ThinSlice<Row> = ThinSlice::from_vec(rows.clone());
    assert_eq!(to_wire(&thin), to_wire(&rows));
    assert_eq!(from_wire::<ThinSlice<Row>>(&to_wire(&rows)), Ok(thin));
    let numbers: ThinSlice<u32> = ThinSlice::from_vec(vec![1, 2, 3]);
    assert_eq!(to_wire(&numbers), to_wire(&vec![1u32, 2, 3]));
    assert_eq!(to_wire(&ThinSlice::<u8>::from_vec(vec![])), le32(0));
    // And back through the view.
    let bytes = to_wire(&numbers);
    let view = view_wire::<ThinSlice<u32>>(&bytes).expect("view");
    assert_eq!(ThinSlice::<u32>::from_ref(view), numbers);
    // A field of one, in a struct.
    let h = Holder {
        a: 1,
        rows: ThinSlice::from_vec(rows),
    };
    assert_eq!(from_wire::<Holder>(&to_wire(&h)), Ok(h));
}
