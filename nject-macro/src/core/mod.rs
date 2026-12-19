pub mod collection;
pub mod error;
use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use std::ops::Deref;
use syn::Token;
use syn::{
    Attribute, Expr, ExprClosure, Field, Fields, GenericParam, Ident, Lifetime, Member, Pat,
    PatType, Type,
    parse::{Parse, ParseStream},
    spanned::Spanned,
    visit::{self, Visit},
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
    /// Bundle consumed struct helpers in one inert attribute. One helper per export/provide
    /// would spend one level of macro recursion per source before the derive runs.
    pub fn pack_attrs(&mut self, bundle: &Ident, names: &[&str], derive: TokenStream) {
        let (helpers, mut rest): (Vec<_>, _) = std::mem::take(&mut self.input.attrs)
            .into_iter()
            .partition(|a| names.iter().any(|name| a.path().is_ident(name)));
        // Expand any remaining attribute macros before either derive runs. This way both
        // roles see each other's bundle (even if empty), including renamed attributes.
        rest.extend(
            syn::parse::Parser::parse2(Attribute::parse_outer, derive)
                .expect("generated derive attributes"),
        );
        rest.push(syn::parse_quote!(#[#bundle(#(#helpers)*)]));
        self.input.attrs = rest;
    }

    /// Removes the attributes named `name` from the struct, and gives them.
    pub fn take_attrs(&mut self, name: &str) -> Vec<Attribute> {
        let (taken, rest) = std::mem::take(&mut self.input.attrs)
            .into_iter()
            .partition(|a| a.path().is_ident(name));
        self.input.attrs = rest;
        taken
    }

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

/// A generated parameter must not shadow a user type or lifetime repeated in the same impl.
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
        let mut factory = Factory {
            inputs,
            body: expr.body,
        };
        factory.check_all();
        Ok(factory)
    }
}

/// The arguments of a struct-level `#[provide]` or `#[export]`: a type, then its [`Factory`].
pub struct TypedFactory {
    pub ty: Type,
    pub factory: Factory,
}

impl Parse for TypedFactory {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let ty: Type = input.parse()?;
        input.parse::<Token![,]>()?;
        let mut factory: Factory = input.parse()?;
        factory.resolve_previous(&ty);
        Ok(Self { ty, factory })
    }
}

impl Factory {
    /// The macros give an `All<T>` input an iterator, wherever it is written. Check that the name
    /// is nject's: that also keeps its import used, although the input's type is replaced.
    fn check_all(&mut self) {
        for argument in &self.inputs {
            if crate::factory::marker(&argument.ty, "All").is_some() {
                let (ty, body) = (&argument.ty, &self.body);
                self.body = syn::parse_quote_spanned!(ty.span()=> {
                    let () = <#ty as ::nject::__private::IsAll>::CHECK;
                    #body
                });
            }
        }
    }

    /// Both ordinary factories and lazy fields wrap the type made available to callers.
    pub fn resolve_previous(&mut self, output: &Type) {
        for argument in &mut self.inputs {
            if let Some(inner) = crate::factory::marker(&argument.ty, "Previous") {
                // Let Rust verify aliases and associated types, rather than matching spellings.
                let output = elide_to_prov(output);
                let expected = elide_to_prov(inner);
                let (written, body) = (&argument.ty, &self.body);
                self.body = syn::parse_quote_spanned!(argument.ty.span()=> {
                    let () = <#written as ::nject::__private::IsPrevious>::CHECK;
                    let () = <#expected as ::nject::__private::PreviousOf<#output>>::CHECK;
                    #body
                });
                *argument.ty = inner.clone();
            }
        }
    }

    /// An `#[inject]` factory creates a value that no source gives: it has no previous value.
    pub fn reject_previous(&self) -> syn::Result<()> {
        let mut errors = self.inputs.iter().filter_map(|argument| {
            crate::factory::marker(&argument.ty, "Previous")?;
            Some(syn::Error::new(
                argument.ty.span(),
                "`Previous<T>` applies to the factories of `#[provide]`, `#[export]` and `#[lazy]`: an `#[inject]` factory has no previous source, so request `T` directly",
            ))
        });
        match errors.next() {
            Some(first) => Err(errors.fold(first, |mut all, e| {
                all.combine(e);
                all
            })),
            None => Ok(()),
        }
    }
}

/// A type as a function of the provider borrow, for bounds (see `nject::__private::OfBorrow`):
/// `for<'nject_prov> fn(&'nject_prov ()) -> Type`, with `'prov` renamed. Unlike the type, the
/// function is valid in bounds without the generic params it uses outliving `'prov`: else a bound
/// for every provider borrow (`for<'p>`, ex: in generic code) would require them to be `'static`.
///
/// For a factory input (ex: `|config: &Config| ...`), Rust's function return lifetime elision ties
/// omissions to the borrow, including lifetimes hidden in paths, while preserving higher-ranked
/// inputs like `fn(&str)`.
pub fn borrow_fn(ty: TokenStream) -> TokenStream {
    // The borrow is always named, so that `&Config`, `&'_ Config` and `&'prov Config` are written
    // the same way: written differently, the same input in two places is ambiguous.
    let ty = match syn::parse2::<Type>(ty.clone()) {
        Ok(parsed) => elide_to_prov(&parsed).to_token_stream(),
        Err(_) => ty,
    };
    let ty = rename_lifetime(ty, "prov", BORROW_FN_LIFETIME);
    let lifetime = Lifetime::new(&format!("'{BORROW_FN_LIFETIME}"), Span::call_site());
    quote! { for<#lifetime> fn(&#lifetime ()) -> #ty }
}

/// The lifetime of the provider borrow in [`borrow_fn`]: it can't be `'prov`, declared by the
/// impls.
const BORROW_FN_LIFETIME: &str = "nject_prov";

/// The request for a factory input of type `ty` of an injectable (see `nject::__private::Request`):
/// written as a function of the provider borrow (see `borrow_fn`). A type written with `'static` is
/// requested as written (see `written_request`).
pub fn input_request(ty: TokenStream) -> TokenStream {
    match names_lifetime(ty.clone(), "static") {
        true => written_request(ty),
        false => {
            let input_fn = borrow_fn(ty);
            quote! { ::nject::__private::Input<#input_fn> }
        }
    }
}

/// The request for a type as it is written (see `nject::__private::Written`): as a function of the
/// provider borrow, whether it names the borrow tells how it is given. A type not naming it is
/// given as written (ex: `&'static Config`), so that the temporary provider creating a field of a
/// struct (see `crate::partial`) gives a long reference of the struct at its lifetime (ex: from
/// `config: &'a Config` with `'a = 'static`), rather than for its own borrow.
pub fn written_request(ty: TokenStream) -> TokenStream {
    let input_fn = borrow_fn(ty);
    quote! { ::nject::__private::Written<#input_fn> }
}

/// The request for a field of type `ty` of an injectable: as is, at the provider borrow. A type
/// written with `'static` is requested as written (see `written_request`).
pub fn field_request(ty: TokenStream) -> TokenStream {
    match names_lifetime(ty.clone(), "static") {
        true => written_request(ty),
        false => quote! { ::nject::__private::Dep<#ty> },
    }
}

/// The predicates requiring `provider` to give `request` at the borrow `lifetime` (see
/// `nject::__private::Resolve`, implemented by the value): its key, `key`, then the value given for
/// it.
fn request_predicates(
    provider: &TokenStream,
    request: &TokenStream,
    lifetime: &TokenStream,
    key: KeyBound,
) -> [TokenStream; 2] {
    let key_of = quote! { ::nject::__private::KeyOf<#request, &#lifetime ()> };
    let (key_of_bound, key) = match key {
        KeyBound::Projected => (key_of.clone(), quote! { <#provider as #key_of>::K }),
        KeyBound::Param(key) => (
            quote! { ::nject::__private::KeyOf<#request, &#lifetime (), K = #key> },
            key.to_token_stream(),
        ),
    };
    [
        quote! { #provider: #key_of_bound },
        quote! {
            <#request as ::nject::__private::Request<&#lifetime ()>>::Value:
                ::nject::__private::Resolve<#lifetime, #provider, #request, #key>
        },
    ]
}

/// The key of a request in its bounds (see `request_predicates`).
enum KeyBound<'a> {
    /// Projected on the provider (`<P as KeyOf<R, C>>::K`).
    Projected,
    /// The impl param bound to it.
    Param(&'a Ident),
}

/// The bound requiring `provider` to give `request` at the borrow `lifetime` (see
/// `request_predicates`), for a request naming only the params of the impl (ex: `Dep<T>`, for
/// `Provider<'prov, T>`), with its key projected on the provider: `where` predicates, each followed
/// by a comma. A request written by the user takes `RequestBounds`.
pub fn request_bound(
    provider: &TokenStream,
    request: &TokenStream,
    lifetime: &TokenStream,
) -> TokenStream {
    let [key, value] = request_predicates(provider, request, lifetime, KeyBound::Projected);
    quote! { #key, #value, }
}

/// The bounds requiring providers to give requests written by the user (see
/// `request_predicates`), each with an impl param bound to its key (`KeyOf<R, C, K = Key>`). A
/// predicate projecting the key on the provider (`<P as KeyOf<R, C>>::K`) fails for a request
/// naming an associated type (ex: `<T as Trait>::Assoc`): rustc normalizes the predicates of an
/// impl using them as written, where the provider only gives the request with the associated type,
/// rather than with the type it resolves to.
pub struct RequestBounds {
    /// The tokens that the key params can't clash with.
    names: TokenStream,
    keys: Vec<Ident>,
    predicates: Vec<TokenStream>,
    /// The requests in key order, and the independent iteration bounds.
    written: Vec<String>,
    iterations: Vec<String>,
}

impl RequestBounds {
    pub fn iterate(&mut self, provider: &TokenStream, f: &TokenStream, lifetime: &TokenStream) {
        self.iteration(provider, f, lifetime, None);
    }

    pub fn iterate_higher_ranked(
        &mut self,
        provider: &TokenStream,
        f: &TokenStream,
        lifetime: &Lifetime,
    ) {
        self.iteration(provider, f, &lifetime.to_token_stream(), Some(lifetime));
    }

    fn iteration(
        &mut self,
        provider: &TokenStream,
        f: &TokenStream,
        lifetime: &TokenStream,
        binder: Option<&Lifetime>,
    ) {
        let ty = crate::factory::item(f, lifetime);
        let binder = binder.map(|lifetime| quote! { for<#lifetime> });
        let bound = quote!(#binder #provider: ::nject::Iterable<#lifetime, #ty>);
        let written = bound.to_string();
        if !self.iterations.contains(&written) {
            self.predicates.push(quote!(#bound,));
            self.iterations.push(written);
        }
    }

    /// No bound yet. `names` are the tokens that the key params can't clash with.
    pub fn new(names: &TokenStream) -> Self {
        Self {
            names: names.clone(),
            keys: Vec::new(),
            predicates: Vec::new(),
            written: Vec::new(),
            iterations: Vec::new(),
        }
    }

    /// Requires `provider` to give `request` at the borrow `lifetime`.
    pub fn add(
        &mut self,
        provider: &TokenStream,
        request: &TokenStream,
        lifetime: &TokenStream,
    ) -> Ident {
        self.push(provider, request, lifetime, None)
    }

    /// `add`, for every borrow `lifetime` (`for<'l>`), which `provider` names.
    pub fn add_higher_ranked(
        &mut self,
        provider: &TokenStream,
        request: &TokenStream,
        lifetime: &Lifetime,
    ) -> Ident {
        self.push(
            provider,
            request,
            &lifetime.to_token_stream(),
            Some(lifetime),
        )
    }

    fn push(
        &mut self,
        provider: &TokenStream,
        request: &TokenStream,
        lifetime: &TokenStream,
        binder: Option<&Lifetime>,
    ) -> Ident {
        let written = quote! { #binder #provider #request #lifetime }.to_string();
        if let Some(index) = self.written.iter().position(|s| *s == written) {
            return self.keys[index].clone();
        }
        let key = fresh_ident(
            format_ident!("NjectRequestKey{}", self.keys.len()),
            &self.names,
        );
        let [key_bound, value_bound] =
            request_predicates(provider, request, lifetime, KeyBound::Param(&key));
        let binder = binder.map(|lifetime| quote! { for<#lifetime> });
        self.predicates
            .push(quote! { #binder #key_bound, #binder #value_bound, });
        self.written.push(written);
        self.keys.push(key.clone());
        key
    }

    /// The key params, each followed by a comma.
    pub fn params(&self) -> TokenStream {
        let keys = &self.keys;
        quote! { #(#keys,)* }
    }

    /// The `where` predicates, each followed by a comma.
    pub fn predicates(&self) -> TokenStream {
        let predicates = &self.predicates;
        quote! { #(#predicates)* }
    }
}

/// The impl creating an injectable, `self_ty`, from the provider `provider` borrowed for `'prov`:
/// its impl of `nject::__private::Resolve` for any request, with the key of a provider without a
/// source for it (see `nject::__private::Inject`). `generics` are the impl's params, with `'prov`
/// and `provider`, and `body` creates the value from `provider`. `names` are the tokens that the
/// params it adds can't clash with.
pub fn inject_impl(
    names: &TokenStream,
    generics: TokenStream,
    provider: &TokenStream,
    self_ty: &TokenStream,
    predicates: TokenStream,
    body: TokenStream,
) -> TokenStream {
    inject_with_assembly(
        names,
        generics,
        provider,
        self_ty,
        predicates,
        body,
        TokenStream::new(),
    )
}

pub fn inject_with_assembly(
    names: &TokenStream,
    generics: TokenStream,
    provider: &TokenStream,
    self_ty: &TokenStream,
    predicates: TokenStream,
    body: TokenStream,
    assembly: TokenStream,
) -> TokenStream {
    let request = fresh_ident(format_ident!("NjectRequest"), names);
    let number = fresh_ident(format_ident!("NjectNumber"), names);
    let borrow = fresh_ident(format_ident!("NjectBorrow"), names);
    let key = quote! {
        (::nject::__private::Bool<false>, #number, #borrow, ::nject::__private::At<0>)
    };
    quote! {
        impl<#generics, #request, #number, #borrow> ::nject::__private::Resolve<'prov, #provider, #request, #key> for #self_ty
            where #predicates
        {
            #[inline]
            fn resolve(provider: &'prov #provider) -> Self {
                #body
            }
            #assembly
        }
    }
}

/// The value of `request` given by the provider `provider` (an expression) of type `provider_ty`.
/// The type is written: inferred from the argument, it would be unknown while rustc first tries to
/// prove the bounds of the call, where every impl of `nject::__private::Resolve` for the value
/// could apply, and rustc would explore the whole dependency chain below it.
pub fn request_value(
    request: &TokenStream,
    provider: &TokenStream,
    provider_ty: &TokenStream,
) -> TokenStream {
    quote! { ::nject::__private::resolve::<#request, #provider_ty>(#provider) }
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

/// Whether a type uses generic params of the struct (`Self` uses them all), type or lifetime.
pub fn uses_params(params: &[&GenericParam], ty: &Type) -> bool {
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
    params.iter().any(|p| match p {
        GenericParam::Lifetime(l) => uses.all || uses.names.contains(&l.lifetime.ident),
        GenericParam::Type(t) => uses.all || uses.names.contains(&t.ident),
        GenericParam::Const(_) => false,
    })
}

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

/// The type of an export or a `#[provide]`, with its elided lifetimes (`&T`, `'_`) borrowing the
/// provider (`'prov`), like factory inputs. Function pointers and `Fn(..)` arguments keep their
/// own elision (ex: `fn(&str)` is higher-ranked).
pub fn elide_to_prov(ty: &Type) -> Type {
    struct Elide;
    impl VisitMut for Elide {
        fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
            if r.lifetime.is_none() {
                r.lifetime = Some(Lifetime::new("'prov", r.and_token.span));
            }
            visit_mut::visit_type_reference_mut(self, r);
        }
        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            if lifetime.ident == "_" {
                *lifetime = Lifetime::new("'prov", lifetime.span());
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
    Elide.visit_type_mut(&mut ty);
    ty
}

/// Fails if the struct declares a lifetime that the generated impls declare too.
pub fn ensure_unreserved_lifetimes(generics: &syn::Generics) -> syn::Result<()> {
    for param in &generics.params {
        if let GenericParam::Lifetime(l) = param
            && l.lifetime.ident == "prov"
        {
            return Err(syn::Error::new(
                l.lifetime.span(),
                "lifetime name `'prov` is reserved: nject declares it for the provider borrow (ex: `#[export(&'prov T, ...)]`). Rename this lifetime (ex: `'a`)",
            ));
        }
    }
    Ok(())
}

/// Shortens an explicit shared-reference output type (`&'long T` -> `&'short T` with
/// `'long: 'short`), keeping the written type on the value expression via `identity::<#ty>`
/// so no lifetime can ever be extended.
pub fn shorten_shared_ref(
    ty: &Type,
    value: TokenStream,
    short: &Lifetime,
) -> (TokenStream, TokenStream, TokenStream, TokenStream) {
    let mut output_ty = ty.clone();
    if let Type::Reference(r) = &mut output_ty
        && r.mutability.is_none()
        && let Some(long) = &r.lifetime
    {
        let outlives = quote! { #long: #short, };
        r.lifetime = Some(short.clone());
        return (
            quote! { #short, },
            outlives,
            quote! { #output_ty },
            quote! { ::core::convert::identity::<#ty>({ #value }) },
        );
    }
    (quote! {}, quote! {}, quote! { #ty }, value)
}

/// Whether a type is a shared reference with a lifetime of its own (not `'static`, nor the provider
/// borrow `'prov`): a "long" reference (see `nject::__private::LongLeaf`), given with a second impl
/// to the temporary providers creating the fields of a struct, for their borrow.
pub fn is_long_ref(ty: &Type) -> bool {
    matches!(ty, Type::Reference(r) if r.mutability.is_none()
        && r.lifetime.as_ref().is_some_and(|l| l.ident != "static" && l.ident != "prov"))
}

/// `shorten_shared_ref`, for the provider borrow only (`'prov: 'short`): what `&'prov self`
/// implies the reference outlives. Unlike `'long: 'short`, valid in a bound for every borrow.
pub fn shorten_shared_ref_to_borrow(
    ty: &Type,
    value: TokenStream,
    short: &Lifetime,
) -> (TokenStream, TokenStream, TokenStream, TokenStream) {
    let (param, outlives, output_ty, result) = shorten_shared_ref(ty, value, short);
    match outlives.is_empty() {
        true => (param, outlives, output_ty, result),
        false => (param, quote! { 'prov: #short, }, output_ty, result),
    }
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
    pub fn field_value(&self, field: &Field, path: TokenStream) -> (TokenStream, TokenStream) {
        let (borrow, reference) = match &field.ty {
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
            Self::None => field.ty.clone(),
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

/// Retain the attribute's span as well as the parser's more specific error.
pub fn parse_attr<T: Parse>(attr: &Attribute, attr_name: &str) -> syn::Result<T> {
    attr.parse_args::<T>().map_err(|e| {
        error::combine(
            syn::Error::new(
                attr.span(),
                format!("Unable to parse {attr_name} attribute."),
            ),
            e,
        )
    })
}

/// Validate field attributes before generating code.
pub fn validate_attrs<'a, T: Parse>(
    attrs: impl IntoIterator<Item = &'a Attribute>,
    attr_name: &str,
) -> syn::Result<()> {
    for attr in attrs {
        parse_attr::<T>(attr, attr_name)?;
    }
    Ok(())
}

/// Ensures a marker attribute (such as `#[import]` or `#[arg]`) has no arguments.
pub fn ensure_path_only_attr(attr: &Attribute, attr_name: &str) -> syn::Result<()> {
    if matches!(attr.meta, syn::Meta::Path(_)) {
        Ok(())
    } else {
        Err(syn::Error::new(
            attr.span(),
            format!("`#[{attr_name}]` does not take arguments"),
        ))
    }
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
