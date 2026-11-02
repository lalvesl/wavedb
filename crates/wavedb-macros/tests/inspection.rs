//! A `#[wavedb]` type prints as JSON (RFC 0089): its fields, its generated
//! `PivotId` as the `LocalId` it wraps, and `Metadata` beside it.
//! Compiled only under `wavedb-wire/inspection`
//! (`if_inspection!` decides; the crate declares no feature).
wavedb_core::wire::if_inspection! {
use wavedb_core::LocalId;
use wavedb_core::metadata::{Metadata, Succession};
use wavedb_core::wire::serde_json::{self, json};
use wavedb_macros::wavedb;

#[wavedb(NonUnique)]
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Note {
    pub body: String,
    pub pinned: bool,
    pub tags: Vec<u8>,
}

#[test]
fn a_wavedb_record_is_an_object_of_its_fields() {
    let note = Note {
        body: "hi".into(),
        pinned: true,
        tags: vec![1, 2],
    };
    assert_eq!(
        serde_json::to_value(&note).unwrap(),
        json!({"body": "hi", "pinned": true, "tags": "0x0102"})
    );
}

#[test]
fn a_pivot_id_prints_as_the_local_id_it_wraps() {
    let local = LocalId::new(0xab, true, 5);
    let pivot = NotePivotId::new(local);
    assert_eq!(
        serde_json::to_value(pivot).unwrap(),
        serde_json::to_value(local).unwrap()
    );
    assert_eq!(
        serde_json::to_value(local).unwrap(),
        json!({"key": "0xab", "flag": 1, "salt": "0x5"})
    );
}

#[test]
fn metadata_rides_beside_the_record() {
    let meta = Metadata {
        succession: Succession::Next(3),
        ..Metadata::default()
    };
    let value = serde_json::to_value((&meta, Note::default())).unwrap();
    assert_eq!(value[0]["succession"], json!({"Next": 3}));
    assert_eq!(value[1]["body"], json!(""));
}
}
