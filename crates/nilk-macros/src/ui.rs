//! Code generation for `ui!` and `text!`. Every widget call becomes builder
//! calls: `Name::new(positional..)` then `.named(value)` per named argument.
//! Generated tokens carry the user's spans, so unknown widgets and
//! arguments and type errors are reported at the exact token.

use nilk_syntax::{
    ArgValue, Body, Else, ForItem, IfItem, Item, Value, WidgetCall, is_formatted, split_format,
};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit, LitStr, Token};

pub fn expand(body: &Body) -> TokenStream {
    match body.widgets.as_slice() {
        [one] => as_widget(one),
        many => {
            let ws = many.iter().map(as_widget);
            quote!(::nilk::__private::widget(::std::vec![#(#ws),*]))
        }
    }
}

/// The builder expression for a widget call.
fn builder(w: &WidgetCall) -> TokenStream {
    let name = &w.name;
    let span = w.span();
    let positional = w.positional.iter().map(value);
    let mut calls = Vec::new();
    for arg in &w.named {
        let method = &arg.name;
        let v = match &arg.value {
            ArgValue::Children(items) => {
                let items = items.iter().map(item);
                quote!([#(#items),*])
            }
            ArgValue::Child(list) => items(list),
            ArgValue::Value(v) => value(v),
        };
        calls.push(quote_spanned!(method.span()=> .#method(#v)));
    }
    if w.constructor().is_some() {
        quote_spanned!(span=> #name(#(#positional),*) #(#calls)*)
    } else {
        quote_spanned!(span=> #name::new(#(#positional),*) #(#calls)*)
    }
}

/// A widget call converted to `Widget`.
fn as_widget(w: &WidgetCall) -> TokenStream {
    let b = builder(w);
    quote_spanned!(w.span()=> ::nilk::__private::widget(#b))
}

fn value(v: &Value) -> TokenStream {
    match v {
        // Passed as the builder itself; setters take `impl Into<Widget>`.
        Value::Widget(w) => builder(w),
        Value::Closure(c) => {
            let capture = &c.capture;
            let inputs = &c.inputs;
            let body = builder(&c.body);
            quote!(#capture |#(#inputs),*| #body)
        }
        Value::Expr(e) => expr(e),
    }
}

/// An expression, with string literals interpolated.
fn expr(e: &Expr) -> TokenStream {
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

/// One entry of `children: [...]`, as a `Widget`.
fn item(i: &Item) -> TokenStream {
    match i {
        Item::Widget(w) => as_widget(w),
        Item::Expr(e) => {
            let e = expr(e);
            quote_spanned!(e.span()=> ::nilk::__private::widget(#e))
        }
        Item::If(c) => if_item(c),
        Item::For(f) => for_item(f),
    }
}

/// Several items as one `Widget`: itself, a fragment, or `Empty`.
fn items(list: &[Item]) -> TokenStream {
    match list {
        [] => quote!(::nilk::Widget::Empty),
        [one] => item(one),
        many => {
            let ws = many.iter().map(item);
            quote!(::nilk::__private::widget(::std::vec![#(#ws),*]))
        }
    }
}

fn if_item(c: &IfItem) -> TokenStream {
    let cond = &c.cond;
    let then = items(&c.then);
    let otherwise = match &c.otherwise {
        None => quote!(::nilk::Widget::Empty),
        Some(Else::If(next)) => if_item(next),
        Some(Else::Block(list)) => items(list),
    };
    quote!(if #cond { #then } else { #otherwise })
}

fn for_item(f: &ForItem) -> TokenStream {
    let pat = &f.pat;
    let iter = &f.iter;
    let body = items(&f.body);
    quote! {
        ::nilk::__private::widget(
            ::std::iter::IntoIterator::into_iter(#iter)
                .map(|#pat| #body)
                .collect::<::std::vec::Vec<::nilk::Widget>>()
        )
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
