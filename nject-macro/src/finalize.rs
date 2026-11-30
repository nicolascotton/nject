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

impl Parse for ExportEntry {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;
        braced!(content in input);

        let field = parse_named_bracketed_tokens(&content, "field")?;
        content.parse::<Token![,]>()?;
        let module = parse_named_bracketed_tokens(&content, "module")?;
        content.parse::<Token![,]>()?;
        let index = parse_named_bracketed_tokens(&content, "index")?;
        content.parse::<Token![,]>()?;
        let key = parse_named_bracketed_tokens(&content, "key")?;
        let _ = content.parse::<Token![,]>();

        Ok(ExportEntry {
            field,
            module,
            index,
            key,
        })
    }
}

/// The full input to `__nject_finalize_imports!`.
///
/// ```text
/// exports = [
///     { field = [...], module = [...], index = [...], key = [...] }
///     ...
/// ],
/// provider_generics = [...],
/// provider_type = [...],
/// where_clause = [...],
/// fields_prefix = [...],
/// ```
struct FinalizeInput {
    exports: Vec<ExportEntry>,
    provider_generics: TokenStream2,
    provider_type: TokenStream2,
    where_clause: TokenStream2,
    fields_prefix: TokenStream2,
}

impl Parse for FinalizeInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let exports = parse_named_bracketed_entries(input, "exports")?;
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
    let where_clause = with_trailing_comma(where_clause);

    // Bounding on the module impl defers its requirements (e.g. `'prov: 'module_lifetime`)
    // to the call site instead of requiring them for every `'prov`. `Module: 'prov` lets
    // export types borrow the module or its generic params (e.g. `&'prov T`).
    quote! {
        impl<'prov, #provider_generics> ::nject::Provider<'prov, #ty> for #provider_type
            where #where_clause #module: 'prov + ::nject::RefInjectable<'prov, #ty, #provider_type>
        {
            #[inline]
            fn provide(&'prov self) -> #ty {
                ::nject::RefInjectable::<#ty, Self>::inject(&self.#fields_prefix #field, self)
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
                        ::nject::RefIterable::<#entry_ty, #provider_type>::inject(&self.provider.#fields_prefix #entry_field, self.provider, #sub_index_lit)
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
            let entry_ty = entry.ty(provider_type);
            quote! { #module: 'prov + ::nject::RefIterable<'prov, #entry_ty, #provider_type>, }
        })
        .collect::<Vec<_>>();

    quote! {
        impl<'prov, #provider_generics> ::nject::Iterable<'prov, #ty> for #provider_type
            where #where_clause #(#module_bounds)*
        {
            #[inline]
            fn iter(&'prov self) -> impl ::core::iter::Iterator<Item = #ty> {
                struct NjectIterator<'prov, #provider_generics> {
                    provider: &'prov #provider_type,
                    index: usize,
                }
                impl<'prov, #provider_generics> ::core::iter::Iterator for NjectIterator<'prov, #provider_generics>
                    where #where_clause #(#module_bounds)*
                {
                    type Item = #ty;

                    #[inline]
                    fn next(&mut self) -> ::core::option::Option<Self::Item> {
                        let result = match self.index {
                            #(#iter_match_arms_with_subindex)*
                            _ => {
                                return ::core::option::Option::None;
                            }
                        };
                        self.index += 1;
                        ::core::option::Option::Some(result)
                    }
                }
                NjectIterator {
                    provider: self,
                    index: 0,
                }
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

fn with_trailing_comma(tokens: &TokenStream2) -> TokenStream2 {
    match tokens.clone().into_iter().last() {
        None => quote! {},
        Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == ',' => tokens.clone(),
        Some(_) => quote! { #tokens, },
    }
}

pub(crate) fn handle_finalize_imports(item: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<FinalizeInput>(item)?;

    if input.exports.is_empty() {
        return Ok(TokenStream::new());
    }

    let provider_generics = &input.provider_generics;
    let provider_type = &input.provider_type;
    let where_clause = &input.where_clause;
    let fields_prefix = &input.fields_prefix;

    // Merge exports of the same type name (with the import's generic args).
    let exports_with_index: Vec<(usize, &ExportEntry)> = input.exports.iter().enumerate().collect();

    let grouped = group_by(exports_with_index.iter(), |(_, e)| tokens_key(&e.key));

    let mut outputs = Vec::new();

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
