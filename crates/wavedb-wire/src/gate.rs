//! The gate behind `if_inspection!` (RFC 0089).

/// Expands to its input when this crate's feature `inspection` is on.
///
/// The derive wraps its serde impls in it, so the crate deriving needs no
/// feature of its own: the feature is checked here, once, and turning it on
/// anywhere in a build turns it on for every type (RFC 0089).
#[cfg(feature = "inspection")]
#[macro_export]
macro_rules! if_inspection {
    ($($item:tt)*) => { $($item)* };
}

/// Expands to its input when this crate's feature `inspection` is on, and to
/// nothing otherwise.
#[cfg(not(feature = "inspection"))]
#[macro_export]
macro_rules! if_inspection {
    ($($item:tt)*) => {};
}

// Pipelines: encode or decode, checked and compressed (feature `compress`).
