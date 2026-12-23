//! The lifetimes that the function gives to several arguments.
use super::Kind;
use super::params::names_ident;
use crate::core::names_lifetime;
use quote::ToTokens;
use syn::spanned::Spanned;
use syn::{
    Generics, Ident, PatType, PredicateType, Signature, Type, TypeParamBound, WherePredicate,
};

/// Two arguments that the function takes at related lifetimes: the same one, or `'longer: 'shorter`.
/// The impls take them at lifetimes of their own, which nothing relates: `send` takes any message,
/// from any borrow of the provider. The call then gives both at a lifetime shorter than theirs,
/// which the impls can't name.
pub(super) struct Tie {
    longer: Ident,
    shorter: Ident,
}

/// What gives a lifetime to an argument of the function, in the impls.
#[derive(PartialEq, Eq)]
enum Source<'a> {
    /// The message, or the event: each of its lifetimes is a param.
    Message(&'a Ident),
    /// The borrow of the event by `publish`.
    Event,
    /// The provider borrow, for every dependency.
    Provider,
}

impl Tie {
    /// The ties between the arguments: the message `message_ty` (for a subscriber, the reference to
    /// its event), and the dependencies.
    pub(super) fn all(
        generics: &Generics,
        message_ty: &Type,
        dependencies: &[&PatType],
        kind: Kind,
    ) -> Vec<Self> {
        let names = |ty: &Type, l: &Ident| names_lifetime(ty.to_token_stream(), &l.to_string());
        let (event, message_ty) = match message_ty {
            Type::Reference(r) if kind == Kind::Subscriber => (r.lifetime.as_ref(), &*r.elem),
            ty => (None, ty),
        };
        let sources = |l| {
            let message = names(message_ty, l).then_some(Source::Message(l));
            let event = event.is_some_and(|e| e.ident == *l);
            let provider = dependencies.iter().any(|d| names(&d.ty, l));
            message
                .into_iter()
                .chain(event.then_some(Source::Event))
                .chain(provider.then_some(Source::Provider))
                .collect::<Vec<_>>()
        };
        // The `Handler` impl of a message has the bounds between its lifetimes.
        let tied = |a: &Source, b: &Source| match (a, b) {
            (Source::Message(_), Source::Message(_)) if kind == Kind::Handler => false,
            (a, b) => a != b,
        };
        let mut ties = Vec::new();
        for longer in generics.lifetimes().map(|l| &l.lifetime.ident) {
            for shorter in outlived(generics, longer) {
                let (of_longer, of_shorter) = (sources(longer), sources(shorter));
                if of_longer
                    .iter()
                    .any(|a| of_shorter.iter().any(|b| tied(a, b)))
                {
                    ties.push(Self {
                        longer: longer.clone(),
                        shorter: shorter.clone(),
                    });
                }
            }
        }
        ties
    }
}

/// The lifetimes that `lifetime` outlives, by the bounds of the function: itself first.
fn outlived<'a>(generics: &'a Generics, lifetime: &'a Ident) -> Vec<&'a Ident> {
    let declared = generics.lifetimes().map(|l| (&l.lifetime, &l.bounds));
    let predicates = generics.where_clause.iter().flat_map(|w| &w.predicates);
    let bounds = declared
        .chain(predicates.filter_map(|p| match p {
            WherePredicate::Lifetime(p) => Some((&p.lifetime, &p.bounds)),
            _ => None,
        }))
        .collect::<Vec<_>>();
    let mut outlived = vec![lifetime];
    let mut next = 0;
    while let Some(&longer) = outlived.get(next) {
        for (_, shorter) in bounds.iter().filter(|(l, _)| l.ident == *longer) {
            for l in *shorter {
                if !outlived.contains(&&l.ident) {
                    outlived.push(&l.ident);
                }
            }
        }
        next += 1;
    }
    outlived
}

/// The shorter lifetime of a tie is neither that of the message nor the provider borrow (see
/// `Tie`): the output of a handler can't name it, nor a trait bound of its types, which is for one of
/// them.
pub(super) fn ensure_ties_are_free(
    signature: &Signature,
    ties: &[Tie],
    dependencies: &[&PatType],
) -> syn::Result<()> {
    for Tie { longer, shorter } in ties {
        let named = |tokens, l: &Ident| names_lifetime(tokens, &l.to_string());
        let it = match longer == shorter {
            true => "it".to_owned(),
            false => format!("`'{shorter}`"),
        };
        let reason = if named(signature.output.to_token_stream(), shorter) {
            format!("the output names {it}: it borrows one or the other")
        } else if trait_bound_names(&signature.generics, shorter) {
            format!("a trait bound names {it}: it is for one or the other")
        } else {
            continue;
        };
        let (tie, fix) = match longer == shorter {
            true => (
                format!("`'{longer}` is the lifetime of both the message and this dependency"),
                "Give the dependency a lifetime of its own, or elide it",
            ),
            false => (
                format!("`'{longer}: '{shorter}` ties this dependency to the message"),
                "Remove that bound",
            ),
        };
        let dependency = dependencies.iter().find(|d| {
            let ty = d.ty.to_token_stream();
            named(ty.clone(), longer) || named(ty, shorter)
        });
        let span = dependency.map_or_else(|| shorter.span(), |d| d.ty.span());
        return Err(syn::Error::new(span, format!("{tie}, and {reason}. {fix}")));
    }
    Ok(())
}

/// Whether a trait bound on the types of the function names a lifetime (ex: `T: Load<'a>`).
fn trait_bound_names(generics: &Generics, lifetime: &Ident) -> bool {
    let names = |tokens| names_lifetime(tokens, &lifetime.to_string());
    let in_trait = |bound: &TypeParamBound| {
        matches!(bound, TypeParamBound::Trait(_)) && names(bound.to_token_stream())
    };
    let on_types = |p: &PredicateType| {
        let tokens = p.to_token_stream();
        let mut types = generics.type_params();
        types.any(|t| names_ident(tokens.clone(), &t.ident))
    };
    let mut predicates = generics.where_clause.iter().flat_map(|w| &w.predicates);
    generics
        .type_params()
        .any(|t| t.bounds.iter().any(in_trait))
        || predicates.any(|p| match p {
            WherePredicate::Type(p) => {
                on_types(p)
                    && (names(p.bounded_ty.to_token_stream()) || p.bounds.iter().any(in_trait))
            }
            _ => false,
        })
}
