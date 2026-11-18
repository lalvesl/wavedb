//! What a walk reports and what walks (RFC 0089 §6): the ranges of a part,
//! the [`Sink`] that takes the parts, and the [`Layout`] trait itself.

use crate::{Error, Result, Walk, WaveWire};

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

/// What a [`walk`](crate::walk) reports to, generic so no call goes through
/// a pointer.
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
