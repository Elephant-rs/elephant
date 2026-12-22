use crate::postgres::{CompiledQuery, Parameter};
use crate::value::Value;

/// SQL text supplied by the user through the raw SQL escape hatch.
///
/// Kept distinct from identifiers and parameter values: it is sent as written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawSql(String);

/// A raw SQL statement with its parameter bindings, created with
/// [`Elephant::raw`](crate::Elephant::raw).
///
/// Placeholders are PostgreSQL's `$1`, `$2`, ..., bound in `bind` order.
#[derive(Clone, Debug, PartialEq)]
pub struct RawQuery {
    sql: RawSql,
    parameters: Vec<Parameter>,
}

impl RawQuery {
    pub(crate) fn new(sql: String) -> Self {
        Self {
            sql: RawSql(sql),
            parameters: Vec::new(),
        }
    }

    /// Binds the next parameter. Values are never written into the SQL text.
    pub fn bind(mut self, value: impl Into<Value>) -> Self {
        self.parameters.push(value.into());
        self
    }

    /// The SQL and parameters, ready for execution.
    pub fn to_sql(&self) -> CompiledQuery {
        CompiledQuery {
            sql: self.sql.0.clone(),
            parameters: self.parameters.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Elephant, Value};

    #[test]
    fn bindings_keep_their_order_and_stay_out_of_the_sql() {
        let query = Elephant::new()
            .raw("SELECT * FROM users WHERE email = $1 AND age > $2 AND note = $3")
            .bind("'; DROP TABLE users; --")
            .bind(18)
            .bind(None::<i32>)
            .to_sql();

        assert_eq!(
            query.sql,
            "SELECT * FROM users WHERE email = $1 AND age > $2 AND note = $3"
        );
        assert_eq!(
            query.parameters,
            vec![
                Value::Text("'; DROP TABLE users; --".to_owned()),
                Value::Int4(18),
                Value::Null
            ]
        );
    }
}
