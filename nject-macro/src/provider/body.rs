//! Preserve `Self` and field access in scopes and route requests through the body view.
use proc_macro2::{Delimiter, Group, Spacing, TokenTree};
use quote::{ToTokens, quote_spanned};
use syn::Ident;

/// Applies a provider's struct-level `#[provide]` tokens to one of its scopes, where `self` is the
/// scope: `Self` becomes `provider_type` and, with `provider`, `self` in field accesses
/// (`self.field`, `self.0`) becomes that variable holding the provider. A scope's own fields
/// would otherwise shadow the provider's (ex: `self.0`).
///
/// Any other `self` is kept (ex: `self.method()`, `generic(self)`, `self::item`): the scope derefs
/// to the provider. Groups are included (ex: `format!("{}", self.value)`), but not nested `impl`,
/// `trait`, `struct`, `enum`, `union` and `mod` items, which have their own `self` and `Self`.
pub(crate) fn replace_self(
    tokens: proc_macro2::TokenStream,
    provider_type: &proc_macro2::TokenStream,
    provider: Option<&Ident>,
) -> proc_macro2::TokenStream {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let mut output = proc_macro2::TokenStream::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token {
            TokenTree::Ident(_) if starts_nested_item(&tokens, index) => {
                let end = nested_item_end(&tokens, index);
                output.extend(tokens[index..end].iter().cloned());
                index = end;
                continue;
            }
            TokenTree::Ident(i) if i == "Self" => output.extend(provider_type.clone()),
            TokenTree::Ident(i) if i == "self" => match provider {
                Some(provider) if is_field_access(&tokens[index + 1..]) => {
                    // Errors point at `self` while preserving `mixed_site` hygiene.
                    let mut provider = provider.clone();
                    provider.set_span(provider.span().located_at(i.span()));
                    output.extend([TokenTree::Ident(provider)]);
                }
                _ => output.extend([token.clone()]),
            },
            TokenTree::Group(g) => {
                let stream = replace_self(g.stream(), provider_type, provider);
                let mut group = Group::new(g.delimiter(), stream);
                group.set_span(g.span());
                output.extend([TokenTree::Group(group)]);
            }
            _ => output.extend([token.clone()]),
        }
        index += 1;
    }
    output
}

/// Replaces `self` with `view` (the provider's view at a `#[provide]`, see
/// `nject::__private::SelfInProvideBody`) where a body uses the provider itself: not in field
/// accesses (`self.field`, `self.0`), which stay the provider's, nor in paths (`self::item`).
/// Nested items are skipped, as in `replace_self`. Returns whether any `self` was replaced: whether
/// the body uses the provider.
pub(super) fn view_self(
    tokens: proc_macro2::TokenStream,
    view: &Ident,
) -> (proc_macro2::TokenStream, bool) {
    let mut calls = Calls::default();
    let body = rewrite(tokens, view, &mut calls);
    (body, calls.opaque || !calls.requests.is_empty())
}

/// Direct, explicitly typed calls can be expressed as trait bounds on the factory. This
/// lets rustc follow them across declaration order and check cycles only when requested.
#[derive(Default)]
pub(super) struct Calls {
    pub requests: Vec<(bool, proc_macro2::TokenStream)>,
    pub opaque: bool,
}

// Names local to a factory, macro-expanded types and conditionally compiled requests
// must stay in the body: a generated where clause would change their scope or cfg.
pub(super) fn local_items(tokens: proc_macro2::TokenStream, placeholders: bool) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(i) => {
            (placeholders && i == "_")
                || i == "type"
                || i == "use"
                || i == "struct"
                || i == "enum"
                || i == "mod"
                || i == "const"
                || i == "trait"
                || i == "macro_rules"
                || i == "macro"
        }
        TokenTree::Punct(p) => placeholders && p.as_char() == '!',
        TokenTree::Group(g) => {
            (g.delimiter() == Delimiter::Bracket
                && matches!(g.stream().into_iter().next(), Some(TokenTree::Ident(i)) if i == "cfg" || i == "cfg_attr"))
                || local_items(g.stream(), placeholders)
        }
        _ => false,
    })
}

pub(super) fn rewrite(
    tokens: proc_macro2::TokenStream,
    view: &Ident,
    calls: &mut Calls,
) -> proc_macro2::TokenStream {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let mut output = proc_macro2::TokenStream::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token {
            TokenTree::Ident(_) if starts_nested_item(&tokens, index) => {
                let end = nested_item_end(&tokens, index);
                output.extend(tokens[index..end].iter().cloned());
                index = end;
                continue;
            }
            TokenTree::Ident(i) if i == "self" => {
                if let Some((call, len)) = view_method_call(&tokens[index + 1..], view, calls) {
                    output.extend(call);
                    index += 1 + len;
                    continue;
                }
                if !is_field_access(&tokens[index + 1..]) && !is_path(&tokens[index + 1..]) {
                    // With the span of `self`: errors then point at the expression using it.
                    output.extend([TokenTree::Ident(Ident::new(&view.to_string(), i.span()))]);
                    calls.opaque = true;
                } else {
                    output.extend([token.clone()]);
                }
            }
            TokenTree::Group(g) => {
                let stream = rewrite(g.stream(), view, calls);
                let mut group = Group::new(g.delimiter(), stream);
                group.set_span(g.span());
                output.extend([TokenTree::Group(group)]);
            }
            _ => output.extend([token.clone()]),
        }
        index += 1;
    }
    output
}

/// The call of a method of the view on `self` (`self.provide::<T>()`, `self.iter::<T>()`, see
/// `nject::__private::SelfInProvideBody`), from the tokens after `self`: the call on the view's
/// requests (`SelfInProvideBody::requests(view).provide::<T>()`, see `nject::__private::Requests`),
/// and the number of tokens it replaces. On the view, which derefs to the provider, a request
/// failing to compile would get rustc's suggestion to call the provider's own method instead, which
/// compiles, skips the checks of the view, and can call the body back at runtime.
fn view_method_call(
    next: &[TokenTree],
    view: &Ident,
    calls: &mut Calls,
) -> Option<(proc_macro2::TokenStream, usize)> {
    let method = match next {
        [TokenTree::Punct(dot), TokenTree::Ident(method), ..]
            if dot.as_char() == '.' && (method == "provide" || method == "iter") =>
        {
            method
        }
        _ => return None,
    };
    // An optional turbofish (`::<T>`), after `.method`.
    let mut end = 2;
    if let [
        TokenTree::Punct(a),
        TokenTree::Punct(b),
        TokenTree::Punct(open),
        ..,
    ] = &next[end..]
        && a.as_char() == ':'
        && a.spacing() == Spacing::Joint
        && b.as_char() == ':'
        && open.as_char() == '<'
    {
        // After `::<`, up to its closing `>` (not the one of a `->` in it).
        let (mut depth, mut index) = (1, end + 3);
        while depth > 0 {
            if let TokenTree::Punct(p) = next.get(index)? {
                let arrow = matches!(&next[index - 1], TokenTree::Punct(q) if q.as_char() == '-' && q.spacing() == Spacing::Joint);
                match p.as_char() {
                    '<' => depth += 1,
                    '>' if !arrow => depth -= 1,
                    _ => {}
                }
            }
            index += 1;
        }
        end = index;
    }
    let args = match next.get(end) {
        Some(TokenTree::Group(g))
            if g.delimiter() == Delimiter::Parenthesis && g.stream().is_empty() =>
        {
            g
        }
        _ => return None,
    };
    let turbofish = next[2..end]
        .iter()
        .cloned()
        .collect::<proc_macro2::TokenStream>();
    let explicit = syn::parse2::<syn::AngleBracketedGenericArguments>(turbofish.clone()).ok();
    if let Some(args) = explicit
        && let Some(syn::GenericArgument::Type(ty)) = args.args.first()
        && !local_items(ty.to_token_stream(), true)
    {
        let f = crate::core::borrow_fn(ty.to_token_stream());
        calls.requests.push((
            method == "iter",
            crate::factory::item(&f, &quote::quote!('prov)),
        ));
    } else {
        calls.opaque = true;
    }
    // With the span of the method: errors then point at the request.
    let span = method.span();
    let view = Ident::new(&view.to_string(), span);
    let mut call_args = Group::new(Delimiter::Parenthesis, view.into_token_stream());
    call_args.set_span(args.span());
    let call = quote_spanned! {span=> ::nject::__private::SelfInProvideBody::requests #call_args.#method #turbofish () };
    Some((call, end + 1))
}

/// Whether the tokens after `self` make it a path (`self::item`).
fn is_path(next: &[TokenTree]) -> bool {
    matches!(next, [TokenTree::Punct(p), ..] if p.as_char() == ':' && p.spacing() == Spacing::Joint)
}

/// Whether the identifier at `index` starts a nested item. `union` is only a keyword before the
/// declaration of a union (`union Name {` or `union Name<`): it is also a method (ex:
/// `a.union(&self.0)` on sets) or a variable name.
fn starts_nested_item(tokens: &[TokenTree], index: usize) -> bool {
    let TokenTree::Ident(keyword) = &tokens[index] else {
        return false;
    };
    if ["impl", "trait", "struct", "enum", "mod"]
        .iter()
        .any(|k| keyword == k)
    {
        return true;
    }
    keyword == "union"
        && matches!(tokens.get(index + 1), Some(TokenTree::Ident(name)) if name != "as")
        && match tokens.get(index + 2) {
            Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
            Some(TokenTree::Punct(p)) => p.as_char() == '<',
            Some(TokenTree::Ident(i)) => i == "where",
            _ => false,
        }
}

/// The end (exclusive) of the nested item starting with the keyword at `start`: after its body
/// (ex: `impl Trait for Type { .. }`), or its `;` (ex: `struct Wrapper(Box<Self>);`).
/// Tracks angle-bracket depth so const-generic blocks like `<const N: usize = { 1 }>` do not
/// end the item early.
fn nested_item_end(tokens: &[TokenTree], start: usize) -> usize {
    let mut angle_depth: usize = 0;
    let mut prev_arrow_lead = false;
    for (offset, token) in tokens[start + 1..].iter().enumerate() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                angle_depth += 1;
                prev_arrow_lead = false;
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !prev_arrow_lead {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                prev_arrow_lead = false;
            }
            TokenTree::Punct(p)
                if (p.as_char() == '-' || p.as_char() == '=') && p.spacing() == Spacing::Joint =>
            {
                prev_arrow_lead = true;
            }
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && angle_depth == 0 => {
                return start + 1 + offset + 1;
            }
            TokenTree::Punct(p) if p.as_char() == ';' && angle_depth == 0 => {
                return start + 1 + offset + 1;
            }
            _ => {
                prev_arrow_lead = false;
            }
        }
    }
    tokens.len()
}

/// Whether the tokens following a `self` access one of its fields (`self.field`, `self.0`), rather
/// than calling a method (`self.method(..)`, `self.method::<T>(..)`).
fn is_field_access(next: &[TokenTree]) -> bool {
    match next {
        [TokenTree::Punct(dot), TokenTree::Literal(_), ..] => dot.as_char() == '.',
        [TokenTree::Punct(dot), TokenTree::Ident(_), rest @ ..] if dot.as_char() == '.' => {
            match rest.first() {
                Some(TokenTree::Group(g)) => g.delimiter() != Delimiter::Parenthesis,
                Some(TokenTree::Punct(p)) => !(p.as_char() == ':' && p.spacing() == Spacing::Joint),
                _ => true,
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::replace_self;
    use proc_macro2::Span;
    use quote::quote;
    use syn::Ident;

    #[test]
    fn replace_self_skips_nested_items_with_const_blocks_unions_and_mods() {
        let provider = Ident::new("__nject_provider", Span::call_site());
        let provider_ty = quote! { Root };
        let input = quote! {
            struct Helper<const N: usize = { 1 }> { x: Option<Box<Self>> }
            union U { a: u8 }
            impl U { fn make() -> Self { Self { a: 0 } } }
            mod inner { pub fn f() -> u8 { self::g() } fn g() -> u8 { 1 } }
            self.0
        };
        let out = replace_self(input, &provider_ty, Some(&provider)).to_string();
        assert!(!out.contains("Root"), "{out}");
        assert!(out.contains("Option < Box < Self >>"), "{out}");
        assert!(out.contains("fn make () -> Self"), "{out}");
        assert!(out.contains("self :: g"), "{out}");
        assert!(out.contains("__nject_provider . 0"), "{out}");
    }

    #[test]
    fn replace_self_only_skips_union_declarations() {
        let provider = Ident::new("__nject_provider", Span::call_site());
        let provider_ty = quote! { Root };
        let input = quote! {
            let union = a.union(&self.0);
            let size = union as usize + self.1;
            union U<T> { a: Self }
            union V where T: Copy { a: Self }
            self.2
        };
        let out = replace_self(input, &provider_ty, Some(&provider)).to_string();
        assert!(out.contains("union (& __nject_provider . 0)"), "{out}");
        assert!(out.contains("+ __nject_provider . 1"), "{out}");
        assert!(out.contains("union U < T > { a : Self }"), "{out}");
        assert!(out.contains("union V where T : Copy { a : Self }"), "{out}");
        assert!(out.contains("__nject_provider . 2"), "{out}");
    }
}
