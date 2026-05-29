//! Low-level building blocks the rest of the workspace may not write: the
//! one crate where `unsafe` is allowed (every other crate root forbids it).
//! Each `unsafe` block says why it holds, and each block is tested on its
//! own — see the README.

#![no_std]
#![deny(clippy::undocumented_unsafe_blocks)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod tagged_box;
mod thin_either;
mod thin_slice;
#[cfg(target_arch = "x86_64")]
mod top_byte;

pub use tagged_box::TaggedBox;
pub use thin_either::{Borrowed, Either, Thin, ThinEither};
pub use thin_slice::ThinSlice;
