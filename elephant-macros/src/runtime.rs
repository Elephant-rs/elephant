//! `#[elephant::main]` and `#[elephant::test]`: run an `async fn` on the
//! Tokio runtime that Elephant already depends on, so applications do not
//! have to add Tokio themselves to start one.

use std::str::FromStr;

use proc_macro::{Delimiter, Group, Span, TokenStream, TokenTree};

use crate::error::Error;

/// Which function the attribute decorates.
#[derive(Clone, Copy)]
pub(crate) enum Entry {
    /// The program's `main`: a multi-threaded runtime, as servers need.
    Main,
    /// A `#[test]`: a single-threaded runtime per test, as `tokio::test`.
    Test,
}

impl Entry {
    fn attribute(self) -> &'static str {
        match self {
            Self::Main => "#[elephant::main]",
            Self::Test => "#[elephant::test]",
        }
    }

    fn runner(self) -> &'static str {
        match self {
            Self::Main => "::elephant::__private::runtime::block_on_main",
            Self::Test => "::elephant::__private::runtime::block_on_test",
        }
    }
}

/// Rewrites `async fn name(..) -> T { body }` into
/// `fn name(..) -> T { runner(async move { body }) }`, keeping the
/// attributes, visibility and signature as written.
pub(crate) fn expand(
    entry: Entry,
    attribute: TokenStream,
    item: TokenStream,
) -> Result<TokenStream, Error> {
    if let Some(token) = attribute.into_iter().next() {
        return Err(Error::new(
            token.span(),
            format!("{} takes no arguments", entry.attribute()),
        ));
    }

    let mut tokens: Vec<TokenTree> = item.into_iter().collect();
    let body = match tokens.pop() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => group,
        other => {
            let span = other.map_or_else(Span::call_site, |token| token.span());
            return Err(Error::new(
                span,
                format!("{} applies to a function with a body", entry.attribute()),
            ));
        }
    };

    let fn_index = tokens
        .iter()
        .position(|token| is_ident(token, "fn"))
        .ok_or_else(|| {
            Error::new(
                body.span(),
                format!("{} applies to a function", entry.attribute()),
            )
        })?;
    let async_index = tokens[..fn_index]
        .iter()
        .position(|token| is_ident(token, "async"))
        .ok_or_else(|| {
            Error::new(
                tokens[fn_index].span(),
                format!("{} needs an `async fn`", entry.attribute()),
            )
        })?;
    tokens.remove(async_index);
    let fn_index = fn_index - 1;

    if let Entry::Main = entry {
        let has_arguments = matches!(
            tokens.get(fn_index + 2),
            Some(TokenTree::Group(group))
                if group.delimiter() == Delimiter::Parenthesis && !group.stream().is_empty()
        );
        if has_arguments {
            return Err(Error::new(
                tokens[fn_index + 2].span(),
                "`main` takes no arguments; read them with std::env::args()",
            ));
        }
    }

    let mut output = TokenStream::new();
    if let Entry::Test = entry {
        output.extend(parse("#[::core::prelude::v1::test]"));
    }
    output.extend(tokens);

    let mut future = parse("async move");
    future.extend([TokenTree::Group(body)]);
    let mut call = parse(entry.runner());
    call.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, future))]);
    output.extend([TokenTree::Group(Group::new(Delimiter::Brace, call))]);
    Ok(output)
}

fn is_ident(token: &TokenTree, name: &str) -> bool {
    matches!(token, TokenTree::Ident(ident) if ident.to_string() == name)
}

/// Tokens written by this macro, which always parse.
fn parse(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap_or_default()
}
