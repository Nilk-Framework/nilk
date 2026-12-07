//! Procedural macros for Nilk. Use them through the `nilk` crate.

use proc_macro::TokenStream;

mod component;
mod ui;

/// Flutter-style widget syntax that expands to builder calls.
/// See the `nilk` crate docs.
#[proc_macro]
pub fn ui(input: TokenStream) -> TokenStream {
    match syn::parse::<nilk_syntax::Body>(input) {
        Ok(body) => ui::expand(&body).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// `text!("Count: {count}")` is `Text::new(format!(...))`, with the same
/// interpolation as `ui!` strings (`{expr}` works too). Extra arguments are
/// passed to `format!` as-is: `text!("{} items", n)`.
#[proc_macro]
pub fn text(input: TokenStream) -> TokenStream {
    ui::text(input.into()).into()
}

/// Turns a function returning `Widget` into a component that is used like
/// a built-in widget: `Counter::new().start(3)` or `Counter(start: 3)` in
/// `ui!`. See the `nilk` crate docs.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Some(tt) = proc_macro2::TokenStream::from(attr).into_iter().next() {
        return syn::Error::new(tt.span(), "#[component] takes no arguments")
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
