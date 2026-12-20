//! Compose modules using the same import slots as providers. The local resolver sees all
//! children, while the public tree only forwards imports marked `#[export]`.

use crate::core::DeriveInput;
use crate::module::export_tree;
use crate::provider::gen_imports_for_import_attr;
use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(crate) struct Children {
    pub count: usize,
    pub local: TokenStream,
    pub eager_local: TokenStream,
    pub public: Option<TokenStream>,
    /// The types of the children forwarded with `#[export]`, in import order.
    pub forwarded: Vec<TokenStream>,
    pub eager: Option<TokenStream>,
    pub output: TokenStream,
    pub borrow_bounds: TokenStream,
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
            eager_local: quote!(::nject::__private::Empty),
            public: None,
            forwarded: Vec::new(),
            eager: None,
            output: quote!(),
            borrow_bounds: quote!(),
        });
    }
    let ident = &input.ident;
    let params = input.generic_params();
    let keys = input.generic_keys();
    let predicates = input.where_predicates();
    let parent = quote!(#ident<#(#keys),*>);
    let (imports, children) =
        gen_imports_for_import_attr(ident, &params, &keys, &predicates, &fields, &indexes)?;
    let dual = input
        .attrs
        .iter()
        .any(|a| a.path().is_ident("__nject_sources"));
    let resolver = (!dual).then(|| quote!(#(#imports)*));
    let context = quote!(::nject::__private::Context<#provider, Self, #slot>);
    let mut borrow_bounds = TokenStream::new();
    let mut local = Vec::new();
    let mut eager_local = Vec::new();
    let mut public = Vec::new();
    let mut forwarded = Vec::new();
    let mut eager_leaves = Vec::new();
    let mut forwarding = Vec::new();
    for (i, child) in children.iter().enumerate() {
        let (ty, path) = (&child.ty, &child.path);
        let n = i + 1;
        let eager = n + count;
        let leaf = quote!(::nject::__private::ReExport<#ty, #n, #eager>);
        local.push(leaf.clone());
        let eager_leaf = quote!(::nject::__private::EagerChild<#ty, #n, #eager>);
        eager_local.push(eager_leaf.clone());
        borrow_bounds.extend(quote! {
            #ty: ::nject::__private::AsModule<#provider>,
            <#ty as ::nject::__private::AsModule<#provider>>::Module: ::nject::__private::BorrowableModule<#provider>,
        });
        let as_module = quote!(::nject::__private::AsModule<&'prov ()>);
        let module = quote!(<#ty as #as_module>::Module);
        let exported = fields[indexes[i]]
            .attrs
            .iter()
            .any(|a| a.path().is_ident("export") && matches!(a.meta, syn::Meta::Path(_)));
        if exported {
            forwarded.push(ty.clone());
            public.push(leaf);
            eager_leaves.push(eager_leaf);
        }
        let eager_values = quote!(::nject::__private::EagerValues<'prov, #requested, #provider, ::nject::__private::Number<#n>>);
        forwarding.push(quote! {
            impl<'prov, #(#params,)* #provider, #requested> ::nject::__private::EagerVia<'prov, #requested, #provider, #n> for #parent
                where #ty: #as_module, #module: #eager_values, #predicates {
                const COUNT: usize = <#module as #eager_values>::COUNT;
                #[inline]
                fn eager_via(&'prov self, requester: &'prov #provider, index: usize) -> ::core::option::Option<#requested> {
                    <#module as #eager_values>::nth_eager(<#ty as #as_module>::as_module(&self.#path), requester, index)
                }
            }
        });
        for (short, during_init) in [(false, false), (true, false), (false, true), (true, true)] {
            let (tr, method) = if short {
                (quote!(RefInjectableBorrow), quote!(inject_borrow))
            } else {
                (quote!(RefInjectable), quote!(inject))
            };
            let key = if during_init { eager } else { n };
            let (give, call) = match (during_init, short) {
                (false, false) => (quote!(ModuleProvide), quote!(module_provide)),
                (false, true) => (quote!(ModuleProvideShort), quote!(module_provide_short)),
                (true, false) => (quote!(ModuleProvideEager), quote!(module_provide_eager)),
                (true, true) => (
                    quote!(ModuleProvideEagerShort),
                    quote!(module_provide_eager_short),
                ),
            };
            let give = quote!(::nject::__private::#give<'prov,#requested,#context,::nject::__private::Number<#n>>);
            forwarding.push(quote! {
                impl<'prov, #(#params,)* #provider, #slot, #requested> ::nject::__private::#tr<'prov, ::nject::__private::At<#key>, #requested, #provider, #slot> for #parent
                where #slot:'prov, #ty:#as_module, #module:#give, #predicates {
                    #[inline]
                    fn #method(&'prov self, provider: &'prov #provider) -> #requested {
                        <#module as #give>::#call(<#ty as #as_module>::as_module(&self.#path),::nject::__private::Context::of(provider))
                    }
                }
            });
        }
    }
    Ok(Children {
        count,
        local: export_tree(&local),
        eager_local: export_tree(&eager_local),
        public: (!public.is_empty()).then(|| export_tree(&public)),
        forwarded,
        eager: (!eager_leaves.is_empty()).then(|| export_tree(&eager_leaves)),
        output: quote!(#resolver #(#forwarding)*),
        borrow_bounds,
    })
}
