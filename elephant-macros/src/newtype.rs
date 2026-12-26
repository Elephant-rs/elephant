//! `#[derive(PgNewtype)]`: a single-field tuple struct stored as the
//! PostgreSQL type of its field, such as `struct UserId(i64)` in a
//! `bigint` column.

use std::fmt::Write as _;

use proc_macro::{Delimiter, Ident, Span, TokenStream, TokenTree};

use crate::error::Error;
use crate::literal::quoted;
use crate::parse::{attributes, visibility};

pub(crate) struct NewtypeInput {
    name: Ident,
    inner: TokenStream,
}

pub(crate) fn parse(input: TokenStream) -> Result<NewtypeInput, Error> {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut position = 0;

    if let Some((key, _)) = attributes(&tokens, &mut position, "pg_newtype")?.first() {
        return Err(Error::new(
            key.span(),
            "#[derive(PgNewtype)] takes no attributes",
        ));
    }
    visibility(&tokens, &mut position);

    match tokens.get(position) {
        Some(TokenTree::Ident(keyword)) if keyword.to_string() == "struct" => position += 1,
        Some(other) => return Err(only_newtypes(other.span())),
        None => return Err(only_newtypes(Span::call_site())),
    }
    let name = match tokens.get(position) {
        Some(TokenTree::Ident(name)) => name.clone(),
        _ => return Err(Error::new(Span::call_site(), "expected the struct name")),
    };
    position += 1;
    let fields = match tokens.get(position) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            group.clone()
        }
        Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => {
            return Err(Error::new(
                punct.span(),
                "#[derive(PgNewtype)] does not support generic structs",
            ));
        }
        Some(other) => return Err(only_newtypes(other.span())),
        None => return Err(only_newtypes(name.span())),
    };

    let field: Vec<TokenTree> = fields.stream().into_iter().collect();
    let mut position = 0;
    attributes(&field, &mut position, "pg_newtype")?;
    visibility(&field, &mut position);
    let mut inner: Vec<TokenTree> = field[position..].to_vec();
    if let Some(TokenTree::Punct(punct)) = inner.last()
        && punct.as_char() == ','
    {
        inner.pop();
    }
    if inner.is_empty() || has_top_level_comma(&inner) {
        return Err(only_newtypes(fields.span()));
    }
    if let Some(option) = option_type(&inner) {
        return Err(Error::new(
            option.span(),
            format!(
                "#[derive(PgNewtype)] wraps a non-nullable type; write Option<{name}> for a nullable column"
            ),
        ));
    }

    Ok(NewtypeInput {
        name,
        inner: TokenStream::from_iter(inner),
    })
}

/// The `Option` of `Option<T>`, `std::option::Option<T>` and the like.
fn option_type(tokens: &[TokenTree]) -> Option<&Ident> {
    let last_segment = tokens
        .iter()
        .take_while(|token| !matches!(token, TokenTree::Punct(punct) if punct.as_char() == '<'))
        .filter_map(|token| match token {
            TokenTree::Ident(ident) => Some(ident),
            _ => None,
        })
        .last()?;
    (last_segment.to_string() == "Option").then_some(last_segment)
}

/// A comma outside `<...>` separates a second field.
fn has_top_level_comma(tokens: &[TokenTree]) -> bool {
    let mut depth = 0_usize;
    for token in tokens {
        if let TokenTree::Punct(punct) = token {
            match punct.as_char() {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => return true,
                _ => {}
            }
        }
    }
    false
}

pub(crate) fn generate(input: &NewtypeInput) -> TokenStream {
    let name = input.name.to_string();
    let inner = input.inner.to_string();
    let private = "::elephant::__private";
    let to_value = format!("<{inner} as ::elephant::ColumnValue<{inner}>>::into_value(self.0)");

    let mut code = String::new();
    let _ = write!(
        code,
        "impl {private}::ValueSealed for {name} {{}}
         impl ::elephant::ColumnValue<{name}> for {name} {{
             fn into_value(self) -> ::elephant::Value {{ {to_value} }}
         }}
         impl ::elephant::ColumnValue<::core::option::Option<{name}>> for {name} {{
             fn into_value(self) -> ::elephant::Value {{ {to_value} }}
         }}
         impl ::core::convert::From<{name}> for ::elephant::Value {{
             fn from(value: {name}) -> Self {{
                 <{name} as ::elephant::ColumnValue<{name}>>::into_value(value)
             }}
         }}
         impl {private}::PostgresTypeSealed for {name} {{}}
         impl ::elephant::PostgresType for {name} {{
             const SQL_TYPE: ::elephant::SqlType = <{inner} as ::elephant::PostgresType>::SQL_TYPE;
             const NULLABLE: bool = false;
             type Nullable = ::core::option::Option<Self>;
         }}
         impl {private}::DecodeSealed for {name} {{
             const RUST_TYPE: &'static str = {rust_type};
             fn decode(
                 type_oid: u32,
                 binary: bool,
                 value: ::core::option::Option<&[u8]>,
             ) -> ::core::result::Result<Self, {private}::Failure> {{
                 <{inner} as {private}::DecodeSealed>::decode(type_oid, binary, value).map(Self)
             }}
         }}
         impl ::elephant::Decode for {name} {{}}
         impl {private}::ArrayElementSealed for {name} where for<'x> {inner}: ::elephant::ArrayElement {{}}
         impl ::elephant::ArrayElement for {name} where for<'x> {inner}: ::elephant::ArrayElement {{
             const ELEMENT_TYPE: u32 = <{inner} as ::elephant::ArrayElement>::ELEMENT_TYPE;
             const ARRAY_TYPES: &'static [u32] = <{inner} as ::elephant::ArrayElement>::ARRAY_TYPES;
             fn into_element(self) -> ::elephant::Value {{
                 <{inner} as ::elephant::ArrayElement>::into_element(self.0)
             }}
         }}",
        rust_type = quoted(&name),
    );
    code.parse().unwrap_or_default()
}

fn only_newtypes(span: Span) -> Error {
    Error::new(
        span,
        "#[derive(PgNewtype)] only supports a tuple struct with one field, such as `struct UserId(i64);`",
    )
}
