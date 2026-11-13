//! `tools::ThinSlice` is a `Vec` on the wire (RFC 0086 §6).

use tools::ThinSlice;
use wavedb_wire::{WaveWire, decode, encode};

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
    assert_eq!(encode(&thin).to_bytes(), encode(&rows).to_bytes());
    assert_eq!(
        decode(&encode(&rows).to_bytes()).value::<ThinSlice<Row>>(),
        Ok(thin)
    );
    let numbers: ThinSlice<u32> = ThinSlice::from_vec(vec![1, 2, 3]);
    assert_eq!(
        encode(&numbers).to_bytes(),
        encode(&vec![1u32, 2, 3]).to_bytes()
    );
    assert_eq!(
        encode(&ThinSlice::<u8>::from_vec(vec![])).to_bytes(),
        le32(0)
    );
    // And back through the view.
    let bytes = encode(&numbers).to_bytes();
    let view = decode(&bytes).view::<ThinSlice<u32>>().expect("view");
    assert_eq!(ThinSlice::<u32>::from_ref(view), numbers);
    // A field of one, in a struct.
    let h = Holder {
        a: 1,
        rows: ThinSlice::from_vec(rows),
    };
    assert_eq!(decode(&encode(&h).to_bytes()).value::<Holder>(), Ok(h));
}

#[derive(WaveWire, PartialEq, Debug)]
struct WithVec {
    tag: u8,
    ids: Vec<u32>,
    note: String,
}

#[derive(WaveWire, PartialEq, Debug)]
struct WithThin {
    tag: u8,
    ids: ThinSlice<u32>,
    note: String,
}

/// RFC 0092 section 4: a developer's type holds `Vec<T>` or `ThinSlice<T>`,
/// and both are the same bytes, read either way.
#[test]
fn a_struct_holds_a_vec_or_a_thin_slice_with_the_same_bytes() {
    let vec = WithVec {
        tag: 9,
        ids: vec![1, 2, 3],
        note: "n".into(),
    };
    let thin = WithThin {
        tag: 9,
        ids: ThinSlice::from_vec(vec![1, 2, 3]),
        note: "n".into(),
    };
    let bytes = encode(&vec).to_bytes();
    assert_eq!(bytes, encode(&thin).to_bytes());
    assert_eq!(decode(&bytes).value::<WithThin>(), Ok(thin));
    assert_eq!(decode(&bytes).value::<WithVec>(), Ok(vec));
    let view = decode(&bytes).view::<WithThin>().expect("view");
    assert_eq!(view.ids.len(), 3);
}
