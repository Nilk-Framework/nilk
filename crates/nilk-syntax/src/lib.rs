//! The `ui!` syntax tree and its parser.
//!
//! A plain library (not a proc-macro crate), so that both `nilk-macros` and,
//! later, the hot-reload runtime parse the same syntax:
//! `syn::parse_str::<nilk_syntax::Body>(source)`.
//!
//! ```text
//! body     := widget (, widget)* ,?
//! widget   := Path ( arg (, arg)* ,? )            e.g. Text("Hi", key: 1)
//!           | Path :: ctor ( arg (, arg)* ,? )    e.g. Text::rich(span, max_lines: 2)
//! arg      := value                               positional -> Name::new(..)
//!                                                 (or Name::ctor(..))
//!           | ident : value                       named      -> .ident(..)
//!           | children : [ item (, item)* ,? ]
//! value    := widget                              when Path ends in an
//!                                                 UpperCamelCase name (not
//!                                                 Some/Ok/Err) and nothing
//!                                                 follows the call
//!           | { expr }                            any Rust expression
//!           | expr                                any Rust expression
//! item     := widget | { expr }
//!           | if expr { item,* } (else if .. | else { item,* })?
//!           | for pat in expr { item,* }
//! ```
//!
//! String literals interpolate like `format!`, plus arbitrary expressions:
//! `"Count: {count}"`, `"{item.label}"` (see [`split_format`]).

// Syntax trees hold syn nodes inline; their spans carry line and column
// (for hot reload), which makes some variants large. They are built once
// per macro call: not worth boxing.
#![allow(clippy::large_enum_variant)]

pub mod hot;
pub mod rsx;
pub mod stylesheet;

use proc_macro2::Span;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, Ident, LitStr, Pat, Path, Token, braced, bracketed, parenthesized, token};

/// The contents of a `ui! { ... }` invocation: one or more widgets.
#[derive(Debug)]
pub struct Body {
    pub widgets: Vec<WidgetCall>,
}

/// `Name(positional..., named: value, ...)`.
#[derive(Debug)]
pub struct WidgetCall {
    pub name: Path,
    pub positional: Vec<Value>,
    pub named: Vec<NamedArg>,
}

impl WidgetCall {
    pub fn span(&self) -> Span {
        self.name.span()
    }
}

#[derive(Debug)]
pub struct NamedArg {
    pub name: Ident,
    pub value: ArgValue,
}

#[derive(Debug)]
pub enum ArgValue {
    /// `children: [ ... ]`
    Children(Vec<Item>),
    /// One child made of items (`rsx!` children of a single-child widget):
    /// passed to `.child(..)` as one widget (a fragment if several).
    Child(Vec<Item>),
    Value(Value),
}

#[derive(Debug)]
pub enum Value {
    /// A nested widget call, e.g. `child: Text("hi")`.
    Widget(WidgetCall),
    /// A closure whose body is a widget call, e.g.
    /// `item_builder: |i| Text("item {i}")`.
    Closure(Closure),
    /// Any Rust expression (string literals interpolate).
    Expr(Expr),
}

/// `move? |inputs| Widget(..)`.
#[derive(Debug)]
pub struct Closure {
    pub capture: Option<Token![move]>,
    pub inputs: Vec<Pat>,
    pub body: WidgetCall,
}

impl Closure {
    /// Parses a closure whose whole body is a widget call (up to `,` or the
    /// end); `None` (consuming nothing) for anything else.
    fn parse_widget_closure(input: ParseStream) -> Option<Closure> {
        let fork = input.fork();
        let capture: Option<Token![move]> = fork.parse().ok()?;
        let mut inputs = Vec::new();
        if fork.peek(Token![||]) {
            fork.parse::<Token![||]>().ok()?;
        } else {
            fork.parse::<Token![|]>().ok()?;
            while !fork.peek(Token![|]) {
                inputs.push(Pat::parse_single(&fork).ok()?);
                if !fork.peek(Token![|]) {
                    fork.parse::<Token![,]>().ok()?;
                }
            }
            fork.parse::<Token![|]>().ok()?;
        }
        if !peek_widget(&fork) {
            return None;
        }
        let body: WidgetCall = fork.parse().ok()?;
        if !(fork.is_empty() || fork.peek(Token![,])) {
            return None;
        }
        use syn::parse::discouraged::Speculative;
        input.advance_to(&fork);
        Some(Closure {
            capture,
            inputs,
            body,
        })
    }
}

/// An entry of a `children: [...]` list.
#[derive(Debug)]
pub enum Item {
    Widget(WidgetCall),
    /// `{ expr }`: anything that converts into `Widget`.
    Expr(Expr),
    If(IfItem),
    For(ForItem),
}

#[derive(Debug)]
pub struct IfItem {
    pub cond: Expr,
    pub then: Vec<Item>,
    pub otherwise: Option<Else>,
}

#[derive(Debug)]
pub enum Else {
    If(Box<IfItem>),
    Block(Vec<Item>),
}

#[derive(Debug)]
pub struct ForItem {
    pub pat: Pat,
    pub iter: Expr,
    pub body: Vec<Item>,
}

impl Parse for Body {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut widgets = Vec::new();
        while !input.is_empty() {
            widgets.push(input.parse()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        if widgets.is_empty() {
            return Err(input.error("expected a widget, e.g. `Text(\"Hello\")`"));
        }
        Ok(Body { widgets })
    }
}

/// Constructors that look like widgets but are ordinary Rust values.
const NOT_WIDGETS: &[&str] = &["Some", "Ok", "Err"];

fn is_upper(ident: &Ident) -> bool {
    ident
        .to_string()
        .starts_with(|c: char| c.is_ascii_uppercase())
}

/// Whether the input starts with `UpperName(` or `UpperName::ctor(` (a
/// widget call).
fn peek_widget(input: ParseStream) -> bool {
    let fork = input.fork();
    let Ok(path) = fork.call(Path::parse_mod_style) else {
        return false;
    };
    let segments: Vec<&Ident> = path.segments.iter().map(|s| &s.ident).collect();
    let widget = match segments.as_slice() {
        [.., ty, ctor] if !is_upper(ctor) => is_upper(ty),
        [.., name] => is_upper(name) && !NOT_WIDGETS.contains(&name.to_string().as_str()),
        [] => false,
    };
    fork.peek(token::Paren) && widget
}

impl WidgetCall {
    /// The named constructor, for `Name::ctor(..)` (`None`: `Name::new`).
    pub fn constructor(&self) -> Option<&Ident> {
        let last = &self.name.segments.last()?.ident;
        (!is_upper(last)).then_some(last)
    }
}

impl Parse for WidgetCall {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = Path::parse_mod_style(input)?;
        if !input.peek(token::Paren) {
            return Err(syn::Error::new(
                name.span(),
                "expected `(` after the widget name, e.g. `Text(\"Hi\")`",
            ));
        }
        let content;
        parenthesized!(content in input);
        let mut positional = Vec::new();
        let mut named: Vec<NamedArg> = Vec::new();
        while !content.is_empty() {
            let is_named =
                content.peek(Ident) && content.peek2(Token![:]) && !content.peek2(Token![::]);
            if is_named {
                let arg_name: Ident = content.parse()?;
                content.parse::<Token![:]>()?;
                if named.iter().any(|a| a.name == arg_name) {
                    return Err(syn::Error::new(
                        arg_name.span(),
                        format!("`{arg_name}` is given twice"),
                    ));
                }
                let value = if arg_name == "children" && content.peek(token::Bracket) {
                    let list;
                    bracketed!(list in content);
                    ArgValue::Children(parse_items(&list)?)
                } else {
                    ArgValue::Value(content.parse()?)
                };
                named.push(NamedArg {
                    name: arg_name,
                    value,
                });
            } else {
                let value: Value = content.parse()?;
                if !named.is_empty() {
                    return Err(syn::Error::new(
                        value_span(&value),
                        "positional arguments must come before named ones",
                    ));
                }
                positional.push(value);
            }
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(WidgetCall {
            name,
            positional,
            named,
        })
    }
}

fn value_span(v: &Value) -> Span {
    match v {
        Value::Widget(w) => w.span(),
        Value::Closure(c) => c.body.span(),
        Value::Expr(e) => e.span(),
    }
}

impl Parse for Value {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            return content.parse().map(Value::Expr);
        }
        if (input.peek(Token![|]) || input.peek(Token![||]) || input.peek(Token![move]))
            && let Some(c) = Closure::parse_widget_closure(input)
        {
            return Ok(Value::Closure(c));
        }
        if peek_widget(input) {
            // Only a widget if the call is the whole argument: `Foo(x).bar()`
            // is an ordinary expression.
            let fork = input.fork();
            if let Ok(widget) = fork.parse::<WidgetCall>() {
                if fork.is_empty() || fork.peek(Token![,]) {
                    input.parse::<WidgetCall>()?;
                    return Ok(Value::Widget(widget));
                }
            } else {
                // Surface the error from inside the widget call.
                return input.parse::<WidgetCall>().map(Value::Widget);
            }
        }
        input.parse().map(Value::Expr)
    }
}

fn parse_items(input: ParseStream) -> syn::Result<Vec<Item>> {
    let mut items = Vec::new();
    while !input.is_empty() {
        items.push(input.parse()?);
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(items)
}

fn parse_block(input: ParseStream) -> syn::Result<Vec<Item>> {
    let content;
    braced!(content in input);
    parse_items(&content)
}

impl Parse for Item {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![if]) {
            return input.parse().map(Item::If);
        }
        if input.peek(Token![for]) {
            return input.parse().map(Item::For);
        }
        if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            return content.parse().map(Item::Expr);
        }
        if peek_widget(input) {
            return input.parse().map(Item::Widget);
        }
        Err(input.error(
            "expected a widget (`Text(\"..\")`), `if`, `for`, or `{ expression }` in `children: [...]`",
        ))
    }
}

impl Parse for IfItem {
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
        Ok(IfItem {
            cond,
            then,
            otherwise,
        })
    }
}

impl Parse for ForItem {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![for]>()?;
        let pat = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Token![in]>()?;
        let iter = Expr::parse_without_eager_brace(input)?;
        let body = parse_block(input)?;
        Ok(ForItem { pat, iter, body })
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
            Column(children: [
                Text("Count: {count}", key: 1),
                Button(label: "+1", on_pressed: move |_| count += 1),
                if count() > 5 { Text("That's a lot") } else if x { } else { Text("few"), Text("!") },
                for item in items.iter() { Text("{item.label}", key: item.id) },
                {maybe_widget},
                Counter(start: 3, child: Text("inside")),
                Padding(Some(8), hint: Some("x"), label: Label("x").to_string()),
            ])
            "#,
        )
        .unwrap();
        let column = &body.widgets[0];
        assert!(column.positional.is_empty());
        let ArgValue::Children(items) = &column.named[0].value else {
            panic!()
        };
        assert_eq!(items.len(), 7);
        let Item::Widget(counter) = &items[5] else {
            panic!()
        };
        assert!(matches!(
            counter.named[1].value,
            ArgValue::Value(Value::Widget(_))
        ));
        let Item::Widget(padding) = &items[6] else {
            panic!()
        };
        assert!(
            matches!(padding.positional[0], Value::Expr(_)),
            "Some(..) is not a widget"
        );
        let ArgValue::Value(Value::Expr(_)) = &padding.named[1].value else {
            panic!("Label(..).to_string() is an expression")
        };
    }

    #[test]
    fn positional_after_named_is_an_error() {
        let err = syn::parse_str::<Body>(r#"Text(key: 1, "a")"#).unwrap_err();
        assert!(
            err.to_string()
                .contains("positional arguments must come before named ones")
        );
    }

    #[test]
    fn splits_format_strings() {
        let lit: LitStr =
            syn::parse_str(r#""{a} {item.label} {n:>3} {v.len():?} {{x}} {path::C}""#).unwrap();
        let (fmt, args) = split_format(&lit).unwrap();
        assert_eq!(fmt, "{a} {} {n:>3} {:?} {{x}} {}");
        assert_eq!(args.len(), 3);
    }
}
