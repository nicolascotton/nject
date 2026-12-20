use crate::core::{
    DeriveInput, FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn, elide_to_prov,
    fresh_ident, is_long_ref, member, request_value, shorten_shared_ref,
    shorten_shared_ref_to_borrow, with_lint_attrs,
};
use crate::factory::{self, Kind};
use crate::lazy::LazyField;
use crate::source::{self, Source};
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, format_ident, quote};
use syn::Type;

pub(crate) fn handle_module(input: &DeriveInput) -> syn::Result<TokenStream2> {
    input.ensure_struct("module", None)?;
    let ident = &input.ident;
    let tokens = input.to_token_stream();
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &tokens);
    let requested = fresh_ident(format_ident!("Njecty"), &tokens);
    let out = fresh_ident(format_ident!("nject_out"), &tokens);
    let short = syn::Lifetime::new(&format!("'{out}"), out.span());
    let fields = input.fields().iter().collect::<Vec<_>>();
    let struct_exports = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("export"))
        .map(|a| crate::core::parse_attr::<TypedFactory>(a, "struct export"))
        .collect::<syn::Result<Vec<_>>>()?;
    crate::core::validate_attrs::<FieldFactoryExpr>(
        fields
            .iter()
            .flat_map(|f| &f.attrs)
            .filter(|a| a.path().is_ident("export") && !matches!(a.meta, syn::Meta::Path(_))),
        "export",
    )?;
    crate::lazy::ensure_on_fields(&input.attrs)?;
    let lazy_fields = crate::lazy::lazy_fields(&fields, &input.attrs)?;
    let has_lazy = lazy_fields.iter().any(Option::is_some);
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();

    // Local exports follow the forwarded children: first the struct, then the fields.
    // `Self` in their types is the module: they are only used in impls on the module. The
    // impls are keyed by the export index `At<N>`: their types alone could overlap for some
    // generic args (ex: `T` and `u8` exported by a `Module<T>`).
    let slot = fresh_ident(format_ident!("NjectSlot"), &tokens);
    let children = crate::nested::children(input, &provider_param, &slot, &requested)?;
    // Its subscribers: those of the children it forwards, then its own.
    let own_subscriptions = crate::subscribe::subscriptions(&input.attrs)?;
    let subscription_event = crate::subscribe::event_param(&tokens);
    let (forwarded_lists, forwarded_bounds): (Vec<_>, Vec<_>) = children
        .forwarded
        .iter()
        .map(|ty| crate::subscribe::module_list(ty, &subscription_event))
        .unzip();
    let events_key = crate::subscribe::events_key(ident, true);
    let subscription_list =
        crate::subscribe::list(forwarded_lists, &own_subscriptions, &events_key);
    let own_events = crate::subscribe::own_events(&events_key, &own_subscriptions);
    let subscription_impl = crate::subscribe::list_impl(
        quote!(Subscribers),
        &quote! { #ident<#(#generic_keys),*> },
        &generic_params,
        &subscription_event,
        &forwarded_bounds,
        &where_predicates,
        &subscription_list,
    );
    // Each nested module has a normal and an eager forwarding key.
    let first = 2 * children.count + 1;
    let provider_ty = quote! { #provider_param };
    // A field's `#[export]`s, or its `#[lazy]`, which exports `&T` (see `crate::lazy`).
    let mut field_exports = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("export")) {
            if crate::nested::is_import(field) && matches!(attr.meta, syn::Meta::Path(_)) {
                continue;
            }
            let member = member(field, i);
            let (ty, body) = FieldFactoryExpr::of(attr).field_value(field, quote! { self.#member });
            field_exports.push((syn::parse2::<Type>(ty)?, FieldExport::Value(body)));
        }
        if let Some(lazy) = &lazy_fields[i] {
            field_exports.push((lazy.ty.clone(), FieldExport::Lazy(lazy)));
        }
    }
    let types = struct_exports
        .iter()
        .map(|export| elide_to_prov(&export.ty))
        .chain(field_exports.iter().map(|(ty, _)| ty.clone()))
        .collect::<Vec<_>>();
    let lazy = std::iter::repeat_n(false, struct_exports.len())
        .chain(
            field_exports
                .iter()
                .map(|(_, e)| matches!(e, FieldExport::Lazy(_))),
        )
        .collect::<Vec<_>>();
    // Long references (see `nject::__private::LongLeaf`) are given to the temporary providers
    // creating the fields of a struct for their borrow: selected in a `LongLeaf`. They don't get
    // the `#[lazy]` exports (see `nject::__private::LazyLeaf`).
    let sources = types
        .iter()
        .zip(lazy.iter().copied())
        .enumerate()
        .map(|(i, (ty, lazy))| Source::new(ty.to_token_stream(), i + first, lazy))
        .collect::<Vec<_>>();
    let tree = export_tree(&sources.iter().map(Source::leaf).collect::<Vec<_>>());
    let eager_tree = export_tree(
        &sources
            .iter()
            .zip(&lazy)
            .filter(|(_, lazy)| !**lazy)
            .map(|(s, _)| s.leaf())
            .collect::<Vec<_>>(),
    );
    let table = if types.len() <= 1 {
        tree.clone()
    } else {
        quote!(::nject::__private::Table<Self>)
    };
    let local = &children.local;
    let eager_local = &children.eager_local;
    let input_sources = quote!(::nject::__private::Local<#table, #local>);
    let module_ty = quote! { #ident<#(#generic_keys),*> };
    let provider = syn::Ident::new("__nject_provider", proc_macro2::Span::mixed_site());
    let inputs = ExportInputs {
        tokens: &tokens,
        slot: &slot,
        first,
        sources: &input_sources,
        provider: &provider,
    };
    let composite = children.count != 0;
    let context_bound = composite.then(|| quote!(#slot: 'prov,));
    let collection_factories = struct_exports
        .iter()
        .map(|export| Some(&export.factory))
        .chain(field_exports.iter().map(|(_, export)| match export {
            FieldExport::Value(_) => None,
            FieldExport::Lazy(lazy) => Some(&lazy.factory),
        }))
        .enumerate()
        .filter_map(|(i, factory)| {
            factory?
                .inputs
                .iter()
                .any(|arg| factory::all(arg).is_some())
                .then_some(i)
        })
        .collect::<Vec<_>>();
    let mut exports = struct_exports
        .iter()
        .zip(&types)
        .enumerate()
        .map(|(i, (export, ty))| {
            let value = &export.factory.body;
            let bindings = export.factory.inputs.iter().map(factory::binding);
            let (prelude, values, keys, bounds) =
                inputs.values(&export.factory.inputs, i, ty, &provider_ty);
            Export {
                ty: ty.clone(),
                body: quote! {
                    #prelude
                    #(let #bindings = #values;)*
                    #value
                },
                keys,
                inputs: quote!(#context_bound #bounds),
            }
        })
        .collect::<Vec<_>>();
    // The owner as a projection, rather than a param bound to it: rustc then knows it outlives the
    // borrow, as its components do.
    let owner_of = quote! { ::nject::__private::OwnerOf<'prov, #slot> };
    let owner_ty = quote! { <#provider_param as #owner_of>::Owner };
    exports.extend(
        field_exports
            .into_iter()
            .enumerate()
            .map(|(n, (ty, export))| {
                match export {
                    FieldExport::Value(body) => Export {
                        ty,
                        keys: TokenStream2::new(),
                        inputs: TokenStream2::new(),
                        body,
                    },
                    // Its value is shared by the providers giving it: its inputs are resolved with
                    // the provider owning the module (see `nject::__private::OwnerOf`), on the
                    // first request.
                    FieldExport::Lazy(lazy) => {
                        let i = struct_exports.len() + n;
                        let (prelude, values, keys, bounds) =
                            inputs.values(&lazy.factory.inputs, i, &ty, &owner_ty);
                        let member = member(fields[lazy.index], lazy.index);
                        let bindings = lazy.factory.inputs.iter().map(factory::binding);
                        let body = &lazy.factory.body;
                        let value = crate::lazy::value(
                            &quote! { self.#member },
                            syn::spanned::Spanned::span(&fields[lazy.index].ty),
                            quote! {
                                let #provider = <#provider_param as #owner_of>::owner(#provider);
                                #prelude
                                #(let #bindings = #values;)*
                                #body
                            },
                        );
                        Export {
                            ty,
                            keys,
                            inputs: quote! { #slot: 'prov, #provider_param: #owner_of, #bounds },
                            body: value,
                        }
                    }
                }
            }),
    );

    let export_outputs = exports.iter().enumerate().map(|(i, export)| {
        let Export {
            ty,
            keys,
            inputs,
            body,
        } = export;
        let index = proc_macro2::Literal::usize_unsuffixed(i + first);
        // A shared reference may be shortened to the caller's lifetime. Keep the written
        // type on the value: in particular an export declared `'static` must really be static.
        let (output_param, outlives, output_ty, result) =
            shorten_shared_ref(ty, body.clone(), &short);
        // A long reference, for the temporary providers: for the borrow.
        let borrow_impl = is_long_ref(ty).then(|| {
            let (output_param, outlives, output_ty, result) =
                shorten_shared_ref_to_borrow(ty, body.clone(), &short);
            quote! {
                impl<'prov, #output_param #(#generic_params,)* #keys #provider_param, #slot> ::nject::__private::RefInjectableBorrow<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param, #slot> for #ident<#(#generic_keys),*>
                    where
                        #outlives #inputs #where_predicates
                {
                    #[inline]
                    fn inject_borrow(&'prov self, #provider: &'prov #provider_param) -> #output_ty {
                        #result
                    }
                }
            }
        });
        quote! {
            impl<'prov, #output_param #(#generic_params,)* #keys #provider_param, #slot> ::nject::__private::RefInjectable<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param, #slot> for #ident<#(#generic_keys),*>
                where
                    #outlives #inputs #where_predicates
            {
                #[inline]
                fn inject(&'prov self, #provider: &'prov #provider_param) -> #output_ty {
                    #result
                }
            }

            #borrow_impl
        }
    });

    // Iteration needs every typed leaf. Single-value selection only needs the local table.
    let iterate = quote! { ::nject::__private::IterateExports<'prov, #requested, Self, #provider_param, #slot> };
    let acc = fresh_ident(format_ident!("NjectAcc"), &tokens);
    let rev = fresh_ident(format_ident!("NJECT_REVERSE"), &tokens);
    let earlier_exports = collection_factories.into_iter().map(|i| {
        let index = i + first;
        let earlier = export_tree(&sources[..i].iter().map(Source::leaf).collect::<Vec<_>>());
        let (prefix, bound) = if composite {
            let children = quote!(::nject::__private::Active<#provider_param, #local, #eager_local>);
            (quote!(::nject::__private::Node<#children, #earlier>), quote!(#provider_param: ::nject::__private::Phase,))
        } else {
            (earlier, quote!())
        };
        let prefix = quote!(::nject::__private::ExportPrefix<#prefix, #composite>);
        quote! {
            impl<'prov, #(#generic_params,)* #provider_param, #requested, #slot> ::nject::__private::EarlierExports<'prov, #requested, #provider_param, #slot, #index> for #module_ty
                where #prefix: #iterate, #bound #where_predicates {
                const COUNT: usize = <#prefix as #iterate>::COUNT;
                #[inline]
                fn earlier_export(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                    <#prefix as #iterate>::nth(self, provider, index)
                }
                #[inline(always)]
                fn fold_earlier<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, provider: &'prov #provider_param, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                    <#prefix as #iterate>::fold(self, provider, range, init, f)
                }
            }
        }
    });
    let private_context = composite.then(|| {
        let req = fresh_ident(format_ident!("NjectRequest"), &tokens);
        let ready = fresh_ident(format_ident!("NjectReady"), &tokens);
        let eager = quote!(::nject::__private::Node<#eager_local, #eager_tree>);
        let all = quote!(::nject::__private::Active<#provider_param, ::nject::__private::Node<#local,#tree>, #eager>);
        let lookup = quote!(<#ready as ::nject::__private::ChooseTree>::Tree<::nject::__private::Node<#local,#table>, #eager>);
        let select = quote!(::nject::__private::SelectBounded<#req, &'prov (), #lookup>);
        quote! {
            impl<'prov,#(#generic_params,)* #req, #ready> ::nject::__private::Sources<#req,(#ready, &'prov ())> for #module_ty
                where #ready: ::nject::__private::ChooseTree, #req: ::nject::__private::Request<&'prov ()>,
                      <#req as ::nject::__private::Request<&'prov ()>>::Bound: #select, #where_predicates
            {
                const SELECTION: ::nject::__private::Selection = <<#req as ::nject::__private::Request<&'prov ()>>::Bound as #select>::SELECTION;
            }
            impl<'prov,#(#generic_params,)* #provider_param,#slot,#requested> ::nject::__private::LocalValues<'prov,#requested,#provider_param,#slot> for #module_ty
                where #provider_param: ::nject::__private::Phase, #all: #iterate, #where_predicates
            {
                const COUNT: usize = <#all as #iterate>::COUNT;
                #[inline]
                fn nth_local(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                    <#all as #iterate>::nth(self, provider, index)
                }
                #[inline(always)]
                fn fold_local<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, provider: &'prov #provider_param, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                    <#all as #iterate>::fold(self, provider, range, init, f)
                }
            }
        }
    });
    // Forward public children in both representations, before the module's own exports.
    let with_forwarded = |local: TokenStream2| match &children.public {
        Some(public) => quote!(::nject::__private::Node<#public, #local>),
        None => local,
    };
    let (tree, table) = (with_forwarded(tree), with_forwarded(table));
    let eager_tree = match &children.eager {
        Some(public) => quote!(::nject::__private::Node<#public, #eager_tree>),
        None => eager_tree,
    };
    let nested = children.output;
    let export_bounds = children
        .public
        .as_ref()
        .map(|public| quote!(#public: ::nject::__private::ExportTree<#requested, &'prov ()>,));
    let eager = (has_lazy || children.public.is_some()).then(|| {
        let tree = quote! { <#table as ::nject::__private::ExportTree<#requested, &'prov ()>> };
        quote! {
            const EAGER_LAST: usize = #tree::EAGER_LAST;
            const EAGER_BORROW: bool = #tree::EAGER_BORROW;
            const EAGER_FIXED_LAST: usize = #tree::EAGER_FIXED_LAST;
        }
    });
    let records_impl = source::records(
        &sources,
        &module_ty,
        &generic_params,
        &where_predicates,
        None,
    );
    let (nth_bounds, nth_body) = if children.public.is_none() {
        source::dense_access(&sources, &tree, &iterate, &quote!(self, provider))
    } else {
        Default::default()
    };
    let exports_tree_output = quote! {
        #nested
        #private_context
        #(#earlier_exports)*
        #records_impl
        impl<'prov,#(#generic_params,)* #provider_param, #requested,#slot> ::nject::__private::EagerValues<'prov,#requested,#provider_param,#slot> for #module_ty
            where #eager_tree: #iterate, #where_predicates
        {
            const COUNT: usize = <#eager_tree as #iterate>::COUNT;
            #[inline]
            fn nth_eager(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                <#eager_tree as #iterate>::nth(self, provider, index)
            }
        }
        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where #export_bounds #where_predicates
        {
            const LAST: usize = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::LAST;
            const BORROW: bool = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::BORROW;
            const FIXED_LAST: usize = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::FIXED_LAST;
            #eager
        }

        impl<'prov, #(#generic_params,)* #provider_param, #requested, #slot> ::nject::__private::IterateModule<'prov, #requested, #provider_param, #slot> for #ident<#(#generic_keys),*>
            where #tree: #iterate, #nth_bounds #where_predicates
        {
            const COUNT: usize = <#tree as #iterate>::COUNT;

            #[inline]
            fn nth(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                #nth_body
                <#tree as #iterate>::nth(self, provider, index)
            }
            #[inline(always)]
            fn fold<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, provider: &'prov #provider_param, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                <#tree as #iterate>::fold(self, provider, range, init, f)
            }
        }

    };

    // Only a cache independent of the importing provider can be shared between providers.
    let borrow_bounds = children.borrow_bounds;
    // A dual-role struct can already initialize its descendants as a provider. Mounting
    // it on another provider is safe only if none of their caches depends on the caller.
    let single_owner = input
        .attrs
        .iter()
        .any(|a| a.path().is_ident("__nject_sources"))
        .then(|| quote!(Self: ::nject::__private::BorrowableModule<#provider_param>,));
    let borrowable = lazy_fields
        .iter()
        .flatten()
        .all(|l| l.factory.inputs.is_empty())
        .then(|| {
            quote! {
                impl<#(#generic_params,)* #provider_param> ::nject::__private::BorrowableModule<#provider_param> for #module_ty
                    where #borrow_bounds #where_predicates {}
            }
        });
    Ok(with_lint_attrs(
        input,
        quote! {
            #(#export_outputs)*
            #exports_tree_output
            #borrowable
            #subscription_impl
            #own_events
            impl<#(#generic_params,)* #provider_param> ::nject::__private::AsModule<#provider_param> for #ident<#(#generic_keys),*>
                where #single_owner #where_predicates {
                type Module = Self;
                #[inline]
                fn as_module(&self) -> &Self { self }
            }
        },
    ))
}

/// An export of a module's field.
enum FieldExport<'a> {
    /// An `#[export]`: its value.
    Value(TokenStream2),
    /// A `#[lazy]`.
    Lazy(&'a LazyField),
}

/// The factory inputs of a module's exports.
struct ExportInputs<'a> {
    /// The tokens of the module, for fresh names.
    tokens: &'a TokenStream2,
    /// Position of this import in its provider.
    slot: &'a syn::Ident,
    first: usize,
    sources: &'a TokenStream2,
    /// Hygienic binding, never shadowed by the user's input patterns.
    provider: &'a syn::Ident,
}

impl ExportInputs<'_> {
    /// The values of the factory inputs of the export number `i` (from 0) giving `ty`, from
    /// `provider`, of type `provider_ty`: after the statements creating what they borrow, with the
    /// params of their keys (see `RequestBounds`), each followed by a comma, and their bounds.
    ///
    /// An input asking for the type of its export gets the last export of that type written before
    /// it in the module (see `nject::__private::ExportInput`), else the source before the module
    /// (see `nject::__private::Previous`): the provider knows its position. The first export has
    /// no export before it.
    fn values(
        &self,
        arguments: &[syn::PatType],
        i: usize,
        ty: &Type,
        provider_ty: &TokenStream2,
    ) -> (TokenStream2, Vec<TokenStream2>, TokenStream2, TokenStream2) {
        let (tokens, slot) = (self.tokens, self.slot);
        let provider = self.provider;
        let own = borrow_fn(ty.to_token_stream());
        let index = proc_macro2::Literal::usize_unsuffixed(i + self.first);
        let sources = self.sources;
        let mut bounds = RequestBounds::new(tokens);
        let composite = self.first != 1;
        let (context, instance) = if composite {
            let context = quote!(::nject::__private::Context<#provider_ty, Self, #slot>);
            let instance = quote!(<#context>::of(#provider));
            (context, instance)
        } else {
            (provider_ty.clone(), quote!(#provider))
        };
        let (mut export_bounds, mut export_params) = (Vec::new(), Vec::new());
        let mut prelude = TokenStream2::new();
        let values = arguments.iter()
            .enumerate()
            .map(|(n, arg)| {
                let request = match Kind::new(arg) {
                    Kind::One(r) => r,
                    // The iterator borrows the module and its provider, from a local.
                    Kind::All(f) => {
                        let item = factory::item(&f, &quote!('prov));
                        let key = quote!(<#own as ::nject::__private::LeafIs<#item, &'prov ()>>::Found);
                        let sequence = quote!(::nject::__private::Sequence<'prov, #item, Self, #provider_ty, #slot, #context, #index>);
                        export_bounds.push(quote!(#key: #sequence,));
                        let local = syn::Ident::new(&format!("__nject_all_{n}"), proc_macro2::Span::mixed_site());
                        prelude.extend(quote! {
                            let #local = ::nject::__private::ExportValues::<#key, _, _, _, #slot, #index>::new(self, #provider, #instance);
                        });
                        return quote!(::nject::Iter::<'_, _, #item>::new(&#local));
                    }
                };
                if composite {
                    let req = quote!(::nject::__private::Previous<#request, #own, ::nject::__private::Number<#index>>);
                    bounds.add(&context, &req, &quote!('prov));
                    return request_value(&req, &instance, &context);
                }
                let request = quote! {
                    ::nject::__private::Previous<#request, #own, #slot>
                };
                if i == 0 {
                    bounds.add(provider_ty, &request, &quote! { 'prov });
                    return request_value(&request, &quote! { #provider }, provider_ty);
                }
                // The key and the request made to the provider are params bound to their
                // projections, like the keys of requests (see `RequestBounds`).
                let n = export_params.len();
                let key = fresh_ident(format_ident!("NjectExportKey{n}"), tokens);
                let requested = fresh_ident(format_ident!("NjectExportRequest{n}"), tokens);
                export_params.push(quote! { #key, #requested, });
                let input = quote! { ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request, #slot> };
                let requested = requested.to_token_stream();
                bounds.add(provider_ty, &requested, &quote! { 'prov });
                export_bounds.push(quote! {
                    #sources: ::nject::__private::ExportKey<#request, &'prov (), #own, #index, K = #key>,
                    #key: ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request, #slot, Request = #requested>,
                    #requested: ::nject::__private::Request<&'prov ()>,
                });
                let value = request_value(&requested, &quote! { #provider }, provider_ty);
                quote! { <#key as #input>::value(self, #provider, #value) }
            })
            .collect::<Vec<_>>();
        let (keys, predicates) = (bounds.params(), bounds.predicates());
        (
            prelude,
            values,
            quote! { #(#export_params)* #keys },
            quote! { #(#export_bounds)* #predicates },
        )
    }
}

/// An export of a module: its type, the types its factory takes from the provider (as functions of
/// the provider borrow, see `borrow_fn`), and the body creating it (`self` is the module, `provider`
/// the provider).
struct Export {
    ty: Type,
    /// The params of the keys of the factory inputs (see `RequestBounds`), each followed by a
    /// comma.
    keys: TokenStream2,
    /// The bounds requesting the factory inputs.
    inputs: TokenStream2,
    body: TokenStream2,
}

/// Balanced `nject::__private::Node`s of the leaves: the depth of the type comparisons grows with
/// the logarithm of the number of exports.
pub(crate) fn export_tree(leaves: &[TokenStream2]) -> TokenStream2 {
    match leaves {
        [] => quote! { ::nject::__private::Empty },
        [leaf] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            let (left, right) = (export_tree(left), export_tree(right));
            quote! { ::nject::__private::Node<#left, #right> }
        }
    }
}

/// What a module whose attributes are invalid gets: no exports. Without them, the providers
/// importing the module would add misleading errors.
pub(crate) fn gen_fallback_impls(input: &DeriveInput) -> TokenStream2 {
    let ident = &input.ident;
    let tokens = input.to_token_stream();
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &tokens);
    let requested = fresh_ident(format_ident!("Njecty"), &tokens);
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();
    let empty_subscribers = crate::subscribe::empty_impl(
        quote!(Subscribers),
        &quote! { #ident<#(#generic_keys),*> },
        &generic_params,
        &where_predicates,
    );
    quote! {
        impl<#(#generic_params),*> ::nject::__private::BorrowableModule for #ident<#(#generic_keys),*>
            where #where_predicates {}

        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            const LAST: usize = 0;
        }

        #empty_subscribers

        impl<#(#generic_params,)* #provider_param> ::nject::__private::AsModule<#provider_param> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            type Module = Self;
            fn as_module(&self) -> &Self { self }
        }
    }
}
