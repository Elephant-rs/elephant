//! The schema model as JSON, so a tool can read a schema that an
//! application declared without loading the application's code.
//!
//! The format is Elephant's own and versioned by `"format": 1`. Integers
//! are read exactly, never through floating point.

use std::error::Error as StdError;
use std::fmt;
use std::fmt::Write as _;

use super::model::{
    CheckConstraint, ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, EnumDefinition,
    ExtensionDefinition, ForeignKeyDefinition, GeneratedColumn, Identity, IndexDefinition,
    IndexKey, PrimaryKey, QualifiedName, ReferentialAction, SequenceDefinition, TableDefinition,
    UniqueConstraint,
};

const FORMAT: i64 = 1;

/// JSON that is not a schema model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaJsonError {
    message: String,
}

impl SchemaJsonError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SchemaJsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid schema JSON: {}", self.message)
    }
}

impl StdError for SchemaJsonError {}

impl DatabaseSchema {
    /// The model as JSON, one object per line of nesting. The output is
    /// deterministic.
    pub fn to_json(&self) -> String {
        let value = Json::Object(vec![
            ("format", Json::Integer(FORMAT)),
            ("coverage", coverage(&self.coverage)),
            ("tables", array(&self.tables, table)),
            ("enums", array(&self.enums, enumeration)),
            ("sequences", array(&self.sequences, sequence)),
            ("extensions", array(&self.extensions, extension)),
        ]);
        let mut json = String::new();
        value.write(&mut json, 0);
        json.push('\n');
        json
    }

    /// Reads a model written by [`to_json`](Self::to_json).
    pub fn from_json(text: &str) -> Result<Self, SchemaJsonError> {
        let value = Parser::new(text).document()?;
        let object = Object::new(&value, "schema")?;
        let format = object.integer("format")?;
        if format != FORMAT {
            return Err(SchemaJsonError::new(format!("unsupported format {format}")));
        }
        Ok(Self {
            coverage: read_coverage(&Object::new(object.field("coverage")?, "coverage")?)?,
            tables: object.list("tables", read_table)?,
            enums: object.list("enums", |object| {
                Ok(EnumDefinition {
                    name: read_name(object)?,
                    labels: object.strings("labels")?,
                })
            })?,
            sequences: object.list("sequences", |object| {
                Ok(SequenceDefinition {
                    name: read_name(object)?,
                    data_type: object.string("type")?,
                    start: object.integer("start")?,
                    increment: object.integer("increment")?,
                    min: object.integer("min")?,
                    max: object.integer("max")?,
                    cycle: object.boolean("cycle")?,
                })
            })?,
            extensions: object.list("extensions", |object| {
                Ok(ExtensionDefinition {
                    name: object.string("name")?,
                    schema: object.string("schema")?,
                })
            })?,
        })
    }
}

// --- writing ------------------------------------------------------------

enum Json {
    Null,
    Bool(bool),
    Integer(i64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(&'static str, Json)>),
}

impl Json {
    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Integer(value) => {
                let _ = write!(out, "{value}");
            }
            Self::String(value) => write_string(out, value),
            Self::Array(items) if items.is_empty() => out.push_str("[]"),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    item.write(out, depth + 1);
                }
                newline(out, depth);
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    write_string(out, key);
                    out.push_str(": ");
                    value.write(out, depth + 1);
                }
                newline(out, depth);
                out.push('}');
            }
        }
    }
}

fn newline(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

fn array<T>(items: &[T], each: fn(&T) -> Json) -> Json {
    Json::Array(items.iter().map(each).collect())
}

fn string(value: &str) -> Json {
    Json::String(value.to_owned())
}

fn strings(values: &[String]) -> Json {
    Json::Array(values.iter().map(|value| string(value)).collect())
}

fn optional(value: &Option<String>) -> Json {
    value.as_deref().map_or(Json::Null, string)
}

fn coverage(coverage: &Coverage) -> Json {
    Json::Object(vec![
        ("tables", Json::Bool(coverage.tables)),
        ("foreign_keys", Json::Bool(coverage.foreign_keys)),
        (
            "unique_constraints",
            Json::Bool(coverage.unique_constraints),
        ),
        ("check_constraints", Json::Bool(coverage.check_constraints)),
        ("indexes", Json::Bool(coverage.indexes)),
        ("enums", Json::Bool(coverage.enums)),
        ("sequences", Json::Bool(coverage.sequences)),
        ("extensions", Json::Bool(coverage.extensions)),
    ])
}

fn table(table: &TableDefinition) -> Json {
    Json::Object(vec![
        ("schema", string(&table.name.schema)),
        ("name", string(&table.name.name)),
        ("columns", array(&table.columns, column)),
        (
            "primary_key",
            table.primary_key.as_ref().map_or(Json::Null, |key| {
                Json::Object(vec![
                    ("name", optional(&key.name)),
                    ("columns", strings(&key.columns)),
                ])
            }),
        ),
        ("foreign_keys", array(&table.foreign_keys, foreign_key)),
        (
            "unique_constraints",
            array(&table.unique_constraints, |constraint| {
                Json::Object(vec![
                    ("name", optional(&constraint.name)),
                    ("columns", strings(&constraint.columns)),
                ])
            }),
        ),
        (
            "check_constraints",
            array(&table.check_constraints, |constraint| {
                Json::Object(vec![
                    ("name", optional(&constraint.name)),
                    ("expression", string(&constraint.expression)),
                ])
            }),
        ),
        ("indexes", array(&table.indexes, index)),
    ])
}

fn column(column: &ColumnDefinition) -> Json {
    Json::Object(vec![
        ("name", string(&column.name)),
        ("type", string(&column.data_type)),
        ("nullable", Json::Bool(column.nullable)),
        (
            "default",
            match &column.default {
                None => Json::Null,
                Some(ColumnDefault::Unspecified) => string("unspecified"),
                Some(ColumnDefault::Sql(sql)) => Json::Object(vec![("sql", string(sql))]),
            },
        ),
        (
            "identity",
            match column.identity {
                None => Json::Null,
                Some(Identity::Always) => string("always"),
                Some(Identity::ByDefault) => string("by_default"),
            },
        ),
        (
            "generated",
            column.generated.as_ref().map_or(Json::Null, |generated| {
                Json::Object(vec![
                    ("expression", string(&generated.expression)),
                    ("stored", Json::Bool(generated.stored)),
                ])
            }),
        ),
    ])
}

fn foreign_key(key: &ForeignKeyDefinition) -> Json {
    Json::Object(vec![
        ("name", optional(&key.name)),
        ("columns", strings(&key.columns)),
        ("references_schema", string(&key.references.schema)),
        ("references_table", string(&key.references.name)),
        ("referenced_columns", strings(&key.referenced_columns)),
        ("on_delete", string(action_name(key.on_delete))),
        ("on_update", string(action_name(key.on_update))),
    ])
}

fn index(index: &IndexDefinition) -> Json {
    Json::Object(vec![
        ("name", string(&index.name)),
        (
            "keys",
            array(&index.keys, |key| match key {
                IndexKey::Column(column) => Json::Object(vec![("column", string(column))]),
                IndexKey::Expression(expression) => {
                    Json::Object(vec![("expression", string(expression))])
                }
            }),
        ),
        ("unique", Json::Bool(index.unique)),
        ("method", string(&index.method)),
        ("predicate", optional(&index.predicate)),
    ])
}

fn enumeration(definition: &EnumDefinition) -> Json {
    Json::Object(vec![
        ("schema", string(&definition.name.schema)),
        ("name", string(&definition.name.name)),
        ("labels", strings(&definition.labels)),
    ])
}

fn sequence(sequence: &SequenceDefinition) -> Json {
    Json::Object(vec![
        ("schema", string(&sequence.name.schema)),
        ("name", string(&sequence.name.name)),
        ("type", string(&sequence.data_type)),
        ("start", Json::Integer(sequence.start)),
        ("increment", Json::Integer(sequence.increment)),
        ("min", Json::Integer(sequence.min)),
        ("max", Json::Integer(sequence.max)),
        ("cycle", Json::Bool(sequence.cycle)),
    ])
}

fn extension(extension: &ExtensionDefinition) -> Json {
    Json::Object(vec![
        ("name", string(&extension.name)),
        ("schema", string(&extension.schema)),
    ])
}

const ACTIONS: [(ReferentialAction, &str); 5] = [
    (ReferentialAction::NoAction, "no_action"),
    (ReferentialAction::Restrict, "restrict"),
    (ReferentialAction::Cascade, "cascade"),
    (ReferentialAction::SetNull, "set_null"),
    (ReferentialAction::SetDefault, "set_default"),
];

fn action_name(action: ReferentialAction) -> &'static str {
    ACTIONS
        .iter()
        .find(|(known, _)| *known == action)
        .map_or("no_action", |(_, name)| name)
}

// --- reading ------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Value {
    Null,
    Bool(bool),
    /// Kept as written, so integers are exact.
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

struct Parser<'a> {
    text: &'a str,
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, position: 0 }
    }

    fn document(&mut self) -> Result<Value, SchemaJsonError> {
        let value = self.value(0)?;
        self.whitespace();
        if self.position != self.text.len() {
            return Err(self.error("trailing characters"));
        }
        Ok(value)
    }

    fn error(&self, message: &str) -> SchemaJsonError {
        SchemaJsonError::new(format!("{message} at byte {}", self.position))
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.position).copied()
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.position += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), SchemaJsonError> {
        self.whitespace();
        if self.peek() == Some(byte) {
            self.position += 1;
            Ok(())
        } else {
            Err(self.error(&format!("expected '{}'", byte as char)))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, SchemaJsonError> {
        if depth > 64 {
            return Err(self.error("nesting too deep"));
        }
        self.whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => Ok(self.number()),
            _ => {
                for (word, value) in [
                    ("null", Value::Null),
                    ("true", Value::Bool(true)),
                    ("false", Value::Bool(false)),
                ] {
                    if self.text[self.position..].starts_with(word) {
                        self.position += word.len();
                        return Ok(value);
                    }
                }
                Err(self.error("expected a value"))
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, SchemaJsonError> {
        self.position += 1;
        let mut fields = Vec::new();
        self.whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(Value::Object(fields));
        }
        loop {
            self.whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.expect(b':')?;
            fields.push((key, self.value(depth + 1)?));
            self.whitespace();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b'}') => {
                    self.position += 1;
                    return Ok(Value::Object(fields));
                }
                _ => return Err(self.error("expected ',' or '}'")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, SchemaJsonError> {
        self.position += 1;
        let mut items = Vec::new();
        self.whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.whitespace();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b']') => {
                    self.position += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.error("expected ',' or ']'")),
            }
        }
    }

    fn number(&mut self) -> Value {
        let start = self.position;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.position += 1;
        }
        Value::Number(self.text[start..self.position].to_owned())
    }

    fn string(&mut self) -> Result<String, SchemaJsonError> {
        self.position += 1;
        let mut value = String::new();
        loop {
            let Some(character) = self.text[self.position..].chars().next() else {
                return Err(self.error("unterminated string"));
            };
            self.position += character.len_utf8();
            match character {
                '"' => return Ok(value),
                '\\' => {
                    let escape = self
                        .peek()
                        .ok_or_else(|| self.error("unterminated escape"))?;
                    self.position += 1;
                    value.push(match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return Err(self.error("invalid escape")),
                    });
                }
                control if control < ' ' => return Err(self.error("control character in string")),
                other => value.push(other),
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char, SchemaJsonError> {
        let first = self.hex4()?;
        let code = if (0xD800..0xDC00).contains(&first) {
            if !self.text[self.position..].starts_with("\\u") {
                return Err(self.error("unpaired surrogate"));
            }
            self.position += 2;
            let second = self.hex4()?;
            if !(0xDC00..0xE000).contains(&second) {
                return Err(self.error("unpaired surrogate"));
            }
            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
        } else {
            first
        };
        char::from_u32(code).ok_or_else(|| self.error("invalid unicode escape"))
    }

    fn hex4(&mut self) -> Result<u32, SchemaJsonError> {
        let digits = self
            .text
            .get(self.position..self.position + 4)
            .ok_or_else(|| self.error("short unicode escape"))?;
        let code =
            u32::from_str_radix(digits, 16).map_err(|_| self.error("invalid unicode escape"))?;
        self.position += 4;
        Ok(code)
    }
}

/// Field access with errors that name the field.
struct Object<'v> {
    fields: &'v [(String, Value)],
    context: &'static str,
}

impl<'v> Object<'v> {
    fn new(value: &'v Value, context: &'static str) -> Result<Self, SchemaJsonError> {
        match value {
            Value::Object(fields) => Ok(Self { fields, context }),
            _ => Err(SchemaJsonError::new(format!("{context} must be an object"))),
        }
    }

    fn field(&self, key: &str) -> Result<&'v Value, SchemaJsonError> {
        self.fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .ok_or_else(|| SchemaJsonError::new(format!("{} has no \"{key}\"", self.context)))
    }

    fn wrong(&self, key: &str, expected: &str) -> SchemaJsonError {
        SchemaJsonError::new(format!("{}.{key} must be {expected}", self.context))
    }

    fn string(&self, key: &str) -> Result<String, SchemaJsonError> {
        match self.field(key)? {
            Value::String(value) => Ok(value.clone()),
            _ => Err(self.wrong(key, "a string")),
        }
    }

    fn optional_string(&self, key: &str) -> Result<Option<String>, SchemaJsonError> {
        match self.field(key)? {
            Value::Null => Ok(None),
            Value::String(value) => Ok(Some(value.clone())),
            _ => Err(self.wrong(key, "a string or null")),
        }
    }

    fn boolean(&self, key: &str) -> Result<bool, SchemaJsonError> {
        match self.field(key)? {
            Value::Bool(value) => Ok(*value),
            _ => Err(self.wrong(key, "a boolean")),
        }
    }

    fn integer(&self, key: &str) -> Result<i64, SchemaJsonError> {
        match self.field(key)? {
            Value::Number(number) => number.parse().map_err(|_| self.wrong(key, "an integer")),
            _ => Err(self.wrong(key, "an integer")),
        }
    }

    fn strings(&self, key: &str) -> Result<Vec<String>, SchemaJsonError> {
        match self.field(key)? {
            Value::Array(items) => items
                .iter()
                .map(|item| match item {
                    Value::String(value) => Ok(value.clone()),
                    _ => Err(self.wrong(key, "an array of strings")),
                })
                .collect(),
            _ => Err(self.wrong(key, "an array of strings")),
        }
    }

    fn list<T>(
        &self,
        key: &'static str,
        each: impl Fn(&Object<'v>) -> Result<T, SchemaJsonError>,
    ) -> Result<Vec<T>, SchemaJsonError> {
        match self.field(key)? {
            Value::Array(items) => items
                .iter()
                .map(|item| each(&Object::new(item, key)?))
                .collect(),
            _ => Err(self.wrong(key, "an array")),
        }
    }

    fn optional_object(&self, key: &'static str) -> Result<Option<Object<'v>>, SchemaJsonError> {
        match self.field(key)? {
            Value::Null => Ok(None),
            value => Object::new(value, key).map(Some),
        }
    }
}

fn read_name(object: &Object<'_>) -> Result<QualifiedName, SchemaJsonError> {
    Ok(QualifiedName::new(
        object.string("schema")?,
        object.string("name")?,
    ))
}

fn read_coverage(object: &Object<'_>) -> Result<Coverage, SchemaJsonError> {
    Ok(Coverage {
        tables: object.boolean("tables")?,
        foreign_keys: object.boolean("foreign_keys")?,
        unique_constraints: object.boolean("unique_constraints")?,
        check_constraints: object.boolean("check_constraints")?,
        indexes: object.boolean("indexes")?,
        enums: object.boolean("enums")?,
        sequences: object.boolean("sequences")?,
        extensions: object.boolean("extensions")?,
    })
}

fn read_table(object: &Object<'_>) -> Result<TableDefinition, SchemaJsonError> {
    let mut table = TableDefinition::new(read_name(object)?);
    table.columns = object.list("columns", read_column)?;
    table.primary_key = object
        .optional_object("primary_key")?
        .map(|key| {
            Ok::<_, SchemaJsonError>(PrimaryKey {
                name: key.optional_string("name")?,
                columns: key.strings("columns")?,
            })
        })
        .transpose()?;
    table.foreign_keys = object.list("foreign_keys", |key| {
        Ok(ForeignKeyDefinition {
            name: key.optional_string("name")?,
            columns: key.strings("columns")?,
            references: QualifiedName::new(
                key.string("references_schema")?,
                key.string("references_table")?,
            ),
            referenced_columns: key.strings("referenced_columns")?,
            on_delete: read_action(key, "on_delete")?,
            on_update: read_action(key, "on_update")?,
        })
    })?;
    table.unique_constraints = object.list("unique_constraints", |constraint| {
        Ok(UniqueConstraint {
            name: constraint.optional_string("name")?,
            columns: constraint.strings("columns")?,
        })
    })?;
    table.check_constraints = object.list("check_constraints", |constraint| {
        Ok(CheckConstraint {
            name: constraint.optional_string("name")?,
            expression: constraint.string("expression")?,
        })
    })?;
    table.indexes = object.list("indexes", |index| {
        Ok(IndexDefinition {
            name: index.string("name")?,
            keys: index.list("keys", |key| {
                match (key.field("column"), key.field("expression")) {
                    (Ok(_), _) => key.string("column").map(IndexKey::Column),
                    (_, Ok(_)) => key.string("expression").map(IndexKey::Expression),
                    _ => Err(SchemaJsonError::new(
                        "an index key needs \"column\" or \"expression\"",
                    )),
                }
            })?,
            unique: index.boolean("unique")?,
            method: index.string("method")?,
            predicate: index.optional_string("predicate")?,
        })
    })?;
    Ok(table)
}

fn read_column(object: &Object<'_>) -> Result<ColumnDefinition, SchemaJsonError> {
    let mut column = ColumnDefinition::new(
        object.string("name")?,
        object.string("type")?,
        object.boolean("nullable")?,
    );
    column.default = match object.field("default")? {
        Value::Null => None,
        Value::String(text) if text == "unspecified" => Some(ColumnDefault::Unspecified),
        value @ Value::Object(_) => Some(ColumnDefault::Sql(
            Object::new(value, "default")?.string("sql")?,
        )),
        _ => return Err(object.wrong("default", "null, \"unspecified\" or {\"sql\": ...}")),
    };
    column.identity = match object.optional_string("identity")?.as_deref() {
        None => None,
        Some("always") => Some(Identity::Always),
        Some("by_default") => Some(Identity::ByDefault),
        Some(_) => return Err(object.wrong("identity", "\"always\", \"by_default\" or null")),
    };
    column.generated = object
        .optional_object("generated")?
        .map(|generated| {
            Ok::<_, SchemaJsonError>(GeneratedColumn {
                expression: generated.string("expression")?,
                stored: generated.boolean("stored")?,
            })
        })
        .transpose()?;
    Ok(column)
}

fn read_action(object: &Object<'_>, key: &str) -> Result<ReferentialAction, SchemaJsonError> {
    let name = object.string(key)?;
    ACTIONS
        .iter()
        .find(|(_, known)| *known == name)
        .map(|(action, _)| *action)
        .ok_or_else(|| object.wrong(key, "a referential action such as \"cascade\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_round_trip_with_escapes() {
        let mut out = String::new();
        write_string(&mut out, "a\"b\\c\n\u{1}é😀");
        assert_eq!(out, "\"a\\\"b\\\\c\\n\\u0001é😀\"");
        let parsed = Parser::new(&out).document();
        assert_eq!(parsed, Ok(Value::String("a\"b\\c\n\u{1}é😀".to_owned())));
        assert_eq!(
            Parser::new("\"\\ud83d\\ude00\"").document(),
            Ok(Value::String("😀".to_owned()))
        );
    }

    #[test]
    fn malformed_json_is_rejected() {
        for text in [
            "",
            "{",
            "[1,]",
            "{\"a\" 1}",
            "\"open",
            "nul",
            "{} x",
            "\"\\ud800\"",
        ] {
            assert!(Parser::new(text).document().is_err(), "{text}");
        }
    }

    #[test]
    fn integers_are_exact() {
        let value = Parser::new("9223372036854775807").document();
        assert_eq!(value, Ok(Value::Number("9223372036854775807".to_owned())));
    }
}
