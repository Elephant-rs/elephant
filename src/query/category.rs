//! PostgreSQL type categories that operators and functions require: the
//! numeric, string and boolean categories. They keep `+` off text and
//! `lower` off integers at compile time.

mod sealed {
    pub trait Numeric {}
    pub trait Text {}
    pub trait Boolean {}
}

/// A type in PostgreSQL's numeric category: arithmetic applies to it.
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let name = users.column::<String>("name");
/// let _invalid = name.add("x");
/// ```
#[diagnostic::on_unimplemented(message = "`{Self}` is not a numeric type")]
pub trait Numeric: sealed::Numeric {}

/// A type in PostgreSQL's string category: text functions and `||` apply
/// to it.
///
/// ```compile_fail
/// use elephant::{Table, lower};
/// let users = Table::new("users");
/// let age = users.column::<i32>("age");
/// let _invalid = lower(&age);
/// ```
#[diagnostic::on_unimplemented(message = "`{Self}` is not a text type")]
pub trait Text: sealed::Text {
    /// The type of `length(...)`: `integer`, NULL for NULL text.
    type Length;
}

/// `boolean`, possibly NULL.
#[diagnostic::on_unimplemented(message = "`{Self}` is not a boolean type")]
pub trait Boolean: sealed::Boolean {}

macro_rules! numeric {
    ($($type:ty),+ $(,)?) => {
        $(
            impl sealed::Numeric for $type {}
            impl Numeric for $type {}
        )+
    };
}

numeric!(i16, i32, i64, f32, f64);

#[cfg(feature = "rust_decimal")]
numeric!(rust_decimal::Decimal);

impl<T: Numeric> sealed::Numeric for Option<T> {}
impl<T: Numeric> Numeric for Option<T> {}

impl sealed::Text for String {}
impl Text for String {
    type Length = i32;
}

impl sealed::Text for Option<String> {}
impl Text for Option<String> {
    type Length = Option<i32>;
}

impl sealed::Boolean for bool {}
impl Boolean for bool {}

impl sealed::Boolean for Option<bool> {}
impl Boolean for Option<bool> {}
