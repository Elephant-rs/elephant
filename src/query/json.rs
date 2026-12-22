//! JSONB operators and functions, with the `serde_json` feature.
//!
//! Keys and paths are always parameters. In SQL, `?`, `?|` and `?&` are
//! operators: PostgreSQL's placeholders are `$1`, `$2`, ..., so they never
//! clash.

use crate::ast::{self, BinaryOperator, FunctionName};
use crate::schema::SqlType;
use crate::types::Json;
use crate::value::{Array, Value};
use crate::{Column, oid};

use super::{Aggregate, Expression, IntoExpression, Operand};

type JsonValue = serde_json::Value;

mod sealed {
    pub trait JsonType {}
    pub trait JsonKey {
        fn into_key(self) -> crate::Value;
    }
}

/// `jsonb` as `serde_json::Value` or [`Json<T>`], possibly NULL.
#[diagnostic::on_unimplemented(message = "`{Self}` is not a JSON type")]
pub trait JsonType: sealed::JsonType {}

impl sealed::JsonType for JsonValue {}
impl JsonType for JsonValue {}
impl<T> sealed::JsonType for Json<T> {}
impl<T> JsonType for Json<T> {}
impl<T: JsonType> sealed::JsonType for Option<T> {}
impl<T: JsonType> JsonType for Option<T> {}

/// A key of a JSON object (text) or an index into a JSON array (integer,
/// negative from the end), for `get` and `get_text`.
pub trait JsonKey: sealed::JsonKey {}

impl sealed::JsonKey for &str {
    fn into_key(self) -> Value {
        Value::Text(self.to_owned())
    }
}
impl JsonKey for &str {}

impl sealed::JsonKey for String {
    fn into_key(self) -> Value {
        Value::Text(self)
    }
}
impl JsonKey for String {}

impl sealed::JsonKey for i32 {
    fn into_key(self) -> Value {
        Value::Int4(self)
    }
}
impl JsonKey for i32 {}

fn text_array<I>(items: I) -> ast::Expression
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    ast::Expression::Parameter(Value::Array(Array::new(
        oid::TEXT,
        items
            .into_iter()
            .map(|item| Value::Text(item.into()))
            .collect(),
    )))
}

fn operator<R>(
    left: ast::Expression,
    operator: BinaryOperator,
    right: ast::Expression,
) -> Expression<R> {
    Expression::new(ast::Expression::Binary {
        operator,
        left: Box::new(left),
        right: Box::new(right),
    })
}

macro_rules! json_operations {
    ($type:ident) => {
        impl<T: JsonType> $type<T> {
            /// `-> key`: the value under a key or at an index, NULL when
            /// absent.
            pub fn get<K: JsonKey>(&self, key: K) -> Expression<Option<JsonValue>> {
                let key = ast::Expression::Parameter(sealed::JsonKey::into_key(key));
                operator(self.node(), BinaryOperator::JsonGet, key)
            }

            /// `->> key`: the value under a key or at an index as text,
            /// NULL when absent or JSON `null`.
            pub fn get_text<K: JsonKey>(&self, key: K) -> Expression<Option<String>> {
                let key = ast::Expression::Parameter(sealed::JsonKey::into_key(key));
                operator(self.node(), BinaryOperator::JsonGetText, key)
            }

            /// `#> path`: the value at a path of keys and indexes (as text),
            /// NULL when absent.
            pub fn path<I>(&self, path: I) -> Expression<Option<JsonValue>>
            where
                I: IntoIterator,
                I::Item: Into<String>,
            {
                operator(self.node(), BinaryOperator::JsonPath, text_array(path))
            }

            /// `#>> path`: the value at a path as text.
            pub fn path_text<I>(&self, path: I) -> Expression<Option<String>>
            where
                I: IntoIterator,
                I::Item: Into<String>,
            {
                operator(self.node(), BinaryOperator::JsonPathText, text_array(path))
            }

            /// `@> other`: true when this value contains `other`.
            pub fn contains<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                operator(self.node(), BinaryOperator::Contains, other.into_operand())
            }

            /// `<@ other`: true when `other` contains this value.
            pub fn contained_by<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                operator(
                    self.node(),
                    BinaryOperator::ContainedBy,
                    other.into_operand(),
                )
            }

            /// `? key`: true when the key is a top-level key, or a string
            /// element of a top-level array.
            pub fn has_key(&self, key: impl Into<String>) -> Expression<bool> {
                let key = ast::Expression::Parameter(Value::Text(key.into()));
                operator(self.node(), BinaryOperator::HasKey, key)
            }

            /// `?| keys`: true when any of the keys is present.
            pub fn has_any_key<I>(&self, keys: I) -> Expression<bool>
            where
                I: IntoIterator,
                I::Item: Into<String>,
            {
                operator(self.node(), BinaryOperator::HasAnyKey, text_array(keys))
            }

            /// `?& keys`: true when all of the keys are present.
            pub fn has_all_keys<I>(&self, keys: I) -> Expression<bool>
            where
                I: IntoIterator,
                I::Item: Into<String>,
            {
                operator(self.node(), BinaryOperator::HasAllKeys, text_array(keys))
            }
        }
    };
}

json_operations!(Column);
json_operations!(Expression);

/// `jsonb_build_object(key, value, ...)`, started with
/// [`jsonb_build_object`]. Keys are text parameters.
#[derive(Clone, Debug, Default)]
pub struct JsonbBuildObject {
    arguments: Vec<ast::Expression>,
}

/// `jsonb_build_object(...)`, with entries added by `entry`:
///
/// ```
/// use elephant::{Elephant, Table, jsonb_build_object};
/// let users = Table::new("users");
/// let id = users.column::<i32>("id");
/// let query = Elephant::new()
///     .select(jsonb_build_object().entry("id", &id).build())
///     .from(users);
/// assert_eq!(
///     query.to_sql().unwrap().sql,
///     "SELECT jsonb_build_object(CAST($1 AS text), \"users\".\"id\") FROM \"users\""
/// );
/// ```
pub fn jsonb_build_object() -> JsonbBuildObject {
    JsonbBuildObject::default()
}

impl JsonbBuildObject {
    pub fn entry<E: IntoExpression>(mut self, key: impl Into<String>, value: E) -> Self {
        // The function's arguments are `"any"`, so an untyped parameter would
        // have no type to resolve to; the key is cast to text.
        self.arguments.push(ast::Expression::Cast {
            operand: Box::new(ast::Expression::Parameter(Value::Text(key.into()))),
            target: SqlType::Text,
        });
        self.arguments.push(value.into_expression());
        self
    }

    pub fn build(self) -> Expression<JsonValue> {
        Expression::new(ast::Expression::Function {
            name: FunctionName::JSONB_BUILD_OBJECT,
            arguments: self.arguments,
        })
    }
}

/// `jsonb_agg(expression)`: the values as a JSON array, NULL over no rows.
pub fn jsonb_agg<E: IntoExpression>(expression: E) -> Aggregate<JsonValue> {
    Aggregate::new(ast::Expression::Function {
        name: FunctionName::JSONB_AGG,
        arguments: vec![expression.into_expression()],
    })
}
