//! Where each part of a value lies in its bytes (RFC 0089 §6), under the
//! `inspection` feature.
//!
//! [`Layout`] is a walk that mirrors [`decode`](crate::WaveWire::decode)
//! over the same two cursors, the stack's and the heap's: a part's ranges
//! are where `decode` read it. Each part is a line, its path (`body.name`,
//! `body.emails[0].address`, `.some`, `.keys`) and two ranges, one in the
//! stack and one in the heap, as offsets from where the walk started: the
//! value's stack first, its heap after it, so a nested field does not
//! restart at zero. [`walk`] runs one and hands its lines to a [`Sink`],
//! lines up to the fault included.
//!
//! A part with children (a list, an `Option`, an enum, a struct) keeps its
//! own slot (the count, the flag, the tag) in its line; the children lie
//! inside its ranges. Every byte of a value is in a chain of parts, a part
//! and the ones under it, parts that are not one under the other never
//! overlap, and with every element listed the parts with none under them
//! cover the rest.

use crate::{Cursor, Error, Result, WaveWire};

/// A range of bytes: where it starts and how long it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Bytes from the start of the value (its stack's first byte).
    pub at: usize,
    /// How many bytes.
    pub len: usize,
}

/// One part of a value: its path and its two ranges, `None` where a part
/// has no bytes in that section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<'a> {
    /// The path: `body.emails[0].address`.
    pub path: &'a str,
    /// Where its stack bytes are.
    pub stack: Option<Span>,
    /// Where its heap bytes are.
    pub heap: Option<Span>,
}

/// What a [`walk`] reports to, generic so no call goes through a pointer.
pub trait Sink {
    /// One part, in the order a reader meets it: a part before the ones
    /// under it.
    fn part(&mut self, part: &Part<'_>);

    /// The walk met a fault at `path`; the parts before it were reported.
    fn fault(&mut self, path: &str, error: &Error);
}

/// A type that can say where its parts lie: its `decode`, walked.
pub trait Layout: WaveWire {
    /// Walk one value over `w`'s cursors, reading what `decode` reads.
    ///
    /// # Errors
    /// Those `decode` raises on the same bytes.
    fn layout(w: &mut Walk<'_, '_>) -> Result<()>;
}

/// One of a walk's two sections: a cursor and where it starts in the value.
pub struct Lane<'a> {
    cursor: Cursor<'a>,
    base: usize,
    shown: bool,
}

impl<'a> Lane<'a> {
    /// A lane over `bytes`, which start `base` bytes into the value.
    #[must_use]
    pub const fn new(bytes: &'a [u8], base: usize) -> Self {
        Self {
            cursor: Cursor::new(bytes),
            base,
            shown: true,
        }
    }

    /// A lane whose bytes are not in the value (a length-only element's
    /// stack, rebuilt from its heap): read, never reported.
    #[must_use]
    pub const fn hidden(bytes: &'a [u8]) -> Self {
        Self {
            cursor: Cursor::new(bytes),
            base: 0,
            shown: false,
        }
    }

    /// Where the next byte is, from the start of the value.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.base + self.cursor.pos()
    }

    /// The cursor `decode` would read through.
    pub const fn cursor(&mut self) -> &mut Cursor<'a> {
        &mut self.cursor
    }

    /// A little-endian `u8`.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`].
    pub fn u8(&mut self) -> Result<u8> {
        self.cursor.u8()
    }

    /// A little-endian `u32`.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`].
    pub fn u32(&mut self) -> Result<u32> {
        self.cursor.u32()
    }

    /// The next `n` bytes and where they start.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`].
    pub fn take_at(&mut self, n: usize) -> Result<(usize, &'a [u8])> {
        let at = self.at();
        Ok((at, self.cursor.take(n)?))
    }

    /// The bytes not yet read.
    #[must_use]
    pub fn rest(&self) -> &'a [u8] {
        self.cursor.rest()
    }
}

struct Line {
    path: String,
    stack: Option<Span>,
    heap: Option<Span>,
}

/// What every walk over one value shares: the path so far, the lines, the
/// element limit.
pub struct State {
    pub(crate) path: String,
    lines: Vec<Line>,
    pub(crate) limit: Option<usize>,
    /// Above zero, the walk reports nothing (elements past the limit are
    /// still read, and checked).
    pub(crate) mute: usize,
    fault: Option<String>,
}

impl State {
    /// The one line for the elements `from..count` left out.
    pub(crate) fn skipped(&mut self, from: usize, count: usize) {
        if self.mute == 0 {
            self.lines.push(Line {
                path: format!("{}[{from}..{count}]", self.path),
                stack: None,
                heap: None,
            });
        }
    }

    /// A line of a heap range read as a whole, under the path so far.
    pub(crate) fn range_line(&mut self, segment: &str, heap: Span) {
        if self.mute == 0 && heap.len > 0 {
            self.lines.push(Line {
                path: format!("{}{segment}", self.path),
                stack: None,
                heap: Some(heap),
            });
        }
    }

    /// Where the first fault was met.
    pub(crate) fn fault_at(&mut self, path: String) {
        self.fault.get_or_insert(path);
    }
}

/// A walk in progress: the two lanes `decode` would read, and the lines so
/// far.
pub struct Walk<'a, 's> {
    pub(crate) st: &'s mut State,
    /// The stack's lane.
    pub stack: Lane<'a>,
    /// The heap's lane.
    pub heap: Lane<'a>,
}

fn span(from: usize, to: usize) -> Option<Span> {
    (to > from).then_some(Span {
        at: from,
        len: to - from,
    })
}

impl<'a> Walk<'a, '_> {
    /// A part of a value: reports a line for `segment` (`.name`, `[3]`)
    /// under the path so far, covering what `f` reads from the two lanes.
    /// The line is closed, with what was read, whether `f` fails or not.
    ///
    /// # Errors
    /// `f`'s.
    pub fn line(
        &mut self,
        segment: &str,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if self.st.mute > 0 {
            return f(self);
        }
        let mark = self.st.path.len();
        self.st.path.push_str(segment);
        let at = self.st.lines.len();
        self.st.lines.push(Line {
            path: self.st.path.clone(),
            stack: None,
            heap: None,
        });
        let (stack_from, heap_from) = (self.stack.at(), self.heap.at());
        let result = f(self);
        let (stack_to, heap_to) = (self.stack.at(), self.heap.at());
        if let Some(line) = self.st.lines.get_mut(at) {
            if self.stack.shown {
                line.stack = span(stack_from, stack_to);
            }
            line.heap = span(heap_from, heap_to);
        }
        if result.is_err() {
            let path = self.st.path.clone();
            self.st.fault_at(path);
        }
        self.st.path.truncate(mark);
        result
    }

    /// A part of type `T`, as `T`'s own walk reads it.
    ///
    /// # Errors
    /// `T`'s.
    pub fn part<T: Layout>(&mut self, segment: &str) -> Result<()> {
        self.line(segment, T::layout)
    }

    /// A part with nothing under it: `T` decoded over the lanes, which
    /// reads what a walk would, and checks what `decode` checks.
    ///
    /// # Errors
    /// `T`'s decode.
    pub fn leaf<T: WaveWire>(&mut self) -> Result<()> {
        T::decode(self.stack.cursor(), self.heap.cursor()).map(drop)
    }

    /// Walk over `len` bytes of the heap as a stack of their own (an
    /// `Option`'s value keeps its stack in its parent's heap), the heap
    /// lane carrying on past them.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`], or `f`'s.
    pub fn inner(
        &mut self,
        len: usize,
        f: impl FnOnce(&mut Walk<'a, '_>) -> Result<()>,
    ) -> Result<()> {
        let (at, bytes) = self.heap.take_at(len)?;
        let heap = std::mem::replace(&mut self.heap, Lane::new(&[], 0));
        let mut child = Walk {
            st: &mut *self.st,
            stack: Lane::new(bytes, at),
            heap,
        };
        let result = f(&mut child);
        self.heap = child.heap;
        result
    }

    /// A part over a payload already taken from the heap (an enum
    /// variant's fields: their stacks, then their heaps), `stack_size`
    /// bytes of stacks first.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`] for a payload short of its stacks, or
    /// `f`'s.
    pub fn variant(
        &mut self,
        segment: &str,
        at: usize,
        payload: &'a [u8],
        stack_size: usize,
        f: impl FnOnce(&mut Walk<'a, '_>) -> Result<()>,
    ) -> Result<()> {
        if payload.len() < stack_size {
            return Err(Error::UnexpectedEof);
        }
        let (stack, heap) = payload.split_at(stack_size);
        let mut child = Walk {
            st: &mut *self.st,
            stack: Lane::new(stack, at),
            heap: Lane::new(heap, at + stack_size),
        };
        child.line(segment, f)
    }
}

/// Walk `bytes`, a `T`'s encoding, reporting every part to `sink`.
///
/// The encoding is its stack, then its heap; every part is under `root`.
/// `at` is where the encoding starts in
/// the record the offsets are relative to; `limit` is how many elements of
/// a list are listed (`None`: all), the rest checked and reported as one
/// line.
///
/// # Errors
/// What `T`'s decode raises on `bytes`; the lines up to the fault are
/// reported first, then [`Sink::fault`].
pub fn walk<T: Layout, S: Sink>(
    bytes: &[u8],
    at: usize,
    root: &str,
    limit: Option<usize>,
    sink: &mut S,
) -> Result<()> {
    let mut state = State {
        path: String::new(),
        lines: Vec::new(),
        limit,
        mute: 0,
        fault: None,
    };
    let result = if bytes.len() < T::STACK_SIZE {
        state.fault_at(root.to_owned());
        Err(Error::UnexpectedEof)
    } else {
        let (stack, heap) = bytes.split_at(T::STACK_SIZE);
        let mut w = Walk {
            st: &mut state,
            stack: Lane::new(stack, at),
            heap: Lane::new(heap, at + T::STACK_SIZE),
        };
        w.part::<T>(root)
    };
    for line in &state.lines {
        sink.part(&Part {
            path: &line.path,
            stack: line.stack,
            heap: line.heap,
        });
    }
    if let (Err(error), Some(path)) = (&result, &state.fault) {
        sink.fault(path, error);
    }
    result
}
