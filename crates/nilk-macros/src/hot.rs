//! The hot-reload version of a block (with nilk's `hot-reload` feature).
//!
//! ```text
//! match lookup(file!(), line, column, IDENTITY_JSON) {
//!     Some(patch) => { phase 1; render(scope) }
//!     None => the block's code
//! }
//! ```
//!
//! Phase 1 evaluates every compiled call the patch uses, children first:
//! the builder with its Rust expressions in place and its literals from
//! the patch, stored in a slot with the code that gives it its widget
//! arguments later. `if`s, `for`s and `{expr}` items are evaluated the
//! same way. Phase 2 (`render`, in nilk-core) builds the patch's tree from
//! the slots. See `nilk_core::hot`.

use nilk_hot::Site;
use nilk_syntax::hot::{
    LitValue, Numbering, StrPart, first_span, identity_patch, literal, value_call,
};
use nilk_syntax::{ArgValue, Else, Item, Value, WidgetCall};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::LitStr;
use syn::spanned::Spanned;

use crate::ui::{Gen, ctor, expr};

/// A whole `ui!` / `rsx!` block; `first` is its first token.
pub fn block(roots: &[WidgetCall], first: Span, fallback: TokenStream) -> TokenStream {
    hot(roots, first, fallback)
}

/// The body of a closure in widget syntax (`item_builder: |i| Text(..)`):
/// a block of its own, evaluating to a node rather than a builder.
pub fn closure_body(body: &WidgetCall, fallback: TokenStream) -> TokenStream {
    hot(std::slice::from_ref(body), first_span(body), fallback)
}

fn hot(roots: &[WidgetCall], first: Span, fallback: TokenStream) -> TokenStream {
    let start = first.start();
    let (line, column) = (start.line as u32, start.column as u32);
    let site = Site {
        file: String::new(),
        line,
        column,
    };
    let identity = identity_patch(site, roots)
        .and_then(|p| serde_json::to_string(&p).ok())
        .unwrap_or_default();
    let numbering = Numbering::new(roots);
    let p = Phase1 { n: &numbering };
    let scope = scope_ident(0);
    let code: Vec<_> = roots.iter().map(|r| p.call(r, &scope, 0)).collect();
    quote! {{
        #[allow(unused_imports)]
        use ::nilk::__private::hot::{
            PickNode as _, PickValue as _, ViaHot as _, ViaNone as _,
        };
        match ::nilk::__private::hot::lookup(::core::file!(), #line, #column, #identity) {
            ::core::option::Option::Some(__nilk_patch) => {
                #[allow(unused_mut)]
                let mut #scope = ::nilk::__private::hot::Scope::new(&__nilk_patch);
                #(#code)*
                ::nilk::__private::hot::render(#scope)
            }
            ::core::option::Option::None => #fallback,
        }
    }}
}

fn scope_ident(depth: usize) -> Ident {
    format_ident!("__nilk_s{}", depth)
}

fn witness(i: u32) -> Ident {
    format_ident!("__nilk_t{}", i)
}

struct Phase1<'a> {
    n: &'a Numbering,
}

const HOT: Gen = Gen { hot: true };

impl Phase1<'_> {
    /// Evaluates call `c` (after its nested calls) into `scope` if the
    /// patch uses it; defines its witness either way.
    fn call(&self, c: &WidgetCall, scope: &Ident, depth: usize) -> TokenStream {
        let i = self.n.of(c);
        let mut pre = Vec::new();
        let mut chain = Vec::new();
        let mut picks = Vec::new();
        let mut finish = Vec::new();
        let mut names = Vec::new();
        let mut lists = false;
        let positional: Vec<_> = c
            .positional
            .iter()
            .enumerate()
            .map(|(k, v)| match v {
                Value::Expr(e) => lit_or_expr(e, quote!(__c.pos(#k))),
                other => HOT.value(other),
            })
            .collect();
        for arg in &c.named {
            let method = &arg.name;
            let name = method.to_string();
            match &arg.value {
                ArgValue::Value(Value::Expr(e)) => {
                    let v = lit_or_expr(e, quote!(__c.named(#name)));
                    chain.push(quote_spanned!(method.span()=> let __b = __b.#method(#v);));
                }
                ArgValue::Value(v @ Value::Closure(_)) => {
                    let v = HOT.value(v);
                    chain.push(quote_spanned!(method.span()=> let __b = __b.#method(#v);));
                }
                ArgValue::Value(v @ Value::Widget(w)) if value_call(w).is_some() => {
                    let v = value(HOT.value(v), quote!(__c.named(#name)));
                    chain.push(quote_spanned!(method.span()=> let __b = __b.#method(#v);));
                }
                ArgValue::Value(Value::Widget(w)) => {
                    pre.push(self.call(w, scope, depth));
                    let t = witness(self.n.of(w));
                    let k = format_ident!("__nilk_k{}", self.n.of(w));
                    picks.push(quote!(let #k = (&#t).pick();));
                    finish.push(quote_spanned!(method.span()=>
                        let __b = __b.#method(__w.value(#k, #name)?);
                    ));
                    names.push(name);
                }
                ArgValue::Children(items) => {
                    pre.push(self.items(items, scope, depth));
                    finish.push(quote_spanned!(method.span()=>
                        let __b = __b.#method(__w.many(#name)?);
                    ));
                    names.push(name);
                    lists = true;
                }
                ArgValue::Child(items) => {
                    pre.push(self.items(items, scope, depth));
                    finish.push(quote_spanned!(method.span()=>
                        let __b = __b.#method(__w.one(#name)?);
                    ));
                    names.push(name);
                    lists = true;
                }
            }
        }
        let ctor = ctor(c);
        let t = witness(i);
        let (children, done) = if lists {
            (quote!(_), quote!(::nilk::__private::hot::done(__b, __w)))
        } else {
            (quote!(()), quote!(__b))
        };
        quote! {
            #(#pre)*
            let #t = match #scope.call(#i) {
                ::core::option::Option::Some(__c) => {
                    let __b = #ctor(#(#positional),*);
                    #(#chain)*
                    let __hot = (&::nilk::__private::hot::Probe::of(&__b)).hot();
                    #(#picks)*
                    let __slot = ::nilk::__private::hot::Slot::new(
                        __b,
                        __hot,
                        &[#(#names),*],
                        move |__b, __w: &mut ::nilk::__private::hot::Widgets<#children>| {
                            #(#finish)*
                            ::core::result::Result::Ok(#done)
                        },
                    );
                    let __t = ::nilk::__private::hot::Witness::of(&__slot);
                    #scope.put_call(#i, __slot.boxed((&__t).pick()));
                    __t
                }
                ::core::option::Option::None => ::nilk::__private::hot::Witness::new(),
            };
        }
    }

    fn items(&self, items: &[Item], scope: &Ident, depth: usize) -> TokenStream {
        items.iter().map(|i| self.item(i, scope, depth)).collect()
    }

    fn item(&self, item: &Item, scope: &Ident, depth: usize) -> TokenStream {
        match item {
            Item::Widget(w) => self.call(w, scope, depth),
            Item::Expr(e) => {
                let i = self.n.of(e);
                let v = expr(e);
                quote_spanned! {e.span()=>
                    if #scope.wants(#i) {
                        #scope.put_expr(#i, ::nilk::__private::widget(#v));
                    }
                }
            }
            Item::If(c) => self.if_item(c, scope, depth),
            Item::For(f) => {
                let i = self.n.of(f);
                let (pat, iter) = (&f.pat, &f.iter);
                let inner = scope_ident(depth + 1);
                let body = self.items(&f.body, &inner, depth + 1);
                quote! {
                    if #scope.wants(#i) {
                        let mut __its = ::std::vec::Vec::new();
                        for #pat in #iter {
                            #[allow(unused_mut)]
                            let mut #inner = #scope.iteration();
                            #body
                            __its.push(#inner);
                        }
                        #scope.put_for(#i, __its);
                    }
                }
            }
        }
    }

    fn if_item(&self, c: &nilk_syntax::IfItem, scope: &Ident, depth: usize) -> TokenStream {
        let i = self.n.of(c);
        let cond = &c.cond;
        let then = self.items(&c.then, scope, depth);
        let otherwise = match &c.otherwise {
            None => TokenStream::new(),
            Some(Else::If(next)) => self.if_item(next, scope, depth),
            Some(Else::Block(items)) => self.items(items, scope, depth),
        };
        // `if let` bindings stay in scope of the branch.
        quote! {
            if #scope.wants(#i) {
                if #cond {
                    #scope.put_if(#i, true);
                    #then
                } else {
                    #scope.put_if(#i, false);
                    #otherwise
                }
            }
        }
    }
}

/// A literal argument (`v`: its value in the patch, if any), or the
/// expression as compiled.
fn lit_or_expr(e: &syn::Expr, v: TokenStream) -> TokenStream {
    match literal(e) {
        Some(lit @ LitValue::Str(_)) if lit.is_formatted() => {
            let LitValue::Str(parts) = lit else {
                unreachable!()
            };
            let mut holes = Vec::new();
            let mut orig = Vec::new();
            for p in &parts {
                match p {
                    StrPart::Text(t) => orig.push(quote!(::nilk::__private::hot::P::Text(#t))),
                    StrPart::Hole { expr, spec, .. } => {
                        let k = holes.len() as u32;
                        // Call-site spans: lints about this code (like
                        // `useless_format`) are not the user's business.
                        holes.push(match spec {
                            Some(s) => {
                                let fmt = LitStr::new(&format!("{{:{s}}}"), Span::call_site());
                                quote!(::std::format!(#fmt, #expr))
                            }
                            None => quote!(::std::string::ToString::to_string(&#expr)),
                        });
                        orig.push(quote!(::nilk::__private::hot::P::Hole(#k)));
                    }
                }
            }
            quote_spanned! {e.span()=>
                ::nilk::__private::hot::string(#v, &[#(#holes),*], &[#(#orig),*])
            }
        }
        Some(LitValue::Value(_)) => {
            let e = expr(e);
            value(e, v)
        }
        Some(_) => quote_spanned!(e.span()=> ::nilk::__private::hot::lit(#e, #v)),
        None => expr(e),
    }
}

/// A value expression (`Colors::RED`) as compiled, or the patch's value
/// `v` for it. `__c` is the call's patch.
pub(crate) fn value(compiled: TokenStream, v: TokenStream) -> TokenStream {
    quote! {
        ::nilk::__private::hot::value(#compiled, #v, __c.identity())
    }
}
