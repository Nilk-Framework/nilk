//! Procedural macros for Nilk. Use them through the `nilk` crate.

use proc_macro::TokenStream;

mod component;
mod hot;
mod stylesheet;
mod ui;

/// Flutter-style widget syntax that expands to builder calls.
/// See the `nilk` crate docs.
#[proc_macro]
pub fn ui(input: TokenStream) -> TokenStream {
    let first = first_span(&input);
    match syn::parse::<nilk_syntax::Body>(input) {
        Ok(body) => ui::expand(&body, first).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// React Native / JSX-style widget syntax: `<View style={..}>..</View>`.
/// Parsed into the same tree as `ui!`, so it expands to the same builder
/// calls. See the `nilk` crate docs.
#[proc_macro]
pub fn rsx(input: TokenStream) -> TokenStream {
    let first = first_span(&input);
    match syn::parse::<nilk_syntax::rsx::RsxBody>(input).and_then(|b| b.into_body()) {
        Ok(body) => ui::expand(&body, first).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// The span of a block's first token: where hot reload finds the block.
fn first_span(input: &TokenStream) -> Option<proc_macro2::Span> {
    proc_macro2::TokenStream::from(input.clone())
        .into_iter()
        .next()
        .map(|t| t.span())
}

/// React Native's `StyleSheet.create`:
/// `StyleSheet! { styles { container: { gap: 12 } } }` declares a static
/// `styles` whose fields are `nilk::Style`s (`styles.container`).
#[proc_macro]
#[allow(non_snake_case)]
pub fn StyleSheet(input: TokenStream) -> TokenStream {
    stylesheet::expand(input.into()).into()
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
