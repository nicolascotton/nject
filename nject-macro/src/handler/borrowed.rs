//! The message, or the event, at any lifetimes.
use crate::core::{fresh_ident, rename_lifetime};
use proc_macro2::{Span, TokenStream};
use quote::format_ident;
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{Ident, Lifetime, Type};

/// The message of a handler, or the event a subscriber borrows, at any lifetimes: its elided
/// lifetimes, and the function's lifetime params, which the caller chooses. Function pointers and
/// `Fn(..)` arguments keep their own elision, though they can name the function's lifetimes.
/// Lifetimes hidden in paths (ex: `Renamed` for `Renamed<'a>`) are reported by Rust, on the impls.
pub(super) struct Borrowed {
    /// The type, with a fresh lifetime param for each lifetime (the same for each use of a
    /// function's lifetime).
    pub(super) ty: Type,
    /// Those params, and the function's lifetime each stands for, if any.
    pub(super) lifetimes: Vec<(Lifetime, Option<Ident>)>,
    /// The type with `'static` for each, which publishing compares with others: without their
    /// lifetimes.
    pub(super) at_static: Type,
}

impl Borrowed {
    pub(super) fn new(ty: &Type, function_lifetimes: &[Ident], tokens: &TokenStream) -> Self {
        let mut fresh = FreshLifetimes {
            function_lifetimes,
            tokens,
            fresh: Vec::new(),
            to_static: false,
            in_fn: false,
        };
        let mut at_any = ty.clone();
        fresh.visit_type_mut(&mut at_any);
        let mut at_static = ty.clone();
        FreshLifetimes {
            to_static: true,
            fresh: Vec::new(),
            ..fresh
        }
        .visit_type_mut(&mut at_static);
        Self {
            ty: at_any,
            lifetimes: fresh.fresh,
            at_static,
        }
    }

    /// Whether the message names the function's lifetime `name`.
    pub(super) fn names(&self, name: &Ident) -> bool {
        self.lifetimes
            .iter()
            .any(|(_, of)| of.as_ref() == Some(name))
    }

    /// Renames the function's lifetimes that the message names to its own.
    pub(super) fn rename(&self, tokens: TokenStream) -> TokenStream {
        self.lifetimes.iter().fold(tokens, |tokens, (fresh, of)| {
            let Some(of) = of else { return tokens };
            rename_lifetime(tokens, &of.to_string(), &fresh.ident.to_string())
        })
    }
}

/// Replaces the lifetimes of a type (see `Borrowed`).
struct FreshLifetimes<'a> {
    function_lifetimes: &'a [Ident],
    tokens: &'a TokenStream,
    fresh: Vec<(Lifetime, Option<Ident>)>,
    /// Replaces each lifetime with `'static`, rather than a fresh param.
    to_static: bool,
    /// In a function pointer or `Fn(..)` arguments, which elide their own lifetimes.
    in_fn: bool,
}

impl FreshLifetimes<'_> {
    fn replace(&mut self, of: Option<&Ident>, span: Span) -> Lifetime {
        if self.to_static {
            return Lifetime::new("'static", span);
        }
        if let Some(of) = of
            && let Some((fresh, _)) = self.fresh.iter().find(|(_, f)| f.as_ref() == Some(of))
        {
            return fresh.clone();
        }
        let name = fresh_ident(format_ident!("ev{}", self.fresh.len()), self.tokens);
        let fresh = Lifetime::new(&format!("'{name}"), Span::call_site());
        self.fresh.push((fresh.clone(), of.cloned()));
        Lifetime {
            apostrophe: span,
            ..fresh
        }
    }

    fn visit_in_fn(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.in_fn, true);
        visit(self);
        self.in_fn = outer;
    }
}

impl VisitMut for FreshLifetimes<'_> {
    fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
        if r.lifetime.is_none() && !self.in_fn {
            r.lifetime = Some(self.replace(None, r.and_token.span()));
        }
        visit_mut::visit_type_reference_mut(self, r);
    }
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            if !self.in_fn {
                *lifetime = self.replace(None, lifetime.span());
            }
        } else if self.function_lifetimes.contains(&lifetime.ident) {
            let of = lifetime.ident.clone();
            *lifetime = self.replace(Some(&of), lifetime.span());
        }
    }
    fn visit_type_fn_ptr_mut(&mut self, f: &mut syn::TypeFnPtr) {
        self.visit_in_fn(|v| visit_mut::visit_type_fn_ptr_mut(v, f));
    }
    fn visit_parenthesized_generic_arguments_mut(
        &mut self,
        args: &mut syn::ParenthesizedGenericArguments,
    ) {
        self.visit_in_fn(|v| visit_mut::visit_parenthesized_generic_arguments_mut(v, args));
    }
}
