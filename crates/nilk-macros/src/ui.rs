//! Code generation for `ui!` and `text!`. Every widget call becomes builder
//! calls: `Name::new(positional..)` then `.named(value)` per named argument.
//! Generated tokens carry the user's spans, so unknown widgets and
//! arguments and type errors are reported at the exact token.
//!
//! Each block is generated twice, inside `nilk::__private::hot_block!`: the
//! plain version, used without nilk's `hot-reload` feature, and a version
//! that asks for a hot-reload patch first (see [`crate::hot`]).

use nilk_syntax::{
    ArgValue, Body, Else, ForItem, IfItem, Item, Value, WidgetCall, is_formatted, split_format,
};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit, LitStr, Token};

/// `first`: the span of the block's first token (its hot-reload site).
pub fn expand(body: &Body, first: Option<Span>) -> TokenStream {
    let plain = Gen { hot: false }.body(body);
    let Some(first) = first else {
        return plain;
    };
    let hot = crate::hot::block(&body.widgets, first, Gen { hot: true }.body(body));
    quote!(::nilk::__private::hot_block!({ #hot } { #plain }))
}

/// The plain code generator. With `hot`, closure bodies in widget syntax
/// (blocks of their own) look for patches too.
#[derive(Clone, Copy)]
pub struct Gen {
    pub hot: bool,
}

impl Gen {
    fn body(self, body: &Body) -> TokenStream {
        match body.widgets.as_slice() {
            [one] => self.as_widget(one),
            many => {
                let ws = many.iter().map(|w| self.as_widget(w));
                quote!(::nilk::__private::widget(::std::vec![#(#ws),*]))
            }
        }
    }

    /// The builder expression for a widget call.
    pub fn builder(self, w: &WidgetCall) -> TokenStream {
        let positional = w.positional.iter().map(|v| self.value(v));
        let mut calls = Vec::new();
        for arg in &w.named {
            let method = &arg.name;
            let v = match &arg.value {
                ArgValue::Children(items) => {
                    let items = items.iter().map(|i| self.item(i));
                    quote!([#(#items),*])
                }
                ArgValue::Child(list) => self.items(list),
                ArgValue::Value(v) => self.value(v),
            };
            calls.push(quote_spanned!(method.span()=> .#method(#v)));
        }
        let ctor = ctor(w);
        quote_spanned!(w.span()=> #ctor(#(#positional),*) #(#calls)*)
    }

    /// A widget call converted to `Widget`.
    pub fn as_widget(self, w: &WidgetCall) -> TokenStream {
        let b = self.builder(w);
        quote_spanned!(w.span()=> ::nilk::__private::widget(#b))
    }

    pub fn value(self, v: &Value) -> TokenStream {
        match v {
            // Passed as the builder itself; setters take `impl Into<Widget>`.
            Value::Widget(w) => self.builder(w),
            Value::Closure(c) => {
                let capture = &c.capture;
                let inputs = &c.inputs;
                let body = if self.hot {
                    crate::hot::closure_body(&c.body, self.as_widget(&c.body))
                } else {
                    self.builder(&c.body)
                };
                quote!(#capture |#(#inputs),*| #body)
            }
            Value::Expr(e) => expr(e),
        }
    }

    /// One entry of `children: [...]`, as a `Widget`.
    fn item(self, i: &Item) -> TokenStream {
        match i {
            Item::Widget(w) => self.as_widget(w),
            Item::Expr(e) => {
                let e = expr(e);
                quote_spanned!(e.span()=> ::nilk::__private::widget(#e))
            }
            Item::If(c) => self.if_item(c),
            Item::For(f) => self.for_item(f),
        }
    }

    /// Several items as one `Widget`: itself, a fragment, or `Empty`.
    fn items(self, list: &[Item]) -> TokenStream {
        match list {
            [] => quote!(::nilk::Widget::Empty),
            [one] => self.item(one),
            many => {
                let ws = many.iter().map(|i| self.item(i));
                quote!(::nilk::__private::widget(::std::vec![#(#ws),*]))
            }
        }
    }

    fn if_item(self, c: &IfItem) -> TokenStream {
        let cond = &c.cond;
        let then = self.items(&c.then);
        let otherwise = match &c.otherwise {
            None => quote!(::nilk::Widget::Empty),
            Some(Else::If(next)) => self.if_item(next),
            Some(Else::Block(list)) => self.items(list),
        };
        quote!(if #cond { #then } else { #otherwise })
    }

    fn for_item(self, f: &ForItem) -> TokenStream {
        let pat = &f.pat;
        let iter = &f.iter;
        let body = self.items(&f.body);
        quote! {
            ::nilk::__private::widget(
                ::std::iter::IntoIterator::into_iter(#iter)
                    .map(|#pat| #body)
                    .collect::<::std::vec::Vec<::nilk::Widget>>()
            )
        }
    }
}

/// `Name::new` or `Name::ctor`.
pub fn ctor(w: &WidgetCall) -> TokenStream {
    let name = &w.name;
    if w.constructor().is_some() {
        quote_spanned!(w.span()=> #name)
    } else {
        quote_spanned!(w.span()=> #name::new)
    }
}

/// An expression, with string literals interpolated.
pub fn expr(e: &Expr) -> TokenStream {
    match e {
        Expr::Lit(ExprLit {
            lit: Lit::Str(lit), ..
        }) => string(lit),
        other => quote!(#other),
    }
}

/// A `&str` literal, or `format!` if it interpolates.
fn string(lit: &LitStr) -> TokenStream {
    if !is_formatted(lit) {
        return quote!(#lit);
    }
    match split_format(lit) {
        Ok((fmt, args)) => {
            // Keep the user's span so implicit captures (`{count}`) resolve
            // at the call site.
            let fmt = LitStr::new(&fmt, lit.span());
            quote_spanned!(lit.span()=> ::std::format!(#fmt #(, #args)*))
        }
        Err(err) => err.to_compile_error(),
    }
}

/// `text!("...")` / `text!("...", args..)`.
pub fn text(input: TokenStream) -> TokenStream {
    let args = match Punctuated::<Expr, Token![,]>::parse_terminated.parse2(input) {
        Ok(args) => args,
        Err(e) => return e.to_compile_error(),
    };
    let mut iter = args.iter();
    let Some(Expr::Lit(ExprLit {
        lit: Lit::Str(lit), ..
    })) = iter.next()
    else {
        return syn::Error::new(
            Span::call_site(),
            "text! expects a string literal: text!(\"Count: {count}\")",
        )
        .to_compile_error();
    };
    let rest: Vec<_> = iter.collect();
    let content = if rest.is_empty() {
        string(lit)
    } else {
        quote_spanned!(lit.span()=> ::std::format!(#lit, #(#rest),*))
    };
    quote_spanned!(lit.span()=> ::nilk::Text::new(#content))
}
