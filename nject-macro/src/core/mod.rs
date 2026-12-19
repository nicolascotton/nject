pub mod collection;
pub mod error;
pub mod type_key;
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use std::ops::Deref;
use syn::Token;
use syn::{
    Attribute, Expr, ExprClosure, Fields, GenericParam, Ident, Lifetime, Pat, PatType, Type,
    parse::{Parse, ParseStream},
    spanned::Spanned,
    visit::{self, Visit},
    visit_mut::{self, VisitMut},
};

/// The attribute bundling the struct attributes of a module (see `DeriveInput::pack_attrs`), which
/// a module always has: other derives on the struct can tell it is a module.
pub const MODULE_BUNDLE: &str = "__nject_exports";

/// The attribute bundling the struct attributes of a provider, like `MODULE_BUNDLE`.
pub const PROVIDER_BUNDLE: &str = "__nject_sources";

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
    /// Bundles the struct attributes named `names` (ex: `#[export(...)]`) into one inert attribute
    /// `#[bundle(...)]`, for the derive generating the code. rustc resolves each inert attribute
    /// of an item as a helper attribute, one level of macro recursion each (the limit is 128 by
    /// default): a struct with many of them would otherwise fail to compile. The bundle is added
    /// even when empty: the other derives of the struct can tell which macros it has.
    pub fn pack_attrs(&mut self, bundle: &Ident, names: &[&str]) {
        let (helpers, mut rest): (Vec<_>, _) = std::mem::take(&mut self.input.attrs)
            .into_iter()
            .partition(|a| names.iter().any(|name| a.path().is_ident(name)));
        rest.push(syn::parse_quote!(#[#bundle(#(#helpers)*)]));
        self.input.attrs = rest;
    }

    /// Restores the attributes bundled by `pack_attrs`, in their order.
    pub fn unpack_attrs(&mut self, bundle: &str) -> syn::Result<()> {
        let mut attrs = Vec::new();
        for attr in std::mem::take(&mut self.input.attrs) {
            if attr.path().is_ident(bundle) {
                attrs.extend(attr.parse_args_with(Attribute::parse_outer)?);
            } else {
                attrs.push(attr);
            }
        }
        self.input.attrs = attrs;
        Ok(())
    }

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

/// A generated name that doesn't collide with the names written in `tokens` (ex: a generic param
/// `NjectProvider` of the struct): `name`, followed by as many `_` as needed.
pub fn fresh_ident(mut name: Ident, tokens: &TokenStream) -> Ident {
    use syn::ext::IdentExt;
    fn contains(tokens: TokenStream, name: &Ident) -> bool {
        tokens.into_iter().any(|token| match token {
            TokenTree::Ident(i) => i.unraw() == *name,
            TokenTree::Group(g) => contains(g.stream(), name),
            _ => false,
        })
    }
    while contains(tokens.clone(), &name) {
        name = format_ident!("{name}_");
    }
    name
}

/// A type as a function of the provider borrow, for bounds (see `nject::OfBorrow`):
/// `for<'nject_prov> fn(&'nject_prov ()) -> Type`, with `'prov` renamed. Unlike the type, the
/// function is valid in bounds without the generic params it uses outliving `'prov`: else a bound
/// for every provider borrow (`for<'p>`, ex: in generic code) would require them to be `'static`.
///
/// For a factory input (ex: `|config: &Config| ...`), Rust's function return lifetime elision ties
/// omissions to the borrow (`&Config`, `Wrapper<'_>`, and `Wrapper` for `Wrapper<'a>`), while
/// higher-ranked ones are kept (`&str` in `fn(&str)`).
///
/// The borrow is always named (`&Config`, `&'_ Config` and `&'prov Config` are the same function),
/// so that the bounds of an input type are written the same way, whatever its spelling: see
/// [`dedup_bounds`].
pub fn borrow_fn(ty: TokenStream) -> TokenStream {
    // Errors about the bound point at the type.
    let span = ty.span();
    let ty = match syn::parse2::<Type>(ty.clone()) {
        Ok(parsed) => elide_to_prov(&parsed).to_token_stream(),
        Err(_) => ty,
    };
    let ty = rename_lifetime(ty, "prov", BORROW_FN_LIFETIME);
    let lifetime = Lifetime::new(&format!("'{BORROW_FN_LIFETIME}"), span);
    quote_spanned! {span=> for<#lifetime> fn(&#lifetime ()) -> #ty }
}

/// The bounds without duplicates, in order. rustc rejects a higher-ranked bound written twice in a
/// where clause as ambiguous (ex: `ProvideInput<'prov, for<'a> fn(&'a ()) -> &'a Config>`, for two
/// factory inputs of type `&Config`).
pub fn dedup_bounds(bounds: impl IntoIterator<Item = TokenStream>) -> Vec<TokenStream> {
    let mut seen = std::collections::HashSet::new();
    bounds
        .into_iter()
        .filter(|bound| seen.insert(bound.to_string()))
        .collect()
}

/// The type at the provider borrow of a type written as a function of the borrow (see
/// [`borrow_fn`]).
pub fn at_borrow(borrow_fn: TokenStream) -> TokenStream {
    quote_spanned! {borrow_fn.span()=> <#borrow_fn as ::nject::OfBorrow<&'prov ()>>::Value }
}

/// The lifetime of the provider borrow in [`borrow_fn`]: it can't be `'prov`, declared by the
/// impls.
const BORROW_FN_LIFETIME: &str = "nject_prov";

/// Renames the lifetime `'from` to `'to` in tokens, including in groups.
pub fn rename_lifetime(tokens: TokenStream, from: &str, to: &str) -> TokenStream {
    let mut output = TokenStream::new();
    let mut after_apostrophe = false;
    for token in tokens {
        let renamed = match token {
            TokenTree::Ident(i) if after_apostrophe && i == from => {
                TokenTree::Ident(Ident::new(to, i.span()))
            }
            TokenTree::Group(g) => {
                let mut group = Group::new(g.delimiter(), rename_lifetime(g.stream(), from, to));
                group.set_span(g.span());
                TokenTree::Group(group)
            }
            other => other,
        };
        after_apostrophe = matches!(&renamed, TokenTree::Punct(p) if p.as_char() == '\'');
        output.extend([renamed]);
    }
    output
}

/// Whether a type uses generic params of the struct (`Self` uses them all), type or lifetime.
pub fn uses_params(params: &[&GenericParam], ty: &Type) -> bool {
    !used_params(params, ty).is_empty()
}

/// Whether tokens name the lifetime `'name`, including in groups.
pub fn names_lifetime(tokens: TokenStream, name: &str) -> bool {
    let mut after_apostrophe = false;
    tokens.into_iter().any(|token| {
        let names = match &token {
            TokenTree::Ident(i) => after_apostrophe && i == name,
            TokenTree::Group(g) => names_lifetime(g.stream(), name),
            _ => false,
        };
        after_apostrophe = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
        names
    })
}

/// The generic params of the struct, type or lifetime, that a type uses (`Self` uses them all).
pub fn used_params<'a>(params: &[&'a GenericParam], ty: &Type) -> Vec<&'a GenericParam> {
    #[derive(Default)]
    struct Uses {
        names: Vec<Ident>,
        all: bool,
    }
    impl Uses {
        fn tokens(&mut self, tokens: TokenStream) {
            for tt in tokens {
                match tt {
                    TokenTree::Group(g) => self.tokens(g.stream()),
                    TokenTree::Ident(i) => self.name(i),
                    _ => {}
                }
            }
        }
        fn name(&mut self, name: Ident) {
            self.all |= name == "Self";
            self.names.push(name);
        }
    }
    impl<'ast> Visit<'ast> for Uses {
        fn visit_path(&mut self, path: &'ast syn::Path) {
            // A param is named by the first segment (ex: `T`, `T::Item`), not by `::T` or `a::T`.
            if let (None, Some(first)) = (&path.leading_colon, path.segments.first()) {
                self.name(first.ident.clone());
            }
            visit::visit_path(self, path);
        }
        fn visit_lifetime(&mut self, lifetime: &'ast Lifetime) {
            self.names.push(lifetime.ident.clone());
        }
        // Macros in types are opaque: any name in their tokens may be a param.
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            self.tokens(mac.tokens.clone());
        }
    }
    let mut uses = Uses::default();
    uses.visit_type(ty);
    params
        .iter()
        .copied()
        .filter(|p| match p {
            GenericParam::Lifetime(l) => uses.all || uses.names.contains(&l.lifetime.ident),
            GenericParam::Type(t) => uses.all || uses.names.contains(&t.ident),
            GenericParam::Const(_) => false,
        })
        .collect()
}

/// The type of an export or a `#[provide]`, with its elided lifetimes (`&T`, `'_`) borrowing the
/// provider (`'prov`), like factory inputs. Function pointers and `Fn(..)` arguments keep their
/// own elision (ex: `fn(&str)` is higher-ranked).
pub fn elide_to_prov(ty: &Type) -> Type {
    elide_to(ty, "'prov")
}

/// The type with its elided lifetimes (`&T`, `'_`) replaced by `lifetime` (ex: `'scope`), like
/// `elide_to_prov`.
pub fn elide_to(ty: &Type, lifetime: &str) -> Type {
    struct Elide<'a>(&'a str);
    impl VisitMut for Elide<'_> {
        fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
            if r.lifetime.is_none() {
                r.lifetime = Some(Lifetime::new(self.0, r.and_token.span));
            }
            visit_mut::visit_type_reference_mut(self, r);
        }
        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            if lifetime.ident == "_" {
                *lifetime = Lifetime::new(self.0, lifetime.span());
            }
        }
        fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}
        fn visit_parenthesized_generic_arguments_mut(
            &mut self,
            _: &mut syn::ParenthesizedGenericArguments,
        ) {
        }
        fn visit_expr_mut(&mut self, _: &mut Expr) {}
    }
    let mut ty = ty.clone();
    Elide(lifetime).visit_type_mut(&mut ty);
    ty
}

/// Fails if the struct declares a lifetime that the generated impls declare too.
pub fn ensure_unreserved_lifetimes(generics: &syn::Generics) -> syn::Result<()> {
    for param in &generics.params {
        if let GenericParam::Lifetime(l) = param {
            if l.lifetime.ident == "prov" {
                return Err(syn::Error::new(
                    l.lifetime.span(),
                    "lifetime name `'prov` is reserved: nject declares it for the provider borrow (ex: `#[export(&'prov T, ...)]`). Rename this lifetime (ex: `'a`)",
                ));
            }
        }
    }
    Ok(())
}

/// The output type and value of a `#[provide]` giving `ty`. A shared reference is given for any
/// shorter lifetime (`&'long T` as `&'short T`, with `'long: 'short`), like Rust's subtyping
/// would: ex: a `&'static str` for a `Facade<'a>(&'a str)`. The value keeps the written type
/// (`identity::<#ty>`), so no lifetime can be extended.
///
/// Returns the declaration of the shorter lifetime, its bound, the output type and the value.
pub fn shorten_shared_ref(
    ty: &Type,
    value: TokenStream,
    short: &Lifetime,
) -> (TokenStream, TokenStream, TokenStream, TokenStream) {
    if let Type::Reference(r) = ty {
        if let (None, Some(long)) = (&r.mutability, &r.lifetime) {
            let mut shortened = r.clone();
            shortened.lifetime = Some(short.clone());
            return (
                quote! { #short, },
                quote! { #long: #short, },
                quote! { #shortened },
                quote! { ::core::convert::identity::<#ty>({ #value }) },
            );
        }
    }
    (quote! {}, quote! {}, quote! { #ty }, value)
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

/// The argument of `#[inject(...)]`: a value, or a factory taking inputs (`|input: Type| value`).
pub struct InjectExpr {
    pub body: Box<Expr>,
    pub inputs: Vec<PatType>,
}

impl Parse for InjectExpr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![|]) {
            let FactoryExpr { inputs, body } = input.parse()?;
            Ok(Self { body, inputs })
        } else {
            Ok(Self {
                body: input.parse()?,
                inputs: Vec::new(),
            })
        }
    }
}

/// The `T` of a factory input written `All<T>` or `nject::All<T>` (see `nject::All`). Looks
/// through parentheses and the invisible group of a `macro_rules!` type fragment (`$t:ty`), which
/// are the type they contain. Any other path (ex: `self::All<T>`) is an ordinary type; the
/// generated code checks that `All` is nject's (see `nject::IsAll`).
pub fn all_item(ty: &Type) -> Option<&Type> {
    let path = match ty {
        Type::Path(path) => path,
        Type::Group(group) => return all_item(&group.elem),
        Type::Paren(paren) => return all_item(&paren.elem),
        _ => return None,
    };
    let segments = &path.path.segments;
    let named = match segments.len() {
        1 => path.path.leading_colon.is_none(),
        2 => segments[0].ident == "nject" && segments[0].arguments.is_empty(),
        _ => false,
    };
    let last = segments.last()?;
    if path.qself.is_some() || !named || last.ident != "All" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match (args.args.len(), args.args.first()) {
        (1, Some(syn::GenericArgument::Type(item))) => Some(item),
        _ => None,
    }
}

/// The type iterated by an `All<T>` input at the borrow `'lifetime`: `T`, with its elided
/// lifetimes borrowing the provider, like other inputs (see `borrow_fn`).
fn all_item_at(item: &Type, lifetime: &TokenStream) -> TokenStream {
    let item_fn = borrow_fn(item.to_token_stream());
    quote_spanned! {item.span()=> <#item_fn as ::nject::OfBorrow<&#lifetime ()>>::Value }
}

/// A check that `provider_ty` can iterate over the `T` of an `All<T>` input at the borrow
/// `'lifetime`, reported once at the input with `nject::Iterable`'s message, or `None` for
/// another input.
pub fn all_check(
    input: &PatType,
    provider_ty: &TokenStream,
    lifetime: &TokenStream,
) -> Option<TokenStream> {
    let item = all_item_at(all_item(&input.ty)?, lifetime);
    // `LEN`, unlike `iter`, has no associated type to report again. The whole path has the span of
    // the input, so the error is reported there: tokens of the derive can't be joined with it. The
    // derive's spans resolve names at its call site, like the input's.
    let check = quote! {
        let _ = <#provider_ty as ::nject::Iterable<#lifetime, #item>>::LEN;
    };
    Some(with_span(check, input.ty.span()))
}

/// The tokens with the span `span`.
fn with_span(tokens: TokenStream, span: proc_macro2::Span) -> TokenStream {
    tokens
        .into_iter()
        .map(|mut token| {
            if let TokenTree::Group(g) = &token {
                let mut group = Group::new(g.delimiter(), with_span(g.stream(), span));
                group.set_span(span);
                token = TokenTree::Group(group);
            }
            token.set_span(span);
            token
        })
        .collect()
}

/// The bound that the provider of a factory input needs, at the borrow `'lifetime`: giving it
/// (see `nject::ProvideInput`), or iterating over `T` for `All<T>`.
pub fn input_bound(input: &PatType, lifetime: &TokenStream) -> TokenStream {
    match all_item(&input.ty) {
        Some(item) => {
            let item = all_item_at(item, lifetime);
            quote_spanned! {input.ty.span()=> ::nject::Iterable<#lifetime, #item> }
        }
        None => {
            let input_fn = borrow_fn(input.ty.to_token_stream());
            quote! { ::nject::ProvideInput<#lifetime, #input_fn> }
        }
    }
}

/// The value of a factory input, from `provider` (of type `provider_ty`) for the borrow
/// `'lifetime`: what it gives, or the `nject::Iter` over `T` for `All<T>`.
pub fn input_value(
    input: &PatType,
    provider: &TokenStream,
    provider_ty: &TokenStream,
    lifetime: &TokenStream,
) -> TokenStream {
    match all_item(&input.ty) {
        Some(item) => {
            let (written, item) = (&input.ty, all_item_at(item, lifetime));
            quote_spanned! {input.ty.span()=> {
                let () = <#written as ::nject::IsAll>::CHECK;
                ::nject::Iter::<#lifetime, #provider_ty, #item>::new(#provider)
            }}
        }
        None => {
            let input_fn = borrow_fn(input.ty.to_token_stream());
            quote! { ::nject::ProvideInput::<#lifetime, #input_fn>::provide_input(#provider) }
        }
    }
}

/// The variable of a factory input, with its value (see `input_value`). An `All<T>` input holds
/// an `nject::Iter`, not the type it is written with.
pub fn input_binding(
    input: &PatType,
    provider: &TokenStream,
    provider_ty: &TokenStream,
    lifetime: &TokenStream,
) -> TokenStream {
    let value = input_value(input, provider, provider_ty, lifetime);
    match all_item(&input.ty) {
        Some(_) => {
            let PatType { attrs, pat, .. } = input;
            quote! { let #(#attrs)* #pat = #value; }
        }
        None => quote! { let #input = #value; },
    }
}

/// Fails if a factory giving `output` has an `All<T>` input of the same type name: iterating over
/// `T` would create its own value.
pub fn reject_all_of_output(inputs: &[PatType], output: &Type) -> syn::Result<()> {
    let output_key = type_key::written_key(&elide_to_prov(output));
    let output_name = type_key::tokens_key(&output.to_token_stream());
    for input in inputs {
        let Some(item) = all_item(&input.ty) else {
            continue;
        };
        let item = elide_to_prov(item);
        if type_key::written_key(&item) == output_key
            || type_key::tokens_key(&item.to_token_stream()) == output_name
        {
            return Err(syn::Error::new_spanned(
                &input.ty,
                "a factory can't iterate over the type it gives: its own value would be one of them. Give the result another type (ex: a wrapper struct)",
            ));
        }
    }
    Ok(())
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
    /// `self.field`). A field holding a shared reference gives it directly; a mutable reference
    /// is reborrowed as `&'prov`. Elided lifetimes in a written type borrow the provider.
    pub fn field_value(&self, field_ty: &Type, path: TokenStream) -> (TokenStream, TokenStream) {
        let (borrow, reference) = match field_ty {
            Type::Reference(r) if r.mutability.is_none() => {
                let lifetime = &r.lifetime;
                (quote! {}, quote! { &#lifetime })
            }
            Type::Reference(_) => (quote! { &* }, quote! { &'prov }),
            _ => (quote! { & }, quote! { &'prov }),
        };
        let ty = match self {
            Self::TypeExpr(ty, input, body) => {
                let ty = elide_to_prov(ty);
                return (quote! { #ty }, quote! { let #input = #borrow #path; #body });
            }
            Self::Type(ty) => elide_to_prov(ty),
            Self::None => field_ty.clone(),
        };
        let ty = match ty {
            Type::Reference(r) => *r.elem,
            ty => ty,
        };
        let ty = match has_bounds(&ty) {
            true => syn::parse_quote! { (#ty) },
            false => ty,
        };
        (quote! { #reference #ty }, quote! { #borrow #path })
    }
}

/// Whether `ty` is a trait object with several bounds (ex: `dyn Trait + Send`), which needs
/// parentheses after `&`: `&` binds tighter than `+`. Rust doesn't keep the invisible group of a
/// `macro_rules!` fragment around it.
fn has_bounds(ty: &Type) -> bool {
    match ty {
        Type::TraitObject(t) => t.bounds.len() > 1,
        Type::Group(g) => has_bounds(&g.elem),
        _ => false,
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
    let lint_attrs = lint_attrs(input);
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
            // `macro_rules!`, but not macro calls: rustc ignores their lint attributes.
            syn::Item::Macro(i) if i.ident.is_some() => &mut i.attrs,
            syn::Item::Mod(i) => &mut i.attrs,
            syn::Item::Static(i) => &mut i.attrs,
            syn::Item::Struct(i) => &mut i.attrs,
            syn::Item::Trait(i) => &mut i.attrs,
            syn::Item::Type(i) => &mut i.attrs,
            syn::Item::Union(i) => &mut i.attrs,
            // Not `use` items (ex: the re-export of a module's macro): lint attributes are
            // useless there.
            _ => continue,
        };
        attrs.splice(0..0, lint_attrs.iter().cloned());
    }
    file.into_token_stream()
}

/// The lint attributes of a struct to apply to its generated code (see `with_lint_attrs`): its
/// `allow`s, and its `expect`s as `allow`s.
pub fn lint_attrs(input: &syn::DeriveInput) -> Vec<Attribute> {
    input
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
        .collect()
}

/// Fails if a marker attribute (ex: `#[import]` or `#[arg]`) has arguments.
pub fn ensure_path_only_attr(attr: &Attribute, attr_name: &str) -> syn::Result<()> {
    match attr.meta {
        syn::Meta::Path(_) => Ok(()),
        _ => Err(syn::Error::new_spanned(
            attr,
            format!("`#[{attr_name}]` does not take arguments"),
        )),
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
                syn::Error::new_spanned(attr, format!("Unable to parse {attr_name} attribute.")),
                e,
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::elide_to_prov;
    use quote::ToTokens;

    fn elided(ty: &str) -> String {
        elide_to_prov(&syn::parse_str(ty).unwrap())
            .to_token_stream()
            .to_string()
    }

    fn same(ty: &str) -> String {
        syn::parse_str::<syn::Type>(ty)
            .unwrap()
            .to_token_stream()
            .to_string()
    }

    #[test]
    fn elided_lifetimes_borrow_the_provider_except_in_higher_ranked_positions() {
        assert_eq!(elided("&str"), same("&'prov str"));
        assert_eq!(elided("&'_ str"), same("&'prov str"));
        assert_eq!(elided("Option<&&'_ u8>"), same("Option<&'prov &'prov u8>"));
        assert_eq!(elided("Wrapper<'_>"), same("Wrapper<'prov>"));
        assert_eq!(elided("&'static str"), same("&'static str"));
        assert_eq!(elided("&'a mut [u8; 2]"), same("&'a mut [u8; 2]"));
        assert_eq!(elided("fn(&str) -> &str"), same("fn(&str) -> &str"));
        assert_eq!(
            elided("Box<dyn Fn(&str) -> &str + '_>"),
            same("Box<dyn Fn(&str) -> &str + 'prov>")
        );
    }
}
