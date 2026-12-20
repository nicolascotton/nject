//! Parse providers once and share their local declarations with the generated scopes.
mod body;
mod imports;
mod scope;
mod sources;

use crate::core::{
    DeriveInput, FieldFactoryExpr, TypedFactory, elide_to_prov, fresh_ident, member,
    with_lint_attrs,
};
use crate::factory::{Argument, Kind};
use crate::lazy::LazyField;
pub(crate) use body::replace_self;
use body::view_self;
use imports::gen_subscriptions;
pub(crate) use imports::{gen_imports_for_import_attr, import_indexes};
use proc_macro2::Span;
use quote::{ToTokens, format_ident, quote};
use scope::{ScopeInput, gen_scope_output};
pub(crate) use sources::gen_sources;
use syn::{Field, GenericParam, Ident};

pub(crate) fn handle_provider(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    input.ensure_struct("provider", None)?;
    crate::lazy::ensure_on_fields(&input.attrs)?;
    let ident = &input.ident;
    let fields = input.fields().iter().collect::<Vec<_>>();
    let generic_keys = input.generic_keys();
    let generic_params = input.generic_params();
    let where_predicates = input.where_predicates();
    let import_attr_indexes = import_indexes(&fields)?;
    let provide_attrs = fields
        .iter()
        .map(|f| {
            f.attrs
                .iter()
                .filter(|a| a.path().is_ident("provide"))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let lazy_fields = crate::lazy::lazy_fields(&fields, &input.attrs)?;
    let provide_input_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("provide"))
        .map(|a| crate::core::parse_attr::<TypedFactory>(a, "provide"))
        .collect::<syn::Result<Vec<_>>>()?;
    let scope_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("scope"))
        .collect::<Vec<_>>();
    let subscriptions = crate::subscribe::subscriptions(&input.attrs)?;
    crate::core::validate_attrs::<FieldFactoryExpr>(
        provide_attrs
            .iter()
            .flatten()
            .copied()
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "provide",
    )?;

    // In the order they are written, the last one winning: on the struct, then on the fields.
    let mut provide_entries = provide_entries_on_struct(&provide_input_attr, None);
    provide_entries.extend(provide_entries_on_fields(
        &quote! {},
        &fields,
        &provide_attrs,
        &lazy_fields,
    ));
    let (import_outputs, modules) = gen_imports_for_import_attr(
        ident,
        &generic_params,
        &generic_keys,
        &where_predicates,
        &fields,
        &import_attr_indexes,
    )?;
    let sources_output = gen_sources(
        ident,
        &generic_params,
        &quote! { #ident<#(#generic_keys),*> },
        &where_predicates,
        &modules,
        &provide_entries,
    );
    let events_key = crate::subscribe::events_key(ident, false);
    let subscriptions_output = gen_subscriptions(
        &quote! { #ident<#(#generic_keys),*> },
        &generic_params,
        &where_predicates,
        &modules,
        &subscriptions,
        &events_key,
    );
    let own_events = crate::subscribe::own_events(&events_key, &subscriptions);
    // An invalid scope is reported alone: the provider is still generated, rather than its
    // fallback, so that its uses add no misleading errors.
    let scope_output = gen_scope_output(ScopeInput {
        visibility: &input.vis,
        ident,
        generic_params: &generic_params,
        generic_keys: &generic_keys,
        where_predicates: &where_predicates,
        fields: &fields,
        import_attr_indexes: &import_attr_indexes,
        provide_attrs: &provide_attrs,
        lazy_fields: &lazy_fields,
        provide_input_attr: &provide_input_attr,
        scope_input_attr: &scope_attr,
        subscriptions: &subscriptions,
    })
    .unwrap_or_else(|e| e.to_compile_error());

    // The provider's impl of `Provider` for every type comes with its sources.
    let core_output = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    // It owns the modules it imports, also in its scopes (see `nject::__private::OwnerOf`).
    let names = input.to_token_stream();
    let module = fresh_ident(format_ident!("NjectModule"), &names);
    let owner_output = (!modules.is_empty()).then(|| {
        let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
        let (owner, value) = owner(entries_use_self(&provide_entries), &limit);
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#generic_params,)* #module, const #limit: usize> ::nject::__private::OwnerOf<'prov, #module, #limit> for #ident<#(#generic_keys),*>
                where #where_predicates
            {
                type Owner = #owner;

                #[inline(always)]
                fn owner(&'prov self) -> &'prov #owner {
                    #value
                }
            }
        }
    });
    Ok(with_lint_attrs(
        input,
        quote! {
            #core_output
            #(#import_outputs)*
            #sources_output
            #subscriptions_output
            #own_events
            #owner_output
            #scope_output
        },
    ))
}

/// What a provider gets whatever its attributes: the values of injectable types and its
/// `provide` and `iter` methods. Generated when its attributes are invalid, so that its uses don't
/// add misleading errors (ex: no method named `provide`).
pub(crate) fn gen_provider_core(input: &DeriveInput) -> proc_macro2::TokenStream {
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();
    let ident = &input.ident;
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    let sources = gen_sources(
        ident,
        &generic_params,
        &provider_type,
        &where_predicates,
        &[],
        &[],
    );
    let methods = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    let empty_subscriptions = crate::subscribe::empty_impl(
        quote!(Subscriptions),
        &provider_type,
        &generic_params,
        &where_predicates,
    );
    quote! {
        #sources
        #methods
        #empty_subscriptions
    }
}

/// The `provide` and `iter` methods of a provider or scope, and `send` and `publish` with the
/// `messaging` feature.
fn gen_methods(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let requested = fresh_ident(format_ident!("Njecty"), &quote! { #(#generic_params)* });
    let messaging = gen_messaging(ident, generic_params, generic_keys, where_predicates);
    quote! {
        impl<#(#generic_params),*> ::nject::__private::Phase for #ident<#(#generic_keys),*> where #where_predicates {
            type Ready = ::nject::__private::Bool<true>;
        }
        impl<#(#generic_params,)* #requested> ::nject::__private::Take<#requested> for #ident<#(#generic_keys),*> where #where_predicates {}

        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Provides a value of the requested type.
            ///
            /// The provider implements `nject::Provider` for each type it provides: generic code
            /// can require them in bounds.
            #[inline]
            pub fn provide<'prov, #requested>(&'prov self) -> #requested
            where Self: ::nject::Provider<'prov, #requested>
            {
                <Self as ::nject::Provider<'prov, #requested>>::provide(self)
            }
        }

        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Iterates over the values of the requested type exported by the imported modules, in
            /// import order and in the order each module writes them, then over those given by the
            /// `#[provide]` attributes, in the order they are written. In a scope, the scope's
            /// modules come after its provider's modules, and its fields and `#[provide]`s after
            /// its provider's `#[provide]`s. The last value is the one `provide` returns.
            ///
            /// The provider implements `nject::Iterable` for each type it iterates over: generic
            /// code can require them in bounds.
            // Returns the concrete iterator of providers, rather than `<Self as Iterable>::Iter`:
            // a missing export is then reported with its type, instead of `iter` not being found.
            // It only requires `Iterable`, without its `Iter` type: generic code bounded by
            // `Self: Iterable<'prov, T>` can call it.
            #[inline]
            pub fn iter<'prov, #requested>(&'prov self) -> ::nject::Iter<'prov, Self, #requested>
            where Self: ::nject::Iterable<'prov, #requested>
            {
                ::nject::Iter::new(self)
            }
        }

        #messaging
    }
}

/// The `send` and `publish` methods of a provider or scope, with the `messaging` feature.
#[cfg(feature = "messaging")]
fn gen_messaging(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let message = fresh_ident(
        format_ident!("NjectMessage"),
        &quote! { #(#generic_params)* },
    );
    let handler = quote! { <#message as ::nject::Message>::Handler<'prov> };
    let names = quote! { #(#generic_params)* };
    let event = fresh_ident(format_ident!("NjectEvent"), &names);
    let event_borrow = syn::Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_event"), &names)),
        Span::call_site(),
    );
    let list = quote! { <Self as ::nject::__private::Subscriptions<#event>>::List };
    let steps = quote! { ::nject::__private::Steps<'prov, #event_borrow, #event> };
    quote! {
        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Sends a message to its handler, the function marked `#[handler]` that takes it
            /// first: creates the function's other arguments, its dependencies, then calls it.
            /// Returns what the function returns: a future, for an `async fn`.
            ///
            /// Generic code can require the provider to create the handler of a message `M` with
            /// a bound: `Self: nject::Provider<'prov, <M as nject::Message>::Handler<'prov>>`.
            #[inline]
            pub fn send<'prov, #message>(
                &'prov self,
                message: #message,
            ) -> <#handler as ::nject::Handler<#message>>::Output
            where
                #message: ::nject::Message,
                Self: ::nject::Provider<'prov, #handler>,
            {
                let handler = <Self as ::nject::Provider<'prov, #handler>>::provide(self);
                ::nject::Handler::handle(handler, message)
            }

            /// Publishes an event to its subscribers, the functions marked `#[subscriber]` that
            /// the imported modules and the provider list with `#[subscribe]`: those of the
            /// imports, in import order, then the provider's own.
            ///
            /// Returns a future: awaited, it runs each subscriber in turn, creating its
            /// dependencies when its turn comes. Run it with `now()` when every subscriber of the
            /// event is sync. It gives `()`, or the first error of a subscriber returning
            /// `Result<(), E>`, after which the next ones don't run.
            #[inline]
            pub fn publish<'prov, #event_borrow, #event>(
                &'prov self,
                event: &#event_borrow #event,
            ) -> ::nject::Publishing<'prov, #event_borrow, Self, #event, #list, ::nject::__private::Machine<<#list as #steps>::State>>
            where
                Self: ::nject::__private::Subscriptions<#event>,
                #list: ::nject::__private::Run<'prov, #event_borrow, Self, #event>,
            {
                ::nject::__private::publish::<'prov, #event_borrow, Self, #event, #list>(self, event)
            }
        }
    }
}

/// Without the `messaging` feature, providers get neither `send` nor `publish`.
#[cfg(not(feature = "messaging"))]
fn gen_messaging(
    _: &Ident,
    _: &[&GenericParam],
    _: &[proc_macro2::TokenStream],
    _: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    proc_macro2::TokenStream::new()
}

/// A value given by a `#[provide]`: its type, and the body creating it (`self` is the provider),
/// after its factory inputs.
pub(crate) struct ProvideEntry {
    ty: proc_macro2::TokenStream,
    body: proc_macro2::TokenStream,
    /// The factory inputs: their bindings (`pattern: type`), and their requests (see
    /// `input_request`), for their bounds. Even concrete providers need these: otherwise a factory
    /// which selects itself compiles into unbounded runtime recursion.
    inputs: Vec<Argument>,
    /// For a `#[lazy]` field, how its value is cached (see `LazyEntry`): `body` creates it.
    lazy: Option<LazyEntry>,
}

/// The value of a `#[lazy]` field (see `nject::Lazy`), cached in the field: its inputs are resolved
/// by the provider owning the field, whatever requests it, so that the value doesn't depend on it.
/// Requests from a body using `self` keep the limit on which bodies they can reach, even when
/// switching to the owner's sources (`nject::__private::OwnerView`).
enum LazyEntry {
    /// A field of the provider or of the scope: its path from `self` (ex: `self.db`).
    /// Also the span of its type, for errors about it.
    Field(proc_macro2::TokenStream, Span),
    /// A field of a scope's provider, given by the provider: its type, its source number there,
    /// and the path to it from the scope.
    Root {
        provider_type: proc_macro2::TokenStream,
        number: usize,
        path: syn::Index,
    },
}

/// The `#[provide]`s and `#[lazy]`s on the fields of a provider, in field order
/// (`fields_path_prefix`: the path to them from `self`).
fn provide_entries_on_fields(
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    provide_attrs: &[Vec<&syn::Attribute>],
    lazy_fields: &[Option<LazyField>],
) -> Vec<ProvideEntry> {
    let mut entries = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let attrs = &provide_attrs[i];
        if attrs.is_empty() && lazy_fields[i].is_none() {
            continue;
        }
        let member = member(field, i);
        let path = quote! { self.#fields_path_prefix #member };
        entries.extend(attrs.iter().map(|a| {
            let (ty, body) = FieldFactoryExpr::of(a).field_value(field, path.clone());
            ProvideEntry {
                ty,
                body,
                inputs: Vec::new(),
                lazy: None,
            }
        }));
        // It gives `&T`, created by its factory, whose inputs are requested like those of a
        // struct-level `#[provide]`.
        if let Some(lazy) = &lazy_fields[i] {
            entries.push(ProvideEntry {
                ty: lazy.ty.to_token_stream(),
                body: lazy.factory.body.to_token_stream(),
                inputs: lazy.factory.inputs.iter().map(Argument::new).collect(),
                lazy: Some(LazyEntry::Field(
                    path,
                    syn::spanned::Spanned::span(&field.ty),
                )),
            });
        }
    }
    entries
}

/// A scope receiving the struct-level `#[provide]`s of its provider.
struct ProvideScope<'a> {
    /// The scope's field referencing the provider.
    root_path: &'a syn::Index,
    /// The provider's type, usable in expressions (ex: `Root::<'a, T>`).
    provider_type: proc_macro2::TokenStream,
}

/// The struct-level `#[provide]`s, for the provider or, with `scope`, one of its scopes.
///
/// The attributes are written for the provider. In a scope, `self` is the scope, which derefs to
/// the provider: the factory inputs, `self.provide()`, `self.iter()` and code taking `self` as a
/// provider resolve with the scope, so that they get what it adds (its fields, args and modules).
/// Field accesses (`self.field`) and `Self` are the provider's: see `replace_self`.
fn provide_entries_on_struct(
    provide_input_attr: &[TypedFactory],
    scope: Option<&ProvideScope>,
) -> Vec<ProvideEntry> {
    let input_provide_outputs = provide_input_attr.iter().map(|t| {
        let (ty, inputs, value) = (elide_to_prov(&t.ty), &t.factory.inputs, &t.factory.body);
        let mut inputs = inputs.iter().map(Argument::new).collect::<Vec<_>>();
        let (ty, inputs, value) = match scope {
            None => (ty.to_token_stream(), inputs, value.to_token_stream()),
            Some(ProvideScope {
                root_path,
                provider_type,
            }) => {
                let provider = Ident::new(SCOPE_PROVIDER, Span::mixed_site());
                let replace_self_type = |tokens| replace_self(tokens, provider_type, None);
                let value = replace_self(value.to_token_stream(), provider_type, Some(&provider));
                for arg in &mut inputs {
                    arg.binding = replace_self_type(arg.binding.clone());
                    let (Kind::One(request) | Kind::All(request)) = &mut arg.kind;
                    *request = replace_self_type(request.clone());
                }
                (
                    replace_self_type(ty.to_token_stream()),
                    inputs,
                    quote! {
                        let #provider: &'prov #provider_type = self.#root_path;
                        #value
                    },
                )
            }
        };
        ProvideEntry {
            ty,
            body: value,
            inputs,
            lazy: None,
        }
    });
    input_provide_outputs.collect()
}

/// The variable holding the provider in its scopes' struct-level `#[provide]`s, for their field
/// accesses. Prefixed with `_`: unused when the expression doesn't access a field.
const SCOPE_PROVIDER: &str = "__nject_provider";

/// The owner of a provider's or a scope's modules (see `nject::__private::OwnerOf`), with its value
/// from `self`: itself, or with bodies using `self` (`viewed`), its `OwnerView`.
fn owner(viewed: bool, limit: &Ident) -> (proc_macro2::TokenStream, proc_macro2::TokenStream) {
    match viewed {
        true => (
            quote! { ::nject::__private::OwnerView<Self, #limit> },
            quote! { ::nject::__private::OwnerView::<Self, #limit>::of(self) },
        ),
        false => (quote! { Self }, quote! { self }),
    }
}

/// Whether a body of `entries` uses the provider itself, and so gets its view (see `view_self`).
fn entries_use_self(entries: &[ProvideEntry]) -> bool {
    let view = Ident::new("__nject_self", Span::call_site());
    entries.iter().any(|e| {
        e.inputs.iter().any(|arg| matches!(arg.kind, Kind::All(_)))
            || view_self(e.body.clone(), &view).1
    })
}
