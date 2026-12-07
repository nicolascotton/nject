//! Keys used to merge the sources of the same type (exports and `#[provide]`s).
//!
//! Macros can't resolve types, so sources are compared by their tokens:
//! - `written_key` keeps the paths, and only ignores syntax that doesn't change the type
//!   (`Vec::<u8>` and `Vec<u8>`). Its paths are only meaningful where they are written, so it
//!   compares types written on the same struct (ex: the exports of a module).
//! - `tokens_key` also reduces every path to its last segment (`crate::model::User` and `User`
//!   are merged), keeping its generic args: the key of a type *name*, to compare types written
//!   in different places (ex: two modules). Different types with the same name end up merged
//!   too; this is caught by `nject::SameExport`, whose error tells to rename one of them with a
//!   type alias.
use quote::ToTokens;
use syn::{
    GenericArgument, NamedArg, Path, PathArguments, ReturnType, Type, TypeParamBound,
    punctuated::Punctuated,
};

/// What a key keeps of the paths.
#[derive(Clone, Copy)]
enum Paths {
    /// `a::b::C<D>` is `C<D>`.
    LastSegment,
    /// `a::b::C<D>` is kept.
    Written,
}

/// The key of a type compared with types written in the same place: it keeps the paths, and
/// only ignores syntax that doesn't change the type. `Module<u8,>`, `Module::<u8>` and
/// `(Module<u8>)` are `Module<u8>`, but `a::Module` and `b::Module` are different (they can be
/// different types), as are `Module` and `crate::Module` (they can't be told apart).
pub fn written_key(ty: &Type) -> String {
    key(ty, Paths::Written)
}

/// The key of a type name, given as tokens (see the module docs).
pub fn tokens_key(tokens: &proc_macro2::TokenStream) -> String {
    tokens_key_with(tokens, Paths::LastSegment)
}

/// The `written_key` of a type given as tokens.
pub fn tokens_written_key(tokens: &proc_macro2::TokenStream) -> String {
    tokens_key_with(tokens, Paths::Written)
}

fn key(ty: &Type, paths: Paths) -> String {
    let mut ty = ty.clone();
    normalize_type(&mut ty, paths);
    ty.to_token_stream().to_string()
}

/// Falls back to the tokens themselves when they are not a type (ex: a generic param used as a
/// path prefix, substituted by its arg).
fn tokens_key_with(tokens: &proc_macro2::TokenStream, paths: Paths) -> String {
    match syn::parse2::<Type>(tokens.clone()) {
        Ok(ty) => key(&ty, paths),
        Err(_) => tokens.to_string(),
    }
}

fn normalize_type(ty: &mut Type, paths: Paths) {
    match ty {
        // Invisible groups come from `macro_rules!` metavariables (the import's generic args).
        Type::Group(g) => {
            let mut inner = (*g.elem).clone();
            normalize_type(&mut inner, paths);
            *ty = inner;
        }
        Type::Paren(p) => {
            let mut inner = (*p.elem).clone();
            normalize_type(&mut inner, paths);
            *ty = inner;
        }
        Type::Path(p) => {
            match &mut p.qself {
                Some(qself) => {
                    normalize_type(&mut qself.ty, paths);
                    // `<T as a::Trait>::Assoc` → `<T as Trait>::Assoc`
                    let trait_len = qself.position;
                    if let (Paths::LastSegment, true) = (paths, trait_len > 0) {
                        let segments = std::mem::take(&mut p.path.segments);
                        p.path.segments = segments.into_iter().skip(trait_len - 1).collect();
                        qself.position = 1;
                        p.path.leading_colon = None;
                    }
                    for segment in p.path.segments.iter_mut() {
                        normalize_path_arguments(&mut segment.arguments, paths);
                    }
                }
                None => normalize_path(&mut p.path, paths),
            }
        }
        Type::Reference(r) => normalize_type(&mut r.elem, paths),
        Type::Ptr(p) => normalize_type(&mut p.elem, paths),
        Type::Slice(s) => normalize_type(&mut s.elem, paths),
        Type::Array(a) => normalize_type(&mut a.elem, paths),
        Type::Tuple(t) => t.elems.iter_mut().for_each(|t| normalize_type(t, paths)),
        Type::TraitObject(t) => normalize_bounds(&mut t.bounds, paths),
        Type::ImplTrait(t) => normalize_bounds(&mut t.bounds, paths),
        Type::FnPtr(f) => {
            f.inputs
                .iter_mut()
                .for_each(|a| normalize_named_arg(a, paths));
            normalize_return_type(&mut f.output, paths);
        }
        _ => {}
    }
}

/// `a::b::C<D>` → `C<D>`, or only the generic args with `Paths::Written`.
fn normalize_path(path: &mut Path, paths: Paths) {
    match paths {
        Paths::LastSegment => {
            if let Some(mut last) = path.segments.pop() {
                normalize_path_arguments(&mut last.arguments, paths);
                path.segments = Punctuated::new();
                path.segments.push(last);
            }
            path.leading_colon = None;
        }
        Paths::Written => {
            for segment in path.segments.iter_mut() {
                normalize_path_arguments(&mut segment.arguments, paths);
            }
        }
    }
}

fn normalize_path_arguments(arguments: &mut PathArguments, paths: Paths) {
    match arguments {
        PathArguments::AngleBracketed(a) => {
            // `Vec::<T>` and `Vec<T>` are the same type.
            a.colon2_token = None;
            a.args.pop_punct();
            for arg in a.args.iter_mut() {
                match arg {
                    GenericArgument::Type(t) => normalize_type(t, paths),
                    GenericArgument::AssocType(a) => normalize_type(&mut a.ty, paths),
                    GenericArgument::Constraint(c) => normalize_bounds(&mut c.bounds, paths),
                    _ => {}
                }
            }
        }
        PathArguments::Parenthesized(p) => {
            p.inputs
                .iter_mut()
                .for_each(|a| normalize_named_arg(a, paths));
            normalize_return_type(&mut p.output, paths);
        }
        PathArguments::None => {}
    }
}

/// `fn(value: a::B)` → `fn(B)`: argument names are not part of the type.
fn normalize_named_arg(arg: &mut NamedArg, paths: Paths) {
    arg.name = None;
    normalize_type(&mut arg.ty, paths);
}

fn normalize_return_type(output: &mut ReturnType, paths: Paths) {
    if let ReturnType::Type(_, ty) = output {
        normalize_type(ty, paths);
    }
}

/// Normalizes each bound and sorts them: `dyn Send + a::Trait` and `dyn Trait + Send` are the
/// same type.
fn normalize_bounds<P: Default>(bounds: &mut Punctuated<TypeParamBound, P>, paths: Paths) {
    let mut normalized = std::mem::take(bounds)
        .into_iter()
        .map(|mut bound| {
            if let TypeParamBound::Trait(t) = &mut bound {
                normalize_path(&mut t.path, paths);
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
    use super::{Paths, written_key};

    fn key(ty: &str) -> String {
        super::key(&syn::parse_str(ty).unwrap(), Paths::LastSegment)
    }

    fn written(ty: &str) -> String {
        written_key(&syn::parse_str(ty).unwrap())
    }

    #[test]
    fn written_keys_ignore_syntax_only() {
        assert_eq!(written("Module<u8,>"), written("Module<u8>"));
        assert_eq!(
            written("a::Module::<(u8), b::C<D,>>"),
            written("a::Module<u8, b::C<D>>")
        );
        assert_eq!(written("(Module)"), written("Module"));
        assert_eq!(
            written("Box<dyn Send + a::Handler>"),
            written("Box<dyn a::Handler + Send>")
        );
        assert_eq!(written("fn(value: a::B)"), written("fn(a::B)"));
        assert_ne!(written("a::Module"), written("b::Module"));
        assert_ne!(written("Module"), written("crate::Module"));
        assert_ne!(written("Module<a::C>"), written("Module<b::C>"));
        assert_ne!(written("Module<u8>"), written("Module<u16>"));
        assert_ne!(
            written("<B as a::Trait>::Item"),
            written("<B as b::Trait>::Item")
        );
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
