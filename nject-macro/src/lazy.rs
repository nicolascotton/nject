//! The `#[lazy]` fields of providers, modules and scopes: a `Lazy<T>` or `LazyLock<T>` giving `&T`,
//! created by the attribute's factory on the first request (see `nject::Lazy`).

use crate::core::{Factory, elide_to_prov, error};
use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;
use syn::{Attribute, Field, GenericArgument, PathArguments, Type, spanned::Spanned};

/// A `#[lazy]` field.
pub(crate) struct LazyField {
    /// Its index among the fields of its struct.
    pub index: usize,
    /// The type it gives: `&T`, for its `Lazy<T>` or `LazyLock<T>`, with elided lifetimes at the provider borrow
    /// (see `elide_to_prov`).
    pub ty: Type,
    /// The factory of the attribute. A bare `#[lazy]` takes `T`, and gives it back.
    pub factory: Factory,
}

/// Cache the factory result in the field at `path` (ex: `self.db`). `init` includes the input
/// requests, so even those only run on first use. Call `Cache` to check the field is one of nject's
/// caches: the macros recognize them by name only.
pub(crate) fn value(path: &TokenStream, field_ty: Span, init: TokenStream) -> TokenStream {
    // A field of another type is reported at its type.
    // The field is a path from `self`, which keeps resolving with this span.
    let path = path.clone().into_iter().map(|mut token| {
        token.set_span(field_ty);
        token
    });
    quote_spanned! {field_ty=> ::nject::__private::Cache::get_or_init(&#(#path)*, move || { #init }) }
}

/// The `T` of a `Lazy<T>` or `LazyLock<T>` field type, as written: the type argument of a path
/// ending in one of these names. The macros can't resolve types: see `value`.
pub(crate) fn lazy_inner_type(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Paren(p) => lazy_inner_type(&p.elem),
        Type::Group(g) => lazy_inner_type(&g.elem),
        Type::Path(p) if p.qself.is_none() => {
            let segment = p.path.segments.last()?;
            match &segment.arguments {
                PathArguments::AngleBracketed(args)
                    if (segment.ident == "Lazy" || segment.ident == "LazyLock")
                        && args.args.len() == 1 =>
                {
                    match &args.args[0] {
                        GenericArgument::Type(inner) => Some(inner),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether a field is `#[lazy]`, with a `Lazy<T>` or `LazyLock<T>` type: an injectable creates it empty (see
/// `uninit`). Another type is reported by its provider or module.
pub(crate) fn is_lazy(field: &Field) -> bool {
    lazy_attrs(field).next().is_some() && lazy_inner_type(&field.ty).is_some()
}

/// The value of a `#[lazy]` field created with its struct: empty, its value created on first use.
pub(crate) fn uninit() -> Factory {
    syn::parse_quote!(::nject::__private::Cache::uninit())
}

fn lazy_attrs(field: &Field) -> impl Iterator<Item = &Attribute> {
    field.attrs.iter().filter(|a| a.path().is_ident("lazy"))
}

/// Rejects `#[lazy]` on a struct: it goes on its fields.
pub(crate) fn ensure_on_fields(attrs: &[Attribute]) -> syn::Result<()> {
    match attrs.iter().find(|a| a.path().is_ident("lazy")) {
        Some(attr) => Err(syn::Error::new(
            attr.span(),
            "`#[lazy]` goes on a field of type `Lazy<T>` or `LazyLock<T>`, not on a struct",
        )),
        None => Ok(()),
    }
}

/// The `#[lazy]` fields of a provider, a module or a scope, indexed by field position.
/// Each derive on a dual-role struct sees the other role's bundle, even when empty.
pub(crate) fn lazy_fields(
    fields: &[&Field],
    attrs: &[Attribute],
) -> syn::Result<Vec<Option<LazyField>>> {
    let dual_role = attrs
        .iter()
        .any(|a| a.path().is_ident("__nject_sources") || a.path().is_ident("__nject_exports"));
    let mut lazy_fields = Vec::with_capacity(fields.len());
    for (index, field) in fields.iter().enumerate() {
        let mut attrs = lazy_attrs(field);
        let Some(attr) = attrs.next() else {
            lazy_fields.push(None);
            continue;
        };
        if dual_role {
            return Err(syn::Error::new(
                attr.span(),
                "a struct with `#[lazy]` fields can't be both a provider and a module: each cache needs one owner",
            ));
        }
        if let Some(second) = attrs.next() {
            return Err(syn::Error::new(
                second.span(),
                "a field can have only one `#[lazy]`: it caches one value",
            ));
        }
        let Some(inner) = lazy_inner_type(&field.ty) else {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "`#[lazy]` needs a field of type `Lazy<T>` or `LazyLock<T>`: it gives `&T`, created on first use",
            ));
        };
        for other in &field.attrs {
            let reason = match other.path().get_ident().map(|i| i.to_string()).as_deref() {
                Some(name @ ("provide" | "export")) => format!(
                    "a `#[lazy]` field gives `&T` already: it can't have `#[{name}]`"
                ),
                Some("import") => {
                    "a `#[lazy]` field gives `&T`: it isn't a module to `#[import]`".to_owned()
                }
                Some("inject") => "a `#[lazy]` field is created empty: it can't have `#[inject]`, give the factory to `#[lazy(...)]`".to_owned(),
                Some("arg") => {
                    "an `#[arg]` scope field is given to the scope method: it can't be `#[lazy]`"
                        .to_owned()
                }
                _ => continue,
            };
            return Err(syn::Error::new(other.span(), reason));
        }
        let mut factory: Factory = match &attr.meta {
            // A bare lazy field asks for T verbatim. A qualified alias of T keeps a user type
            // named like a factory input (ex: `All`) from being read as one.
            syn::Meta::Path(_) => {
                let verbatim = ["All", "Previous"]
                    .iter()
                    .any(|name| crate::factory::marker(inner, name).is_some());
                let input: Type = match verbatim {
                    true => syn::parse_quote!(::nject::__private::Verbatim<#inner>),
                    false => inner.clone(),
                };
                syn::parse_quote!(|__nject_lazy_value: #input| __nject_lazy_value)
            }
            _ => attr.parse_args::<Factory>().map_err(|e| {
                error::combine(
                    syn::Error::new(attr.span(), "Unable to parse lazy attribute."),
                    e,
                )
            })?,
        };
        // Errors about the value point at the field's type.
        let reference = syn::parse_quote_spanned!(field.ty.span()=> &#inner);
        if !matches!(attr.meta, syn::Meta::Path(_)) {
            factory.resolve_previous(&reference);
        }
        lazy_fields.push(Some(LazyField {
            index,
            ty: elide_to_prov(&reference),
            factory,
        }));
    }
    Ok(lazy_fields)
}
