use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2, TokenTree};
use quote::{ToTokens, format_ident, quote};
use syn::{
    Ident, Lifetime, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    visit::Visit,
};

/// Two forms:
/// - Expression: `init!(M1, M2, M3)` or `init!()` -> block expression (owned modules only)
/// - Block:
///   ```ignore
///   init! {
///       let [mut] name [: Type] = M1, M2;
///       let [mut] name [: Type];
///       let [mut] name [: Type] = M3;
///   }
///   ```
///   For statements in enclosing scope (supports borrowing, multiple declarations)
enum InitInput {
    Expr { modules: Vec<Type> },
    Block { declarations: Vec<LetDecl> },
}

struct LetDecl {
    is_mut: bool,
    ident: Ident,
    ty: Option<Type>,
    modules: Vec<Type>,
}

impl Parse for InitInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![let]) {
            let mut declarations = Vec::new();
            while !input.is_empty() {
                declarations.push(input.parse::<LetDecl>()?);
                // Declarations are separated by `;`, optional after the last one.
                if !input.is_empty() {
                    if !input.peek(Token![;]) {
                        return Err(input.error("expected `;` after the declaration"));
                    }
                    input.parse::<Token![;]>()?;
                }
            }
            Ok(InitInput::Block { declarations })
        } else {
            let modules = Punctuated::<Type, Token![,]>::parse_terminated(input)?;
            Ok(InitInput::Expr {
                modules: modules.into_iter().collect(),
            })
        }
    }
}

impl Parse for LetDecl {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![let]>()?;
        let is_mut = if input.peek(Token![mut]) {
            input.parse::<Token![mut]>()?;
            true
        } else {
            false
        };
        let ident = input.parse::<Ident>()?;
        let ty = if input.peek(Token![:]) {
            input.parse::<Token![:]>()?;
            Some(input.parse::<Type>()?)
        } else {
            None
        };
        let mut modules = Vec::new();
        if input.peek(Token![=]) {
            input.parse::<Token![=]>()?;
            while !input.is_empty() && !input.peek(Token![;]) {
                modules.push(input.parse::<Type>()?);

                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                } else {
                    break;
                }
            }
        }
        Ok(LetDecl {
            is_mut,
            ident,
            ty,
            modules,
        })
    }
}

/// The lifetimes written in a type (ex: `'a` in `Module<'a>` or `Module<(&'a T, u8)>`), once each
/// and in order, except those declared by `for<...>`.
fn lifetimes_in_type(ty: &Type) -> Vec<Lifetime> {
    let mut collector = LifetimeCollector {
        bound: Vec::new(),
        lifetimes: Vec::new(),
    };
    collector.visit_type(ty);
    collector.lifetimes
}

/// Adds the lifetimes of a type that the intermediate providers declare as params: `'static` and
/// `'_` can't be declared.
fn collect_lifetimes_from_type(ty: &Type, lifetimes: &mut Vec<Lifetime>) {
    for lifetime in lifetimes_in_type(ty) {
        if lifetime.ident != "static"
            && lifetime.ident != "_"
            && !lifetimes.iter().any(|l| l.ident == lifetime.ident)
        {
            lifetimes.push(lifetime);
        }
    }
}

struct LifetimeCollector {
    bound: Vec<String>,
    lifetimes: Vec<Lifetime>,
}

impl LifetimeCollector {
    fn with_bound(&mut self, bound: Option<&syn::BoundLifetimes>, visit: impl FnOnce(&mut Self)) {
        let prev_len = self.bound.len();
        if let Some(bound) = bound {
            for param in &bound.lifetimes {
                if let syn::GenericParam::Lifetime(lt) = param {
                    self.bound.push(lt.lifetime.ident.to_string());
                }
            }
        }
        visit(self);
        self.bound.truncate(prev_len);
    }
}

impl<'ast> Visit<'ast> for LifetimeCollector {
    fn visit_type_fn_ptr(&mut self, i: &'ast syn::TypeFnPtr) {
        self.with_bound(i.lifetimes.as_ref(), |v| {
            syn::visit::visit_type_fn_ptr(v, i);
        });
    }

    fn visit_trait_bound(&mut self, i: &'ast syn::TraitBound) {
        self.with_bound(i.lifetimes.as_ref(), |v| {
            syn::visit::visit_trait_bound(v, i);
        });
    }

    fn visit_predicate_type(&mut self, i: &'ast syn::PredicateType) {
        self.with_bound(i.lifetimes.as_ref(), |v| {
            syn::visit::visit_predicate_type(v, i);
        });
    }

    fn visit_expr_closure(&mut self, i: &'ast syn::ExprClosure) {
        self.with_bound(i.lifetimes.as_ref(), |v| {
            syn::visit::visit_expr_closure(v, i);
        });
    }

    fn visit_label(&mut self, _: &'ast syn::Label) {}

    fn visit_expr_break(&mut self, i: &'ast syn::ExprBreak) {
        if let Some(expr) = &i.expr {
            self.visit_expr(expr);
        }
    }

    fn visit_expr_continue(&mut self, _: &'ast syn::ExprContinue) {}

    fn visit_lifetime(&mut self, lt: &'ast Lifetime) {
        let name = lt.ident.to_string();
        if !self.bound.contains(&name) && !self.lifetimes.iter().any(|l| l.ident == name) {
            self.lifetimes.push(lt.clone());
        }
    }
}

/// Name of the intermediate provider holding the modules listed before `modules[index]` (all of
/// them if `index` is past the end). It appears in errors, ex: "`u16` cannot be provided by
/// `ModulesListedBeforePoolModule`" when creating `PoolModule` requires an unlisted export.
fn provider_name(modules: &[Type], index: usize) -> Ident {
    let module_name = modules.get(index).map(|m| match m {
        Type::Path(p) => p
            .path
            .segments
            .last()
            .map_or_else(|| format!("Module{index}"), |s| s.ident.unraw().to_string()),
        _ => format!("Module{index}"),
    });
    let mut name = match module_name {
        Some(name) => format_ident!("ModulesListedBefore{}", name),
        None => format_ident!("ModulesListedInInit"),
    };
    // A module path (including any generic arguments) in the generated
    // struct must still resolve to the user's type, not to the struct itself.
    fn contains(tokens: TokenStream2, name: &Ident) -> bool {
        tokens.into_iter().any(|t| match t {
            TokenTree::Ident(i) => i.unraw() == *name,
            TokenTree::Group(g) => contains(g.stream(), name),
            _ => false,
        })
    }
    while modules.iter().any(|m| contains(m.to_token_stream(), &name)) {
        name = format_ident!("{name}_");
    }
    name
}

/// Generates the let-bindings of the intermediate providers, each creating the next module from
/// the exports of the modules before it. The last one holds all the modules, to create the value.
/// Returns them with a reference to the last provider.
///
/// Each provider type is declared in the block initializing its variable, so that the names
/// never collide (ex: two `init!` blocks declaring a variable of the same name in one scope).
fn gen_chain(modules: &[Type], name_prefix: &str) -> (Vec<TokenStream2>, TokenStream2) {
    let init_ident = provider_name(modules, 0);
    let init_var = format_ident!("__nject_init_{}", name_prefix);

    // `&Unit` of a unit struct is promoted to `&'static`: values created from it can keep
    // references to it (ex: a module borrowing an injectable from the provider).
    let mut let_bindings = vec![quote! {
        let #init_var = {
            #[::nject::provider]
            struct #init_ident;
            &#init_ident
        };
    }];

    let mut last_ref = quote! { #init_var };
    let mut previous_fields = Vec::new();

    for i in 0..modules.len() {
        let step_ident = provider_name(modules, i + 1);
        let step_modules = &modules[0..=i];
        let chain_lifetime = Lifetime::new("'nject_init", Span::call_site());

        // Collect unique lifetimes from all module types in this step
        let mut lifetimes = Vec::new();
        if i > 0 {
            lifetimes.push(chain_lifetime.clone());
        }
        for m in step_modules {
            collect_lifetimes_from_type(m, &mut lifetimes);
        }

        let generic_params = if lifetimes.is_empty() {
            quote! {}
        } else {
            quote! { <#(#lifetimes),*> }
        };

        let import_fields = step_modules.iter().enumerate().map(|(module_index, m)| {
            let ty = if module_index < i {
                quote! { &#chain_lifetime #m }
            } else {
                quote! { #m }
            };

            quote! { #[import] #ty }
        });

        // Each listed module is provided by reference, unless it exports a reference to itself:
        // the step provider gets it as an injectable, which the modules' exports win over.
        let implicit_refs = step_modules.iter().enumerate().map(|(j, m)| {
            let field = syn::Index::from(j);
            let (lt, value) = if j < i {
                (chain_lifetime.clone(), quote!(provider.#field))
            } else {
                (
                    Lifetime::new("'prov", Span::call_site()),
                    quote!(&provider.#field),
                )
            };
            quote! {
                impl<'prov, #(#lifetimes),*> ::nject::Injectable<'prov, #step_ident #generic_params> for &#lt #m {
                    #[inline]
                    fn inject(provider: &'prov #step_ident #generic_params) -> Self {
                        #value
                    }
                }
            }
        });

        let var_ident = format_ident!("__nject_{}_s{}", name_prefix, i);

        let_bindings.push(quote! {
            let #var_ident = {
                #[::nject::provider]
                struct #step_ident #generic_params (#(#import_fields),*);
                #(#implicit_refs)*
                #step_ident(#(#previous_fields,)* ::nject::InitProvider::init(#last_ref))
            };
        });

        // Carry the actual instance, even if its `&Self` export returns a
        // different one. Only the new module needs dependency injection.
        let field = syn::Index::from(i);
        previous_fields.push(quote!(&#var_ident.#field));
        last_ref = quote! { &#var_ident };
    }

    (let_bindings, last_ref)
}

pub(crate) fn handle_init(item: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<InitInput>(item)?;

    match input {
        InitInput::Expr { modules } => handle_init_expr(&modules),
        InitInput::Block { declarations } => {
            if declarations.is_empty() {
                return Err(syn::Error::new(
                    Span::call_site(),
                    "init! block requires at least one let declaration",
                ));
            }
            handle_init_block(&declarations)
        }
    }
}

/// Rejects the lifetimes the listed modules can't have. A module is created from an intermediate
/// provider, which it borrows for its lifetimes: they can't be `'static`, since `init!` keeps the
/// intermediate providers in local variables.
fn validate_module_lifetimes(module: &Type, allow_elided: bool) -> syn::Result<()> {
    for lifetime in lifetimes_in_type(module) {
        if lifetime.ident == "static" && has_static_module_arg(module) {
            return Err(syn::Error::new_spanned(
                module,
                "`init!` cannot create a module with a `'static` lifetime: it borrows the exports of the modules listed before it, which `init!` keeps in local variables. Use a named lifetime with the block form: `init! { let provider: Provider<'_> = FirstModule, SecondModule<'a>; }`",
            ));
        }
        if lifetime.ident == "_" && !allow_elided {
            return Err(syn::Error::new_spanned(
                module,
                "name the lifetimes of the listed modules, of any name (ex: `SecondModule<'a>`): `init!` declares them",
            ));
        }
    }
    Ok(())
}

// A direct `Module<'static>` asks the injectable module to borrow its
// provider for `'static`. A type argument such as `fn(&'static str)` doesn't.
fn has_static_module_arg(module: &Type) -> bool {
    let Type::Path(path) = module else {
        return false;
    };
    path.path.segments.last().is_some_and(|s| {
        matches!(&s.arguments, syn::PathArguments::AngleBracketed(args) if args.args.iter().any(|a| {
            matches!(a, syn::GenericArgument::Lifetime(l) if l.ident == "static")
        }))
    })
}

/// Expression form: `init!(M1, M2)` or `init!()` -> block expression
fn handle_init_expr(modules: &[Type]) -> syn::Result<TokenStream> {
    // The intermediate providers are dropped when the expression returns, so the provider
    // can't keep references to them: only the block form keeps them alive.
    for module in modules {
        validate_module_lifetimes(module, true)?;
        if lifetimes_in_type(module)
            .iter()
            .any(|l| l.ident != "static")
        {
            return Err(syn::Error::new_spanned(
                module,
                "a module with lifetimes keeps references to the exports of the modules listed before it, which `init!(...)` drops when it returns: use the block form, which keeps them alive: `init! { let provider: Provider = FirstModule, SecondModule<'a>; }`",
            ));
        }
    }

    let (let_bindings, last_ref) = gen_chain(modules, "expr");

    let output = quote! {
        {
            #(#let_bindings)*
            ::nject::InitProvider::init(#last_ref)
        }
    };

    Ok(output.into())
}

/// Block form: `init! { let name: Type = M1, M2; ... }` -> statements in enclosing scope
fn handle_init_block(declarations: &[LetDecl]) -> syn::Result<TokenStream> {
    let mut all_tokens = Vec::new();

    for decl in declarations {
        for module in &decl.modules {
            validate_module_lifetimes(module, false)?;
        }
        let mutability = if decl.is_mut {
            quote! { mut }
        } else {
            quote! {}
        };

        let ty_annotation = match &decl.ty {
            Some(t) => quote! { : #t },
            None => quote! {},
        };

        let ident = &decl.ident;
        let (let_bindings, last_ref) = gen_chain(&decl.modules, &ident.unraw().to_string());
        all_tokens.push(quote! {
            #(#let_bindings)*
            let #mutability #ident #ty_annotation = ::nject::InitProvider::init(#last_ref);
        });
    }

    let output = quote! { #(#all_tokens)* };
    Ok(output.into())
}

#[cfg(test)]
mod tests {
    use super::{collect_lifetimes_from_type, lifetimes_in_type};

    fn names(lifetimes: &[syn::Lifetime]) -> Vec<String> {
        lifetimes.iter().map(|l| l.ident.to_string()).collect()
    }

    #[test]
    fn lifetimes_are_collected_at_any_depth_once_each() {
        let ty =
            syn::parse_str("M<'a, (&'b u8, [&'a u8; 2]), Box<dyn Tr + 'c>, <&'d X as Tr>::Out>")
                .unwrap();
        assert_eq!(names(&lifetimes_in_type(&ty)), ["a", "b", "c", "d"]);
    }

    #[test]
    fn higher_ranked_lifetimes_are_skipped() {
        let ty = syn::parse_str("M<'a, Box<dyn for<'b, 'c> Fn(&'b u8, &'c u8)>>").unwrap();
        assert_eq!(names(&lifetimes_in_type(&ty)), ["a"]);
    }

    #[test]
    fn higher_ranked_lifetimes_do_not_hide_later_free_lifetimes() {
        let ty = syn::parse_str("M<for<'a> fn(&'a str), &'a u8>").unwrap();
        assert_eq!(names(&lifetimes_in_type(&ty)), ["a"]);
    }

    #[test]
    fn static_and_elided_lifetimes_are_not_declared() {
        let ty = syn::parse_str("M<'static, '_, 'a>").unwrap();
        let mut lifetimes = Vec::new();
        collect_lifetimes_from_type(&ty, &mut lifetimes);
        assert_eq!(names(&lifetimes), ["a"]);
    }
}
