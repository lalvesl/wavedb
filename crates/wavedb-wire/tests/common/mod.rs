//! The types and the walk helpers the layout tests share.
#![allow(dead_code)]

use wavedb_wire::{Error, Layout, Part, Sink, Span, WaveWire, encode, walk};

/// Every part reported, as `path stack heap` with `at+len` or `-`, and the
/// fault if the walk met one.
#[derive(Default)]
pub struct Rows {
    pub lines: Vec<String>,
    pub parts: Vec<(String, Option<Span>, Option<Span>)>,
    pub fault: Option<(String, Error)>,
}

pub fn range(span: Option<Span>) -> String {
    span.map_or_else(|| "-".into(), |s| format!("{}+{}", s.at, s.len))
}

impl Sink for Rows {
    fn part(&mut self, part: &Part<'_>) {
        self.lines.push(format!(
            "{} {} {}",
            part.path,
            range(part.stack),
            range(part.heap)
        ));
        self.parts
            .push((part.path.to_owned(), part.stack, part.heap));
    }
    fn fault(&mut self, path: &str, error: &Error) {
        self.fault = Some((path.to_owned(), error.clone()));
    }
}

pub fn walk_bytes<T: Layout>(bytes: &[u8], limit: Option<usize>) -> Rows {
    let mut rows = Rows::default();
    let _ = walk::<T, _>(bytes, 0, "v", limit, &mut rows);
    rows
}

pub fn rows<T: Layout>(value: &T, limit: Option<usize>) -> Vec<String> {
    walk_bytes::<T>(&encode(value).to_bytes(), limit).lines
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Named {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Email {
    pub address: String,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Person {
    pub name: String,
    pub emails: Vec<Email>,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Inner {
    pub a: u16,
    pub b: String,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Outer {
    pub first: u8,
    pub inner: Inner,
    pub last: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub enum Shape {
    Empty,
    Circle(u16),
    Rect { w: u32, label: String },
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub enum Colour {
    Red,
    Green,
}

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Unit;

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Pair(pub u8, pub String);

pub fn person() -> Person {
    Person {
        name: "ann".into(),
        emails: vec![
            Email {
                address: "a@x".into(),
                primary: true,
            },
            Email {
                address: "bb@x".into(),
                primary: false,
            },
        ],
    }
}
