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
    use wavedb_wire::{Inspect, hex_number, inspect_serialize};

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
    }
}
