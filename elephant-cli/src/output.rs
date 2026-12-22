//! Terminal tables, JSON and colors.

use std::fmt::Write as _;
use std::io::IsTerminal;

/// Cells wider than this are cut with `…`.
const MAX_CELL_WIDTH: usize = 100;

/// Whether to use ANSI colors: only on a terminal, and never when
/// `NO_COLOR` is set to a non-empty value (<https://no-color.org>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub color: bool,
}

impl Style {
    pub fn detect(stream: &impl IsTerminal) -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self {
            color: stream.is_terminal() && !no_color,
        }
    }

    #[cfg(test)]
    pub const PLAIN: Self = Self { color: false };

    fn paint(self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn red(self, text: &str) -> String {
        self.paint("31", text)
    }

    pub fn yellow(self, text: &str) -> String {
        self.paint("33", text)
    }
}

/// The text shown for NULL. An empty string shows as nothing, so the two
/// never look alike.
pub const NULL: &str = "NULL";

/// A psql-style table. Values have control characters escaped and are cut
/// at [`MAX_CELL_WIDTH`] columns.
pub fn table(columns: &[String], rows: &[Vec<Option<String>>], style: Style) -> String {
    let cell = |value: &Option<String>| -> (String, bool) {
        match value {
            None => (NULL.to_owned(), true),
            Some(text) => (truncate(&escape(text)), false),
        }
    };
    let cells: Vec<Vec<(String, bool)>> = rows
        .iter()
        .map(|row| row.iter().map(cell).collect())
        .collect();
    let mut widths: Vec<usize> = columns.iter().map(|column| width(column)).collect();
    for row in &cells {
        for (index, (text, _)) in row.iter().enumerate() {
            if let Some(width_of_column) = widths.get_mut(index) {
                *width_of_column = (*width_of_column).max(width(text));
            }
        }
    }

    let mut out = String::new();
    let header: Vec<String> = columns
        .iter()
        .zip(&widths)
        .map(|(column, width)| style.bold(&pad(column, *width)))
        .collect();
    let _ = writeln!(out, " {}", header.join(" | ").trim_end());
    let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
    let _ = writeln!(out, "-{}-", rule.join("-+-"));
    for row in &cells {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|((text, null), width)| {
                let padded = pad(text, *width);
                if *null { style.dim(&padded) } else { padded }
            })
            .collect();
        let _ = writeln!(out, " {}", line.join(" | ").trim_end());
    }
    let count = rows.len();
    let _ = writeln!(out, "({count} {})", if count == 1 { "row" } else { "rows" });
    out
}

/// Rows as a JSON array of objects, values as strings or `null`.
pub fn json(columns: &[String], rows: &[Vec<Option<String>>]) -> String {
    let mut out = String::from("[");
    for (row_index, row) in rows.iter().enumerate() {
        out.push_str(if row_index == 0 { "\n  {" } else { ",\n  {" });
        for (index, (column, value)) in columns.iter().zip(row).enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(&json_string(column));
            out.push_str(": ");
            match value {
                Some(value) => out.push_str(&json_string(value)),
                None => out.push_str("null"),
            }
        }
        out.push('}');
    }
    out.push_str(if rows.is_empty() { "]\n" } else { "\n]\n" });
    out
}

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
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
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out
}

fn truncate(text: &str) -> String {
    if width(text) <= MAX_CELL_WIDTH {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for character in text.chars() {
        let character_width = char_width(character);
        if used + character_width > MAX_CELL_WIDTH - 1 {
            break;
        }
        used += character_width;
        out.push(character);
    }
    out.push('…');
    out
}

fn pad(text: &str, target: usize) -> String {
    let mut out = text.to_owned();
    for _ in width(text)..target {
        out.push(' ');
    }
    out
}

/// Terminal columns: two for East Asian wide characters and most emoji,
/// none for combining marks, one otherwise.
pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn char_width(character: char) -> usize {
    let code = u32::from(character);
    let combining = matches!(code, 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F);
    let wide = matches!(
        code,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    );
    if combining {
        0
    } else if wide {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn tables_align_and_tell_null_from_empty() {
        let rows = vec![
            vec![Some("1".to_owned()), Some(String::new()), None],
            vec![
                Some("22".to_owned()),
                Some("ção".to_owned()),
                Some("日本".to_owned()),
            ],
        ];
        assert_eq!(
            table(&strings(&["id", "name", "note"]), &rows, Style::PLAIN),
            " id | name | note\n\
             ----+------+------\n \
             1  |      | NULL\n \
             22 | ção  | 日本\n\
             (2 rows)\n"
        );
    }

    #[test]
    fn long_and_multiline_values_stay_on_one_line() {
        let long = "x".repeat(150);
        let rows = vec![vec![Some(long), Some("a\nb\tc".to_owned())]];
        let rendered = table(&strings(&["long", "text"]), &rows, Style::PLAIN);
        let row = rendered.lines().nth(2).unwrap();
        assert!(row.starts_with(&format!(" {}… |", "x".repeat(99))));
        assert!(row.ends_with("a\\nb\\tc"));
        assert!(rendered.ends_with("(1 row)\n"));
    }

    #[test]
    fn widths_count_terminal_columns() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本語"), 6);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width("🐘"), 2);
    }

    #[test]
    fn colors_only_when_asked() {
        assert_eq!(Style::PLAIN.red("x"), "x");
        assert_eq!(Style { color: true }.red("x"), "\x1b[31mx\x1b[0m");
        let rows = vec![vec![None]];
        let colored = table(&strings(&["a"]), &rows, Style { color: true });
        assert!(colored.contains("\x1b[2mNULL\x1b[0m"));
    }

    #[test]
    fn json_rows_keep_null_and_escape_strings() {
        let rows = vec![
            vec![Some("1".to_owned()), None],
            vec![Some("2".to_owned()), Some("say \"hi\"\n".to_owned())],
        ];
        assert_eq!(
            json(&strings(&["id", "note"]), &rows),
            "[\n  {\"id\": \"1\", \"note\": null},\n  {\"id\": \"2\", \"note\": \"say \\\"hi\\\"\\n\"}\n]\n"
        );
        assert_eq!(json(&strings(&["id"]), &[]), "[]\n");
    }
}
