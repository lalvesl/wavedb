//! The `Described` impl of a `#[wavedb]` type (RFC 0089 §1): its name and
//! its declarations in order, which the inspect tool turns into slot and
//! lane names. Wrapped in `if_inspection!`, so a build without `wavedb-wire`'s
//! feature `inspection` expands to nothing.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

use crate::declarations::Declared;

/// The impl for a Unique type (`nonunique` is `None`) or a NonUnique one,
/// given the generated pivot record's name and identity.
pub fn described(
    name: &Ident,
    nonunique: Option<(&Ident, u64, &Declared)>,
) -> TokenStream {
    let extra = nonunique.map_or_else(TokenStream::new, |(pivot, hash, d)| {
        let lists = d.lists.iter().map(|l| l.order.joined_by(","));
        let pivots = d.secondaries.iter().map(|s| s.joined_by(","));
        let fuzzy = d.fuzzy.iter().map(|f| f.field.to_string());
        quote! {
            const PIVOT: ::core::option::Option<u64> =
                ::core::option::Option::Some(#hash);
            const LISTS: &'static [&'static str] = &[#(#lists),*];
            const PIVOTS: &'static [&'static str] = &[#(#pivots),*];
            const FUZZY: &'static [&'static str] = &[#(#fuzzy),*];

            fn write_pivot<W: ::std::io::Write>(
                bytes: &[u8],
                out: &mut W,
            ) -> ::core::result::Result<(), ::wavedb_core::inspect::WriteError> {
                ::wavedb_core::inspect::write_json::<#pivot, W>(bytes, out)
            }

            fn write_pivot_layout<S: ::wavedb_core::wire::Sink>(
                bytes: &[u8],
                at: usize,
                root: &str,
                limit: ::core::option::Option<usize>,
                sink: &mut S,
            ) -> ::core::result::Result<(), ::wavedb_core::inspect::WriteError> {
                ::wavedb_core::inspect::write_layout_of::<#pivot, S>(
                    bytes, at, root, limit, sink,
                )
            }
        }
    });
    let name_str = name.to_string();
    quote! {
        ::wavedb_core::wire::if_inspection! {
            impl ::wavedb_core::inspect::Described for #name {
                const NAME: &'static str = #name_str;
                #extra
            }
        }
    }
}
