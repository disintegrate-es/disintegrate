use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::token::Comma;
use syn::{Data, DeriveInput, Error, Type};
use syn::{DataStruct, LitStr};

use crate::krate::disintegrate_path;
use crate::reserved_identifier_names;
use crate::symbol::{ID, RENAME, STATE_QUERY};

enum StateQueryOptionalArgs {
    Rename(LitStr),
}

impl Parse for StateQueryOptionalArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = input.parse::<Ident>()?;
        input.parse::<syn::token::Eq>()?;

        if name == RENAME {
            let value = input.parse::<LitStr>()?;
            return Ok(Self::Rename(value));
        }

        Err(Error::new(name.span(), "invalid argument"))
    }
}

struct StateQueryArgs {
    event: Type,
    optional_args: Vec<StateQueryOptionalArgs>,
}

impl Parse for StateQueryArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let event = input.parse::<Type>()?;

        let comma = input.parse::<Comma>().ok();

        let mut optional_args: Vec<StateQueryOptionalArgs> = vec![];
        if comma.is_some() {
            optional_args = input
                .parse_terminated(StateQueryOptionalArgs::parse, Comma)?
                .into_iter()
                .collect();
        }

        Ok(Self {
            event,
            optional_args,
        })
    }
}

pub fn state_query_inner(ast: &DeriveInput) -> Result<TokenStream, Error> {
    match ast.data {
        Data::Struct(ref data) => impl_struct(ast, data),
        Data::Enum(ref data) => Err(Error::new(
            data.enum_token.span,
            "`StateQuery` can only be derived for structs",
        )),
        Data::Union(ref data) => Err(Error::new(
            data.union_token.span,
            "`StateQuery` can only be derived for structs",
        )),
    }
}

fn impl_struct(ast: &DeriveInput, data: &DataStruct) -> syn::Result<TokenStream> {
    let krate = disintegrate_path();
    let state_query_ident = ast.ident.clone();
    let (impl_generics, ty_generics, where_clause) = ast.generics.split_for_impl();

    let state_query_attrs: Vec<_> = ast
        .attrs
        .iter()
        .filter(|attr| attr.path() == STATE_QUERY)
        .collect();

    if state_query_attrs.len() != 1 {
        return Err(Error::new(
            state_query_ident.span(),
            format!("expected a `{STATE_QUERY}` attribute"),
        ));
    }

    let state_query_attrs = state_query_attrs
        .first()
        .unwrap()
        .parse_args::<StateQueryArgs>()?;
    let event_type = state_query_attrs.event;
    let state_query_name = state_query_attrs
        .optional_args
        .iter()
        .map(|attrs| {
            let StateQueryOptionalArgs::Rename(rename) = attrs;
            rename.value()
        })
        .next_back()
        .unwrap_or_else(|| state_query_ident.to_string());

    let identifiers_fields: Vec<_> = data
        .fields
        .iter()
        .filter(|f| f.attrs.iter().any(|attr| attr.path() == ID))
        .flat_map(|f| f.ident.as_ref())
        .collect();

    reserved_identifier_names(&identifiers_fields)?;

    let state_query = if identifiers_fields.is_empty() {
        quote!(#krate::query!(#event_type))
    } else {
        quote!(#krate::query!(#event_type; #(#identifiers_fields == self.#identifiers_fields),*))
    };

    let generic_params = ast.generics.params.iter();
    let from_where_clause = match where_clause {
        Some(where_clause) => quote!(#where_clause,),
        None => quote!(where),
    };

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #krate::StateQuery for #state_query_ident #ty_generics #where_clause {
            const NAME: &'static str = #state_query_name;

            type Event = #event_type;

            fn query<ID: #krate::EventId>(&self) -> #krate::StreamQuery<ID, Self::Event> {
                #state_query
            }
        }

        #[automatically_derived]
        impl<ID, E, #(#generic_params,)*> From<#state_query_ident #ty_generics> for #krate::StreamQuery<ID, E>
        #from_where_clause
            ID: #krate::EventId,
            E: #krate::Event + Clone,
            <#state_query_ident #ty_generics as #krate::StateQuery>::Event: Into<E>
         {
            fn from(state: #state_query_ident #ty_generics) -> Self {
                #krate::StateQuery::query(&state).cast()
            }
        }

        #[automatically_derived]
        impl #impl_generics #state_query_ident #ty_generics #where_clause {
            pub fn exclude_events<ID: #krate::EventId>(&self, events: &'static [&'static str]) -> #krate::StreamQuery<ID, <Self as #krate::StateQuery>::Event> {
                #krate::StateQuery::query(self).exclude_events(events)
            }
        }

    })
}
