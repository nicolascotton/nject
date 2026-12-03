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
/// attrs = [...],
/// ```
///
/// `attrs` are the provider's lint attributes, for the generated impls.
struct FinalizeInput {
    exports: Vec<ExportEntry>,
    families: Vec<FamilyEntry>,
    provider_generics: TokenStream2,
    provider_type: TokenStream2,
    where_clause: TokenStream2,
    fields_prefix: TokenStream2,
    attrs: TokenStream2,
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
        input.parse::<Token![,]>()?;

        let attrs = parse_named_bracketed_tokens(input, "attrs")?;
        let _ = input.parse::<Token![,]>();

        Ok(FinalizeInput {
            attrs,
            exports,
            families,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        })
    }
}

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
    // Each item gets the provider's lint attributes.
    let attrs = &input.attrs;
    if attrs.is_empty() {
        return Ok(result.into());
    }
    let result = match syn::parse2::<syn::File>(result.clone()) {
        Ok(file) => {
            let items = file.items;
            quote! { #(#attrs #items)* }
        }
        Err(_) => result,
    };
    Ok(result.into())
}
