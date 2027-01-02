mod stream;

use proc_macro2::TokenStream;
use quote::quote;
use stream::{impl_stream, streams};
use syn::{AngleBracketedGenericArguments, Data, DeriveInput, Error, Result};
use syn::{DataEnum, DataStruct, Fields};

use crate::krate::disintegrate_path;
use crate::reserved_identifier_names;
use crate::symbol::ID;

pub fn event_inner(ast: &DeriveInput) -> Result<TokenStream> {
    match ast.data {
        Data::Enum(ref data) => {
            let derive_event = impl_enum(ast, data)?;
            let streams = streams(ast)?;
            let impl_streams = streams
                .iter()
                .map(|g| impl_stream(ast, g))
                .collect::<Result<Vec<TokenStream>>>()?;
            let derive_event_streams = streams
                .iter()
                .map(|g| {
                    if let Data::Enum(ref enum_data) = g.data {
                        impl_enum(g, enum_data)
                    } else {
                        Err(Error::new(g.ident.span(), "Expect to be an enum"))
                    }
                })
                .collect::<Result<Vec<TokenStream>>>()?;

            Ok(quote! {
                  #derive_event
                  #(#impl_streams)*
                  #(#derive_event_streams)*
            })
        }
        Data::Struct(ref data) => impl_struct(ast, data),
        Data::Union(ref data) => Err(Error::new(
            data.union_token.span,
            "`Event` cannot be derived for unions, use a struct or an enum",
        )),
    }
}

fn impl_enum(ast: &DeriveInput, data: &DataEnum) -> Result<TokenStream> {
    let krate = disintegrate_path();
    let name = ast.ident.clone();
    let no_variants_deref = if data.variants.is_empty() {
        quote!(*)
    } else {
        quote!()
    };
    let impl_name = data.variants.iter().map(|variant| {
        let variant_ident = &variant.ident;
        let event_name = variant_ident.to_string();

        quote! {
            #name::#variant_ident{ .. } => #event_name,
        }
    });

    let impl_domain_ids = data
        .variants
        .iter()
        .map(|variant| {
            let event_type = &variant.ident;

            Ok(match &variant.fields {
                Fields::Unnamed(fields) => {
                    payload_field(variant, fields)?;
                    quote! {
                          #name::#event_type(payload) => payload.domain_ids(),
                    }
                }
                Fields::Named(fields) => {
                    let identifiers_fields: Vec<_> = fields
                        .named
                        .iter()
                        .filter(|f| f.attrs.iter().any(|attr| attr.path() == ID))
                        .flat_map(|f| f.ident.as_ref())
                        .collect();

                    reserved_identifier_names(&identifiers_fields)?;
                    quote! {
                        #name::#event_type{#(#identifiers_fields,)*..} => {
                            #krate::domain_ids!{#(#identifiers_fields: #identifiers_fields),*}
                        },
                    }
                }
                Fields::Unit => quote! {
                         #name::#event_type => #krate::domain_ids!{},
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let mut domain_ids_slice = quote!(&[]);
    for variant in data.variants.iter() {
        let acc = domain_ids_slice;
        domain_ids_slice = match &variant.fields {
            Fields::Unnamed(fields) => {
                let payload_type = enum_unnamed_field_type(payload_field(variant, fields)?);
                quote! {
                    #krate::const_slices_concat!(
                        &#krate::DomainIdInfo,
                        #acc,
                        #payload_type::SCHEMA.domain_ids
                    )
                }
            }
            Fields::Named(fields) => {
                let identifiers_fields = fields
                    .named
                    .iter()
                    .filter(|f| f.attrs.iter().any(|attr| attr.path() == ID));

                let identifiers_idents: Vec<_> = identifiers_fields
                    .clone()
                    .map(|f| f.ident.as_ref())
                    .collect();

                let identifiers_types: Vec<_> = identifiers_fields.map(|f| f.ty.clone()).collect();

                quote! {
                    #krate::const_slices_concat!(&#krate::DomainIdInfo, #acc, &[#(&#krate::DomainIdInfo{ident: #krate::ident!(##identifiers_idents), type_info: <#identifiers_types as #krate::IntoIdentifierValue>::TYPE},)*])
                }
            }
            Fields::Unit => {
                quote!(#krate::const_slices_concat!(&#krate::DomainIdInfo, #acc, &[]))
            }
        };
    }

    let events = data
        .variants
        .iter()
        .map(|variant| variant.ident.to_string());

    let mut events_info = quote!(&[]);
    for variant in data.variants.iter() {
        let acc = events_info;
        let variant_ident = &variant.ident.to_string();
        events_info = match &variant.fields {
            Fields::Unnamed(fields) => {
                let payload_type = enum_unnamed_field_type(payload_field(variant, fields)?);
                quote! {
                    {
                        const EVENT_INFO: &[&#krate::EventInfo] = {
                            if #payload_type::SCHEMA.events_info.len() != 1 {
                                panic!(concat!("Event variant ", #variant_ident, " must contain a struct"));
                            }
                            &[&#krate::EventInfo{name: #variant_ident, domain_ids: #payload_type::SCHEMA.events_info[0].domain_ids}]
                        };
                        #krate::const_slices_concat!(
                            &#krate::EventInfo,
                            #acc,
                            EVENT_INFO
                        )
                    }
                }
            }
            Fields::Named(fields) => {
                let identifiers_idents: Vec<_> = fields
                    .named
                    .iter()
                    .filter(|f| f.attrs.iter().any(|attr| attr.path() == ID))
                    .map(|f| f.ident.as_ref())
                    .collect();
                quote! {
                    #krate::const_slices_concat!(&#krate::EventInfo, #acc, &[&#krate::EventInfo{name: #variant_ident, domain_ids: &[#(&#krate::ident!(##identifiers_idents),)*]}])
                }
            }
            Fields::Unit => quote!(
                #krate::const_slices_concat!(&#krate::EventInfo, #acc, &[&#krate::EventInfo{name: #variant_ident, domain_ids: &[]}])
            ),
        };
    }

    let impl_domain_ids_schema = quote! {
        #krate::const_slice_unique!(&#krate::DomainIdInfo, #domain_ids_slice, const fn compare(a: &#krate::DomainIdInfo, b: &#krate::DomainIdInfo) -> i8 {
           let result = #krate::utils::compare(a.ident.into_inner(), b.ident.into_inner());
           if result == 0 && (a.type_info as isize) != (b.type_info as isize) {
            panic!("Domain identifiers must have a consistent type in all its definitions");
           }
           result
        })
    };
    Ok(quote! {
        #[automatically_derived]
        impl #krate::Event for #name {
            const SCHEMA: #krate::EventSchema = #krate::EventSchema {
                events: &[#(#events,)*],
                events_info: #events_info,
                domain_ids: #impl_domain_ids_schema,
            };

            fn name(&self) -> &'static str {
                match #no_variants_deref self {
                   #(#impl_name)*
                }
            }

            fn domain_ids(&self) -> #krate::DomainIdSet {
                match #no_variants_deref self {
                    #(#impl_domain_ids)*
                 }
            }
        }
    })
}

/// Returns the single field of a tuple variant, rejecting variants that do not have exactly one.
fn payload_field<'a>(
    variant: &syn::Variant,
    fields: &'a syn::FieldsUnnamed,
) -> Result<&'a syn::Field> {
    let mut fields = fields.unnamed.iter();
    match (fields.next(), fields.next()) {
        (Some(field), None) => Ok(field),
        _ => Err(Error::new(
            variant.ident.span(),
            format!(
                "the tuple variant `{}` must have exactly one field, holding the payload of the event",
                variant.ident
            ),
        )),
    }
}

fn enum_unnamed_field_type(payload_field: &syn::Field) -> &syn::Type {
    if let syn::Type::Path(ref ty_path) = payload_field.ty {
        let last_segment = ty_path.path.segments.last().expect("one path segment");
        if last_segment.ident == "Box" {
            if let syn::PathArguments::AngleBracketed(AngleBracketedGenericArguments {
                ref args,
                ..
            }) = last_segment.arguments
            {
                // `Box<T>` and `Box<T, A>`: the payload is always the first argument.
                if let Some(syn::GenericArgument::Type(boxed_type)) = args.first() {
                    return boxed_type;
                }
            }
        }
    };
    &payload_field.ty
}

fn impl_struct(ast: &DeriveInput, data: &DataStruct) -> Result<TokenStream> {
    let krate = disintegrate_path();
    let name = ast.ident.clone();
    let impl_type = name.to_string();

    let identifiers_fields = data
        .fields
        .iter()
        .filter(|f| f.attrs.iter().any(|attr| attr.path() == ID));

    let identifiers_idents: Vec<_> = identifiers_fields
        .clone()
        .filter_map(|f| f.ident.as_ref())
        .collect();

    let identifiers_types: Vec<_> = identifiers_fields.clone().map(|f| f.ty.clone()).collect();

    reserved_identifier_names(&identifiers_idents)?;

    Ok(quote! {
        #[automatically_derived]
        impl #krate::Event for #name {
            const SCHEMA: #krate::EventSchema = #krate::EventSchema{
                events: &[#impl_type],
                events_info: &[&#krate::EventInfo{name: #impl_type, domain_ids: &[#(&#krate::ident!(##identifiers_idents),)*]}],
                domain_ids:&[#(&#krate::DomainIdInfo{ident: #krate::ident!(##identifiers_idents), type_info: <#identifiers_types as #krate::IntoIdentifierValue>::TYPE},)*]
            };

            fn name(&self) -> &'static str {
                #impl_type
            }

            fn domain_ids(&self) -> #krate::DomainIdSet {
                #krate::domain_ids!{#(#identifiers_idents: self.#identifiers_idents),*}
            }
        }
    })
}
