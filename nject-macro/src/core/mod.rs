pub mod collection;
pub mod error;
pub mod type_key;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use std::ops::Deref;
use syn::Token;
use syn::{
    Attribute, Expr, ExprClosure, Field, Fields, GenericParam, Ident, Lifetime, Member, Pat,
    PatType, Type,
    parse::{Parse, ParseStream},
    spanned::Spanned,
    visit_mut::{self, VisitMut},
};

pub struct DeriveInput {
    input: syn::DeriveInput,
    /// The generic params without their defaults (`T = u8` → `T`), which `impl` blocks don't allow.
    impl_params: Vec<GenericParam>,
}

impl Deref for DeriveInput {
    type Target = syn::DeriveInput;

    fn deref(&self) -> &Self::Target {
        &self.input
    }
}

impl Parse for DeriveInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let input: syn::DeriveInput = input.parse()?;
        let impl_params = input
            .generics
            .params
            .iter()
            .cloned()
            .map(|mut p| {
                match &mut p {
                    GenericParam::Type(t) => {
                        t.default = None;
                    }
                    GenericParam::Const(c) => {
                        c.default = None;
                    }
                    GenericParam::Lifetime(_) => {}
                }
                p
            })
            .collect();
        Ok(Self { input, impl_params })
    }
}

impl ToTokens for DeriveInput {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.input.to_tokens(tokens);
    }
}

impl DeriveInput {
    /// Fails unless the input is a struct, which `fields` requires.
    pub fn ensure_struct(&self, macro_name: &str, hint: Option<&str>) -> syn::Result<()> {
        let span = match &self.data {
            syn::Data::Struct(_) => return Ok(()),
            syn::Data::Enum(e) => e.enum_token.span,
            syn::Data::Union(u) => u.union_token.span,
        };
        let message = match hint {
            Some(hint) => format!("`#[{macro_name}]` only supports structs; {hint}"),
            None => format!("`#[{macro_name}]` only supports structs"),
        };
        Err(syn::Error::new(span, message))
    }
    /// The struct fields. `ensure_struct` must have been called first.
    pub fn fields(&self) -> &Fields {
        match &self.data {
            syn::Data::Struct(d) => &d.fields,
            _ => unreachable!("`ensure_struct` must be called first"),
        }
    }
    pub fn field_types(&self) -> Vec<&Type> {
        self.fields().iter().map(|f| &f.ty).collect::<Vec<_>>()
    }
    pub fn field_idents(&self) -> Vec<&Ident> {
        self.fields()
            .iter()
            .filter_map(|f| f.ident.as_ref())
            .collect::<Vec<_>>()
    }
    /// The generic params, without their defaults: for `impl` blocks and generated structs.
    pub fn generic_params(&self) -> Vec<&GenericParam> {
        self.impl_params.iter().collect::<Vec<_>>()
    }
    pub fn generic_keys(&self) -> Vec<TokenStream> {
        self.generics
            .params
            .iter()
            .map(|p| match p {
                GenericParam::Type(t) => {
                    let identity = &t.ident;
                    quote! { #identity }
                }
                GenericParam::Const(c) => {
                    let identity = &c.ident;
                    quote! { #identity }
                }
                GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
            })
            .collect::<Vec<_>>()
    }
    /// The predicates of the where clause, followed by a comma: more can follow.
    pub fn where_predicates(&self) -> TokenStream {
        match &self.generics.where_clause {
            Some(w) if !w.predicates.is_empty() => {
                let predicates = &w.predicates;
                match predicates.trailing_punct() {
                    true => quote! { #predicates },
                    false => quote! { #predicates, },
                }
            }
            _ => quote! {},
        }
    }
    pub fn lifetime_keys(&self) -> Vec<TokenStream> {
        self.generics
            .params
            .iter()
            .filter_map(|p| match p {
                GenericParam::Lifetime(l) => Some(l.lifetime.to_token_stream()),
                _ => None,
            })
            .collect::<Vec<_>>()
    }
}

/// A value, or a factory creating it from values that the provider gives, with typed inputs (ex:
/// `|config: &Config| Pool::new(config)`).
pub struct Factory {
    pub inputs: Vec<PatType>,
    pub body: Box<Expr>,
}

impl Parse for Factory {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if !input.peek(Token![|]) {
            return Ok(Factory {
                inputs: Vec::new(),
                body: input.parse()?,
            });
        }
        let expr: ExprClosure = input.parse()?;
        let mut inputs = Vec::with_capacity(expr.inputs.len());
        let span = expr.span();
        for input in expr.inputs {
            if let Pat::Type(pat_type) = input {
                inputs.push(pat_type);
            } else {
                return Err(syn::Error::new(
                    span,
                    format!("Invalid input: {}", input.to_token_stream()),
                ));
            }
        }
        Ok(Factory {
            inputs,
            body: expr.body,
        })
    }
}

/// The arguments of a struct-level `#[provide]` or `#[export]`: a type, then its [`Factory`].
pub struct TypedFactory {
    pub ty: Type,
    pub factory: Factory,
}

impl Parse for TypedFactory {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let ty = input.parse()?;
        input.parse::<Token![,]>()?;
        Ok(Self {
            ty,
            factory: input.parse()?,
        })
    }
}

/// The type of a factory input (ex: `|config: &Config| ...`), for the bound requiring the provider
/// to provide it: a bound can't elide lifetimes. Its elided lifetimes (`&Config`, `Wrapper<'_>`)
/// become `'prov`, the lifetime of the values that the provider gives. Higher-ranked ones are
/// kept: `&str` in `fn(&str)` or `Fn(&str)` is part of the type.
pub fn provided_type(ty: &Type) -> Type {
    struct ElidedLifetimes;
    impl VisitMut for ElidedLifetimes {
        fn visit_type_reference_mut(&mut self, reference: &mut syn::TypeReference) {
            if reference.lifetime.is_none() {
                reference.lifetime = Some(Lifetime::new("'prov", reference.and_token.span));
            }
            visit_mut::visit_type_reference_mut(self, reference);
        }

        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            if lifetime.ident == "_" {
                *lifetime = Lifetime::new("'prov", lifetime.apostrophe);
            }
        }

        fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}

        fn visit_parenthesized_generic_arguments_mut(
            &mut self,
            _: &mut syn::ParenthesizedGenericArguments,
        ) {
        }
    }
    let mut ty = ty.clone();
    ElidedLifetimes.visit_type_mut(&mut ty);
    ty
}

/// The arguments of a `#[provide]` or `#[export]` on a field. `None` (no arguments) gives a
/// reference to the field, `Type` a reference of another type (ex: `#[export(dyn Trait)]`), and
/// `TypeExpr` the value of a factory taking the reference.
pub enum FieldFactoryExpr {
    None,
    Type(Type),
    TypeExpr(Type, Ident, Box<Expr>),
}

impl FieldFactoryExpr {
    /// The arguments of a field attribute, validated by `validate_attrs`.
    pub fn of(attr: &Attribute) -> Self {
        match attr.meta {
            syn::Meta::Path(_) => Self::None,
            _ => attr.parse_args().expect("validated by `validate_attrs`"),
        }
    }

    /// The type and the value that the attribute gives, from the field at `path` (ex:
    /// `self.field`). A field holding a reference gives it, rather than a reference to it.
    pub fn field_value(&self, field: &Field, path: TokenStream) -> (TokenStream, TokenStream) {
        let (borrow, reference) = match &field.ty {
            Type::Reference(r) => {
                let lifetime = &r.lifetime;
                (quote! {}, quote! { &#lifetime })
            }
            _ => (quote! { & }, quote! { &'prov }),
        };
        let ty = match self {
            Self::TypeExpr(ty, input, body) => {
                return (quote! { #ty }, quote! { let #input = #borrow #path; #body });
            }
            Self::Type(ty) => ty,
            Self::None => &field.ty,
        };
        let ty = match ty {
            Type::Reference(r) => &*r.elem,
            ty => ty,
        };
        (quote! { #reference #ty }, quote! { #borrow #path })
    }
}

/// The member to access a field: its name, or its index in a tuple struct.
pub fn member(field: &Field, index: usize) -> Member {
    match &field.ident {
        Some(ident) => Member::Named(ident.clone()),
        None => Member::Unnamed(index.into()),
    }
}
impl Parse for FieldFactoryExpr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.is_empty() {
            return Ok(Self::None);
        }
        let parsed_type = input.parse()?;
        if !input.peek(Token![,]) {
            return Ok(Self::Type(parsed_type));
        }

        input.parse::<Token![,]>()?;
        let expr = input.parse::<ExprClosure>()?;
        if expr.inputs.is_empty() {
            return Err(syn::Error::new(expr.span(), "Missing factory input."));
        }
        if expr.inputs.len() > 1 {
            return Err(syn::Error::new(expr.span(), "More than one input found"));
        }

        let input = &expr.inputs[0];
        if let Pat::Ident(pat_ident) = input {
            Ok(Self::TypeExpr(
                parsed_type,
                pat_ident.ident.to_owned(),
                expr.body,
            ))
        } else {
            Err(syn::Error::new(input.span(), "Input must be an identity."))
        }
    }
}

/// The output of an attribute macro that failed with `error`: the error, with the item unchanged
/// and what `extra` generates for it (ex: the `provide` method of a provider). Without them, each
/// use of the item would add a misleading error (ex: "cannot find type").
///
/// `helper` is the derive registering the item's helper attributes (ex: `#[export]` on fields).
pub fn item_with_error(
    item: proc_macro::TokenStream,
    error: syn::Error,
    helper: TokenStream,
    extra: impl FnOnce(&DeriveInput) -> TokenStream,
) -> proc_macro::TokenStream {
    let error = error.to_compile_error();
    match syn::parse::<DeriveInput>(item) {
        Ok(input) => {
            let extra = with_lint_attrs(&input, extra(&input));
            let derive = (!helper.is_empty()).then(|| quote! { #[derive(#helper)] });
            quote! {
                #derive
                #input
                #extra
                #error
            }
            .into()
        }
        Err(_) => error.into(),
    }
}

/// The generated `items` of a struct, with its lint attributes: the items repeat its types and
/// contain the expressions of its attributes, which the struct's lint attributes should cover.
///
/// Only `allow`s are added, and `expect`s as `allow`s: the struct's own code fulfills them, where
/// copies could be left unfulfilled. `warn`, `deny` and `forbid` aren't: they would apply to code
/// that the user can't change.
pub fn with_lint_attrs(input: &syn::DeriveInput, items: TokenStream) -> TokenStream {
    let lint_attrs = input
        .attrs
        .iter()
        .filter_map(|attr| match &attr.meta {
            syn::Meta::List(list) if list.path.is_ident("allow") => Some(attr.clone()),
            syn::Meta::List(list) if list.path.is_ident("expect") => {
                let mut attr = attr.clone();
                if let syn::Meta::List(list) = &mut attr.meta {
                    list.path = Ident::new("allow", list.path.span()).into();
                }
                Some(attr)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if lint_attrs.is_empty() {
        return items;
    }
    let Ok(mut file) = syn::parse2::<syn::File>(items.clone()) else {
        return items;
    };
    for item in &mut file.items {
        let attrs = match item {
            syn::Item::Const(i) => &mut i.attrs,
            syn::Item::Enum(i) => &mut i.attrs,
            syn::Item::Fn(i) => &mut i.attrs,
            syn::Item::Impl(i) => &mut i.attrs,
            syn::Item::Macro(i) => &mut i.attrs,
            syn::Item::Mod(i) => &mut i.attrs,
            syn::Item::Static(i) => &mut i.attrs,
            syn::Item::Struct(i) => &mut i.attrs,
            syn::Item::Trait(i) => &mut i.attrs,
            syn::Item::Type(i) => &mut i.attrs,
            syn::Item::Union(i) => &mut i.attrs,
            syn::Item::Use(i) => &mut i.attrs,
            _ => continue,
        };
        attrs.splice(0..0, lint_attrs.iter().cloned());
    }
    file.into_token_stream()
}

/// Parses the arguments of each attribute as `T`, so that invalid attributes are reported as
/// compile errors before the macro generates any code.
pub fn validate_attrs<'a, T: Parse>(
    attrs: impl IntoIterator<Item = &'a Attribute>,
    attr_name: &str,
) -> syn::Result<()> {
    for attr in attrs {
        attr.parse_args::<T>().map_err(|e| {
            error::combine(
                syn::Error::new(
                    attr.span(),
                    format!("Unable to parse {attr_name} attribute."),
                ),
                e,
            )
        })?;
    }
    Ok(())
}
