//! Reads the derive input: a struct with named fields and its `#[table]`
//! and `#[column]` attributes. Anything else is a readable error.

use proc_macro::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};

use crate::error::Error;
use crate::literal::{self, Reference};

pub(crate) struct TableInput {
    pub(crate) visibility: TokenStream,
    pub(crate) name: Ident,
    pub(crate) table: String,
    pub(crate) schema: Option<String>,
    pub(crate) fields: Vec<Field>,
}

pub(crate) struct Field {
    pub(crate) ident: Ident,
    pub(crate) ty: TokenStream,
    pub(crate) column: String,
    pub(crate) primary_key: bool,
    pub(crate) default: Default,
    pub(crate) identity: bool,
    pub(crate) unique: bool,
    pub(crate) references: Option<Reference>,
    pub(crate) skip: bool,
}

/// `#[column(default)]` says the database provides a default;
/// `#[column(default = "now()")]` also says which.
pub(crate) enum Default {
    None,
    Unspecified,
    Sql(String),
}

const TABLE_KEYS: &str = "`name` or `schema`";
const COLUMN_KEYS: &str =
    "one of `name`, `primary_key`, `default`, `identity`, `unique`, `references` or `skip`";

pub(crate) fn parse(input: TokenStream) -> Result<TableInput, Error> {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut position = 0;

    let mut table = None;
    let mut schema = None;
    for (key, value) in attributes(&tokens, &mut position, "table")? {
        match key.to_string().as_str() {
            "name" => table = Some(string_argument(&key, value)?),
            "schema" => schema = Some(string_argument(&key, value)?),
            other => return Err(unknown_key(&key, "table", other, TABLE_KEYS)),
        }
    }

    let visibility = visibility(&tokens, &mut position);

    let keyword = match tokens.get(position) {
        Some(TokenTree::Ident(keyword)) => keyword.clone(),
        _ => return Err(Error::new(Span::call_site(), "expected a struct")),
    };
    if keyword.to_string() != "struct" {
        return Err(only_structs(keyword.span()));
    }
    position += 1;

    let name = match tokens.get(position) {
        Some(TokenTree::Ident(name)) => name.clone(),
        _ => return Err(Error::new(keyword.span(), "expected the struct name")),
    };
    position += 1;

    let body = match tokens.get(position) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => group,
        Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => {
            return Err(Error::new(
                punct.span(),
                "#[derive(Table)] does not support generic structs",
            ));
        }
        Some(other) => return Err(only_structs(other.span())),
        None => return Err(only_structs(name.span())),
    };

    let Some(table) = table else {
        return Err(Error::new(
            name.span(),
            "#[derive(Table)] requires #[table(name = \"...\")]: Elephant never guesses table names",
        ));
    };

    let fields = fields(body)?;
    if fields.iter().all(|field| field.skip) {
        return Err(Error::new(
            name.span(),
            "#[derive(Table)] requires at least one column that is not skipped",
        ));
    }

    Ok(TableInput {
        visibility,
        name,
        table,
        schema,
        fields,
    })
}

fn fields(body: &Group) -> Result<Vec<Field>, Error> {
    let tokens: Vec<TokenTree> = body.stream().into_iter().collect();
    let mut position = 0;
    let mut fields = Vec::new();

    while position < tokens.len() {
        let mut field_attributes = Vec::new();
        for (key, value) in attributes(&tokens, &mut position, "column")? {
            field_attributes.push((key, value));
        }
        visibility(&tokens, &mut position);

        let ident = match tokens.get(position) {
            Some(TokenTree::Ident(ident)) => ident.clone(),
            Some(other) => return Err(Error::new(other.span(), "expected a field name")),
            None => break,
        };
        position += 1;
        match tokens.get(position) {
            Some(TokenTree::Punct(punct)) if punct.as_char() == ':' => position += 1,
            _ => {
                return Err(Error::new(
                    ident.span(),
                    "expected `:` after the field name",
                ));
            }
        }

        let ty = field_type(&tokens, &mut position);
        if ty.is_empty() {
            return Err(Error::new(ident.span(), "expected the field type"));
        }

        let mut field = Field {
            column: literal::field_name(&ident.to_string()).to_owned(),
            ident,
            ty,
            primary_key: false,
            default: Default::None,
            identity: false,
            unique: false,
            references: None,
            skip: false,
        };
        for (key, value) in field_attributes {
            match key.to_string().as_str() {
                "name" => field.column = string_argument(&key, value)?,
                "primary_key" => field.primary_key = flag(&key, value)?,
                "default" => {
                    field.default = match value {
                        None => Default::Unspecified,
                        Some(_) => Default::Sql(string_argument(&key, value)?),
                    }
                }
                "identity" => field.identity = flag(&key, value)?,
                "unique" => field.unique = flag(&key, value)?,
                "skip" => field.skip = flag(&key, value)?,
                "references" => {
                    let text = string_argument(&key, value)?;
                    field.references = Some(literal::reference(&text).ok_or_else(|| {
                        Error::new(
                            key.span(),
                            "`references` must name `table.column` or `schema.table.column`",
                        )
                    })?);
                }
                other => return Err(unknown_key(&key, "column", other, COLUMN_KEYS)),
            }
        }
        if field.ident.to_string() == "table" && !field.skip {
            return Err(Error::new(
                field.ident.span(),
                "a field named `table` would clash with the generated `table()` function; \
                 rename the field and add #[column(name = \"table\")]",
            ));
        }
        fields.push(field);
    }

    if fields.is_empty() {
        return Err(Error::new(
            body.span(),
            "#[derive(Table)] requires named fields",
        ));
    }
    Ok(fields)
}

/// The type of a field: every token up to the next comma outside angle
/// brackets. Parentheses, brackets and braces are already single groups.
fn field_type(tokens: &[TokenTree], position: &mut usize) -> TokenStream {
    let mut depth = 0_usize;
    let mut previous_was_dash = false;
    let mut ty = Vec::new();
    while let Some(token) = tokens.get(*position) {
        *position += 1;
        if let TokenTree::Punct(punct) = token {
            match punct.as_char() {
                ',' if depth == 0 => break,
                '<' => depth += 1,
                // `->` in a function pointer type is not a closing bracket.
                '>' if !previous_was_dash => depth = depth.saturating_sub(1),
                _ => {}
            }
            previous_was_dash = punct.as_char() == '-';
        } else {
            previous_was_dash = false;
        }
        ty.push(token.clone());
    }
    TokenStream::from_iter(ty)
}

/// Skips `pub`, `pub(crate)` and the like, returning them.
pub(crate) fn visibility(tokens: &[TokenTree], position: &mut usize) -> TokenStream {
    let mut visibility = Vec::new();
    if let Some(TokenTree::Ident(ident)) = tokens.get(*position)
        && ident.to_string() == "pub"
    {
        visibility.push(tokens[*position].clone());
        *position += 1;
        if let Some(TokenTree::Group(group)) = tokens.get(*position)
            && group.delimiter() == Delimiter::Parenthesis
        {
            visibility.push(tokens[*position].clone());
            *position += 1;
        }
    }
    TokenStream::from_iter(visibility)
}

pub(crate) type Argument = (Ident, Option<TokenTree>);

/// Reads the outer attributes at `position`, returning the arguments of the
/// ones named `wanted` and skipping the others (such as doc comments).
pub(crate) fn attributes(
    tokens: &[TokenTree],
    position: &mut usize,
    wanted: &str,
) -> Result<Vec<Argument>, Error> {
    let mut arguments = Vec::new();
    while let Some(TokenTree::Punct(punct)) = tokens.get(*position) {
        if punct.as_char() != '#' {
            break;
        }
        let Some(TokenTree::Group(group)) = tokens.get(*position + 1) else {
            break;
        };
        *position += 2;

        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        match inner.as_slice() {
            [TokenTree::Ident(name), TokenTree::Group(list)]
                if name.to_string() == wanted && list.delimiter() == Delimiter::Parenthesis =>
            {
                arguments.extend(attribute_arguments(list)?);
            }
            [TokenTree::Ident(name), ..] if name.to_string() == wanted => {
                return Err(Error::new(
                    name.span(),
                    format!("expected #[{wanted}(...)]"),
                ));
            }
            _ => {}
        }
    }
    Ok(arguments)
}

/// `key = "value", flag, ...`
fn attribute_arguments(list: &Group) -> Result<Vec<Argument>, Error> {
    let tokens: Vec<TokenTree> = list.stream().into_iter().collect();
    let mut arguments: Vec<Argument> = Vec::new();
    for item in tokens.split(|token| matches!(token, TokenTree::Punct(p) if p.as_char() == ',')) {
        let argument = match item {
            [] => continue,
            [TokenTree::Ident(key)] => (key.clone(), None),
            [TokenTree::Ident(key), TokenTree::Punct(equals), value] if equals.as_char() == '=' => {
                (key.clone(), Some(value.clone()))
            }
            [first, ..] => {
                return Err(Error::new(
                    first.span(),
                    "expected `key = \"value\"` or a flag",
                ));
            }
        };
        if arguments
            .iter()
            .any(|(key, _)| key.to_string() == argument.0.to_string())
        {
            return Err(Error::new(
                argument.0.span(),
                format!("`{}` is given more than once", argument.0),
            ));
        }
        arguments.push(argument);
    }
    Ok(arguments)
}

pub(crate) fn string_argument(key: &Ident, value: Option<TokenTree>) -> Result<String, Error> {
    let expected = || Error::new(key.span(), format!("expected `{key} = \"...\"`"));
    match value {
        Some(TokenTree::Literal(literal)) => {
            literal::string_value(&literal.to_string()).ok_or_else(expected)
        }
        _ => Err(expected()),
    }
}

fn flag(key: &Ident, value: Option<TokenTree>) -> Result<bool, Error> {
    match value {
        None => Ok(true),
        Some(value) => Err(Error::new(
            value.span(),
            format!("`{key}` is a flag and takes no value"),
        )),
    }
}

fn unknown_key(key: &Ident, attribute: &str, name: &str, expected: &str) -> Error {
    Error::new(
        key.span(),
        format!("unknown #[{attribute}] attribute `{name}`; expected {expected}"),
    )
}

fn only_structs(span: Span) -> Error {
    Error::new(
        span,
        "#[derive(Table)] only supports structs with named fields",
    )
}
