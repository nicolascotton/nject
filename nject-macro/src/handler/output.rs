//! The output of the handler, from the return type of the function.
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::visit_mut::{self, VisitMut};
use syn::{CapturedParam, Lifetime, PreciseCapture, Type, TypeParamBound};

/// The output type of the handler, from the return type of the function (`ty`, its lifetime params
/// renamed to the borrow): a function of the borrow (see `nject::__private::AtBorrow`), unless it
/// uses `impl Trait`, which can't be written there. Each `impl Trait` is then written with
/// `nject::__private::opaque`, and elided lifetimes are named after the borrow.
pub(super) fn output_type(ty: &Type, borrow: Option<&Lifetime>) -> TokenStream {
    if impl_trait(ty).is_some() {
        let mut ty = ty.clone();
        Opaque {
            borrow: borrow
                .cloned()
                .unwrap_or_else(|| Lifetime::new("'static", Span::call_site())),
        }
        .visit_type_mut(&mut ty);
        return ty.into_token_stream();
    }
    match borrow {
        Some(borrow) => quote! { ::nject::__private::AtBorrow<#borrow, fn(&()) -> #ty> },
        None => ty.into_token_stream(),
    }
}

/// Writes each `impl Trait` of an output type with `nject::__private::opaque`, and names its elided
/// lifetimes after the borrow. Function pointers and `Fn(..)` arguments keep their own elision.
struct Opaque {
    borrow: Lifetime,
}

impl VisitMut for Opaque {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        visit_mut::visit_type_mut(self, ty);
        if let Type::ImplTrait(t) = ty {
            let bounds = t.bounds.iter().map(|bound| match bound {
                TypeParamBound::PreciseCapture(capture) => captured(capture),
                bound => bound.to_token_stream(),
            });
            let tokens = quote_spanned! {t.impl_token.span=>
                ::nject::__private::opaque!(#(#bounds)+*)
            };
            *ty = Type::Verbatim(tokens);
        }
    }
    fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
        if r.lifetime.is_none() {
            r.lifetime = Some(Lifetime::new(&self.borrow.to_string(), r.and_token.span()));
        }
        visit_mut::visit_type_reference_mut(self, r);
    }
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            *lifetime = Lifetime::new(&self.borrow.to_string(), lifetime.span());
        }
    }
    fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}
    fn visit_parenthesized_generic_arguments_mut(
        &mut self,
        _: &mut syn::ParenthesizedGenericArguments,
    ) {
    }
}

/// `use<..>`, whose lifetimes are renamed to those of the impl: several can be the provider borrow,
/// or `'static` for a handler that borrows nothing, which `use` doesn't take.
fn captured(capture: &PreciseCapture) -> TokenStream {
    let mut lifetimes = Vec::new();
    let params = capture.params.iter().filter(|param| match param {
        CapturedParam::Lifetime(l) if l.ident == "static" || lifetimes.contains(&l) => false,
        CapturedParam::Lifetime(l) => {
            lifetimes.push(l);
            true
        }
        _ => true,
    });
    quote! { use<#(#params),*> }
}

/// The span of the first `impl Trait` in a type.
pub(super) fn impl_trait(ty: &Type) -> Option<Span> {
    struct Find(Option<Span>);
    impl<'ast> Visit<'ast> for Find {
        fn visit_type_impl_trait(&mut self, t: &'ast syn::TypeImplTrait) {
            self.0.get_or_insert(t.impl_token.span());
        }
    }
    let mut find = Find(None);
    find.visit_type(ty);
    find.0
}
