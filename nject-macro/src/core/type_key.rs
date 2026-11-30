//! Keys used to merge the exports of the same type.
//!
//! Macros can't resolve types, so exports are merged by type *name*: every path is reduced to
//! its last segment (`crate::model::User` and `User` are merged), keeping its generic args.
//! Different types with the same name end up merged too; this is caught by `nject::SameExport`,
//! whose error tells to rename one of them with a type alias.
use quote::ToTokens;
use syn::{
    AngleBracketedGenericArguments, GenericArgument, NamedArg, Path, PathArguments, ReturnType,
    Type, TypeParamBound,
    punctuated::Punctuated,
    visit_mut::{self, VisitMut},
};

/// The key of an imported module type, to find modules imported twice. Unlike `type_key`, it
/// keeps the paths (`a::Module` and `b::Module` can be different modules), and only ignores
/// syntax that doesn't change the type: `Module<u8,>` and `Module::<u8>` are `Module<u8>`.
pub fn import_key(ty: &Type) -> String {
    struct Syntax;
    impl VisitMut for Syntax {
        fn visit_type_mut(&mut self, ty: &mut Type) {
            // `(Module)` is `Module`; invisible groups come from `macro_rules!` metavariables.
            loop {
                let inner = match ty {
                    Type::Paren(p) => (*p.elem).clone(),
                    Type::Group(g) => (*g.elem).clone(),
                    _ => break,
                };
                *ty = inner;
            }
            visit_mut::visit_type_mut(self, ty);
        }

        fn visit_angle_bracketed_generic_arguments_mut(
            &mut self,
            args: &mut AngleBracketedGenericArguments,
        ) {
            args.colon2_token = None;
            args.args.pop_punct();
            visit_mut::visit_angle_bracketed_generic_arguments_mut(self, args);
        }
    }
    let mut ty = ty.clone();
    Syntax.visit_type_mut(&mut ty);
    ty.to_token_stream().to_string()
}

/// The merge key of a type.
pub fn type_key(ty: &Type) -> String {
    let mut ty = ty.clone();
    normalize_type(&mut ty);
    ty.to_token_stream().to_string()
}

/// The merge key of a type given as tokens. Falls back to the tokens themselves when they are
/// not a type (ex: a generic param used as a path prefix, substituted by its arg).
pub fn tokens_key(tokens: &proc_macro2::TokenStream) -> String {
    match syn::parse2::<Type>(tokens.clone()) {
        Ok(ty) => type_key(&ty),
        Err(_) => tokens.to_string(),
    }
}

fn normalize_type(ty: &mut Type) {
    match ty {
        // Invisible groups come from `macro_rules!` metavariables (the import's generic args).
        Type::Group(g) => {
            let mut inner = (*g.elem).clone();
            normalize_type(&mut inner);
            *ty = inner;
        }
        Type::Paren(p) => {
            let mut inner = (*p.elem).clone();
            normalize_type(&mut inner);
            *ty = inner;
        }
        Type::Path(p) => {
            match &mut p.qself {
                // `<T as a::Trait>::Assoc` → `<T as Trait>::Assoc`
                Some(qself) => {
                    normalize_type(&mut qself.ty);
                    let trait_len = qself.position;
                    if trait_len > 0 {
                        let segments = std::mem::take(&mut p.path.segments);
                        p.path.segments = segments.into_iter().skip(trait_len - 1).collect();
                        qself.position = 1;
                    }
                    p.path.leading_colon = None;
                    for segment in p.path.segments.iter_mut() {
                        normalize_path_arguments(&mut segment.arguments);
                    }
                }
                None => normalize_path(&mut p.path),
            }
        }
        Type::Reference(r) => normalize_type(&mut r.elem),
        Type::Ptr(p) => normalize_type(&mut p.elem),
        Type::Slice(s) => normalize_type(&mut s.elem),
        Type::Array(a) => normalize_type(&mut a.elem),
        Type::Tuple(t) => t.elems.iter_mut().for_each(normalize_type),
        Type::TraitObject(t) => normalize_bounds(&mut t.bounds),
        Type::ImplTrait(t) => normalize_bounds(&mut t.bounds),
        Type::FnPtr(f) => {
            f.inputs.iter_mut().for_each(normalize_named_arg);
            normalize_return_type(&mut f.output);
        }
        _ => {}
    }
}

/// `a::b::C<D>` → `C<D>`
fn normalize_path(path: &mut Path) {
    if let Some(mut last) = path.segments.pop() {
        normalize_path_arguments(&mut last.arguments);
        path.segments = Punctuated::new();
        path.segments.push(last);
    }
    path.leading_colon = None;
}

fn normalize_path_arguments(arguments: &mut PathArguments) {
    match arguments {
        PathArguments::AngleBracketed(a) => {
            // `Vec::<T>` and `Vec<T>` are the same type.
            a.colon2_token = None;
            a.args.pop_punct();
            for arg in a.args.iter_mut() {
                match arg {
                    GenericArgument::Type(t) => normalize_type(t),
                    GenericArgument::AssocType(a) => normalize_type(&mut a.ty),
                    GenericArgument::Constraint(c) => normalize_bounds(&mut c.bounds),
                    _ => {}
                }
            }
        }
        PathArguments::Parenthesized(p) => {
            p.inputs.iter_mut().for_each(normalize_named_arg);
            normalize_return_type(&mut p.output);
        }
        PathArguments::None => {}
    }
}

/// `fn(value: a::B)` → `fn(B)`: argument names are not part of the type.
fn normalize_named_arg(arg: &mut NamedArg) {
    arg.name = None;
    normalize_type(&mut arg.ty);
}

fn normalize_return_type(output: &mut ReturnType) {
    if let ReturnType::Type(_, ty) = output {
        normalize_type(ty);
    }
}

/// Normalizes each bound and sorts them: `dyn Send + a::Trait` and `dyn Trait + Send` are the
/// same type.
fn normalize_bounds<P: Default>(bounds: &mut Punctuated<TypeParamBound, P>) {
    let mut normalized = std::mem::take(bounds)
        .into_iter()
        .map(|mut bound| {
            if let TypeParamBound::Trait(t) = &mut bound {
                normalize_path(&mut t.path);
                // `dyn (Trait)` is `dyn Trait`.
                t.paren_token = None;
            }
            (bound.to_token_stream().to_string(), bound)
        })
        .collect::<Vec<_>>();
    normalized.sort_by(|(a, _), (b, _)| a.cmp(b));
    bounds.extend(normalized.into_iter().map(|(_, bound)| bound));
}

#[cfg(test)]
mod tests {
    use super::{import_key, type_key};

    fn key(ty: &str) -> String {
        type_key(&syn::parse_str(ty).unwrap())
    }

    fn import(ty: &str) -> String {
        import_key(&syn::parse_str(ty).unwrap())
    }

    #[test]
    fn import_keys_ignore_syntax_only() {
        assert_eq!(import("Module<u8,>"), import("Module<u8>"));
        assert_eq!(
            import("a::Module::<(u8), b::C<D,>>"),
            import("a::Module<u8, b::C<D>>")
        );
        assert_eq!(import("(Module)"), import("Module"));
        assert_ne!(import("a::Module"), import("b::Module"));
        assert_ne!(import("Module<a::C>"), import("Module<b::C>"));
        assert_ne!(import("Module<u8>"), import("Module<u16>"));
    }

    #[test]
    fn paths_are_reduced_to_their_last_segment() {
        assert_eq!(key("crate::model::User"), key("User"));
        assert_eq!(key("::std::string::String"), key("String"));
        assert_eq!(key("self::User"), key("super::User"));
    }

    #[test]
    fn generic_args_are_normalized() {
        assert_eq!(
            key("std::sync::Arc<dyn crate::Handler>"),
            key("Arc<dyn Handler>")
        );
        assert_eq!(key("Vec::<a::B>"), key("Vec<B>"));
        assert_eq!(key("Vec<B,>"), key("Vec<B>"));
        assert_eq!(
            key("Box<dyn Iterator<Item = a::B>>"),
            key("Box<dyn Iterator<Item = B>>")
        );
        assert_eq!(key("Box<dyn Fn(a::B) -> c::D>"), key("Box<dyn Fn(B) -> D>"));
        assert_ne!(key("Vec<u8>"), key("Vec<u16>"));
    }

    #[test]
    fn references_and_compound_types_are_normalized() {
        assert_eq!(key("&'prov dyn crate::Greeter"), key("&'prov dyn Greeter"));
        assert_eq!(key("&'prov (dyn Greeter)"), key("&'prov dyn Greeter"));
        assert_eq!(key("(a::B, [c::D; 2], &[e::F])"), key("(B, [D; 2], &[F])"));
        assert_eq!(key("fn(value: a::B) -> c::D"), key("fn(B) -> D"));
        assert_ne!(key("&'prov dyn Greeter"), key("&'static dyn Greeter"));
        assert_ne!(key("&dyn Greeter"), key("&mut dyn Greeter"));
    }

    #[test]
    fn trait_object_bounds_are_sorted() {
        assert_eq!(
            key("Box<dyn Send + crate::Handler + Sync>"),
            key("Box<dyn Handler + Sync + Send>")
        );
    }

    #[test]
    fn qualified_paths_keep_their_associated_item() {
        assert_eq!(
            key("<a::B as core::iter::Iterator>::Item"),
            key("<B as Iterator>::Item")
        );
        assert_ne!(key("<B as Iterator>::Item"), key("Item"));
    }
}
