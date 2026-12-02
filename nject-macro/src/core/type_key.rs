//! Keys comparing types by *name*, where macros can't resolve types: the modules imported twice by
//! a provider, reported with a clearer error than conflicting implementations.
use quote::ToTokens;
use syn::{
    AngleBracketedGenericArguments, Type,
    visit_mut::{self, VisitMut},
};

/// The key of an imported module type, to find modules imported twice. It keeps the paths
/// (`a::Module` and `b::Module` can be different modules), and only ignores syntax that doesn't
/// change the type: `Module<u8,>` and `Module::<u8>` are `Module<u8>`.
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

#[cfg(test)]
mod tests {
    use super::import_key;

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
}
