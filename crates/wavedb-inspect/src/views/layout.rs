//! `layout ADDR`: where each part of a record lies in its bytes (RFC 0089
//! §6), one line a part.
//!
//! The page is read as `page` reads it. A record's value is its stored
//! envelope, walked here part by part (the head, the metadata's length, a
//! list entry's length, a delta's tag), then the registry walks the body
//! and `Metadata` walks itself; every offset is from the start of the
//! record's value, so one record is one frame.

use wavedb_core::Metadata;
use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::SectionView;
use wavedb_wire::{Part, Sink, Span, walk};

use super::Output;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::node::{Cell, Node, Table};
use crate::parse::Elements;
use crate::slots::{Kind, Slot};

const COLUMNS: &[&str] = &[
    "slot",
    "record",
    "path",
    "stack_at",
    "stack_len",
    "heap_at",
    "heap_len",
];

fn range(span: Option<Span>) -> [Cell; 2] {
    span.map_or_else(
        || [Cell::none(), Cell::none()],
        |s| [Cell::count(s.at), Cell::count(s.len)],
    )
}

/// The rows of one record, as the walks report them.
struct Rows<'a> {
    slot: &'a str,
    record: Cell,
    lines: Vec<Vec<Cell>>,
    /// A walk reported its fault through the sink already.
    faulted: bool,
}

impl<'a> Rows<'a> {
    const fn new(slot: &'a str, record: Cell) -> Self {
        Self {
            slot,
            record,
            lines: Vec::new(),
            faulted: false,
        }
    }

    fn push(
        &mut self,
        path: Cell,
        stack: Option<Span>,
        heap: Option<Span>,
        error: Cell,
    ) {
        let [stack_at, stack_len] = range(stack);
        let [heap_at, heap_len] = range(heap);
        self.lines.push(vec![
            Cell::text(self.slot),
            self.record.clone(),
            path,
            stack_at,
            stack_len,
            heap_at,
            heap_len,
            error,
        ]);
    }

    /// A part made of stack bytes the tool read itself (a head, a length).
    fn head(&mut self, path: &str, at: usize, len: usize) {
        self.push(Cell::text(path), Some(Span { at, len }), None, Cell::none());
    }

    /// The record ends here: `path` did not decode, for `why`.
    fn error(&mut self, path: &str, why: &str) {
        let text = format!("{path} error: {why}");
        let path = Cell::both(&text, Node::str(path));
        self.push(path, None, None, Cell::text(why));
    }
}

impl Sink for Rows<'_> {
    fn part(&mut self, part: &Part<'_>) {
        self.push(Cell::text(part.path), part.stack, part.heap, Cell::none());
    }

    fn fault(&mut self, path: &str, error: &wavedb_wire::Error) {
        self.faulted = true;
        self.error(path, &error.to_string());
    }
}

/// What a walk of `path` answered when it was not the sink that told.
fn settle(rows: &mut Rows<'_>, path: &str, result: Result<(), String>) {
    if let Err(why) = result
        && !rows.faulted
    {
        rows.error(path, &why);
    }
    rows.faulted = false;
}

struct Walker<'a, R: Registry> {
    registry: &'a R,
    limit: Option<usize>,
}

impl<R: Registry> Walker<'_, R> {
    /// The whole value of a record of `slot`, `at` bytes into its frame.
    fn value(&self, slot: &Slot, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        if !slot.delta {
            return self.plain(slot.kind, bytes, at, rows);
        }
        match bytes.split_first() {
            Some((0, [])) => rows.head("op", at, 1),
            Some((1, rest)) => {
                rows.head("op", at, 1);
                self.plain(slot.kind, rest, at + 1, rows);
            }
            Some(_) => {
                rows.head("op", at, 1);
                rows.error("op", "a delta is [tag][bytes], tag 0 or 1");
            }
            None => rows.error("op", "a delta is [tag][bytes], tag 0 or 1"),
        }
    }

    fn plain(&self, kind: Kind, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        match kind {
            Kind::Anchors => self.record(bytes, at, rows),
            Kind::List => self.listed(bytes, at, rows),
            Kind::Pivot => self.pivot(bytes, at, rows),
            Kind::Recency | Kind::Removals | Kind::Secondary | Kind::Fuzzy => {
                if !bytes.is_empty() {
                    rows.error("value", "an id-only chain holds no value");
                }
            }
        }
    }

    /// `[STRUCT_HASH][wire]`.
    fn pivot(&self, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        let Some((hash, rest)) = head(bytes) else {
            return rows
                .error("struct_hash", "shorter than a STRUCT_HASH head");
        };
        rows.head("struct_hash", at, 8);
        self.body(hash, rest, at + 8, rows);
    }

    /// A list entry, `[len u32][envelope]`.
    fn listed(&self, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        let inner = bytes.split_first_chunk::<4>().and_then(|(len, rest)| {
            (u32::from_le_bytes(*len) as usize == rest.len()).then_some(rest)
        });
        let Some(rest) = inner else {
            return rows.error("len", "a list entry is [len][record envelope]");
        };
        rows.head("len", at, 4);
        self.record(rest, at + 4, rows);
    }

    /// `[STRUCT_HASH][meta_len][Metadata][body]`.
    fn record(&self, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        let Some((hash, rest)) = head(bytes) else {
            return rows
                .error("struct_hash", "shorter than a STRUCT_HASH head");
        };
        rows.head("struct_hash", at, 8);
        let Some((len, rest)) = rest.split_first_chunk::<4>() else {
            return rows.error("meta_len", "no metadata length after the head");
        };
        rows.head("meta_len", at + 8, 4);
        let len = u32::from_le_bytes(*len) as usize;
        let Some((meta, rest)) = rest.split_at_checked(len) else {
            return rows.error("metadata", "the metadata runs past the value");
        };
        let walked =
            walk::<Metadata, _>(meta, at + 12, "metadata", self.limit, rows)
                .map_err(|e| e.to_string());
        settle(rows, "metadata", walked);
        self.body(hash, rest, at + 12 + len, rows);
    }

    fn body(&self, hash: u64, bytes: &[u8], at: usize, rows: &mut Rows<'_>) {
        let walked = self
            .registry
            .write_layout(hash, bytes, at, "body", self.limit, rows)
            .map_err(|e| e.to_string());
        settle(rows, "body", walked);
    }
}

/// The 8-byte `STRUCT_HASH` head and what follows it.
fn head(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (head, rest) = bytes.split_first_chunk::<8>()?;
    Some((u64::from_le_bytes(*head), rest))
}

/// The rows of every record of a section `record` keeps.
fn section<R: Registry>(
    ctx: &Ctx<'_, R>,
    walker: &Walker<'_, R>,
    s: &SectionView,
    record: Option<u64>,
    table: &mut Table,
) -> usize {
    let Some(hash) = s.slot else {
        return 0;
    };
    let label = ctx.slots.label(hash);
    let slot = ctx.slots.get(hash);
    let mut found = 0;
    for r in &s.records {
        if record.is_some_and(|at| at != r.at as u64) {
            continue;
        }
        found += 1;
        let mut rows = Rows::new(&label, Cell::count(r.at));
        match slot {
            Some(slot) => walker.value(slot, &r.value, 0, &mut rows),
            None => rows.error("value", "the slot is not in the registry"),
        }
        for row in rows.lines {
            table.push(row);
        }
    }
    found
}

/// Where each part of every record of the page at `at` lies (or of the one
/// at `record`).
///
/// # Errors
/// The page cannot be read, several shards are in scope, or `record` names
/// no record of it.
pub fn view<R: Registry>(
    ctx: &Ctx<'_, R>,
    at: u64,
    blocks: Option<u64>,
    record: Option<u64>,
    elements: Elements,
) -> Result<Output, Error> {
    let shard = ctx.one_shard()?;
    let page = shard.page(at, blocks)?;
    let walker = Walker {
        registry: ctx.registry,
        limit: elements.0,
    };
    let mut table = Table::new(COLUMNS).with_json_only(&["error"]);
    let found: usize = page
        .sections
        .iter()
        .map(|s| section(ctx, &walker, s, record, &mut table))
        .sum();
    if let (Some(at), 0) = (record, found) {
        return Err(Error::Usage(format!(
            "no record at {at} in the page (the `at` of `page`'s records)"
        )));
    }
    Ok(Output::Table(table))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use wavedb_core::index::Lane;
    use wavedb_core::inspect::{TypeInfo, WriteError};
    use wavedb_storage::struct_storage::delta_hash;
    use wavedb_wire::{WaveWire, encode};

    use super::*;
    use crate::slots::Slots;

    const THING: u64 = 0x10;
    const PIVOT: u64 = 0x20;

    #[derive(WaveWire)]
    struct Body {
        name: String,
        n: u32,
    }

    struct Fake;

    impl Registry for Fake {
        fn types(&self) -> Vec<TypeInfo> {
            vec![TypeInfo {
                name: "Thing",
                struct_hash: THING,
                pivot_hash: Some(PIVOT),
                lists: &["name"],
                pivots: &[],
                fuzzy: &[],
            }]
        }

        fn write_body<W: Write>(
            &self,
            _: u64,
            _: &[u8],
            _: &mut W,
        ) -> Result<(), WriteError> {
            Err(WriteError::Decode("not needed".into()))
        }

        fn write_layout<S: Sink>(
            &self,
            hash: u64,
            body: &[u8],
            at: usize,
            root: &str,
            limit: Option<usize>,
            sink: &mut S,
        ) -> Result<(), WriteError> {
            if hash != THING && hash != PIVOT {
                return Err(WriteError::Decode(format!("{hash:#x} unlisted")));
            }
            walk::<Body, S>(body, at, root, limit, sink)
                .map_err(|e| WriteError::Decode(e.to_string()))
        }
    }

    fn body() -> Vec<u8> {
        let body = Body {
            name: "ab".into(),
            n: 7,
        };
        encode(&body).to_bytes().to_vec()
    }

    fn metadata() -> Vec<u8> {
        encode(&Metadata::default()).to_bytes().to_vec()
    }

    fn anchor() -> Vec<u8> {
        let meta = metadata();
        let mut bytes = THING.to_le_bytes().to_vec();
        bytes.extend(u32::try_from(meta.len()).unwrap().to_le_bytes());
        bytes.extend(meta);
        bytes.extend(body());
        bytes
    }

    /// The rows a value of `slot_hash` gives, as `path stack heap`.
    fn rows_of(slot_hash: u64, bytes: &[u8]) -> Vec<String> {
        let slots = Slots::new(&Fake);
        let slot = slots.get(slot_hash).expect("slot");
        let walker = Walker {
            registry: &Fake,
            limit: Some(16),
        };
        let mut rows = Rows::new("S", Cell::count(0));
        walker.value(slot, bytes, 0, &mut rows);
        rows.lines
            .iter()
            .map(|row| {
                let t = |i: usize| row[i].text.as_str();
                format!("{} {}+{} {}+{}", t(2), t(3), t(4), t(5), t(6))
            })
            .collect()
    }

    #[test]
    fn an_anchor_is_its_head_its_metadata_and_its_body() {
        let rows = rows_of(THING, &anchor());
        let meta = metadata().len();
        assert_eq!(rows[0], "struct_hash 0+8 -+-");
        assert_eq!(rows[1], "meta_len 8+4 -+-");
        assert!(rows[2].starts_with("metadata 12+"), "{rows:?}");
        assert!(rows.iter().any(|r| r.starts_with("metadata.succession ")));
        let at = 12 + meta;
        let heap = at + 8;
        let n = at + 4;
        assert!(rows.contains(&format!("body {at}+8 {heap}+2")), "{rows:?}");
        assert!(
            rows.contains(&format!("body.name {at}+4 {heap}+2")),
            "{rows:?}"
        );
        assert!(rows.contains(&format!("body.n {n}+4 -+-")), "{rows:?}");
    }

    #[test]
    fn a_list_entry_has_its_length_first_and_every_offset_moves_by_it() {
        let inner = anchor();
        let mut bytes =
            u32::try_from(inner.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend(&inner);
        let rows = rows_of(Lane::Records.hash(THING), &bytes);
        assert_eq!(rows[0], "len 0+4 -+-");
        assert_eq!(rows[1], "struct_hash 4+8 -+-");
        assert_eq!(rows[2], "meta_len 12+4 -+-");
        // The same record's rows, each four bytes on.
        let plain = rows_of(THING, &inner);
        let meta = metadata().len();
        let n = 12 + meta + 4;
        assert!(plain.contains(&format!("body.n {n}+4 -+-")));
        assert!(rows.contains(&format!("body.n {}+4 -+-", n + 4)));
    }

    #[test]
    fn a_pivot_is_its_head_then_its_body() {
        let mut bytes = PIVOT.to_le_bytes().to_vec();
        bytes.extend(body());
        assert_eq!(
            rows_of(PIVOT, &bytes),
            [
                "struct_hash 0+8 -+-",
                "body 8+8 16+2",
                "body.name 8+4 16+2",
                "body.n 12+4 -+-",
            ]
        );
    }

    #[test]
    fn a_delta_set_is_its_tag_then_its_value_and_a_tombstone_only_the_tag() {
        let mut set = vec![1u8];
        set.extend(anchor());
        let rows = rows_of(delta_hash(THING), &set);
        assert_eq!(rows[0], "op 0+1 -+-");
        assert_eq!(rows[1], "struct_hash 1+8 -+-");
        assert_eq!(rows_of(delta_hash(THING), &[0]), ["op 0+1 -+-"]);
        // A delta of an id-only lane carries no value to walk.
        assert_eq!(
            rows_of(delta_hash(Lane::Recency.hash(THING)), &[1]),
            ["op 0+1 -+-"]
        );
    }

    #[test]
    fn an_id_only_entry_has_no_line() {
        assert_eq!(rows_of(Lane::Recency.hash(THING), &[]).len(), 0);
    }

    #[test]
    fn a_value_that_does_not_decode_ends_its_lines_with_an_error() {
        let mut bytes = anchor();
        bytes.truncate(bytes.len() - 1);
        let rows = rows_of(THING, &bytes);
        let last = rows.last().expect("rows");
        assert!(last.starts_with("body.name error: "), "{rows:?}");
        let mut pivot = PIVOT.to_le_bytes().to_vec();
        pivot.extend([1, 2]);
        let rows = rows_of(PIVOT, &pivot);
        assert!(rows.last().unwrap().starts_with("body error: "), "{rows:?}");
        let rows = rows_of(THING, &[1, 2, 3]);
        assert!(rows[0].starts_with("struct_hash error: "), "{rows:?}");
    }
}
