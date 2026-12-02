use crate::core::{collection::group_by, type_key::tokens_key};
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{
    Ident, Token, braced,
    parse::{Parse, ParseStream},
};

fn parse_named_bracketed_tokens(input: ParseStream, name: &str) -> syn::Result<TokenStream2> {
    let ident: Ident = input.parse()?;
    if ident != name {
        return Err(syn::Error::new(ident.span(), format!("expected `{name}`")));
    }

    input.parse::<Token![=]>()?;
    let content;
    syn::bracketed!(content in input);
    content.parse()
}

fn parse_named_bracketed_entries<T: Parse>(input: ParseStream, name: &str) -> syn::Result<Vec<T>> {
    let ident: Ident = input.parse()?;
    if ident != name {
        return Err(syn::Error::new(ident.span(), format!("expected `{name}`")));
    }

    input.parse::<Token![=]>()?;
    let content;
    syn::bracketed!(content in input);

    let mut entries = Vec::new();
    while !content.is_empty() {
        entries.push(content.parse()?);
    }
    Ok(entries)
}

/// A single export entry: `{ field = [...], module = [...], index = [...], key = [...] }`
///
/// The exported type is `<module as nject::Export<'prov, index, Provider>>::Ty`, resolved in the module's
/// scope. `key` is its written type (with the import's generic args), whose type name is used to
/// merge the exports of the same type (see `type_key`).
struct ExportEntry {
    field: TokenStream2,
    module: TokenStream2,
    index: TokenStream2,
    key: TokenStream2,
}

impl ExportEntry {
    fn ty(&self, provider_type: &TokenStream2) -> TokenStream2 {
        let module = &self.module;
        let index = &self.index;
        quote! { <#module as ::nject::Export<'prov, #index, #provider_type>>::Ty }
    }
}

/// A module whose field exports need `nject::ImportFamily`:
/// `{ family = ["..."], field = [...], module = [...] }`
///
/// `family` identifies the module definition, whatever its generic args.
struct FamilyEntry {
    family: TokenStream2,
    field: TokenStream2,
    module: TokenStream2,
}

/// An entry of the `exports` list.
enum Entry {
    Export(ExportEntry),
    Family(FamilyEntry),
}

impl Parse for Entry {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;
        braced!(content in input);

        if content.fork().parse::<Ident>().is_ok_and(|i| i == "family") {
            let family = parse_named_bracketed_tokens(&content, "family")?;
            content.parse::<Token![,]>()?;
            let field = parse_named_bracketed_tokens(&content, "field")?;
            content.parse::<Token![,]>()?;
            let module = parse_named_bracketed_tokens(&content, "module")?;
            let _ = content.parse::<Token![,]>();
            return Ok(Entry::Family(FamilyEntry {
                family,
                field,
                module,
            }));
        }

        let field = parse_named_bracketed_tokens(&content, "field")?;
        content.parse::<Token![,]>()?;
        let module = parse_named_bracketed_tokens(&content, "module")?;
        content.parse::<Token![,]>()?;
        let index = parse_named_bracketed_tokens(&content, "index")?;
        content.parse::<Token![,]>()?;
        let key = parse_named_bracketed_tokens(&content, "key")?;
        let _ = content.parse::<Token![,]>();

        Ok(Entry::Export(ExportEntry {
            field,
            module,
            index,
            key,
        }))
    }
}

/// The full input to `__nject_finalize_imports!`. It is called by the macro of the last imported
/// module like the macro of a module, so it starts with an empty module entry (see
/// `provider::gen_chain_start`).
///
/// ```text
/// @nject_collect
/// next = [],
/// field = [],
/// module_ty = [],
/// module_args = [],
/// exports = [
///     { field = [...], module = [...], index = [...], key = [...] }
///     { family = [...], field = [...], module = [...] }
///     ...
/// ],
/// provider_generics = [...],
/// provider_type = [...],
/// where_clause = [...],
/// fields_prefix = [...],
/// ```
struct FinalizeInput {
    exports: Vec<ExportEntry>,
    families: Vec<FamilyEntry>,
    provider_generics: TokenStream2,
    provider_type: TokenStream2,
    where_clause: TokenStream2,
    fields_prefix: TokenStream2,
}

impl Parse for FinalizeInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![@]>()?;
        let marker: Ident = input.parse()?;
        if marker != "nject_collect" {
            return Err(syn::Error::new(marker.span(), "expected `nject_collect`"));
        }
        for name in ["next", "field", "module_ty", "module_args"] {
            parse_named_bracketed_tokens(input, name)?;
            input.parse::<Token![,]>()?;
        }

        let mut exports = Vec::new();
        let mut families = Vec::new();
        for entry in parse_named_bracketed_entries(input, "exports")? {
            match entry {
                Entry::Export(e) => exports.push(e),
                Entry::Family(f) => families.push(f),
            }
        }
        input.parse::<Token![,]>()?;

        let provider_generics = parse_named_bracketed_tokens(input, "provider_generics")?;
        input.parse::<Token![,]>()?;

        let provider_type = parse_named_bracketed_tokens(input, "provider_type")?;
        input.parse::<Token![,]>()?;

        let where_clause = parse_named_bracketed_tokens(input, "where_clause")?;
        input.parse::<Token![,]>()?;

        let fields_prefix = parse_named_bracketed_tokens(input, "fields_prefix")?;
        let _ = input.parse::<Token![,]>();

        Ok(FinalizeInput {
            exports,
            families,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        })
    }
}

#[cfg_attr(feature = "type-id-iteration", allow(dead_code))]
fn gen_provider_impl(
    entry: &ExportEntry,
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let ty = entry.ty(provider_type);
    let field = &entry.field;
    let module = &entry.module;
    let index = &entry.index;
    let where_clause = with_trailing_comma(where_clause);

    // Defer the module's factory requirements to the call site. `Module: 'prov`
    // lets export types borrow the module or its generic params (e.g. `&'prov T`).
    quote! {
        impl<'prov, #provider_generics> ::nject::Provider<'prov, #ty> for #provider_type
            where #where_clause #module: 'prov + ::nject::RefInjectable<'prov, #index, #ty, #provider_type>
        {
            #[inline]
            fn provide(&'prov self) -> #ty {
                ::nject::RefInjectable::<#index, #ty, Self>::inject(&self.#fields_prefix #field, self)
            }
        }
    }
}

#[cfg_attr(feature = "type-id-iteration", allow(dead_code))]
fn gen_iter_match_arms(
    entries: &[&(usize, &ExportEntry)],
    ty: &TokenStream2,
    provider_type: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> Vec<TokenStream2> {
    let mut field_counters = std::collections::HashMap::new();

    entries
        .iter()
        .enumerate()
        .map(|(iter_index, (_, entry))| {
            let entry_field = &entry.field;
            let entry_index = &entry.index;
            let entry_ty = entry.ty(provider_type);
            // Position among the exports of the same module group (`RefIterable` index).
            let field_key = (entry_field.to_string(), entry.index.to_string());
            let sub_index = *field_counters.get(&field_key).unwrap_or(&0);
            field_counters.insert(field_key, sub_index + 1);
            let sub_index_lit =
                syn::LitInt::new(&sub_index.to_string(), proc_macro2::Span::call_site());

            // Merged exports must resolve to the same type: `into_same` is the identity, but only
            // compiles when the entry's type is the iterated type. Errors are reported at the
            // export's written type, where a type alias can fix a name collision.
            let key_span = entry
                .key
                .clone()
                .into_iter()
                .next()
                .map_or_else(proc_macro2::Span::call_site, |t| t.span());
            let value = respan(
                quote! {
                    <#entry_ty as ::nject::SameExport<#ty>>::into_same(
                        ::nject::RefIterable::<#entry_index, #entry_ty, #provider_type>::inject(&self.#fields_prefix #entry_field, self, #sub_index_lit)
                    )
                },
                proc_macro2::Span::call_site().located_at(key_span),
            );
            quote! { #iter_index => #value, }
        })
        .collect()
}

#[cfg_attr(feature = "type-id-iteration", allow(dead_code))]
fn gen_iterable_impl(
    entries: &[&(usize, &ExportEntry)],
    ty: &TokenStream2,
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let iter_match_arms_with_subindex =
        gen_iter_match_arms(entries, ty, provider_type, fields_prefix);
    let where_clause = with_trailing_comma(where_clause);
    let module_bounds = entries
        .iter()
        .map(|(_, entry)| {
            let module = &entry.module;
            let entry_index = &entry.index;
            let entry_ty = entry.ty(provider_type);
            quote! { #module: 'prov + ::nject::RefIterable<'prov, #entry_index, #entry_ty, #provider_type>, }
        })
        .collect::<Vec<_>>();

    let len = entries.len();

    // `nject::Iter` creates the values by position, with `nth_export`.
    quote! {
        impl<'prov, #provider_generics> ::nject::Iterable<'prov, #ty> for #provider_type
            where Self: 'prov, #where_clause #(#module_bounds)*
        {
            type Iter = ::nject::Iter<'prov, Self, #ty>;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = #len;

            #[inline]
            fn nth_export(&'prov self, index: usize) -> ::core::option::Option<#ty> {
                ::core::option::Option::Some(match index {
                    #(#iter_match_arms_with_subindex)*
                    _ => return ::core::option::Option::None,
                })
            }
        }
    }
}

/// The `Iterable` impl of the `type-id-iteration` feature: one impl for every type `NjectT`, rather
/// than one per group of exports with the same type name (see `nject::IterateIf`).
///
/// Each export (the `nject::Export` index `N` of a module) is compared with `NjectT` at compile
/// time (`nject::SAME`), in its own `nject::IterateAt` impl: its bound selects whether it is
/// iterated, and requires its type to be exactly `NjectT` if it is. The `Iterable` impl only
/// requires the `IterateAt` impl of each export, by number: bounds comparing types, one per export
/// on the same impl, make the compile time grow much faster with the number of exports.
#[cfg(feature = "type-id-iteration")]
fn gen_type_id_iterable_impl(
    exports: &[ExportEntry],
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let groups = export_groups(exports);
    if groups.is_empty() {
        return quote! {};
    }
    let where_clause = with_trailing_comma(where_clause);
    let impl_generics = with_trailing_comma(provider_generics);
    let numbers = (1..=groups.len())
        .map(proc_macro2::Literal::usize_unsuffixed)
        .collect::<Vec<_>>();
    let tree = export_tree(&groups, provider_type);
    let iterate_at_impls = groups.iter().zip(&numbers).map(|((entry, count), number)| {
        let ty = entry.ty(provider_type);
        let module = &entry.module;
        let index = &entry.index;
        let field = &entry.field;
        let bool_ty = quote! { ::nject::Bool<::nject::gca!(::nject::SAME::<NjectT, #ty>)> };
        let iterate_if = quote! {
            ::nject::IterateIf<'prov, #module, #index, #ty, #provider_type, NjectT>
        };
        quote! {
            impl<'prov, #impl_generics NjectT> ::nject::IterateAt<'prov, NjectT, #number> for #provider_type
                where
                    Self: 'prov,
                    #where_clause
                    #bool_ty: #iterate_if,
            {
                const COUNT: usize = ::nject::same::<NjectT, #ty>() as usize * #count;

                #[inline]
                fn nth_at(&'prov self, index: usize) -> ::core::option::Option<NjectT> {
                    <#bool_ty as #iterate_if>::nth(&self.#fields_prefix #field, self, index)
                }
            }
        }
    });
    let nth_arms = numbers.iter().map(|number| {
        quote! {
            let count = <Self as ::nject::IterateAt<'prov, NjectT, #number>>::COUNT;
            if index < count {
                return <Self as ::nject::IterateAt<'prov, NjectT, #number>>::nth_at(self, index);
            }
            index -= count;
        }
    });

    quote! {
        #(#iterate_at_impls)*

        impl<'prov, #impl_generics NjectT> ::nject::Iterable<'prov, NjectT> for #provider_type
            where
                Self: 'prov,
                #where_clause
                #(Self: ::nject::IterateAt<'prov, NjectT, #numbers>,)*
                ::nject::Bool<::nject::gca!(::nject::ANY::<NjectT, #tree>)>: ::nject::Exported<#provider_type, NjectT>,
        {
            type Iter = ::nject::Iter<'prov, Self, NjectT>;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = 0 #(+ <Self as ::nject::IterateAt<'prov, NjectT, #numbers>>::COUNT)*;

            #[inline]
            fn nth_export(&'prov self, index: usize) -> ::core::option::Option<NjectT> {
                let mut index = index;
                #(#nth_arms)*
                let _ = index;
                ::core::option::Option::None
            }
        }
    }
}

/// (entry, number of values) of each group of exports of the modules (an `nject::Export` index of
/// a module), in import order. With `type-id-iteration`, each export is its own group.
#[cfg(feature = "type-id-iteration")]
fn export_groups(exports: &[ExportEntry]) -> Vec<(&ExportEntry, usize)> {
    let mut groups: Vec<(&ExportEntry, usize)> = Vec::new();
    for entry in exports {
        let key = (entry.field.to_string(), entry.index.to_string());
        match groups
            .iter_mut()
            .find(|(e, _)| (e.field.to_string(), e.index.to_string()) == key)
        {
            Some((_, count)) => *count += 1,
            None => groups.push((entry, 1)),
        }
    }
    groups
}

/// The exports of a provider as an `nject::ExportTree`: balanced `nject::Node`s of
/// `nject::Leaf<Type, Number>`, numbered from 1 in import order. Its depth grows with the
/// logarithm of the number of exports.
#[cfg(feature = "type-id-iteration")]
fn export_tree(groups: &[(&ExportEntry, usize)], provider_type: &TokenStream2) -> TokenStream2 {
    type_tree(
        &groups
            .iter()
            .map(|(entry, _)| entry.ty(provider_type))
            .collect::<Vec<_>>(),
    )
}

/// The types as an `nject::ExportTree`: balanced `nject::Node`s of `nject::Leaf<Type, Number>`,
/// numbered from 1 in order. `types` isn't empty.
#[cfg(feature = "type-id-iteration")]
pub(crate) fn type_tree(types: &[TokenStream2]) -> TokenStream2 {
    fn tree(leaves: &[TokenStream2]) -> TokenStream2 {
        match leaves {
            [leaf] => leaf.clone(),
            _ => {
                let (left, right) = leaves.split_at(leaves.len() / 2);
                let (left, right) = (tree(left), tree(right));
                quote! { ::nject::Node<#left, #right> }
            }
        }
    }
    let leaves = types
        .iter()
        .enumerate()
        .map(|(i, ty)| {
            let number = proc_macro2::Literal::usize_unsuffixed(i + 1);
            quote! { ::nject::Leaf<#ty, #number> }
        })
        .collect::<Vec<_>>();
    tree(&leaves)
}

/// With the `type-id-iteration` feature, how a provider gets the types that none of its
/// `#[provide]`s give (`nject::ProvideAttr<'prov, Njecty, 0>`, used by its `Provider` impl for
/// every type): from the exports of its modules, or as injectables.
///
/// `nject::LAST` gives the number of the last export whose type is `Njecty` (compared at compile
/// time), or `0` if none. It selects the provider's `nject::ProvideAt` impl: the export's value,
/// only implemented for its exact type (lifetimes included), or `Njecty` as an injectable.
#[cfg(feature = "type-id-iteration")]
fn gen_type_id_provider_impl(
    exports: &[ExportEntry],
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let groups = export_groups(exports);
    let where_clause = with_trailing_comma(where_clause);
    let impl_generics = with_trailing_comma(provider_generics);
    let injectable_impl = |trait_ref: TokenStream2, method: TokenStream2| {
        quote! {
            impl<'prov, #impl_generics Njecty> #trait_ref for #provider_type
                where Njecty: ::nject::Injectable<'prov, #provider_type>, #where_clause
            {
                #[inline]
                fn #method(&'prov self) -> Njecty {
                    <Njecty as ::nject::Injectable<'prov, #provider_type>>::inject(self)
                }
            }
        }
    };
    // Without exports, nothing to compare: the impl doesn't need the `gca` features.
    if groups.is_empty() {
        return injectable_impl(
            quote! { ::nject::ProvideAttr<'prov, Njecty, 0> },
            quote! { provide_attr },
        );
    }
    let export_impls = groups.iter().enumerate().map(|(i, (entry, _))| {
        let number = proc_macro2::Literal::usize_unsuffixed(i + 1);
        let ty = entry.ty(provider_type);
        let module = &entry.module;
        let index = &entry.index;
        let field = &entry.field;
        quote! {
            impl<'prov, #impl_generics> ::nject::ProvideAt<'prov, #ty, #number> for #provider_type
                where #where_clause #module: 'prov + ::nject::RefInjectable<'prov, #index, #ty, #provider_type>
            {
                #[inline]
                fn provide_at(&'prov self) -> #ty {
                    ::nject::RefInjectable::<#index, #ty, Self>::inject(&self.#fields_prefix #field, self)
                }
            }
        }
    });
    let tree = export_tree(&groups, provider_type);
    let last = quote! { ::nject::gca!(::nject::LAST::<Njecty, #tree>) };
    let fallback = injectable_impl(
        quote! { ::nject::ProvideAt<'prov, Njecty, 0> },
        quote! { provide_at },
    );
    quote! {
        #fallback
        #(#export_impls)*

        impl<'prov, #impl_generics Njecty> ::nject::ProvideAttr<'prov, Njecty, 0> for #provider_type
            where
                Self: 'prov,
                #where_clause
                Self: ::nject::ProvideAt<'prov, Njecty, #last>,
        {
            #[inline]
            fn provide_attr(&'prov self) -> Njecty {
                <Self as ::nject::ProvideAt<'prov, Njecty, #last>>::provide_at(self)
            }
        }
    }
}

/// Sets the location of every token, keeping their name resolution (the span's hygiene).
fn respan(tokens: TokenStream2, span: proc_macro2::Span) -> TokenStream2 {
    use proc_macro2::{Group, TokenTree};
    tokens
        .into_iter()
        .map(|mut tt| {
            if let TokenTree::Group(g) = &tt {
                tt = TokenTree::Group(Group::new(g.delimiter(), respan(g.stream(), span)));
            }
            let span = tt.span().located_at(span);
            tt.set_span(span);
            tt
        })
        .collect()
}

/// Lets the field exports of each module find it in the provider (see `nject::ImportFamily`).
/// A provider can only implement it once per module: importing the module again (with other
/// generic args) is reported at the second import.
fn gen_family_impls(
    families: &[FamilyEntry],
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let mut outputs = Vec::new();
    let mut implemented = Vec::new();
    for entry in families {
        let family = entry.family.to_string();
        let module = &entry.module;
        if implemented.contains(&family) {
            outputs.push(
                syn::Error::new_spanned(
                    module,
                    "this module is already imported with other generic arguments: a provider imports it once, including in its scopes, because its field exports (`#[export]` on a field) don't use all of its generic parameters",
                )
                .to_compile_error(),
            );
            continue;
        }
        implemented.push(family);
        let field = &entry.field;
        outputs.push(quote! {
            impl<#provider_generics> ::nject::ImportFamily<
                <#module as ::nject::ModuleFamily>::Family
            > for #provider_type
                where #where_clause
            {
                type Module = #module;
                #[inline]
                fn reference(&self) -> &Self::Module {
                    &self.#fields_prefix #field
                }
            }
        });
    }
    quote! { #(#outputs)* }
}

fn with_trailing_comma(tokens: &TokenStream2) -> TokenStream2 {
    match tokens.clone().into_iter().last() {
        None => quote! {},
        Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == ',' => tokens.clone(),
        Some(_) => quote! { #tokens, },
    }
}

pub(crate) fn handle_finalize_imports(item: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<FinalizeInput>(item)?;

    let provider_generics = &input.provider_generics;
    let provider_type = &input.provider_type;
    let where_clause = &input.where_clause;
    let fields_prefix = &input.fields_prefix;

    // Merge exports of the same type name (with the import's generic args).
    let exports_with_index: Vec<(usize, &ExportEntry)> = input.exports.iter().enumerate().collect();

    let grouped = group_by(exports_with_index.iter(), |(_, e)| tokens_key(&e.key));

    let mut outputs = vec![gen_family_impls(
        &input.families,
        provider_generics,
        provider_type,
        where_clause,
        fields_prefix,
    )];

    // With `type-id-iteration`, the exports aren't grouped by name: the provider compares their
    // types (one `Provider` and one `Iterable` impl for every type).
    #[cfg(feature = "type-id-iteration")]
    {
        let _ = &grouped;
        outputs.push(gen_type_id_provider_impl(
            &input.exports,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        ));
        outputs.push(gen_type_id_iterable_impl(
            &input.exports,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        ));
    }

    #[cfg(not(feature = "type-id-iteration"))]
    for (_, entries) in &grouped {
        let (_, first_entry) = entries.first().unwrap();
        let (_, last_entry) = entries.last().unwrap();
        let ty = first_entry.ty(provider_type);

        // Generate Provider<T> impl - last field wins
        outputs.push(gen_provider_impl(
            last_entry,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        ));

        // Generate Iterable<T> for all exported types
        outputs.push(gen_iterable_impl(
            entries,
            &ty,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        ));
    }

    let result = quote! { #(#outputs)* };
    Ok(result.into())
}
