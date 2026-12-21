//! The `rsx!` (React Native / JSX-style) syntax, parsed into the same tree
//! as `ui!`, so both expand through the same code generation and produce
//! the same builder calls.
//!
//! ```text
//! body     := element+
//! element  := < > node* < / >                               fragment
//!           | < Path args? attr* / >
//!           | < Path args? attr* > node* < / Path >
//! args     := ( value (, value)* ,? )     positional: <Image::network(url) />
//! attr     := ident                       = true
//!           | ident = "string"            interpolates like ui! strings
//!           | ident = { element }         a widget
//!           | ident = { move? |pats| element }   a closure returning a widget
//!           | ident = { expr }
//! node     := element
//!           | "string"                    text: only as the whole content,
//!                                         e.g. <Text>"Hi {name}"</Text>
//!           | { expr } | { }
//!           | if expr { node* } (else if .. | else { node* })?
//!           | for pat in expr { node* }
//! ```
//!
//! Children go to `.child(..)` for the single-child widgets in
//! [`SINGLE_CHILD`] and to `.children([..])` for everything else, including
//! components (which take them through a `children` prop). A `Text`'s
//! content (a string, or one `{expr}`) is its positional argument.

use proc_macro2::Span;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, Ident, LitStr, Pat, Path, Token, braced, parenthesized, token};

use crate::{ArgValue, Body, Closure, Else, ForItem, IfItem, Item, NamedArg, Value, WidgetCall};

/// Built-in widgets that take one `child` rather than `children`.
pub const SINGLE_CHILD: &[&str] = &[
    "Align",
    "AspectRatio",
    "Center",
    "ClipOval",
    "ClipPath",
    "ClipRRect",
    "ColorFiltered",
    "Container",
    "DecoratedBox",
    "Expanded",
    "FittedBox",
    "Flexible",
    "GestureDetector",
    "IntrinsicHeight",
    "IntrinsicWidth",
    "KeyboardAvoidingView",
    "Link",
    "Opacity",
    "Padding",
    "Positioned",
    "SafeArea",
    "ShaderMask",
    "SingleChildScrollView",
    "SizedBox",
    "Tab",
    "Transform",
    "NavigationContainer",
];

/// The contents of `rsx! { ... }`.
pub struct RsxBody {
    pub elements: Vec<Element>,
}

impl RsxBody {
    /// The equivalent `ui!` tree.
    pub fn into_body(self) -> syn::Result<Body> {
        let widgets = self
            .elements
            .into_iter()
            .map(Element::into_call)
            .collect::<syn::Result<_>>()?;
        Ok(Body { widgets })
    }
}

impl Parse for RsxBody {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut elements = Vec::new();
        while !input.is_empty() {
            if !input.peek(Token![<]) {
                return Err(input.error("expected an element, e.g. `<Text>\"Hello\"</Text>`"));
            }
            elements.push(input.parse()?);
        }
        if elements.is_empty() {
            return Err(input.error("expected an element, e.g. `<Text>\"Hello\"</Text>`"));
        }
        Ok(RsxBody { elements })
    }
}

/// `<Name args? attrs..>children</Name>`, or a fragment (`name: None`).
pub struct Element {
    pub name: Option<Path>,
    pub span: Span,
    pub positional: Vec<Value>,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

pub struct Attr {
    pub name: Ident,
    pub value: Value,
}

pub enum Node {
    Element(Element),
    Text(LitStr),
    Expr(Expr),
    If(RsxIf),
    For(RsxFor),
}

pub struct RsxIf {
    pub cond: Expr,
    pub then: Vec<Node>,
    pub otherwise: Option<RsxElse>,
}

pub enum RsxElse {
    If(Box<RsxIf>),
    Block(Vec<Node>),
}

pub struct RsxFor {
    pub pat: Pat,
    pub iter: Expr,
    pub body: Vec<Node>,
}

fn path_string(p: &Path) -> String {
    p.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

/// The type name of a tag (`Image` for `Image::network`).
fn type_name(p: &Path) -> Option<String> {
    let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
    match segs.as_slice() {
        [.., ty, ctor] if ctor.starts_with(|c: char| c.is_ascii_lowercase()) => Some(ty.clone()),
        [.., name] => Some(name.clone()),
        [] => None,
    }
}

impl Parse for Element {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let open: Token![<] = input.parse()?;
        // Fragment: <> .. </>
        if input.peek(Token![>]) {
            input.parse::<Token![>]>()?;
            let children = parse_nodes(input)?;
            input.parse::<Token![<]>()?;
            input.parse::<Token![/]>()?;
            input
                .parse::<Token![>]>()
                .map_err(|e| syn::Error::new(e.span(), "expected `</>` to close the fragment"))?;
            return Ok(Element {
                name: None,
                span: open.span,
                positional: Vec::new(),
                attrs: Vec::new(),
                children,
            });
        }

        let name = Path::parse_mod_style(input)?;
        let mut positional = Vec::new();
        if input.peek(token::Paren) {
            let content;
            parenthesized!(content in input);
            while !content.is_empty() {
                positional.push(content.parse()?);
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
            }
        }

        let mut attrs: Vec<Attr> = Vec::new();
        while !(input.peek(Token![>]) || input.peek(Token![/])) {
            if input.is_empty() {
                return Err(syn::Error::new(
                    name.span(),
                    format!(
                        "`<{}` is not closed: expected `>` or `/>`",
                        path_string(&name)
                    ),
                ));
            }
            let attr: Attr = input.parse()?;
            if attr.name == "children" || attr.name == "child" {
                return Err(syn::Error::new(
                    attr.name.span(),
                    "put children between the tags: `<View><Text>\"Hi\"</Text></View>`",
                ));
            }
            if attrs.iter().any(|a| a.name == attr.name) {
                return Err(syn::Error::new(
                    attr.name.span(),
                    format!("`{}` is given twice", attr.name),
                ));
            }
            attrs.push(attr);
        }

        let children = if input.peek(Token![/]) {
            input.parse::<Token![/]>()?;
            input.parse::<Token![>]>()?;
            Vec::new()
        } else {
            input.parse::<Token![>]>()?;
            let children = parse_nodes(input)?;
            input.parse::<Token![<]>()?;
            input.parse::<Token![/]>()?;
            let close = Path::parse_mod_style(input)?;
            // `</Image>` closes `<Image::network(..)>` too.
            let matches = path_string(&close) == path_string(&name)
                || type_name(&name).is_some_and(|t| path_string(&close) == t);
            if !matches {
                return Err(syn::Error::new(
                    close.span(),
                    format!(
                        "expected `</{}>`, found `</{}>`",
                        path_string(&name),
                        path_string(&close)
                    ),
                ));
            }
            input.parse::<Token![>]>()?;
            children
        };

        Ok(Element {
            span: name.span(),
            name: Some(name),
            positional,
            attrs,
            children,
        })
    }
}

impl Parse for Attr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name: Ident = input.call(syn::ext::IdentExt::parse_any).map_err(|e| {
            syn::Error::new(e.span(), "expected an attribute, e.g. `label=\"Save\"`")
        })?;
        if !input.peek(Token![=]) {
            // A bare attribute is `true`: <TextInput secure_text_entry />
            let value = Value::Expr(syn::parse_quote_spanned!(name.span()=> true));
            return Ok(Attr { name, value });
        }
        input.parse::<Token![=]>()?;
        let value = if input.peek(LitStr) {
            Value::Expr(Expr::Lit(syn::ExprLit {
                attrs: Vec::new(),
                lit: syn::Lit::Str(input.parse()?),
            }))
        } else if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            parse_braced_value(&content)?
        } else {
            return Err(input.error(format!(
                "`{name}=` takes a string or a value in braces: `{name}=\"..\"` or `{name}={{..}}`"
            )));
        };
        Ok(Attr { name, value })
    }
}

/// The inside of `attr={..}`: an element, a closure returning an element,
/// or any expression.
fn parse_braced_value(input: ParseStream) -> syn::Result<Value> {
    if input.peek(Token![<]) {
        let e: Element = input.parse()?;
        expect_end(input)?;
        return Ok(Value::Widget(e.into_call()?));
    }
    if input.peek(Token![move]) || input.peek(Token![|]) || input.peek(Token![||]) {
        let fork = input.fork();
        if let Some((capture, inputs)) = closure_head(&fork)
            && fork.peek(Token![<])
        {
            use syn::parse::discouraged::Speculative;
            input.advance_to(&fork);
            let body: Element = input.parse()?;
            expect_end(input)?;
            return Ok(Value::Closure(Closure {
                capture,
                inputs,
                body: body.into_call()?,
            }));
        }
    }
    let expr: Expr = input.parse()?;
    expect_end(input)?;
    Ok(Value::Expr(expr))
}

/// `move? |pats|`, if that is what comes next.
fn closure_head(input: ParseStream) -> Option<(Option<Token![move]>, Vec<Pat>)> {
    let capture: Option<Token![move]> = input.parse().ok()?;
    let mut inputs = Vec::new();
    if input.peek(Token![||]) {
        input.parse::<Token![||]>().ok()?;
    } else {
        input.parse::<Token![|]>().ok()?;
        while !input.peek(Token![|]) {
            let pat = Pat::parse_single(input).ok()?;
            // `|item: &Item, i|`
            let pat = if input.peek(Token![:]) {
                let colon_token: Token![:] = input.parse().ok()?;
                let ty: syn::Type = input.parse().ok()?;
                Pat::Type(syn::PatType {
                    attrs: Vec::new(),
                    pat: Box::new(pat),
                    colon_token,
                    ty: Box::new(ty),
                })
            } else {
                pat
            };
            inputs.push(pat);
            if !input.peek(Token![|]) {
                input.parse::<Token![,]>().ok()?;
            }
        }
        input.parse::<Token![|]>().ok()?;
    }
    Some((capture, inputs))
}

fn expect_end(input: ParseStream) -> syn::Result<()> {
    if input.is_empty() {
        Ok(())
    } else {
        Err(input.error("unexpected tokens after the value"))
    }
}

/// Nodes up to a closing tag (`</`) or the end of the input.
fn parse_nodes(input: ParseStream) -> syn::Result<Vec<Node>> {
    let mut nodes = Vec::new();
    loop {
        if input.is_empty() || (input.peek(Token![<]) && input.peek2(Token![/])) {
            return Ok(nodes);
        }
        if let Some(node) = parse_node(input)? {
            nodes.push(node);
        }
    }
}

fn parse_node(input: ParseStream) -> syn::Result<Option<Node>> {
    if input.peek(Token![<]) {
        return input.parse().map(|e| Some(Node::Element(e)));
    }
    if input.peek(LitStr) {
        return input.parse().map(|s| Some(Node::Text(s)));
    }
    if input.peek(token::Brace) {
        let content;
        braced!(content in input);
        if content.is_empty() {
            return Ok(None);
        }
        let expr: Expr = content.parse()?;
        expect_end(&content)?;
        return Ok(Some(Node::Expr(expr)));
    }
    if input.peek(Token![if]) {
        return input.parse().map(|i| Some(Node::If(i)));
    }
    if input.peek(Token![for]) {
        input.parse::<Token![for]>()?;
        let pat = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Token![in]>()?;
        let iter = Expr::parse_without_eager_brace(input)?;
        let body = parse_block(input)?;
        return Ok(Some(Node::For(RsxFor { pat, iter, body })));
    }
    Err(input.error(
        "expected an element (`<Text>..</Text>`), a string, `{ expression }`, `if` or `for`",
    ))
}

fn parse_block(input: ParseStream) -> syn::Result<Vec<Node>> {
    let content;
    braced!(content in input);
    parse_nodes(&content)
}

impl Parse for RsxIf {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![if]>()?;
        let cond = Expr::parse_without_eager_brace(input)?;
        let then = parse_block(input)?;
        let otherwise = if input.parse::<Option<Token![else]>>()?.is_some() {
            if input.peek(Token![if]) {
                Some(RsxElse::If(Box::new(input.parse()?)))
            } else {
                Some(RsxElse::Block(parse_block(input)?))
            }
        } else {
            None
        };
        Ok(RsxIf {
            cond,
            then,
            otherwise,
        })
    }
}

impl Element {
    /// The equivalent `ui!` widget call.
    pub fn into_call(self) -> syn::Result<WidgetCall> {
        let span = self.span;
        let name = match self.name {
            Some(name) => name,
            None => syn::parse_quote_spanned!(span=> ::nilk::Fragment),
        };
        let ty = type_name(&name).unwrap_or_default();
        let mut positional = self.positional;
        let mut children = self.children;

        // A Text's content is its positional argument.
        let text_content = match children.as_slice() {
            [Node::Text(_)] => true,
            [Node::Expr(_)] => ty == "Text" && positional.is_empty(),
            _ => false,
        };
        if text_content && positional.is_empty() {
            match children.pop() {
                Some(Node::Text(lit)) => positional.push(Value::Expr(Expr::Lit(syn::ExprLit {
                    attrs: Vec::new(),
                    lit: syn::Lit::Str(lit),
                }))),
                Some(Node::Expr(e)) => positional.push(Value::Expr(e)),
                _ => unreachable!(),
            }
        }

        let mut named: Vec<NamedArg> = self
            .attrs
            .into_iter()
            .map(|a| NamedArg {
                name: a.name,
                value: ArgValue::Value(a.value),
            })
            .collect();
        if !children.is_empty() {
            let items = nodes_to_items(children)?;
            let single = SINGLE_CHILD.contains(&ty.as_str());
            let (arg, value) = if single {
                ("child", ArgValue::Child(items))
            } else {
                ("children", ArgValue::Children(items))
            };
            named.push(NamedArg {
                name: Ident::new(arg, span),
                value,
            });
        }
        Ok(WidgetCall {
            name,
            positional,
            named,
        })
    }
}

fn nodes_to_items(nodes: Vec<Node>) -> syn::Result<Vec<Item>> {
    nodes.into_iter().map(node_to_item).collect()
}

fn node_to_item(node: Node) -> syn::Result<Item> {
    Ok(match node {
        Node::Element(e) => Item::Widget(e.into_call()?),
        Node::Text(lit) => {
            return Err(syn::Error::new(
                lit.span(),
                "text goes in a <Text>: `<Text>\"..\"</Text>`",
            ));
        }
        Node::Expr(e) => Item::Expr(e),
        Node::If(i) => Item::If(if_to_item(i)?),
        Node::For(f) => Item::For(ForItem {
            pat: f.pat,
            iter: f.iter,
            body: nodes_to_items(f.body)?,
        }),
    })
}

fn if_to_item(i: RsxIf) -> syn::Result<IfItem> {
    Ok(IfItem {
        cond: i.cond,
        then: nodes_to_items(i.then)?,
        otherwise: match i.otherwise {
            None => None,
            Some(RsxElse::If(next)) => Some(Else::If(Box::new(if_to_item(*next)?))),
            Some(RsxElse::Block(nodes)) => Some(Else::Block(nodes_to_items(nodes)?)),
        },
    })
}
