//! Migration scripts: the transaction marker and statement splitting.

/// The first line of a script that must run outside a transaction, such as
/// one with `CREATE INDEX CONCURRENTLY`.
pub const NO_TRANSACTION_MARKER: &str = "-- elephant:no-transaction";

/// Whether the script asks to run outside a transaction.
pub(crate) fn runs_in_transaction(sql: &str) -> bool {
    sql.lines().next().map(str::trim) != Some(NO_TRANSACTION_MARKER)
}

/// Every statement of a script, the last one with or without its `;`.
/// A script sent whole runs as one implicit transaction, where statements
/// such as `CREATE INDEX CONCURRENTLY` are refused, so scripts that run
/// outside a transaction are sent one statement at a time.
pub(crate) fn statements(sql: &str) -> Vec<&str> {
    let split = split_statements(sql);
    let mut statements = split.statements;
    statements.extend(split.remainder);
    statements
}

/// A script split at its top-level semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitStatements<'a> {
    /// The statements that end with `;`, without it and trimmed.
    pub statements: Vec<&'a str>,
    /// The text after the last `;`, trimmed, when it holds more than
    /// whitespace and comments: an unfinished statement.
    pub remainder: Option<&'a str>,
}

/// Splits SQL at top-level semicolons, as a console or a migration runner
/// needs. Semicolons inside string constants (`'...'`, `E'...'`), quoted
/// identifiers, dollar-quoted bodies and comments do not split. Pieces that
/// hold only whitespace and comments are left out.
pub fn split_statements(sql: &str) -> SplitStatements<'_> {
    let bytes = sql.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0;
    let mut has_code = false;
    let mut position = 0;
    while position < bytes.len() {
        let byte = bytes[position];
        match byte {
            b'\'' => {
                // `E'...'`, but not a word ending in `e` such as `date'...'`.
                let escapes = position > 0
                    && matches!(bytes[position - 1], b'E' | b'e')
                    && (position < 2 || !is_word_byte(bytes[position - 2]));
                position = skip_quoted(bytes, position, b'\'', escapes);
                has_code = true;
            }
            b'"' => {
                position = skip_quoted(bytes, position, b'"', false);
                has_code = true;
            }
            b'-' if bytes.get(position + 1) == Some(&b'-') => {
                position = sql[position..]
                    .find('\n')
                    .map_or(bytes.len(), |end| position + end + 1);
            }
            b'/' if bytes.get(position + 1) == Some(&b'*') => {
                position = skip_block_comment(bytes, position);
            }
            b'$' => match dollar_tag(sql, position) {
                Some(tag) => {
                    let body = position + tag.len();
                    position = sql[body..]
                        .find(tag)
                        .map_or(bytes.len(), |end| body + end + tag.len());
                    has_code = true;
                }
                None => {
                    position += 1;
                    has_code = true;
                }
            },
            b';' => {
                if has_code {
                    statements.push(sql[start..position].trim());
                }
                position += 1;
                start = position;
                has_code = false;
            }
            _ => {
                if !byte.is_ascii_whitespace() {
                    has_code = true;
                }
                position += 1;
            }
        }
    }
    SplitStatements {
        statements,
        remainder: has_code.then(|| sql[start..].trim()),
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// The position after a quoted string or identifier that starts at
/// `start`. A doubled quote is part of the value; with `escapes`, so is a
/// backslash-escaped one.
fn skip_quoted(bytes: &[u8], start: usize, quote: u8, escapes: bool) -> usize {
    let mut position = start + 1;
    while position < bytes.len() {
        match bytes[position] {
            b'\\' if escapes => position += 2,
            byte if byte == quote => {
                if bytes.get(position + 1) == Some(&quote) {
                    position += 2;
                } else {
                    return position + 1;
                }
            }
            _ => position += 1,
        }
    }
    bytes.len()
}

/// Block comments nest in PostgreSQL.
fn skip_block_comment(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0;
    let mut position = start;
    while position < bytes.len() {
        if bytes[position] == b'/' && bytes.get(position + 1) == Some(&b'*') {
            depth += 1;
            position += 2;
        } else if bytes[position] == b'*' && bytes.get(position + 1) == Some(&b'/') {
            depth -= 1;
            position += 2;
            if depth == 0 {
                return position;
            }
        } else {
            position += 1;
        }
    }
    bytes.len()
}

/// The `$tag$` that opens a dollar-quoted string at `start`, if there is
/// one. A `$` followed by a digit is a parameter, not a quote.
fn dollar_tag(sql: &str, start: usize) -> Option<&str> {
    let rest = &sql[start + 1..];
    let end = rest.find('$')?;
    let tag = &rest[..end];
    let valid = !tag.starts_with(|first: char| first.is_ascii_digit())
        && tag
            .chars()
            .all(|character| character.is_alphanumeric() || character == '_');
    valid.then(|| &sql[start..start + end + 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_top_level_semicolons() {
        assert_eq!(
            statements("CREATE TABLE a (id int);\nCREATE TABLE b (id int);\n"),
            ["CREATE TABLE a (id int)", "CREATE TABLE b (id int)"]
        );
        assert_eq!(statements("SELECT 1"), ["SELECT 1"]);
    }

    #[test]
    fn quotes_and_comments_do_not_split() {
        let sql = "INSERT INTO t VALUES ('a;b', E'c\\';d', \"odd;name\"); -- one; two\n\
                   /* block; /* nested; */ still */ SELECT 2;";
        assert_eq!(
            statements(sql),
            [
                "INSERT INTO t VALUES ('a;b', E'c\\';d', \"odd;name\")",
                "-- one; two\n/* block; /* nested; */ still */ SELECT 2",
            ]
        );
    }

    #[test]
    fn dollar_quoted_bodies_do_not_split() {
        let sql = "CREATE FUNCTION f() RETURNS int AS $body$ SELECT 1; $body$ LANGUAGE sql;\
                   DO $$ BEGIN PERFORM 1; END $$; SELECT $1";
        assert_eq!(
            statements(sql),
            [
                "CREATE FUNCTION f() RETURNS int AS $body$ SELECT 1; $body$ LANGUAGE sql",
                "DO $$ BEGIN PERFORM 1; END $$",
                "SELECT $1",
            ]
        );
    }

    #[test]
    fn an_unfinished_statement_is_the_remainder() {
        let split = split_statements("SELECT 1; SELECT 'a;\nb");
        assert_eq!(split.statements, ["SELECT 1"]);
        assert_eq!(split.remainder, Some("SELECT 'a;\nb"));
        assert_eq!(split_statements("SELECT 1; -- done\n").remainder, None);
    }

    #[test]
    fn comment_only_pieces_are_dropped() {
        assert_eq!(
            statements("-- elephant:no-transaction\n;; -- trailing\n"),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn the_marker_is_the_first_line() {
        assert!(runs_in_transaction("CREATE TABLE a (id int);"));
        assert!(!runs_in_transaction(
            "-- elephant:no-transaction\nCREATE INDEX CONCURRENTLY i ON a (id);"
        ));
        assert!(runs_in_transaction(
            "CREATE TABLE a (id int);\n-- elephant:no-transaction"
        ));
    }
}
