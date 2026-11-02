//! The JSON impls a derive emits beside the codec (RFC 0089): `impl Inspect`
//! and `impl Serialize` for the type, wrapped in `if_inspection!` so they
//! exist only when `wavedb-wire`'s feature `inspection` is on — the feature
//! is checked there, and the deriving crate declares none.
//!
//! A struct is an object of its fields, a newtype its field, any other tuple
//! struct an array; an enum is serde's external tag. `#[wave_wire(no_inspect)]`
//! leaves the impls to the author (an id that prints as its parts).

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DataEnum, DataStruct, DeriveInput, Fields, parse_quote};

use crate::twin::field_list;

/// The field's JSON name: its identifier without a raw prefix.
fn name_of(member: &syn::Member) -> String {
    match member {
        syn::Member::Named(id) => {
            id.to_string().trim_start_matches("r#").into()
        }
        syn::Member::Unnamed(i) => i.index.to_string(),
    }
}

/// The inspect impls of `input`, or nothing for a union.
pub fn expand(input: &DeriveInput, k: &TokenStream) -> TokenStream {
    let body = match &input.data {
        Data::Struct(data) => struct_body(input, data, k),
        Data::Enum(data) => enum_body(input, data, k),
        Data::Union(_) => return quote!(),
    };
    let name = &input.ident;
    let mut generics = input.generics.clone();
    for param in input.generics.type_params() {
        let id = &param.ident;
        generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(#id: #k::Inspect));
    }
    let (ig, tg, wc) = generics.split_for_impl();
    quote! {
        #k::if_inspection! {
            #[automatically_derived]
            impl #ig #k::Inspect for #name #tg #wc {
                fn inspect<__S: #k::serde::Serializer>(
                    &self,
                    __s: __S,
                ) -> ::core::result::Result<__S::Ok, __S::Error> {
                    #body
                }
            }

            #[automatically_derived]
            impl #ig #k::serde::Serialize for #name #tg #wc {
                fn serialize<__S: #k::serde::Serializer>(
                    &self,
                    __s: __S,
                ) -> ::core::result::Result<__S::Ok, __S::Error> {
                    #k::Inspect::inspect(self, __s)
                }
            }
        }
    }
}

fn struct_body(
    input: &DeriveInput,
    data: &DataStruct,
    k: &TokenStream,
) -> TokenStream {
    let label = input.ident.to_string();
    let fields = field_list(&data.fields);
    let members: Vec<_> = fields.iter().map(|f| &f.member).collect();
    let n = fields.len();
    match &data.fields {
        Fields::Named(_) => {
            let names = members.iter().map(|m| name_of(m));
            quote! {
                use #k::serde::ser::SerializeStruct as _;
                let mut __st = __s.serialize_struct(#label, #n)?;
                #( __st.serialize_field(#names, &#k::Json(&self.#members))?; )*
                __st.end()
            }
        }
        Fields::Unnamed(_) if n == 1 => quote! {
            __s.serialize_newtype_struct(#label, &#k::Json(&self.0))
        },
        Fields::Unnamed(_) => quote! {
            use #k::serde::ser::SerializeTupleStruct as _;
            let mut __st = __s.serialize_tuple_struct(#label, #n)?;
            #( __st.serialize_field(&#k::Json(&self.#members))?; )*
            __st.end()
        },
        Fields::Unit => quote!(__s.serialize_unit_struct(#label)),
    }
}

fn enum_body(
    input: &DeriveInput,
    data: &DataEnum,
    k: &TokenStream,
) -> TokenStream {
    if data.variants.is_empty() {
        return quote!(match *self {});
    }
    let label = input.ident.to_string();
    let arms =
        data.variants.iter().enumerate().map(|(i, v)| {
            variant_arm(&label, u32::try_from(i).unwrap_or(0), v, k)
        });
    quote!(match self { #(#arms,)* })
}

/// One variant's `match` arm.
fn variant_arm(
    label: &str,
    idx: u32,
    v: &syn::Variant,
    k: &TokenStream,
) -> TokenStream {
    let (vid, vname) = (&v.ident, v.ident.to_string());
    let fields = field_list(&v.fields);
    let n = fields.len();
    let binds: Vec<_> = (0..n).map(|j| format_ident!("__f{j}")).collect();
    if n == 0 {
        let pat = match &v.fields {
            Fields::Named(_) => quote!(Self::#vid {}),
            Fields::Unnamed(_) => quote!(Self::#vid()),
            Fields::Unit => quote!(Self::#vid),
        };
        return quote!(#pat => __s.serialize_unit_variant(#label, #idx, #vname));
    }
    if matches!(v.fields, Fields::Named(_)) {
        let members: Vec<_> = fields.iter().map(|f| &f.member).collect();
        let names = members.iter().map(|m| name_of(m));
        return quote! {
            Self::#vid { #(#members: #binds,)* } => {
                use #k::serde::ser::SerializeStructVariant as _;
                let mut __st =
                    __s.serialize_struct_variant(#label, #idx, #vname, #n)?;
                #( __st.serialize_field(#names, &#k::Json(#binds))?; )*
                __st.end()
            }
        };
    }
    if n == 1 {
        return quote! {
            Self::#vid(__f0) => __s.serialize_newtype_variant(
                #label, #idx, #vname, &#k::Json(__f0),
            )
        };
    }
    quote! {
        Self::#vid( #(#binds,)* ) => {
            use #k::serde::ser::SerializeTupleVariant as _;
            let mut __st =
                __s.serialize_tuple_variant(#label, #idx, #vname, #n)?;
            #( __st.serialize_field(&#k::Json(#binds))?; )*
            __st.end()
        }
    }
}
