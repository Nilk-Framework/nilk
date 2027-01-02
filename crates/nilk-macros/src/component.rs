//! `#[component]`: turns `fn Name(props..) -> Widget` into a widget type.
//!
//! Generates:
//! - `NameProps`, the props (`Clone + PartialEq`, compared to skip
//!   re-renders);
//! - `Name<..>`, a builder with one setter per prop plus `key`, whose type
//!   parameters track which required props are set (`Unset`/`Set`);
//! - `impl From<Name<Set, ..>> for Widget`, available only once every
//!   required prop is set, with a readable error otherwise;
//! - the render function, renamed `__Name_render`.
//!
//! A generic component's own parameters come first on each of these
//! (`Name<T, ..>`), with their bounds.

use proc_macro2::{TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Expr, FnArg, GenericParam, Ident, ItemFn, Pat, PatType, Type};

#[allow(clippy::large_enum_variant)] // see nilk-syntax
enum PropDefault {
    /// Must be set.
    Required,
    /// `Option<T>`, `Widget`, or `#[props(default)]`.
    Trait,
    /// `#[props(default = expr)]`.
    Expr(Expr),
}

enum Setter {
    /// `impl Into<T>`.
    Into,
    /// The type itself, for a type that names a generic parameter: the
    /// compiler can't infer `T` through `impl Into<T>`.
    Exact,
    /// `Option<T>` field: `impl Into<T>`, stored as `Some`.
    Option(Type),
    /// `EventHandler<T>`: a closure.
    Handler(Type),
    /// `children: Widget` / `children: Vec<Widget>`: any iterable of
    /// widgets.
    Children { vec: bool },
}

struct Field {
    name: Ident,
    ty: Type,
    default: PropDefault,
    setter: Setter,
}

pub fn expand(mut f: ItemFn) -> syn::Result<TokenStream> {
    let name = f.sig.ident.clone();
    if let Some(lifetime) = f.sig.generics.lifetimes().next() {
        return Err(syn::Error::new(
            lifetime.span(),
            "components cannot have lifetime parameters: props are `'static`",
        ));
    }
    let type_params: Vec<Ident> = f
        .sig
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(t.ident.clone()),
            GenericParam::Const(c) => Some(c.ident.clone()),
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    if let Some(asyncness) = f.sig.asyncness {
        return Err(syn::Error::new(
            asyncness.span(),
            "components cannot be async",
        ));
    }

    let mut fields = Vec::new();
    for arg in &mut f.sig.inputs {
        let FnArg::Typed(PatType { attrs, pat, ty, .. }) = arg else {
            return Err(syn::Error::new(arg.span(), "components cannot take `self`"));
        };
        let Pat::Ident(pat_ident) = &**pat else {
            return Err(syn::Error::new(
                pat.span(),
                "component arguments must be plain identifiers",
            ));
        };
        let field_name = pat_ident.ident.clone();
        if field_name == "key" || field_name == "new" {
            return Err(syn::Error::new(
                field_name.span(),
                format!(
                    "`{field_name}` is reserved; every widget already has `.key(..)` and `::new()`"
                ),
            ));
        }
        let mut default = PropDefault::Required;
        let mut rest = Vec::new();
        for attr in attrs.drain(..) {
            if attr.path().is_ident("props") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("default") {
                        default = if meta.input.peek(syn::Token![=]) {
                            PropDefault::Expr(meta.value()?.parse()?)
                        } else {
                            PropDefault::Trait
                        };
                        Ok(())
                    } else {
                        Err(meta.error("expected `default` or `default = <expr>`"))
                    }
                })?;
            } else {
                rest.push(attr);
            }
        }
        *attrs = rest;

        let is_widget = last_segment_is(ty, "Widget");
        let setter = if field_name == "children"
            && (is_widget || generic_arg(ty, "Vec").is_some_and(|t| last_segment_is(&t, "Widget")))
        {
            Setter::Children { vec: !is_widget }
        } else if let Some(inner) = generic_arg(ty, "Option") {
            Setter::Option(inner)
        } else if let Some(arg) = generic_arg(ty, "EventHandler") {
            Setter::Handler(arg)
        } else if last_segment_is(ty, "EventHandler") {
            Setter::Handler(syn::parse_quote!(()))
        } else if mentions(ty.to_token_stream(), &type_params) {
            Setter::Exact
        } else {
            Setter::Into
        };
        // Optional by type: Option<T>, Widget props (child/children).
        let optional = matches!(setter, Setter::Option(_) | Setter::Children { .. }) || is_widget;
        if optional && matches!(default, PropDefault::Required) {
            default = PropDefault::Trait;
        }
        fields.push(Field {
            name: field_name,
            ty: (**ty).clone(),
            default,
            setter,
        });
    }

    let vis = &f.vis;
    let attrs = &f.attrs;
    let block = &f.block;
    let output = &f.sig.output;
    let props = format_ident!("{}Props", name);
    let render = format_ident!("__{}_render", name);
    let field_names: Vec<_> = fields.iter().map(|f| &f.name).collect();
    let field_types: Vec<_> = fields.iter().map(|f| &f.ty).collect();

    // The component's own parameters, before the ones that track props.
    let own: Vec<_> = f.sig.generics.params.iter().collect();
    let (_, own_args, own_where) = f.sig.generics.split_for_impl();
    let own_turbofish = own_args.as_turbofish();
    let own_predicates: Vec<_> = f
        .sig
        .generics
        .where_clause
        .iter()
        .flat_map(|w| &w.predicates)
        .collect();

    // One type parameter per required prop: `Unset` until its setter runs.
    let required: Vec<usize> = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| matches!(f.default, PropDefault::Required))
        .map(|(i, _)| i)
        .collect();
    let params: Vec<Ident> = required
        .iter()
        .map(|i| format_ident!("__{}", fields[*i].name))
        .collect();
    let unset = quote!(::nilk::__private::Unset);
    let set = quote!(::nilk::__private::Set);
    let param_defaults = params.iter().map(|p| quote!(#p = #unset));
    let all_unset: Vec<_> = params.iter().map(|_| unset.clone()).collect();

    let setters = fields.iter().enumerate().map(|(i, field)| {
        let fname = &field.name;
        let span = fname.span();
        let (arg_ty, generics, store) = match &field.setter {
            Setter::Handler(arg) => (
                quote!(impl ::std::ops::FnMut(#arg) + 'static),
                quote!(),
                quote!(::nilk::EventHandler::new(value)),
            ),
            Setter::Option(inner) if mentions(inner.to_token_stream(), &type_params) => (
                quote!(#inner),
                quote!(),
                quote!(::std::option::Option::Some(value)),
            ),
            Setter::Option(inner) => (
                quote!(impl ::std::convert::Into<#inner>),
                quote!(),
                quote!(::std::option::Option::Some(value.into())),
            ),
            Setter::Children { vec } => {
                let collect = quote!(::std::iter::IntoIterator::into_iter(value).map(::std::convert::Into::into).collect::<::std::vec::Vec<::nilk::Widget>>());
                let store = if *vec { collect } else { quote!(::nilk::Widget::from(#collect)) };
                (
                    quote!(__I),
                    quote!(<__I: ::std::iter::IntoIterator<Item: ::std::convert::Into<::nilk::Widget>>>),
                    store,
                )
            }
            Setter::Exact => {
                let ty = &field.ty;
                (quote!(#ty), quote!(), quote!(value))
            }
            Setter::Into => {
                let ty = &field.ty;
                (quote!(impl ::std::convert::Into<#ty>), quote!(), quote!(value.into()))
            }
        };
        let doc = format!("Sets the `{fname}` prop.");
        match required.iter().position(|&r| r == i) {
            Some(slot) => {
                let others: Vec<_> = params.iter().enumerate().filter(|(k, _)| *k != slot).map(|(_, p)| p).collect();
                let before = params.iter().enumerate().map(|(k, p)| if k == slot { unset.clone() } else { quote!(#p) });
                let after = params.iter().enumerate().map(|(k, p)| if k == slot { set.clone() } else { quote!(#p) });
                let moves = field_names.iter().map(|n| {
                    if *n == fname {
                        quote!(#n: ::std::option::Option::Some(#store))
                    } else {
                        quote!(#n: self.#n)
                    }
                });
                quote_spanned! {span=>
                    #[allow(non_camel_case_types)]
                    impl<#(#own,)* #(#others),*> #name<#(#type_params,)* #(#before),*> #own_where {
                        #[doc = #doc]
                        pub fn #fname #generics(self, value: #arg_ty) -> #name<#(#type_params,)* #(#after),*> {
                            #name { #(#moves,)* __key: self.__key, __state: ::std::marker::PhantomData }
                        }
                    }
                }
            }
            None => quote_spanned! {span=>
                #[allow(non_camel_case_types)]
                impl<#(#own,)* #(#params),*> #name<#(#type_params,)* #(#params),*> #own_where {
                    #[doc = #doc]
                    pub fn #fname #generics(mut self, value: #arg_ty) -> Self {
                        self.#fname = ::std::option::Option::Some(#store);
                        self
                    }
                }
            },
        }
    });

    // `#[diagnostic::on_unimplemented]` turns a missing prop into a readable
    // error where the component is converted into a `Widget`.
    let markers: Vec<Ident> = required
        .iter()
        .map(|i| format_ident!("__{}_{}_Required", name, fields[*i].name))
        .collect();
    let marker_defs = required.iter().zip(&markers).map(|(i, marker)| {
        let msg = format!(
            "missing required prop `{}` for component `{}`",
            fields[*i].name, name
        );
        let label = format!(
            "add `{}: ...` (ui!) or `.{}(...)` (builder)",
            fields[*i].name, fields[*i].name
        );
        quote! {
            #[doc(hidden)]
            #[diagnostic::on_unimplemented(message = #msg, label = #label)]
            #[allow(non_camel_case_types)]
            #vis trait #marker {}
            impl #marker for ::nilk::__private::Set {}
        }
    });
    let build_fields = fields.iter().map(|f| {
        let n = &f.name;
        match &f.default {
            PropDefault::Required => quote!(#n: w.#n.expect("required prop set")),
            PropDefault::Trait => quote!(#n: w.#n.unwrap_or_default()),
            PropDefault::Expr(e) => quote!(#n: w.#n.unwrap_or_else(|| #e)),
        }
    });

    let doc = format!(
        "The `{name}` component. Build it with `{name}::new()` and its prop setters, \
         or `{name}(..)` in `ui!`; it converts into a `Widget`."
    );
    let props_doc = format!("Props of [`{name}`].");
    Ok(quote! {
        #[doc = #props_doc]
        #[doc(hidden)]
        #[derive(::std::clone::Clone, ::std::cmp::PartialEq)]
        #vis struct #props<#(#own),*> #own_where {
            #(pub #field_names: #field_types,)*
        }

        impl<#(#own),*> ::nilk::Properties for #props #own_args #own_where {
            fn memo_eq(&self, other: &Self) -> bool {
                self == other
            }
        }

        #(#attrs)*
        #[doc = #doc]
        #[allow(non_camel_case_types)]
        #[must_use = "a widget does nothing until it is used in the tree"]
        #vis struct #name<#(#own,)* #(#param_defaults),*> #own_where {
            #(#field_names: ::std::option::Option<#field_types>,)*
            __key: ::std::option::Option<::std::string::String>,
            __state: ::std::marker::PhantomData<(#(#params,)*)>,
        }

        #(#marker_defs)*

        impl<#(#own),*> #name<#(#type_params,)* #(#all_unset),*> #own_where {
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                #name {
                    #(#field_names: ::std::option::Option::None,)*
                    __key: ::std::option::Option::None,
                    __state: ::std::marker::PhantomData,
                }
            }
        }

        #[allow(non_camel_case_types)]
        impl<#(#own,)* #(#params),*> #name<#(#type_params,)* #(#params),*> #own_where {
            /// Key for list diffing.
            pub fn key(mut self, key: impl ::std::fmt::Display) -> Self {
                self.__key = ::std::option::Option::Some(key.to_string());
                self
            }
        }

        #(#setters)*

        #[allow(non_camel_case_types)]
        impl<#(#own,)* #(#params),*> ::std::convert::From<#name<#(#type_params,)* #(#params),*>> for ::nilk::Widget
        where
            #(#own_predicates,)*
            #(#params: #markers,)*
        {
            fn from(w: #name<#(#type_params,)* #(#params),*>) -> ::nilk::Widget {
                let props = #props { #(#build_fields,)* };
                ::nilk::component(#render #own_turbofish, props).set_key(w.__key)
            }
        }

        #[allow(non_snake_case)]
        #[doc(hidden)]
        fn #render<#(#own),*>(__props: #props #own_args) #output #own_where {
            let #props { #(#field_names,)* } = __props;
            #block
        }
    })
}

/// Whether `tokens` names one of `params`.
fn mentions(tokens: TokenStream, params: &[Ident]) -> bool {
    tokens.into_iter().any(|t| match t {
        TokenTree::Ident(i) => params.contains(&i),
        TokenTree::Group(g) => mentions(g.stream(), params),
        _ => false,
    })
}

fn last_segment_is(ty: &Type, name: &str) -> bool {
    matches!(ty, Type::Path(p) if p.qself.is_none() && p.path.segments.last().is_some_and(|s| s.ident == name))
}

/// `T` if `ty` is `Name<T>`.
fn generic_arg(ty: &Type, name: &str) -> Option<Type> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    if seg.ident != name {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    match args.args.first()? {
        syn::GenericArgument::Type(t) => Some(t.clone()),
        _ => None,
    }
}
