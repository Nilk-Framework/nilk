//! `StyleSheet!`: React Native's `StyleSheet.create`, as a static whose
//! fields are `nilk::Style`s.
//!
//! ```text
//! StyleSheet! {
//!     pub? name {
//!         entry: { property: value, ... },
//!         ...
//!     }
//!     ...more sheets
//! }
//! ```
//!
//! Each `property: value` becomes the `Style` setter call `.property(value)`,
//! so an unknown property or a wrong value type is reported at that token.
//!
//! With nilk's `hot-reload` feature the static is a `hot::Sheet`, made
//! again whenever `cargo nilk` sends new patches: the whole macro is one
//! block whose calls are the entries (`sheet::entry`), in order, with the
//! properties as their arguments.

use nilk_hot::Site;
use nilk_syntax::hot::{identity_sheet_patch, literal};
use nilk_syntax::stylesheet::{Sheet, Sheets};
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;

pub fn expand(input: TokenStream) -> TokenStream {
    let first = input
        .clone()
        .into_iter()
        .next()
        .map_or_else(Span::call_site, |t| t.span());
    let sheets = match syn::parse2::<Sheets>(input) {
        Ok(s) => s,
        Err(e) => return e.to_compile_error(),
    };
    let plain = plain(&sheets);
    let hot = hot(&sheets, first);
    quote!(::nilk::__private::hot_block! { { #hot } { #plain } })
}

fn struct_def(sheet: &Sheet) -> (syn::Ident, TokenStream) {
    let Sheet { vis, name, entries } = sheet;
    let ty = format_ident!("__NilkStyleSheet_{}", name);
    let fields = entries.iter().map(|e| &e.name);
    let def = quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code)]
        #vis struct #ty {
            #(pub #fields: ::nilk::Style,)*
        }
    };
    (ty, def)
}

/// The compiled value of each entry, by field.
fn compiled_values(sheet: &Sheet) -> Vec<TokenStream> {
    sheet
        .entries
        .iter()
        .map(|e| {
            let field = &e.name;
            let calls = e
                .props
                .iter()
                .map(|(prop, value)| quote_spanned!(prop.span()=> .#prop(#value)));
            quote!(#field: ::nilk::Style::new() #(#calls)*)
        })
        .collect()
}

fn plain(sheets: &Sheets) -> TokenStream {
    let mut out = TokenStream::new();
    for sheet in &sheets.0 {
        let (ty, def) = struct_def(sheet);
        let (vis, name) = (&sheet.vis, &sheet.name);
        let values = compiled_values(sheet);
        out.extend(quote! {
            #def

            #[allow(non_upper_case_globals)]
            #vis static #name: ::std::sync::LazyLock<#ty> =
                ::std::sync::LazyLock::new(|| #ty { #(#values,)* });
        });
    }
    out
}

fn hot(sheets: &Sheets, first: Span) -> TokenStream {
    let start = first.start();
    let (line, column) = (start.line as u32, start.column as u32);
    let site = Site {
        file: String::new(),
        line,
        column,
    };
    let identity = identity_sheet_patch(site, &sheets.calls())
        .and_then(|p| serde_json::to_string(&p).ok())
        .unwrap_or_default();
    let mut out = TokenStream::new();
    let mut index = 0u32;
    for sheet in &sheets.0 {
        let (ty, def) = struct_def(sheet);
        let (vis, name) = (&sheet.vis, &sheet.name);
        let compiled = compiled_values(sheet);
        let patched = sheet.entries.iter().map(|e| {
            let field = &e.name;
            let i = index;
            index += 1;
            let calls = e.props.iter().map(|(prop, value)| {
                let name = prop.to_string();
                let v = quote!(__c.named(#name));
                let v = match literal(value) {
                    Some(nilk_syntax::hot::LitValue::Value(_)) => {
                        crate::hot::value(quote!(#value), v)
                    }
                    Some(l) if !l.is_formatted() => {
                        quote_spanned!(value.span()=> ::nilk::__private::hot::lit(#value, #v))
                    }
                    _ => quote!(#value),
                };
                quote_spanned!(prop.span()=> let __b = __b.#prop(#v);)
            });
            quote! {
                #field: match __s.call(#i) {
                    ::core::option::Option::Some(__c) => {
                        let __b = ::nilk::Style::new();
                        #(#calls)*
                        ::nilk::__private::hot::extra(__b, &__c)
                    }
                    ::core::option::Option::None => compiled.#field,
                }
            }
        });
        out.extend(quote! {
            #def

            #[allow(non_upper_case_globals)]
            #vis static #name: ::nilk::__private::hot::Sheet<#ty> =
                ::nilk::__private::hot::Sheet::new(|| {
                    let compiled = #ty { #(#compiled,)* };
                    match ::nilk::__private::hot::lookup(::core::file!(), #line, #column, #identity) {
                        ::core::option::Option::Some(__p) => {
                            let __s = ::nilk::__private::hot::Scope::new(&__p);
                            #ty { #(#patched,)* }
                        }
                        ::core::option::Option::None => compiled,
                    }
                });
        });
    }
    out
}
