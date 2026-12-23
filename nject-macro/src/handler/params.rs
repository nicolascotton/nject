//! The generic params of a handler, and how its message gives them.
use super::borrowed::Borrowed;
use crate::core::{names_lifetime, rename_lifetime};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    GenericParam, Generics, Ident, Lifetime, PatType, PredicateType, Type, TypeParamBound,
    WherePredicate,
};

/// The type and const params of a handler, which its struct and its impls take, with their bounds
/// as `where` predicates.
///
/// The `Message` impl can't name the provider borrow: a message has a handler for any borrow, so a
/// bound naming it is required for every one there (`for<'h> T: Load<'h>`). The struct doesn't take
/// the lifetimes of the message, nor the bounds naming them.
///
/// With such a bound, Rust can't tell what `T::Out` is in the `Message` impl (E0212): only the
/// `Handler` impl, which names the borrow, takes the bounds using it (see `on_handler_only`).
pub(super) struct Params {
    /// Their declarations, without the bounds but `?Sized`.
    pub(super) declared: Vec<TokenStream>,
    pub(super) keys: Vec<Ident>,
    /// The type params only.
    pub(super) types: Vec<Ident>,
    pub(super) on_struct: Vec<TokenStream>,
    pub(super) on_message: Vec<TokenStream>,
    pub(super) on_handler: Vec<TokenStream>,
    /// Whether `on_handler` has bounds that the others can't: the `Message` impl then requires the
    /// struct to be the handler, for any borrow.
    pub(super) on_handler_only: bool,
}

impl Params {
    pub(super) fn new(
        generics: &Generics,
        dependencies: &[&PatType],
        borrowed: &Borrowed,
        function_lifetimes: &[Ident],
        borrow_name: &str,
    ) -> Self {
        let mut params = Self {
            declared: Vec::new(),
            keys: Vec::new(),
            types: Vec::new(),
            on_struct: Vec::new(),
            on_message: Vec::new(),
            on_handler: Vec::new(),
            on_handler_only: false,
        };
        // One predicate for each bound, so that each goes where the lifetimes it names are.
        let mut predicates = Vec::<WherePredicate>::new();
        for param in &generics.params {
            match param {
                GenericParam::Type(t) => {
                    let ident = &t.ident;
                    let (maybe, bounds): (Vec<_>, Vec<_>) = t
                        .bounds
                        .iter()
                        .partition(|b| matches!(b, TypeParamBound::Trait(b) if b.maybe.is_some()));
                    let maybe = (!maybe.is_empty()).then(|| quote!(: #(#maybe)+*));
                    params.declared.push(quote! { #ident #maybe });
                    params.keys.push(ident.clone());
                    params.types.push(ident.clone());
                    predicates.extend(bounds.iter().map(|b| syn::parse_quote!(#ident: #b)));
                    // A dependency borrows the provider, for any borrow: so do the types it uses.
                    if dependencies
                        .iter()
                        .any(|d| names_ident(d.to_token_stream(), ident))
                    {
                        predicates.push(syn::parse_quote!(#ident: 'static));
                    }
                }
                GenericParam::Const(c) => {
                    let (ident, ty) = (&c.ident, &c.ty);
                    params.declared.push(quote! { const #ident: #ty });
                    params.keys.push(ident.clone());
                }
                GenericParam::Lifetime(l) if !l.bounds.is_empty() => {
                    let (lifetime, bounds) = (&l.lifetime, &l.bounds);
                    predicates.push(syn::parse_quote!(#lifetime: #bounds));
                }
                GenericParam::Lifetime(_) => {}
            }
        }
        for predicate in generics.where_clause.iter().flat_map(|w| &w.predicates) {
            match predicate {
                WherePredicate::Type(p) => predicates.extend(p.bounds.iter().map(|bound| {
                    WherePredicate::Type(PredicateType {
                        bounds: std::iter::once(bound.clone()).collect(),
                        ..p.clone()
                    })
                })),
                predicate => predicates.push(predicate.clone()),
            }
        }

        let of_message = |l: &Ident| borrowed.names(l);
        // The function's lifetimes that the message doesn't name are the provider borrow.
        let of_provider = |l: &Ident| function_lifetimes.contains(l) && !of_message(l);
        let names_provider = |tokens: TokenStream| {
            let mut lifetimes = function_lifetimes.iter().filter(|l| of_provider(l));
            borrow_name != "static"
                && lifetimes.any(|l| names_lifetime(tokens.clone(), &l.to_string()))
        };
        // The types whose associated types only the `Handler` impl can name: those with a trait
        // naming the borrow. If a type has other traits, `T::Out` can be from any of them. The
        // struct then keeps its bounds when a dependency uses the type, as its fields can need them.
        let handler_only = params
            .types
            .iter()
            .filter(|ty| {
                let bounds = predicates.iter().filter_map(|p| match p {
                    WherePredicate::Type(p) => Some(p),
                    _ => None,
                });
                let traits = bounds
                    .filter(|p| matches!(&p.bounded_ty, Type::Path(t) if t.path.is_ident(*ty)))
                    .flat_map(|p| &p.bounds)
                    .filter(|b| matches!(b, TypeParamBound::Trait(_)))
                    .map(|b| names_provider(b.to_token_stream()))
                    .collect::<Vec<_>>();
                let mut dependencies = dependencies.iter();
                traits.contains(&true)
                    && (!traits.contains(&false)
                        || !dependencies.any(|d| names_ident(d.ty.to_token_stream(), ty)))
            })
            .cloned()
            .collect::<Vec<_>>();
        for predicate in predicates {
            let mut predicate = match predicate {
                WherePredicate::Lifetime(mut p) => {
                    // Between the lifetimes of the message. The others are the same borrow, which
                    // nothing ties to the message.
                    p.bounds = p
                        .bounds
                        .into_iter()
                        .filter(|b| of_message(&b.ident) || b.ident == "static")
                        .collect();
                    if of_message(&p.lifetime.ident) && !p.bounds.is_empty() {
                        let p = borrowed.rename(p.to_token_stream());
                        params.on_message.push(p.clone());
                        params.on_handler.push(p);
                    }
                    continue;
                }
                WherePredicate::Type(p) => p,
                _ => continue,
            };
            // Rust checks the others (ex: `Config: Clone`) where the handler calls the function.
            let tokens = predicate.to_token_stream();
            if !params.keys.iter().any(|k| names_ident(tokens.clone(), k)) {
                continue;
            }
            // Outliving every borrow of the provider.
            for bound in &mut predicate.bounds {
                if let TypeParamBound::Lifetime(l) = bound
                    && of_provider(&l.ident)
                {
                    *l = Lifetime::new("'static", l.span());
                }
            }
            let tokens = predicate.to_token_stream();
            let names = |of: &dyn Fn(&Ident) -> bool| {
                function_lifetimes
                    .iter()
                    .any(|l| of(l) && names_lifetime(tokens.clone(), &l.to_string()))
            };
            let (of_message, of_provider) = (names(&of_message), names(&of_provider));
            let renamed = |predicate: &PredicateType| {
                let tokens = borrowed.rename(predicate.to_token_stream());
                function_lifetimes.iter().fold(tokens, |tokens, l| {
                    rename_lifetime(tokens, &l.to_string(), borrow_name)
                })
            };
            let tokens = renamed(&predicate);
            if names_associated_type(&predicate, &handler_only) {
                params.on_handler.push(tokens);
                params.on_handler_only = true;
                continue;
            }
            if !of_message {
                params.on_struct.push(tokens.clone());
            }
            params.on_handler.push(tokens.clone());
            if !of_provider || borrow_name == "static" {
                params.on_message.push(tokens);
                continue;
            }
            // For any borrow, along with the lifetimes that the bound is for: Rust rejects a `for`
            // in another.
            let borrow = Lifetime::new(&format!("'{borrow_name}"), Span::call_site());
            let lifetimes = &mut predicate.lifetimes.get_or_insert_default().lifetimes;
            lifetimes.push(syn::parse_quote!(#borrow));
            for bound in &mut predicate.bounds {
                if let TypeParamBound::Trait(bound) = bound
                    && let Some(of_bound) = bound.lifetimes.take()
                {
                    lifetimes.extend(of_bound.lifetimes);
                }
            }
            params.on_message.push(renamed(&predicate));
        }
        params
    }
}

/// Whether a bound names an associated type of one of `types` without its trait (ex: `T::Out`,
/// rather than `<T as Load<'a>>::Out`).
fn names_associated_type(predicate: &PredicateType, types: &[Ident]) -> bool {
    struct Find<'a> {
        types: &'a [Ident],
        found: bool,
    }
    impl<'ast> Visit<'ast> for Find<'_> {
        fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
            let segments = &ty.path.segments;
            self.found |=
                ty.qself.is_none() && segments.len() > 1 && self.types.contains(&segments[0].ident);
            visit::visit_type_path(self, ty);
        }
    }
    let mut find = Find {
        types,
        found: false,
    };
    find.visit_predicate_type(predicate);
    find.found
}

/// Whether tokens name `ident`, including in groups, other than as a lifetime.
pub(super) fn names_ident(tokens: TokenStream, ident: &Ident) -> bool {
    let mut after_apostrophe = false;
    tokens.into_iter().any(|token| {
        let names = match &token {
            TokenTree::Ident(i) => !after_apostrophe && i == ident,
            TokenTree::Group(g) => names_ident(g.stream(), ident),
            _ => false,
        };
        after_apostrophe = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
        names
    })
}

/// The type of the message tells what the generic params of its handler are: it isn't one itself, nor
/// a reference to one, and it names each of them, unless a bound gives it (see `GivenParams`).
pub(super) fn ensure_found_by_message(generics: &Generics, message_ty: &Type) -> syn::Result<()> {
    let mut found = FoundParams::default();
    found.visit_type(message_ty);
    let mut given = GivenParams::default();
    given.visit_generics(generics);
    for param in &generics.params {
        let (ident, example) = match param {
            GenericParam::Type(t) => {
                let ident = &t.ident;
                (ident, format!("struct Save<{ident}>(PhantomData<{ident}>)"))
            }
            GenericParam::Const(c) => {
                let (ident, ty) = (&c.ident, c.ty.to_token_stream());
                (ident, format!("struct Page<const {ident}: {ty}>"))
            }
            GenericParam::Lifetime(_) => continue,
        };
        if matches!(referent(message_ty), Type::Path(p) if p.path.is_ident(ident)) {
            return Err(syn::Error::new(
                message_ty.span(),
                format!(
                    "a handler's message can't be any type: a provider finds the handler from it. Take a type of your own holding it (ex: `struct Save<{ident}>({ident})`)"
                ),
            ));
        }
        if found.named.contains(ident) || given.0.named.contains(ident) {
            continue;
        }
        let message = match found.projected.contains(ident) {
            true => format!(
                "the type of the message only names an associated type of `{ident}`, which other types can share: a provider finds a handler, and its generic parameters, from its message. Add `{ident}` itself (ex: `{example}`)"
            ),
            false => format!(
                "`{ident}` isn't in the type of the message: a provider finds a handler, and its generic parameters, from its message. Add it there (ex: `{example}`)"
            ),
        };
        return Err(syn::Error::new(ident.span(), message));
    }
    Ok(())
}

/// The type that references point to, or the type itself.
fn referent(ty: &Type) -> &Type {
    match ty {
        Type::Reference(reference) => referent(&reference.elem),
        Type::Paren(paren) => referent(&paren.elem),
        Type::Group(group) => referent(&group.elem),
        ty => ty,
    }
}

/// The params that a bound gives, as an associated type of another: `T` in `I: Iterator<Item = T>`, or
/// `R` in `F: Fn() -> R`. Rust checks that the message names the other.
#[derive(Default)]
struct GivenParams(FoundParams);

impl<'ast> Visit<'ast> for GivenParams {
    fn visit_assoc_type(&mut self, assoc: &'ast syn::AssocType) {
        self.0.visit_type(&assoc.ty);
    }
    fn visit_parenthesized_generic_arguments(
        &mut self,
        args: &'ast syn::ParenthesizedGenericArguments,
    ) {
        self.0.visit_return_type(&args.output);
    }
}

/// The params that knowing a type gives: `T` in `Save<T>`, though not in `Save<T::Id>`,
/// `Save<<T as Entity>::Id>` nor `Save<module::T>`.
#[derive(Default)]
struct FoundParams {
    named: Vec<Ident>,
    /// Those only used to name an associated type.
    projected: Vec<Ident>,
}

impl<'ast> Visit<'ast> for FoundParams {
    fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
        if let Some(ident) = ty.path.get_ident() {
            self.named.push(ident.clone());
        } else if ty.qself.is_some() {
            // Nothing in a projection is found from it, neither its type nor the args of its trait.
            let mut within = Self::default();
            visit::visit_type_path(&mut within, ty);
            self.projected.extend(within.named);
            self.projected.extend(within.projected);
        } else {
            if ty.path.segments.len() > 1 {
                self.projected.push(ty.path.segments[0].ident.clone());
            }
            visit::visit_type_path(self, ty);
        }
    }
    /// A constant (ex: `[u8; N]`, `Page<{ N }>`).
    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        self.named.extend(expr.path.get_ident().cloned());
    }
    /// Its type is only known once expanded: any name in its tokens can be a param.
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        fn names(tokens: TokenStream, named: &mut Vec<Ident>) {
            for token in tokens {
                match token {
                    TokenTree::Ident(ident) => named.push(ident),
                    TokenTree::Group(group) => names(group.stream(), named),
                    _ => {}
                }
            }
        }
        names(mac.tokens.clone(), &mut self.named);
    }
}
