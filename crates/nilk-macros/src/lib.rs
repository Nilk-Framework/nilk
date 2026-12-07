//! Procedural macros for Nilk. Use them through the `nilk` crate.

use proc_macro::TokenStream;

mod component;
mod rsx;

/// Declarative UI. See the `nilk` crate docs for the syntax.
#[proc_macro]
pub fn rsx(input: TokenStream) -> TokenStream {
    match syn::parse::<nilk_rsx::Body>(input) {
        Ok(body) => rsx::expand(&body).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Turns a function returning `Element` into a component with a generated
/// props struct and builder. See the `nilk` crate docs.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::TokenStream::from(attr)
                .into_iter()
                .next()
                .unwrap()
                .span(),
            "#[component] takes no arguments",
        )
        .to_compile_error()
        .into();
    }
    match syn::parse::<syn::ItemFn>(item) {
        Ok(f) => component::expand(f)
            .unwrap_or_else(|e| e.to_compile_error())
            .into(),
        Err(err) => err.to_compile_error().into(),
    }
}
