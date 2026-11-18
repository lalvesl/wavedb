//! The `InspectRegistry` of `expose_server!` (RFC 0089 §1): the listed
//! structs (and `store` entries) as the inspect tool reads them — a name, the
//! declarations in order, and a decode of a stored body straight to a writer.
//! One `match` on the 64-bit hash over concrete arms, like every other
//! registry surface: no `dyn`, no table.
//!
//! The whole item sits inside `wavedb_core::wire::if_inspection!`, so it
//! exists only when `wavedb-wire`'s feature `inspection` is on — a feature
//! of the wire, not of the schema crate — and, like the rest of the server
//! registry, only on native targets under the schema crate's `server-side`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Path;

/// The arms of `write_layout`: one a listed type, its body and its pivot.
fn layout_arms(struct_paths: &[&Path]) -> Vec<TokenStream> {
    struct_paths
        .iter()
        .map(|p| {
            quote! {
                h if h == <#p as ::wavedb_core::WaveDbStruct>::STRUCT_HASH => {
                    ::wavedb_core::inspect::write_layout_of::<#p, S>(
                        body, at, root, limit, sink,
                    )
                }
                h if ::core::option::Option::Some(h)
                    == <#p as ::wavedb_core::inspect::Described>::PIVOT =>
                {
                    <#p as ::wavedb_core::inspect::Described>::write_pivot_layout(
                        body, at, root, limit, sink,
                    )
                }
            }
        })
        .collect()
}

/// Emit `InspectRegistry` over the listed structs.
pub fn inspect_registry(struct_paths: &[&Path]) -> TokenStream {
    let infos = struct_paths
        .iter()
        .map(|p| quote!(::wavedb_core::inspect::TypeInfo::of::<#p>()));
    let arms = struct_paths.iter().map(|p| {
        quote! {
            h if h == <#p as ::wavedb_core::WaveDbStruct>::STRUCT_HASH => {
                ::wavedb_core::inspect::write_json::<#p, W>(body, out)
            }
            h if ::core::option::Option::Some(h)
                == <#p as ::wavedb_core::inspect::Described>::PIVOT =>
            {
                <#p as ::wavedb_core::inspect::Described>::write_pivot(
                    body, out,
                )
            }
        }
    });
    let layout_arms = layout_arms(struct_paths);
    quote! {
        ::wavedb_core::wire::if_inspection! {
            /// The listed types as the inspect tool reads them
            /// (`wavedb-inspect`'s `run` takes it).
            #[cfg(all(not(target_arch = "wasm32"), feature = "server-side"))]
            #[derive(Debug, Clone, Copy)]
            pub struct InspectRegistry;

            #[cfg(all(not(target_arch = "wasm32"), feature = "server-side"))]
            impl ::wavedb_core::inspect::Registry for InspectRegistry {
                fn types(
                    &self,
                ) -> ::std::vec::Vec<::wavedb_core::inspect::TypeInfo> {
                    ::std::vec![#(#infos),*]
                }

                fn write_body<W: ::std::io::Write>(
                    &self,
                    struct_hash: u64,
                    body: &[u8],
                    out: &mut W,
                ) -> ::core::result::Result<
                    (),
                    ::wavedb_core::inspect::WriteError,
                > {
                    match struct_hash {
                        #(#arms)*
                        other => ::core::result::Result::Err(
                            ::wavedb_core::inspect::WriteError::Decode(
                                ::std::format!(
                                    "struct hash {other:#x} is not listed"
                                ),
                            ),
                        ),
                    }
                }

                fn write_layout<S: ::wavedb_core::wire::Sink>(
                    &self,
                    struct_hash: u64,
                    body: &[u8],
                    at: usize,
                    root: &str,
                    limit: ::core::option::Option<usize>,
                    sink: &mut S,
                ) -> ::core::result::Result<
                    (),
                    ::wavedb_core::inspect::WriteError,
                > {
                    match struct_hash {
                        #(#layout_arms)*
                        other => ::core::result::Result::Err(
                            ::wavedb_core::inspect::WriteError::Decode(
                                ::std::format!(
                                    "struct hash {other:#x} is not listed"
                                ),
                            ),
                        ),
                    }
                }
            }
        }
    }
}
