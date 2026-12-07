//! The `rsx!` syntax tree and its parser.
//!
//! This is a plain library (not a proc-macro crate) so that both
//! `nilk-macros` and, later, the hot-reload runtime can parse the same
//! syntax: `syn::parse_str::<nilk_rsx::Body>(source)`.
//!
//! ```text
//! body    := node*
//! node    := element | "string" | if | for | { expr }
//! element := Path { (attr | node) ,? ... }
//! attr    := ident : expr
//! if      := if expr { body } (else if ... | else { body })?
//! for     := for pat in expr { body }
//! ```

use proc_macro2::Span;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, Ident, LitStr, Pat, Path, Token, braced, token};

/// Elements provided by the framework (everything else is a component).
pub const BUILTIN_ELEMENTS: &[&str] = &["View", "Text", "Button"];

/// The contents of an `rsx! { ... }` invocation.
#[derive(Debug)]
pub struct Body {
    pub nodes: Vec<Node>,
}

#[derive(Debug)]
pub enum Node {
    Element(Element),
    /// A string literal, possibly with `{interpolation}` like `format!`.
    Text(LitStr),
    If(IfChain),
    For(ForLoop),
    /// `{ expr }`: any `IntoVNode` value.
    Expr(Expr),
}

#[derive(Debug)]
pub struct Element {
    pub name: Path,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

impl Element {
    /// `Some("View")` etc. for built-in elements.
    pub fn builtin(&self) -> Option<&'static str> {
        let ident = self.name.get_ident()?;
        BUILTIN_ELEMENTS.iter().copied().find(|b| ident == b)
    }

    pub fn span(&self) -> Span {
        self.name.span()
    }
}

#[derive(Debug)]
pub struct Attr {
    pub name: Ident,
    pub value: Expr,
}

impl Attr {
    pub fn is_key(&self) -> bool {
        self.name == "key"
    }
}

#[derive(Debug)]
pub struct IfChain {
    pub cond: Expr,
    pub then: Vec<Node>,
    pub otherwise: Option<Else>,
}

#[derive(Debug)]
pub enum Else {
    If(Box<IfChain>),
    Block(Vec<Node>),
}

#[derive(Debug)]
pub struct ForLoop {
    pub pat: Pat,
    pub iter: Expr,
    pub body: Vec<Node>,
}

impl Parse for Body {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut nodes = Vec::new();
        while !input.is_empty() {
            nodes.push(input.parse()?);
            let _ = input.parse::<Option<Token![,]>>()?;
        }
        Ok(Body { nodes })
    }
}

fn parse_block(input: ParseStream) -> syn::Result<Vec<Node>> {
    let content;
    braced!(content in input);
    Ok(content.parse::<Body>()?.nodes)
}

impl Parse for Node {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![if]) {
            return input.parse().map(Node::If);
        }
        if input.peek(Token![for]) {
            return input.parse().map(Node::For);
        }
        if input.peek(LitStr) {
            return input.parse().map(Node::Text);
        }
        if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            return content.parse().map(Node::Expr);
        }
        if input.peek(Ident) || input.peek(Token![::]) {
            return input.parse().map(Node::Element);
        }
        Err(input.error(
            "expected an element (`View { .. }`), a string, `if`, `for` or `{ expression }`",
        ))
    }
}

impl Parse for Element {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name: Path = input.parse()?;
        let content;
        braced!(content in input);
        let mut attrs = Vec::new();
        let mut children = Vec::new();
        while !content.is_empty() {
            let is_attr =
                content.peek(Ident) && content.peek2(Token![:]) && !content.peek2(Token![::]);
            if is_attr {
                let name: Ident = content.parse()?;
                content.parse::<Token![:]>()?;
                let value: Expr = content.parse()?;
                if !children.is_empty() {
                    return Err(syn::Error::new(
                        name.span(),
                        "attributes must come before children",
                    ));
                }
                if attrs.iter().any(|a: &Attr| a.name == name) {
                    return Err(syn::Error::new(
                        name.span(),
                        format!("duplicate attribute `{name}`"),
                    ));
                }
                attrs.push(Attr { name, value });
            } else {
                children.push(content.parse()?);
            }
            let _ = content.parse::<Option<Token![,]>>()?;
        }
        Ok(Element {
            name,
            attrs,
            children,
        })
    }
}

impl Parse for IfChain {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![if]>()?;
        let cond = Expr::parse_without_eager_brace(input)?;
        let then = parse_block(input)?;
        let otherwise = if input.parse::<Option<Token![else]>>()?.is_some() {
            if input.peek(Token![if]) {
                Some(Else::If(Box::new(input.parse()?)))
            } else {
                Some(Else::Block(parse_block(input)?))
            }
        } else {
            None
        };
        Ok(IfChain {
            cond,
            then,
            otherwise,
        })
    }
}

impl Parse for ForLoop {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![for]>()?;
        let pat = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Token![in]>()?;
        let iter = Expr::parse_without_eager_brace(input)?;
        let body = parse_block(input)?;
        Ok(ForLoop { pat, iter, body })
    }
}

/// Whether a string literal needs `format!` (contains `{`).
pub fn is_formatted(lit: &LitStr) -> bool {
    lit.value().contains('{')
}

/// Splits an interpolated string into a `format!` string and positional
/// arguments. Like `format!`, `{name}` and `{name:spec}` capture variables;
/// unlike it, any expression works too: `{item.label}`, `{items.len()}`.
/// Those are replaced by `{}` / `{:spec}` and returned as arguments.
pub fn split_format(lit: &LitStr) -> syn::Result<(String, Vec<Expr>)> {
    let src = lit.value();
    let mut out = String::with_capacity(src.len());
    let mut args = Vec::new();
    let mut chars = src.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if matches!(chars.peek(), Some((_, '{'))) => {
                chars.next();
                out.push_str("{{");
            }
            '}' if matches!(chars.peek(), Some((_, '}'))) => {
                chars.next();
                out.push_str("}}");
            }
            '{' => {
                let start = i + 1;
                let mut depth = 0;
                let mut end = None;
                for (j, c) in chars.by_ref() {
                    match c {
                        '{' => depth += 1,
                        '}' if depth == 0 => {
                            end = Some(j);
                            break;
                        }
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                let end =
                    end.ok_or_else(|| syn::Error::new(lit.span(), "unclosed `{` in string"))?;
                let inner = &src[start..end];
                let (expr, spec) = split_spec(inner);
                let trimmed = expr.trim();
                let simple = trimmed.is_empty()
                    || trimmed.chars().all(|c| c.is_ascii_digit())
                    || syn::parse_str::<Ident>(trimmed).is_ok();
                if simple {
                    out.push('{');
                    out.push_str(inner);
                    out.push('}');
                } else {
                    let mut e: Expr = syn::parse_str(trimmed).map_err(|err| {
                        syn::Error::new(
                            lit.span(),
                            format!("invalid expression `{trimmed}` in string: {err}"),
                        )
                    })?;
                    set_span(&mut e, lit.span());
                    args.push(e);
                    out.push('{');
                    if let Some(spec) = spec {
                        out.push(':');
                        out.push_str(spec);
                    }
                    out.push('}');
                }
            }
            '}' => {
                return Err(syn::Error::new(
                    lit.span(),
                    "unmatched `}` in string (use `}}`)",
                ));
            }
            c => out.push(c),
        }
    }
    Ok((out, args))
}

/// Splits `expr:spec` at the first `:` that is not part of `::`.
fn split_spec(inner: &str) -> (&str, Option<&str>) {
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            if bytes.get(i + 1) == Some(&b':') {
                i += 2;
                continue;
            }
            return (&inner[..i], Some(&inner[i + 1..]));
        }
        i += 1;
    }
    (inner, None)
}

/// Gives every token of `e` the span of the string it came from, so errors
/// point at the string.
fn set_span(e: &mut Expr, span: Span) {
    use proc_macro2::{TokenStream, TokenTree};
    fn respan(ts: TokenStream, span: Span) -> TokenStream {
        ts.into_iter()
            .map(|mut tt| {
                if let TokenTree::Group(g) = &tt {
                    let mut ng = proc_macro2::Group::new(g.delimiter(), respan(g.stream(), span));
                    ng.set_span(span);
                    tt = TokenTree::Group(ng);
                } else {
                    tt.set_span(span);
                }
                tt
            })
            .collect()
    }
    let ts = respan(quote_tokens(e), span);
    if let Ok(new) = syn::parse2(ts) {
        *e = new;
    }
}

fn quote_tokens(e: &Expr) -> proc_macro2::TokenStream {
    use quote::ToTokens;
    e.to_token_stream()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_target_syntax() {
        let body: Body = syn::parse_str(
            r#"
            View {
                Text { "Count: {count}" }
                Button { label: "+1", on_tap: move |_| count += 1 }
                if count.get() > 5 {
                    Text { "That's a lot of taps" }
                } else if x { } else { Text { "few" } }
                for item in items.iter() {
                    Text { key: item.id, "{item.label}" }
                }
                { maybe_node }
                Counter { start: 3 }
            }
            "#,
        )
        .unwrap();
        let Node::Element(view) = &body.nodes[0] else {
            panic!()
        };
        assert_eq!(view.builtin(), Some("View"));
        assert_eq!(view.children.len(), 6);
        let Node::Element(button) = &view.children[1] else {
            panic!()
        };
        assert_eq!(button.attrs.len(), 2);
        let Node::Element(counter) = &view.children[5] else {
            panic!()
        };
        assert_eq!(counter.builtin(), None);
    }

    #[test]
    fn splits_format_strings() {
        let lit: LitStr =
            syn::parse_str(r#""{a} {item.label} {n:>3} {v.len():?} {{x}} {path::C}""#).unwrap();
        let (fmt, args) = split_format(&lit).unwrap();
        assert_eq!(fmt, "{a} {} {n:>3} {:?} {{x}} {}");
        assert_eq!(args.len(), 3);
    }

    #[test]
    fn rejects_attributes_after_children() {
        let err = syn::parse_str::<Body>(r#"View { Text { "a" } key: 1 }"#).unwrap_err();
        assert!(
            err.to_string()
                .contains("attributes must come before children")
        );
    }
}
