//! How addresses, bytes and keys print (RFC 0089 §5).
//!
//! An address is `0x1a40`, no leading zeros. A key is whole, its parts
//! joined by `.`, each in hex without leading zeros: an anchor
//! `key.tenant.flag.salt`, a lane entry `pivot.decl.field.anchor` (the pivot
//! an `Id`, the anchor a `LocalId`: `key.flag.salt`), and a key that is
//! neither plain hex. In JSON a key is an object of its parts.

use wavedb_core::{Id, LocalId};

use crate::node::{Cell, Node};

/// A block address: `0x1a40`.
#[must_use]
pub fn addr(addr: u64) -> String {
    format!("{addr:#x}")
}

/// A number in hex without leading zeros: `0x2a`, `0x0` for zero.
#[must_use]
pub fn number(n: u128) -> String {
    format!("{n:#x}")
}

/// Bytes in hex, each two digits, no prefix: `00ff`. Empty is empty.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Bytes in hex with the `0x` prefix, as the wire's JSON prints them.
#[must_use]
pub fn hex_prefixed(bytes: &[u8]) -> String {
    format!("0x{}", hex(bytes))
}

/// A part of a key: hex digits without the prefix or leading zeros.
fn part(n: u128) -> String {
    format!("{n:x}")
}

/// The four parts of an `Id`: `key.tenant.flag.salt`.
fn id_text(id: Id) -> String {
    format!(
        "{}.{}.{}.{}",
        part(id.key().into()),
        part(id.tenant().get().into()),
        u8::from(id.flag()),
        part(id.salt().into())
    )
}

/// The three parts of a `LocalId`: `key.flag.salt`.
fn local_text(id: LocalId) -> String {
    format!(
        "{}.{}.{}",
        part(id.key().into()),
        u8::from(id.flag()),
        part(id.salt().into())
    )
}

fn id_node(id: Id) -> Node {
    Node::obj(vec![
        ("key", Node::str(number(id.key().into()))),
        ("tenant", Node::str(number(id.tenant().get().into()))),
        ("flag", Node::Num(id.flag().into())),
        ("salt", Node::str(number(id.salt().into()))),
    ])
}

fn local_node(id: LocalId) -> Node {
    Node::obj(vec![
        ("key", Node::str(number(id.key().into()))),
        ("flag", Node::Num(id.flag().into())),
        ("salt", Node::str(number(id.salt().into()))),
    ])
}

/// A stored key, parsed as far as its slot says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// The 16 bytes of an `Id`: a record at its anchor.
    Anchor(Id),
    /// A chain entry: `[pivot 16 B][decl u8][field][anchor 10 B]`.
    Lane {
        pivot: Id,
        decl: u8,
        field: Vec<u8>,
        anchor: LocalId,
    },
    /// Anything the tool cannot read as either.
    Raw(Vec<u8>),
}

/// An anchor's width, the pivot's, and a lane key's fixed ends.
const ID_BYTES: usize = 16;
const ANCHOR_BYTES: usize = 10;

impl Key {
    /// `bytes` as an anchor key.
    #[must_use]
    pub fn anchor(bytes: &[u8]) -> Self {
        <[u8; ID_BYTES]>::try_from(bytes).map_or_else(
            |_| Self::Raw(bytes.to_vec()),
            |b| Self::Anchor(Id::from_raw(u128::from_be_bytes(b))),
        )
    }

    /// `bytes` as a lane entry's key.
    #[must_use]
    pub fn lane(bytes: &[u8]) -> Self {
        let parsed = (|| {
            let pivot = bytes.get(..ID_BYTES)?;
            let decl = *bytes.get(ID_BYTES)?;
            let end = bytes.len().checked_sub(ANCHOR_BYTES)?;
            let field = bytes.get(ID_BYTES + 1..end)?;
            let tail = bytes.get(end..)?;
            let pivot =
                Id::from_raw(u128::from_be_bytes(pivot.try_into().ok()?));
            let key = u64::from_be_bytes(tail.get(..8)?.try_into().ok()?);
            let lower = u16::from_be_bytes(tail.get(8..)?.try_into().ok()?);
            Some(Self::Lane {
                pivot,
                decl,
                field: field.to_vec(),
                anchor: LocalId::new(key, lower >> 15 == 1, lower & 0x7fff),
            })
        })();
        parsed.unwrap_or_else(|| Self::Raw(bytes.to_vec()))
    }

    /// The key as the listing prints it: parts joined by `.`.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Anchor(id) => id_text(*id),
            Self::Lane {
                pivot,
                decl,
                field,
                anchor,
            } => format!(
                "{}.{}.{}.{}",
                id_text(*pivot),
                part((*decl).into()),
                hex(field),
                local_text(*anchor)
            ),
            Self::Raw(bytes) => hex(bytes),
        }
    }

    /// The key as JSON: an object of its parts, or its hex.
    #[must_use]
    pub fn node(&self) -> Node {
        match self {
            Self::Anchor(id) => id_node(*id),
            Self::Lane {
                pivot,
                decl,
                field,
                anchor,
            } => Node::obj(vec![
                ("pivot", id_node(*pivot)),
                ("decl", Node::Num((*decl).into())),
                ("field", Node::str(hex_prefixed(field))),
                ("anchor", local_node(*anchor)),
            ]),
            Self::Raw(bytes) => {
                Node::obj(vec![("raw", Node::str(hex_prefixed(bytes)))])
            }
        }
    }

    /// A listing cell holding the key.
    #[must_use]
    pub fn cell(&self) -> Cell {
        Cell::both(&self.text(), self.node())
    }
}

#[cfg(test)]
mod tests {
    use wavedb_core::{Id, LocalId, U48};

    use super::{Key, addr, hex};

    #[test]
    fn an_address_is_hex_without_leading_zeros() {
        assert_eq!(addr(0x1a40), "0x1a40");
        assert_eq!(addr(0), "0x0");
    }

    #[test]
    fn an_anchor_key_is_key_tenant_flag_salt_each_in_hex() {
        let id =
            Id::new(0x19a3_f2c8_1e0a_4400, U48::new(1).unwrap(), false, 0x2306);
        let key = Key::anchor(&id.raw().to_be_bytes());
        assert_eq!(key.text(), "19a3f2c81e0a4400.1.0.2306");
    }

    #[test]
    fn a_lane_key_is_pivot_decl_field_anchor() {
        let pivot = Id::new(7, U48::new(2).unwrap(), true, 5);
        let anchor = LocalId::new(0xab, false, 0x30);
        let mut bytes = pivot.raw().to_be_bytes().to_vec();
        bytes.push(3);
        bytes.extend_from_slice(&[0x01, 0xff]);
        bytes.extend_from_slice(&0xabu64.to_be_bytes());
        bytes.extend_from_slice(&0x0030u16.to_be_bytes());
        let key = Key::lane(&bytes);
        assert_eq!(key.text(), "7.2.1.5.3.01ff.ab.0.30");
        assert_eq!(
            key,
            Key::Lane {
                pivot,
                decl: 3,
                field: vec![1, 0xff],
                anchor
            }
        );
    }

    #[test]
    fn an_empty_field_leaves_two_dots_together() {
        let mut bytes = Id::from_raw(0).raw().to_be_bytes().to_vec();
        bytes.push(0);
        bytes.extend_from_slice(&[0; 10]);
        assert_eq!(Key::lane(&bytes).text(), "0.0.0.0.0..0.0.0");
    }

    #[test]
    fn a_key_the_tool_cannot_read_is_plain_hex() {
        assert_eq!(Key::anchor(&[1, 2, 3]).text(), "010203");
        assert_eq!(Key::lane(&[0; 20]).text(), hex(&[0; 20]));
    }

    #[test]
    fn in_json_a_key_is_an_object_of_its_parts() {
        let id = Id::new(0xab, U48::new(1).unwrap(), true, 2);
        let mut out = Vec::new();
        Key::anchor(&id.raw().to_be_bytes())
            .node()
            .write_line(&mut out)
            .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"key\":\"0xab\",\"tenant\":\"0x1\",\"flag\":1,\"salt\":\"0x2\"}\n"
        );
    }
}
