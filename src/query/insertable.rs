use super::Assignment;

/// A Rust value that can be written as one `INSERT` row: implemented by
/// `#[derive(Table)]`, with one assignment per field, in field order.
///
/// A struct that derives `Table` for the same table with fewer fields is a
/// dedicated insert type: the columns it leaves out take their database
/// defaults.
pub trait Insertable {
    fn assignments(&self) -> Vec<Assignment>;
}
