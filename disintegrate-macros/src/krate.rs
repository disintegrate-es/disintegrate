use proc_macro2::{Span, TokenStream};
use proc_macro_crate::{crate_name, FoundCrate};
use quote::quote;
use syn::Ident;

/// Resolves the path of the `disintegrate` crate as it is known to the crate being compiled.
///
/// This makes the derives work when `disintegrate` is renamed in `Cargo.toml`, for example
/// `disintegrate = { package = "disintegrate", ... }` under a different key.
pub fn disintegrate_path() -> TokenStream {
    match crate_name("disintegrate") {
        Ok(FoundCrate::Itself) => quote!(crate),
        Ok(FoundCrate::Name(name)) => {
            let ident = Ident::new(&name, Span::call_site());
            quote!(::#ident)
        }
        // The crate is not a direct dependency: fall back to the default name, so that the
        // error the user gets points at the missing dependency instead of at this macro.
        Err(_) => quote!(::disintegrate),
    }
}
