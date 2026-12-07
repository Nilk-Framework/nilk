//! Code generation for `rsx!`. Every node becomes an expression of type
//! `::nilk::VNode`. Generated method calls carry the span of the user's
//! tokens, so errors point at the offending element, prop or value.

use nilk_rsx::{Body, Element, Else, ForLoop, IfChain, Node, is_formatted, split_format};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit, LitStr};

pub fn expand(body: &Body) -> TokenStream {
    nodes(&body.nodes)
}

/// One node as-is, several as a fragment, none as `Empty`.
fn nodes(list: &[Node]) -> TokenStream {
    match list {
        [] => quote!(::nilk::VNode::Empty),
        [one] => node(one),
        many => {
            let items = many.iter().map(node);
            quote!(::nilk::VNode::fragment([#(#items),*]))
        }
    }
}

fn node(n: &Node) -> TokenStream {
    match n {
        Node::Element(e) => element(e),
        Node::Text(lit) => error(
            lit.span(),
            "text must be inside a `Text` element, e.g. `Text { \"...\" }`",
        ),
        Node::If(chain) => if_chain(chain),
        Node::For(f) => for_loop(f),
        Node::Expr(e) => quote_spanned!(e.span()=> ::nilk::IntoVNode::into_vnode(#e)),
    }
}

fn error(span: Span, msg: &str) -> TokenStream {
    syn::Error::new(span, msg).to_compile_error()
}

/// A string literal: `format!` if it interpolates, a plain `&str` otherwise.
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

fn attr_value(value: &Expr) -> TokenStream {
    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(lit), ..
        }) => string(lit),
        other => quote!(#other),
    }
}

fn element(e: &Element) -> TokenStream {
    match e.builtin() {
        Some(name) => builtin(e, name),
        None => component(e),
    }
}

fn builtin(e: &Element, name: &str) -> TokenStream {
    let ident = syn::Ident::new(name, e.span());
    let mut calls = Vec::new();
    for attr in &e.attrs {
        let method = &attr.name;
        let value = attr_value(&attr.value);
        calls.push(quote_spanned!(method.span()=> .#method(#value)));
    }
    if name == "Text" {
        let mut texts = Vec::new();
        for child in &e.children {
            match child {
                Node::Text(lit) => texts.push(lit),
                other => {
                    return error(node_span(other), "`Text` can only contain string literals");
                }
            }
        }
        match texts.as_slice() {
            [] => {}
            [one] => {
                let s = string(one);
                calls.push(quote!(.text(#s)));
            }
            many => {
                let parts = many.iter().map(|l| string(l));
                calls.push(quote!(.text([#(::std::string::String::from(#parts)),*].concat())));
            }
        }
    } else {
        for child in &e.children {
            let c = node(child);
            calls.push(quote!(.child(#c)));
        }
    }
    let span = e.span();
    quote_spanned!(span=> ::nilk::elements::#ident::new() #(#calls)* .build())
}

fn component(e: &Element) -> TokenStream {
    let path = &e.name;
    let span = e.span();
    let mut calls = Vec::new();
    let mut key = None;
    for attr in &e.attrs {
        if attr.is_key() {
            key = Some(attr_value(&attr.value));
            continue;
        }
        let method = &attr.name;
        let value = attr_value(&attr.value);
        calls.push(quote_spanned!(method.span()=> .#method(#value)));
    }
    if let Some(Node::Text(lit)) = e.children.iter().find(|c| matches!(c, Node::Text(_))) {
        let name = quote!(#path).to_string().replace(' ', "");
        return error(
            lit.span(),
            &format!(
                "`{name}` is not a built-in element ({}), so it is treated as a component, \
                 and components cannot take text children; put text in `Text {{ \"...\" }}`",
                nilk_rsx::BUILTIN_ELEMENTS.join(", ")
            ),
        );
    }
    if !e.children.is_empty() {
        let children = nodes(&e.children);
        calls.push(quote_spanned!(span=> .children(#children)));
    }
    let keyed = key.map(|k| quote!(.with_key(#k)));
    quote_spanned!(span=> {
        let __props = ::nilk::fc_to_builder(&#path) #(#calls)* .build();
        ::nilk::component(#path, __props) #keyed
    })
}

fn if_chain(chain: &IfChain) -> TokenStream {
    let cond = &chain.cond;
    let then = nodes(&chain.then);
    let otherwise = match &chain.otherwise {
        None => quote!(::nilk::VNode::Empty),
        Some(Else::If(next)) => if_chain(next),
        Some(Else::Block(list)) => nodes(list),
    };
    quote!(if #cond { #then } else { #otherwise })
}

fn for_loop(f: &ForLoop) -> TokenStream {
    let pat = &f.pat;
    let iter = &f.iter;
    let body = nodes(&f.body);
    quote! {
        ::nilk::VNode::fragment(
            ::std::iter::IntoIterator::into_iter(#iter).map(|#pat| #body)
        )
    }
}

fn node_span(n: &Node) -> Span {
    match n {
        Node::Element(e) => e.span(),
        Node::Text(l) => l.span(),
        Node::If(c) => c.cond.span(),
        Node::For(f) => f.pat.span(),
        Node::Expr(e) => e.span(),
    }
}
