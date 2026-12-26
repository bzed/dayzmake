//! This module builds the errors of the crate and adds context to them.
//!
//! Every function of the crate that can fail returns a [`std::io::Error`]. The `error!` macro builds one from a
//! format string. [`ErrorExt::prepend_error`] adds context to a failure (the file, the offset, the object) and keeps
//! the original message below it.
//!
//! [`printable`] escapes the control and bidirectional characters of a name or a text read from a file. An error message then stays
//! on one line and cannot drive the terminal.

#![macro_use]

use std::cmp::min;
use std::fmt::Display;
use std::io::Error;
use std::path::Path;

use peg::error::ParseError;
use peg::str::LineCol;

use crate::preprocess::PreprocessInfo;

#[macro_export]
/// Creates an `std::io::Error` with `ErrorKind::Other` from a formatted message.
macro_rules! error {
    ($($arg:tt)*) => (
        std::io::Error::new(std::io::ErrorKind::Other, format!($($arg)*))
    )
}

/// Extensions on `Result<T, std::io::Error>` for error context.
pub trait ErrorExt<T> {
    /// Prepends `msg` to the error message, keeping the original text.
    ///
    /// # Errors
    ///
    /// Returns the original error with `msg` prepended to its message.
    fn prepend_error<M: AsRef<[u8]> + Display>(self, msg: M) -> Result<T, Error>;
}
impl<T> ErrorExt<T> for Result<T, Error> {
    fn prepend_error<M: AsRef<[u8]> + Display>(self, msg: M) -> Result<T, Error> {
        match self {
            Ok(t) => Ok(t),
            Err(e) => Err(error!("{}\n{}", msg, e)),
        }
    }
}

/// Formats parse errors from the preprocessor with file/line context.
pub(crate) trait PreprocessParseErrorExt<T> {
    /// Formats a preprocess parse error, showing the offending input line.
    ///
    /// # Errors
    ///
    /// Returns the formatted error, or the original `Ok` value.
    fn format_error(self, origin: Option<&Path>, input: &str) -> Result<T, Error>;
}
impl<T> PreprocessParseErrorExt<T> for Result<T, ParseError<LineCol>> {
    fn format_error(self, origin: Option<&Path>, input: &str) -> Result<T, Error> {
        match self {
            Ok(t) => Ok(t),
            Err(pe) => {
                let line_index = pe
                    .location
                    .line
                    .checked_sub(1)
                    .ok_or_else(|| error!("invalid line number {}", pe.location.line))?;
                // Reported 1-based, like config errors; `line_index` is only for the lookup.
                let line_origin = u32::try_from(pe.location.line)
                    .map_err(|_| error!("invalid line number {}", pe.location.line))?;
                let file_origin = match origin {
                    Some(path) => format!("{}:", printable(&path.display().to_string())),
                    None => String::new(),
                };

                let line = input.lines().nth(line_index).unwrap_or("");

                Err(format_parse_error(
                    line,
                    &file_origin,
                    line_origin,
                    pe.location.column,
                    &pe.expected,
                ))
            }
        }
    }
}

/// Formats parse errors from the config parser with file/line context.
pub(crate) trait ConfigParseErrorExt<T> {
    /// Formats a config parse error, showing the offending input line.
    ///
    /// # Errors
    ///
    /// Returns the formatted error, or an error if the error location is out of range.
    fn format_error(self, info: &PreprocessInfo, input: &str) -> Result<T, Error>;
}
impl<T> ConfigParseErrorExt<T> for Result<T, ParseError<LineCol>> {
    fn format_error(self, info: &PreprocessInfo, input: &str) -> Result<T, Error> {
        match self {
            Ok(t) => Ok(t),
            Err(pe) => {
                let (file_origin, line_origin) = source_location(info, pe.location.line)?;

                let line = input
                    .lines()
                    .nth(pe.location.line.saturating_sub(1))
                    .unwrap_or("");

                Err(format_parse_error(
                    line,
                    &file_origin,
                    line_origin,
                    pe.location.column,
                    &pe.expected,
                ))
            }
        }
    }
}

/// The file prefix (`file:` or empty) and the original line number of line `line` (1-based) of the
/// preprocessed input; the one place that maps a preprocessed line to its source, shared by every
/// config error that has a location.
fn source_location(info: &PreprocessInfo, line: usize) -> Result<(String, u32), Error> {
    // line_origins holds one entry per preprocessed line and is empty for an input without lines,
    // so the lookup can fail (handled below); otherwise its length is an upper bound for the
    // parser's 1-based line numbers.
    let idx = min(line, info.line_origins.len()).saturating_sub(1);
    let Some((line_origin, file)) = info.line_origins.get(idx) else {
        return Err(error!("Parse error location out of range: line {line}"));
    };
    let file_origin = match file {
        Some(path) => format!("{}:", printable(&path.display().to_string())),
        None => String::new(),
    };
    Ok((file_origin, *line_origin))
}

/// Gives `message` the `In line <file>:<line>:` context of a parse error, for an error found at byte
/// `offset` of the preprocessed `input` (an error raised from a grammar action, not by the parser).
pub(crate) fn located_error(
    info: &PreprocessInfo,
    input: &str,
    offset: usize,
    message: &Error,
) -> Error {
    // `\n` counts the same for LF and CRLF line ends
    let line = input
        .get(..offset)
        .map_or(0, |head| head.matches('\n').count())
        + 1;
    match source_location(info, line) {
        Ok((file, line_number)) => Error::new(
            message.kind(),
            format!("In line {file}{line_number}:\n\n  {message}"),
        ),
        // no line origin to map to: the message is still more useful without a location than lost
        Err(_) => Error::new(message.kind(), message.to_string()),
    }
}

fn format_parse_error(
    line: &str,
    file: &str,
    line_number: u32,
    column_number: usize,
    expected: &impl Display,
) -> Error {
    let trimmed = line.trim_start();
    // The parser's column counts characters, so every width here is in characters too.
    let stripped = line.chars().count() - trimmed.chars().count();
    let column = column_number.saturating_sub(1);
    let offending = line.chars().nth(column).map_or_else(
        || "\\n".to_string(),
        |c| {
            if c.is_whitespace() && !c.is_ascii() {
                // An invisible token (NBSP, ideographic space) is shown escaped.
                c.escape_unicode().to_string()
            } else {
                printable(&c.to_string())
            }
        },
    );
    // Control characters are escaped for display, so the caret pads by the displayed width.
    let padding = printable_line(
        &trimmed
            .chars()
            .take(column.saturating_sub(stripped))
            .collect::<String>(),
    )
    .chars()
    .count();

    error!(
        "In line {}{}:\n\n  {}\n  {}^\n\nUnexpected token \"{}\", expected: {}",
        file,
        line_number,
        printable_line(trimmed),
        " ".repeat(padding),
        offending,
        expected
    )
}

/// Like [`printable`], but tabs pass through, as they always did in the displayed parse-error line.
fn printable_line(text: &str) -> String {
    text.split('\t')
        .map(printable)
        .collect::<Vec<_>>()
        .join("\t")
}

/// Whether the character can change how a terminal or a page shows the text around it: a control character, a
/// bidirectional control character, a line or paragraph separator, or a character without a width that hides.
#[must_use]
pub fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Makes text from an untrusted file safe to print: the characters of [`is_deceptive`] (escape sequences, line
/// breaks, bell, bidirectional control characters) are written as `\n`, `\u{1b}`, `\u{202e}` and so on, so they
/// cannot drive the terminal or turn the text around.
#[must_use]
pub fn printable(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if is_deceptive(c) {
                c.escape_default().collect::<Vec<char>>()
            } else {
                vec![c]
            }
        })
        .collect()
}
