use crate::core::{
    collection::group_by,
    fresh_ident, shorten_shared_ref,
    type_key::{tokens_key, tokens_written_key},
};
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{
    Ident, Lifetime, Token, braced,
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

/// A single export entry:
/// `{ field = [...], module = [...], index = [...], key = [...], uses_import = [bool],
/// borrows = [bool] }`
///
/// The exported type is `<module as nject::Export<'prov, index, Provider>>::Ty`, resolved in the
/// module's scope. `key` is its written type (with the import's generic args), used to merge it
/// with the other sources of the same type (see `group_sources`). `uses_import` tells whether `key`
/// uses the import's type or const generic args or `Self` (the imported module type), written where
/// the module is imported.
struct ExportEntry {
    field: TokenStream2,
    module: TokenStream2,
    index: TokenStream2,
    key: TokenStream2,
    uses_import: bool,
    /// Whether the type borrows generic params of the module for the provider borrow (ex:
    /// `&'prov T`): it then requires the module to outlive the borrow (see `nject::Export`).
    borrows: bool,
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

/// A `#[provide]` of the provider: `{ index = [...], ty = [...] }`.
///
/// Its value is `<Provider as nject::ProvideAt<'prov, index, ty>>::provide_at`. `ty` is its written
/// type, used to merge it with the other sources of the same type (see `group_sources`).
struct ProvideEntry {
    index: TokenStream2,
    ty: TokenStream2,
}

impl Parse for ProvideEntry {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;
        braced!(content in input);
        let index = parse_named_bracketed_tokens(&content, "index")?;
        content.parse::<Token![,]>()?;
        let ty = parse_named_bracketed_tokens(&content, "ty")?;
        let _ = content.parse::<Token![,]>();
        Ok(ProvideEntry { index, ty })
    }
}

/// A source of a type: an export of an imported module, or a `#[provide]` of the provider.
enum Source<'a> {
    Export(&'a ExportEntry),
    Provide(&'a ProvideEntry),
}

impl Source<'_> {
    /// Its type as written (with the import's generic args).
    fn written_ty(&self) -> &TokenStream2 {
        match self {
            Source::Export(e) => &e.key,
            Source::Provide(p) => &p.ty,
        }
    }

    /// The key of its type name (see `tokens_key`).
    fn key(&self) -> String {
        tokens_key(self.written_ty())
    }

    /// The key of its written type (see `written_key`), only comparable with the sources written
    /// on the same struct.
    fn written_key(&self) -> String {
        tokens_written_key(self.written_ty())
    }

    /// Where its type is written: in the provider (`None`), whose `#[provide]`s include its
    /// scopes', or in an imported module (identified by its field). An export using what the
    /// import writes (`uses_import`) is written in both: it is alone in its place (identified by
    /// its index too).
    fn place(&self) -> Option<(String, Option<String>)> {
        match self {
            Source::Export(e) => Some((
                e.field.to_string(),
                e.uses_import.then(|| e.index.to_string()),
            )),
            Source::Provide(_) => None,
        }
    }

    /// Its type, as the provider names it.
    fn ty(&self, provider_type: &TokenStream2) -> TokenStream2 {
        match self {
            Source::Export(e) => e.ty(provider_type),
            Source::Provide(p) => p.ty.clone(),
        }
    }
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
        content.parse::<Token![,]>()?;
        let uses_import =
            syn::parse2::<syn::LitBool>(parse_named_bracketed_tokens(&content, "uses_import")?)?
                .value;
        content.parse::<Token![,]>()?;
        let borrows =
            syn::parse2::<syn::LitBool>(parse_named_bracketed_tokens(&content, "borrows")?)?.value;
        let _ = content.parse::<Token![,]>();

        Ok(Entry::Export(ExportEntry {
            field,
            module,
            index,
            key,
            uses_import,
            borrows,
        }))
    }
}

/// The full input to `__nject_finalize_imports!`. It is called by the macro of the last imported
/// module like the macro of a module, so it starts with an empty module entry (see
/// `provider::gen_chain_start`). A provider without imports calls it directly, for its
/// `#[provide]`s.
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
/// provides = [
///     { index = [...], ty = [...] }
///     ...
/// ],
/// ```
///
/// `attrs` are the provider's lint attributes, for the generated impls. `provides` are its
/// `#[provide]`s, in the order they are written.
struct FinalizeInput {
    exports: Vec<ExportEntry>,
    families: Vec<FamilyEntry>,
    provides: Vec<ProvideEntry>,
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
        input.parse::<Token![,]>()?;

        let provides = parse_named_bracketed_entries(input, "provides")?;
        let _ = input.parse::<Token![,]>();

        Ok(FinalizeInput {
            attrs,
            exports,
            families,
            provides,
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

    // Defer the module's factory requirements to the call site. `Module: 'prov` lets an export type
    // borrow the generic params of the module for the borrow (ex: `&'prov T`). Only then: a bound
    // for every borrow (`for<'p>`, ex: in generic code) would require the module to be `'static`.
    let outlives = entry.borrows.then(|| quote! { 'prov + });
    quote! {
        impl<'prov, #provider_generics> ::nject::Provider<'prov, #ty> for #provider_type
            where #where_clause #module: #outlives ::nject::RefInjectable<'prov, #index, #ty, #provider_type>
        {
            #[inline]
            fn provide(&'prov self) -> #ty {
                ::nject::RefInjectable::<#index, #ty, Self>::inject(&self.#fields_prefix #field, self)
            }
        }
    }
}

/// The `Provider` impl of a `#[provide]` that is the last source of its type. Like the
/// `#[provide]`, it gives a shared reference for any shorter lifetime (see `shorten_shared_ref`).
fn gen_provide_impl(
    entry: &ProvideEntry,
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    short: &Lifetime,
) -> TokenStream2 {
    let index = &entry.index;
    let where_clause = with_trailing_comma(where_clause);
    let (short_param, outlives, ty) = match syn::parse2::<syn::Type>(entry.ty.clone()) {
        Ok(parsed) => {
            let (short_param, outlives, ty, _) = shorten_shared_ref(&parsed, quote! {}, short);
            (short_param, outlives, ty)
        }
        Err(_) => (quote! {}, quote! {}, entry.ty.clone()),
    };
    quote! {
        impl<'prov, #short_param #provider_generics> ::nject::Provider<'prov, #ty> for #provider_type
            where #outlives Self: ::nject::ProvideAt<'prov, #index, #ty>, #where_clause
        {
            #[inline]
            fn provide(&'prov self) -> #ty {
                <Self as ::nject::ProvideAt<'prov, #index, #ty>>::provide_at(self)
            }
        }
    }
}

/// The location of the first token, where errors about a source are reported.
fn first_span(tokens: &TokenStream2) -> proc_macro2::Span {
    tokens
        .clone()
        .into_iter()
        .next()
        .map_or_else(proc_macro2::Span::call_site, |t| t.span())
}

fn gen_iter_match_arms(
    sources: &[Source],
    ty: &TokenStream2,
    provider_type: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> Vec<TokenStream2> {
    let mut field_counters = std::collections::HashMap::new();
    let has_exports = sources.iter().any(|s| matches!(s, Source::Export(_)));

    sources
        .iter()
        .enumerate()
        .map(|(iter_index, source)| {
            let entry = match source {
                Source::Export(entry) => entry,
                Source::Provide(provide) => {
                    let provide_ty = &provide.ty;
                    let index = &provide.index;
                    let value = quote! {
                        <Self as ::nject::ProvideAt<'prov, #index, #provide_ty>>::provide_at(self)
                    };
                    // Without exports, the `#[provide]`s are written the same way on the same
                    // struct (see `group_sources`): they are the same type.
                    if !has_exports {
                        return quote! { #iter_index => #value, };
                    }
                    // Merged with exports, it must be the same type, like them. The check is
                    // reported at its type, whose tokens keep their location: an error in the
                    // type itself is reported once, where it is.
                    let span = proc_macro2::Span::call_site().located_at(first_span(provide_ty));
                    let open = respan(quote! { < }, span);
                    let same = respan(quote! { as ::nject::SameExport<#ty>>::into_same }, span);
                    let mut call = proc_macro2::Group::new(proc_macro2::Delimiter::Parenthesis, value);
                    call.set_span(span);
                    return quote! { #iter_index => #open #provide_ty #same #call, };
                }
            };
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
            let key_span = first_span(&entry.key);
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

/// The `Iterable` impl of a type, over its sources in order: the exports, then the `#[provide]`s.
fn gen_iterable_impl(
    sources: &[Source],
    ty: &TokenStream2,
    provider_generics: &TokenStream2,
    provider_type: &TokenStream2,
    where_clause: &TokenStream2,
    fields_prefix: &TokenStream2,
) -> TokenStream2 {
    let iter_match_arms_with_subindex =
        gen_iter_match_arms(sources, ty, provider_type, fields_prefix);
    let where_clause = with_trailing_comma(where_clause);
    let source_bounds = sources
        .iter()
        .map(|source| match source {
            Source::Export(entry) => {
                let module = &entry.module;
                let entry_index = &entry.index;
                let entry_ty = entry.ty(provider_type);
                let outlives = entry.borrows.then(|| quote! { 'prov + });
                quote! { #module: #outlives ::nject::RefIterable<'prov, #entry_index, #entry_ty, #provider_type>, }
            }
            Source::Provide(provide) => {
                let index = &provide.index;
                let provide_ty = &provide.ty;
                quote! { Self: ::nject::ProvideAt<'prov, #index, #provide_ty>, }
            }
        })
        .collect::<Vec<_>>();

    let len = sources.len();

    // `nject::Iter` creates the values by position, with `nth_value`.
    quote! {
        impl<'prov, #provider_generics> ::nject::Iterable<'prov, #ty> for #provider_type
            where #where_clause #(#source_bounds)*
        {
            type Iter
                = ::nject::Iter<'prov, Self, #ty>
            where
                Self: 'prov;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = #len;

            #[inline]
            fn nth_value(&'prov self, index: usize) -> ::core::option::Option<#ty> {
                ::core::option::Option::Some(match index {
                    #(#iter_match_arms_with_subindex)*
                    _ => return ::core::option::Option::None,
                })
            }
        }
    }
}

/// Sets the location of an item to `span`: rustc reports errors about the item itself (ex:
/// conflicting implementations) from its first token to its last one. The other tokens keep their
/// location, for the errors inside the item.
fn locate_item(item: TokenStream2, span: proc_macro2::Span) -> TokenStream2 {
    use proc_macro2::TokenTree;
    let mut tokens = item.into_iter().collect::<Vec<_>>();
    let last = tokens.len().saturating_sub(1);
    for i in [0, last] {
        if let Some(tt) = tokens.get_mut(i) {
            let span = tt.span().located_at(span);
            match tt {
                // Only the delimiters, not the content.
                TokenTree::Group(g) => g.set_span(span),
                tt => tt.set_span(span),
            }
        }
    }
    tokens.into_iter().collect()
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

/// Merges the sources of the same type, in order. Macros can't resolve paths written in different
/// places, so sources written on different structs (modules, provider) are merged by type name,
/// with the import's generic args. When all the sources of a name are written on the same
/// struct, their paths can be compared: only those of the same written type are merged (ex: a
/// module's `db::Config` and `http::Config` are kept apart). An export using the import's generic
/// args (ex: `Vec<T>`, imported as `Module<crate::Config>`) is also written where the module is
/// imported: it is merged by name with the module's other exports (ex: `Vec<Config>`).
fn group_sources<'a>(sources: impl Iterator<Item = Source<'a>>) -> Vec<Vec<Source<'a>>> {
    group_by(sources, Source::key)
        .into_iter()
        .flat_map(|(_, sources)| {
            let place = sources[0].place();
            match sources.iter().all(|s| s.place() == place) {
                true => group_by(sources.into_iter(), Source::written_key)
                    .into_iter()
                    .map(|(_, sources)| sources)
                    .collect(),
                false => vec![sources],
            }
        })
        .collect()
}

pub(crate) fn handle_finalize_imports(item: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<FinalizeInput>(item)?;

    let provider_generics = &input.provider_generics;
    let provider_type = &input.provider_type;
    let where_clause = &input.where_clause;
    let fields_prefix = &input.fields_prefix;

    // The exports in import order, then the `#[provide]`s in the order they are written.
    let sources = input
        .exports
        .iter()
        .map(Source::Export)
        .chain(input.provides.iter().map(Source::Provide));
    let grouped = group_sources(sources);
    // A shared reference is provided for any shorter lifetime (see `shorten_shared_ref`).
    let short = {
        let provide_types = input.provides.iter().map(|p| &p.ty);
        let names = quote! { #provider_generics #provider_type #where_clause #(#provide_types)* };
        let out = fresh_ident(format_ident!("nject_out"), &names);
        Lifetime::new(&format!("'{out}"), proc_macro2::Span::call_site())
    };

    let mut outputs = vec![gen_family_impls(
        &input.families,
        provider_generics,
        provider_type,
        where_clause,
        fields_prefix,
    )];

    for sources in &grouped {
        // The iterated type: the type of the exports, as resolved in their module, if any.
        let ty = sources
            .iter()
            .find(|s| matches!(s, Source::Export(_)))
            .unwrap_or(&sources[0])
            .ty(provider_type);

        // The last source wins. Errors about the impls of the type (ex: conflicting
        // implementations, when the same type is written two ways) are reported at its type.
        let last = sources.last().unwrap();
        let span = proc_macro2::Span::call_site().located_at(first_span(last.written_ty()));
        let provider_impl = match last {
            Source::Export(export) => gen_provider_impl(
                export,
                provider_generics,
                provider_type,
                where_clause,
                fields_prefix,
            ),
            Source::Provide(provide) => gen_provide_impl(
                provide,
                provider_generics,
                provider_type,
                where_clause,
                &short,
            ),
        };
        outputs.push(locate_item(provider_impl, span));

        let iterable_impl = gen_iterable_impl(
            sources,
            &ty,
            provider_generics,
            provider_type,
            where_clause,
            fields_prefix,
        );
        outputs.push(locate_item(iterable_impl, span));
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
