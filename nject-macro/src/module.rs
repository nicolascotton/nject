use crate::core::{
    DeriveInput, FactoryExpr, FieldFactoryExpr, error, provided_type, with_lint_attrs,
};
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
    // (export index, written type) for each struct export, in declaration order. Exports aren't
    // merged in the module: providers compare their types.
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
    let type_param_idents = generic_params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(&t.ident),
            _ => None,
        })
        .collect::<Vec<_>>();
    // `Self` in export types is the module: they are only used in impls on the module. The impls
    // are keyed by the export index `N` (from 1): their types alone could overlap for some generic
    // args (ex: `T` and `u8` exported by a `Module<T>`).
    let struct_export_outputs = struct_exports.iter().zip(&struct_type_exports).map(|(export, (index, ty))| {
        let (inputs, value) = match export {
            ExportStructInput::TypeExpr(_, v) => (&[][..], v),
            ExportStructInput::TypeExprFact(_, i, v) => (&i[..], v),
        };
        let prov_types = inputs.iter().map(|i| provided_type(&i.ty));
        let index = proc_macro2::Literal::usize_unsuffixed(*index);
        quote! {
            impl<'prov, #(#generic_params,)*NjectProvider> ::nject::RefInjectable<'prov, #index, #ty, NjectProvider> for #ident<#(#generic_keys),*>
                where
                    NjectProvider: #(::nject::Provider<'prov, #prov_types>)+*, #where_predicates
            {
                #[inline]
                fn inject(&'prov self, provider: &'prov NjectProvider) -> #ty {
                    #(let #inputs = provider.provide();)*
                    #value
                }
            }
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
                    #(#type_param_idents: 'prov,)*
                    #where_predicates
            {
                type Tree = #tree;
            }
        }
    };

    let generated = with_lint_attrs(
        &input,
        quote! {
            #(#struct_export_outputs)*
            #exports_tree_output
            #(#export_outputs)*
            #family_output
        },
    );
    // The struct without its exports, which are read: rustc would otherwise resolve each one as a
    // helper attribute, one level of macro recursion each (the limit is 128 by default).
    let mut emitted: syn::DeriveInput = (*input).clone();
    emitted.attrs.retain(|a| !a.path().is_ident("export"));
    let output = quote! {
        #[derive(::nject::ModuleHelperAttr)]
        #[allow(clippy::duplicated_attributes)]
        #emitted
        #generated
    };
    Ok(output.into())
}

/// The index of the first struct export, in `nject::RefInjectable`: from 1, the number of an
/// `nject::Leaf` of the module's `nject::ModuleExports` tree, where `0` means "no export".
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
        if expr.qself.is_none()
            && let Some(ident) = expr.path.get_ident()
        {
            self.missing.remove(&ident.to_string());
        }
    }
}

/// What a module whose attributes are invalid gets: no exports. Without them, the providers
/// importing the module would add misleading errors.
pub(crate) fn gen_fallback_impls(input: &DeriveInput) -> TokenStream2 {
    let ident = &input.ident;
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.generics.where_clause.as_ref().map(|w| &w.predicates);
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
    }
}
