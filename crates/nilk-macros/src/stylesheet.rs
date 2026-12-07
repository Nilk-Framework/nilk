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

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Ident, Token, Visibility, braced};

struct Sheets(Vec<Sheet>);

struct Sheet {
    vis: Visibility,
    name: Ident,
    entries: Vec<Entry>,
}

struct Entry {
    name: Ident,
    props: Vec<(Ident, Expr)>,
}

impl Parse for Sheets {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut sheets = Vec::new();
        while !input.is_empty() {
            sheets.push(input.parse()?);
        }
        if sheets.is_empty() {
            return Err(input.error(
                "expected a style sheet: `StyleSheet! { styles { container: { gap: 12 } } }`",
            ));
        }
        Ok(Sheets(sheets))
    }
}

impl Parse for Sheet {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let vis: Visibility = input.parse()?;
        let name: Ident = input.parse()?;
        let content;
        braced!(content in input);
        let mut entries: Vec<Entry> = Vec::new();
        while !content.is_empty() {
            let entry: Entry = content.parse()?;
            if entries.iter().any(|e| e.name == entry.name) {
                return Err(syn::Error::new(
                    entry.name.span(),
                    format!("`{}` is defined twice", entry.name),
                ));
            }
            entries.push(entry);
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(Sheet { vis, name, entries })
    }
}

impl Parse for Entry {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name: Ident = input.parse()?;
        input.parse::<Token![:]>()?;
        let content;
        braced!(content in input);
        let mut props: Vec<(Ident, Expr)> = Vec::new();
        while !content.is_empty() {
            let prop: Ident = content.parse()?;
            content.parse::<Token![:]>()?;
            let value: Expr = content.parse()?;
            if props.iter().any(|(p, _)| *p == prop) {
                return Err(syn::Error::new(
                    prop.span(),
                    format!("`{prop}` is given twice"),
                ));
            }
            props.push((prop, value));
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(Entry { name, props })
    }
}

pub fn expand(input: TokenStream) -> TokenStream {
    let sheets = match syn::parse2::<Sheets>(input) {
        Ok(s) => s,
        Err(e) => return e.to_compile_error(),
    };
    let mut out = TokenStream::new();
    for sheet in sheets.0 {
        let Sheet { vis, name, entries } = sheet;
        let ty = format_ident!("__NilkStyleSheet_{}", name);
        let fields = entries.iter().map(|e| &e.name);
        let values = entries.iter().map(|e| {
            let field = &e.name;
            let calls = e
                .props
                .iter()
                .map(|(prop, value)| quote_spanned!(prop.span()=> .#prop(#value)));
            quote!(#field: ::nilk::Style::new() #(#calls)*)
        });
        out.extend(quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types, dead_code)]
            #vis struct #ty {
                #(pub #fields: ::nilk::Style,)*
            }

            #[allow(non_upper_case_globals)]
            #vis static #name: ::std::sync::LazyLock<#ty> =
                ::std::sync::LazyLock::new(|| #ty { #(#values,)* });
        });
    }
    out
}
