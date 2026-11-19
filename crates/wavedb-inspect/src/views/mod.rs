//! One module a view (RFC 0089 §4): each reads the snapshot and answers a
//! [`Output`].

mod alloc;
mod headers;
mod index;
mod index_json;
mod index_tree;
mod layout;
mod manifest;
mod page;
mod pages;
mod roots;

use std::io::{self, Write};

use wavedb_core::inspect::Registry;

use crate::cli::View;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::node::{Node, Table};

/// What a view answers: a listing, or one JSON document.
#[derive(Debug)]
pub enum Output {
    Table(Table),
    Document(Node),
    /// A drawing: its lines as text, its documents as JSON Lines.
    Tree {
        lines: Vec<String>,
        docs: Vec<Node>,
    },
}

impl Output {
    /// Print it: a listing as text or JSON Lines, a document as indented
    /// JSON or one line.
    ///
    /// # Errors
    /// The writer's.
    pub fn write<W: Write>(&self, json: bool, out: &mut W) -> io::Result<()> {
        match (self, json) {
            (Self::Table(t), false) => t.write_text(out),
            (Self::Table(t), true) => t.write_json(out),
            (Self::Document(n), false) => n.write_pretty(out),
            (Self::Document(n), true) => n.write_line(out),
            (Self::Tree { lines, .. }, false) => {
                lines.iter().try_for_each(|l| writeln!(out, "{l}"))
            }
            (Self::Tree { docs, .. }, true) => {
                docs.iter().try_for_each(|d| d.write_line(out))
            }
        }
    }
}

/// Fill `table` with `rows` ordered by their key (stable: rows of one key
/// keep the order they were made in). The order is the tool's, not the
/// snapshot's.
fn fill<K: Ord>(table: &mut Table, mut rows: Vec<(K, Vec<crate::node::Cell>)>) {
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, row) in rows {
        table.push(row);
    }
}

/// Run `view`.
///
/// # Errors
/// What the view cannot answer.
pub fn run<R: Registry>(
    ctx: &Ctx<'_, R>,
    view: &View,
) -> Result<Output, Error> {
    match view {
        View::Manifest => Ok(manifest::view(ctx)),
        View::Roots { all } => Ok(roots::view(ctx, *all)),
        View::Headers { diffs } => Ok(headers::view(ctx, *diffs)),
        View::Pages { all, ty, kind } => {
            pages::view(ctx, *all, ty.as_deref(), *kind)
        }
        View::Page { addr, blocks } => page::view(ctx, *addr, *blocks),
        View::Index {
            ty,
            tree,
            entries,
            leaf,
            depth,
        } => {
            if *tree {
                index_tree::view(ctx, ty.as_deref(), leaf.as_deref(), *depth)
            } else {
                index::view(ctx, ty.as_deref(), *entries, leaf.as_deref())
            }
        }
        View::Layout {
            addr,
            blocks,
            record,
            elements,
        } => layout::view(ctx, *addr, *blocks, *record, *elements),
        View::Alloc { ranges } => Ok(alloc::view(ctx, *ranges)),
    }
}
