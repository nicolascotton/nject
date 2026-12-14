use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{
    Ident, Lifetime, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    visit_mut::{self, VisitMut},
};

/// Two forms:
/// - Expression: `init!(M1, M2, M3)` or `init!()` -> block expression (no escaping borrows)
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

/// Turn free lifetime names into inference placeholders at the caller. Keep
/// `'static` and `for<...>` binders intact. Return the original free names for diagnostics.
fn module_type(ty: &Type) -> (Type, Vec<Lifetime>) {
    let mut collector = LifetimeCollector {
        bound: Vec::new(),
        lifetimes: Vec::new(),
    };
    let mut ty = ty.clone();
    collector.visit_type_mut(&mut ty);
    (ty, collector.lifetimes)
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

impl VisitMut for LifetimeCollector {
    fn visit_type_fn_ptr_mut(&mut self, i: &mut syn::TypeFnPtr) {
        self.with_bound(i.lifetimes.clone().as_ref(), |v| {
            visit_mut::visit_type_fn_ptr_mut(v, i);
        });
    }

    fn visit_trait_bound_mut(&mut self, i: &mut syn::TraitBound) {
        self.with_bound(i.lifetimes.clone().as_ref(), |v| {
            visit_mut::visit_trait_bound_mut(v, i);
        });
    }

    fn visit_predicate_type_mut(&mut self, i: &mut syn::PredicateType) {
        self.with_bound(i.lifetimes.clone().as_ref(), |v| {
            visit_mut::visit_predicate_type_mut(v, i);
        });
    }

    fn visit_expr_closure_mut(&mut self, i: &mut syn::ExprClosure) {
        self.with_bound(i.lifetimes.clone().as_ref(), |v| {
            visit_mut::visit_expr_closure_mut(v, i);
        });
    }

    fn visit_label_mut(&mut self, _: &mut syn::Label) {}

    fn visit_expr_break_mut(&mut self, i: &mut syn::ExprBreak) {
        if let Some(expr) = &mut i.expr {
            self.visit_expr_mut(expr);
        }
    }

    fn visit_expr_continue_mut(&mut self, _: &mut syn::ExprContinue) {}

    fn visit_lifetime_mut(&mut self, lt: &mut Lifetime) {
        let name = lt.ident.to_string();
        if !self.bound.contains(&name) {
            if !self.lifetimes.iter().any(|l| l.ident == name) {
                self.lifetimes.push(lt.clone());
            }
            if name != "static" {
                *lt = Lifetime::new("'_", lt.span());
            }
        }
    }
}

/// Generates the let-bindings of the intermediate providers, each creating the next module from
/// the exports of the modules before it. The last one holds all the modules, to create the value.
/// Returns the bindings and the expression that finishes construction.
fn gen_chain(
    modules: &[Type],
    name_prefix: &str,
) -> syn::Result<(Vec<TokenStream2>, TokenStream2)> {
    let mut let_bindings = Vec::new();
    let mut last_ref = quote! { &::nject::__private::WithModules::EMPTY };
    let mut previous_fields = Vec::new();
    let mut final_fields = Vec::new();
    let types = modules.iter().map(module_type).collect::<Vec<_>>();
    // Write the list type once. Every binding uses the same ownership decision.
    let marker = format_ident!("__nject_{}_list", name_prefix, span = Span::mixed_site());
    if !types.is_empty() {
        let list = crate::module::export_tree(
            &types.iter().map(|(ty, _)| quote!(#ty)).collect::<Vec<_>>(),
        );
        let_bindings.push(quote!(let #marker = ::core::marker::PhantomData::<#list>;));
    }

    for (i, (ty, lifetimes)) in types.iter().enumerate() {
        validate_module_lifetimes(&modules[i], lifetimes, i > 0)?;
        let module = format_ident!("__nject_{}_m{}", name_prefix, i, span = Span::mixed_site());
        let var_ident = format_ident!("__nject_{}_s{}", name_prefix, i, span = Span::mixed_site());
        let number = i + 1;
        final_fields.push(quote!(#module.finish_binding()));
        let_bindings.push(quote! {
            let #module = ::nject::__private::Binding::<#ty, _, #number>::new(
                ::nject::__private::InitProvider::init(#last_ref), #marker
            );
        });
        if number < modules.len() {
            previous_fields.push(quote!(::nject::__private::Listed::<_, #number>(::nject::__private::AsModule::<()>::as_module(&#module.0))));
            let tree = pair_tree(&previous_fields);
            let_bindings
                .push(quote!(let #var_ident = ::nject::__private::WithModules::new(#tree);));
            last_ref = quote! { &#var_ident };
        }
    }

    if !modules.is_empty() {
        let owned = format_ident!("__nject_{}_owned", name_prefix, span = Span::mixed_site());
        let tree = pair_tree(&final_fields);
        let_bindings.push(quote! {let mut #owned = {
            use ::nject::__private::FinishBinding as _;
            ::nject::__private::WithModules::new(#tree)
        };});
        Ok((let_bindings, quote!(#owned.finish())))
    } else {
        Ok((
            let_bindings,
            quote!(::nject::__private::InitProvider::init(#last_ref)),
        ))
    }
}

/// Bottom-up balanced pair tree of the modules, in the shape of `nject::__private::WithModules`.
fn pair_tree(fields: &[TokenStream2]) -> TokenStream2 {
    if fields.is_empty() {
        return quote!(());
    }
    let mut nodes = fields.to_vec();
    while nodes.len() > 1 {
        nodes = nodes
            .chunks(2)
            .map(|chunk| match chunk {
                [a, b] => quote!(::nject::__private::Pair::new(#a, #b)),
                [last] => last.clone(),
                _ => unreachable!(),
            })
            .collect();
    }
    nodes.pop().unwrap()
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

/// Rejects the lifetimes the listed modules can't have. A module after earlier modules borrows
/// their intermediate provider, which `init!` keeps in local variables, so it can't require
/// `'static`. The first module is created from `&WithModules::EMPTY`, which is `'static`.
fn validate_module_lifetimes(
    module: &Type,
    lifetimes: &[Lifetime],
    has_previous: bool,
) -> syn::Result<()> {
    for lifetime in lifetimes {
        if has_previous && lifetime.ident == "static" && has_static_module_arg(module) {
            return Err(syn::Error::new_spanned(
                module,
                "`init!` cannot create a module with a `'static` lifetime: it borrows the exports of the modules listed before it, which `init!` keeps in local variables. Use a named or elided lifetime with the block form: `init! { let provider: Provider<'_> = FirstModule, SecondModule<'_>; }`",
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
    let (let_bindings, finish) = gen_chain(modules, "expr")?;

    let output = quote! {
        {
            #(#let_bindings)*
            #finish
        }
    };

    Ok(output.into())
}

/// Block form: `init! { let name: Type = M1, M2; ... }` -> statements in enclosing scope
fn handle_init_block(declarations: &[LetDecl]) -> syn::Result<TokenStream> {
    let mut all_tokens = Vec::new();

    for decl in declarations {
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
        let (let_bindings, finish) = gen_chain(&decl.modules, &ident.unraw().to_string())?;
        all_tokens.push(quote! {
            #(#let_bindings)*
            let #mutability #ident #ty_annotation = #finish;
        });
    }

    let output = quote! { #(#all_tokens)* };
    Ok(output.into())
}

#[cfg(test)]
mod tests {
    use super::module_type;
    fn lifetimes_in_type(ty: &syn::Type) -> Vec<syn::Lifetime> {
        module_type(ty).1
    }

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
        let (actual, _) = module_type(&ty);
        assert_eq!(
            quote::quote!(#actual).to_string(),
            quote::quote!(M<'static, '_, '_>).to_string()
        );
    }
}
