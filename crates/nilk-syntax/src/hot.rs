//! Hot reload, compile side and tool side: numbering the parts of a block,
//! telling literals from Rust code, and computing the [`nilk_hot`] patch
//! that turns a compiled block into an edited one.
//!
//! `nilk-macros` uses [`Numbering`] and [`literal`] to generate code that
//! can rebuild a block from a patch; `cargo-nilk` uses [`diff_file`] to make
//! the patch. Both must agree exactly, which is why they live here.

use std::collections::HashMap;

use nilk_hot::{Arg, BlockPatch, Call, Lit, Node, Part, Site, builtin};
use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::{Expr, ExprLit, ExprUnary, LitStr, UnOp};

use crate::{ArgValue, Body, Else, ForItem, IfItem, Item, Value, WidgetCall};

// ---------------------------------------------------------------------------
// Numbering

/// Indices of a block's calls, `{expr}` items, `if`s and `for`s, in one
/// pre-order walk. Keyed by address, so only valid for the tree it was made
/// from.
#[derive(Default)]
pub struct Numbering {
    map: HashMap<usize, u32>,
    next: u32,
}

fn addr<T>(t: &T) -> usize {
    std::ptr::from_ref(t) as usize
}

impl Numbering {
    pub fn new(roots: &[WidgetCall]) -> Numbering {
        let mut n = Numbering::default();
        for c in roots {
            n.call(c);
        }
        n
    }

    fn take<T>(&mut self, t: &T) {
        self.map.insert(addr(t), self.next);
        self.next += 1;
    }

    fn call(&mut self, c: &WidgetCall) {
        self.take(c);
        for arg in &c.named {
            match &arg.value {
                ArgValue::Children(items) | ArgValue::Child(items) => self.items(items),
                // Values are literals; closure bodies are blocks of their
                // own; expressions are opaque.
                v => {
                    if let Some(w) = nested_widget(v) {
                        self.call(w);
                    }
                }
            }
        }
    }

    fn items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Widget(w) => self.call(w),
                Item::Expr(e) => self.take(e),
                Item::If(i) => self.if_item(i),
                Item::For(f) => {
                    self.take(f);
                    self.items(&f.body);
                }
            }
        }
    }

    fn if_item(&mut self, i: &IfItem) {
        self.take(i);
        self.items(&i.then);
        match &i.otherwise {
            Some(Else::If(next)) => self.if_item(next),
            Some(Else::Block(items)) => self.items(items),
            None => {}
        }
    }

    /// The index of a call, `{expr}` item (its `Expr`), `IfItem` or
    /// `ForItem` of the tree.
    pub fn of<T>(&self, t: &T) -> u32 {
        self.map[&addr(t)]
    }
}

// ---------------------------------------------------------------------------
// Literals

/// A literal argument, as hot reload sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum LitValue {
    Str(Vec<StrPart>),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// A value expression (`Colors::RED`, `TextStyle::new().font_size(20)`):
    /// see [`value_expr`].
    Value(nilk_hot::Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Text(String),
    /// `{expr}` / `{expr:spec}`: `key` is the expression's [`key`].
    Hole {
        expr: Expr,
        key: String,
        spec: Option<String>,
    },
}

impl LitValue {
    /// The holes of a string: (key, spec).
    pub fn holes(&self) -> Vec<(&str, Option<&str>)> {
        match self {
            LitValue::Str(parts) => parts
                .iter()
                .filter_map(|p| match p {
                    StrPart::Hole { key, spec, .. } => Some((key.as_str(), spec.as_deref())),
                    StrPart::Text(_) => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn is_formatted(&self) -> bool {
        !self.holes().is_empty()
    }
}

/// `Some` if `e` is a literal hot reload can change: a string (maybe with
/// `{holes}`), an integer, a float or a boolean, maybe negated; or a value
/// expression ([`value_expr`]).
pub fn literal(e: &Expr) -> Option<LitValue> {
    plain_literal(e).or_else(|| value_expr(e).map(LitValue::Value))
}

fn plain_literal(e: &Expr) -> Option<LitValue> {
    match e {
        Expr::Lit(ExprLit { lit, .. }) => match lit {
            syn::Lit::Str(s) => string_parts(s).ok().map(LitValue::Str),
            syn::Lit::Int(i) => i.base10_parse().ok().map(LitValue::Int),
            syn::Lit::Float(f) => f.base10_parse().ok().map(LitValue::Float),
            syn::Lit::Bool(b) => Some(LitValue::Bool(b.value)),
            _ => None,
        },
        Expr::Unary(ExprUnary {
            op: UnOp::Neg(_),
            expr,
            ..
        }) => match plain_literal(expr)? {
            LitValue::Int(i) => Some(LitValue::Int(-i)),
            LitValue::Float(f) => Some(LitValue::Float(-f)),
            _ => None,
        },
        Expr::Paren(p) => plain_literal(&p.expr),
        Expr::Group(g) => plain_literal(&g.expr),
        _ => None,
    }
}

/// A value expression: data the runtime can evaluate, made of
///
/// - paths of two or more segments starting with a type (`Colors::RED`,
///   `FontWeight::BOLD`, `AlignItems::Center`),
/// - calls of such paths (`EdgeInsets::symmetric(8, 16)`),
/// - method calls on values (`TextStyle::new().font_size(20)`),
/// - arrays (`[Colors::RED, Colors::BLUE]`),
///
/// whose arguments are literals (strings without holes) or values. Local
/// variables, constants of one segment (`INK`), closures and macros are
/// Rust code. Whether the runtime knows a value is only checked there.
pub fn value_expr(e: &Expr) -> Option<nilk_hot::Expr> {
    use nilk_hot::Expr as V;
    match e {
        Expr::Path(p) if p.qself.is_none() => type_path(&p.path).map(V::Path),
        Expr::Call(c) => {
            let Expr::Path(f) = &*c.func else {
                return None;
            };
            if f.qself.is_some() {
                return None;
            }
            Some(V::Call {
                path: type_path(&f.path)?,
                args: c.args.iter().map(value_arg).collect::<Option<_>>()?,
            })
        }
        Expr::MethodCall(m) if m.turbofish.is_none() => Some(V::Method {
            receiver: Box::new(Lit::Expr(value_expr(&m.receiver)?)),
            name: m.method.to_string(),
            args: m.args.iter().map(value_arg).collect::<Option<_>>()?,
        }),
        Expr::Array(a) => Some(V::Array(
            a.elems.iter().map(value_arg).collect::<Option<_>>()?,
        )),
        Expr::Paren(p) => value_expr(&p.expr),
        Expr::Group(g) => value_expr(&g.expr),
        _ => None,
    }
}

/// `Type::NAME` / `module::Type::NAME`: two or more plain segments, one of
/// them (not the last of a constructor) a type.
fn type_path(p: &syn::Path) -> Option<String> {
    let segs: Vec<String> = p
        .segments
        .iter()
        .map(|s| s.arguments.is_none().then(|| s.ident.to_string()))
        .collect::<Option<_>>()?;
    let upper = |s: &String| s.starts_with(|c: char| c.is_ascii_uppercase());
    if segs.len() < 2 || segs[0] == "Self" || !segs[..segs.len() - 1].iter().any(upper) {
        return None;
    }
    Some(segs.join("::"))
}

/// A call written in widget syntax that is a value: a constructor of one
/// of [`nilk_hot::VALUE_TYPES`] (`EdgeInsets::all(8)`) whose arguments are
/// literals or values.
pub fn value_call(w: &WidgetCall) -> Option<nilk_hot::Expr> {
    if !w.named.is_empty() {
        return None;
    }
    let path = type_path(&w.name)?;
    let segs: Vec<&str> = path.split("::").collect();
    if !nilk_hot::VALUE_TYPES.contains(&segs[segs.len() - 2]) {
        return None;
    }
    let args = w
        .positional
        .iter()
        .map(|v| match v {
            Value::Expr(e) => value_arg(e),
            Value::Widget(w) => value_call(w).map(Lit::Expr),
            Value::Closure(_) => None,
        })
        .collect::<Option<_>>()?;
    Some(nilk_hot::Expr::Call { path, args })
}

/// The literal (or value) a named argument is, if any.
pub fn arg_literal(v: &ArgValue) -> Option<LitValue> {
    match v {
        ArgValue::Value(Value::Expr(e)) => literal(e),
        ArgValue::Value(Value::Widget(w)) => value_call(w).map(LitValue::Value),
        _ => None,
    }
}

/// A nested call that is a widget (not a value).
fn nested_widget(v: &ArgValue) -> Option<&WidgetCall> {
    match v {
        ArgValue::Value(Value::Widget(w)) if value_call(w).is_none() => Some(w),
        _ => None,
    }
}

/// An argument of a value expression, as patch data.
fn value_arg(e: &Expr) -> Option<Lit> {
    let Some(lit) = plain_literal(e) else {
        return value_expr(e).map(Lit::Expr);
    };
    Some(match lit {
        LitValue::Str(parts) => Lit::Str(
            parts
                .into_iter()
                .map(|p| match p {
                    StrPart::Text(t) => Some(Part::Text(t)),
                    StrPart::Hole { .. } => None,
                })
                .collect::<Option<_>>()?,
        ),
        LitValue::Int(i) => Lit::Int(i),
        LitValue::Float(f) => Lit::Float(f),
        LitValue::Bool(b) => Lit::Bool(b),
        LitValue::Value(_) => unreachable!("plain literal"),
    })
}

/// Splits a string literal into text and `{holes}`, with the same rules as
/// [`crate::split_format`].
pub fn string_parts(lit: &LitStr) -> syn::Result<Vec<StrPart>> {
    let src = lit.value();
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = src.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if matches!(chars.peek(), Some((_, '{'))) => {
                chars.next();
                text.push('{');
            }
            '}' if matches!(chars.peek(), Some((_, '}'))) => {
                chars.next();
                text.push('}');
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
                let (expr_src, spec) = split_spec(inner);
                let expr_src = expr_src.trim();
                if expr_src.is_empty() || expr_src.chars().all(|c| c.is_ascii_digit()) {
                    return Err(syn::Error::new(
                        lit.span(),
                        "positional `{}` holes are not supported in widget strings",
                    ));
                }
                let mut expr: Expr = syn::parse_str(expr_src).map_err(|err| {
                    syn::Error::new(
                        lit.span(),
                        format!("invalid expression `{expr_src}` in string: {err}"),
                    )
                })?;
                crate::set_span(&mut expr, lit.span());
                if !text.is_empty() {
                    parts.push(StrPart::Text(std::mem::take(&mut text)));
                }
                parts.push(StrPart::Hole {
                    key: key(&expr),
                    expr,
                    spec: spec.map(str::to_string),
                });
            }
            '}' => {
                return Err(syn::Error::new(
                    lit.span(),
                    "unmatched `}` in string (use `}}`)",
                ));
            }
            c => text.push(c),
        }
    }
    if !text.is_empty() || parts.is_empty() {
        parts.push(StrPart::Text(text));
    }
    Ok(parts)
}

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

// ---------------------------------------------------------------------------
// Keys

/// Identity of a piece of Rust code: its tokens as text, ignoring layout
/// and comments, with the contents of nested `ui!` / `rsx!` blocks left out
/// (those blocks are patched on their own).
pub fn key(t: &impl ToTokens) -> String {
    let mut out = String::new();
    write_key(t.to_token_stream(), &mut out);
    out
}

fn write_key(ts: TokenStream, out: &mut String) {
    let tokens: Vec<TokenTree> = ts.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            TokenTree::Group(g) => {
                let (open, close) = match g.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push_str(open);
                if is_block_macro(&tokens, i) {
                    out.push('…');
                } else {
                    write_key(g.stream(), out);
                }
                out.push_str(close);
            }
            TokenTree::Punct(p) => {
                out.push(p.as_char());
                if p.spacing() == proc_macro2::Spacing::Alone {
                    out.push(' ');
                }
            }
            other => {
                out.push_str(&other.to_string());
                out.push(' ');
            }
        }
        i += 1;
    }
}

/// The kind of block `tokens[i]` is the group of: a `ui!`, `rsx!` or
/// `StyleSheet!` invocation.
fn block_macro(tokens: &[TokenTree], i: usize) -> Option<Kind> {
    if i < 2 || !matches!(&tokens[i - 1], TokenTree::Punct(p) if p.as_char() == '!') {
        return None;
    }
    let TokenTree::Ident(id) = &tokens[i - 2] else {
        return None;
    };
    match id.to_string().as_str() {
        "ui" => Some(Kind::Ui),
        "rsx" => Some(Kind::Rsx),
        "StyleSheet" => Some(Kind::Sheet),
        _ => None,
    }
}

fn is_block_macro(tokens: &[TokenTree], i: usize) -> bool {
    block_macro(tokens, i).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ui,
    Rsx,
    Sheet,
}

/// The block's site: where its first token is.
pub fn site_of(span: Span, file: &str) -> Site {
    let start = span.start();
    Site {
        file: file.to_string(),
        line: start.line as u32,
        column: start.column as u32,
    }
}

// ---------------------------------------------------------------------------
// The compiled block, analysed

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Scope {
    Then(u32),
    Else(u32),
    For(u32),
}

type Region = Vec<Scope>;

enum PosInfo {
    Lit(LitValue),
    Expr(String),
}

enum NamedInfo {
    Lit(LitValue),
    Expr(String),
    /// A closure in widget syntax: matched by its head; its body is a block
    /// of its own.
    Closure {
        head: String,
    },
    Widgets,
}

struct CallInfo<'a> {
    index: u32,
    region: Region,
    name: String,
    call: &'a WidgetCall,
    positional: Vec<PosInfo>,
    named: Vec<(String, NamedInfo)>,
}

struct Old<'a> {
    calls: Vec<CallInfo<'a>>,
    exprs: Vec<(u32, Region, String)>,
    ifs: Vec<(u32, Region, String)>,
    fors: Vec<(u32, Region, String)>,
}

fn path_text(p: &syn::Path) -> String {
    p.to_token_stream().to_string().replace(' ', "")
}

fn closure_head(c: &crate::Closure) -> String {
    let inputs = &c.inputs;
    let capture = &c.capture;
    key(&quote::quote!(#capture | #(#inputs),* |))
}

fn pos_info(v: &Value) -> PosInfo {
    match v {
        Value::Expr(e) => match literal(e) {
            Some(l) => PosInfo::Lit(l),
            None => PosInfo::Expr(key(e)),
        },
        Value::Widget(w) => PosInfo::Expr(key(&quote::quote!(#w))),
        Value::Closure(c) => PosInfo::Expr(format!("{} {}", closure_head(c), key(&c.body))),
    }
}

fn named_info(v: &ArgValue) -> NamedInfo {
    if let Some(l) = arg_literal(v) {
        return NamedInfo::Lit(l);
    }
    match v {
        ArgValue::Value(Value::Expr(e)) => match literal(e) {
            Some(l) => NamedInfo::Lit(l),
            None => NamedInfo::Expr(key(e)),
        },
        ArgValue::Value(Value::Closure(c)) => NamedInfo::Closure {
            head: closure_head(c),
        },
        ArgValue::Value(Value::Widget(_)) | ArgValue::Children(_) | ArgValue::Child(_) => {
            NamedInfo::Widgets
        }
    }
}

impl quote::ToTokens for WidgetCall {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        // Only for keys: a faithful-enough rendering of the call.
        let name = &self.name;
        let pos = self.positional.iter().map(value_tokens);
        let named = self.named.iter().map(|a| {
            let n = &a.name;
            let v = match &a.value {
                ArgValue::Value(v) => value_tokens(v),
                ArgValue::Children(items) | ArgValue::Child(items) => {
                    let items = items.iter().map(item_tokens);
                    quote::quote!([#(#items),*])
                }
            };
            quote::quote!(#n: #v)
        });
        tokens.extend(quote::quote!(#name(#(#pos,)* #(#named),*)));
    }
}

fn value_tokens(v: &Value) -> TokenStream {
    match v {
        Value::Expr(e) => e.to_token_stream(),
        Value::Widget(w) => w.to_token_stream(),
        Value::Closure(c) => {
            let head: TokenStream = closure_head(c).parse().unwrap_or_default();
            let body = &c.body;
            quote::quote!(#head #body)
        }
    }
}

fn item_tokens(i: &Item) -> TokenStream {
    match i {
        Item::Widget(w) => w.to_token_stream(),
        Item::Expr(e) => quote::quote!({#e}),
        Item::If(f) => if_tokens(f),
        Item::For(f) => {
            let (pat, iter) = (&f.pat, &f.iter);
            let body = f.body.iter().map(item_tokens);
            quote::quote!(for #pat in #iter { #(#body),* })
        }
    }
}

fn if_tokens(f: &IfItem) -> TokenStream {
    let cond = &f.cond;
    let then = f.then.iter().map(item_tokens);
    let otherwise = match &f.otherwise {
        None => quote::quote!(),
        Some(Else::If(next)) => {
            let n = if_tokens(next);
            quote::quote!(else #n)
        }
        Some(Else::Block(items)) => {
            let items = items.iter().map(item_tokens);
            quote::quote!(else { #(#items),* })
        }
    };
    quote::quote!(if #cond { #(#then),* } #otherwise)
}

fn for_key(f: &ForItem) -> String {
    let (pat, iter) = (&f.pat, &f.iter);
    key(&quote::quote!(#pat in #iter))
}

impl<'a> Old<'a> {
    fn new(roots: &'a [WidgetCall]) -> Old<'a> {
        let numbering = Numbering::new(roots);
        let mut old = Old {
            calls: Vec::new(),
            exprs: Vec::new(),
            ifs: Vec::new(),
            fors: Vec::new(),
        };
        for c in roots {
            old.call(c, &numbering, &Vec::new());
        }
        old
    }

    fn call(&mut self, c: &'a WidgetCall, n: &Numbering, region: &Region) {
        self.calls.push(CallInfo {
            index: n.of(c),
            region: region.clone(),
            name: path_text(&c.name),
            call: c,
            positional: c.positional.iter().map(pos_info).collect(),
            named: c
                .named
                .iter()
                .map(|a| (a.name.to_string(), named_info(&a.value)))
                .collect(),
        });
        for arg in &c.named {
            match &arg.value {
                ArgValue::Children(items) | ArgValue::Child(items) => self.items(items, n, region),
                v => {
                    if let Some(w) = nested_widget(v) {
                        self.call(w, n, region);
                    }
                }
            }
        }
    }

    fn items(&mut self, items: &'a [Item], n: &Numbering, region: &Region) {
        for item in items {
            match item {
                Item::Widget(w) => self.call(w, n, region),
                Item::Expr(e) => self.exprs.push((n.of(e), region.clone(), key(e))),
                Item::If(i) => self.if_item(i, n, region),
                Item::For(f) => {
                    let index = n.of(f);
                    self.fors.push((index, region.clone(), for_key(f)));
                    let mut inner = region.clone();
                    inner.push(Scope::For(index));
                    self.items(&f.body, n, &inner);
                }
            }
        }
    }

    fn if_item(&mut self, i: &'a IfItem, n: &Numbering, region: &Region) {
        let index = n.of(i);
        self.ifs.push((index, region.clone(), key(&i.cond)));
        let mut then = region.clone();
        then.push(Scope::Then(index));
        self.items(&i.then, n, &then);
        let mut otherwise = region.clone();
        otherwise.push(Scope::Else(index));
        match &i.otherwise {
            Some(Else::If(next)) => self.if_item(next, n, &otherwise),
            Some(Else::Block(items)) => self.items(items, n, &otherwise),
            None => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Diffing a block

/// Why an edit can't be hot reloaded (the app needs a rebuild).
#[derive(Debug, Clone, PartialEq)]
pub struct NeedsRebuild {
    pub reason: String,
    /// The new source doesn't parse: likely mid-edit, and a build would
    /// fail anyway.
    pub syntax_error: bool,
}

impl std::fmt::Display for NeedsRebuild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

fn rebuild<T>(why: impl Into<String>) -> Result<T, NeedsRebuild> {
    Err(NeedsRebuild {
        reason: why.into(),
        syntax_error: false,
    })
}

fn syntax_error(why: String) -> NeedsRebuild {
    NeedsRebuild {
        reason: why,
        syntax_error: true,
    }
}

/// The closures in widget syntax of matched calls: (old body, new body).
type ClosurePairs<'a, 'b> = Vec<(&'a WidgetCall, &'b WidgetCall)>;

struct Differ<'a, 'b> {
    /// A `StyleSheet!`: entries can gain `Style` properties, not appear.
    sheet: bool,
    /// An identity patch (the compiled block against itself, for tests):
    /// every literal and value is sent.
    identity: bool,
    old: Old<'a>,
    used_calls: Vec<bool>,
    used: HashMap<u32, ()>,
    closures: ClosurePairs<'a, 'b>,
}

/// The patch that turns the compiled block `old` into `new`, plus the
/// closure bodies to diff as blocks of their own.
fn patch_block<'a, 'b>(
    site: Site,
    old: &'a [WidgetCall],
    new: &'b [WidgetCall],
    sheet: bool,
    identity: bool,
) -> Result<(BlockPatch, ClosurePairs<'a, 'b>), NeedsRebuild> {
    if sheet
        && !old
            .iter()
            .map(|c| path_text(&c.name))
            .eq(new.iter().map(|c| path_text(&c.name)))
    {
        // The sheet's struct changes.
        return rebuild("style sheet entries were added, removed or renamed");
    }
    let old = Old::new(old);
    let mut d = Differ {
        sheet,
        identity,
        used_calls: vec![false; old.calls.len()],
        old,
        used: HashMap::new(),
        closures: Vec::new(),
    };
    let roots = new
        .iter()
        .map(|c| d.call(c, &Vec::new()))
        .collect::<Result<_, _>>()?;
    Ok((BlockPatch { site, roots }, d.closures))
}

fn convert_lit(
    new: &LitValue,
    old: Option<&LitValue>,
    what: &dyn Fn() -> String,
) -> Result<Lit, NeedsRebuild> {
    Ok(match new {
        LitValue::Int(i) => Lit::Int(*i),
        LitValue::Float(f) => Lit::Float(*f),
        LitValue::Bool(b) => Lit::Bool(*b),
        LitValue::Value(v) => Lit::Expr(v.clone()),
        LitValue::Str(parts) => {
            let old_holes = old.map(LitValue::holes).unwrap_or_default();
            let mut out = Vec::new();
            for p in parts {
                match p {
                    StrPart::Text(t) => out.push(Part::Text(t.clone())),
                    StrPart::Hole { key, spec, .. } => {
                        let Some(i) = old_holes
                            .iter()
                            .position(|(k, s)| k == key && *s == spec.as_deref())
                        else {
                            return rebuild(format!(
                                "{}: `{{{key}}}` is new Rust code in a string",
                                what()
                            ));
                        };
                        out.push(Part::Hole(i as u32));
                    }
                }
            }
            Lit::Str(out)
        }
    })
}

/// Whether a literal can replace another in compiled code (same Rust type
/// family).
fn lit_compatible(old: &LitValue, new: &LitValue) -> bool {
    match (old, new) {
        (LitValue::Str(_), LitValue::Str(_)) => old.is_formatted() || !new.is_formatted(),
        (LitValue::Int(_), LitValue::Int(_)) => true,
        (LitValue::Float(_), LitValue::Float(_) | LitValue::Int(_)) => true,
        (LitValue::Bool(_), LitValue::Bool(_)) => true,
        // Types are checked when the app evaluates the value.
        (LitValue::Value(_), LitValue::Value(_)) => true,
        _ => false,
    }
}

impl<'a, 'b> Differ<'a, 'b> {
    fn take(&mut self, index: u32, what: &str) -> Result<(), NeedsRebuild> {
        if self.used.insert(index, ()).is_some() {
            return rebuild(format!("{what} is used twice"));
        }
        Ok(())
    }

    /// Whether old call `o` can become `c` (keeping its Rust code).
    fn matches(&self, o: &CallInfo, c: &WidgetCall, region: &Region) -> bool {
        if o.region != *region || o.name != path_text(&c.name) {
            return false;
        }
        if o.positional.len() != c.positional.len() {
            return false;
        }
        for (op, np) in o.positional.iter().zip(&c.positional) {
            match (op, pos_info(np)) {
                (PosInfo::Expr(a), PosInfo::Expr(b)) if *a == b => {}
                (PosInfo::Lit(a), PosInfo::Lit(b)) if lit_compatible(a, &b) => {}
                _ => return false,
            }
        }
        // Every compiled argument must still be there; Rust code unchanged.
        for (name, info) in &o.named {
            let Some(arg) = c.named.iter().find(|a| a.name == name) else {
                if matches!(info, NamedInfo::Widgets) {
                    continue;
                }
                return false;
            };
            let ok = match (info, named_info(&arg.value)) {
                (NamedInfo::Expr(a), NamedInfo::Expr(b)) => *a == b,
                (NamedInfo::Closure { head: a }, NamedInfo::Closure { head: b }) => *a == b,
                (NamedInfo::Lit(a), NamedInfo::Lit(b)) => lit_compatible(a, &b),
                (NamedInfo::Widgets, NamedInfo::Widgets) => true,
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        // No new Rust code.
        c.named.iter().all(|a| {
            o.named.iter().any(|(n, _)| a.name == n)
                || matches!(named_info(&a.value), NamedInfo::Lit(_) | NamedInfo::Widgets)
        })
    }

    fn call(&mut self, c: &'b WidgetCall, region: &Region) -> Result<Node, NeedsRebuild> {
        let name = path_text(&c.name);
        let found = (0..self.old.calls.len())
            .find(|&i| !self.used_calls[i] && self.matches(&self.old.calls[i], c, region));
        let Some(i) = found else {
            return self.fresh(c, region);
        };
        self.used_calls[i] = true;
        let o = &self.old.calls[i];
        let origin = o.index;
        let old_call = o.call;
        let old_positional: Vec<Option<LitValue>> = o
            .positional
            .iter()
            .map(|p| match p {
                PosInfo::Lit(l) => Some(l.clone()),
                PosInfo::Expr(_) => None,
            })
            .collect();
        let old_named: Vec<(String, Option<LitValue>)> = o
            .named
            .iter()
            .map(|(n, info)| {
                let lit = match info {
                    NamedInfo::Lit(l) => Some(l.clone()),
                    _ => None,
                };
                (n.clone(), lit)
            })
            .collect();
        let what = || format!("`{name}(..)`");
        let mut positional = Vec::new();
        for (old_lit, v) in old_positional.iter().zip(&c.positional) {
            positional.push(match (old_lit, v) {
                (Some(old_lit), Value::Expr(e)) => {
                    let new_lit = literal(e).expect("matched as a literal");
                    if !self.identity
                        && matches!(new_lit, LitValue::Value(_))
                        && new_lit == *old_lit
                    {
                        None
                    } else {
                        Some(convert_lit(&new_lit, Some(old_lit), &what)?)
                    }
                }
                _ => None,
            });
        }
        let mut named = Vec::new();
        for arg in &c.named {
            let arg_name = arg.name.to_string();
            let old_info = old_named.iter().find(|(n, _)| *n == arg_name);
            if let Some(l) = arg_literal(&arg.value) {
                match old_info {
                    // An unchanged value is left to the compiled code (it
                    // may be one the app can't evaluate, like a user's
                    // `Palette::INK`), except in identity patches, which
                    // check that the app evaluates it as compiled.
                    Some((_, Some(old_lit)))
                        if !self.identity && matches!(l, LitValue::Value(_)) && l == *old_lit => {}
                    Some((_, Some(old_lit))) => {
                        let lit = convert_lit(&l, Some(old_lit), &what)?;
                        named.push((arg_name, Arg::Lit(lit)));
                    }
                    Some((_, None)) => unreachable!("matched: compiled arg was a literal"),
                    None => {
                        let lit = self.new_lit(&name, &arg_name, &l)?;
                        named.push((arg_name, Arg::NewLit(lit)));
                    }
                }
                continue;
            }
            match &arg.value {
                // A compiled expression (not a literal) is kept as it is.
                ArgValue::Value(Value::Expr(_)) => {}
                ArgValue::Value(Value::Closure(nc)) => {
                    let old_arg = old_call
                        .named
                        .iter()
                        .find(|a| a.name == arg.name)
                        .expect("matched");
                    if let ArgValue::Value(Value::Closure(oc)) = &old_arg.value {
                        self.closures.push((&oc.body, &nc.body));
                    }
                }
                ArgValue::Value(Value::Widget(w)) => {
                    self.check_widget_setter(&name, &arg_name, old_info.is_some())?;
                    let node = self.call(w, region)?;
                    named.push((
                        arg_name,
                        Arg::Widgets {
                            many: false,
                            nodes: vec![node],
                        },
                    ));
                }
                ArgValue::Children(items) | ArgValue::Child(items) => {
                    self.check_widget_setter(&name, &arg_name, old_info.is_some())?;
                    let nodes = self.items(items, region)?;
                    named.push((
                        arg_name,
                        Arg::Widgets {
                            many: matches!(arg.value, ArgValue::Children(_)),
                            nodes,
                        },
                    ));
                }
            }
        }
        Ok(Node::Call(Call {
            origin: Some(origin),
            name,
            positional,
            named,
        }))
    }

    fn check_widget_setter(
        &self,
        name: &str,
        arg: &str,
        compiled: bool,
    ) -> Result<(), NeedsRebuild> {
        if compiled
            || builtin(name)
                .and_then(|b| b.widgets)
                .is_some_and(|(n, _)| n == arg)
        {
            Ok(())
        } else {
            rebuild(format!("`{arg}:` on `{name}(..)` is new"))
        }
    }

    fn new_lit(&self, name: &str, arg: &str, l: &LitValue) -> Result<Lit, NeedsRebuild> {
        let lit = convert_lit(l, None, &|| format!("`{name}(..)`"))?;
        let target = if self.sheet { "Style" } else { name };
        match builtin(target).and_then(|b| b.lit(arg)) {
            Some(kind) if kind.accepts(&lit) => Ok(lit),
            Some(_) => rebuild(format!(
                "`{arg}:` on `{name}(..)` doesn't take {}",
                lit.kind_name()
            )),
            None => rebuild(format!("`{arg}:` on `{name}(..)` is a new argument")),
        }
    }

    /// A call with no compiled counterpart: only a built-in made of
    /// literals.
    fn fresh(&mut self, c: &'b WidgetCall, region: &Region) -> Result<Node, NeedsRebuild> {
        let name = path_text(&c.name);
        if self.sheet {
            return rebuild(format!(
                "`{}`: a property was removed or is new Rust code",
                name.replace("::", ".")
            ));
        }
        let Some(b) = builtin(&name).filter(|b| !nilk_hot::NOT_CREATABLE.contains(&b.name)) else {
            return rebuild(format!("`{name}(..)` is new or has new Rust code"));
        };
        if c.positional.len() != b.positional.len() {
            return rebuild(format!(
                "`{name}(..)` takes {} positional arguments",
                b.positional.len()
            ));
        }
        let mut positional = Vec::new();
        for (v, kind) in c.positional.iter().zip(b.positional) {
            let lit = match v {
                Value::Expr(e) => literal(e),
                _ => None,
            };
            let Some(lit) = lit else {
                return rebuild(format!("`{name}(..)` is new and has Rust code"));
            };
            let lit = convert_lit(&lit, None, &|| format!("`{name}(..)`"))?;
            if !kind.accepts(&lit) {
                return rebuild(format!("`{name}(..)` doesn't take {}", lit.kind_name()));
            }
            positional.push(Some(lit));
        }
        let mut named = Vec::new();
        for arg in &c.named {
            let arg_name = arg.name.to_string();
            if let Some(l) = arg_literal(&arg.value) {
                named.push((
                    arg_name.clone(),
                    Arg::NewLit(self.new_lit(&name, &arg_name, &l)?),
                ));
                continue;
            }
            match &arg.value {
                ArgValue::Value(Value::Expr(_)) => {
                    return rebuild(format!(
                        "`{arg_name}:` on the new `{name}(..)` is Rust code"
                    ));
                }
                ArgValue::Value(Value::Closure(_)) => {
                    return rebuild(format!(
                        "`{arg_name}:` on the new `{name}(..)` is a closure"
                    ));
                }
                ArgValue::Value(Value::Widget(w)) => {
                    self.check_widget_setter(&name, &arg_name, false)?;
                    let node = self.call(w, region)?;
                    named.push((
                        arg_name,
                        Arg::Widgets {
                            many: false,
                            nodes: vec![node],
                        },
                    ));
                }
                ArgValue::Children(items) | ArgValue::Child(items) => {
                    self.check_widget_setter(&name, &arg_name, false)?;
                    let nodes = self.items(items, region)?;
                    named.push((
                        arg_name,
                        Arg::Widgets {
                            many: matches!(arg.value, ArgValue::Children(_)),
                            nodes,
                        },
                    ));
                }
            }
        }
        Ok(Node::Call(Call {
            origin: None,
            name,
            positional,
            named,
        }))
    }

    fn items(&mut self, items: &'b [Item], region: &Region) -> Result<Vec<Node>, NeedsRebuild> {
        items.iter().map(|i| self.item(i, region)).collect()
    }

    fn item(&mut self, item: &'b Item, region: &Region) -> Result<Node, NeedsRebuild> {
        match item {
            Item::Widget(w) => self.call(w, region),
            Item::Expr(e) => {
                let k = key(e);
                let index = self
                    .old
                    .exprs
                    .iter()
                    .find(|(i, r, ek)| r == region && *ek == k && !self.used.contains_key(i))
                    .map(|(i, ..)| *i);
                let Some(index) = index else {
                    return rebuild(format!("`{{{k}}}` is new Rust code"));
                };
                self.take(index, "an `{expr}` item")?;
                Ok(Node::Expr(index))
            }
            Item::If(i) => self.if_item(i, region),
            Item::For(f) => {
                let k = for_key(f);
                let index = self
                    .old
                    .fors
                    .iter()
                    .find(|(i, r, fk)| r == region && *fk == k && !self.used.contains_key(i))
                    .map(|(i, ..)| *i);
                let Some(index) = index else {
                    return rebuild(format!("`for {k}` is new Rust code"));
                };
                self.take(index, "a `for`")?;
                let mut inner = region.clone();
                inner.push(Scope::For(index));
                Ok(Node::For {
                    index,
                    body: self.items(&f.body, &inner)?,
                })
            }
        }
    }

    fn if_item(&mut self, i: &'b IfItem, region: &Region) -> Result<Node, NeedsRebuild> {
        let k = key(&i.cond);
        let index = self
            .old
            .ifs
            .iter()
            .find(|(n, r, ck)| r == region && *ck == k && !self.used.contains_key(n))
            .map(|(n, ..)| *n);
        let Some(index) = index else {
            return rebuild(format!("`if {k}` is new Rust code"));
        };
        self.take(index, "an `if`")?;
        let mut then_region = region.clone();
        then_region.push(Scope::Then(index));
        let mut else_region = region.clone();
        else_region.push(Scope::Else(index));
        let then = self.items(&i.then, &then_region)?;
        let otherwise = match &i.otherwise {
            None => Vec::new(),
            Some(Else::If(next)) => vec![self.if_item(next, &else_region)?],
            Some(Else::Block(items)) => self.items(items, &else_region)?,
        };
        Ok(Node::If {
            index,
            then,
            otherwise,
        })
    }
}

/// The patch for a block compared with itself: every part kept, every
/// literal as it is. Used by the identity test mode.
pub fn identity_patch(site: Site, roots: &[WidgetCall]) -> Option<BlockPatch> {
    patch_block(site, roots, roots, false, true)
        .ok()
        .map(|(p, _)| p)
}

/// [`identity_patch`] for a `StyleSheet!` ([`crate::stylesheet::Sheets::calls`]).
pub fn identity_sheet_patch(site: Site, entries: &[WidgetCall]) -> Option<BlockPatch> {
    patch_block(site, entries, entries, true, true)
        .ok()
        .map(|(p, _)| p)
}

// ---------------------------------------------------------------------------
// Files

/// A `ui!` / `rsx!` invocation found in source.
struct FoundBlock {
    kind: Kind,
    tokens: TokenStream,
    /// The span of the first token inside the braces.
    first: Option<Span>,
}

fn find_blocks(ts: TokenStream, out: &mut Vec<FoundBlock>) {
    let tokens: Vec<TokenTree> = ts.into_iter().collect();
    for (i, tt) in tokens.iter().enumerate() {
        if let TokenTree::Group(g) = tt {
            if let Some(kind) = block_macro(&tokens, i) {
                out.push(FoundBlock {
                    kind,
                    tokens: g.stream(),
                    first: g.stream().into_iter().next().map(|t| t.span()),
                });
            }
            find_blocks(g.stream(), out);
        }
    }
}

/// The file's tokens with every block's contents left out.
fn outside_blocks(ts: TokenStream) -> String {
    let mut s = String::new();
    write_key(ts, &mut s);
    s
}

/// The block's root calls (a sheet's entries).
fn parse_block(b: &FoundBlock) -> syn::Result<Vec<WidgetCall>> {
    Ok(match b.kind {
        Kind::Rsx => {
            syn::parse2::<crate::rsx::RsxBody>(b.tokens.clone())?
                .into_body()?
                .widgets
        }
        Kind::Ui => syn::parse2::<Body>(b.tokens.clone())?.widgets,
        Kind::Sheet => syn::parse2::<crate::stylesheet::Sheets>(b.tokens.clone())?.calls(),
    })
}

/// The patches that turn the compiled `old` source of `file` into `new`:
/// one per changed block (unchanged blocks get none, so they use their
/// compiled code). `Err` when the change needs a rebuild.
pub fn diff_file(file: &str, old: &str, new: &str) -> Result<Vec<BlockPatch>, NeedsRebuild> {
    let parse = |src: &str| -> Result<TokenStream, NeedsRebuild> {
        src.parse::<TokenStream>().map_err(|e| {
            let at = e.span().start();
            syntax_error(format!(
                "{file}:{}:{}: doesn't parse (unclosed string or bracket?)",
                at.line,
                at.column + 1
            ))
        })
    };
    let (old_ts, new_ts) = (parse(old)?, parse(new)?);
    if outside_blocks(old_ts.clone()) != outside_blocks(new_ts.clone()) {
        return rebuild(format!("{file} changed outside ui!/rsx! blocks"));
    }
    let (mut old_blocks, mut new_blocks) = (Vec::new(), Vec::new());
    find_blocks(old_ts, &mut old_blocks);
    find_blocks(new_ts, &mut new_blocks);
    if old_blocks.len() != new_blocks.len() {
        return rebuild(format!("{file}: ui!/rsx! blocks were added or removed"));
    }
    let mut patches = Vec::new();
    for (o, n) in old_blocks.iter().zip(&new_blocks) {
        // Nested blocks are compared on their own.
        if outside_blocks(o.tokens.clone()) == outside_blocks(n.tokens.clone()) {
            continue;
        }
        let Some(first) = o.first else {
            return rebuild("an empty block changed");
        };
        // The compiled source parsed (it compiled).
        let old_body = parse_block(o).map_err(|e| syntax_error(format!("{file}: {e}")))?;
        let new_body = parse_block(n).map_err(|e| {
            let at = e.span().start();
            syntax_error(format!("{file}:{}:{}: {e}", at.line, at.column + 1))
        })?;
        diff_blocks(
            site_of(first, file),
            &old_body,
            &new_body,
            file,
            &mut patches,
            o.kind == Kind::Sheet,
        )?;
    }
    Ok(patches)
}

fn diff_blocks(
    site: Site,
    old: &[WidgetCall],
    new: &[WidgetCall],
    file: &str,
    out: &mut Vec<BlockPatch>,
    sheet: bool,
) -> Result<(), NeedsRebuild> {
    let (patch, closures) = patch_block(site, old, new, sheet, false)?;
    out.push(patch);
    for (o, n) in closures {
        if key(o) == key(n) {
            continue;
        }
        diff_blocks(
            site_of(first_span(o), file),
            std::slice::from_ref(o),
            std::slice::from_ref(n),
            file,
            out,
            false,
        )?;
    }
    Ok(())
}

/// The span of a call's first token (its name).
pub fn first_span(c: &WidgetCall) -> Span {
    c.name
        .leading_colon
        .as_ref()
        .map(|t| t.spans[0])
        .unwrap_or_else(|| c.name.segments[0].ident.span())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(old: &str, new: &str) -> Result<Vec<BlockPatch>, NeedsRebuild> {
        diff_file("/app/src/lib.rs", old, new)
    }

    fn one(old: &str, new: &str) -> Vec<Node> {
        let mut p = diff(old, new).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        p.remove(0).roots
    }

    const COUNTER: &str = r#"
fn app() -> Widget {
    let mut count = use_signal(|| 0);
    ui! {
        Column(spacing: 12, children: [
            Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),
        ])
    }
}
"#;

    #[test]
    fn unchanged_file_has_no_patches() {
        assert_eq!(diff(COUNTER, COUNTER).unwrap(), vec![]);
        // Layout and comments don't matter.
        let reformatted = COUNTER.replace("spacing: 12,", "spacing: 12, // gap\n");
        assert_eq!(diff(COUNTER, &reformatted).unwrap(), vec![]);
    }

    #[test]
    fn literal_edits_keep_the_compiled_calls() {
        let new = COUNTER
            .replace("spacing: 12", "spacing: 20")
            .replace("Count: {count}", "Total: {count}!")
            .replace(r#""+1""#, r#""Add one""#);
        let p = diff(COUNTER, &new).unwrap();
        assert_eq!(p[0].site.line, 5);
        assert_eq!(p[0].site.column, 8);
        let Node::Call(column) = &p[0].roots[0] else {
            panic!()
        };
        assert_eq!(column.origin, Some(0));
        assert_eq!(column.named[0], ("spacing".into(), Arg::Lit(Lit::Int(20))));
        let Arg::Widgets { many: true, nodes } = &column.named[1].1 else {
            panic!()
        };
        let Node::Call(text) = &nodes[0] else {
            panic!()
        };
        assert_eq!(
            text.positional[0],
            Some(Lit::Str(vec![
                Part::Text("Total: ".into()),
                Part::Hole(0),
                Part::Text("!".into())
            ]))
        );
        let Node::Call(button) = &nodes[1] else {
            panic!()
        };
        assert_eq!(button.origin, Some(2));
        // The handler is compiled code: not in the patch.
        assert_eq!(button.named.len(), 1);
    }

    #[test]
    fn structure_edits_reuse_calls_and_add_builtins() {
        let new = COUNTER.replace(
            r#"Text("Count: {count}"),"#,
            r#"Row(spacing: 4, children: [Text("Count: {count}"), Text("taps")]),"#,
        );
        let roots = one(COUNTER, &new);
        let Node::Call(column) = &roots[0] else {
            panic!()
        };
        let Arg::Widgets { nodes, .. } = &column.named[1].1 else {
            panic!()
        };
        let Node::Call(row) = &nodes[0] else { panic!() };
        assert_eq!(row.origin, None);
        assert_eq!(row.named[0], ("spacing".into(), Arg::NewLit(Lit::Int(4))));
        let Arg::Widgets { nodes: inner, .. } = &row.named[1].1 else {
            panic!()
        };
        let (Node::Call(a), Node::Call(b)) = (&inner[0], &inner[1]) else {
            panic!()
        };
        assert_eq!(
            a.origin,
            Some(1),
            "the compiled Text with its {{count}} hole"
        );
        assert_eq!(b.origin, None);
    }

    #[test]
    fn rust_code_changes_need_a_rebuild() {
        let cases = [
            ("count += 1", "count += 2"),
            ("Count: {count}", "Count: {count * 2}"),
            ("Column(spacing: 12", "Column(spacing: gap"),
            ("let mut count", "let mut  total"),
            (r#"Text("Count: {count}"),"#, r#"Card(title: "x"),"#),
            (r#"Text("Count: {count}"),"#, r#"Text("a", max_lines: n),"#),
        ];
        for (from, to) in cases {
            let new = COUNTER.replace(from, to);
            assert_ne!(new, COUNTER, "{from}");
            assert!(
                diff(COUNTER, &new).is_err(),
                "{from} -> {to} should need a rebuild"
            );
        }
        // Half-typed edits are syntax errors (wait), not rebuilds.
        for broken in [
            COUNTER.replace(r#"Text("Count: {count}"),"#, r#"Text("Count: {count}),"#),
            COUNTER.replace("spacing: 12,", "spacing: ,"),
        ] {
            let e = diff(COUNTER, &broken).unwrap_err();
            assert!(e.syntax_error, "{e}");
        }
        assert!(
            !diff(COUNTER, &COUNTER.replace("+= 1", "+= 2"))
                .unwrap_err()
                .syntax_error
        );

        // Moving a compiled call is fine; duplicating it is not.
        let dup = COUNTER.replace(
            r#"Button(label: "+1", on_pressed: move |_| count += 1),"#,
            r#"Button(label: "+1", on_pressed: move |_| count += 1),
               Button(label: "+1", on_pressed: move |_| count += 1),"#,
        );
        assert!(diff(COUNTER, &dup).is_err());
    }

    #[test]
    fn if_for_and_expr_items() {
        let old = r#"ui! { Column(children: [
            if on { Text("on") } else { Text("off") },
            for item in items.iter() { Text("{item.name}", key: item.id) },
            {extra},
        ]) }"#;
        let new = r#"ui! { Column(children: [
            {extra},
            for item in items.iter() { Row(children: [Text("- {item.name}", key: item.id)]) },
            if on { Text("ON") } else { Text("off"), Text("!") },
        ]) }"#;
        let roots = one(old, new);
        let Node::Call(col) = &roots[0] else { panic!() };
        let Arg::Widgets { nodes, .. } = &col.named[0].1 else {
            panic!()
        };
        assert!(matches!(nodes[0], Node::Expr(_)));
        let Node::For { body, .. } = &nodes[1] else {
            panic!()
        };
        let Node::Call(row) = &body[0] else { panic!() };
        assert_eq!(row.origin, None);
        let Node::If {
            then, otherwise, ..
        } = &nodes[2]
        else {
            panic!()
        };
        assert_eq!((then.len(), otherwise.len()), (1, 2));

        // A call can't leave its branch or loop.
        let escape = r#"ui! { Column(children: [
            if on { } else { Text("off") },
            Text("on"),
            for item in items.iter() { Text("{item.name}", key: item.id) },
            {extra},
        ]) }"#;
        // `Text("on")` became a fresh Text: allowed.
        assert!(diff(old, escape).is_ok());
        let escape_hole = r#"ui! { Column(children: [
            if on { Text("on") } else { Text("off") },
            Text("{item.name}", key: item.id),
            for item in items.iter() { },
            {extra},
        ]) }"#;
        assert!(diff(old, escape_hole).is_err());
    }

    #[test]
    fn rsx_blocks_and_closure_bodies() {
        let old = r#"
fn list() -> Widget {
    rsx! {
        <View>
            <Text>"Hi"</Text>
            <SizedBox height={300}>
                <ListView::builder item_count={20} item_builder={|i| <Text>"row {i}"</Text>} />
            </SizedBox>
        </View>
    }
}"#;
        // Only the closure body changes: one patch, for its block.
        let new = old.replace(r#""row {i}""#, r#""Row #{i}""#);
        let p = diff(old, &new).unwrap();
        assert_eq!(
            p.len(),
            2,
            "outer block (unchanged calls) and the closure body"
        );
        let body = &p[1];
        assert_eq!(body.site.line, 7);
        let Node::Call(text) = &body.roots[0] else {
            panic!()
        };
        assert_eq!(
            text.positional[0],
            Some(Lit::Str(vec![Part::Text("Row #".into()), Part::Hole(0)]))
        );
    }

    #[test]
    fn nested_macros_are_their_own_blocks() {
        let old = r#"rsx! {
            <FlatList data={todos()} render_item={move |t: &Todo, _| rsx! { <Text>"{t.title}"</Text> }} />
        }"#;
        let new = old.replace(r#""{t.title}""#, r#""• {t.title}""#);
        let p = diff(old, &new).unwrap();
        assert_eq!(p.len(), 1, "only the inner block changed: {p:?}");
        assert_eq!(
            p[0].site.column,
            old.lines().nth(1).unwrap().find("<Text>").unwrap() as u32
        );
    }

    #[test]
    fn identity_patches_exist_for_every_block_shape() {
        let body: Body = syn::parse_str(
            r#"Column(children: [
                Text("a {b:>3}"),
                if x { Text("y") } else if z { } else { {w} },
                for i in 0..3 { Text("{i}", key: i) },
                Image::network(url, height: 4),
                SizedBox(child: Text("c")),
            ])"#,
        )
        .unwrap();
        let site = Site {
            file: "f.rs".into(),
            line: 1,
            column: 0,
        };
        let p = identity_patch(site, &body.widgets).unwrap();
        assert_eq!(p.roots.len(), 1);
    }
}
