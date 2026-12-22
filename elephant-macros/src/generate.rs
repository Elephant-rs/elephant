//! Emits the code for a parsed table: column constants, `table()`,
//! `TableSchema`, `FromRow` and `Insertable`. Generated code only calls
//! Elephant's public API.

use std::fmt::Write as _;

use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

use crate::literal::quoted;
use crate::parse::{Default, Field, TableInput};

pub(crate) fn generate(input: &TableInput) -> TokenStream {
    let mut output = TokenStream::new();
    for field in input.fields.iter().filter(|field| !field.skip) {
        output.extend(type_check(field));
    }
    // Generated from Elephant's own syntax only; it always parses.
    if let Ok(code) = code(input).parse::<TokenStream>() {
        output.extend(code);
    }
    output
}

/// `const _: () = { let _ = <Type as ::elephant::PostgresType>::NULLABLE; };`
/// built from the field's own type tokens, so an unsupported type is
/// reported at the field.
fn type_check(field: &Field) -> TokenStream {
    let parse = |code: &str| code.parse::<TokenStream>().unwrap_or_default();
    let mut body = parse("let _ = <");
    body.extend(field.ty.clone());
    body.extend(parse("as ::elephant::PostgresType>::NULLABLE;"));

    let mut check = parse("const _: () =");
    check.extend([TokenTree::Group(Group::new(Delimiter::Brace, body))]);
    check.extend(parse(";"));
    check
}

fn code(input: &TableInput) -> String {
    let name = input.name.to_string();
    let visibility = input.visibility.to_string();
    let table = match &input.schema {
        Some(schema) => format!(
            "::elephant::Table::with_schema_static({}, {})",
            quoted(schema),
            quoted(&input.table)
        ),
        None => format!("::elephant::Table::new_static({})", quoted(&input.table)),
    };
    let columns: Vec<&Field> = input.fields.iter().filter(|field| !field.skip).collect();

    let mut code = String::new();
    let _ = writeln!(code, "#[allow(non_upper_case_globals)] impl {name} {{");
    for field in &columns {
        let _ = writeln!(
            code,
            "{visibility} const {ident}: ::elephant::Column<{ty}> = \
             ::elephant::Column::new_static({table}, {column}){modifiers};",
            ident = field.ident,
            ty = field.ty,
            column = quoted(&field.column),
            modifiers = modifiers(field),
        );
    }
    let _ = writeln!(
        code,
        "{visibility} fn table() -> ::elephant::Table {{ {table} }} }}"
    );

    let schemas: Vec<String> = columns
        .iter()
        .map(|field| format!("Self::{}.schema()", field.ident))
        .collect();
    let _ = writeln!(
        code,
        "impl ::elephant::TableSchema for {name} {{ \
         fn table() -> ::elephant::Table {{ {table} }} \
         fn columns() -> ::std::vec::Vec<::elephant::ColumnSchema> {{ \
         ::std::vec![{}] }} }}",
        schemas.join(", ")
    );

    let decoded: Vec<String> = input
        .fields
        .iter()
        .map(|field| {
            if field.skip {
                format!("{}: ::core::default::Default::default()", field.ident)
            } else {
                format!("{}: row.get({})?", field.ident, quoted(&field.column))
            }
        })
        .collect();
    let _ = writeln!(
        code,
        "impl ::elephant::FromRow for {name} {{ \
         fn from_row(row: ::elephant::Row) \
         -> ::core::result::Result<Self, ::elephant::DecodeError> {{ \
         ::core::result::Result::Ok(Self {{ {} }}) }} }}",
        decoded.join(", ")
    );

    let assignments: Vec<String> = columns
        .iter()
        .map(|field| {
            format!(
                "Self::{ident}.set(::core::clone::Clone::clone(&self.{ident}))",
                ident = field.ident
            )
        })
        .collect();
    let _ = writeln!(
        code,
        "impl ::elephant::Insertable for {name} {{ \
         fn assignments(&self) -> ::std::vec::Vec<::elephant::Assignment> {{ \
         ::std::vec![{}] }} }}",
        assignments.join(", ")
    );
    code
}

fn modifiers(field: &Field) -> String {
    let mut modifiers = String::new();
    if field.primary_key {
        modifiers.push_str(".primary_key()");
    }
    match &field.default {
        Default::None => {}
        Default::Unspecified => modifiers.push_str(".with_default()"),
        Default::Sql(sql) => {
            let _ = write!(modifiers, ".default_sql({})", quoted(sql));
        }
    }
    if field.identity {
        modifiers.push_str(".identity()");
    }
    if field.unique {
        modifiers.push_str(".unique()");
    }
    if let Some(reference) = &field.references {
        let schema = match &reference.schema {
            Some(schema) => format!("::core::option::Option::Some({})", quoted(schema)),
            None => "::core::option::Option::None".to_owned(),
        };
        let _ = write!(
            modifiers,
            ".references(::elephant::ForeignKey::new_static({schema}, {}, {}))",
            quoted(&reference.table),
            quoted(&reference.column)
        );
    }
    modifiers
}
