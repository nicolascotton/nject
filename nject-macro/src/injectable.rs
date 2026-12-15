use crate::core::{
    DeriveInput, Factory, FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn, error,
    field_request, fresh_ident, inject_with_assembly, input_request, names_lifetime,
    rename_lifetime, request_value, uses_params, with_lint_attrs, written_request,
};
use crate::partial::{PartialInput, SourceField, gen_partial, struct_value_uses_self};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::spanned::Spanned;
use syn::{Field, GenericParam, Ident, Lifetime, PatType};

pub(crate) fn handle_injectable(input: &DeriveInput) -> syn::Result<TokenStream> {
    input.ensure_struct(
        "injectable",
        Some("to inject an enum, use `#[inject(...)]` with the value to inject"),
    )?;
    let ident = &input.ident;
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &input.to_token_stream());
    let fields = input.fields().iter().collect::<Vec<_>>();
    let keys = input.field_idents();
    let attributes = fields
        .iter()
        .map(|f| {
            // A provider's or a module's `#[lazy]` field starts empty: its value is created on
            // first use, by the complete struct.
            if crate::lazy::is_lazy(f) {
                return Ok(Some(crate::lazy::uninit()));
            }
            let mut last = None;
            for attr in f.attrs.iter().filter(|a| a.path().is_ident("inject")) {
                let parsed = attr.parse_args::<Factory>().map_err(|e| {
                    error::combine(
                        syn::Error::new(attr.span(), "Unable to parse inject attribute"),
                        e,
                    )
                })?;
                parsed.reject_previous()?;
                last = Some(parsed);
            }
            Ok(last)
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let lifetime_keys = input.lifetime_keys();
    let prov_lifetimes = match lifetime_keys.is_empty() {
        false => quote! { 'prov: #(#lifetime_keys)+*, },
        true => quote! {},
    };
    let where_predicates = input.where_predicates();

    // The fields after a source get its sources (see `crate::partial`). A type with lifetimes that
    // no source gives is created by the provider creating the struct (see
    // `nject::__private::Merge`).
    let sources = source_fields(&fields);
    // All the fields get the struct's own `#[provide]`s and `#[export]`s not using `self`.
    let struct_values = struct_values(input);
    let struct_values = struct_values
        .iter()
        .filter(|v| !struct_value_uses_self(v))
        .collect::<Vec<_>>();
    let layered = attributes
        .iter()
        .enumerate()
        .map(|(i, attr)| {
            let after_source =
                !struct_values.is_empty() || sources.first().is_some_and(|s| i > s.index);
            let needs_provider = attr.as_ref().is_none_or(|a| !a.inputs.is_empty());
            after_source && needs_provider
        })
        .collect::<Vec<_>>();
    let partial = layered.contains(&true).then(|| {
        gen_partial(PartialInput {
            owner: ident,
            vis: &input.vis,
            generic_params: &generic_params,
            generic_keys: &generic_keys,
            where_predicates: &where_predicates,
            sources: &sources,
            struct_values: &struct_values,
        })
    });

    let names = input.to_token_stream();
    let borrow = Lifetime::new(
        &format!("'{}", fresh_ident(format_ident!("nject_l"), &names)),
        Span::call_site(),
    );
    // The fields are requested as they are written, the factory inputs as functions of the borrow
    // (see `field_request` and `input_request`): from the provider, or for every borrow of the
    // temporary provider.
    let provider_ty = provider_param.to_token_stream();
    let (prov, provider) = (quote! { 'prov }, quote! { provider });
    let mut bounds = RequestBounds::new(&names);
    let mut field_keys = vec![None; fields.len()];
    for (i, (field, attr)) in fields.iter().zip(&attributes).enumerate() {
        let collections = attr
            .iter()
            .flat_map(|a| &a.inputs)
            .filter_map(crate::factory::all);
        match (&partial, layered[i]) {
            (Some(partial), true) => {
                let partial_ty = partial.ty(&borrow.to_token_stream(), &prov, &provider_ty, i);
                for f in collections {
                    if crate::factory::borrows_outer(&f, &generic_params) {
                        bounds.iterate(&provider_ty, &f, &prov);
                    } else {
                        bounds.iterate_higher_ranked(&partial_ty, &f, &borrow);
                    }
                }
                // The field itself doesn't name the borrow of the temporary provider: it is given
                // as written, and so are its factory inputs not naming it (see
                // `nject::__private::Written`).
                let requests = match attr {
                    None => vec![written_request(field.ty.to_token_stream())],
                    Some(attr) => attr
                        .inputs
                        .iter()
                        .filter(|i| crate::factory::all(i).is_none())
                        .map(|input| written_request(input.ty.to_token_stream()))
                        .collect(),
                };
                for request in &requests {
                    field_keys[i] = Some(bounds.add_higher_ranked(&partial_ty, request, &borrow));
                }
            }
            _ => {
                for f in collections {
                    bounds.iterate(&provider_ty, &f, &prov);
                }
                let requests = match attr {
                    None => vec![field_request(field.ty.to_token_stream())],
                    Some(attr) => attr
                        .inputs
                        .iter()
                        .filter(|i| crate::factory::all(i).is_none())
                        .map(|input| input_request(input.ty.to_token_stream()))
                        .collect(),
                };
                for request in &requests {
                    field_keys[i] = Some(bounds.add(&provider_ty, request, &prov));
                }
            }
        }
    }
    let (key_params, bounds) = (bounds.params(), bounds.predicates());

    // The type of the provider creating the field at `i`: the temporary provider, if `layered`.
    let field_provider_ty = |i: usize, layered: bool| match (&partial, layered) {
        (Some(partial), true) => partial.ty(&quote! { '_ }, &quote! { '_ }, &provider_ty, i),
        _ => provider_ty.clone(),
    };
    let value = |i: usize, layered: bool| {
        let provider_ty = field_provider_ty(i, layered);
        match (&attributes[i], layered) {
            (Some(attr), layered) => factory_body(&generic_params, attr, layered, &provider_ty),
            (None, false) => {
                let request = field_request(fields[i].ty.to_token_stream());
                request_value(&request, &provider, &provider_ty)
            }
            (None, true) => {
                let request = written_request(fields[i].ty.to_token_stream());
                request_value(&request, &provider, &provider_ty)
            }
        }
    };
    let creation_output = match &partial {
        // Without a temporary provider, the fields are created in the struct expression.
        None => {
            let values = (0..fields.len()).map(|i| value(i, false));
            construct(ident, &keys, fields.is_empty(), values)
        }
        // With one, each field is created in a local, so that the fields after it can borrow it
        // from the slots, until the last field created by the temporary provider.
        Some(partial) => {
            let local = |i: usize| Ident::new(&format!("__nject_field_{i}"), Span::mixed_site());
            let last_layered = layered.iter().rposition(|l| *l).unwrap_or_default();
            let slots = partial.slots();
            let lets = (0..fields.len()).map(|i| {
                let (name, value) = (local(i), value(i, layered[i]));
                let fill = (i < last_layered).then(|| partial.fill(i, &name));
                match layered[i] {
                    false => quote! { let #name = #value; #fill },
                    true => {
                        let outer = quote! { provider };
                        let partial = partial.value(&provider_param.to_token_stream(), &outer, i);
                        quote! {
                            let #name = {
                                let provider = &#partial;
                                #value
                            };
                            #fill
                        }
                    }
                }
            });
            let construct = construct(
                ident,
                &keys,
                fields.is_empty(),
                (0..fields.len()).map(local),
            );
            quote! {
                #slots
                #(#lets)*
                #construct
            }
        }
    };
    let partial_output = partial.as_ref().map(|p| &p.output);
    // Preflight every import before taking any. In particular, keep an explicit factory
    // selected by either the outer provider or the struct's own temporary provider.
    let is_import = |i: usize| {
        attributes[i].is_none()
            && crate::nested::is_import(fields[i])
            && !matches!(fields[i].ty, syn::Type::Reference(_))
    };
    // A factory without inputs (including a `#[lazy]` field's empty cache) never reads the
    // provider, so it can't observe a module that was moved out of the list. A field with
    // inputs borrows the list for `'prov`, which rules out moving modules out of it.
    let needs_no_provider = |i: usize| attributes[i].as_ref().is_some_and(|f| f.inputs.is_empty());
    let can_assemble = (0..fields.len()).any(is_import)
        && (0..fields.len()).all(|i| is_import(i) || needs_no_provider(i));
    let mut take_bounds = TokenStream::new();
    let assembly = can_assemble.then(|| {
        let (types, keys_of_imports): (Vec<_>, Vec<_>) = (0..fields.len())
            .filter(|&i| is_import(i))
            .map(|i| (&fields[i].ty, field_keys[i].as_ref().expect("an import has a request key")))
            .unzip();
        take_bounds = quote! {
            #(#provider_ty: ::nject::__private::Take<#types>, #keys_of_imports: ::nject::__private::OuterKey,)*
        };
        // Create the other fields while every listed module is still in place, then move.
        let local = |i: usize| Ident::new(&format!("__nject_field_{i}"), Span::mixed_site());
        let others = (0..fields.len()).filter(|&i| !is_import(i)).map(|i| {
            let (name, value) = (local(i), value(i, false));
            quote!(let #name = #value;)
        });
        let values = fields.iter().enumerate().map(|(i, field)| {
            if !is_import(i) {
                return local(i).to_token_stream();
            }
            let ty = &field.ty;
            quote!(<#provider_ty as ::nject::__private::Take<#ty>>::take(provider)?)
        });
        let value = construct(ident, &keys, false, values);
        quote! {
            #[inline(always)]
            fn assemble(provider: &mut #provider_ty) -> ::core::option::Option<Self> {
                if !const { ::nject::__private::can_assemble([
                    #(::nject::__private::import::<#types, #provider_ty, #keys_of_imports>(),)*
                ]) } {
                    return ::core::option::Option::None;
                }
                #(#others)*
                ::core::option::Option::Some(#value)
            }
        }
    });
    let inject_impl = inject_with_assembly(
        &names,
        quote! { 'prov, #(#generic_params,)* #key_params #provider_param },
        &provider_ty,
        &quote! { #ident<#(#generic_keys),*> },
        quote! { #prov_lifetimes #bounds #take_bounds #where_predicates },
        creation_output,
        quote!(#assembly),
    );
    // A named constructor lifetime is tied to the creating provider even when
    // all of the expressions happen to return static data.
    let standalone = (lifetime_keys.is_empty() && attributes.iter().all(|attr| attr.as_ref().is_some_and(|f| f.inputs.is_empty()))).then(|| quote! {
        impl<#(#generic_params),*> ::nject::__private::Standalone for #ident<#(#generic_keys),*> where #where_predicates {}
    });
    let impl_output = quote! {
        #partial_output
        #standalone
        #inject_impl
    };
    Ok(with_lint_attrs(input, impl_output))
}

/// The struct expression: a tuple struct when its fields have no name.
fn construct(
    ident: &Ident,
    keys: &[&Ident],
    empty: bool,
    values: impl Iterator<Item = impl ToTokens>,
) -> TokenStream {
    match keys.is_empty() && !empty {
        true => quote! { #ident(#(#values),*) },
        false => quote! { #ident { #(#keys: #values),* } },
    }
}

/// The `#[provide]`s of a provider and the `#[export]`s of a module, on the struct: packed in a
/// bundle by `#[provider]` and `#[module]`, or on the struct (ex: through `cfg_attr`). They are
/// validated by `#[provider]` and `#[module]`: an invalid one is skipped, rather than reported
/// twice.
fn struct_values(input: &DeriveInput) -> Vec<TypedFactory> {
    let attrs = input.attrs.iter().flat_map(|a| {
        let bundled = ["__nject_sources", "__nject_exports"]
            .iter()
            .any(|bundle| a.path().is_ident(bundle));
        match bundled {
            true => a
                .parse_args_with(syn::Attribute::parse_outer)
                .unwrap_or_default(),
            false => vec![a.clone()],
        }
    });
    attrs
        .filter(|a| a.path().is_ident("provide") || a.path().is_ident("export"))
        .filter_map(|a| a.parse_args::<TypedFactory>().ok())
        .collect()
}

/// The fields giving sources: a provider's `#[import]` and `#[provide]` fields, and a module's
/// `#[export]` fields. Their attributes are validated by `#[provider]` and `#[module]`: an invalid
/// one is skipped, rather than reported twice.
fn source_fields<'a>(fields: &[&'a Field]) -> Vec<SourceField<'a>> {
    fields
        .iter()
        .enumerate()
        .filter_map(|(index, field)| {
            let attrs = |name| field.attrs.iter().filter(move |a| a.path().is_ident(name));
            let exports = attrs("import").next().is_some();
            let values = attrs("provide")
                .chain(attrs("export"))
                // A bare export on an import forwards its exports, not a reference to the module.
                .filter(|a| {
                    !(exports
                        && a.path().is_ident("export")
                        && matches!(a.meta, syn::Meta::Path(_)))
                })
                .filter_map(|a| match &a.meta {
                    syn::Meta::Path(_) => Some(FieldFactoryExpr::None),
                    _ => a.parse_args::<FieldFactoryExpr>().ok(),
                })
                .collect::<Vec<_>>();
            (exports || !values.is_empty()).then_some(SourceField {
                index,
                field,
                exports,
                values,
            })
        })
        .collect()
}

/// The value of an injectable's factory (`provider` is the provider, or the `temporary` provider of
/// a struct's field, see `crate::partial`): its inputs, in order, then its body. An input using the
/// generic params of the injectable is passed to a closure higher-ranked over the provider borrow
/// (see `nject::__private::with_input`): bound in the body, its type would need them to outlive
/// `'prov`. So its value can't outlive the factory, unless its type names a lifetime of the
/// injectable rather than the borrow (ex: `&'a Wrapper<T>`, not `&Wrapper<T>`).
///
/// From a temporary provider, `'prov` in the inputs' types is its borrow. `provider_ty` is the type
/// of `provider` (see `request_value`).
pub(crate) fn factory_body(
    params: &[&GenericParam],
    factory: &Factory,
    temporary: bool,
    provider_ty: &TokenStream,
) -> TokenStream {
    let body = &factory.body;
    factory
        .inputs
        .iter()
        .rev()
        .fold(quote! { #body }, |rest, input| {
            let PatType { attrs, pat, ty, .. } = input;
            if let Some(f) = crate::factory::all(input) {
                let values = if temporary && crate::factory::borrows_outer(&f, params) {
                    crate::factory::iter(&f, &quote!(::nject::__private::Partial::outer(provider)), &quote!(<#provider_ty as ::nject::__private::Partial<'_>>::Outer))
                } else {
                    crate::factory::iter(&f, &quote!(provider), provider_ty)
                };
                return quote!({ #(#attrs)* let #pat = #values; #rest });
            }
            // The inputs of a field created by a temporary provider are requested as written.
            let request = match temporary {
                true => written_request(ty.to_token_stream()),
                false => input_request(ty.to_token_stream()),
            };
            if uses_params(params, &input.ty) {
                let input_fn = borrow_fn(ty.to_token_stream());
                let ty = rename_lifetime(ty.to_token_stream(), "prov", "_");
                let written = temporary || names_lifetime(ty.clone(), "static");
                let with_input = match written {
                    true => quote! { with_written },
                    false => quote! { with_input },
                };
                quote! {
                    ::nject::__private::#with_input::<#provider_ty, #input_fn, _>(provider, |#(#attrs)* #pat: #ty| { #rest })
                }
            } else {
                let ty = match temporary {
                    true => rename_lifetime(ty.to_token_stream(), "prov", "_"),
                    false => ty.to_token_stream(),
                };
                let value = request_value(&request, &quote! { provider }, provider_ty);
                quote! {
                    {
                        #(#attrs)*
                        let #pat: #ty = #value;
                        #rest
                    }
                }
            }
        })
}
