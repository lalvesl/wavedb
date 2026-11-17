//! JSON of the core's hand-printed wire types (RFC 0089), for the inspect
//! tool. Compiled only when `wavedb-wire`'s feature `inspection` is on, which
//! `wavedb_wire::if_inspection!` decides — this crate declares no feature of
//! its own for it.
//!
//! - [`Id`]: `{"key":"0x…","tenant":"0x…","flag":0,"salt":"0x…"}`, hex parts
//!   without leading zeros (`"0x0"` for zero), `flag` the bit as a number;
//! - [`LocalId`]: the same without `tenant` (a generated `{Name}PivotId`
//!   wraps one and prints as it does);
//! - [`U48`]: a number;
//! - [`Succession`]: serde's external tag, `{"CreatedAt": 5}` / `{"Next": 5}`.
//!
//! The derived types (`Metadata`, `Permission`, …) need nothing here.

wavedb_wire::if_inspection! {
    use wavedb_wire::serde::ser::SerializeStruct as _;
    use wavedb_wire::serde::Serializer;
    use wavedb_wire::{Inspect, Layout, Walk, hex_number, inspect_serialize};

    use crate::id::Id;
    use crate::local_id::LocalId;
    use crate::metadata::Succession;
    use crate::u48::U48;

    impl Inspect for Id {
        fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut st = s.serialize_struct("Id", 4)?;
            st.serialize_field("key", &hex_number(self.key().into()))?;
            st.serialize_field("tenant", &hex_number(self.tenant().get().into()))?;
            st.serialize_field("flag", &u8::from(self.flag()))?;
            st.serialize_field("salt", &hex_number(self.salt().into()))?;
            st.end()
        }
    }

    impl Inspect for LocalId {
        fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut st = s.serialize_struct("LocalId", 3)?;
            st.serialize_field("key", &hex_number(self.key().into()))?;
            st.serialize_field("flag", &u8::from(self.flag()))?;
            st.serialize_field("salt", &hex_number(self.salt().into()))?;
            st.end()
        }
    }

    impl Inspect for U48 {
        fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_u64(self.get())
        }
    }

    impl Inspect for Succession {
        fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            match self {
                Self::CreatedAt(t) => {
                    s.serialize_newtype_variant("Succession", 0, "CreatedAt", t)
                }
                Self::Next(t) => {
                    s.serialize_newtype_variant("Succession", 1, "Next", t)
                }
            }
        }
    }

    inspect_serialize!(Id, LocalId, U48, Succession);

    // The where of the hand `WaveWire` impls (RFC 0089 section 6): `Id` and
    // `LocalId` are derived (`no_inspect` leaves only their JSON to hand).
    impl Layout for U48 {
        fn layout(w: &mut Walk<'_, '_>) -> wavedb_wire::Result<()> {
            w.leaf::<Self>()
        }
    }

    // The tag, then the instant it names: nine bytes of stack, no heap.
    impl Layout for Succession {
        fn layout(w: &mut Walk<'_, '_>) -> wavedb_wire::Result<()> {
            let mut tag = 0;
            w.line(".tag", |w| {
                tag = w.stack.u8()?;
                Ok(())
            })?;
            let name = match tag {
                0 => ".CreatedAt",
                1 => ".Next",
                other => return Err(wavedb_wire::Error::InvalidTag(other)),
            };
            w.line(name, |w| w.stack.take_at(8).map(drop))
        }
    }

    #[cfg(test)]
    mod tests {
        use wavedb_wire::serde_json::{self, json};

        use crate::id::Id;
        use crate::local_id::LocalId;
        use crate::metadata::{Metadata, Succession};
        use crate::u48::U48;

        #[test]
        fn an_id_prints_as_its_parts_in_hex() {
            let id = Id::new(0xdead_beef, U48::new(0x0102_0304_0506).unwrap(), true, 0x2a);
            assert_eq!(
                serde_json::to_value(id).unwrap(),
                json!({"key": "0xdeadbeef", "tenant": "0x10203040506", "flag": 1, "salt": "0x2a"})
            );
            assert_eq!(
                serde_json::to_value(Id::default()).unwrap(),
                json!({"key": "0x0", "tenant": "0x0", "flag": 0, "salt": "0x0"})
            );
        }

        #[test]
        fn a_local_id_prints_as_an_id_without_its_tenant() {
            let id = LocalId::new(255, false, 3);
            assert_eq!(
                serde_json::to_value(id).unwrap(),
                json!({"key": "0xff", "flag": 0, "salt": "0x3"})
            );
        }

        #[test]
        fn a_u48_is_a_number() {
            let n = U48::new(1 << 40).unwrap();
            assert_eq!(serde_json::to_value(n).unwrap(), json!(1_u64 << 40));
        }

        #[test]
        fn metadata_prints_its_fields_and_the_chain() {
            let meta = Metadata {
                previous: Some(7),
                succession: Succession::CreatedAt(9),
                pivot_id: Some(LocalId::new(1, true, 2)),
                ..Metadata::default()
            };
            let value = serde_json::to_value(&meta).unwrap();
            assert_eq!(value["previous"], json!(7));
            assert_eq!(value["succession"], json!({"CreatedAt": 9}));
            assert_eq!(value["pivot_id"], json!({"key": "0x1", "flag": 1, "salt": "0x2"}));
            assert_eq!(
                serde_json::to_value(Succession::Next(4)).unwrap(),
                json!({"Next": 4})
            );
        }

        /// Every part reported, as `path stack heap`.
        #[derive(Default)]
        struct Rows(Vec<String>);

        impl wavedb_wire::Sink for Rows {
            fn part(&mut self, part: &wavedb_wire::Part<'_>) {
                let range = |s: Option<wavedb_wire::Span>| {
                    s.map_or_else(|| "-".into(), |s| format!("{}+{}", s.at, s.len))
                };
                self.0.push(format!(
                    "{} {} {}",
                    part.path,
                    range(part.stack),
                    range(part.heap)
                ));
            }
            fn fault(&mut self, _path: &str, _error: &wavedb_wire::Error) {}
        }

        fn layout_of<T: wavedb_wire::Layout>(value: &T) -> Vec<String> {
            let mut rows = Rows::default();
            let bytes = wavedb_wire::encode(value).to_bytes();
            wavedb_wire::walk::<T, _>(&bytes, 0, "v", None, &mut rows).unwrap();
            rows.0
        }

        #[test]
        fn an_id_is_one_part_and_a_local_id_its_key_and_lower_bits() {
            // `no_inspect` leaves the JSON to hand; the layout is derived.
            assert_eq!(layout_of(&Id::default()), ["v 0+16 -", "v.0 0+16 -"]);
            assert_eq!(
                layout_of(&LocalId::new(1, true, 2)),
                ["v 0+10 -", "v.key 0+8 -", "v.lower 8+2 -"]
            );
        }

        #[test]
        fn a_u48_is_six_bytes() {
            assert_eq!(layout_of(&U48::new(5).unwrap()), ["v 0+6 -"]);
        }

        #[test]
        fn a_succession_is_its_tag_then_the_instant_it_names() {
            assert_eq!(
                layout_of(&Succession::CreatedAt(1)),
                ["v 0+9 -", "v.tag 0+1 -", "v.CreatedAt 1+8 -"]
            );
            assert_eq!(
                layout_of(&Succession::Next(1)),
                ["v 0+9 -", "v.tag 0+1 -", "v.Next 1+8 -"]
            );
            let mut rows = Rows::default();
            let mut bytes = wavedb_wire::encode(&Succession::Next(1)).to_bytes().to_vec();
            bytes[0] = 5;
            let walked = wavedb_wire::walk::<Succession, _>(&bytes, 0, "v", None, &mut rows);
            assert_eq!(walked, Err(wavedb_wire::Error::InvalidTag(5)));
            assert_eq!(rows.0, ["v 0+1 -", "v.tag 0+1 -"]);
        }

        #[test]
        fn metadata_lays_out_its_fields_and_the_chain() {
            let meta = Metadata {
                previous: Some(7),
                succession: Succession::CreatedAt(9),
                pivot_id: Some(LocalId::new(1, true, 2)),
                ..Metadata::default()
            };
            let rows = layout_of(&meta);
            let has = |row: &str| rows.iter().any(|r| r == row);
            assert!(has("v.previous 0+1 27+8"), "{rows:?}");
            assert!(has("v.previous.some 27+8 -"), "{rows:?}");
            assert!(has("v.succession 1+9 -"), "{rows:?}");
            assert!(has("v.succession.tag 1+1 -"), "{rows:?}");
            assert!(has("v.succession.CreatedAt 2+8 -"), "{rows:?}");
            assert!(has("v.pivot_id.some.key 35+8 -"), "{rows:?}");
            assert!(has("v.permission 26+1 -"), "{rows:?}");
        }
    }
}
