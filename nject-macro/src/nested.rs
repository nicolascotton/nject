//! Compose modules using the same import slots as providers. The local resolver sees all
//! children, while the public tree only forwards imports marked `#[export]`.

use crate::core::{DeriveInput, fresh_ident};
use crate::module::export_tree;
use crate::provider::{gen_imports_for_import_attr, gen_sources};
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::Ident;

pub(crate) struct Children {
    pub count: usize,
    pub local: TokenStream,
    pub public: Option<TokenStream>,
    pub output: TokenStream,
}

pub(crate) fn is_import(f: &syn::Field) -> bool {
    f.attrs.iter().any(|a| a.path().is_ident("import"))
}

pub(crate) fn children(
    input: &DeriveInput,
    provider: &Ident,
    slot: &Ident,
    requested: &Ident,
) -> syn::Result<Children> {
    let fields = input.fields().iter().collect::<Vec<_>>();
    let indexes = crate::provider::import_indexes(&fields)?;
    let count = indexes.len();
    if count == 0 {
        return Ok(Children {
            count,
            local: quote!(::nject::__private::Empty),
            public: None,
            output: quote!(),
        });
    }
    let ident = &input.ident;
    let params = input.generic_params();
    let keys = input.generic_keys();
    let predicates = input.where_predicates();
    let parent = quote!(#ident<#(#keys),*>);
    let (imports, children) =
        gen_imports_for_import_attr(ident, &params, &keys, &predicates, &fields, &indexes)?;
    let resolver = (!input.attrs.iter().any(|a| a.path().is_ident("__nject_sources"))).then(|| {
        let sources = gen_sources(ident, &params, &parent, &predicates, &children, &[]);
        let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &input.to_token_stream());
        quote! {
            #(#imports)*
            #sources
            impl<'prov, #(#params,)* #slot, const #limit: usize> ::nject::__private::OwnerOf<'prov, #slot, #limit> for #parent where #predicates {
                type Owner = Self;
                #[inline]
                fn owner(&'prov self) -> &'prov Self { self }
            }
        }
    });
    let mut local = Vec::new();
    let mut public = Vec::new();
    let mut forwarding = Vec::new();
    for (i, child) in children.iter().enumerate() {
        let (ty, path) = (&child.ty, &child.path);
        let n = i + 1;
        let eager = n + count;
        local.push(quote!(::nject::__private::ModuleLeaf<#ty, #n>));
        let exported = fields[indexes[i]]
            .attrs
            .iter()
            .any(|a| a.path().is_ident("export") && matches!(a.meta, syn::Meta::Path(_)));
        if exported {
            public.push(quote!(::nject::__private::ReExport<#ty, #n, #eager>));
        }
        for (short, during_init) in [(false, false), (true, false), (false, true), (true, true)] {
            if !exported && (short || during_init) {
                continue;
            }
            let (tr, method) = if short {
                (quote!(RefInjectableBorrow), quote!(inject_borrow))
            } else {
                (quote!(RefInjectable), quote!(inject))
            };
            let key = if during_init { eager } else { n };
            let (call, bounds) = if during_init {
                let as_module = quote!(::nject::__private::AsModule<&'prov ()>);
                let (tr, method) = if short {
                    (
                        quote!(ModuleProvideEagerShort),
                        quote!(module_provide_eager_short),
                    )
                } else {
                    (quote!(ModuleProvideEager), quote!(module_provide_eager))
                };
                let give = quote!(::nject::__private::#tr<'prov, #requested, Self, ::nject::__private::Number<#n>>);
                let module = quote!(<#ty as #as_module>::Module);
                (
                    quote!(<#module as #give>::#method(<#ty as #as_module>::as_module(&self.#path), self)),
                    quote!(#ty: #as_module, #module: #give,),
                )
            } else {
                let (tr, method) = if short {
                    (quote!(ProvideAtBorrow), quote!(provide_at_borrow))
                } else {
                    (quote!(ProvideAt), quote!(provide_at))
                };
                let give =
                    quote!(::nject::__private::#tr<'prov, #requested, ::nject::__private::At<#n>>);
                (quote!(<Self as #give>::#method(self)), quote!(Self: #give,))
            };
            forwarding.push(quote! {
                impl<'prov, #(#params,)* #provider, #slot, #requested> ::nject::__private::#tr<'prov, ::nject::__private::At<#key>, #requested, #provider, #slot> for #parent
                where #bounds #predicates {
                    #[inline]
                    fn #method(&'prov self, _: &'prov #provider) -> #requested { #call }
                }
            });
        }
    }
    Ok(Children {
        count,
        local: export_tree(&local),
        public: (!public.is_empty()).then(|| export_tree(&public)),
        output: quote!(#resolver #(#forwarding)*),
    })
}
