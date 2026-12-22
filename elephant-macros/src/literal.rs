//! Text-level helpers that do not need the compiler's token types, so they
//! can be unit tested.

/// The value of a Rust string literal, as written in an attribute: `"..."`
/// with escapes, or a raw `r"..."` / `r#"..."#`. Byte strings and other
/// literals are rejected.
pub(crate) fn string_value(literal: &str) -> Option<String> {
    if let Some(raw) = literal.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let body = raw.get(hashes..raw.len().checked_sub(hashes)?)?;
        return body
            .strip_prefix('"')
            .and_then(|body| body.strip_suffix('"'))
            .map(str::to_owned);
    }

    let body = literal.strip_prefix('"')?.strip_suffix('"')?;
    let mut value = String::with_capacity(body.len());
    let mut characters = body.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            value.push(character);
            continue;
        }
        match characters.next()? {
            '"' => value.push('"'),
            '\'' => value.push('\''),
            '\\' => value.push('\\'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            '0' => value.push('\0'),
            'u' => {
                let rest: String = characters.by_ref().take_while(|c| *c != '}').collect();
                let digits = rest.strip_prefix('{')?;
                value.push(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(value)
}

/// A foreign key written as `"table.column"` or `"schema.table.column"`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Reference {
    pub(crate) schema: Option<String>,
    pub(crate) table: String,
    pub(crate) column: String,
}

pub(crate) fn reference(value: &str) -> Option<Reference> {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    match parts.as_slice() {
        [table, column] => Some(Reference {
            schema: None,
            table: (*table).to_owned(),
            column: (*column).to_owned(),
        }),
        [schema, table, column] => Some(Reference {
            schema: Some((*schema).to_owned()),
            table: (*table).to_owned(),
            column: (*column).to_owned(),
        }),
        _ => None,
    }
}

/// A Rust string literal with the same value, for generated code.
pub(crate) fn quoted(value: &str) -> String {
    format!("{value:?}")
}

/// The column name of a field: its identifier without a raw `r#` prefix.
pub(crate) fn field_name(identifier: &str) -> &str {
    identifier.strip_prefix("r#").unwrap_or(identifier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_escaped_strings() {
        assert_eq!(string_value("\"users\""), Some("users".to_owned()));
        assert_eq!(
            string_value(r#""odd\"name\\""#),
            Some("odd\"name\\".to_owned())
        );
        assert_eq!(
            string_value(r#""tab\tnew\nline""#),
            Some("tab\tnew\nline".to_owned())
        );
        assert_eq!(string_value(r#""\u{e9}""#), Some("é".to_owned()));
    }

    #[test]
    fn raw_strings() {
        assert_eq!(string_value(r#"r"a\b""#), Some("a\\b".to_owned()));
        assert_eq!(
            string_value(r###"r#"say "hi""#"###),
            Some("say \"hi\"".to_owned())
        );
    }

    #[test]
    fn other_literals_are_rejected() {
        assert_eq!(string_value("42"), None);
        assert_eq!(string_value("b\"bytes\""), None);
        assert_eq!(string_value(r#""bad \q escape""#), None);
    }

    #[test]
    fn references_name_a_table_and_column() {
        assert_eq!(
            reference("users.id"),
            Some(Reference {
                schema: None,
                table: "users".to_owned(),
                column: "id".to_owned()
            })
        );
        assert_eq!(
            reference("auth.users.id").and_then(|reference| reference.schema),
            Some("auth".to_owned())
        );
        assert_eq!(reference("users"), None);
        assert_eq!(reference("users."), None);
        assert_eq!(reference("a.b.c.d"), None);
    }

    #[test]
    fn generated_literals_round_trip() {
        for value in ["users", "odd\"name", "back\\slash", "é"] {
            assert_eq!(string_value(&quoted(value)).as_deref(), Some(value));
        }
    }

    #[test]
    fn raw_field_identifiers_name_plain_columns() {
        assert_eq!(field_name("r#type"), "type");
        assert_eq!(field_name("name"), "name");
    }
}
