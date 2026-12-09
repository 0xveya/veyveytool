//! `#[scratch]` on a function runs its body inside `veyveytool_arena::scratch`
//! and rewrites the `let` statements marked `#[scratch]` so their containers
//! live in that arena:
//!
//! - `Vec::new()` / `Vec::with_capacity(n)` -> `AVec::new_in(arena)` / `AVec::with_capacity_in(n, arena)`
//! - `vec![x; n]` -> `veyveytool_arena::filled(arena, x, n)`
//! - `<iterator>.collect()` -> `<iterator>.collect_in(arena)`
//! - a `Vec<T>` type annotation -> `ArenaVec<'_, T>`
//!
//! Unmarked bindings are left alone, so results that leave the function stay
//! ordinary owned values. A marked binding that would escape fails to compile
//! (it borrows the arena), which is the point.
use proc_macro::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{Expr, ItemFn, Local, Macro, Stmt, Type, parse_macro_input, parse_quote};

const ARENA: &str = "__veyveytool_scratch";

/// The arena parameter's name, with mixed-site hygiene so user code can't
/// shadow it (or see it).
fn arena_ident() -> syn::Ident {
    syn::Ident::new(ARENA, proc_macro2::Span::mixed_site())
}

#[proc_macro_attribute]
pub fn scratch(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "#[scratch] takes no arguments",
        )
        .to_compile_error()
        .into();
    }
    let mut function = parse_macro_input!(item as ItemFn);
    if function.sig.asyncness.is_some() {
        return syn::Error::new(function.sig.span(), "#[scratch] does not support async fns")
            .to_compile_error()
            .into();
    }
    let mut rewriter = Rewriter { errors: Vec::new() };
    rewriter.visit_block_mut(&mut function.block);
    if let Some(error) = rewriter.errors.into_iter().reduce(|mut a, b| {
        a.combine(b);
        a
    }) {
        return error.to_compile_error().into();
    }
    let arena = arena_ident();
    let body = &function.block;
    // A closure keeps `return` and `?` working: they leave the closure, whose
    // value is the function's. An `impl Trait` return can't be written on a
    // closure, so it is inferred there.
    let output = match &function.sig.output {
        syn::ReturnType::Default => Some(quote!(())),
        syn::ReturnType::Type(_, ty) if contains_impl_trait(ty) => None,
        syn::ReturnType::Type(_, ty) => Some(quote!(#ty)),
    };
    function.block = match output {
        Some(output) => parse_quote!({
            ::veyveytool_arena::scratch(|#arena: &::veyveytool_arena::Arena| -> #output #body)
        }),
        None => parse_quote!({
            ::veyveytool_arena::scratch(|#arena: &::veyveytool_arena::Arena| #body)
        }),
    };
    quote!(#function).into()
}

struct Rewriter {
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
}

impl Rewriter {
    fn rewrite(&mut self, local: &mut Local) {
        let arena = arena_ident();
        if let syn::Pat::Type(typed) = &mut local.pat {
            retype(&mut typed.ty);
        }
        let Some(init) = &mut local.init else {
            self.errors.push(syn::Error::new(
                local.span(),
                "#[scratch] needs an initializer: Vec::new(), Vec::with_capacity(n), vec![x; n] or .collect()",
            ));
            return;
        };
        let expr = &mut init.expr;
        match &mut **expr {
            Expr::Call(call) if is_vec_ctor(&call.func, "new") && call.args.is_empty() => {
                let item = element_type(&call.func);
                **expr = parse_quote!(::veyveytool_arena::AVec::<#item, _>::new_in(#arena));
            }
            Expr::Call(call)
                if is_vec_ctor(&call.func, "with_capacity") && call.args.len() == 1 =>
            {
                let n = &call.args[0];
                let item = element_type(&call.func);
                **expr = parse_quote!(
                    ::veyveytool_arena::AVec::<#item, _>::with_capacity_in(#n, #arena)
                );
            }
            Expr::Macro(mac) if mac.mac.path.is_ident("vec") => match vec_repeat(&mac.mac) {
                Some((value, n)) => {
                    **expr = parse_quote!(::veyveytool_arena::filled(#arena, #value, #n));
                }
                None => self.errors.push(syn::Error::new(
                    mac.span(),
                    "#[scratch] supports vec![value; n]; build lists with Vec::new() and push",
                )),
            },
            Expr::MethodCall(call) if call.method == "collect" && call.args.is_empty() => {
                // `collect::<Vec<T>>()` keeps `T` (it may drive inference).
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
                "#[scratch] supports Vec::new(), Vec::with_capacity(n), vec![x; n] and .collect()",
            )),
        }
    }
}

fn is_vec_ctor(func: &Expr, name: &str) -> bool {
    let Expr::Path(path) = func else {
        return false;
    };
    let segments: Vec<String> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    matches!(segments.as_slice(), [v, n] if v == "Vec" && n == name)
}

/// `T` from `Vec::<T>::new`, or `_` when the call leaves it to inference.
fn element_type(func: &Expr) -> proc_macro2::TokenStream {
    if let Expr::Path(path) = func
        && let Some(first) = path.path.segments.first()
        && let syn::PathArguments::AngleBracketed(args) = &first.arguments
        && let Some(syn::GenericArgument::Type(item)) = args.args.first()
    {
        return quote!(#item);
    }
    quote!(_)
}

/// Whether a return type mentions `impl Trait` anywhere.
fn contains_impl_trait(ty: &Type) -> bool {
    struct Finder(bool);
    impl<'a> syn::visit::Visit<'a> for Finder {
        fn visit_type_impl_trait(&mut self, _: &'a syn::TypeImplTrait) {
            self.0 = true;
        }
    }
    let mut finder = Finder(false);
    syn::visit::Visit::visit_type(&mut finder, ty);
    finder.0
}

fn vec_repeat(mac: &Macro) -> Option<(Expr, Expr)> {
    struct Repeat(Expr, Expr);
    impl syn::parse::Parse for Repeat {
        fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
            let value: Expr = input.parse()?;
            input.parse::<syn::Token![;]>()?;
            let n: Expr = input.parse()?;
            Ok(Repeat(value, n))
        }
    }
    mac.parse_body::<Repeat>().ok().map(|Repeat(v, n)| (v, n))
}

/// `Vec<T>` -> `ArenaVec<'_, T>` (other types unchanged).
fn retype(ty: &mut Type) {
    if let Type::Path(path) = ty
        && path.qself.is_none()
        && let Some(last) = path.path.segments.last()
        && last.ident == "Vec"
        && path.path.segments.len() == 1
        && let syn::PathArguments::AngleBracketed(args) = &last.arguments
        && let Some(syn::GenericArgument::Type(item)) = args.args.first()
    {
        let item = item.clone();
        *ty = parse_quote!(::veyveytool_arena::ArenaVec<'_, #item>);
    }
}
