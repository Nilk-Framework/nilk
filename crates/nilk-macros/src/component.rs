//! `#[component]`: generates `XProps`, a typed builder whose `build()` only
//! exists once every required prop is set, and rewrites the function to
//! take the props struct.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, ItemFn, Pat, PatType, Type};

enum PropDefault {
    /// Must be set.
    Required,
    /// `Option<T>` or `#[props(default)]`.
    Trait,
    /// `#[props(default = expr)]`.
    Expr(Expr),
}

struct Field {
    name: Ident,
    ty: Type,
    default: PropDefault,
    /// `Some(T)` if the type is `Option<T>` (setter takes `T`).
    option_inner: Option<Type>,
    /// `Some(T)` if the type is `EventHandler<T>` (setter takes a closure).
    handler_arg: Option<Type>,
}

pub fn expand(mut f: ItemFn) -> syn::Result<TokenStream> {
    let name = f.sig.ident.clone();
    if !f.sig.generics.params.is_empty() {
        return Err(syn::Error::new(
            f.sig.generics.span(),
            "generic components are not supported yet",
        ));
    }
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
        let option_inner = generic_arg(ty, "Option");
        // `Option<T>` and `Element` (e.g. `children`) props are optional.
        let optional_by_type = option_inner.is_some()
            || last_segment_is(ty, "Element")
            || last_segment_is(ty, "VNode");
        if optional_by_type && matches!(default, PropDefault::Required) {
            default = PropDefault::Trait;
        }
        let handler_arg = generic_arg(ty, "EventHandler")
            .or_else(|| last_segment_is(ty, "EventHandler").then(|| syn::parse_quote!(())));
        fields.push(Field {
            name: pat_ident.ident.clone(),
            ty: (**ty).clone(),
            default,
            option_inner,
            handler_arg,
        });
    }

    let vis = &f.vis;
    let attrs = &f.attrs;
    let block = &f.block;
    let output = &f.sig.output;

    if fields.is_empty() {
        return Ok(quote! {
            #(#attrs)*
            #[allow(non_snake_case)]
            #vis fn #name(_: ()) #output #block
        });
    }

    let props = format_ident!("{}Props", name);
    let builder = format_ident!("{}PropsBuilder", name);
    let field_names: Vec<_> = fields.iter().map(|f| &f.name).collect();
    let field_types: Vec<_> = fields.iter().map(|f| &f.ty).collect();

    // One type parameter per required field: `Unset` until its setter runs.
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
    let all_unset = params.iter().map(|_| &unset);

    let setters = fields.iter().enumerate().map(|(i, field)| {
        let fname = &field.name;
        let span = fname.span();
        let (arg_ty, store) = if let Some(arg) = &field.handler_arg {
            (
                quote!(impl ::std::ops::FnMut(#arg) + 'static),
                quote!(::nilk::EventHandler::new(value)),
            )
        } else if let Some(inner) = &field.option_inner {
            (
                quote!(impl ::std::convert::Into<#inner>),
                quote!(::std::option::Option::Some(value.into())),
            )
        } else {
            let ty = &field.ty;
            (quote!(impl ::std::convert::Into<#ty>), quote!(value.into()))
        };
        let doc = format!("Sets the `{fname}` prop.");
        match required.iter().position(|&r| r == i) {
            Some(slot) => {
                // Generic over every other required parameter.
                let others: Vec<_> = params
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != slot)
                    .map(|(_, p)| p)
                    .collect();
                let before = params
                    .iter()
                    .enumerate()
                    .map(|(k, p)| if k == slot { unset.clone() } else { quote!(#p) });
                let after = params
                    .iter()
                    .enumerate()
                    .map(|(k, p)| if k == slot { set.clone() } else { quote!(#p) });
                let moves = field_names.iter().map(|n| {
                    if *n == fname {
                        quote!(#n: ::std::option::Option::Some(#store))
                    } else {
                        quote!(#n: self.#n)
                    }
                });
                quote_spanned! {span=>
                    #[allow(non_camel_case_types)]
                    impl<#(#others),*> #builder<#(#before),*> {
                        #[doc = #doc]
                        pub fn #fname(self, value: #arg_ty) -> #builder<#(#after),*> {
                            #builder { #(#moves,)* __state: ::std::marker::PhantomData }
                        }
                    }
                }
            }
            None => quote_spanned! {span=>
                #[allow(non_camel_case_types)]
                impl<#(#params),*> #builder<#(#params),*> {
                    #[doc = #doc]
                    pub fn #fname(mut self, value: #arg_ty) -> Self {
                        self.#fname = ::std::option::Option::Some(#store);
                        self
                    }
                }
            },
        }
    });

    // `#[diagnostic::on_unimplemented]` turns a missing prop into a readable
    // error at the `.build()` call (spanned at the component in `rsx!`).
    let markers: Vec<Ident> = required
        .iter()
        .map(|i| format_ident!("__{}_{}_Required", name, fields[*i].name))
        .collect();
    let marker_defs = required.iter().zip(&markers).map(|(i, marker)| {
        let msg = format!(
            "missing required prop `{}` for component `{}`",
            fields[*i].name, name
        );
        let label = format!("add `{}: ...`", fields[*i].name);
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
            PropDefault::Required => quote!(#n: self.#n.expect("required prop set")),
            PropDefault::Trait => quote!(#n: self.#n.unwrap_or_default()),
            PropDefault::Expr(e) => quote!(#n: self.#n.unwrap_or_else(|| #e)),
        }
    });

    let props_doc = format!("Props of [`{name}`].");
    Ok(quote! {
        #[doc = #props_doc]
        #[derive(::std::clone::Clone, ::std::cmp::PartialEq)]
        #vis struct #props {
            #(pub #field_names: #field_types,)*
        }

        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #vis struct #builder<#(#params),*> {
            #(#field_names: ::std::option::Option<#field_types>,)*
            __state: ::std::marker::PhantomData<(#(#params,)*)>,
        }

        #(#marker_defs)*

        impl ::nilk::Properties for #props {
            type Builder = #builder<#(#all_unset),*>;
            fn builder() -> Self::Builder {
                #builder {
                    #(#field_names: ::std::option::Option::None,)*
                    __state: ::std::marker::PhantomData,
                }
            }
            fn memo_eq(&self, other: &Self) -> bool {
                self == other
            }
        }

        #(#setters)*

        #[allow(non_camel_case_types)]
        impl<#(#params),*> #builder<#(#params),*> {
            pub fn build(self) -> #props
            where
                #(#params: #markers,)*
            {
                #props { #(#build_fields,)* }
            }
        }

        #(#attrs)*
        #[allow(non_snake_case)]
        #vis fn #name(__props: #props) #output {
            let #props { #(#field_names,)* } = __props;
            #block
        }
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
