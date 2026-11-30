pub mod collection;
pub mod error;
pub mod type_key;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use std::ops::Deref;
use syn::Token;
use syn::{
    Attribute, Expr, ExprClosure, Fields, GenericParam, Ident, Pat, PatType, Type,
    parse::{Parse, ParseStream},
    spanned::Spanned,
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

pub struct FactoryExpr {
    pub inputs: Vec<PatType>,
    pub body: Box<Expr>,
}

impl Parse for FactoryExpr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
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
        Ok(FactoryExpr {
            inputs,
            body: expr.body,
        })
    }
}

pub enum FieldFactoryExpr {
    None,
    Type(Type),
    TypeExpr(Type, Ident, Box<Expr>),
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
            let extra = extra(&input);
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
