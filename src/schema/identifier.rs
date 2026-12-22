use std::borrow::Cow;

/// A PostgreSQL identifier, kept separate from parameter values.
///
/// Names known at compile time are borrowed, so tables and columns can be
/// constants; names built at run time are owned.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Identifier(Cow<'static, str>);

impl Identifier {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Cow::Owned(value.into()))
    }

    /// An identifier from a name known at compile time.
    pub const fn from_static(value: &'static str) -> Self {
        Self(Cow::Borrowed(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_and_owned_identifiers_are_equal() {
        const STATIC: Identifier = Identifier::from_static("users");
        assert_eq!(STATIC, Identifier::new("users"));
        assert_eq!(STATIC.as_str(), "users");
    }
}
