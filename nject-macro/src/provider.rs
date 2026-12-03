use crate::core::{
    DeriveInput, FieldFactoryExpr, TypedFactory, collection::group_by, error, member,
    provided_type, type_key::import_key, with_lint_attrs,
};
use proc_macro2::{Delimiter, Group, Spacing, Span, TokenTree};
use quote::{ToTokens, format_ident, quote};
use syn::{
    Field, GenericParam, Ident, Lifetime, LifetimeParam, Member, PatType, Token, Type,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

pub(crate) fn handle_provider(
    item: proc_macro::TokenStream,
) -> syn::Result<proc_macro::TokenStream> {
    let input = syn::parse::<DeriveInput>(item)?;
    input.ensure_struct("provider", None)?;
    let ident = &input.ident;
    let fields = input.fields().iter().collect::<Vec<_>>();
    let generic_keys = input.generic_keys();
    let generic_params = input.generic_params();
    let where_predicates = input.where_predicates();
    let import_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            f.attrs
                .iter()
                .rfind(|a| a.path().is_ident("import"))
                .map(|_| i)
        })
        .collect::<Vec<_>>();
    let provide_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let attrs = f
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("provide"))
                .collect::<Vec<_>>();
            if attrs.is_empty() {
                None
            } else {
                Some((i, attrs))
            }
        })
        .collect::<Vec<_>>();
    let provide_input_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("provide"))
        .collect::<Vec<_>>();
    let scope_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("scope"))
        .collect::<Vec<_>>();
    crate::core::validate_attrs::<FieldFactoryExpr>(
        provide_attr_indexes
            .iter()
            .flat_map(|(_, attrs)| attrs.iter().copied())
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "provide",
    )?;
    crate::core::validate_attrs::<TypedFactory>(provide_input_attr.iter().copied(), "provide")?;

    ensure_unique_imports(import_attr_indexes.iter().map(|i| &fields[*i].ty))?;

    let fields_path_prefix = quote! {};
    let mut provide_entries =
        provide_entries_on_fields(&fields_path_prefix, &fields, &provide_attr_indexes);
    provide_entries.extend(provide_entries_on_struct(
        &provide_input_attr,
        None,
        has_type_params(&generic_params),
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
        &generic_params,
        &quote! { #ident<#(#generic_keys),*> },
        &where_predicates,
        &modules,
        &provide_entries,
    );
    let scope_output = gen_scope_output(GenScopeOuptutInput {
        visibility: &input.vis,
        ident,
        generic_params: &generic_params,
        generic_keys: &generic_keys,
        where_predicates: &where_predicates,
        fields: &fields,
        import_attr_indexes: &import_attr_indexes,
        provide_attr_indexes: &provide_attr_indexes,
        provide_input_attr: &provide_input_attr,
        scope_input_attr: &scope_attr,
    })?;

    // The provider's impl of `Provider` for every type comes with its sources.
    let core_output = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    let generated = with_lint_attrs(
        &input,
        quote! {
            #core_output
            #(#import_outputs)*
            #sources_output
            #scope_output
        },
    );
    let output = quote! {
        #[derive(::nject::ProviderHelperAttr)]
        #input

        #generated
    };
    Ok(output.into())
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
    let sources = gen_sources(&generic_params, &provider_type, &where_predicates, &[], &[]);
    let methods = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    quote! {
        #sources
        #methods
    }
}

/// The `provide` and `iter` methods of a provider or scope.
fn gen_methods(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    quote! {
        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Provides a value of type `Njecty`.
            #[inline]
            pub fn provide<'prov, Njecty>(&'prov self) -> Njecty
            where Self: ::nject::Provider<'prov, Njecty>
            {
                <Self as ::nject::Provider<'prov, Njecty>>::provide(self)
            }
        }

        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Iterates over the values of type `Njecty` exported by the imported modules, in import order.
            // Returns the concrete iterator of providers, rather than `<Self as Iterable>::Iter`:
            // a missing export is then reported with its type, instead of `iter` not being found.
            // It only requires `Iterable`, without its `Iter` type: generic code bounded by
            // `Self: Iterable<'prov, T>` can call it.
            #[inline]
            pub fn iter<'prov, Njecty>(&'prov self) -> ::nject::Iter<'prov, Self, Njecty>
            where Self: ::nject::Iterable<'prov, Njecty>
            {
                ::nject::Iter::new(self)
            }
        }
    }
}

/// The `nject::Import` impls of a provider's `#[import]` fields, with the module types its other
/// impls use (see `ImportAlias`).
fn gen_imports_for_import_attr(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields: &[&Field],
    import_attr_indexes: &[usize],
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<proc_macro2::TokenStream>)> {
    let mut outputs = Vec::new();
    let mut modules = Vec::new();
    for i in import_attr_indexes {
        let field = fields[*i];
        ensure_path_import(&field.ty)?;
        let member = member(field, *i);
        let alias = ImportAlias::new(
            &import_alias_ident(ident, &member),
            &field.ty,
            generic_params,
        );
        outputs.push(alias.definition);
        modules.push((alias.module, member.to_token_stream()));
    }
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    outputs.extend(gen_import_impls(
        &provider_type,
        generic_params,
        where_predicates,
        &modules,
    ));
    Ok((
        outputs,
        modules.into_iter().map(|(module, _)| module).collect(),
    ))
}

/// The `nject::Import` impls of a provider or scope (`self_type`), for each module type with the
/// path of its field from `self`.
fn gen_import_impls(
    self_type: &proc_macro2::TokenStream,
    generic_params: &[&GenericParam],
    where_predicates: &proc_macro2::TokenStream,
    modules: &[(proc_macro2::TokenStream, proc_macro2::TokenStream)],
) -> Vec<proc_macro2::TokenStream> {
    modules
        .iter()
        .map(|(module, path)| {
            quote! {
                impl<#(#generic_params),*> ::nject::Import<#module> for #self_type
                    where #where_predicates
                {
                    #[inline]
                    fn reference(&self) -> &#module {
                        &self.#path
                    }
                }
            }
        })
        .collect()
}

/// The module of an imported field (its type, or the type it references), as the generated impls
/// name it: through a hidden type alias rather than repeating the type, so that an invalid type
/// (ex: a generic module imported without its generic args) is reported once, for the alias, and
/// the impls using it add no errors.
///
/// A module type using the provider's generic params (ex: `Module<T>`) is used as written: an alias
/// would need their bounds (ex: `B: Backend` for `Module<B::Db>`).
struct ImportAlias {
    /// The alias, or the module type.
    module: proc_macro2::TokenStream,
    /// The alias's definition, if any.
    definition: proc_macro2::TokenStream,
}

/// The name of the alias of the module imported by the `field` of the `provider` (or scope).
///
/// It has the provider's location: rustc's suggestions for an invalid module type (ex: add a
/// lifetime param) then point at the provider for the alias too, and duplicate the struct field's
/// error, which rustc reports once.
fn import_alias_ident(provider: &Ident, field: &Member) -> Ident {
    format_ident!(
        "__NjectImport{}_{}",
        provider,
        field.to_token_stream().to_string().trim_start_matches("r#"),
        span = provider.span()
    )
}

impl ImportAlias {
    fn new(ident: &Ident, field_ty: &Type, generic_params: &[&GenericParam]) -> Self {
        let module = match field_ty {
            Type::Reference(r) => r.elem.to_token_stream(),
            _ => field_ty.to_token_stream(),
        };
        let (mut idents, mut lifetimes) = (Vec::new(), Vec::new());
        collect_names(module.clone(), &mut idents, &mut lifetimes);
        let generic = generic_params.iter().any(|p| match p {
            GenericParam::Lifetime(l) => lifetimes.contains(&l.lifetime.ident.to_string()),
            GenericParam::Type(t) => idents.contains(&t.ident.to_string()),
            GenericParam::Const(c) => idents.contains(&c.ident.to_string()),
        });
        if generic {
            return Self {
                module,
                definition: quote! {},
            };
        }
        Self {
            module: quote! { #ident },
            // The lints of the module type are reported for the struct field: not twice.
            definition: quote! {
                #[doc(hidden)]
                #[allow(non_camel_case_types, unused_qualifications)]
                type #ident = #module;
            },
        }
    }
}

/// The identifiers and lifetime names (without `'`) of the tokens.
fn collect_names(
    tokens: proc_macro2::TokenStream,
    idents: &mut Vec<String>,
    lifetimes: &mut Vec<String>,
) {
    let mut after_quote = false;
    for token in tokens {
        match &token {
            TokenTree::Group(g) => collect_names(g.stream(), idents, lifetimes),
            TokenTree::Ident(i) if after_quote => lifetimes.push(i.to_string()),
            TokenTree::Ident(i) => idents.push(i.to_string()),
            _ => {}
        }
        after_quote = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
    }
}

/// The sources of a provider's values (`nject::Sources`): its imported `modules` (the module
/// types), then its `#[provide]`s (`entries`), numbered from 1 in this order, each with its
/// `nject::ProvideAt` impl. From them, nject implements `Provider` and `Iterable` (see
/// `nject::Sources`): the generated code doesn't compare types, which would need nightly features
/// in the crate declaring the provider.
///
/// Without modules and `#[provide]`s, nothing to select: the provider implements `Provider`
/// directly, for its injectable types. Its compile errors then show the bound that fails more
/// often (ex: a module that `init!` must list before another).
fn gen_sources(
    provider_generics: &[&GenericParam],
    provider_type: &proc_macro2::TokenStream,
    where_predicates: &proc_macro2::TokenStream,
    modules: &[proc_macro2::TokenStream],
    entries: &[ProvideEntry],
) -> proc_macro2::TokenStream {
    let injectable_impl = |trait_ref: proc_macro2::TokenStream,
                           method: proc_macro2::TokenStream| {
        quote! {
            impl<'prov, #(#provider_generics,)* Njecty> #trait_ref for #provider_type
                where Njecty: ::nject::Injectable<'prov, #provider_type>, #where_predicates
            {
                #[inline]
                fn #method(&'prov self) -> Njecty {
                    <Njecty as ::nject::Injectable<'prov, #provider_type>>::inject(self)
                }
            }
        }
    };
    if modules.is_empty() && entries.is_empty() {
        return injectable_impl(
            quote! { ::nject::Provider<'prov, Njecty> },
            quote! { provide },
        );
    }
    let fallback = injectable_impl(
        quote! { ::nject::ProvideAt<'prov, Njecty, 0> },
        quote! { provide_at },
    );
    let numbers = (1..=modules.len() + entries.len())
        .map(proc_macro2::Literal::usize_unsuffixed)
        .collect::<Vec<_>>();
    let (module_numbers, provide_numbers) = numbers.split_at(modules.len());
    let module_impls = modules.iter().zip(module_numbers).map(|(module, number)| {
        quote! {
            impl<#(#provider_generics),*> ::nject::ImportAt<#number> for #provider_type
                where #where_predicates
            {
                type Module = #module;
                #[inline]
                fn reference(&self) -> &Self::Module {
                    ::nject::Import::<#module>::reference(self)
                }
            }

            impl<'prov, #(#provider_generics,)* Njecty> ::nject::ProvideAt<'prov, Njecty, #number> for #provider_type
                where
                    Self: 'prov,
                    #where_predicates
                    #module: ::nject::ModuleProvide<'prov, Njecty, #provider_type>,
            {
                #[inline]
                fn provide_at(&'prov self) -> Njecty {
                    <#module as ::nject::ModuleProvide<'prov, Njecty, #provider_type>>::module_provide(
                        ::nject::Import::<#module>::reference(self),
                        self,
                    )
                }
            }
        }
    });
    let provide_impls = entries.iter().zip(provide_numbers).map(
        |(ProvideEntry { ty, body, inputs }, number)| {
            quote! {
                impl<'prov, #(#provider_generics),*> ::nject::ProvideAt<'prov, #ty, #number> for #provider_type
                    where #where_predicates #(Self: ::nject::Provider<'prov, #inputs>,)*
                {
                    #[inline]
                    fn provide_at(&'prov self) -> #ty {
                       #body
                    }
                }
            }
        },
    );
    let tree = |leaves: Vec<proc_macro2::TokenStream>| match leaves.is_empty() {
        true => quote! { ::nject::Empty },
        false => crate::module::export_tree(&leaves),
    };
    let modules_tree = tree(
        modules
            .iter()
            .zip(module_numbers)
            .map(|(module, number)| {
                quote! { ::nject::ModuleLeaf<<#module as ::nject::ModuleExports<'prov, #provider_type>>::Tree, #number> }
            })
            .collect(),
    );
    let provides_tree = tree(
        entries
            .iter()
            .zip(provide_numbers)
            .map(|(ProvideEntry { ty, .. }, number)| quote! { ::nject::Leaf<#ty, #number> })
            .collect(),
    );
    // Lets the modules' field exports find them by family (see `nject::ImportFamily`).
    let imports = (!modules.is_empty()).then(|| {
        let families = crate::module::export_tree(
            &modules
                .iter()
                .zip(module_numbers)
                .map(|(module, number)| {
                    quote! { ::nject::Leaf<<#module as ::nject::ModuleFamily>::Family, #number> }
                })
                .collect::<Vec<_>>(),
        );
        quote! {
            impl<#(#provider_generics),*> ::nject::Imports for #provider_type
                where #where_predicates
            {
                type Families = #families;
            }
        }
    });
    quote! {
        #fallback
        #(#module_impls)*
        #(#provide_impls)*
        #imports

        impl<'prov, #(#provider_generics),*> ::nject::Sources<'prov> for #provider_type
            where
                Self: 'prov,
                #where_predicates
        {
            type Modules = #modules_tree;
            type Provides = #provides_tree;
        }

        // Through nject's traits for providers, rather than blanket impls of `Provider` and
        // `Iterable`: crates can implement them for types of other crates (see
        // `nject::ProvideSource`).
        impl<'prov, #(#provider_generics,)* Njecty> ::nject::Provider<'prov, Njecty> for #provider_type
            where
                Self: ::nject::ProvideSource<'prov, Njecty>,
                #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> Njecty {
                <Self as ::nject::ProvideSource<'prov, Njecty>>::provide_source(self)
            }
        }

        impl<'prov, #(#provider_generics,)* Njecty> ::nject::Iterable<'prov, Njecty> for #provider_type
            where
                Self: ::nject::IterateSources<'prov, Njecty> + 'prov,
                #where_predicates
        {
            type Iter = ::nject::Iter<'prov, Self, Njecty>;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = <Self as ::nject::IterateSources<'prov, Njecty>>::LEN;

            #[inline]
            fn nth_export(&'prov self, index: usize) -> ::core::option::Option<Njecty> {
                <Self as ::nject::IterateSources<'prov, Njecty>>::nth_export(self, index)
            }
        }
    }
}

/// Fails if a module is imported twice (ex: `#[import] A` and `#[import] &'a A`), which would
/// otherwise fail with conflicting implementations of `nject::Import<A>`. Different generic args
/// are different modules (ex: `Module<u8>` and `Module<u16>`). Modules imported through
/// different paths can't be told apart: they fail with conflicting implementations.
fn ensure_unique_imports<'a>(types: impl IntoIterator<Item = &'a Type>) -> syn::Result<()> {
    let mut imported = Vec::new();
    for ty in types {
        let module = match ty {
            Type::Reference(r) => &*r.elem,
            _ => ty,
        };
        let key = import_key(module);
        if imported.contains(&key) {
            return Err(syn::Error::new_spanned(
                ty,
                "this module is already imported: a provider imports each module once, including in its scopes",
            ));
        }
        imported.push(key);
    }
    Ok(())
}

/// Fails if an imported field isn't a module path, or a reference to one.
fn ensure_path_import(ty: &Type) -> syn::Result<()> {
    let module = match ty {
        Type::Reference(r) => &*r.elem,
        _ => ty,
    };
    match module {
        Type::Path(p) if !p.path.segments.is_empty() => Ok(()),
        _ => Err(syn::Error::new_spanned(
            ty,
            "Unsupported import type: expected a path type",
        )),
    }
}

struct GenUnifiedScopeImportsInput<'a> {
    /// The scope's provider.
    root_ident: &'a Ident,
    scope_ident: &'a Ident,
    scope_generic_params: &'a [&'a GenericParam],
    scope_generic_keys: &'a [proc_macro2::TokenStream],
    where_predicates: &'a proc_macro2::TokenStream,
    root_path: &'a syn::Index,
    root_fields: &'a [&'a Field],
    root_import_attr_indexes: &'a [usize],
    scope_fields: &'a [&'a Field],
    scope_import_field_indexes: &'a [usize],
}

/// The `nject::Import` impls of a scope, for its root's imports and its own, with the module types
/// of all of them: the scope's `Provider<T>` and `Iterable<T>` impls cover all their exports.
fn gen_unified_scope_imports(
    GenUnifiedScopeImportsInput {
        root_ident,
        scope_ident,
        scope_generic_params,
        scope_generic_keys,
        where_predicates,
        root_path,
        root_fields,
        root_import_attr_indexes,
        scope_fields,
        scope_import_field_indexes,
    }: GenUnifiedScopeImportsInput<'_>,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<proc_macro2::TokenStream>)> {
    // The root's modules use its aliases (see `gen_imports_for_import_attr`), the scope's own
    // modules their own.
    let mut outputs = Vec::new();
    let mut modules = Vec::new();
    for i in root_import_attr_indexes {
        let field = root_fields[*i];
        let member = member(field, *i);
        let alias = ImportAlias::new(
            &import_alias_ident(root_ident, &member),
            &field.ty,
            scope_generic_params,
        );
        modules.push((alias.module, quote! { #root_path.#member }));
    }
    for i in scope_import_field_indexes {
        let field = scope_fields[*i];
        ensure_path_import(&field.ty)?;
        // The scope struct's fields are unnamed.
        let member = Member::Unnamed((*i).into());
        let alias = ImportAlias::new(
            &import_alias_ident(scope_ident, &member),
            &field.ty,
            scope_generic_params,
        );
        outputs.push(alias.definition);
        modules.push((alias.module, member.to_token_stream()));
    }
    let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
    outputs.extend(gen_import_impls(
        &scope_type,
        scope_generic_params,
        where_predicates,
        &modules,
    ));
    Ok((
        outputs,
        modules.into_iter().map(|(module, _)| module).collect(),
    ))
}

/// A value given by a `#[provide]`: its type, and the body creating it (`self` is the provider).
struct ProvideEntry {
    ty: proc_macro2::TokenStream,
    body: proc_macro2::TokenStream,
    /// The types the body gets from the provider (a factory's inputs). They bound the impl: in a generic provider's impl, its `Provider` impl can't compare types
    /// using its generic params, which the impl's users can.
    inputs: Vec<proc_macro2::TokenStream>,
}

/// The `#[provide]`s on the fields of a provider (`fields_path_prefix`: the path to them from
/// `self`).
fn provide_entries_on_fields(
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    provide_attr_indexes: &[(usize, Vec<&syn::Attribute>)],
) -> Vec<ProvideEntry> {
    provide_attr_indexes
        .iter()
        .flat_map(|(i, attrs)| {
            let field = fields[*i];
            let member = member(field, *i);
            attrs.iter().map(move |a| {
                let path = quote! { self.#fields_path_prefix #member };
                let (ty, body) = FieldFactoryExpr::of(a).field_value(field, path);
                ProvideEntry {
                    ty,
                    body,
                    inputs: Vec::new(),
                }
            })
        })
        .collect()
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
/// With `bound_inputs` (a provider with type or const params), the factory inputs bound their
/// `#[provide]`'s impl (see `ProvideEntry::inputs`). Otherwise they don't need to: a bound can't
/// have a lifetime elided in a path (ex: `|wrapper: Wrapper|` for `Wrapper<'a>`).
///
/// The attributes are written for the provider. In a scope, `self` is the scope, which derefs to
/// the provider: the factory inputs, `self.provide()`, `self.iter()` and code taking `self` as a
/// provider resolve with the scope, so that they get what it adds (its fields, args and modules).
/// Field accesses (`self.field`) and `Self` are the provider's: see `replace_self`.
fn provide_entries_on_struct(
    provide_input_attr: &[&syn::Attribute],
    scope: Option<&ProvideScope>,
    bound_inputs: bool,
) -> Vec<ProvideEntry> {
    let input_provide_outputs = provide_input_attr
        .iter()
        // Validated in `handle_provider`.
        .map(|a| a.parse_args::<TypedFactory>().unwrap())
        .map(|t| {
            let (ty, inputs, value) = (t.ty, t.factory.inputs, t.factory.body);
            let (ty, inputs, value) = match scope {
                None => (
                    ty.to_token_stream(),
                    inputs
                        .iter()
                        .map(ToTokens::to_token_stream)
                        .collect::<Vec<_>>(),
                    value.to_token_stream(),
                ),
                Some(ProvideScope {
                    root_path,
                    provider_type,
                }) => {
                    let provider = Ident::new(SCOPE_PROVIDER, Span::call_site());
                    let replace_self_type = |tokens| replace_self(tokens, provider_type, None);
                    let value =
                        replace_self(value.to_token_stream(), provider_type, Some(&provider));
                    (
                        replace_self_type(ty.to_token_stream()),
                        inputs
                            .iter()
                            .map(|i| replace_self_type(i.to_token_stream()))
                            .collect(),
                        quote! {
                            let #provider: &'prov #provider_type = self.#root_path;
                            #value
                        },
                    )
                }
            };
            let input_types = inputs
                .iter()
                .filter(|_| bound_inputs)
                .map(|i| match syn::parse2::<PatType>(i.clone()) {
                    Ok(p) => provided_type(&p.ty).to_token_stream(),
                    Err(_) => quote! { _ },
                })
                .collect();
            ProvideEntry {
                ty,
                body: quote! {
                    #(let #inputs = self.provide();)*
                    #value
                },
                inputs: input_types,
            }
        });
    input_provide_outputs.collect()
}

/// Whether a provider has type or const params: in its generic impls, its `Provider` impl can't
/// compare the types using them. Lifetimes are ignored by the comparison.
fn has_type_params(params: &[&GenericParam]) -> bool {
    params
        .iter()
        .any(|p| !matches!(p, GenericParam::Lifetime(_)))
}

/// The variable holding the provider in its scopes' struct-level `#[provide]`s, for their field
/// accesses. Prefixed with `_`: unused when the expression doesn't access a field.
const SCOPE_PROVIDER: &str = "__nject_provider";

/// Applies a provider's struct-level `#[provide]` tokens to one of its scopes, where `self` is the
/// scope: `Self` becomes `provider_type` and, with `provider`, `self` in field accesses
/// (`self.field`, `self.0`) becomes that variable holding the provider. A scope's own fields
/// would otherwise shadow the provider's (ex: `self.0`).
///
/// Any other `self` is kept (ex: `self.method()`, `generic(self)`, `self::item`): the scope derefs
/// to the provider. Groups are included (ex: `format!("{}", self.value)`), but not nested `impl`,
/// `trait`, `struct` and `enum` items, which have their own `self` and `Self`.
fn replace_self(
    tokens: proc_macro2::TokenStream,
    provider_type: &proc_macro2::TokenStream,
    provider: Option<&Ident>,
) -> proc_macro2::TokenStream {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let mut output = proc_macro2::TokenStream::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token {
            TokenTree::Ident(i) if ["impl", "trait", "struct", "enum"].iter().any(|k| i == k) => {
                let end = nested_item_end(&tokens, index);
                output.extend(tokens[index..end].iter().cloned());
                index = end;
                continue;
            }
            TokenTree::Ident(i) if i == "Self" => output.extend(provider_type.clone()),
            TokenTree::Ident(i) if i == "self" => match provider {
                Some(provider) if is_field_access(&tokens[index + 1..]) => {
                    // Errors point at `self`.
                    let mut provider = provider.clone();
                    provider.set_span(provider.span().located_at(i.span()));
                    output.extend([TokenTree::Ident(provider)]);
                }
                _ => output.extend([token.clone()]),
            },
            TokenTree::Group(g) => {
                let stream = replace_self(g.stream(), provider_type, provider);
                let mut group = Group::new(g.delimiter(), stream);
                group.set_span(g.span());
                output.extend([TokenTree::Group(group)]);
            }
            _ => output.extend([token.clone()]),
        }
        index += 1;
    }
    output
}

/// The end (exclusive) of the nested item starting with the keyword at `start`: after its body
/// (ex: `impl Trait for Type { .. }`), or its `;` (ex: `struct Wrapper(Box<Self>);`).
fn nested_item_end(tokens: &[TokenTree], start: usize) -> usize {
    tokens[start + 1..]
        .iter()
        .position(|t| match t {
            TokenTree::Group(g) => g.delimiter() == Delimiter::Brace,
            TokenTree::Punct(p) => p.as_char() == ';',
            _ => false,
        })
        .map_or(tokens.len(), |i| start + 1 + i + 1)
}

/// Whether the tokens following a `self` access one of its fields (`self.field`, `self.0`), rather
/// than calling a method (`self.method(..)`, `self.method::<T>(..)`).
fn is_field_access(next: &[TokenTree]) -> bool {
    match next {
        [TokenTree::Punct(dot), TokenTree::Literal(_), ..] => dot.as_char() == '.',
        [TokenTree::Punct(dot), TokenTree::Ident(_), rest @ ..] if dot.as_char() == '.' => {
            match rest.first() {
                Some(TokenTree::Group(g)) => g.delimiter() != Delimiter::Parenthesis,
                Some(TokenTree::Punct(p)) => !(p.as_char() == ':' && p.spacing() == Spacing::Joint),
                _ => true,
            }
        }
        _ => false,
    }
}

struct GenScopeOuptutInput<'a> {
    visibility: &'a syn::Visibility,
    ident: &'a Ident,
    generic_params: &'a [&'a GenericParam],
    generic_keys: &'a [proc_macro2::TokenStream],
    where_predicates: &'a proc_macro2::TokenStream,
    fields: &'a [&'a Field],
    import_attr_indexes: &'a [usize],
    provide_attr_indexes: &'a [(usize, Vec<&'a syn::Attribute>)],
    provide_input_attr: &'a [&'a syn::Attribute],
    scope_input_attr: &'a [&'a syn::Attribute],
}

fn gen_scope_output(
    GenScopeOuptutInput {
        visibility,
        ident,
        generic_params,
        generic_keys,
        where_predicates,
        fields,
        import_attr_indexes,
        provide_attr_indexes,
        provide_input_attr,
        scope_input_attr,
    }: GenScopeOuptutInput<'_>,
) -> syn::Result<proc_macro2::TokenStream> {
    if scope_input_attr.is_empty() {
        return Ok(proc_macro2::TokenStream::new());
    }
    let scope_lifetime = &GenericParam::Lifetime(LifetimeParam {
        lifetime: Lifetime::new("'scope", Span::call_site()),
        attrs: vec![],
        colon_token: None,
        bounds: Punctuated::default(),
    });
    let mut scope_generic_params = vec![scope_lifetime];
    scope_generic_params.extend_from_slice(generic_params);
    let mut scope_generic_keys = vec![quote! {'scope}];
    scope_generic_keys.extend_from_slice(generic_keys);

    let scope_fields = scope_input_attr
        .iter()
        .map(|a| {
            a.parse_args_with(parse_scope_field).map_err(|e| {
                error::combine(syn::Error::new(a.span(), "Unable to parse scope field."), e)
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let grouped_fields = group_by(scope_fields.iter(), |k| {
        k.ident.as_ref().map(|i| i.to_string())
    });
    for (_, scope_fields) in &grouped_fields {
        let root_imports = import_attr_indexes.iter().map(|i| &fields[*i].ty);
        let scope_imports = scope_fields
            .iter()
            .filter(|f| f.attrs.iter().any(|a| a.path().is_ident("import")))
            .map(|f| &f.ty);
        ensure_unique_imports(root_imports.chain(scope_imports))?;
    }
    let scope_outputs = grouped_fields.iter().map(|(scope_name, scope_fields)| -> syn::Result<_> {
        let scope_ident = match scope_name {
            Some(n) => format_ident!("{}{}Scope", ident, snake_to_pascal(n)),
            None => format_ident!("{ident}Scope"),
        };
        let scope_fn_ident = match scope_name {
            Some(n) => format_ident!("{n}_scope"),
            None => format_ident!("scope"),
        };
        let arg_scope_fields =  scope_fields.iter()
            .map(|f| f.attrs.iter().rfind(|a| match &a.meta {
                syn::Meta::Path(p) => p.is_ident("arg"),
                _ => false,
            }).is_some()).collect::<Vec<_>>();
        // Strip `#[import]` and `#[provide]` from scope field outputs so `#[provider]` on the scope
        // struct doesn't process them: the scope's imports and `#[provide]`s are generated below.
        let scope_field_outputs = scope_fields.iter().map(|f| {
            let mut f = f.to_owned().to_owned();
            f.ident = None;
            f.attrs.retain(|a| !a.path().is_ident("import") && !a.path().is_ident("provide"));
            quote! { #f }
        });
        let root_path = syn::Index::from(scope_fields.len());
        let fields_path_prefix = quote!{#root_path.};
        // Identify scope fields that have #[import]
        let scope_import_field_indexes: Vec<usize> = scope_fields.iter()
            .enumerate()
            .filter(|(_, f)| f.attrs.iter().any(|a| a.path().is_ident("import")))
            .map(|(i, _)| i)
            .collect();
        // Generate unified imports: combines root's imports + scope's own imports.
        let (import_outputs, modules) = gen_unified_scope_imports(GenUnifiedScopeImportsInput {
            root_ident: ident,
            scope_ident: &scope_ident,
            scope_generic_params: &scope_generic_params,
            scope_generic_keys: &scope_generic_keys,
            where_predicates,
            root_path: &root_path,
            root_fields: fields,
            root_import_attr_indexes: import_attr_indexes,
            scope_fields,
            scope_import_field_indexes: &scope_import_field_indexes,
        })?;
        let mut provide_entries = provide_entries_on_fields(&fields_path_prefix, fields, provide_attr_indexes);
        let provide_scope = ProvideScope {
            root_path: &root_path,
            provider_type: match generic_keys {
                [] => quote! { #ident },
                keys => quote! { #ident::<#(#keys),*> },
            },
        };
        provide_entries.extend(provide_entries_on_struct(provide_input_attr, Some(&provide_scope), has_type_params(generic_params)));
        // Its dependencies can use the scope (ex: to resolve values later). A provider's
        // `#[provide(&'prov Self, self)]` gives the provider's reference instead, in the scope too.
        let self_entry = ProvideEntry {
            ty: quote! { &'prov #scope_ident<#(#scope_generic_keys),*> },
            body: quote! { self },
            inputs: Vec::new(),
        };
        // The scope's own fields, after its provider's `#[provide]`s: they win. Imported modules
        // are not implicitly provided, matching root providers (and avoiding conflicts with
        // `#[export(&'prov Self, ...)]`). Other fields give their reference, and what their own
        // `#[provide]`s give.
        let scope_fields_without_names = scope_fields.iter().map(|f| Field { ident: None, ..(*f).clone() }).collect::<Vec<_>>();
        let scope_fields_without_names = scope_fields_without_names.iter().collect::<Vec<_>>();
        let provide_attr: syn::Attribute = syn::parse_quote! { #[provide] };
        let scope_provide_indexes = scope_fields_without_names.iter().enumerate()
            .filter(|(_, f)| !f.attrs.iter().any(|a| a.path().is_ident("import")))
            .map(|(i, f)| {
                let mut attrs = vec![&provide_attr];
                attrs.extend(f.attrs.iter().filter(|a| a.path().is_ident("provide")));
                (i, attrs)
            })
            .collect::<Vec<_>>();
        provide_entries.extend(provide_entries_on_fields(&quote! {}, &scope_fields_without_names, &scope_provide_indexes));
        provide_entries.push(self_entry);
        let provide_outputs = gen_sources(&scope_generic_params, &quote! { #scope_ident<#(#scope_generic_keys),*> }, where_predicates, &modules, &provide_entries);
        let scope_methods = gen_methods(&scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates);
        let scope_field_provides = scope_fields.iter()
            .enumerate()
            .map(|(i, _)| match arg_scope_fields[i] {
                true => {
                    let ident = format_ident!("v{i}");
                    quote!{#ident}
                },
                false => quote!{self.provide()}
            });
        // The provider's `Provider` impl compares types: in this generic impl, it can't when the
        // provider's exports or `#[provide]`s use its generic params. The caller, with concrete
        // types, checks it.
        let scope_fn_bounds = scope_fields.iter()
            .enumerate()
            .filter(|(i, _)| !arg_scope_fields[*i])
            .map(|(_, f)| {
                let ty = &f.ty;
                quote! { Self: ::nject::Provider<'scope, #ty>, }
            })
            .collect::<Vec<_>>();
        let scope_args = scope_fields.iter()
            .enumerate()
            .filter_map(|(i, f)| match arg_scope_fields[i] {
                true => {
                    let ident = format_ident!("v{i}");
                    let ty = &f.ty;
                    Some(quote!{#ident: #ty})
                },
                false => None
            });

        let scope_fn_doc = format!("Creates a `{scope_ident}`, providing the scoped dependencies.");
        let scope_struct_doc = format!("Scope of `{ident}`, created with `{ident}::{scope_fn_ident}`. Provides itself, and derefs to its `{ident}`.");
        Ok(quote!{

            impl<#(#generic_params),*> #ident<#(#generic_keys),*>
                where #where_predicates
            {
                #[doc = #scope_fn_doc]
                #[inline]
                pub fn #scope_fn_ident<'scope>(&'scope self, #(#scope_args),*) -> #scope_ident<#(#scope_generic_keys),*>
                    where #(#scope_fn_bounds)*
                {
                    #scope_ident(#(#scope_field_provides,)* self)
                }
            }

            #[doc = #scope_struct_doc]
            #[::nject::injectable]
            #[derive(::nject::ScopeHelperAttr)]
            #visibility struct #scope_ident<'scope, #(#generic_params),*>(#(#scope_field_outputs,)* &'scope #ident<#(#generic_keys),*>)
                where #where_predicates;

            // The provider's `#[provide]` attributes use `self` as the provider: in the scope,
            // `self` is the scope, which gets the provider's methods and converts to it.
            impl<#(#scope_generic_params),*> ::core::ops::Deref for #scope_ident<#(#scope_generic_keys),*>
                where #where_predicates
            {
                type Target = #ident<#(#generic_keys),*>;

                #[inline]
                fn deref(&self) -> &Self::Target {
                    self.#root_path
                }
            }

            #scope_methods
            #(#import_outputs)*
            #provide_outputs
        })
    }).collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {#(#scope_outputs)*})
}

// Converts a snake case string to a pascal case string
fn snake_to_pascal(snake: &str) -> String {
    let words = snake.split('_');
    words
        .map(|word| {
            let mut chars = word.chars();
            let first = chars.next();
            match first {
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

fn parse_scope_field(input: ParseStream) -> syn::Result<Field> {
    if input.peek(Ident) && input.peek2(Token![:]) {
        let ident = Ident::parse(input)?;
        let _token: Token![:] = input.parse()?;
        let mut field = Field::parse_unnamed(input)?;
        field.ident = Some(ident);
        Ok(field)
    } else {
        Field::parse_unnamed(input)
    }
}
