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

// What the inspect tool reads off a type: its name and its declarations in
// order, and a body written as JSON straight to a writer.
#[wavedb(NonUnique)]
#[wavedb::pivot(city)]
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Place {
    #[wavedb::list]
    pub name: String,
    pub city: String,
    pub rank: u32,
}

#[test]
fn a_type_describes_its_declarations_in_order() {
    use wavedb_core::inspect::TypeInfo;
    let info = TypeInfo::of::<Place>();
    assert_eq!(info.name, "Place");
    assert_eq!(info.struct_hash, Place::STRUCT_HASH);
    assert!(info.pivot_hash.is_some());
    assert_eq!(info.lists, ["name"]);
    assert_eq!(info.pivots, ["city"]);
    assert!(info.fuzzy.is_empty());
    assert_eq!(TypeInfo::of::<Note>().lists.len(), 0);
}

#[test]
fn a_body_is_written_as_json_straight_to_a_writer() {
    use wavedb_core::inspect::{WriteError, write_json};
    use wavedb_core::wire::encode;
    let place = Place { name: "a".into(), city: "b".into(), rank: 3 };
    let mut out = Vec::new();
    write_json::<Place, _>(&encode(&place).to_bytes(), &mut out).unwrap();
    assert_eq!(out, br#"{"name":"a","city":"b","rank":3}"#);
    let refused = write_json::<Place, _>(&[1], &mut Vec::new());
    assert!(matches!(refused, Err(WriteError::Decode(_))));
}
}
