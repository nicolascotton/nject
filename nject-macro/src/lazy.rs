//! `#[lazy]` fields: a field of type `Lazy<T>` or `LazyLock<T>` gives `&T`, created on the first
//! request by the factory of the attribute, from the provider owning the field.
use crate::core::{
    InjectExpr, borrow_fn, dedup_bounds, error, input_binding, input_bound, reject_all_of_output,
};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Attribute, Field, GenericArgument, PathArguments, Type, spanned::Spanned};

/// A field marked `#[lazy]`, `#[lazy(value)]` or `#[lazy(|input: Type| value)]`.
pub struct LazyField {
    /// The `T` of `Lazy<T>`: the field gives `&'prov T`.
    pub value_ty: Type,
    /// The factory, or `None` for a bare `#[lazy]`, whose value is requested from the owner.
    factory: Option<InjectExpr>,
    /// The location of the field type, where a field of another type and a reentrant request of a
    /// `LazyLock` are reported.
    span: Span,
}

impl LazyField {
    /// The `#[lazy]` field, if `field` is one. `None` for a field without the attribute.
    pub fn of(field: &Field) -> syn::Result<Option<Self>> {
        let mut attrs = field.attrs.iter().filter(|a| a.path().is_ident("lazy"));
        let Some(attr) = attrs.next() else {
            return Ok(None);
        };
        if let Some(other) = attrs.next() {
            return Err(syn::Error::new_spanned(
                other,
                "a field has a single `#[lazy]`: its value is created once",
            ));
        }
        if let Some(import) = field.attrs.iter().find(|a| a.path().is_ident("import")) {
            return Err(syn::Error::new_spanned(
                import,
                "an imported module can't be `#[lazy]`: it is created with the provider",
            ));
        }
        let Some(value_ty) = lazy_inner_type(&field.ty) else {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "`#[lazy]` needs a field of type `nject::Lazy<T>` or `nject::LazyLock<T>`",
            ));
        };
        let factory = match &attr.meta {
            syn::Meta::Path(_) => None,
            _ => Some(attr.parse_args::<InjectExpr>().map_err(|e| {
                error::combine(
                    syn::Error::new_spanned(attr, "Unable to parse lazy attribute."),
                    e,
                )
            })?),
        };
        let lazy = Self {
            value_ty: value_ty.clone(),
            factory,
            span: field.ty.span(),
        };
        if let Some(factory) = &lazy.factory {
            reject_all_of_output(&factory.inputs, &lazy.output())?;
        }
        Ok(Some(lazy))
    }

    /// The `#[lazy]` fields of a struct, by field index.
    pub fn all<'a>(fields: impl IntoIterator<Item = &'a Field>) -> syn::Result<Vec<Option<Self>>> {
        fields.into_iter().map(Self::of).collect()
    }

    /// The type it gives: `&'prov T`.
    pub fn output(&self) -> Type {
        let value_ty = &self.value_ty;
        syn::parse_quote! { &'prov #value_ty }
    }

    /// Whether its factory requests values from the provider owning the field: a factory with
    /// inputs, or a bare `#[lazy]`.
    pub fn needs_owner(&self) -> bool {
        self.factory.as_ref().is_none_or(|f| !f.inputs.is_empty())
    }

    /// The bounds of `owner_ty`, the provider owning the field, to create the value.
    pub fn owner_bounds(&self, owner_ty: &TokenStream) -> Vec<TokenStream> {
        let bounds = match &self.factory {
            Some(factory) => dedup_bounds(
                factory
                    .inputs
                    .iter()
                    .map(|input| input_bound(input, &quote! { 'prov })),
            ),
            None => {
                let value_fn = borrow_fn(self.value_ty.to_token_stream());
                vec![quote! { ::nject::ProvideInput<'prov, #value_fn> }]
            }
        };
        bounds
            .into_iter()
            .map(|bound| quote! { #owner_ty: #bound, })
            .collect()
    }

    /// The value it gives: the value cached in the field at `cache` (ex: `self.db`), created with
    /// the inputs given by `owner` (of type `owner_ty`) on the first request. The inputs are
    /// requested in the factory, so only on that first request.
    pub fn value(
        &self,
        cache: &TokenStream,
        owner: &TokenStream,
        owner_ty: &TokenStream,
    ) -> TokenStream {
        let init = match &self.factory {
            Some(factory) => {
                let bindings = factory
                    .inputs
                    .iter()
                    .map(|input| input_binding(input, owner, owner_ty, &quote! { 'prov }));
                let body = &factory.body;
                quote! { #(#bindings)* #body }
            }
            None => {
                let value_fn = borrow_fn(self.value_ty.to_token_stream());
                quote! { ::nject::ProvideInput::<'prov, #value_fn>::provide_input(#owner) }
            }
        };
        // The cache is called with the location of the field type: a field of another type is
        // reported there, and so is a `LazyLock` requested by its own factory (`#[track_caller]`).
        // The path keeps resolving with this span (ex: `self.db`).
        let span = self.span;
        let cache = cache.clone().into_iter().map(|mut token| {
            token.set_span(span);
            token
        });
        quote_spanned! {span=> ::nject::Cache::get_or_init(&#(#cache)*, move || { #init }) }
    }
}

/// The `T` of a `Lazy<T>` or `LazyLock<T>` field type, as written: the type argument of a path
/// ending in one of these names. Macros can't resolve types: `nject::Cache` checks the type.
fn lazy_inner_type(ty: &Type) -> Option<&Type> {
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

/// Fails if a struct with `#[lazy]` fields is both a module and a provider: its values would be
/// created by the providers importing it, and by itself. `other_bundle` is the attribute of the
/// other role (see `MODULE_BUNDLE`). Both derives check: the first one can run before the other
/// attribute macro is expanded (ex: `#[provider]` written before `#[module]`).
pub fn ensure_single_owner(
    attrs: &[Attribute],
    fields: &[&Field],
    other_bundle: &str,
) -> syn::Result<()> {
    if !attrs.iter().any(|a| a.path().is_ident(other_bundle)) {
        return Ok(());
    }
    match fields
        .iter()
        .find_map(|f| f.attrs.iter().find(|a| a.path().is_ident("lazy")))
    {
        Some(lazy) => Err(syn::Error::new_spanned(
            lazy,
            "a struct with `#[lazy]` fields can't be both a module and a provider: its values would be created by the providers importing it, and by itself",
        )),
        None => Ok(()),
    }
}

/// Whether a field is `#[lazy]`: an injectable creates it empty (`nject::Cache::uninit`).
pub fn is_lazy(field: &Field) -> bool {
    field.attrs.iter().any(|a| a.path().is_ident("lazy"))
}

/// The empty cache of a `#[lazy]` field of type `ty`, for the injectables and the scopes creating
/// it.
pub fn uninit(ty: &Type) -> TokenStream {
    quote_spanned! {ty.span()=> <#ty as ::nject::Cache>::uninit() }
}
