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

// Where each part of a body and of a pivot lies (RFC 0089 section 6).
#[derive(Default)]
struct Rows(Vec<String>);

impl wavedb_core::wire::Sink for Rows {
    fn part(&mut self, part: &wavedb_core::wire::Part<'_>) {
        let range = |s: Option<wavedb_core::wire::Span>| {
            s.map_or_else(|| "-".into(), |s| format!("{}+{}", s.at, s.len))
        };
        self.0.push(format!(
            "{} {} {}",
            part.path,
            range(part.stack),
            range(part.heap)
        ));
    }
    fn fault(&mut self, _path: &str, _error: &wavedb_core::wire::Error) {}
}

#[wavedb(Unique)]
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Unpivoted {
    pub n: u8,
}

#[test]
fn a_wavedb_body_lays_out_its_fields_from_where_it_starts_in_its_record() {
    use wavedb_core::inspect::write_layout_of;
    use wavedb_core::wire::encode;
    let place = Place { name: "ab".into(), city: "c".into(), rank: 3 };
    let mut rows = Rows::default();
    write_layout_of::<Place, _>(&encode(&place).to_bytes(), 20, "body", None, &mut rows)
        .unwrap();
    assert_eq!(
        rows.0,
        [
            "body 20+12 32+3",
            "body.name 20+4 32+2",
            "body.city 24+4 34+1",
            "body.rank 28+4 -",
        ]
    );
}

#[test]
fn a_pivot_lays_out_through_the_type_that_owns_it() {
    use wavedb_core::inspect::Described;
    use wavedb_core::wire::encode;
    let pivot = PlacePivot::default();
    let mut rows = Rows::default();
    Place::write_pivot_layout(&encode(&pivot).to_bytes(), 8, "body", None, &mut rows)
        .unwrap();
    assert!(rows.0[0].starts_with("body 8+"), "{:?}", rows.0);
    // A type without a pivot refuses.
    assert!(
        <Unpivoted as Described>::write_pivot_layout(&[], 0, "b", None, &mut Rows::default())
            .is_err()
    );
}
}
