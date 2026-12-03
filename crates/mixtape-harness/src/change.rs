//! What a pure format returns: the file stays, gets new bytes, or goes.

/// The outcome of rendering one harness file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The file already holds what Mixtape wants. Don't touch it.
    Unchanged,
    /// Write these bytes in place of the current file (or create it).
    Write(Vec<u8>),
    /// Delete the file: Mixtape created it, and nothing is left in it.
    Remove,
}

/// The current file can't be updated safely, so Mixtape leaves it alone.
///
/// Messages say where (line and column), never what the file holds there: the file is the
/// owner's, and a line of it can hold a key.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("the file isn't valid JSON at line {}, column {}", .0.line(), .0.column())]
    InvalidJson(#[from] serde_json::Error),
    #[error("the file isn't valid JSONC: expected {expected} at line {line}, column {column}")]
    InvalidJsonc {
        line: usize,
        column: usize,
        expected: &'static str,
    },
    #[error("the file isn't valid TOML at line {line}, column {column}")]
    InvalidToml { line: usize, column: usize },
    #[error("the file isn't UTF-8 text")]
    NotText(#[from] std::str::Utf8Error),
    #[error("expected {expected} at {at}")]
    UnexpectedShape { at: String, expected: &'static str },
}

/// A TOML parse error as a place in `text`.
pub(crate) fn toml_error(text: &str, e: &toml_edit::TomlError) -> FormatError {
    let at = e.span().map_or(0, |s| s.start).min(text.len());
    let before = &text[..text.floor_char_boundary(at)];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    FormatError::InvalidToml { line, column }
}

/// The setting at `at` isn't `expected`.
pub(crate) fn shape(at: &str, expected: &'static str) -> FormatError {
    FormatError::UnexpectedShape {
        at: at.to_owned(),
        expected,
    }
}
