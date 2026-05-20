//! x86-64: a `u8` in a pointer's top byte.
//!
//! A user-space address fits in 56 bits whatever the paging mode — 47 with
//! four levels, 56 with five (LA57) — so the top byte of a pointer the
//! allocator hands out is zero. The tag goes in with `map_addr` and comes
//! off before every access, which keeps the pointer's provenance; the
//! hardware never sees a tagged address.

use core::ptr::NonNull;

/// Where the tag starts.
const SHIFT: u32 = usize::BITS - 8;
/// The bits of the address.
const ADDRESS: usize = (1 << SHIFT) - 1;

/// `ptr`, an untagged pointer, carrying `tag`.
pub fn with_tag<T>(ptr: NonNull<T>, tag: u8) -> NonNull<T> {
    debug_assert_eq!(
        ptr.addr().get() & !ADDRESS,
        0,
        "a user-space address fits in 56 bits"
    );
    ptr.map_addr(|a| a | (usize::from(tag) << SHIFT))
}

/// The tag `ptr` carries.
pub fn tag_of<T>(ptr: NonNull<T>) -> u8 {
    ptr.addr().get().to_be_bytes()[0]
}

/// `ptr` without its tag: the pointer to dereference or free.
pub fn untagged<T>(ptr: NonNull<T>) -> NonNull<T> {
    let raw = ptr.as_ptr().map_addr(|a| a & ADDRESS);
    // SAFETY: the low 56 bits are the allocation's own address, never null
    // (a zero-sized value's is its alignment).
    unsafe { NonNull::new_unchecked(raw) }
}
