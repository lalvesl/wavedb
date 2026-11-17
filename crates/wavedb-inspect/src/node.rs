//! A small JSON tree and the table built from it.
//!
//! [`Node`] is what the tool prints that is *not* a stored value: addresses,
//! keys, envelopes. A stored value's body never passes through it as a
//! tree — the registry writes it to a buffer (`serde_json::to_writer`, a
//! `u128` whole) and it rides in as [`Node::Raw`].
//!
//! [`Table`] is a listing: one [`Cell`] a column, each cell holding what it
//! prints as text (TAB separated) and as JSON (one object a line).

use std::io::{self, Write};

use serde_json::value::RawValue;
use wavedb_wire::serde;

/// A JSON value, built by hand.
#[derive(Debug, Clone)]
pub enum Node {
    Null,
    Bool(bool),
    Num(u64),
    Str(String),
    /// JSON already written (a decoded body), embedded as is.
    Raw(Box<RawValue>),
    Arr(Vec<Self>),
    Obj(Vec<(&'static str, Self)>),
}

impl Node {
    /// A string node.
    #[must_use]
    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }

    /// An object node.
    #[must_use]
    pub const fn obj(fields: Vec<(&'static str, Self)>) -> Self {
        Self::Obj(fields)
    }

    /// Write the node as one compact line.
    ///
    /// # Errors
    /// The writer's.
    pub fn write_line<W: Write>(&self, out: &mut W) -> io::Result<()> {
        serde_json::to_writer(&mut *out, self)?;
        out.write_all(b"\n")
    }

    /// Write the node indented, two spaces a level.
    ///
    /// # Errors
    /// The writer's.
    pub fn write_pretty<W: Write>(&self, out: &mut W) -> io::Result<()> {
        let compact = serde_json::to_vec(self)?;
        crate::pretty::reindent(&compact, out)?;
        out.write_all(b"\n")
    }
}

impl serde::Serialize for Node {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            Self::Null => s.serialize_unit(),
            Self::Bool(b) => s.serialize_bool(*b),
            Self::Num(n) => s.serialize_u64(*n),
            Self::Str(v) => s.serialize_str(v),
            Self::Raw(raw) => raw.serialize(s),
            Self::Arr(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Obj(fields) => {
                let mut map = s.serialize_map(Some(fields.len()))?;
                for (k, v) in fields {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// One value of a listing: its text and its JSON.
#[derive(Debug, Clone)]
pub struct Cell {
    pub text: String,
    pub json: Node,
}

impl Cell {
    /// A string.
    #[must_use]
    pub fn text(s: impl Into<String>) -> Self {
        let s = s.into();
        Self {
            text: one_line(&s),
            json: Node::Str(s),
        }
    }

    /// A number.
    #[must_use]
    pub fn num(n: u64) -> Self {
        Self {
            text: n.to_string(),
            json: Node::Num(n),
        }
    }

    /// A count or index of any width.
    #[must_use]
    pub fn count(n: usize) -> Self {
        Self::num(n as u64)
    }

    /// A block address: `0x1a40`, in text and in JSON.
    #[must_use]
    pub fn addr(addr: u64) -> Self {
        Self::text(crate::fmt::addr(addr))
    }

    /// `yes`/`no`, `true`/`false`.
    #[must_use]
    pub fn flag(b: bool) -> Self {
        Self {
            text: (if b { "yes" } else { "no" }).into(),
            json: Node::Bool(b),
        }
    }

    /// Nothing: `-`, `null`.
    #[must_use]
    pub fn none() -> Self {
        Self {
            text: "-".into(),
            json: Node::Null,
        }
    }

    /// The value, or nothing.
    #[must_use]
    pub fn opt(cell: Option<Self>) -> Self {
        cell.unwrap_or_else(Self::none)
    }

    /// Text that is a string in JSON as well, but an address-like thing the
    /// caller already formatted.
    #[must_use]
    pub fn both(text: &str, json: Node) -> Self {
        Self {
            text: one_line(text),
            json,
        }
    }
}

/// A listing keeps one row to a line: nothing in a cell may break it.
fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// A listing: columns, then rows of one cell per column.
#[derive(Debug, Clone)]
pub struct Table {
    pub columns: &'static [&'static str],
    /// Columns only JSON Lines carries, after `columns`: a row holds a cell
    /// for each, and the text listing leaves them out.
    pub json_only: &'static [&'static str],
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    /// An empty table of `columns`.
    #[must_use]
    pub const fn new(columns: &'static [&'static str]) -> Self {
        Self {
            columns,
            json_only: &[],
            rows: Vec::new(),
        }
    }

    /// The same table with `json_only` columns after its text ones.
    #[must_use]
    pub const fn with_json_only(
        mut self,
        json_only: &'static [&'static str],
    ) -> Self {
        self.json_only = json_only;
        self
    }

    /// Add a row; it holds one cell a column.
    pub fn push(&mut self, row: Vec<Cell>) {
        debug_assert_eq!(
            row.len(),
            self.columns.len() + self.json_only.len(),
            "a cell a column"
        );
        self.rows.push(row);
    }

    /// Text: a header line, then a line a row, TAB separated.
    ///
    /// # Errors
    /// The writer's.
    pub fn write_text<W: Write>(&self, out: &mut W) -> io::Result<()> {
        writeln!(out, "{}", self.columns.join("\t"))?;
        for row in &self.rows {
            let mut first = true;
            for cell in row.iter().take(self.columns.len()) {
                if !first {
                    out.write_all(b"\t")?;
                }
                first = false;
                out.write_all(cell.text.as_bytes())?;
            }
            out.write_all(b"\n")?;
        }
        Ok(())
    }

    /// JSON Lines: an object a row, columns as its fields.
    ///
    /// # Errors
    /// The writer's.
    pub fn write_json<W: Write>(&self, out: &mut W) -> io::Result<()> {
        for row in &self.rows {
            let fields = self
                .columns
                .iter()
                .chain(self.json_only)
                .zip(row)
                .map(|(&name, cell)| (name, cell.json.clone()))
                .collect();
            Node::Obj(fields).write_line(out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Node, Table};

    fn sample() -> Table {
        let mut t = Table::new(&["addr", "kind", "n"]);
        t.push(vec![Cell::addr(0x1a40), Cell::text("page"), Cell::num(3)]);
        t.push(vec![Cell::addr(0), Cell::none(), Cell::flag(true)]);
        t
    }

    #[test]
    fn a_listing_is_a_header_line_then_a_tab_separated_line_a_row() {
        let mut out = Vec::new();
        sample().write_text(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "addr\tkind\tn\n0x1a40\tpage\t3\n0x0\t-\tyes\n"
        );
    }

    #[test]
    fn json_lines_is_one_object_a_row_with_the_columns_as_fields() {
        let mut out = Vec::new();
        sample().write_json(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"addr\":\"0x1a40\",\"kind\":\"page\",\"n\":3}\n\
             {\"addr\":\"0x0\",\"kind\":null,\"n\":true}\n"
        );
    }

    #[test]
    fn a_json_only_column_is_in_json_lines_and_not_in_the_listing() {
        let mut t = Table::new(&["a"]).with_json_only(&["error"]);
        t.push(vec![Cell::num(1), Cell::none()]);
        t.push(vec![Cell::num(2), Cell::text("why")]);
        let (mut text, mut json) = (Vec::new(), Vec::new());
        t.write_text(&mut text).unwrap();
        t.write_json(&mut json).unwrap();
        assert_eq!(String::from_utf8(text).unwrap(), "a\n1\n2\n");
        assert_eq!(
            String::from_utf8(json).unwrap(),
            "{\"a\":1,\"error\":null}\n{\"a\":2,\"error\":\"why\"}\n"
        );
    }

    #[test]
    fn a_control_character_never_breaks_a_row() {
        assert_eq!(Cell::text("a\tb\nc").text, "a b c");
    }

    #[test]
    fn an_object_prints_indented_two_spaces_a_level() {
        let node = Node::obj(vec![
            ("a", Node::Num(1)),
            ("b", Node::Arr(vec![Node::Null])),
        ]);
        let mut out = Vec::new();
        node.write_pretty(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\n  \"a\": 1,\n  \"b\": [\n    null\n  ]\n}\n"
        );
    }
}
