//! `#[scratch]` on a function runs its body inside a pooled `veyveytool_arena`
//! scratch arena and rewrites `let` statements marked `#[scratch]` so their
//! containers live in that arena:
//!
//! - `Vec::new()` / `Vec::with_capacity(n)` -> `AVec::new_in(arena)` / `AVec::with_capacity_in(n, arena)`
//! - `vec![x; n]` -> `veyveytool_arena::filled(arena, x, n)`
//! - `vec![a, b, ...]` -> arena-backed `AVec` pushed inline
//! - `<iterator>.collect()` -> `<iterator>.collect_in(arena)`
//! - `String::new()` / `String::with_capacity(n)` -> `ArenaString::new_in` / `with_capacity_in`
//! - `HashMap::new()` / `HashMap::with_capacity(n)` -> `arena.map()` / `arena.map_with_capacity(n)`
//! - `HashSet::new()` / `HashSet::with_capacity(n)` -> `arena.set()` / `arena.set_with_capacity(n)`
//! - `Vec<T>`, `String`, `HashMap<K, V>`, `HashSet<T>` type annotations -> arena equivalents
//!
//! Attribute options:
//! - `#[scratch]` — default (`parser`) pool
//! - `#[scratch(small)]` / `#[scratch(parser)]` / `#[scratch(streaming)]` / `#[scratch(frame)]`
//! - `#[scratch(arena = ident)]` or `#[scratch(small, arena = ident)]` — exposes the
//!   `&Arena` binding as `ident` inside the function body so helpers can share it.

use proc_macro::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{Expr, Ident, ItemFn, Local, Macro, Stmt, Token, Type, parse_macro_input, parse_quote};

const DEFAULT_ARENA: &str = "__veyveytool_scratch";

struct ScratchArgs {
    pool_fn: &'static str,
    arena_ident: Option<Ident>,
}

impl Parse for ScratchArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut pool_fn: Option<&'static str> = None;
        let mut arena_ident: Option<Ident> = None;
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if input.peek(Token![=]) {
                let _eq: Token![=] = input.parse()?;
                if key == "arena" {
                    let val: Ident = input.parse()?;
                    arena_ident = Some(val);
                } else {
                    return Err(syn::Error::new(
                        key.span(),
                        "expected `arena = <ident>`",
                    ));
                }
            } else {
                let mapped = match key.to_string().as_str() {
                    "small" => "scratch_small",
                    "parser" => "scratch_parser",
                    "streaming" => "scratch_streaming",
                    "frame" => "scratch_frame",
                    _ => {
                        return Err(syn::Error::new(
                            key.span(),
                            "unknown #[scratch] profile; expected small, parser, streaming, frame, or arena = <ident>",
                        ));
                    }
                };
                if pool_fn.replace(mapped).is_some() {
                    return Err(syn::Error::new(key.span(), "duplicate #[scratch] profile"));
                }
            }
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,` between #[scratch] arguments"));
            }
        }
        Ok(Self {
            pool_fn: pool_fn.unwrap_or("scratch"),
            arena_ident,
        })
    }
}

#[proc_macro_attribute]
pub fn scratch(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = parse_macro_input!(attr as ScratchArgs);
    let mut function = parse_macro_input!(item as ItemFn);
    if function.sig.asyncness.is_some() {
        return syn::Error::new(function.sig.span(), "#[scratch] does not support async fns")
            .to_compile_error()
            .into();
    }
    let arena = args
        .arena_ident
        .unwrap_or_else(|| Ident::new(DEFAULT_ARENA, proc_macro2::Span::mixed_site()));
    let mut rewriter = Rewriter {
        arena: arena.clone(),
        errors: Vec::new(),
    };
    rewriter.visit_block_mut(&mut function.block);
    if let Some(error) = rewriter.errors.into_iter().reduce(|mut a, b| {
        a.combine(b);
        a
    }) {
        return error.to_compile_error().into();
    }
    let body = &function.block;
    let pool_fn = Ident::new(args.pool_fn, proc_macro2::Span::call_site());
    // Omit explicit closure return annotation when the function returns `impl Trait` or
    // references (whose elided lifetimes would mismatch a separate closure signature).
    let output = match &function.sig.output {
        syn::ReturnType::Default => Some(quote!(())),
        syn::ReturnType::Type(_, ty) if needs_inferred_return(ty) => None,
        syn::ReturnType::Type(_, ty) => Some(quote!(#ty)),
    };
    function.block = match output {
        Some(output) => parse_quote!({
            ::veyveytool_arena::#pool_fn(|#arena: &::veyveytool_arena::Arena| -> #output #body)
        }),
        None => parse_quote!({
            ::veyveytool_arena::#pool_fn(|#arena: &::veyveytool_arena::Arena| #body)
        }),
    };
    quote!(#function).into()
}

struct Rewriter {
    arena: Ident,
    errors: Vec<syn::Error>,
}

impl VisitMut for Rewriter {
    fn visit_stmt_mut(&mut self, stmt: &mut Stmt) {
        if let Stmt::Local(local) = stmt
            && let Some(index) = local
                .attrs
                .iter()
                .position(|a| a.path().is_ident("scratch"))
        {
            local.attrs.remove(index);
            self.rewrite(local);
        }
        syn::visit_mut::visit_stmt_mut(self, stmt);
    }
    // Closures and nested items keep their own allocation choices.
    fn visit_item_mut(&mut self, _: &mut syn::Item) {}
    fn visit_expr_closure_mut(&mut self, _: &mut syn::ExprClosure) {}
}

impl Rewriter {
    fn rewrite(&mut self, local: &mut Local) {
        let arena = &self.arena;
        if let syn::Pat::Type(typed) = &mut local.pat {
            retype(&mut typed.ty);
        }
        let Some(init) = &mut local.init else {
            self.errors.push(syn::Error::new(
                local.span(),
                "#[scratch] needs an initializer: Vec/String/HashMap/HashSet::new()/with_capacity(n), vec![...], or .collect()",
            ));
            return;
        };
        let expr = &mut init.expr;
        match &mut **expr {
            Expr::Call(call) if is_ctor(&call.func, "Vec", "new") && call.args.is_empty() => {
                let item = first_type_arg(&call.func);
                **expr = parse_quote!(::veyveytool_arena::AVec::<#item, _>::new_in(#arena));
            }
            Expr::Call(call)
                if is_ctor(&call.func, "Vec", "with_capacity") && call.args.len() == 1 =>
            {
                let n = &call.args[0];
                let item = first_type_arg(&call.func);
                **expr = parse_quote!(
                    ::veyveytool_arena::AVec::<#item, _>::with_capacity_in(#n, #arena)
                );
            }
            Expr::Call(call) if is_ctor(&call.func, "String", "new") && call.args.is_empty() => {
                **expr = parse_quote!(::veyveytool_arena::ArenaString::new_in(#arena));
            }
            Expr::Call(call)
                if is_ctor(&call.func, "String", "with_capacity") && call.args.len() == 1 =>
            {
                let n = &call.args[0];
                **expr = parse_quote!(::veyveytool_arena::ArenaString::with_capacity_in(#n, #arena));
            }
            Expr::Call(call) if is_ctor(&call.func, "HashMap", "new") && call.args.is_empty() => {
                **expr = parse_quote!(#arena.map());
            }
            Expr::Call(call)
                if is_ctor(&call.func, "HashMap", "with_capacity") && call.args.len() == 1 =>
            {
                let n = &call.args[0];
                **expr = parse_quote!(#arena.map_with_capacity(#n));
            }
            Expr::Call(call) if is_ctor(&call.func, "HashSet", "new") && call.args.is_empty() => {
                **expr = parse_quote!(#arena.set());
            }
            Expr::Call(call)
                if is_ctor(&call.func, "HashSet", "with_capacity") && call.args.len() == 1 =>
            {
                let n = &call.args[0];
                **expr = parse_quote!(#arena.set_with_capacity(#n));
            }
            Expr::Macro(mac) if mac.mac.path.is_ident("vec") => match parse_vec_macro(&mac.mac) {
                Some(VecMacro::Repeat(value, n)) => {
                    **expr = parse_quote!(::veyveytool_arena::filled(#arena, #value, #n));
                }
                Some(VecMacro::List(elems)) => {
                    let count = elems.len();
                    let pushes = elems.into_iter().map(|e| quote!(__v.push(#e);));
                    **expr = parse_quote!({
                        let mut __v = ::veyveytool_arena::AVec::with_capacity_in(#count, #arena);
                        #(#pushes)*
                        __v
                    });
                }
                None => self.errors.push(syn::Error::new(
                    mac.span(),
                    "could not parse vec![...] arguments",
                )),
            },
            Expr::MethodCall(call) if call.method == "collect" && call.args.is_empty() => {
                let item = match &call.turbofish {
                    None => Some(quote!(_)),
                    Some(turbofish) => match turbofish.args.first() {
                        Some(syn::GenericArgument::Type(Type::Path(path)))
                            if path.qself.is_none()
                                && path.path.segments.len() == 1
                                && path.path.segments[0].ident == "Vec" =>
                        {
                            match &path.path.segments[0].arguments {
                                syn::PathArguments::AngleBracketed(args) => match args.args.first()
                                {
                                    Some(syn::GenericArgument::Type(item)) => Some(quote!(#item)),
                                    _ => None,
                                },
                                _ => Some(quote!(_)),
                            }
                        }
                        _ => None,
                    },
                };
                let Some(item) = item else {
                    self.errors.push(syn::Error::new(
                        call.span(),
                        "#[scratch] collects into a vector: use .collect() or .collect::<Vec<T>>()",
                    ));
                    return;
                };
                let receiver = &call.receiver;
                **expr = parse_quote!({
                    use ::veyveytool_arena::CollectIn as _;
                    let collected: ::veyveytool_arena::ArenaVec<'_, #item> =
                        #receiver.collect_in(#arena);
                    collected
                });
            }
            other => self.errors.push(syn::Error::new(
                other.span(),
                "#[scratch] supports Vec/String/HashMap/HashSet::new()/with_capacity(n), vec![...], and .collect()",
            )),
        }
    }
}

fn is_ctor(func: &Expr, ty: &str, method: &str) -> bool {
    let Expr::Path(path) = func else {
        return false;
    };
    let len = path.path.segments.len();
    if len < 2 {
        return false;
    }
    path.path.segments[len - 2].ident == ty && path.path.segments[len - 1].ident == method
}

fn first_type_arg(func: &Expr) -> proc_macro2::TokenStream {
    if let Expr::Path(path) = func
        && path.path.segments.len() >= 2
        && let syn::PathArguments::AngleBracketed(args) =
            &path.path.segments[path.path.segments.len() - 2].arguments
        && let Some(syn::GenericArgument::Type(item)) = args.args.first()
    {
        return quote!(#item);
    }
    quote!(_)
}

/// Whether a return type mentions `impl Trait` or any reference/lifetime that would fail
/// if repeated verbatim on the inner closure signature.
fn needs_inferred_return(ty: &Type) -> bool {
    struct Finder(bool);
    impl<'a> syn::visit::Visit<'a> for Finder {
        fn visit_type_impl_trait(&mut self, _: &'a syn::TypeImplTrait) {
            self.0 = true;
        }
        fn visit_type_reference(&mut self, _: &'a syn::TypeReference) {
            self.0 = true;
        }
        fn visit_lifetime(&mut self, _: &'a syn::Lifetime) {
            self.0 = true;
        }
    }
    let mut finder = Finder(false);
    syn::visit::Visit::visit_type(&mut finder, ty);
    finder.0
}

enum VecMacro {
    Repeat(Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
}

fn parse_vec_macro(mac: &Macro) -> Option<VecMacro> {
    struct Repeat(Expr, Expr);
    impl Parse for Repeat {
        fn parse(input: ParseStream) -> syn::Result<Self> {
            let value: Expr = input.parse()?;
            input.parse::<Token![;]>()?;
            let n: Expr = input.parse()?;
            Ok(Repeat(value, n))
        }
    }
    if let Ok(Repeat(v, n)) = mac.parse_body::<Repeat>() {
        return Some(VecMacro::Repeat(Box::new(v), Box::new(n)));
    }
    struct List(Vec<Expr>);
    impl Parse for List {
        fn parse(input: ParseStream) -> syn::Result<Self> {
            let items = Punctuated::<Expr, Token![,]>::parse_terminated(input)?;
            Ok(List(items.into_iter().collect()))
        }
    }
    mac.parse_body::<List>().ok().map(|List(v)| VecMacro::List(v))
}

/// Rewrites top-level `Vec<T>`, `String`, `HashMap<K, V>`, `HashSet<T>` type annotations.
fn retype(ty: &mut Type) {
    let Type::Path(path) = ty else { return };
    if path.qself.is_some() || path.path.segments.len() != 1 {
        return;
    }
    let seg = &path.path.segments[0];
    match seg.ident.to_string().as_str() {
        "Vec" => {
            if let syn::PathArguments::AngleBracketed(args) = &seg.arguments
                && let Some(syn::GenericArgument::Type(item)) = args.args.first()
            {
                let item = item.clone();
                *ty = parse_quote!(::veyveytool_arena::ArenaVec<'_, #item>);
            }
        }
        "String" => {
            *ty = parse_quote!(::veyveytool_arena::ArenaString<'_>);
        }
        "HashMap" => {
            if let syn::PathArguments::AngleBracketed(args) = &seg.arguments {
                let mut iter = args.args.iter();
                if let (
                    Some(syn::GenericArgument::Type(k)),
                    Some(syn::GenericArgument::Type(v)),
                ) = (iter.next(), iter.next())
                {
                    let (k, v) = (k.clone(), v.clone());
                    *ty = parse_quote!(::veyveytool_arena::ArenaHashMap<'_, #k, #v>);
                }
            }
        }
        "HashSet" => {
            if let syn::PathArguments::AngleBracketed(args) = &seg.arguments
                && let Some(syn::GenericArgument::Type(item)) = args.args.first()
            {
                let item = item.clone();
                *ty = parse_quote!(::veyveytool_arena::ArenaHashSet<'_, #item>);
            }
        }
        _ => {}
    }
}
