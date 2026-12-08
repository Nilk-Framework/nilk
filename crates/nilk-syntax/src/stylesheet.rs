//! `StyleSheet! { styles { container: { gap: 12 } } }`: one or more named
//! sheets of entries, each a list of `Style` properties.
//!
//! For hot reload a sheet is a block whose root calls are its entries,
//! named `sheet::entry`, with the properties as named arguments (see
//! [`Sheets::calls`]).

use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, Path, PathSegment, Token, Visibility, braced};

use crate::{ArgValue, NamedArg, Value, WidgetCall};

pub struct Sheets(pub Vec<Sheet>);

pub struct Sheet {
    pub vis: Visibility,
    pub name: Ident,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    pub name: Ident,
    pub props: Vec<(Ident, Expr)>,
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

impl Sheets {
    /// Every entry of every sheet, in order, as a call `sheet::entry(prop:
    /// value, ..)`.
    pub fn calls(&self) -> Vec<WidgetCall> {
        let mut calls = Vec::new();
        for sheet in &self.0 {
            for entry in &sheet.entries {
                let mut segments = Punctuated::new();
                segments.push(PathSegment::from(sheet.name.clone()));
                segments.push(PathSegment::from(entry.name.clone()));
                calls.push(WidgetCall {
                    name: Path {
                        leading_colon: None,
                        segments,
                    },
                    positional: Vec::new(),
                    named: entry
                        .props
                        .iter()
                        .map(|(prop, value)| NamedArg {
                            name: prop.clone(),
                            value: ArgValue::Value(Value::Expr(value.clone())),
                        })
                        .collect(),
                });
            }
        }
        calls
    }
}
