use crate::core::{
    DeriveInput, FactoryExpr, FieldFactoryExpr, PROVIDER_BUNDLE, dedup_bounds, elide_to_prov,
    error, fresh_ident, input_binding, input_bound, names_lifetime, reject_all_of_output,
    type_key::{tokens_key, tokens_written_key},
    used_params,
};
use crate::lazy::{LazyField, ensure_single_owner};
use proc_macro2::Span;
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, format_ident, quote, quote_spanned};
use std::collections::HashSet;
use syn::{
    Expr, GenericParam, PatType, Token, Type,
    parse::{Parse, ParseStream},
    spanned::Spanned,
    visit::Visit,
};

#[derive(Clone)]
enum ExportStructInput {
    TypeExpr(Type, Box<Expr>),
    TypeExprFact(Type, Vec<PatType>, Box<Expr>),
    /// The value of the `#[lazy]` field at this index, of this type (`&'prov T`).
    Lazy(Type, usize),
}
impl Parse for ExportStructInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        // Elided lifetimes borrow the provider (`&str` is `&'prov str`).
        let parsed_type = elide_to_prov(&input.parse()?);
        input.parse::<Token![,]>()?;
        if input.peek(Token![|]) {
            let expr = FactoryExpr::parse(input)?;
            Ok(Self::TypeExprFact(parsed_type, expr.inputs, expr.body))
        } else {
            Ok(Self::TypeExpr(parsed_type, input.parse()?))
        }
    }
}

type ExportFieldInput = FieldFactoryExpr;

pub(crate) fn handle_module(input: &DeriveInput) -> syn::Result<TokenStream2> {
    input.ensure_struct("module", None)?;
    let ident = &input.ident;
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &input.to_token_stream());
    let fields = input.fields().iter().collect::<Vec<_>>();
    let struct_exports = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("export"))
        .map(|a| {
            a.parse_args::<ExportStructInput>().map_err(|e| {
                error::combine(
                    syn::Error::new_spanned(a, "Unable to parse struct export attribute."),
                    e,
                )
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    for export in &struct_exports {
        if let ExportStructInput::TypeExprFact(ty, inputs, _) = export {
            reject_all_of_output(inputs, ty)?;
        }
    }
    // The `#[lazy]` fields are exported after the struct's `#[export]`s, in the order of the
    // fields: attributes on a struct are written before its fields.
    let lazies = LazyField::all(fields.iter().copied())?;
    ensure_single_owner(&input.attrs, &fields, PROVIDER_BUNDLE)?;
    let mut struct_exports = struct_exports;
    struct_exports.extend(
        lazies
            .iter()
            .enumerate()
            .filter_map(|(i, lazy)| Some(ExportStructInput::Lazy(lazy.as_ref()?.output(), i))),
    );
    let export_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let attrs = f
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("export"))
                .collect::<Vec<_>>();
            if attrs.is_empty() {
                None
            } else {
                Some((i, attrs))
            }
        })
        .collect::<Vec<_>>();
    crate::core::validate_attrs::<ExportFieldInput>(
        export_attr_indexes
            .iter()
            .flat_map(|(_, attrs)| attrs.iter().copied())
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "export",
    )?;
    let export_type = |e: &ExportStructInput| match e {
        ExportStructInput::TypeExpr(t, _)
        | ExportStructInput::TypeExprFact(t, _, _)
        | ExportStructInput::Lazy(t, _) => t.to_owned(),
    };
    // Exports of the same written type (see `written_key`) are grouped, in order of first
    // appearance: they are written on the same struct, so their paths can be compared (ex:
    // `db::Config` and `http::Config` are different types). The group position `N` is the index of
    // the module's `nject::Export<'prov, N, Provider>` impl for that type.
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let self_ty = if generic_keys.is_empty() {
        quote! { #ident }
    } else {
        quote! { #ident<#(#generic_keys),*> }
    };
    let mut struct_export_groups: Vec<(String, Vec<&ExportStructInput>)> = Vec::new();
    for export in &struct_exports {
        let ty = export_type(export);
        let key = module_type_key(&ty, &generic_params, &self_ty);
        match struct_export_groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(export),
            None => struct_export_groups.push((key, vec![export])),
        }
    }
    // The bounds of the generic params that an export type borrows for the provider borrow (ex:
    // `T: 'prov` for `&'prov T`), which make it valid. Only these: a provider can then be bound for
    // every borrow (`for<'p>`, ex: in generic code) with exports that don't borrow its modules'
    // params for the borrow, without the modules and their generic args being `'static`.
    let borrow_bounds = |ty: &Type| -> TokenStream2 {
        if !names_lifetime(ty.to_token_stream(), "prov") {
            return TokenStream2::new();
        }
        let bounds = used_params(&generic_params, ty)
            .into_iter()
            .map(|p| match p {
                GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
                GenericParam::Type(t) => t.ident.to_token_stream(),
                GenericParam::Const(c) => c.ident.to_token_stream(),
            });
        quote! { #(#bounds: 'prov,)* }
    };
    // (export index, group's first written type, whether it borrows generic params for the
    // provider borrow) for each struct export, in declaration order. Using the group's first type
    // guarantees exports already merged in this module keep identical keys at the provider (ex:
    // `&'prov Self` and `&'prov Module` imported through a `use` alias).
    let struct_type_exports = struct_exports
        .iter()
        .map(|e| {
            let ty = export_type(e);
            let key = module_type_key(&ty, &generic_params, &self_ty);
            let index = struct_export_groups
                .iter()
                .position(|(k, _)| *k == key)
                .unwrap();
            let group_ty = export_type(struct_export_groups[index].1[0]);
            let borrows = !borrow_bounds(&group_ty).is_empty();
            (index, group_ty, borrows)
        })
        .collect::<Vec<_>>();

    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    // The bounds of an export (ex: the provider giving its factory inputs), and its value.
    let export_parts = |e: &ExportStructInput| -> (Vec<TokenStream2>, TokenStream2) {
        let provider_ty = provider_param.to_token_stream();
        match e {
            ExportStructInput::TypeExpr(_, value) => (Vec::new(), quote! { #value }),
            ExportStructInput::TypeExprFact(_, inputs, value) => {
                let bounds = inputs.iter().map(|input| {
                    let bound = input_bound(input, &quote! { 'prov });
                    quote! { #provider_param: #bound, }
                });
                let bindings = inputs.iter().map(|input| {
                    input_binding(input, &quote! { provider }, &provider_ty, &quote! { 'prov })
                });
                (dedup_bounds(bounds), quote! { #(#bindings)* #value })
            }
            ExportStructInput::Lazy(_, i) => {
                let lazy = lazies[*i].as_ref().expect("a `#[lazy]` field");
                let index = syn::Index::from(*i);
                let cache = match &fields[*i].ident {
                    Some(ident) => quote! { self.#ident },
                    None => quote! { self.#index },
                };
                if !lazy.needs_owner() {
                    return (
                        Vec::new(),
                        lazy.value(&cache, &quote! { provider }, &provider_ty),
                    );
                }
                // Created from the provider owning the module, whatever requests it first.
                let owner = syn::Ident::new("__nject_owner", Span::mixed_site());
                let owner_ty = quote! { <#provider_param as ::nject::OwnerOf<'prov, Self>>::Owner };
                let mut bounds = vec![quote! { #provider_param: ::nject::OwnerOf<'prov, Self>, }];
                bounds.extend(lazy.owner_bounds(&owner_ty));
                let value = lazy.value(&cache, &owner.to_token_stream(), &owner_ty);
                let owner_value = quote! { ::nject::OwnerOf::<'prov, Self>::owner(provider) };
                (bounds, quote! { let #owner = #owner_value; #value })
            }
        }
    };
    let struct_export_outputs = struct_export_groups
        .iter()
        .enumerate()
        .map(|(export_index, (_, exports))| {
            // `Self` in export types is the module: they are only used in impls on the module.
            let group_ty = export_type(exports[0]);
            let values = exports.iter().map(|e| {
                let (bounds, value) = export_parts(e);
                (bounds, same_export_value(&export_type(e), &group_ty, quote! { { #value } }))
            }).collect::<Vec<_>>();
            let iter_match_outputs = values.iter().enumerate().map(|(index, (_, value))| {
                quote! { #index => #value, }
            });
            let prov_types = dedup_bounds(values.iter().flat_map(|(bounds, _)| bounds.iter().cloned()));
            let ty = &group_ty;
            // The impls are keyed by the export index: their types alone could overlap for some
            // generic args (ex: `T` and `u8` exported by a `Module<T>`).
            let export_index = proc_macro2::Literal::usize_unsuffixed(export_index);
            let iter_output = quote! {
                impl<'prov, #(#generic_params,)*#provider_param> ::nject::RefIterable<'prov, #export_index, #ty, #provider_param> for #ident<#(#generic_keys),*>
                    where
                        #(#prov_types)* #where_predicates
                {
                    #[inline]
                    fn inject(&'prov self, provider: &'prov #provider_param, index: usize) -> #ty {
                        match index {
                            #( #iter_match_outputs )*
                            _ => ::core::unreachable!("Invalid index {index}"),
                        }
                    }
                }
            };

            // Export types may borrow the module or its params for `'prov` (ex: `&'prov T`): only
            // then they require them to outlive it (see `nject::Export`).
            let borrow_bounds = borrow_bounds(ty);
            let export_output = quote! {
                impl<'prov, #(#generic_params,)*#provider_param> ::nject::Export<'prov, #export_index, #provider_param> for #ident<#(#generic_keys),*>
                    where #borrow_bounds #where_predicates
                {
                    type Ty = #ty;
                }
            };

            let (prov_types, value) = values.last().unwrap();
            let ty = &group_ty;
            quote!{
                #export_output

                impl<'prov, #(#generic_params,)*#provider_param> ::nject::RefInjectable<'prov, #export_index, #ty, #provider_param> for #ident<#(#generic_keys),*>
                    where
                        #(#prov_types)* #where_predicates
                {
                    #[inline]
                    fn inject(&'prov self, provider: &'prov #provider_param) -> #ty {
                        #value
                    }
                }

                #iter_output
            }
        });

    // Type and const params must appear in an impl's trait ref or self type (E0207).
    // A field export whose type does not constrain all of them is resolved through
    // `nject::ImportFamily`, whose associated `Module` type constrains the params.
    let constrained_param_names = generic_params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(t.ident.to_string()),
            GenericParam::Const(c) => Some(c.ident.to_string()),
            GenericParam::Lifetime(_) => None,
        })
        .collect::<HashSet<_>>();
    let lifetime_keys = input.lifetime_keys();
    let type_param_idents = generic_params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(&t.ident),
            _ => None,
        })
        .collect::<Vec<_>>();
    let family_ident = format_ident!("__NjectModuleFamily{}", ident);
    let mut needs_family = false;

    let export_outputs = export_attr_indexes.iter().flat_map(|(i, attrs)| {
        let field = fields[*i];
        let index = syn::Index::from(*i);
        let field_key = match &field.ident {
            Some(i) => quote!{ #i },
            None => quote!{ #index },
        };
        let outputs = attrs.iter().map(|a| -> (TokenStream2, bool) {
            let input = FieldFactoryExpr::of(a);
            let written_type = match &input {
                ExportFieldInput::None => &field.ty,
                ExportFieldInput::Type(t) | ExportFieldInput::TypeExpr(t, _, _) => t,
            };
            let use_family = needs_import_family(written_type, &constrained_param_names);
            let (provider_bound, module_ref) = if use_family {
                (
                    quote! {
                        #provider_param: ::nject::ImportFamily<#family_ident, Module = #ident<#(#generic_keys),*>>,
                    },
                    quote! { ::nject::ImportFamily::<#family_ident>::reference(provider) },
                )
            } else {
                (
                    quote! { #provider_param: ::nject::Import<#ident<#(#generic_keys),*>>, },
                    quote! { ::nject::Import::<#ident<#(#generic_keys),*>>::reference(provider) },
                )
            };
            let (ty, body) = input.field_value(&field.ty, quote! { #module_ref.#field_key });
            let output = quote! {
                #[allow(non_local_definitions)]
                impl<'prov, #(#generic_params,)*#provider_param> ::nject::Injectable<'prov, #provider_param> for #ty
                    where
                        #(#lifetime_keys: 'prov,)*
                        #(#type_param_idents: 'prov,)*
                        #provider_bound #where_predicates
                {
                    #[inline]
                    fn inject(provider: &'prov #provider_param) -> #ty {
                        #body
                    }
                }
            };
            (output, use_family)
        });
        outputs.collect::<Vec<_>>()
    })
    .map(|(output, use_family)| {
        needs_family |= use_family;
        output
    })
    .collect::<Vec<_>>();

    let family_output = if needs_family {
        let vis = &input.vis;
        quote! {
            #[doc(hidden)]
            #vis struct #family_ident;

            impl<#(#generic_params),*> ::nject::ModuleFamily for #ident<#(#generic_keys),*>
                where #where_predicates
            {
                type Family = #family_ident;
            }
        }
    } else {
        quote! {}
    };

    // Generate the macro_rules! for this module
    let module_macro_output = gen_module_macro(input, ident, &struct_type_exports, needs_family);

    Ok(quote! {
        #(#struct_export_outputs)*
        #(#export_outputs)*
        #family_output
        #module_macro_output
    })
}

/// The value of an export, as the type of its group. Exports spelled differently than their
/// group's first export (ex: `crate::model::User` and `User`) are converted with
/// `nject::SameExport`, which only compiles when both are the same type.
fn same_export_value(ty: &Type, group_ty: &Type, value: TokenStream2) -> TokenStream2 {
    if quote!(#ty).to_string() == quote!(#group_ty).to_string() {
        return quote! { #value };
    }
    let into_same =
        quote_spanned! {ty.span()=> <#ty as ::nject::SameExport<#group_ty>>::into_same };
    quote! {{
        let nject_value: #ty = #value;
        #into_same(nject_value)
    }}
}

/// A nominal argument like `Wrapper<T>` determines `T`. An associated type
/// like `T::Item` or `<T as Trait>::Item` does not: many types can share it.
struct ConstrainingParams<'a> {
    missing: HashSet<String>,
    params: &'a HashSet<String>,
}

fn needs_import_family(ty: &Type, params: &HashSet<String>) -> bool {
    if params.is_empty() {
        return false;
    }
    let mut visitor = ConstrainingParams {
        missing: params.clone(),
        params,
    };
    visitor.visit_type(ty);
    !visitor.missing.is_empty()
}

impl<'ast> Visit<'ast> for ConstrainingParams<'_> {
    fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
        if ty.qself.is_some() {
            return;
        }
        if let Some(ident) = ty.path.get_ident() {
            self.missing.remove(&ident.to_string());
        } else if let Some(last) = ty.path.segments.last() {
            if ty.path.segments.len() > 1
                && self.params.contains(&ty.path.segments[0].ident.to_string())
            {
                return;
            }
            self.visit_path_arguments(&last.arguments);
        }
    }

    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        if expr.qself.is_none() {
            if let Some(ident) = expr.path.get_ident() {
                self.missing.remove(&ident.to_string());
            }
        }
    }
}

/// Replacements of a module's generic params (in declaration order) and of `Self` in its export
/// types, to build their merge keys.
struct Substitution {
    /// (name, is a lifetime, replacement) for each generic param.
    params: Vec<(String, bool, TokenStream2)>,
    self_ty: TokenStream2,
}

impl Substitution {
    /// Keeps the params and replaces `Self` by the module type: the keys used to merge the
    /// exports of a module (`&'prov Self` and `&'prov Module` belong to the same group).
    fn identity(params: &[&GenericParam], self_ty: TokenStream2) -> Self {
        let params = params
            .iter()
            .map(|p| match p {
                GenericParam::Lifetime(l) => {
                    let lifetime = &l.lifetime;
                    (l.lifetime.ident.to_string(), true, quote! { #lifetime })
                }
                GenericParam::Type(t) => {
                    let ident = &t.ident;
                    (ident.to_string(), false, quote! { #ident })
                }
                GenericParam::Const(c) => {
                    let ident = &c.ident;
                    (ident.to_string(), false, quote! { #ident })
                }
            })
            .collect();
        Self { params, self_ty }
    }

    /// Replaces the params by the import's generic args: the `macro_rules!` metavariables
    /// `$__nject_gN` for the `arg_count` written args, then the defaults of the omitted ones.
    /// `Self` is replaced by the imported module type. This way, a generic module imported with
    /// different args yields different keys.
    fn import_args(params: &[&GenericParam], arg_count: usize) -> Self {
        let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
        let mut substitution = Self::identity(params, quote! { Self });
        for (i, param) in params.iter().enumerate() {
            substitution.params[i].2 = if i < arg_count {
                let var = format_ident!("__nject_g{}", i);
                quote! { #d #var }
            } else {
                let default = match param {
                    GenericParam::Type(t) => t.default.as_ref().map(|(_, ty)| quote! { #ty }),
                    GenericParam::Const(c) => c.default.as_ref().map(|(_, expr)| quote! { #expr }),
                    GenericParam::Lifetime(_) => None,
                }
                .expect("omitted generic args have a default");
                // Defaults can use earlier params, including other omitted defaults.
                substitute_generics(default, &substitution)
            };
        }
        substitution.self_ty = quote! { #d(#d __nject_module_ty)* };
        substitution
    }
}

/// Whether the tokens use one of the `macro_rules!` metavariables named `vars` (ex: `$__nject_g0`).
fn uses_vars(tokens: &TokenStream2, vars: &[String]) -> bool {
    use proc_macro2::TokenTree;
    let mut after_dollar = false;
    tokens.clone().into_iter().any(|tt| {
        let uses = match &tt {
            TokenTree::Group(g) => uses_vars(&g.stream(), vars),
            TokenTree::Ident(i) => after_dollar && vars.contains(&i.to_string()),
            _ => false,
        };
        after_dollar = matches!(&tt, TokenTree::Punct(p) if p.as_char() == '$');
        uses
    })
}

/// The key grouping the exports of the same type in the module (see `written_key`): `Self` is the
/// module type, so `&'prov Self` and `&'prov Module` are grouped.
fn module_type_key(ty: &Type, params: &[&GenericParam], self_ty: &TokenStream2) -> String {
    tokens_written_key(&substitute_generics(
        quote!(#ty),
        &Substitution::identity(params, self_ty.clone()),
    ))
}

/// Replaces the module generic params and `Self` in an export type, to build its merge key.
/// A param or `Self` starting a path is qualified (`T::Output` → `<u8>::Output`), so that the
/// key keeps it: paths are otherwise reduced to their last segment (`Output`).
fn substitute_generics(ts: TokenStream2, substitution: &Substitution) -> TokenStream2 {
    use proc_macro2::{Group, TokenTree};
    let names = &substitution.params;
    let is_punct = |tt: Option<&TokenTree>, c: char, spacing: proc_macro2::Spacing| matches!(tt, Some(TokenTree::Punct(p)) if p.as_char() == c && p.spacing() == spacing);
    let mut out = TokenStream2::new();
    let mut iter = ts.into_iter().peekable();
    // Whether the previous two tokens form a `::` path separator.
    let mut after_path_sep = false;
    let mut prev_is_joint_colon = false;
    while let Some(tt) = iter.next() {
        let is_after_path_sep = after_path_sep;
        after_path_sep =
            prev_is_joint_colon && is_punct(Some(&tt), ':', proc_macro2::Spacing::Alone);
        prev_is_joint_colon = is_punct(Some(&tt), ':', proc_macro2::Spacing::Joint);
        let starts_path = is_punct(iter.peek(), ':', proc_macro2::Spacing::Joint);
        let qualified = |value: &TokenStream2| match starts_path {
            true => quote! { < #value > },
            false => value.clone(),
        };
        match tt {
            TokenTree::Group(g) => {
                let mut ng =
                    Group::new(g.delimiter(), substitute_generics(g.stream(), substitution));
                ng.set_span(g.span());
                out.extend([TokenTree::Group(ng)]);
            }
            TokenTree::Punct(p) if p.as_char() == '\'' => {
                if let Some(TokenTree::Ident(id)) = iter.peek() {
                    let name = id.to_string();
                    if let Some((_, _, value)) = names.iter().find(|(n, lt, _)| *lt && *n == name) {
                        iter.next();
                        out.extend(value.clone());
                        continue;
                    }
                }
                out.extend([TokenTree::Punct(p)]);
            }
            TokenTree::Ident(id) if id == "Self" && !is_after_path_sep => {
                out.extend(qualified(&substitution.self_ty));
            }
            TokenTree::Ident(id) => {
                let name = id.to_string();
                // Not a generic param: a later path segment (`std::option::Option`) or an
                // associated item binding/bound (`Iterator<Item = T>`, `Iterator<Item: Clone>`).
                let is_not_param = is_after_path_sep
                    || is_punct(iter.peek(), '=', proc_macro2::Spacing::Alone)
                    || is_punct(iter.peek(), ':', proc_macro2::Spacing::Alone);
                match names.iter().find(|(n, lt, _)| !*lt && *n == name) {
                    Some((_, _, value)) if !is_not_param => out.extend(qualified(value)),
                    _ => out.extend([TokenTree::Ident(id)]),
                }
            }
            other => out.extend([other]),
        }
    }
    out
}

/// Generate the module's `macro_rules!` that participates in the import chaining protocol.
///
/// The `#[macro_export]` name is unique per definition (hash of the struct tokens and its
/// location) so modules sharing a name never collide at the crate root. The macro is then
/// re-imported under the struct's own name: types and macros live in different namespaces,
/// so the macro is reachable through any path (including re-exports) that names the struct.
fn gen_module_macro(
    input: &DeriveInput,
    ident: &syn::Ident,
    struct_type_exports: &[(usize, Type, bool)],
    needs_family: bool,
) -> TokenStream2 {
    let macro_name = unique_macro_name(input, ident);
    let vis = &input.vis;
    let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
    // With their defaults: an import can omit the args of the trailing params that have one.
    let params = input.generics.params.iter().collect::<Vec<_>>();
    // `init!` normally makes each listed module available by reference. An
    // explicit self-reference export already provides it (also through `use`
    // aliases, since this check happens in the module's own scope).
    let args = input.generic_keys();
    let module_key = if args.is_empty() {
        tokens_key(&quote!(#ident))
    } else {
        tokens_key(&quote!(#ident<#(#args),*>))
    };
    let exports_self_ref = struct_type_exports.iter().any(|(_, ty, _)| {
        let Type::Reference(r) = ty else { return false };
        let inner = &r.elem;
        let key = tokens_key(&quote!(#inner));
        r.mutability.is_none() && (key == "Self" || key == module_key)
    });
    let implicit_ref = (!exports_self_ref).then(|| quote!(#d(#d item)*));
    let has_default = |p: &GenericParam| match p {
        GenericParam::Type(t) => t.default.is_some(),
        GenericParam::Const(c) => c.default.is_some(),
        GenericParam::Lifetime(_) => false,
    };
    let required_count = params
        .iter()
        .rposition(|p| !has_default(p))
        .map_or(0, |i| i + 1);
    // Lets the module's field exports find this module in the importing provider, even when they
    // cannot name all of the module's generic params: the provider implements
    // `nject::ImportFamily` for it, which it can only do once per module (`family` identifies it).
    let family_entry = if needs_family {
        let family = macro_name.to_string();
        quote! {
            {
                family = [#family],
                field = [#d(#d __nject_field)*],
                module = [#d(#d __nject_module_ty)*],
            }
        }
    } else {
        quote! {}
    };
    // One arm per number of generic args the import can write, from all of them to the required
    // ones.
    let arms = (required_count..=params.len()).rev().map(|arg_count| {
        let patterns = params[..arg_count].iter().enumerate().map(|(i, p)| {
            let var_name = format_ident!("__nject_g{}", i);
            match p {
                GenericParam::Lifetime(_) => quote! { #d #var_name:lifetime },
                GenericParam::Type(_) => quote! { #d #var_name:ty },
                GenericParam::Const(_) => quote! { #d #var_name:expr },
            }
        });
        let trailing_comma = match arg_count {
            0 => quote! {},
            _ => quote! { #d(,)? },
        };
        // Each export is named by the provider through
        // `<Module as nject::Export<'prov, N, Provider>>::Ty`, so its type is resolved in the
        // module's scope. The written type, with the import's generic args, is only used as a key
        // to merge the exports of the same type. `uses_import` tells whether the key uses tokens
        // written where the module is imported (see `finalize::group_sources`).
        let substitution = Substitution::import_args(&params, arg_count);
        // The metavariables of the import's type and const args, and of the module type (`Self`),
        // written where the module is imported. Lifetimes don't have paths.
        let import_vars = params[..arg_count]
            .iter()
            .enumerate()
            .filter(|(_, p)| !matches!(p, GenericParam::Lifetime(_)))
            .map(|(i, _)| format!("__nject_g{i}"))
            .chain(["__nject_module_ty".to_owned()])
            .collect::<Vec<_>>();
        let export_entries = struct_type_exports.iter().map(|(index, ty, borrows)| {
            let index = proc_macro2::Literal::usize_unsuffixed(*index);
            let key = substitute_generics(quote!(#ty), &substitution);
            let uses_import = uses_vars(&key, &import_vars);
            quote! {
                {
                    field = [#d(#d __nject_field)*],
                    module = [#d(#d __nject_module_ty)*],
                    index = [#index],
                    key = [#key],
                    uses_import = [#uses_import],
                    borrows = [#borrows],
                }
            }
        });
        // Calls the next macro of the import chain, with this module's exports: the next imported
        // module, or `nject::__nject_finalize_imports` (always last). Calling it directly, rather
        // than through a dispatching macro, keeps the macro nesting to one level per import. The
        // entries after `exports` are the provider's (ex: its `#[provide]`s), passed on as is.
        quote! {
            (
                @nject_collect
                next = [
                    (
                        #d __nject_next_macro:path,
                        [#d(#d __nject_next_field:tt)*],
                        [#d(#d __nject_next_ty:tt)*],
                        [#d(#d __nject_next_args:tt)*]
                    )
                    #d(, (#d(#d __nject_remaining:tt)*))*
                ],
                field = [#d(#d __nject_field:tt)*],
                module_ty = [#d(#d __nject_module_ty:tt)*],
                module_args = [#(#patterns),* #trailing_comma],
                exports = [#d(#d __nject_exports:tt)*],
                #d(#d __nject_rest:tt)*
            ) => {
                #d __nject_next_macro! {
                    @nject_collect
                    next = [#d((#d(#d __nject_remaining)*)),*],
                    field = [#d(#d __nject_next_field)*],
                    module_ty = [#d(#d __nject_next_ty)*],
                    module_args = [#d(#d __nject_next_args)*],
                    exports = [ #d(#d __nject_exports)* #(#export_entries)* #family_entry ],
                    #d(#d __nject_rest)*
                }
            };
        }
    });
    // Without these arms, a generic module imported without its generic args (ex: `Module`
    // instead of `Module<'a>`), or with args that don't match its params, fails with
    // "no rules expected ...".
    let wrong_args_arms = if params.is_empty() {
        quote! {}
    } else {
        let name = |p: &GenericParam| match p {
            GenericParam::Lifetime(l) => l.lifetime.to_string(),
            GenericParam::Type(t) => t.ident.to_string(),
            GenericParam::Const(c) => c.ident.to_string(),
        };
        let required = params[..required_count]
            .iter()
            .map(|p| name(p))
            .collect::<Vec<_>>()
            .join(", ");
        let declared = params
            .iter()
            .map(|p| match p {
                GenericParam::Type(t) => match &t.default {
                    Some((_, ty)) => format!("{} = {}", t.ident, quote!(#ty)),
                    None => name(p),
                },
                GenericParam::Const(c) => match &c.default {
                    Some((_, expr)) => format!("{} = {}", c.ident, quote!(#expr)),
                    None => name(p),
                },
                GenericParam::Lifetime(_) => name(p),
            })
            .collect::<Vec<_>>()
            .join(", ");
        // Only when args are required: otherwise, the arm without args matches.
        let missing_args_arm = if required_count == 0 {
            quote! {}
        } else {
            let message = format!(
                "`{ident}` is generic: write its generic arguments where it is imported, ex: `{ident}<{required}>`"
            );
            quote! {
                (
                    @nject_collect
                    next = [#d(#d __nject_next:tt)*],
                    field = [#d(#d __nject_field:tt)*],
                    module_ty = [#d(#d __nject_module_ty:tt)*],
                    module_args = [],
                    #d(#d __nject_rest:tt)*
                ) => {
                    ::core::compile_error!(#message);
                };
            }
        };
        let message = format!(
            "the generic arguments of `{ident}` don't match its generic parameters: `{ident}<{declared}>`"
        );
        quote! {
            #missing_args_arm
            (@nject_collect #d(#d __nject_rest:tt)*) => {
                ::core::compile_error!(#message);
            };
        }
    };
    quote! {
        // `crate` can appear in the merge keys: they are only compared as text.
        #[allow(clippy::crate_in_macro_def)]
        #[allow(non_local_definitions)]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! #macro_name {
            (@nject_implicit_ref #d(#d item:tt)*) => { #implicit_ref };
            #(#arms)*
            #wrong_args_arms
        }
        #[allow(non_local_definitions)]
        #[allow(unused_imports)]
        #[doc(hidden)]
        #vis use #macro_name as #ident;
    }
}

/// The macro of a module whose attributes are invalid: it exports nothing, and passes the import
/// chain on to the next module. Without it, the providers importing the module would add
/// misleading errors ("cannot find macro").
pub(crate) fn gen_fallback_macro(input: &DeriveInput) -> TokenStream2 {
    let ident = &input.ident;
    let macro_name = unique_macro_name(input, ident);
    let vis = &input.vis;
    let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
    quote! {
        #[allow(non_local_definitions)]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! #macro_name {
            (@nject_implicit_ref #d(#d item:tt)*) => { #d(#d item)* };
            (
                @nject_collect
                next = [
                    (
                        #d __nject_next_macro:path,
                        [#d(#d __nject_next_field:tt)*],
                        [#d(#d __nject_next_ty:tt)*],
                        [#d(#d __nject_next_args:tt)*]
                    )
                    #d(, (#d(#d __nject_remaining:tt)*))*
                ],
                field = [#d(#d __nject_field:tt)*],
                module_ty = [#d(#d __nject_module_ty:tt)*],
                module_args = [#d(#d __nject_module_args:tt)*],
                #d(#d __nject_rest:tt)*
            ) => {
                #d __nject_next_macro! {
                    @nject_collect
                    next = [#d((#d(#d __nject_remaining)*)),*],
                    field = [#d(#d __nject_next_field)*],
                    module_ty = [#d(#d __nject_next_ty)*],
                    module_args = [#d(#d __nject_next_args)*],
                    #d(#d __nject_rest)*
                }
            };
        }
        #[allow(non_local_definitions)]
        #[allow(unused_imports)]
        #[doc(hidden)]
        #vis use #macro_name as #ident;
    }
}

/// The name of the module's `#[macro_export]` macro, unique in the crate.
///
/// It hashes the struct tokens and the span's debug output, which includes the macro expansion it
/// comes from, unlike `Span::file/line/column`: identical modules generated by a declarative macro
/// share their source location (see the `define_identical_module` test).
///
/// Identical modules generated in the same expansion (ex: in a `$(...)*` repetition) share their
/// span too. They are told apart by their order: a crate's macros are expanded in order, by a
/// single process. The count of each name is kept for the life of the process: one entry per
/// distinct module, even in a long-lived process expanding the same module again (ex:
/// rust-analyzer), where the suffix only grows.
fn unique_macro_name(input: &DeriveInput, ident: &syn::Ident) -> syn::Ident {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::{LazyLock, Mutex};
    static GENERATED: LazyLock<Mutex<HashMap<u64, usize>>> = LazyLock::new(Default::default);
    let hash = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        quote!(#input).to_string().hash(&mut h);
        format!("{:?}", ident.span().unwrap()).hash(&mut h);
        h.finish()
    };
    let previous = {
        let mut generated = GENERATED.lock().unwrap_or_else(|e| e.into_inner());
        let count = generated.entry(hash).or_insert(0);
        *count += 1;
        *count - 1
    };
    match previous {
        0 => format_ident!("__nject_module_{}_{:016x}", ident, hash),
        n => format_ident!("__nject_module_{}_{:016x}_{}", ident, hash, n),
    }
}
