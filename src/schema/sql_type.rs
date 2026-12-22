use std::borrow::Cow;

/// A PostgreSQL data type Elephant maps Rust types to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SqlType {
    Boolean,
    SmallInt,
    Integer,
    BigInt,
    Real,
    DoublePrecision,
    Text,
    Bytea,
    Uuid,
    Date,
    Time,
    /// `timestamp`, without time zone.
    Timestamp,
    /// `timestamptz`, an instant.
    TimestampTz,
    Interval,
    Numeric,
    Json,
    Jsonb,
    /// A one-dimensional array of the element type.
    Array(&'static SqlType),
    /// A PostgreSQL enum, by its type name.
    Enum(&'static str),
}

impl SqlType {
    /// The type's name as PostgreSQL writes it, such as `double precision`
    /// or `integer[]`. An enum's name is written as an identifier, quoted
    /// when needed.
    pub fn name(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Boolean => "boolean",
            Self::SmallInt => "smallint",
            Self::Integer => "integer",
            Self::BigInt => "bigint",
            Self::Real => "real",
            Self::DoublePrecision => "double precision",
            Self::Text => "text",
            Self::Bytea => "bytea",
            Self::Uuid => "uuid",
            Self::Date => "date",
            Self::Time => "time",
            Self::Timestamp => "timestamp",
            Self::TimestampTz => "timestamptz",
            Self::Interval => "interval",
            Self::Numeric => "numeric",
            Self::Json => "json",
            Self::Jsonb => "jsonb",
            Self::Array(element) => return Cow::Owned(format!("{}[]", element.name())),
            // Always quoted, with embedded quotes doubled, so any name is
            // written exactly as declared.
            Self::Enum(name) => return Cow::Owned(format!("\"{}\"", name.replace('"', "\"\""))),
        })
    }
}

pub(crate) mod sealed {
    pub trait PostgresType {}
}

/// A Rust type with a PostgreSQL column type. `Option<T>` is the nullable
/// form of `T`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no PostgreSQL type mapping in Elephant",
    note = "supported column types: bool, i16, i32, i64, f32, f64, String, Vec<u8> and Option of them"
)]
pub trait PostgresType: sealed::PostgresType {
    const SQL_TYPE: SqlType;
    const NULLABLE: bool;
    /// The nullable form of this type: `Option<Self>`, or `Self` when it is
    /// already an `Option`. Used for results that can be NULL, such as
    /// `lag` or a scalar subquery.
    type Nullable;
}

macro_rules! postgres_type {
    ($($rust:ty => $sql:ident),+ $(,)?) => {
        $(
            impl sealed::PostgresType for $rust {}

            impl PostgresType for $rust {
                const SQL_TYPE: SqlType = SqlType::$sql;
                const NULLABLE: bool = false;
                type Nullable = Option<Self>;
            }
        )+
    };
}

postgres_type!(
    bool => Boolean,
    i16 => SmallInt,
    i32 => Integer,
    i64 => BigInt,
    f32 => Real,
    f64 => DoublePrecision,
    String => Text,
    Vec<u8> => Bytea,
);

impl<T: PostgresType> sealed::PostgresType for Option<T> {}

/// Nested options are not mapped: a column is either nullable or not.
impl<T: PostgresType> PostgresType for Option<T> {
    const SQL_TYPE: SqlType = T::SQL_TYPE;
    const NULLABLE: bool = true;
    type Nullable = Self;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping<T: PostgresType>() -> (String, bool) {
        (T::SQL_TYPE.name().into_owned(), T::NULLABLE)
    }

    #[test]
    fn rust_types_map_to_postgres_types() {
        assert_eq!(mapping::<bool>(), ("boolean".to_owned(), false));
        assert_eq!(mapping::<i16>(), ("smallint".to_owned(), false));
        assert_eq!(mapping::<i32>(), ("integer".to_owned(), false));
        assert_eq!(mapping::<i64>(), ("bigint".to_owned(), false));
        assert_eq!(mapping::<f32>(), ("real".to_owned(), false));
        assert_eq!(mapping::<f64>(), ("double precision".to_owned(), false));
        assert_eq!(mapping::<String>(), ("text".to_owned(), false));
        assert_eq!(mapping::<Vec<u8>>(), ("bytea".to_owned(), false));
    }

    #[test]
    fn option_is_the_nullable_form() {
        assert_eq!(mapping::<Option<i64>>(), ("bigint".to_owned(), true));
        assert_eq!(mapping::<Option<String>>(), ("text".to_owned(), true));
    }
}
