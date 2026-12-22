//! `#[derive(PgEnum)]`: a fieldless Rust enum mapped to a PostgreSQL enum
//! type, by label.

use std::fmt::Write as _;

use proc_macro::{Delimiter, Ident, Span, TokenStream, TokenTree};

use crate::error::Error;
use crate::literal::{field_name, quoted};
use crate::parse::{attributes, string_argument, visibility};

pub(crate) struct EnumInput {
    name: Ident,
    type_name: String,
    variants: Vec<(Ident, String)>,
}

pub(crate) fn parse(input: TokenStream) -> Result<EnumInput, Error> {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut position = 0;

    let mut type_name = None;
    for (key, value) in attributes(&tokens, &mut position, "pg_enum")? {
        match key.to_string().as_str() {
            "name" => type_name = Some(string_argument(&key, value)?),
            other => {
                return Err(Error::new(
                    key.span(),
                    format!("unknown #[pg_enum] attribute `{other}`; expected `name`"),
                ));
            }
        }
    }
    visibility(&tokens, &mut position);

    match tokens.get(position) {
        Some(TokenTree::Ident(keyword)) if keyword.to_string() == "enum" => position += 1,
        Some(other) => return Err(only_enums(other.span())),
        None => return Err(only_enums(Span::call_site())),
    }
    let name = match tokens.get(position) {
        Some(TokenTree::Ident(name)) => name.clone(),
        _ => return Err(Error::new(Span::call_site(), "expected the enum name")),
    };
    position += 1;
    let body = match tokens.get(position) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => group.clone(),
        Some(other) => {
            return Err(Error::new(
                other.span(),
                "#[derive(PgEnum)] does not support generic enums",
            ));
        }
        None => return Err(only_enums(name.span())),
    };
    let Some(type_name) = type_name else {
        return Err(Error::new(
            name.span(),
            "#[derive(PgEnum)] requires #[pg_enum(name = \"...\")] naming the PostgreSQL type",
        ));
    };

    let tokens: Vec<TokenTree> = body.stream().into_iter().collect();
    let mut position = 0;
    let mut variants = Vec::new();
    while position < tokens.len() {
        let mut label = None;
        for (key, value) in attributes(&tokens, &mut position, "pg_enum")? {
            match key.to_string().as_str() {
                "rename" => label = Some(string_argument(&key, value)?),
                other => {
                    return Err(Error::new(
                        key.span(),
                        format!(
                            "unknown #[pg_enum] variant attribute `{other}`; expected `rename`"
                        ),
                    ));
                }
            }
        }
        let variant = match tokens.get(position) {
            Some(TokenTree::Ident(variant)) => variant.clone(),
            Some(other) => return Err(Error::new(other.span(), "expected a variant name")),
            None => break,
        };
        position += 1;
        match tokens.get(position) {
            None => {}
            Some(TokenTree::Punct(punct)) if punct.as_char() == ',' => position += 1,
            Some(other) => {
                return Err(Error::new(
                    other.span(),
                    "#[derive(PgEnum)] variants cannot have fields or discriminants",
                ));
            }
        }
        let label = label.unwrap_or_else(|| snake_case(field_name(&variant.to_string())));
        if variants.iter().any(|(_, existing)| *existing == label) {
            return Err(Error::new(
                variant.span(),
                format!("the label `{label}` is used by more than one variant"),
            ));
        }
        variants.push((variant, label));
    }
    if variants.is_empty() {
        return Err(Error::new(
            body.span(),
            "#[derive(PgEnum)] requires at least one variant",
        ));
    }
    Ok(EnumInput {
        name,
        type_name,
        variants,
    })
}

pub(crate) fn generate(input: &EnumInput) -> TokenStream {
    let name = input.name.to_string();
    let private = "::elephant::__private";
    let to_label: Vec<String> = input
        .variants
        .iter()
        .map(|(variant, label)| format!("{name}::{variant} => {}", quoted(label)))
        .collect();
    let from_label: Vec<String> = input
        .variants
        .iter()
        .map(|(variant, label)| {
            format!(
                "{} => ::core::option::Option::Some({name}::{variant})",
                quoted(label)
            )
        })
        .collect();
    let to_value = format!(
        "::elephant::Value::Text(::std::string::String::from(match self {{ {} }}))",
        to_label.join(", ")
    );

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
             const SQL_TYPE: ::elephant::SqlType = ::elephant::SqlType::Enum({type_name});
             const NULLABLE: bool = false;
             type Nullable = ::core::option::Option<Self>;
         }}
         impl {private}::DecodeSealed for {name} {{
             const RUST_TYPE: &'static str = {rust_type};
             fn decode(
                 _type_oid: u32,
                 _binary: bool,
                 value: ::core::option::Option<&[u8]>,
             ) -> ::core::result::Result<Self, {private}::Failure> {{
                 {private}::decode_enum_label(value, |label| match label {{
                     {from_label}, _ => ::core::option::Option::None
                 }})
             }}
         }}
         impl ::elephant::Decode for {name} {{}}",
        type_name = quoted(&input.type_name),
        rust_type = quoted(&name),
        from_label = from_label.join(", "),
    );
    code.parse().unwrap_or_default()
}

/// `HappyDays` becomes `happy_days` and `HTTPError` becomes `http_error`.
fn snake_case(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let mut snake = String::new();
    for (index, character) in characters.iter().enumerate() {
        if character.is_uppercase() && index > 0 {
            let previous = characters[index - 1];
            let next_is_lower = characters
                .get(index + 1)
                .is_some_and(|next| next.is_lowercase());
            if previous.is_lowercase()
                || previous.is_ascii_digit()
                || (previous.is_uppercase() && next_is_lower)
            {
                snake.push('_');
            }
        }
        snake.extend(character.to_lowercase());
    }
    snake
}

fn only_enums(span: Span) -> Error {
    Error::new(span, "#[derive(PgEnum)] only supports fieldless enums")
}

#[cfg(test)]
mod tests {
    use super::snake_case;

    #[test]
    fn variant_names_become_snake_case_labels() {
        assert_eq!(snake_case("Happy"), "happy");
        assert_eq!(snake_case("HappyDays"), "happy_days");
        assert_eq!(snake_case("HTTPError"), "http_error");
        assert_eq!(snake_case("Level2Alert"), "level2_alert");
    }
}
