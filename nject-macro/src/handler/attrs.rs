//! The attributes of the function: what goes to the generated items, and what it keeps.
use syn::punctuated::Punctuated;
use syn::{Attribute, FnArg, ItemFn, Meta, Token};

/// Whether an attribute gives a dependency: `#[inject(..)]`, or a `#[cfg_attr]` applying only it,
/// which goes to the field as is, as on the field of an `#[injectable]` struct.
pub(super) fn is_inject(attr: &Attribute) -> bool {
    injects(&attr.meta)
}

fn injects(meta: &Meta) -> bool {
    applies_inject(meta, true)
}

/// Whether an attribute gives `#[inject(..)]`, maybe among others (see `is_inject`).
pub(super) fn mentions_inject(meta: &Meta) -> bool {
    applies_inject(meta, false)
}

/// Whether `meta` is `#[inject(..)]`, or a `#[cfg_attr]` applying it, at any depth: only it if
/// `only`, else maybe among others.
fn applies_inject(meta: &Meta, only: bool) -> bool {
    if meta.path().is_ident("inject") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if !list.path.is_ident("cfg_attr") {
        return false;
    }
    let Ok(metas) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return false;
    };
    let mut applied = metas.iter().skip(1).peekable();
    if applied.peek().is_none() {
        return false;
    }
    match only {
        true => applied.all(|m| applies_inject(m, true)),
        false => applied.any(|m| applies_inject(m, false)),
    }
}

/// The function, without the `#[inject(..)]` of its arguments, which go to the fields of its struct:
/// an argument can't have an attribute macro (see `is_inject`).
pub(crate) fn without_injects(function: &ItemFn) -> ItemFn {
    let mut function = function.clone();
    for argument in &mut function.sig.inputs {
        if let FnArg::Typed(argument) = argument {
            // With those giving it among others, which are an error: reported alone.
            argument.attrs.retain(|a| !mentions_inject(&a.meta));
        }
    }
    function
}

/// The attributes of the function that also apply to the items generated for it: `#[cfg]`, so that
/// they exist with the function, and the lints it allows, also with `#[cfg_attr]`. Other
/// attributes, such as `#[expect]` or `#[cfg_attr(.., instrument)]`, are the function's own.
pub(super) fn shared_attrs(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs.iter().filter(|a| shared(&a.meta)).cloned().collect()
}

/// Whether an attribute configures what it is on: `#[cfg]`, or a `#[cfg_attr]` applying only `#[cfg]`.
pub(super) fn configures(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    list.path.is_ident("cfg_attr")
        && list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .is_ok_and(|metas| metas.len() > 1 && metas.iter().skip(1).all(configures))
}

fn shared(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") || meta.path().is_ident("allow") {
        return true;
    }
    if !meta.path().is_ident("cfg_attr") {
        return false;
    }
    // `cfg_attr(predicate, attr, ...)`: shared if every attribute it applies is.
    let Meta::List(list) = meta else {
        return false;
    };
    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .is_ok_and(|metas| metas.len() > 1 && metas.iter().skip(1).all(shared))
}
