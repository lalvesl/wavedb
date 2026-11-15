//! A stored value, decoded as far as its slot says (RFC 0089 §5).
//!
//! - an **anchor** (or a **list entry**, the same behind a `u32` length): the
//!   record's envelope
//!   `[STRUCT_HASH][meta_len][Metadata][body]` — `struct_hash`, `metadata`
//!   and `body` (through the registry, straight to a buffer);
//! - a **pivot**: `[STRUCT_HASH][wire]` — `struct_hash` and `body`;
//! - an id-only chain's entry: nothing, `null`;
//! - a **delta** slot's `[tag][bytes]`: `{"op":"set","value":…}` or
//!   `{"op":"tombstone"}`.
//!
//! What fails to decode is its hex and an `error`, never a crash.

use serde_json::value::RawValue;
use wavedb_core::Metadata;
use wavedb_core::inspect::Registry;
use wavedb_core::wire::decode;

use crate::fmt::{Key, hex_prefixed};
use crate::node::Node;
use crate::slots::{Kind, Slot};

/// A value as printed, and why it is not decoded when it is not.
#[derive(Debug, Clone)]
pub struct Decoded {
    pub value: Node,
    pub error: Option<String>,
}

impl Decoded {
    const fn ok(value: Node) -> Self {
        Self { value, error: None }
    }

    fn failed(bytes: &[u8], error: impl Into<String>) -> Self {
        Self {
            value: Node::Str(hex_prefixed(bytes)),
            error: Some(error.into()),
        }
    }
}

/// The key of a record of `slot`, parsed as its slot says.
#[must_use]
pub fn key_of(slot: Option<&Slot>, key: &[u8]) -> Key {
    match slot.map(|s| s.kind) {
        Some(Kind::Anchors | Kind::Pivot) => Key::anchor(key),
        Some(_) => Key::lane(key),
        None => Key::Raw(key.to_vec()),
    }
}

/// The value of a record of `slot`.
#[must_use]
pub fn value_of<R: Registry>(
    registry: &R,
    slot: Option<&Slot>,
    bytes: &[u8],
) -> Decoded {
    let Some(slot) = slot else {
        return Decoded::failed(bytes, "the slot is not in the registry");
    };
    if !slot.delta {
        return plain(registry, slot.kind, bytes);
    }
    match bytes.split_first() {
        Some((0, [])) => {
            Decoded::ok(Node::obj(vec![("op", Node::str("tombstone"))]))
        }
        Some((1, rest)) => {
            let inner = plain(registry, slot.kind, rest);
            Decoded {
                value: Node::obj(vec![
                    ("op", Node::str("set")),
                    ("value", inner.value),
                ]),
                error: inner.error,
            }
        }
        _ => Decoded::failed(bytes, "a delta is [tag][bytes], tag 0 or 1"),
    }
}

fn plain<R: Registry>(registry: &R, kind: Kind, bytes: &[u8]) -> Decoded {
    match kind {
        Kind::Anchors => record(registry, bytes),
        Kind::List => listed(registry, bytes),
        Kind::Pivot => pivot(registry, bytes),
        Kind::Recency | Kind::Removals | Kind::Secondary | Kind::Fuzzy => {
            if bytes.is_empty() {
                Decoded::ok(Node::Null)
            } else {
                Decoded::failed(bytes, "an id-only chain holds no value")
            }
        }
    }
}

/// The 8-byte `STRUCT_HASH` head and what follows it.
fn head(bytes: &[u8]) -> Result<(u64, &[u8]), String> {
    let (head, rest) = bytes
        .split_first_chunk::<8>()
        .ok_or("shorter than a STRUCT_HASH head")?;
    Ok((u64::from_le_bytes(*head), rest))
}

/// The registry's JSON of a body, as a node.
fn body<R: Registry>(
    registry: &R,
    hash: u64,
    bytes: &[u8],
) -> Result<Node, String> {
    let mut out = Vec::new();
    registry
        .write_body(hash, bytes, &mut out)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8(out).map_err(|e| e.to_string())?;
    RawValue::from_string(text)
        .map(Node::Raw)
        .map_err(|e| e.to_string())
}

fn hash_node(hash: u64) -> Node {
    Node::str(crate::fmt::addr(hash))
}

fn pivot<R: Registry>(registry: &R, bytes: &[u8]) -> Decoded {
    let run = || {
        let (hash, rest) = head(bytes)?;
        let body = body(registry, hash, rest)?;
        Ok::<_, String>(Node::obj(vec![
            ("struct_hash", hash_node(hash)),
            ("body", body),
        ]))
    };
    run().map_or_else(|e| Decoded::failed(bytes, e), Decoded::ok)
}

/// A list entry: the record's envelope as a wire `Vec<u8>`, `[len u32][envelope]`.
fn listed<R: Registry>(registry: &R, bytes: &[u8]) -> Decoded {
    let inner = bytes.split_first_chunk::<4>().and_then(|(len, rest)| {
        (u32::from_le_bytes(*len) as usize == rest.len()).then_some(rest)
    });
    inner.map_or_else(
        || Decoded::failed(bytes, "a list entry is [len][record envelope]"),
        |rest| record(registry, rest),
    )
}

fn record<R: Registry>(registry: &R, bytes: &[u8]) -> Decoded {
    let run = || {
        let (hash, rest) = head(bytes)?;
        let (len, rest) = rest
            .split_first_chunk::<4>()
            .ok_or("no metadata length after the head")?;
        let len = u32::from_le_bytes(*len) as usize;
        let (meta, rest) = rest
            .split_at_checked(len)
            .ok_or("the metadata runs past the value")?;
        let meta: Metadata = decode(meta).value().map_err(|e| e.to_string())?;
        let meta = serde_json::value::to_raw_value(&meta)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(Node::obj(vec![
            ("struct_hash", hash_node(hash)),
            ("metadata", Node::Raw(meta)),
            ("body", body(registry, hash, rest)?),
        ]))
    };
    run().map_or_else(|e| Decoded::failed(bytes, e), Decoded::ok)
}
