//! The temporary provider creating the fields of a struct after its sources, or all its fields if
//! it gives values with its own attributes not using `self` (see `nject::__private::Before`): one
//! hidden struct per struct, holding the provider creating the struct and the slots of its source
//! fields, filled as they are created. Its const param `K` is the index of the field it creates:
//! its selection only considers the sources of the fields before it, so one type serves every
//! field.

use crate::core::{
    FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn, elide_to_prov, fresh_ident,
    is_long_ref, request_bound, request_value, shorten_shared_ref, shorten_shared_ref_to_borrow,
    written_request,
};
use crate::factory;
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

/// Whether tokens use `self`: in the temporary provider, it would be the temporary provider rather
/// than the struct, which is only complete once all its fields are created. A path in the module
/// (`self::item`) doesn't use the struct. `Self` is the struct's type instead (see `of_fields`).
fn uses_self(tokens: TokenStream) -> bool {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let is_colon =
        |i: usize| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':');
    tokens.iter().enumerate().any(|(i, tt)| match tt {
        TokenTree::Ident(ident) => ident == "self" && !(is_colon(i + 1) && is_colon(i + 2)),
        TokenTree::Group(g) => uses_self(g.stream()),
        _ => false,
    })
}

/// Whether a struct's own `#[provide]` or `#[export]` uses `self`: it is only given once the struct
/// is complete.
pub(crate) fn struct_value_uses_self(value: &TypedFactory) -> bool {
    let (ty, inputs, body) = (&value.ty, &value.factory.inputs, &value.factory.body);
    uses_self(quote! { #ty #(#inputs)* #body })
}

/// The tokens of a value given to the fields of a struct, with `Self` replaced by the struct's type
/// `owner` (usable in expressions, ex: `App::<T>`): in the temporary provider, it would be the
/// temporary provider's.
fn of_fields<T: syn::parse::Parse>(tokens: TokenStream, owner: &TokenStream) -> T {
    syn::parse2(crate::provider::replace_self(tokens, owner, None))
        .expect("replacing `Self` with a type keeps the value valid")
}

impl TypedFactory {
    /// The struct's own `#[provide]` or `#[export]`, as given to its fields (see `of_fields`).
    fn of_fields(&self, owner: &TokenStream) -> Self {
        let (ty, inputs, body) = (&self.ty, &self.factory.inputs, &self.factory.body);
        match inputs.is_empty() {
            true => of_fields(quote! { #ty, #body }, owner),
            false => of_fields(quote! { #ty, |#(#inputs),*| #body }, owner),
        }
    }
}

impl FieldFactoryExpr {
    /// Whether the value uses `self` (see `uses_self`).
    fn uses_self(&self) -> bool {
        match self {
            Self::None => false,
            Self::Type(ty) => uses_self(ty.to_token_stream()),
            Self::TypeExpr(ty, _, body) => uses_self(quote! { #ty #body }),
        }
    }

    /// The value, as given to the fields after its field (see `of_fields`).
    fn of_fields(&self, owner: &TokenStream) -> Self {
        match self {
            Self::None => Self::None,
            Self::Type(ty) => of_fields(quote! { #ty }, owner),
            Self::TypeExpr(ty, input, body) => of_fields(quote! { #ty, |#input| #body }, owner),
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

/// A balanced tree of the sources, in the order of their fields (at the given indexes): each
/// subtree in a `Fields`, with the indexes of its first and last fields (see
/// `nject::__private::Fields`).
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
    // Errors about a missing dependency name it: it tells which provider misses it.
    let ident = format_ident!("__NjectEarlierFieldsOf{}", owner);
    let slots_ident = format_ident!("__NjectSlots{}", owner);
    // The values given to the fields, where `Self` is the struct (see `of_fields`).
    let owner_expr = match generic_keys.is_empty() {
        true => quote! { #owner },
        false => quote! { #owner::<#(#generic_keys),*> },
    };
    let struct_values = struct_values
        .iter()
        .map(|v| v.of_fields(&owner_expr))
        .collect::<Vec<_>>();
    let field_values = sources
        .iter()
        .map(|s| {
            s.values
                .iter()
                .filter(|e| !e.uses_self())
                .map(|e| e.of_fields(&owner_expr))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    // The struct's values with their inputs and bodies, which the impls declaring these names hold.
    let struct_values_tokens = struct_values.iter().map(|v| {
        let (ty, inputs, body) = (&v.ty, &v.factory.inputs, &v.factory.body);
        quote! { #ty #(#inputs)* #body }
    });
    let names = quote! { #owner #(#generic_params)* #where_predicates #(#sources)* #(#struct_values_tokens)* };
    let outer = fresh_ident(format_ident!("NjectOuter"), &names);
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    let k = fresh_ident(format_ident!("NJECT_K"), &names);
    let borrow = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_l"), &names)),
        Span::call_site(),
    );
    let short = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_out"), &names)),
        Span::call_site(),
    );
    // The borrow of the provider creating the struct, at which it gives a request as written (see
    // `nject::__private::Request::FIXED`).
    let outer_borrow = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_o"), &names)),
        Span::call_site(),
    );
    let request = fresh_ident(format_ident!("NjectRequest"), &names);
    let key = fresh_ident(format_ident!("NjectKey"), &names);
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
        .zip(&field_values)
        .flat_map(|((s, (_, slot)), values)| values.iter().map(move |e| (s, slot, e)))
        .collect::<Vec<_>>();
    let number = |n: usize| proc_macro2::Literal::usize_unsuffixed(n + 1);
    let as_module = |ty: &Type| quote! { <#ty as ::nject::__private::AsModule<&'prov ()>> };

    let module_impls = modules.iter().enumerate().map(|(n, (s, (_, slot)))| {
        let (number, module) = (number(n), module_type(&s.field.ty));
        let as_module = as_module(module);
        // To the dependencies, for the borrow of the temporary provider: the modules' long exports
        // too (see `nject::__private::LongLeaf`). To a request as written, as the module exports
        // them (see `nject::__private::Written`). Not their `#[lazy]` exports: the module is a
        // local, about to be moved (see `nject::__private::ModuleProvideEager`).
        let provide = quote! { ::nject::__private::ModuleProvideEagerShort<'prov, #requested, Self, ::nject::__private::Number<#number>> };
        let provide_long = quote! { ::nject::__private::ModuleProvideEager<'prov, #requested, Self, ::nject::__private::Number<#number>> };
        let eager = quote!(::nject::__private::EagerValues<'prov, #requested, Self, ::nject::__private::Number<#number>>);
        quote! {
            impl<'prov, #params, #requested> ::nject::__private::EagerVia<'prov, #requested, Self, #number> for #self_ty
                where #where_predicates #module: ::nject::__private::AsModule<&'prov ()>, #as_module::Module: #eager {
                const COUNT: usize = <#as_module::Module as #eager>::COUNT;
                #[inline]
                fn eager_via(&'prov self, requester: &'prov Self, index: usize) -> ::core::option::Option<#requested> {
                    <#as_module::Module as #eager>::nth_eager(#as_module::as_module(self.slots.#slot.unwrap()), requester, index)
                }
            }

            impl<#params, #requested> ::nject::__private::Mounted<::nject::__private::Number<#number>, #requested> for #self_ty
                where #where_predicates #module: ::nject::__private::AsModule<#requested, Module = #requested>
            {
                #[inline(always)]
                fn mounted(&self) -> &#requested {
                    <#module as ::nject::__private::AsModule<#requested>>::as_module(self.slots.#slot.unwrap())
                }
            }

            #[doc(hidden)]
            impl<'prov, #params, #requested> ::nject::__private::ProvideAtBorrow<'prov, #requested, ::nject::__private::At<#number>> for #self_ty
                where
                    #where_predicates
                    #module: ::nject::__private::AsModule<&'prov ()>,
                    #as_module::Module: #provide,
            {
                #[inline]
                fn provide_at_borrow(&'prov self) -> #requested {
                    <#as_module::Module as #provide>::module_provide_eager_short(#as_module::as_module(self.slots.#slot.unwrap()), self)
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
                    <#as_module::Module as #provide_long>::module_provide_eager(#as_module::as_module(self.slots.#slot.unwrap()), self)
                }
            }
        }
    });
    // The struct's own values, from the temporary provider: their factory inputs too. An input
    // asking for the type of its value gets the source before it (see
    // `nject::__private::Previous`).
    let struct_value_types = struct_values
        .iter()
        .enumerate()
        .map(|(n, value)| {
            let ty = elide_to_prov(&value.ty).to_token_stream();
            let (own, number) = (borrow_fn(ty.clone()), number(modules.len() + n));
            let inputs = &value.factory.inputs;
            let mut bounds = RequestBounds::new(&names);
            let mut collections = TokenStream::new();
            let bindings = inputs.iter().map(factory::binding);
            let values = inputs
                .iter()
                .map(|i| {
                    if let Some(f) = factory::all(i) {
                        let item = factory::item(&f, &quote!('prov));
                        let key = quote!(<#own as ::nject::__private::LeafIs<#item, &'prov ()>>::Found);
                        let collection = quote!(::nject::__private::Collection<'prov, #item, Self, Self, ::nject::__private::Number<#number>>);
                        collections.extend(quote!(#key: #collection,));
                        return quote!(<#key as #collection>::collection(self, self));
                    }
                    let request = written_request(i.ty.to_token_stream());
                    let request = quote! { ::nject::__private::Previous<#request, #own, ::nject::__private::Number<#number>> };
                    bounds.add(&quote!(Self), &request, &quote!('prov));
                    request_value(&request, &quote!(self), &quote!(Self))
                })
                .collect::<Vec<_>>();
            let body = &value.factory.body;
            let body = quote! {
                #(let #bindings = #values;)*
                #body
            };
            let predicates = bounds.predicates();
            (ty, body, (bounds.params(), quote!(#predicates #collections)))
        })
        .collect::<Vec<_>>();
    let value_types = struct_value_types
        .iter()
        .map(|(ty, body, inputs)| (ty.clone(), body.clone(), inputs.clone()))
        .chain(values.iter().map(|(s, slot, expr)| {
            let (ty, body) = expr.field_value(s.field, quote! { (*self.slots.#slot.unwrap()) });
            (ty, body, (TokenStream::new(), TokenStream::new()))
        }))
        .collect::<Vec<_>>();
    // The index of the first field each value is given to (see `nject::__private::Values`).
    let visible_from = std::iter::repeat_n(0, struct_values.len())
        .chain(values.iter().map(|(s, _, _)| s.index + 1))
        .collect::<Vec<_>>();
    let value_impls = value_types
        .iter()
        .enumerate()
        .map(|(n, (ty, body, (key_params, inputs)))| {
            let number = number(modules.len() + n);
            // A long reference (ex: with a lifetime of the struct) is only given to the
            // dependencies for the borrow of the temporary provider, which `&'prov self` implies it
            // outlives: a bound for every borrow (`for<'l>`) would else require it to be `'static`.
            // A request as written gets it as written (`ProvideAt`, see
            // `nject::__private::Written`). The other values are given the same way to both, with
            // `ProvideAtBorrow` (see `nject::__private::select_fields`).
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
                    impl<'prov, #output_param #params, #key_params> ::nject::__private::ProvideAt<'prov, #output_ty, ::nject::__private::At<#number>> for #self_ty
                        where #outlives #where_predicates #inputs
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
                impl<'prov, #output_param #params, #key_params> ::nject::__private::ProvideAtBorrow<'prov, #output_ty, ::nject::__private::At<#number>> for #self_ty
                    where #outlives #where_predicates #inputs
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
    let field_key = quote! { ::nject::__private::FieldKeyFrom<#request, &'prov (), #at_k> };
    let forward = quote! { ::nject::__private::Forward<#request> };
    let outer_key_of = quote! { ::nject::__private::KeyOf<#forward, &'prov ()> };
    let outer_key = quote! { <#outer as #outer_key_of>::K };
    let dep = quote! { ::nject::__private::Dep<#requested> };
    let position = fresh_ident(format_ident!("NJECT_POSITION"), &names);
    let import_leaves = modules.iter().enumerate().map(|(i, (s, _))| {
        let n = number(i);
        let from = s.index + 1;
        quote!(::nject::__private::Staged<::nject::__private::EagerImport<#n>, #n, #from, #k>)
    });
    let value_leaves = value_types.iter().zip(&visible_from).enumerate().map(|(i, ((ty, ..), from))| {
        let n = number(modules.len() + i);
        let ty = borrow_fn(ty.clone());
        quote!(::nject::__private::Staged<::nject::__private::FieldValue<#ty,#n>, #n, #from, #k>)
    });
    let tree = crate::module::export_tree(&import_leaves.chain(value_leaves).collect::<Vec<_>>());
    let prefix = quote!(::nject::__private::Prefix<#tree, #position>);
    let iterate = quote!(::nject::__private::IterateTree<'prov, #requested, Self>);
    // Select before the caller, not before the end of the provider. Only the selected
    // layer should need to satisfy the collection's factory bounds.
    let preceding = quote!(::nject::__private::Preceding<#requested, #position>);
    let source_key = quote!(::nject::__private::KeyOf<#preceding, &'prov ()>);
    let stage = quote!(::nject::__private::StageValues<'prov, #requested, Self, #outer, #prefix>);
    let complete = quote!(::nject::__private::Earlier<'prov, #requested, ::nject::__private::Number<{usize::MAX}>>);
    let provide_bound = request_bound(&quote! { Self }, &dep, &quote! { 'prov });
    let provide_value = request_value(&dep, &quote! { self }, &quote! { Self });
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

        impl<'prov, #params, #requested, const #position: usize> ::nject::__private::Earlier<'prov, #requested, ::nject::__private::Number<#position>, true> for #self_ty
            where #prefix: #iterate, #where_predicates {
            const COUNT: usize = <#prefix as #iterate>::COUNT;
            #[inline]
            fn earlier(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <#prefix as #iterate>::nth(self, index)
            }
        }
        impl<'prov, #params, #requested, const #position: usize> ::nject::__private::Earlier<'prov, #requested, ::nject::__private::Number<#position>> for #self_ty
            where Self: #source_key, <Self as #source_key>::K: #stage, #where_predicates {
            const COUNT: usize = <<Self as #source_key>::K as #stage>::COUNT;
            #[inline]
            fn earlier(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <<Self as #source_key>::K as #stage>::nth(self, self.outer, index)
            }
        }
        #[doc(hidden)]
        impl<'prov, #params, #requested> ::nject::Iterable<'prov, #requested> for #self_ty
            where Self: #complete, #where_predicates {
            type Iter = ::nject::Iter<'prov, Self, #requested> where Self: 'prov;
            const LEN: usize = <Self as #complete>::COUNT;
            #[inline]
            fn iter(&'prov self) -> Self::Iter { ::nject::Iter::new(self) }
            #[inline]
            fn nth_value(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <Self as #complete>::earlier(self, index)
            }
        }
        #(#module_impls)*
        #(#value_impls)*

        impl<#params> ::nject::__private::Phase for #self_ty where #where_predicates {
            type Ready = ::nject::__private::Bool<false>;
        }
        impl<#params,#requested> ::nject::__private::Take<#requested> for #self_ty where #where_predicates {}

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

        // The selection among the struct's values and the sources of the fields before (see
        // `nject::__private::FieldSources`): the slots stand for them.
        #[doc(hidden)]
        impl<'prov, #borrow, #(#generic_params,)* #request, const #k: usize> ::nject::__private::FieldSources<#request, &'prov (), #at_k> for #slots_ty
            where
                #request: ::nject::__private::Request<&'prov ()>,
                <#request as ::nject::__private::Request<&'prov ()>>::Bound: ::nject::__private::SelectFieldsBounded<#request, &'prov (), #context, #modules_tree, Self, #at_k>,
                #where_predicates
        {
            const SELECTION: ::nject::__private::Selection = <<#request as ::nject::__private::Request<&'prov ()>>::Bound as ::nject::__private::SelectFieldsBounded<#request, &'prov (), #context, #modules_tree, Self, #at_k>>::SELECTION;
        }

        // The key of a request (see `nject::__private::KeyOf`): its own source, else what the
        // provider creating the struct gives (see `nject::__private::Merge`).
        #[doc(hidden)]
        impl<'prov, #params, #request> ::nject::__private::KeyOf<#request, &'prov ()> for #self_ty
            where
                #slots_ty: #field_key,
                #outer: ::nject::__private::KeyOf<#forward, &'prov ()>,
                <#slots_ty as #field_key>::K: ::nject::__private::Merge<#outer_key>,
                #where_predicates
        {
            type K = <<#slots_ty as #field_key>::K as ::nject::__private::Merge<#outer_key>>::K;
        }

        // What it does without a source of its own (see `nject::__private::Partial`).
        #[doc(hidden)]
        impl<#params> ::nject::__private::Partial<#outer_borrow> for #self_ty where #where_predicates {
            type Outer = #outer;

            #[inline(always)]
            fn forward<'prov, #requested, #request, #key>(&'prov self) -> #requested
            where
                #requested: ::nject::__private::Resolve<'prov, #outer, #request, #key>,
            {
                // Its type implies that the provider creating the struct outlives its borrow.
                let outer: &'prov #outer = self.outer;
                <#requested as ::nject::__private::Resolve<'prov, #outer, #request, #key>>::resolve(outer)
            }

            #[inline(always)]
            fn outer(&self) -> &#outer_borrow #outer {
                self.outer
            }
        }

        #[doc(hidden)]
        impl<'prov, #params, #requested> ::nject::Provider<'prov, #requested> for #self_ty
            where
                #provide_bound
                #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> #requested {
                #provide_value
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
