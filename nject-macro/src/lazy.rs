//! The `#[lazy]` fields of providers, modules and scopes: a `Lazy<T>` giving `&T`, created by the
//! attribute's factory on the first request (see `nject::Lazy`).

use crate::core::{Factory, elide_to_prov, error};
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Attribute, Field, GenericArgument, PathArguments, Type, spanned::Spanned};

/// A `#[lazy]` field.
pub(crate) struct LazyField {
    /// Its index among the fields of its struct.
    pub index: usize,
    /// The type it gives: `&T`, for its `Lazy<T>`, with elided lifetimes at the provider borrow
    /// (see `elide_to_prov`).
    pub ty: Type,
    /// The factory of the attribute. A bare `#[lazy]` takes `T`, and gives it back.
    pub factory: Factory,
}

impl LazyField {
    /// The factory inputs: their bindings (`pattern: type`), and their types.
    pub fn inputs(&self) -> impl Iterator<Item = (TokenStream, TokenStream)> + '_ {
        self.factory
            .inputs
            .iter()
            .map(|input| (input.to_token_stream(), input.ty.to_token_stream()))
    }

    /// The value it gives, with its field at `path` (ex: `self.db`) and its inputs' `values`: the
    /// value cached in the field, created with the factory on the first call. The inputs are only
    /// resolved then, in the closure. A method of `nject::Lazy` rather than of the field, so that
    /// a field of another type named `Lazy` is reported as one.
    pub fn value(&self, path: &TokenStream, values: &[TokenStream]) -> TokenStream {
        let bindings = self.factory.inputs.iter();
        let body = &self.factory.body;
        quote! {
            ::nject::Lazy::get_or_init(&#path, move || {
                #(let #bindings = #values;)*
                #body
            })
        }
    }
}

/// The `T` of a `Lazy<T>` field type, as written: the type argument of a path ending in `Lazy`. The
/// macros can't resolve types: `nject::Lazy` is recognized by its name.
pub(crate) fn lazy_inner_type(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Paren(p) => lazy_inner_type(&p.elem),
        Type::Group(g) => lazy_inner_type(&g.elem),
        Type::Path(p) if p.qself.is_none() => {
            let segment = p.path.segments.last()?;
            match &segment.arguments {
                PathArguments::AngleBracketed(args)
                    if segment.ident == "Lazy" && args.args.len() == 1 =>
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

/// Whether a field is `#[lazy]`, with a `Lazy<T>` type: an injectable creates it empty (see
/// `uninit`). Another type is reported by its provider or module.
pub(crate) fn is_lazy(field: &Field) -> bool {
    lazy_attrs(field).next().is_some() && lazy_inner_type(&field.ty).is_some()
}

/// The value of a `#[lazy]` field created with its struct: empty, its value created on first use.
pub(crate) fn uninit() -> Factory {
    syn::parse_quote!(::nject::Lazy::uninit())
}

fn lazy_attrs(field: &Field) -> impl Iterator<Item = &Attribute> {
    field.attrs.iter().filter(|a| a.path().is_ident("lazy"))
}

/// Rejects `#[lazy]` on a struct: it goes on its fields.
pub(crate) fn ensure_on_fields(attrs: &[Attribute]) -> syn::Result<()> {
    match attrs.iter().find(|a| a.path().is_ident("lazy")) {
        Some(attr) => Err(syn::Error::new(
            attr.span(),
            "`#[lazy]` goes on a field of type `Lazy<T>`, not on a struct",
        )),
        None => Ok(()),
    }
}

/// The `#[lazy]` fields of a provider, a module or a scope, validated.
pub(crate) fn lazy_fields(fields: &[&Field]) -> syn::Result<Vec<LazyField>> {
    let mut lazy_fields = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let mut attrs = lazy_attrs(field);
        let Some(attr) = attrs.next() else {
            continue;
        };
        if let Some(second) = attrs.next() {
            return Err(syn::Error::new(
                second.span(),
                "a field can have only one `#[lazy]`: it caches one value",
            ));
        }
        let Some(inner) = lazy_inner_type(&field.ty) else {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "`#[lazy]` needs a field of type `Lazy<T>`: it gives `&T`, created on first use",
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
        let factory = match &attr.meta {
            syn::Meta::Path(_) => {
                syn::parse_quote!(|__nject_lazy_value: #inner| __nject_lazy_value)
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
        lazy_fields.push(LazyField {
            index,
            ty: elide_to_prov(&reference),
            factory,
        });
    }
    Ok(lazy_fields)
}
