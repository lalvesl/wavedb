//! The `Layout` impl a derive emits beside the codec (RFC 0089 §6): the walk
//! that mirrors `decode`, reporting each field, variant and element as a
//! part. Wrapped in `if_inspection!` like the JSON impls, and emitted
//! whether or not those are (`#[wave_wire(no_inspect)]` leaves only the
//! JSON to the author).
//!
//! A struct's fields are parts in declaration order (`.name`, `.0`); an
//! enum's tag is read from its stack, and the variant is a part by its name
//! (`.Circle`) holding its fields over the payload `decode` takes from the
//! heap.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DataEnum, DataStruct, DeriveInput, parse_quote};

use crate::twin::{Field, field_list};

/// The field's path segment: `.name`, or `.0` in a tuple.
fn segment(field: &Field<'_>) -> String {
    match &field.member {
        syn::Member::Named(id) => {
            format!(".{}", id.to_string().trim_start_matches("r#"))
        }
        syn::Member::Unnamed(i) => format!(".{}", i.index),
    }
}

/// The `Layout` impl of `input`, or nothing for a union.
pub fn expand(input: &DeriveInput, k: &TokenStream) -> TokenStream {
    let body = match &input.data {
        Data::Struct(data) => struct_body(data),
        Data::Enum(data) => enum_body(data, k),
        Data::Union(_) => return quote!(),
    };
    let name = &input.ident;
    let mut generics = input.generics.clone();
    for param in input.generics.type_params() {
        let id = &param.ident;
        generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(#id: #k::Layout));
    }
    let (ig, tg, wc) = generics.split_for_impl();
    quote! {
        #k::if_inspection! {
            #[automatically_derived]
            impl #ig #k::Layout for #name #tg #wc {
                fn layout(
                    w: &mut #k::Walk<'_, '_>,
                ) -> #k::Result<()> {
                    #body
                }
            }
        }
    }
}

/// The parts of `fields` over the walk `w`, in order.
fn parts(fields: &[Field<'_>], w: &TokenStream) -> TokenStream {
    let tys = fields.iter().map(|f| f.ty);
    let names = fields.iter().map(segment);
    quote!(#( #w.part::<#tys>(#names)?; )*)
}

fn struct_body(data: &DataStruct) -> TokenStream {
    let parts = parts(&field_list(&data.fields), &quote!(w));
    quote!(#parts ::core::result::Result::Ok(()))
}

fn enum_body(data: &DataEnum, k: &TokenStream) -> TokenStream {
    let has_fields = data.variants.iter().any(|v| !v.fields.is_empty());
    let arms = data.variants.iter().enumerate().map(|(i, v)| {
        let tag = u8::try_from(i).unwrap_or(u8::MAX);
        let name = format!(".{}", v.ident);
        let fields = field_list(&v.fields);
        if !has_fields {
            return quote!(#tag => w.line(#name, |_| Ok(())));
        }
        let tys = fields.iter().map(|f| f.ty);
        let stack = quote!(0usize #( + <#tys as #k::WaveWire>::STACK_SIZE )*);
        let parts = parts(&fields, &quote!(__c));
        quote! {
            #tag => w.variant(#name, __at, __payload, #stack, |__c| {
                #parts
                ::core::result::Result::Ok(())
            })
        }
    });
    let payload = has_fields.then(|| {
        quote! {
            let __len = w.stack.u32()? as usize;
            let (__at, __payload) = w.heap.take_at(__len)?;
        }
    });
    quote! {
        let __tag = w.stack.u8()?;
        #payload
        match __tag {
            #(#arms,)*
            other => ::core::result::Result::Err(#k::Error::InvalidTag(other)),
        }
    }
}
