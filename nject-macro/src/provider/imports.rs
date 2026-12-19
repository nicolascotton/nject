//! Validate import fields and emit the access paths for root and scope slots.
use crate::core::{fresh_ident, member};
use proc_macro2::TokenTree;
use quote::{ToTokens, format_ident, quote};
use syn::{Field, GenericParam, Ident, Member, Type};

pub(crate) fn import_indexes(fields: &[&Field]) -> syn::Result<Vec<usize>> {
    let mut indexes = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let mut imported = false;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("import")) {
            crate::core::ensure_path_only_attr(attr, "import")?;
            imported = true;
        }
        if imported {
            indexes.push(i);
        }
    }
    Ok(indexes)
}

pub(crate) struct ImportedModule {
    /// The module type, through its alias if it is concrete (see `ImportAlias`).
    pub ty: proc_macro2::TokenStream,
    /// The path of its field from `self`.
    pub path: proc_macro2::TokenStream,
}

/// The `nject::ImportAt` impls of a provider's `#[import]` fields, with the module types and
/// field paths its other impls use (see `ImportAlias`).
pub(crate) fn gen_imports_for_import_attr(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields: &[&Field],
    import_attr_indexes: &[usize],
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<ImportedModule>)> {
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
        modules.push(ImportedModule {
            ty: alias.module,
            path: member.to_token_stream(),
        });
    }
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    outputs.extend(gen_import_impls(
        &provider_type,
        generic_params,
        where_predicates,
        &modules,
    ));
    Ok((outputs, modules))
}

/// The subscribers of a provider or scope (`self_type`, see `nject::__private::Subscriptions`): those
/// of its imported `modules`, in import order, then the provider's own, `own`, whose events
/// `events_key` gives (see `crate::subscribe::own_events`).
pub(crate) fn gen_subscriptions(
    self_type: &proc_macro2::TokenStream,
    generic_params: &[&GenericParam],
    where_predicates: &proc_macro2::TokenStream,
    modules: &[ImportedModule],
    own: &[syn::Path],
    events_key: &Ident,
) -> proc_macro2::TokenStream {
    let module_tys = modules.iter().map(|m| &m.ty);
    let event =
        crate::subscribe::event_param(&quote! { #self_type #(#generic_params)* #(#module_tys)* });
    let (lists, mut bounds): (Vec<_>, Vec<_>) = modules
        .iter()
        .map(|m| crate::subscribe::module_list(&m.ty, &event))
        .unzip();
    let list = crate::subscribe::raw_list(lists, own, events_key);
    // Each module's subscribers once, at their first place (see `nject::__private::Dedup`): a
    // bound, which rustc checks where an event is published, like those of the imports. In a
    // `Both`: a list is never a projection alone (see `crate::subscribe::list`).
    bounds.push(quote! { #list: ::nject::__private::Dedup, });
    let list = quote! {
        ::nject::__private::Both<
            <#list as ::nject::__private::Dedup>::Output,
            ::nject::__private::Nil,
        >
    };
    crate::subscribe::list_impl(
        quote!(Subscriptions),
        self_type,
        generic_params,
        &event,
        &bounds,
        where_predicates,
        &list,
    )
}

/// The `nject::__private::ImportAt` impls of a provider or scope (`self_type`), iterating over the
/// exports of its imports, keyed by field number from 1 so generic or overlapping imports never
/// conflict in coherence.
fn gen_import_impls(
    self_type: &proc_macro2::TokenStream,
    generic_params: &[&GenericParam],
    where_predicates: &proc_macro2::TokenStream,
    modules: &[ImportedModule],
) -> Vec<proc_macro2::TokenStream> {
    let module_tys = modules.iter().map(|m| &m.ty);
    let names = quote! { #self_type #(#generic_params)* #where_predicates #(#module_tys)* };
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    let acc = fresh_ident(format_ident!("NjectAcc"), &names);
    let rev = fresh_ident(format_ident!("NJECT_REVERSE"), &names);
    let requester = fresh_ident(format_ident!("NjectRequester"), &names);
    let position = fresh_ident(format_ident!("NJECT_POSITION"), &names);
    let local = fresh_ident(format_ident!("NJECT_LOCAL_ONLY"), &names);
    let leaves = modules
        .iter()
        .enumerate()
        .map(|(i, module)| {
            let n = i + 1;
            let ty = &module.ty;
            quote!(::nject::__private::PriorImport<#ty,#n>)
        })
        .collect::<Vec<_>>();
    let tree = crate::module::export_tree(&leaves);
    let prefix = quote!(::nject::__private::Prefix<#tree,#position>);
    let iterate = quote!(::nject::__private::IterateTree<'prov,#requested,#requester>);
    let earlier = (!modules.is_empty()).then(|| quote! {
        impl<'prov, #(#generic_params,)* #requested, #requester, const #position: usize> ::nject::__private::EarlierImports<'prov, #requested, #requester, #position> for #self_type
            where #prefix: #iterate, #where_predicates {
            const COUNT: usize = <#prefix as #iterate>::COUNT;
            #[inline]
            fn earlier_import(requester: &'prov #requester, index: usize) -> ::core::option::Option<#requested> {
                <#prefix as #iterate>::nth(requester, index)
            }
        }
        impl<'prov, #(#generic_params,)* #requested, const #position: usize, const #local: bool> ::nject::__private::Earlier<'prov, #requested, ::nject::__private::Number<#position>, #local> for #self_type
            where Self: ::nject::__private::EarlierImports<'prov, #requested, Self, #position>, #where_predicates {
            const COUNT: usize = <Self as ::nject::__private::EarlierImports<'prov, #requested, Self, #position>>::COUNT;
            #[inline]
            fn earlier(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <Self as ::nject::__private::EarlierImports<'prov, #requested, Self, #position>>::earlier_import(self, index)
            }
        }
    });
    modules
        .iter()
        .enumerate()
        .map(|(index, ImportedModule { ty: module, path, .. })| {
            let number = proc_macro2::Literal::usize_unsuffixed(index + 1);
            // See the `ProvideAt` impls of the imports in `gen_sources` for `AsModule<&'prov ()>`.
            let as_module = quote! { <#module as ::nject::__private::AsModule<&'prov ()>> };
            let iterate = quote! { ::nject::__private::IterateModule<'prov, #requested, #self_type, ::nject::__private::Number<#number>> };
            let via = quote! { ::nject::__private::IterateModule<'prov, #requested, #requester, ::nject::__private::Number<#number>> };
            quote! {
                impl<'prov, #(#generic_params,)* #requested, #requester> ::nject::__private::ImportVia<'prov, ::nject::__private::At<#number>, #requested, #requester> for #self_type
                    where #where_predicates #module: ::nject::__private::AsModule<&'prov ()>, #as_module::Module: #via,
                {
                    #[inline]
                    fn nth_export_via(&'prov self, requester: &'prov #requester, index: usize) -> ::core::option::Option<#requested> {
                        <#as_module::Module as #via>::nth(#as_module::as_module(&self.#path), requester, index)
                    }
                    #[inline(always)]
                    fn fold_export_via<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, requester:&'prov #requester, range: ::nject::__private::Traversal<#rev>, init:#acc, f:&mut impl ::core::ops::FnMut(#acc,#requested)->#acc)->#acc {
                        <#as_module::Module as #via>::fold(#as_module::as_module(&self.#path), requester, range, init, f)
                    }
                }

                impl<#(#generic_params,)* #requested> ::nject::__private::Mounted<::nject::__private::Number<#number>, #requested> for #self_type
                    where #where_predicates #module: ::nject::__private::AsModule<#requested, Module = #requested>
                {
                    #[inline(always)]
                    fn mounted(&self) -> &#requested {
                        <#module as ::nject::__private::AsModule<#requested>>::as_module(&self.#path)
                    }
                }

                impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ImportAt<'prov, ::nject::__private::At<#number>, #requested> for #self_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #iterate,
                {
                    #[inline]
                    fn nth_export(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                        <#as_module::Module as #iterate>::nth(#as_module::as_module(&self.#path), self, index)
                    }
                    #[inline(always)]
                    fn fold_exports<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                        <#as_module::Module as #iterate>::fold(#as_module::as_module(&self.#path), self, range, init, f)
                    }
                }
            }
        })
        .chain(earlier)
        .collect()
}

/// The module of an imported field, as the generated impls name it: through a hidden type
/// alias rather than repeating the type, so that an invalid type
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
        // Check a concrete borrowed module at the declaration, even when the borrow itself
        // names a generic lifetime. `AsModule` checks references hidden by aliases or generics.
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
                module: field_ty.to_token_stream(),
                definition: quote! {},
            };
        }
        let check_borrow = matches!(field_ty, Type::Reference(_)).then(|| {
            quote! {
                fn borrow<M: ::nject::__private::BorrowableModule>() {}
                let _ = borrow::<<#ident as ::nject::__private::AsModule>::Module>;
            }
        });
        Self {
            module: quote! { #ident },
            // The lints of the module type are reported for the struct field: not twice.
            definition: quote! {
                #[doc(hidden)]
                #[allow(non_camel_case_types, unused_qualifications)]
                type #ident = #module;

                // Reject a concrete non-module at its declaration even if nothing is requested.
                // A parameterized import is checked when its exports are selected.
                const _: () = {
                    fn check<M: ::nject::__private::AsModule>() {}
                    let _ = check::<#ident>;
                    #check_borrow
                };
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

pub(super) struct GenUnifiedScopeImportsInput<'a> {
    /// The scope's provider.
    pub(super) root_ident: &'a Ident,
    pub(super) scope_ident: &'a Ident,
    pub(super) scope_generic_params: &'a [&'a GenericParam],
    pub(super) scope_generic_keys: &'a [proc_macro2::TokenStream],
    pub(super) where_predicates: &'a proc_macro2::TokenStream,
    pub(super) root_path: &'a syn::Index,
    pub(super) root_fields: &'a [&'a Field],
    pub(super) root_import_attr_indexes: &'a [usize],
    pub(super) scope_fields: &'a [&'a Field],
    pub(super) scope_import_field_indexes: &'a [usize],
    /// The root's own subscribers (`#[subscribe]`).
    pub(super) subscriptions: &'a [syn::Path],
}

/// The `nject::__private::ImportAt` impls of a scope, for its root's imports then its own, with the
/// module types of all of them: the scope's `Provider<T>` and `Iterable<T>` impls cover all their
/// exports.
pub(super) fn gen_unified_scope_imports(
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
        subscriptions,
    }: GenUnifiedScopeImportsInput<'_>,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<ImportedModule>)> {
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
        modules.push(ImportedModule {
            ty: alias.module,
            path: quote! { #root_path.#member },
        });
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
        modules.push(ImportedModule {
            ty: alias.module,
            path: member.to_token_stream(),
        });
    }
    let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
    outputs.push(gen_subscriptions(
        &scope_type,
        scope_generic_params,
        where_predicates,
        &modules,
        subscriptions,
        &crate::subscribe::events_key(root_ident, false),
    ));
    outputs.extend(gen_import_impls(
        &scope_type,
        scope_generic_params,
        where_predicates,
        &modules,
    ));
    Ok((outputs, modules))
}
