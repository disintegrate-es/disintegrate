use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    bracketed, parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    token::Comma,
    Attribute, Data, DeriveInput, Error, Field, Ident, Path, Result, Token, Variant,
};

pub struct QueryArgs {
    name: Ident,
    variants: Vec<Ident>,
    /// Extra traits to derive on the generated enum, from an optional `derive(..)` argument.
    derives: Vec<Path>,
}

impl Parse for QueryArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = input.parse::<Ident>()?;

        input.parse::<Comma>()?;

        let content;
        bracketed!(content in input);
        let variants: Punctuated<Ident, Comma> =
            content.parse_terminated(Ident::parse, Token![,])?;

        let mut derives = vec![];
        if input.parse::<Comma>().is_ok() && !input.is_empty() {
            let keyword = input.parse::<Ident>()?;
            if keyword != "derive" {
                return Err(Error::new(
                    keyword.span(),
                    "expected `derive(..)` as the third argument of `stream`",
                ));
            }
            let content;
            parenthesized!(content in input);
            derives = content
                .parse_terminated(Path::parse, Token![,])?
                .into_iter()
                .collect();
        }

        Ok(Self {
            name,
            variants: variants.into_iter().collect(),
            derives,
        })
    }
}

fn derive_attr(path: Path) -> Attribute {
    syn::parse_quote!(#[derive(#path)])
}

pub fn streams(ast: &DeriveInput) -> Result<Vec<DeriveInput>> {
    ast.attrs
        .iter()
        .filter(|attr| attr.path().is_ident("stream"))
        .map(|g| {
            let args: QueryArgs = g.parse_args()?;
            let stream_ident = args.name;
            let selected_variants: Vec<_> = args.variants;

            let event_data = match ast.data {
                Data::Enum(ref enum_data) => Ok(enum_data),
                _ => Err(Error::new(
                    stream_ident.span(),
                    "Can only derive from an enum",
                )),
            }?;

            // Reject variants that do not exist, otherwise a typo silently produces a
            // stream that is missing an event.
            for selected in &selected_variants {
                if !event_data.variants.iter().any(|v| &v.ident == selected) {
                    return Err(Error::new(
                        selected.span(),
                        format!("the variant `{selected}` does not exist in `{}`", ast.ident),
                    ));
                }
            }

            if selected_variants.is_empty() {
                return Err(Error::new(
                    stream_ident.span(),
                    format!("the stream `{stream_ident}` must select at least one variant"),
                ));
            }

            let mut stream_data = event_data.clone();
            stream_data.variants = event_data
                .variants
                .iter()
                .filter(|variant| selected_variants.contains(&variant.ident))
                .cloned()
                .collect();

            let mut stream = ast.clone();
            stream.ident = stream_ident;
            stream.data = Data::Enum(stream_data);
            // The attributes of the parent enum are not carried over: its derives are
            // replaced by the ones `impl_stream` generates, and any helper attribute they
            // come with would be left without its derive.
            stream.attrs = args.derives.into_iter().map(derive_attr).collect();

            Ok(stream)
        })
        .collect()
}

pub fn impl_stream(parent: &DeriveInput, stream: &DeriveInput) -> Result<TokenStream> {
    let mut stream = stream.clone();
    let stream_ident = &stream.ident;
    let parent_ident = &parent.ident;

    let error = format_ident!("{stream_ident}ConvertError");

    let stream_data = match stream.data {
        Data::Enum(ref mut enum_data) => Ok(enum_data),
        _ => Err(Error::new(
            stream_ident.span(),
            "Can only derive from an enum",
        )),
    }?;

    stream_data
        .variants
        .iter_mut()
        .for_each(|variant| match &mut variant.fields {
            syn::Fields::Named(fields) => {
                fields.named.iter_mut().for_each(|f| f.attrs = vec![]);
            }
            syn::Fields::Unnamed(_) => (),
            syn::Fields::Unit => (),
        });

    let pats: Vec<TokenStream> = stream_data
        .variants
        .iter()
        .map(variant_to_unary_pat)
        .collect();

    let from_stream_arms = pats
        .iter()
        .map(|pat| quote!(#stream_ident::#pat => #parent_ident::#pat));

    let try_from_event_arms = pats
        .iter()
        .map(|pat| quote!(#parent_ident::#pat => std::result::Result::Ok(#stream_ident::#pat)));

    let vis = &stream.vis;
    let (_stream_impl, stream_ty, _stream_where) = stream.generics.split_for_impl();

    let (event_impl, event_ty, event_where) = parent.generics.split_for_impl();

    Ok(quote! {
        #[allow(clippy::enum_variant_names)]
        #[derive(Clone, Debug, PartialEq)]
        #stream

        #[derive(Copy, Clone, Debug)]
        #vis struct #error;

        impl std::fmt::Display for #error {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(self, f)
            }
        }

        impl std::error::Error for #error {}

        #[automatically_derived]
        impl #event_impl std::convert::From<#stream_ident #stream_ty> for #parent_ident #event_ty #event_where {
            fn from(child: #stream_ident #stream_ty) -> Self {
                match child {
                    #(#from_stream_arms,)*
                }
            }
        }

        #[automatically_derived]
        impl #event_impl std::convert::TryFrom<#parent_ident #event_ty> for #stream_ident #stream_ty #event_where {
            type Error = #error;

            fn try_from(parent: #parent_ident #event_ty) -> std::result::Result<Self, Self::Error> {
                // The wildcard is unreachable when the stream selects every variant of the
                // parent enum, which is a legitimate way to declare a stream.
                #[allow(unreachable_patterns)]
                match parent {
                    #(#try_from_event_arms,)*
                    _ => std::result::Result::Err(#error)
                }
            }
        }
    })
}

fn variant_to_unary_pat(variant: &Variant) -> TokenStream {
    let ident = &variant.ident;

    match &variant.fields {
        syn::Fields::Named(named) => {
            let vars: Punctuated<Ident, Token![,]> = named.named.iter().map(snake_case).collect();
            quote!(#ident{#vars})
        }
        syn::Fields::Unnamed(unnamed) => {
            let vars: Punctuated<Ident, Token![,]> = unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(idx, _)| format_ident!("var{idx}"))
                .collect();
            quote!(#ident(#vars))
        }
        syn::Fields::Unit => quote!(#ident),
    }
}

/// Builds the binding name of a named field. Only called for `Fields::Named`, so the field
/// always has an identifier.
fn snake_case(field: &Field) -> Ident {
    let ident = field
        .ident
        .as_ref()
        .expect("a named field always has an identifier");
    Ident::new(&ident.to_string().to_snake_case(), ident.span())
}
