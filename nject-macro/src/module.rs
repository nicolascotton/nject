use crate::core::{DeriveInput, FactoryExpr, FieldFactoryExpr, error, type_key::tokens_key};
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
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
}
impl Parse for ExportStructInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let parsed_type = input.parse()?;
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

pub(crate) fn handle_module(_attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<DeriveInput>(item)?;
    input.ensure_struct("module", None)?;
    let ident = &input.ident;
    let fields = input.fields().iter().collect::<Vec<_>>();
    let struct_exports = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("export"))
        .map(|a| {
            a.parse_args::<ExportStructInput>().map_err(|e| {
                error::combine(
                    syn::Error::new(a.span(), "Unable to parse struct export attribute."),
                    e,
                )
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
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
        ExportStructInput::TypeExpr(t, _) => t.to_owned(),
        ExportStructInput::TypeExprFact(t, _, _) => t.to_owned(),
    };
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    // Exports aren't merged in the module: providers compare their types. The position `N` (from
    // 1) of an export is the index of the module's `nject::Export<'prov, N, Provider>` impl.
    let struct_export_groups = struct_exports
        .iter()
        .map(|export| ((), vec![export]))
        .collect::<Vec<_>>();
    // (export index, written type) for each struct export, in declaration order.
    let struct_type_exports = struct_exports
        .iter()
        .enumerate()
        .map(|(index, export)| (index + EXPORT_INDEX_START, export_type(export)))
        .collect::<Vec<_>>();

    let lifetime_keys = input.lifetime_keys();

    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    let export_type_params = generic_params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(&t.ident),
            _ => None,
        })
        .collect::<Vec<_>>();
    let struct_export_outputs = struct_export_groups
        .iter()
        .enumerate()
        .map(|(export_index, (_, exports))| {
            // `Self` in export types is the module: they are only used in impls on the module.
            let group_ty = export_type(exports[0]);
            let values = exports.iter().map(|e| {
                let (ty, inputs, value) = match e.to_owned().to_owned() {
                    ExportStructInput::TypeExpr(t, v) => (t, vec![], v),
                    ExportStructInput::TypeExprFact(t, i, v) => (t, i, v),
                };
                (ty, inputs, value)
            }).collect::<Vec<_>>();
            let iter_match_outputs = values.iter().enumerate().map(|(index,(_, inputs, value))| {
                quote! {
                    #index => {
                        #(let #inputs = provider.provide();)*
                        #value
                    },
                }
            });
            let prov_types = values.iter().flat_map(|(_, inputs, _)| inputs.iter().map(|i| &i.ty));
            let ty = &group_ty;
            // The impls are keyed by the export index: their types alone could overlap for some
            // generic args (ex: `T` and `u8` exported by a `Module<T>`).
            let export_index = proc_macro2::Literal::usize_unsuffixed(export_index + EXPORT_INDEX_START);
            let iter_output = quote! {
                impl<'prov, #(#generic_params,)*NjectProvider> ::nject::RefIterable<'prov, #export_index, #ty, NjectProvider> for #ident<#(#generic_keys),*>
                    where
                        NjectProvider: #(::nject::Provider<'prov, #prov_types>)+*, #where_predicates
                {
                    #[inline]
                    fn inject(&'prov self, provider: &'prov NjectProvider, index: usize) -> #ty {
                        match index {
                            #( #iter_match_outputs )*
                            _ => ::core::unreachable!("Invalid index {index}"),
                        }
                    }
                }
            };

            let (_, inputs, value) = values.last().unwrap();
            let ty = &group_ty;
            let prov_types = inputs.iter().map(|i| &i.ty);
            quote!{
                impl<'prov, #(#generic_params,)*NjectProvider> ::nject::RefInjectable<'prov, #export_index, #ty, NjectProvider> for #ident<#(#generic_keys),*>
                    where
                        NjectProvider: #(::nject::Provider<'prov, #prov_types>)+*, #where_predicates
                {
                    #[inline]
                    fn inject(&'prov self, provider: &'prov NjectProvider) -> #ty {
                        #(let #inputs = provider.provide();)*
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
        let ref_prefix = if let Type::Reference(r) = &field.ty {
            let lifetime = &r.lifetime;
             quote! { &#lifetime }
        } else {
            quote! { &'prov }
        };
        let inputs = attrs.iter().map(|a| match a.meta {
            syn::Meta::Path(_) => ExportFieldInput::Type(field.ty.to_owned()),
            // Validated in `handle_module`.
            _ => a.parse_args::<ExportFieldInput>().unwrap()
        });
        let index = syn::Index::from(*i);
    	let field_key = match &field.ident {
    		Some(i) => quote!{ #i },
    		None => quote!{ #index },
    	};
        let outputs = inputs.map(|input| -> (TokenStream2, bool) {
            let ty = match &input {
                ExportFieldInput::None =>  match &field.ty {
                    Type::Reference(r) => {
                        let inner_ty = &r.elem;
                        quote! { #ref_prefix #inner_ty }
                    },
                    _ => {
                        let ty = &field.ty;
                        quote! { #ref_prefix #ty }
                    },
                },
                ExportFieldInput::Type(t) => match t {
                    Type::Reference(r) => {
                        let inner_ty = &r.elem;
                        quote! { #ref_prefix #inner_ty }
                    },
                    _ => quote! { #ref_prefix #t },
                },
                ExportFieldInput::TypeExpr(t, _, _) => quote! { #t },
            };

            let written_type = match &input {
                ExportFieldInput::None => &field.ty,
                ExportFieldInput::Type(t) | ExportFieldInput::TypeExpr(t, _, _) => t,
            };
            let use_family = needs_import_family(written_type, &constrained_param_names);
            let (provider_bound, module_ref) = if use_family {
                (
                    quote! {
                        NjectProvider: ::nject::ImportFamily<#family_ident, Module = #ident<#(#generic_keys),*>>,
                    },
                    quote! { ::nject::ImportFamily::<#family_ident>::reference(provider) },
                )
            } else {
                (
                    quote! { NjectProvider: ::nject::Import<#ident<#(#generic_keys),*>>, },
                    quote! { ::nject::Import::<#ident<#(#generic_keys),*>>::reference(provider) },
                )
            };
            let body = match &input {
                ExportFieldInput::TypeExpr(_, i, e) => {
                    let ref_prefix = match & field.ty {
                        Type::Reference(_) => quote!{},
                        _ => quote!{&},
                    };
                    quote!{
                        let #i = #ref_prefix #module_ref. #field_key;
                        #e
                    }
                },
                _ if matches!(field.ty, Type::Reference(_)) => quote!{ #module_ref. #field_key },
                _ => quote!{ & #module_ref. #field_key }
            };
            let output = quote! {
                #[allow(non_local_definitions)]
                impl<'prov, #(#generic_params,)*NjectProvider> ::nject::Injectable<'prov, NjectProvider> for #ty
                    where
                        #(#lifetime_keys: 'prov,)*
                        #(#type_param_idents: 'prov,)*
                        #provider_bound #where_predicates
                {
                    #[inline]
                    fn inject(provider: &'prov NjectProvider) -> #ty {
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
        // Each module is a family: providers find the module of any family they import (see
        // `nject::ImportFamily`), without knowing whether it needs one.
        quote! {
            impl<#(#generic_params),*> ::nject::ModuleFamily for #ident<#(#generic_keys),*>
                where #where_predicates
            {
                type Family = Self;
            }
        }
    };

    // The provider gets the struct exports through their tree.
    let exports_tree_output = {
        let tree = match struct_type_exports.is_empty() {
            true => quote! { ::nject::Empty },
            false => export_tree(
                &struct_type_exports
                    .iter()
                    .map(|(index, ty)| {
                        let index = proc_macro2::Literal::usize_unsuffixed(*index);
                        quote! { ::nject::Leaf<#ty, #index> }
                    })
                    .collect::<Vec<_>>(),
            ),
        };
        quote! {
            impl<'prov, #(#generic_params,)*NjectProvider> ::nject::ModuleExports<'prov, NjectProvider> for #ident<#(#generic_keys),*>
                where
                    #(#lifetime_keys: 'prov,)*
                    #(#export_type_params: 'prov,)*
                    #where_predicates
            {
                type Tree = #tree;
            }
        }
    };

    // Generate the macro_rules! for this module
    let module_macro_output = gen_module_macro(&input, ident, &struct_type_exports);

    let output = quote! {
        #[derive(::nject::ModuleHelperAttr)]
        #[allow(clippy::duplicated_attributes)]
        #input
        #(#struct_export_outputs)*
        #exports_tree_output
        #(#export_outputs)*
        #family_output
        #module_macro_output
    };
    Ok(output.into())
}

/// The index of the first struct export, in `nject::RefInjectable` and `nject::RefIterable`: from 1, the number of an `nject::Leaf` of the module's
/// `nject::ModuleExports` tree, where `0` means "no export".
const EXPORT_INDEX_START: usize = 1;

/// Balanced `nject::Node`s of the leaves (not empty): the depth of the type comparisons grows with
/// the logarithm of the number of exports.
pub(crate) fn export_tree(leaves: &[TokenStream2]) -> TokenStream2 {
    match leaves {
        [leaf] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            let (left, right) = (export_tree(left), export_tree(right));
            quote! { ::nject::Node<#left, #right> }
        }
    }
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

/// Generate the module's `macro_rules!`, which `init!` calls to know whether the module exports
/// a reference to itself: `init!` gives one for each module that doesn't.
///
/// The `#[macro_export]` name is unique per definition (hash of the struct tokens and its
/// location) so modules sharing a name never collide at the crate root. The macro is then
/// re-imported under the struct's own name: types and macros live in different namespaces,
/// so the macro is reachable through any path (including re-exports) that names the struct.
fn gen_module_macro(
    input: &DeriveInput,
    ident: &syn::Ident,
    struct_type_exports: &[(usize, Type)],
) -> TokenStream2 {
    let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
    // An explicit self-reference export already provides it (also through `use` aliases, since
    // this check happens in the module's own scope).
    let args = input.generic_keys();
    let module_key = if args.is_empty() {
        tokens_key(&quote!(#ident))
    } else {
        tokens_key(&quote!(#ident<#(#args),*>))
    };
    let exports_self_ref = struct_type_exports.iter().any(|(_, ty)| {
        let Type::Reference(r) = ty else { return false };
        let inner = &r.elem;
        let key = tokens_key(&quote!(#inner));
        r.mutability.is_none() && (key == "Self" || key == module_key)
    });
    let implicit_ref = (!exports_self_ref).then(|| quote!(#d(#d item)*));
    gen_macro(input, ident, implicit_ref)
}

/// The `macro_rules!` of a module, and its import under the struct's name, giving `implicit_ref`
/// to `init!`.
fn gen_macro(
    input: &DeriveInput,
    ident: &syn::Ident,
    implicit_ref: Option<TokenStream2>,
) -> TokenStream2 {
    let macro_name = unique_macro_name(input, ident);
    let vis = &input.vis;
    let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
    quote! {
        #[allow(non_local_definitions)]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! #macro_name {
            (@nject_implicit_ref #d(#d item:tt)*) => { #implicit_ref };
        }
        #[allow(non_local_definitions)]
        #[allow(unused_imports)]
        #[doc(hidden)]
        #vis use #macro_name as #ident;
    }
}

/// What a module whose attributes are invalid gets: no exports, and a macro for `init!`. Without
/// them, the providers importing the module would add misleading errors.
pub(crate) fn gen_fallback_macro(input: &DeriveInput) -> TokenStream2 {
    let ident = &input.ident;
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.generics.where_clause.as_ref().map(|w| &w.predicates);
    let d = proc_macro2::Punct::new('$', proc_macro2::Spacing::Alone);
    let macro_output = gen_macro(input, ident, Some(quote!(#d(#d item)*)));
    quote! {
        impl<'prov, #(#generic_params,)*NjectProvider> ::nject::ModuleExports<'prov, NjectProvider> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            type Tree = ::nject::Empty;
        }

        impl<#(#generic_params),*> ::nject::ModuleFamily for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            type Family = Self;
        }

        #macro_output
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
