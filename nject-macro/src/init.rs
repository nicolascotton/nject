use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{format_ident, quote};
use syn::{
    GenericArgument, Ident, Lifetime, Token, Type,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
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
                // Consume optional semicolon between/after declarations
                while !input.is_empty() && input.peek(Token![;]) {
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

fn collect_lifetimes_from_type(ty: &Type, lifetimes: &mut Vec<Lifetime>) {
    match ty {
        Type::Path(p) => {
            for segment in &p.path.segments {
                if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        match arg {
                            GenericArgument::Lifetime(lt) => {
                                if !lifetimes.iter().any(|l| l.ident == lt.ident) {
                                    lifetimes.push(lt.clone());
                                }
                            }
                            GenericArgument::Type(t) => {
                                collect_lifetimes_from_type(t, lifetimes);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Type::Reference(r) => {
            if let Some(lt) = &r.lifetime {
                if !lifetimes.iter().any(|l| l.ident == lt.ident) {
                    lifetimes.push(lt.clone());
                }
            }
            collect_lifetimes_from_type(&r.elem, lifetimes);
        }
        _ => {}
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
            .map_or_else(|| format!("Module{index}"), |s| s.ident.to_string()),
        _ => format!("Module{index}"),
    });
    match module_name {
        Some(name) => format_ident!("ModulesListedBefore{}", name),
        None => format_ident!("ModulesListedInInit"),
    }
}

/// Generates the let-bindings of the intermediate providers, each creating the next module from
/// the exports of the modules before it. Returns them with a reference to the last provider.
///
/// Each provider type is declared in the block initializing its variable, so that the names
/// never collide (ex: two `init!` blocks declaring a variable of the same name in one scope).
fn gen_chain(
    modules: &[Type],
    name_prefix: &str,
    include_final_module: bool,
) -> (Vec<proc_macro2::TokenStream>, proc_macro2::TokenStream) {
    let init_ident = provider_name(modules, 0);
    let init_var = format_ident!("__nject_init_{}", name_prefix);

    // `&Unit` of a unit struct is promoted to `&'static`: values created from it can keep
    // references to it (ex: a module borrowing an injectable from the provider).
    let mut let_bindings = vec![quote! {
        let #init_var = {
            #[nject::provider]
            struct #init_ident;
            &#init_ident
        };
    }];

    let mut last_ref = quote! { #init_var };

    let step_count = if include_final_module {
        modules.len()
    } else {
        modules.len().saturating_sub(1)
    };

    for i in 0..step_count {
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

            quote! { #[import] #[provide] #ty }
        });

        let var_ident = format_ident!("__nject_{}_s{}", name_prefix, i);

        let_bindings.push(quote! {
            let #var_ident = {
                #[nject::injectable]
                #[nject::provider]
                struct #step_ident #generic_params (#(#import_fields),*);
                let step: #step_ident = nject::InitProvider::init(#last_ref);
                step
            };
        });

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
                    proc_macro2::Span::call_site(),
                    "init! block requires at least one let declaration",
                ));
            }
            handle_init_block(&declarations)
        }
    }
}

/// Expression form: `init!(M1, M2)` or `init!()` -> block expression
fn handle_init_expr(modules: &[Type]) -> syn::Result<TokenStream> {
    // The intermediate providers are dropped when the expression returns, so the provider
    // can't keep references to them: only the block form keeps them alive.
    for module in modules {
        let mut lifetimes = Vec::new();
        collect_lifetimes_from_type(module, &mut lifetimes);
        if lifetimes.iter().any(|l| l.ident != "static") {
            return Err(syn::Error::new_spanned(
                module,
                "a module with lifetimes keeps references to the exports of the modules listed before it, which `init!(...)` drops when it returns: use the block form, which keeps them alive: `init! { let provider: Provider = FirstModule, SecondModule<'a>; }`",
            ));
        }
    }

    let (let_bindings, last_ref) = gen_chain(modules, "expr", true);

    let output = quote! {
        {
            #(#let_bindings)*
            nject::InitProvider::init(#last_ref)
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
        let (let_bindings, last_ref) = gen_chain(&decl.modules, &ident.to_string(), false);
        all_tokens.push(quote! {
            #(#let_bindings)*
            let #mutability #ident #ty_annotation = nject::InitProvider::init(#last_ref);
        });
    }

    let output = quote! { #(#all_tokens)* };
    Ok(output.into())
}
