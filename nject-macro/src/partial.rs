//! The temporary provider creating the fields of a struct after its sources, or all its fields if
//! it gives values with its own attributes not using `self` (see `nject::__private::Before`): one
//! hidden struct per struct, holding the provider creating the struct and the slots of its source
//! fields, filled as they are created. Its const param `K` is the index of the field it creates:
//! its selection only considers the sources of the fields before it, so one type serves every
//! field.

use crate::core::{
    FieldFactoryExpr, TypedFactory, borrow_fn, elide_to_prov, fresh_ident, is_long_ref,
    shorten_shared_ref, shorten_shared_ref_to_borrow,
};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use syn::{Field, GenericParam, Ident, Lifetime, Type, Visibility};

/// A field of a struct giving sources to the fields after it.
pub(crate) struct SourceField<'a> {
    /// Its index among the fields of the struct.
    pub index: usize,
    pub field: &'a Field,
    /// Whether it gives the exports of the module it holds (`#[import]`).
    pub exports: bool,
    /// The values of its `#[provide]` or `#[export]` attributes.
    pub values: Vec<FieldFactoryExpr>,
}

/// Whether tokens use `self` or `Self`: in the temporary provider, they would be the temporary
/// provider rather than the struct, which is only complete once all its fields are created. A path
/// in the module (`self::item`) doesn't use the struct.
fn uses_self(tokens: TokenStream) -> bool {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let is_colon =
        |i: usize| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':');
    tokens.iter().enumerate().any(|(i, tt)| match tt {
        TokenTree::Ident(ident) if ident == "self" => !(is_colon(i + 1) && is_colon(i + 2)),
        TokenTree::Ident(ident) => ident == "Self",
        TokenTree::Group(g) => uses_self(g.stream()),
        _ => false,
    })
}

/// Whether a struct's own `#[provide]` or `#[export]` uses `self` or `Self`: it is only given once
/// the struct is complete.
pub(crate) fn struct_value_uses_self(value: &TypedFactory) -> bool {
    let inputs = &value.factory.inputs;
    let body = &value.factory.body;
    uses_self(quote! { #(#inputs)* })
        || uses_self(value.ty.to_token_stream())
        || uses_self(quote! { #body })
}

impl FieldFactoryExpr {
    fn uses_self(&self) -> bool {
        match self {
            Self::None => false,
            Self::Type(ty) => uses_self(ty.to_token_stream()),
            Self::TypeExpr(ty, _, body) => {
                uses_self(ty.to_token_stream()) || uses_self(body.to_token_stream())
            }
        }
    }
}

pub(crate) struct PartialInput<'a> {
    pub owner: &'a Ident,
    pub vis: &'a Visibility,
    pub generic_params: &'a [&'a GenericParam],
    pub generic_keys: &'a [TokenStream],
    pub where_predicates: &'a TokenStream,
    pub sources: &'a [SourceField<'a>],
    /// The struct's own `#[provide]`s and `#[export]`s not using `self` (see
    /// `struct_value_uses_self`): given to all the fields it creates.
    pub struct_values: &'a [&'a TypedFactory],
}

/// The generated temporary provider of a struct.
pub(crate) struct Partial {
    ident: Ident,
    slots_ident: Ident,
    lifetime_keys: Vec<TokenStream>,
    other_keys: Vec<TokenStream>,
    /// The source fields, by index, and the name of their slot.
    slots: Vec<(usize, Ident)>,
    /// The structs and their impls.
    pub output: TokenStream,
}

/// The local holding the slots of the source fields created so far (see `Partial::slots`).
fn slots_local() -> Ident {
    Ident::new("__nject_slots", Span::mixed_site())
}

impl Partial {
    /// Its type for the field at `index`, borrowing for `lifetime` and created by `outer`, borrowed
    /// for `outer_lifetime`.
    pub fn ty(
        &self,
        lifetime: &TokenStream,
        outer_lifetime: &TokenStream,
        outer: &TokenStream,
        index: usize,
    ) -> TokenStream {
        let (ident, lifetimes, others) = (&self.ident, &self.lifetime_keys, &self.other_keys);
        let index = proc_macro2::Literal::usize_unsuffixed(index);
        quote! { #ident<#lifetime, #outer_lifetime, #(#lifetimes,)* #outer, #(#others,)* #index> }
    }

    /// The local holding the slots of the source fields, empty: before the fields are created.
    pub fn slots(&self) -> TokenStream {
        let (ident, local) = (&self.slots_ident, slots_local());
        let slots = self.slots.iter().map(|(_, slot)| slot);
        quote! {
            let mut #local = #ident {
                #(#slots: ::core::option::Option::None,)*
                owner: ::core::marker::PhantomData,
                borrow: ::core::marker::PhantomData,
            };
        }
    }

    /// Fills the slot of the field at `index`, held by `local`, if it gives sources.
    pub fn fill(&self, index: usize, local: &Ident) -> TokenStream {
        let slots_local = slots_local();
        match self.slots.iter().find(|(i, _)| *i == index) {
            Some((_, slot)) => {
                quote! { #slots_local.#slot = ::core::option::Option::Some(&#local); }
            }
            None => quote! {},
        }
    }

    /// Its value for the field at `index`, from the slots filled so far: `outer` creates the
    /// struct. Building it doesn't depend on the number of source fields.
    pub fn value(&self, outer_ty: &TokenStream, outer: &TokenStream, index: usize) -> TokenStream {
        let (ident, lifetimes, others) = (&self.ident, &self.lifetime_keys, &self.other_keys);
        let (k, slots) = (proc_macro2::Literal::usize_unsuffixed(index), slots_local());
        quote! {
            #ident::<'_, '_, #(#lifetimes,)* #outer_ty, #(#others,)* #k> {
                outer: #outer,
                slots: &#slots,
            }
        }
    }
}

/// A balanced tree of the sources, in the order of their fields (at the given indexes): each subtree
/// in a `Fields`, with the indexes of its first and last fields (see `nject::__private::Fields`).
fn fields_tree(leaves: &[(usize, TokenStream)]) -> TokenStream {
    let at = |i: usize| {
        let i = proc_macro2::Literal::usize_unsuffixed(i);
        quote! { ::nject::__private::At<#i> }
    };
    let (Some((first, _)), Some((last, _))) = (leaves.first(), leaves.last()) else {
        return quote! { ::nject::__private::Empty };
    };
    let tree = match leaves {
        [(_, leaf)] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            let (left, right) = (fields_tree(left), fields_tree(right));
            quote! { ::nject::__private::Node<#left, #right> }
        }
    };
    let (first, last) = (at(*first), at(*last));
    quote! { ::nject::__private::Fields<#tree, #first, #last> }
}

/// The module of an imported field: its type, or the type it references.
fn module_type(ty: &Type) -> &Type {
    match ty {
        Type::Reference(r) => &r.elem,
        _ => ty,
    }
}

pub(crate) fn gen_partial(
    PartialInput {
        owner,
        vis,
        generic_params,
        generic_keys,
        where_predicates,
        sources,
        struct_values,
    }: PartialInput<'_>,
) -> Partial {
    let ident = format_ident!("__NjectPartial{}", owner);
    let slots_ident = format_ident!("__NjectSlots{}", owner);
    // The struct's values with their inputs and bodies, which the impls declaring these names hold.
    let struct_values_tokens = struct_values.iter().map(|v| {
        let (ty, inputs, body) = (&v.ty, &v.factory.inputs, &v.factory.body);
        quote! { #ty #(#inputs)* #body }
    });
    let names = quote! { #owner #(#generic_params)* #where_predicates #(#sources)* #(#struct_values_tokens)* };
    let outer = fresh_ident(format_ident!("NjectOuter"), &names);
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    let injector = fresh_ident(format_ident!("NjectInjector"), &names);
    let k = fresh_ident(format_ident!("NJECT_K"), &names);
    let number_param = fresh_ident(format_ident!("NJECT_N"), &names);
    let key_param = fresh_ident(format_ident!("NjectKey"), &names);
    let borrow = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_l"), &names)),
        Span::call_site(),
    );
    let short = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_out"), &names)),
        Span::call_site(),
    );
    // The borrow of the provider creating the struct, as it gives the fields (see
    // `nject::__private::ForField`).
    let outer_borrow = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_o"), &names)),
        Span::call_site(),
    );
    let inj = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_inj"), &names)),
        Span::call_site(),
    );
    let mode = fresh_ident(format_ident!("NjectMode"), &names);
    let (lifetime_params, other_params): (Vec<&GenericParam>, Vec<&GenericParam>) = generic_params
        .iter()
        .copied()
        .partition(|p| matches!(p, GenericParam::Lifetime(_)));
    let (lifetime_keys, other_keys): (Vec<_>, Vec<_>) = generic_params
        .iter()
        .zip(generic_keys)
        .partition(|(p, _)| matches!(p, GenericParam::Lifetime(_)));
    let lifetime_keys = lifetime_keys
        .into_iter()
        .map(|(_, k)| k.clone())
        .collect::<Vec<_>>();
    let other_keys = other_keys
        .into_iter()
        .map(|(_, k)| k.clone())
        .collect::<Vec<_>>();
    let slots = sources
        .iter()
        .map(|s| (s.index, format_ident!("s{}", s.index)))
        .collect::<Vec<_>>();
    let slot_defs = sources.iter().zip(&slots).map(|(s, (_, slot))| {
        let ty = &s.field.ty;
        quote! { #slot: ::core::option::Option<&#borrow #ty> }
    });
    let self_ty =
        quote! { #ident<#borrow, #outer_borrow, #(#lifetime_keys,)* #outer, #(#other_keys,)* #k> };
    let params = quote! { #borrow, #outer_borrow, #(#lifetime_params,)* #outer, #(#other_params,)* const #k: usize };
    let owner_ty = quote! { #owner<#(#generic_keys),*> };
    let slots_ty = quote! { #slots_ident<#borrow, #(#generic_keys),*> };

    // The sources, numbered from 1: the imports' modules, then the values, as in a provider: the
    // struct's own, then its fields'.
    let modules = sources
        .iter()
        .zip(&slots)
        .filter(|(s, _)| s.exports)
        .collect::<Vec<_>>();
    let values = sources
        .iter()
        .zip(&slots)
        .flat_map(|(s, (_, slot))| {
            s.values
                .iter()
                .filter(|e| !e.uses_self())
                .map(move |e| (s, slot, e))
        })
        .collect::<Vec<_>>();
    let number = |n: usize| proc_macro2::Literal::usize_unsuffixed(n + 1);
    let as_module = |ty: &Type| quote! { <#ty as ::nject::__private::AsModule<&'prov ()>> };

    let module_impls = modules.iter().enumerate().map(|(n, (s, (_, slot)))| {
        let (number, module) = (number(n), module_type(&s.field.ty));
        let as_module = as_module(module);
        // To the dependencies, for the borrow of the temporary provider: the modules' long exports
        // too (see `nject::__private::LongLeaf`). To the fields, as the module exports them (see
        // `nject::__private::ForField`).
        let provide = quote! { ::nject::__private::ModuleProvideShort<'prov, #requested, Self> };
        let provide_long = quote! { ::nject::__private::ModuleProvide<'prov, #requested, Self> };
        let iterate = quote! { ::nject::__private::IterateModuleShort<'prov, #requested, Self> };
        quote! {
            #[doc(hidden)]
            impl<'prov, #params, #requested> ::nject::__private::ProvideAtBorrow<'prov, #requested, ::nject::__private::At<#number>> for #self_ty
                where
                    #where_predicates
                    #module: ::nject::__private::AsModule<&'prov ()>,
                    #as_module::Module: #provide,
            {
                #[inline]
                fn provide_at_borrow(&'prov self) -> #requested {
                    <#as_module::Module as #provide>::module_provide_short(#as_module::as_module(self.slots.#slot.unwrap()), self)
                }
            }

            #[doc(hidden)]
            impl<'prov, #params, #requested> ::nject::__private::ProvideAt<'prov, #requested, ::nject::__private::At<#number>> for #self_ty
                where
                    #where_predicates
                    #module: ::nject::__private::AsModule<&'prov ()>,
                    #as_module::Module: #provide_long,
            {
                #[inline]
                fn provide_at(&'prov self) -> #requested {
                    <#as_module::Module as #provide_long>::module_provide(#as_module::as_module(self.slots.#slot.unwrap()), self)
                }
            }

            #[doc(hidden)]
            impl<'prov, #params, #requested> ::nject::__private::ImportAtShort<'prov, ::nject::__private::At<#number>, #requested> for #self_ty
                where
                    #where_predicates
                    #module: ::nject::__private::AsModule<&'prov ()>,
                    #as_module::Module: #iterate,
            {
                #[inline]
                fn nth_export_short(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                    <#as_module::Module as #iterate>::nth_short(#as_module::as_module(self.slots.#slot.unwrap()), self, index)
                }
            }
        }
    });
    // The struct's own values, from the temporary provider: their factory inputs too.
    let struct_value_types = struct_values
        .iter()
        .map(|value| {
            let ty = elide_to_prov(&value.ty).to_token_stream();
            let inputs = &value.factory.inputs;
            let input_fns = inputs
                .iter()
                .map(|i| borrow_fn(i.ty.to_token_stream()))
                .collect::<Vec<_>>();
            let body = &value.factory.body;
            let body = quote! {
                #(let #inputs = ::nject::__private::ProvideInputOr::<'prov, #input_fns>::provide_input_or(self);)*
                #body
            };
            (ty, body, input_fns)
        })
        .collect::<Vec<_>>();
    let value_types = struct_value_types
        .iter()
        .map(|(ty, body, inputs)| (ty.clone(), body.clone(), inputs.clone()))
        .chain(values.iter().map(|(s, slot, expr)| {
            let (ty, body) = expr.field_value(s.field, quote! { (*self.slots.#slot.unwrap()) });
            (ty, body, Vec::new())
        }))
        .collect::<Vec<_>>();
    // The index of the first field each value is given to (see `nject::__private::Values`).
    let visible_from = std::iter::repeat_n(0, struct_values.len())
        .chain(values.iter().map(|(s, _, _)| s.index + 1))
        .collect::<Vec<_>>();
    let value_impls = value_types
        .iter()
        .enumerate()
        .map(|(n, (ty, body, inputs))| {
            let number = number(modules.len() + n);
            // A long reference (ex: with a lifetime of the struct) is only given to the
            // dependencies for the borrow of the temporary provider, which `&'prov self` implies it
            // outlives: a bound for every borrow (`for<'l>`) would else require it to be `'static`.
            // The fields themselves get it as written (`ProvideAt`, see
            // `nject::__private::ForField`). The other values are given the same way to both, with
            // `ProvideAtBorrow` (see `nject::__private::AsWritten`).
            let parsed = syn::parse2::<Type>(ty.clone()).ok();
            let long = parsed.as_ref().filter(|parsed| is_long_ref(parsed));
            let (output_param, outlives, output_ty, result) = match &parsed {
                Some(parsed) if long.is_some() => {
                    shorten_shared_ref_to_borrow(parsed, body.clone(), &short)
                }
                Some(parsed) => shorten_shared_ref(parsed, body.clone(), &short),
                None => (quote! {}, quote! {}, ty.clone(), body.clone()),
            };
            let as_written = long.map(|parsed| {
                let (output_param, outlives, output_ty, result) =
                    shorten_shared_ref(parsed, body.clone(), &short);
                quote! {
                    #[doc(hidden)]
                    impl<'prov, #output_param #params> ::nject::__private::ProvideAt<'prov, #output_ty, ::nject::__private::At<#number>> for #self_ty
                        where #outlives #where_predicates #(Self: ::nject::__private::ProvideInputOr<'prov, #inputs>,)*
                    {
                        #[inline]
                        fn provide_at(&'prov self) -> #output_ty {
                            #result
                        }
                    }
                }
            });
            quote! {
                #[doc(hidden)]
                impl<'prov, #output_param #params> ::nject::__private::ProvideAtBorrow<'prov, #output_ty, ::nject::__private::At<#number>> for #self_ty
                    where #outlives #where_predicates #(Self: ::nject::__private::ProvideInputOr<'prov, #inputs>,)*
                {
                    #[inline]
                    fn provide_at_borrow(&'prov self) -> #output_ty {
                        #result
                    }
                }

                #as_written
            }
        });

    let modules_tree = fields_tree(
        &modules
            .iter()
            .enumerate()
            .map(|(n, (s, _))| {
                let (number, module) = (number(n), module_type(&s.field.ty));
                (
                    s.index,
                    quote! { ::nject::__private::ShortModuleLeaf<#module, #number> },
                )
            })
            .collect::<Vec<_>>(),
    );
    let leaf = |n: usize| {
        let (number, ty) = (
            number(modules.len() + n),
            borrow_fn(value_types[n].0.clone()),
        );
        quote! { ::nject::__private::ShortLeaf<#ty, #number> }
    };
    // The struct's own values are given to all the fields it creates.
    let struct_values_tree =
        crate::module::export_tree(&(0..struct_values.len()).map(leaf).collect::<Vec<_>>());
    let values_tree = fields_tree(
        &values
            .iter()
            .enumerate()
            .map(|(n, (s, _, _))| (s.index, leaf(struct_values.len() + n)))
            .collect::<Vec<_>>(),
    );
    // Iterated in the order of the sources: the modules' exports, then the values.
    let tree = quote! { ::nject::__private::Node<#modules_tree, ::nject::__private::Node<#struct_values_tree, #values_tree>> };
    // Selected from the values in a single const (see `nject::__private::Values`), else from the
    // modules' tree.
    let values_list = value_types
        .iter()
        .zip(&visible_from)
        .enumerate()
        .map(|(n, ((ty, _, _), visible_from))| {
            let parsed = syn::parse2::<Type>(ty.clone()).ok();
            let long = parsed.as_ref().is_some_and(is_long_ref);
            let (number, ty) = (number(modules.len() + n), borrow_fn(ty.clone()));
            let visible_from = proc_macro2::Literal::usize_unsuffixed(*visible_from);
            // A reference for the borrow (ex: given by a `#[provide]` field) names it, without
            // evaluating its type: others can hide it (ex: in a path's elided lifetime).
            let names_borrow = match parsed {
                Some(Type::Reference(r))
                    if r.lifetime.as_ref().is_some_and(|l| l.ident == "prov") =>
                {
                    quote! { true }
                }
                _ => quote! { ::nject::__private::names_borrow::<#ty, &'prov ()>() },
            };
            quote! {
                (
                    ::nject::__private::value_id::<#ty, &'prov ()>(),
                    #visible_from,
                    #number,
                    #long,
                    #names_borrow,
                )
            }
        })
        .collect::<Vec<_>>();
    let at_k = quote! { ::nject::__private::At<#k> };
    let context = quote! { ::nject::__private::Before<'prov, #at_k> };
    let selected = quote! { (#modules_tree, #slots_ty) };
    // A field selects among the sources it can get, its dependencies among all (see
    // `nject::__private::SelectFields`).
    let select_fields = |mode: &TokenStream| quote! { ::nject::__private::SelectFields<#requested, &'prov (), #context, #at_k, #mode> };
    let key = |mode: &TokenStream| {
        let select_fields = select_fields(mode);
        quote! { <#selected as #select_fields>::Key }
    };
    let (select_fields_mode, key_mode) = (select_fields(&quote! { #mode }), key(&quote! { #mode }));
    let source_or = quote! { ::nject::__private::SourceOr<'prov, #inj, #requested, #key_mode, #injector, #mode> };
    let provide_or =
        quote! { ::nject::__private::ProvideOr<'prov, #inj, #requested, #injector, #mode> };
    let for_borrow = quote! { ::nject::__private::ForBorrow };
    let for_field = quote! { ::nject::__private::ForField };
    let outer_or = |borrow: &Lifetime, mode: &TokenStream| quote! { ::nject::__private::ProvideOr<#borrow, #inj, #requested, #injector, #mode> };
    let (outer_or_borrow, outer_or_field) = (
        outer_or(&Lifetime::new("'prov", Span::call_site()), &for_borrow),
        outer_or(&outer_borrow, &for_field),
    );
    let (select_fields_borrow, key_borrow) = (select_fields(&for_borrow), key(&for_borrow));
    let self_source_or = quote! { ::nject::__private::SourceOr<'prov, 'prov, #requested, #key_borrow, Self, #for_borrow> };
    let at_number = quote! { ::nject::__private::At<#number_param> };
    let field_at = quote! { ::nject::__private::FieldAt<'prov, #requested, #at_number, <#slots_ty as ::nject::__private::AsWritten<&'prov (), #at_number>>::Found> };
    let found = |mode: &TokenStream| quote! { ::nject::__private::SourceOr<'prov, #inj, #requested, (::nject::__private::Bool<true>, #at_number), #injector, #mode> };
    let at_borrow = quote! { ::nject::__private::ProvideAtBorrow<'prov, #requested, #at_number> };
    // Without long references nor modules, a source is given the same way to the dependencies and
    // to the fields (see `nject::__private::AsWritten`).
    let as_written = !modules.is_empty()
        || value_types
            .iter()
            .any(|(ty, _, _)| syn::parse2::<Type>(ty.clone()).is_ok_and(|t| is_long_ref(&t)));
    let found_impls = match as_written {
        false => {
            let found = found(&quote! { #mode });
            quote! {
                #[doc(hidden)]
                impl<'prov, #inj, #params, #requested, #injector, #mode, const #number_param: usize> #found for #self_ty
                    where Self: #at_borrow, #where_predicates
                {
                    #[inline]
                    fn source_or(&'prov self, _: &#inj #injector) -> #requested {
                        <Self as #at_borrow>::provide_at_borrow(self)
                    }
                }
            }
        }
        true => {
            let (found_borrow, found_field) = (found(&for_borrow), found(&for_field));
            quote! {
                #[doc(hidden)]
                impl<'prov, #inj, #params, #requested, #injector, const #number_param: usize> #found_borrow for #self_ty
                    where Self: #at_borrow, #where_predicates
                {
                    #[inline]
                    fn source_or(&'prov self, _: &#inj #injector) -> #requested {
                        <Self as #at_borrow>::provide_at_borrow(self)
                    }
                }

                #[doc(hidden)]
                impl<'prov, #inj, #params, #requested, #injector, const #number_param: usize> #found_field for #self_ty
                    where
                        #slots_ty: ::nject::__private::AsWritten<&'prov (), #at_number>,
                        Self: #field_at,
                        #where_predicates
                {
                    #[inline]
                    fn source_or(&'prov self, _: &#inj #injector) -> #requested {
                        <Self as #field_at>::field_at(self)
                    }
                }
            }
        }
    };
    let iterate_tree = quote! { ::nject::__private::IterateTree<'prov, #requested, Self> };
    let iterate_all = quote! { ::nject::__private::IterateAll<'prov, #requested> };
    let doc = format!(
        "The temporary provider creating a field of `{owner}`: it gives what `{owner}` gives with attributes on it and the sources of the fields before it, else what the provider creating `{owner}` gives."
    );
    let slots_doc =
        format!("The source fields of `{owner}` created so far, for its temporary provider.");
    let slots_params = quote! { #borrow, #(#generic_params),* };

    let output = quote! {
        #[doc = #doc]
        #[doc(hidden)]
        #vis struct #ident<#params> where #where_predicates {
            outer: &#outer_borrow #outer,
            slots: &#borrow #slots_ty,
        }

        #[doc = #slots_doc]
        #[doc(hidden)]
        #vis struct #slots_ident<#slots_params> where #where_predicates {
            #(#slot_defs,)*
            owner: ::core::marker::PhantomData<fn() -> #owner_ty>,
            // A struct without source fields gives values only with its own attributes.
            borrow: ::core::marker::PhantomData<&#borrow ()>,
        }

        #[doc(hidden)]
        impl<'prov, #slots_params> ::nject::__private::Values<&'prov ()> for #slots_ty
            where #where_predicates
        {
            const VALUES: &'static [(::core::any::TypeId, usize, usize, bool, bool)] = &[#(#values_list),*];
        }

        #(#module_impls)*
        #(#value_impls)*

        #[doc(hidden)]
        impl<'prov, #params, #requested> ::nject::__private::InScope<'prov, #requested> for #self_ty
            where #outer: ::nject::__private::InScope<'prov, #requested>, #where_predicates
        {
            #[inline]
            fn scope(&'prov self) -> &'prov #requested {
                let outer: &'prov #outer = self.outer;
                <#outer as ::nject::__private::InScope<'prov, #requested>>::scope(outer)
            }
        }

        #[doc(hidden)]
        impl<#params> ::nject::__private::Creating for #self_ty where #where_predicates {
            type Field = ::nject::__private::At<#k>;
        }

        #[doc(hidden)]
        impl<'prov, #inj, #params, #requested, #injector, #mode> #provide_or for #self_ty
            where
                #selected: #select_fields_mode,
                Self: #source_or,
                #where_predicates
        {
            #[inline]
            fn provide_or(&'prov self, injector: &#inj #injector) -> #requested {
                <Self as #source_or>::source_or(self, injector)
            }
        }

        // The selected source of the fields before, else what the provider creating the struct
        // gives (see `nject::__private::SourceOr`): for the borrow of the temporary provider to a
        // dependency, as written to a field (see `nject::__private::ForField`).
        #found_impls

        #[doc(hidden)]
        impl<'prov, #inj, #params, #requested, #injector, #key_param> ::nject::__private::SourceOr<'prov, #inj, #requested, (::nject::__private::Bool<false>, #key_param), #injector, #for_borrow> for #self_ty
            where #outer: #outer_or_borrow, #where_predicates
        {
            #[inline]
            fn source_or(&'prov self, injector: &#inj #injector) -> #requested {
                let outer: &'prov #outer = self.outer;
                <#outer as #outer_or_borrow>::provide_or(outer, injector)
            }
        }

        // To a field, the provider creating the struct gives it at its own borrow.
        #[doc(hidden)]
        impl<'prov, #inj, #params, #requested, #injector, #key_param> ::nject::__private::SourceOr<'prov, #inj, #requested, (::nject::__private::Bool<false>, #key_param), #injector, #for_field> for #self_ty
            where #outer: #outer_or_field, #where_predicates
        {
            #[inline]
            fn source_or(&'prov self, injector: &#inj #injector) -> #requested {
                <#outer as #outer_or_field>::provide_or(self.outer, injector)
            }
        }

        #[doc(hidden)]
        impl<'prov, #params, #requested> ::nject::Provider<'prov, #requested> for #self_ty
            where
                #selected: #select_fields_borrow,
                Self: #self_source_or,
                #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> #requested {
                <Self as #self_source_or>::source_or(self, self)
            }
        }

        #[doc(hidden)]
        impl<'prov, #params, #requested> #iterate_all for #self_ty
            where
                #outer: #iterate_all,
                #tree: #iterate_tree,
                #where_predicates
        {
            const LEN: usize = <#outer as #iterate_all>::LEN + <#tree as #iterate_tree>::COUNT;

            #[inline]
            fn nth_all(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                let outer: &'prov #outer = self.outer;
                let len = <#outer as #iterate_all>::LEN;
                if index < len {
                    <#outer as #iterate_all>::nth_all(outer, index)
                } else {
                    <#tree as #iterate_tree>::nth(self, index - len)
                }
            }
        }

        #[doc(hidden)]
        impl<'prov, #params, #requested> ::nject::Iterable<'prov, #requested> for #self_ty
            where
                Self: ::nject::__private::IterateSome<'prov, #requested>,
                #where_predicates
        {
            type Iter
                = ::nject::Iter<'prov, Self, #requested>
            where
                Self: 'prov;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = <Self as ::nject::__private::IterateSome<'prov, #requested>>::LEN;

            #[inline]
            fn nth_value(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <Self as ::nject::__private::IterateSome<'prov, #requested>>::nth_some(self, index)
            }
        }
    };
    Partial {
        ident,
        slots_ident,
        lifetime_keys,
        other_keys,
        slots,
        output,
    }
}

impl ToTokens for SourceField<'_> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.field.to_tokens(tokens);
    }
}
