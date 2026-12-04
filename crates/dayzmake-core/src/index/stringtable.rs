//! Stringtables: the `stringtable.csv` of a PBO maps a key such as `$STR_house` to one text per language.
//!
//! A table is read from its CSV file ([`Stringtable::read_csv`]), and the tables of a source are merged in load
//! order ([`Stringtable::merge`]). [`Stringtable::lookup`] answers a key in one language and [`resolve`] turns the
//! `$STR_` text of a config into the text a player sees.
//!
//! All input is untrusted: an unbalanced quotation mark, a file, cell, column or row over a limit is an error, and
//! the file is then skipped with a warning (see [`read_source`]). The reader takes at most 16 MiB of one file, so
//! that the record buffer of the CSV reader cannot grow with a hostile input.
//!
//! A cell that is not UTF-8 is read as windows-1252, which is what the tools of the game write.
//!
//! # Example
//!
//! The example reads a small `stringtable.csv` and finds one key:
//!
//! ```
//! use std::fs::File;
//!
//! use dayzmake_core::index::stringtable::Stringtable;
//! use dayzmake_core::warning::Warnings;
//!
//! let tmp = tempfile::tempdir()?;
//! let path = tmp.path().join("stringtable.csv");
//! std::fs::write(&path, "Language,English,German\n$STR_house,House,Haus\n")?;
//!
//! let table = Stringtable::read_csv(File::open(&path)?, &mut Warnings::new())?;
//!
//! assert_eq!(table.lookup("$STR_house", "german"), Some("Haus"));
//! assert_eq!(table.lookup("STR_HOUSE", "english"), Some("House"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Error, Read};
use std::path::{Path, PathBuf};

use crate::error::printable;
use crate::pbo::{PBO, TolerantRead};
use crate::warning::{Warning, WarningSink};

/// Most bytes of one `stringtable.csv` that [`Stringtable::read_csv`] takes.
const MAX_BYTES: usize = 16 << 20;

/// Most bytes of one cell (64 KiB).
const MAX_CELL: usize = 64 << 10;

/// Most columns of the header of a table, the key column included.
const MAX_COLUMNS: usize = 64;

/// Most cells of one row, the key cell included.
const MAX_ROW_CELLS: usize = 1024;

/// Most rows of a table, the header not included.
const MAX_ROWS: usize = 1_000_000;

/// The byte order mark of a UTF-8 file.
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// The language [`Stringtable::lookup`] answers with when the named language has no text.
const FALLBACK: &str = "english";

/// The language [`Stringtable::lookup`] answers with last.
const ORIGINAL: &str = "original";

/// The texts of the keys of a stringtable, per language.
///
/// The languages are the columns of the header after the key column, in file order. A key is matched without
/// regard to case and with or without its leading `$`. A table is built with [`Stringtable::read_csv`] and
/// [`Stringtable::merge`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Stringtable {
    /// The language names, lowercase, in header order.
    languages: Vec<String>,
    /// The key, lowercase and without `$`, with its text per language, in the order of `languages`. An empty
    /// text is a cell the table does not have.
    rows: BTreeMap<String, Vec<String>>,
}

impl Stringtable {
    /// An empty table without languages.
    #[must_use]
    pub fn new() -> Stringtable {
        Stringtable::default()
    }

    /// How many keys the table has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// True if the table has no key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The languages of the table, lowercase, in the order of the source files.
    #[must_use]
    pub fn languages(&self) -> &[String] {
        &self.languages
    }

    /// Reads a `stringtable.csv`.
    ///
    /// The header is the key column `Language` and one column per language; a row is a key and one cell per
    /// language. The header line selects the delimiter: a tab when the line has no comma outside quotation marks
    /// and has a tab, otherwise a comma. Cells in quotes hold the delimiter and doubled quotes. A byte order mark
    /// and CRLF line ends are accepted. A row without a key is skipped with a warning, and so is a key that appears
    /// more than once (the last row then wins).
    ///
    /// A row has at most 1 024 cells, the key cell included. A row with more cells than the header is not an
    /// error. The reader raises one `api-stringtable-row` warning for the file, names the first such row, and
    /// ignores the cells after the columns of the header. Mods write a trailing comma and commas in a text that is
    /// not in quotes.
    ///
    /// # Errors
    ///
    /// Returns an error when the file is not CSV the table can use: a cell that starts with a quotation mark and
    /// is still open at the end of the file, a cell over 64 KiB, more than 64 columns, more than 1 000 000 rows,
    /// more than 1 024 cells of a row, more than 16 MiB of input, or a header whose first column is not `Language`.
    pub fn read_csv<R: Read>(
        mut input: R,
        warnings: &mut dyn WarningSink,
    ) -> Result<Stringtable, Error> {
        let bytes = read_bounded(&mut input)?;
        let body = bytes.strip_prefix(&BOM).unwrap_or(&bytes);
        // the CSV reader always finds a parse, so a quotation mark that does not close its cell and a row over the
        // cell limit are checked here, before the reader stores a record
        let delimiter = delimiter_of(header_line(body));
        check_records(body, delimiter)?;
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            // a short row is fine (its missing languages are empty), and so is a long one (warned below)
            .flexible(true)
            .delimiter(delimiter)
            .from_reader(body);
        let mut record = csv::ByteRecord::new();
        if !reader.read_byte_record(&mut record)? {
            return Err(error!("The stringtable is empty."));
        }
        let columns = languages_of(&record)?;
        let mut table = Stringtable::new();
        table.languages = columns.iter().map(|(name, _)| name.clone()).collect();
        let header_cells = record.len();
        let width = columns.len();
        let mut rows = 0usize;
        let mut warned_long_row = false;
        while reader.read_byte_record(&mut record)? {
            rows = rows.saturating_add(1);
            if rows > MAX_ROWS {
                return Err(error!("The stringtable has more than {MAX_ROWS} rows."));
            }
            // a long row reads: a trailing comma and a comma in a text without quotes are common in mods
            if record.len() > header_cells && !warned_long_row {
                warned_long_row = true;
                warnings.warn(Warning::new(
                    Some("api-stringtable-row"),
                    format!(
                        "row {rows} of the stringtable has {} cells; the header has {header_cells}, so the cells after its columns are ignored",
                        record.len()
                    ),
                ));
            }
            if let Some(cell) = record.iter().find(|cell| cell.len() > MAX_CELL) {
                return Err(error!(
                    "A cell of the stringtable is longer than {MAX_CELL} bytes ({} bytes).",
                    cell.len()
                ));
            }
            let Some(cell) = record.get(0) else {
                continue;
            };
            let key = decode(cell);
            let own = key.trim();
            if own.is_empty() {
                warnings.warn(Warning::new(
                    Some("api-stringtable-row"),
                    format!("a row of the stringtable without a key is skipped (row {rows})"),
                ));
                continue;
            }
            let mut texts = Vec::with_capacity(width);
            for (_, column) in &columns {
                texts.push(record.get(*column).map_or_else(String::new, decode));
            }
            if table.rows.insert(normalise_key(own), texts).is_some() {
                warnings.warn(Warning::new(
                    Some("api-stringtable-row"),
                    format!(
                        "the key \"{}\" appears more than once in the stringtable; the last row wins",
                        printable(own)
                    ),
                ));
            }
        }
        Ok(table)
    }

    /// Merges `later` into the table, as the load order does: the text of `later` wins, a text it does not have
    /// stays, and its languages are added at the end.
    pub fn merge(&mut self, later: Stringtable) {
        let mut columns: Vec<usize> = Vec::with_capacity(later.languages.len());
        for language in &later.languages {
            let at = if let Some(at) = self.languages.iter().position(|own| own == language) {
                at
            } else {
                self.languages.push(language.clone());
                self.languages.len().saturating_sub(1)
            };
            columns.push(at);
        }
        let width = self.languages.len();
        for (key, texts) in later.rows {
            let row = self.rows.entry(key).or_default();
            row.resize(width, String::new());
            for (at, text) in texts.into_iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                if let Some(&column) = columns.get(at)
                    && let Some(slot) = row.get_mut(column)
                {
                    *slot = text;
                }
            }
        }
    }

    /// The text of `key` in `language`.
    ///
    /// The key matches with or without its leading `$`, in any case. A language that the table does not have, or
    /// whose cell is empty, answers with `english`, then with `original`. The answer is `None` when no language
    /// has a text.
    #[must_use]
    pub fn lookup(&self, key: &str, language: &str) -> Option<&str> {
        let row = self.rows.get(&normalise_key(key))?;
        let wanted = language.trim().to_lowercase();
        for name in [wanted.as_str(), FALLBACK, ORIGINAL] {
            if let Some(at) = self.languages.iter().position(|own| own == name)
                && let Some(text) = row.get(at)
                && !text.is_empty()
            {
                return Some(text);
            }
        }
        None
    }
}

/// The text a player sees for `text`: the text of `language` when `text` is a key of `table`, otherwise `text`
/// itself.
///
/// A key starts with `$` (`$STR_house`). Any other text, and a key the table does not have, comes back unchanged.
#[must_use]
pub fn resolve<'a>(table: &'a Stringtable, text: &'a str, language: &str) -> &'a str {
    if !text.starts_with('$') {
        return text;
    }
    table.lookup(text, language).unwrap_or(text)
}

/// The stringtable of a source: its `stringtable.csv` files, merged in the order of `pbos`.
///
/// `pbos` are the files of the source in load order, as `(file, name relative to the source, `/`-separated)`, the
/// same list [`build_source`](crate::index::config::build_source) takes. A file that cannot be read is skipped
/// with a warning, and the other files are still merged.
pub fn read_source(pbos: &[(PathBuf, String)], warnings: &mut dyn WarningSink) -> Stringtable {
    let mut table = Stringtable::new();
    for (path, _) in pbos {
        for (entry, data) in entries_with_data(path, warnings) {
            match Stringtable::read_csv(&data[..], warnings) {
                Ok(one) => table.merge(one),
                Err(why) => warnings.warn(
                    Warning::new(
                        Some("api-bad-stringtable"),
                        format!("skipping the stringtable {entry}: {why}"),
                    )
                    .in_file(printable(&path.display().to_string())),
                ),
            }
        }
    }
    table
}

/// True if `name` is the name of a stringtable entry (`stringtable.csv`, any case, any folder).
pub(super) fn is_stringtable(name: &str) -> bool {
    name.rsplit(['\\', '/'])
        .next()
        .is_some_and(|file| file.eq_ignore_ascii_case("stringtable.csv"))
}

/// The `stringtable.csv` entries of one PBO with their data, in file order.
fn entries_with_data(path: &Path, warnings: &mut dyn WarningSink) -> Vec<(String, Vec<u8>)> {
    let shown = printable(&path.display().to_string());
    let mut out = Vec::new();
    let Ok(mut file) = File::open(path) else {
        warnings.warn(
            Warning::new(
                Some("api-bad-stringtable"),
                "cannot read the stringtable: the PBO cannot be opened",
            )
            .in_file(shown),
        );
        return out;
    };
    let selection = PBO::read_entries_tolerant(
        &mut file,
        is_stringtable,
        &TolerantRead::new(u64::try_from(MAX_BYTES).unwrap_or(u64::MAX)),
    );
    let selection = match selection {
        Ok(selection) => selection,
        Err(why) => {
            warnings.warn(
                Warning::new(
                    Some("api-bad-stringtable"),
                    format!("cannot read the stringtable: {why}"),
                )
                .in_file(shown),
            );
            return out;
        }
    };
    for entry in selection.into_entries() {
        let name = entry.name().to_string();
        match entry.into_data() {
            Ok(data) => out.push((name, data)),
            Err(why) => warnings.warn(
                Warning::new(
                    Some("api-bad-stringtable"),
                    format!("skipping the stringtable {name}: {why}"),
                )
                .in_file(shown.clone()),
            ),
        }
    }
    out
}

/// The languages of a header record with their column, lowercase and without the key column.
///
/// A header cell without a name is a column without a language, and the other languages keep the column of
/// their own header cell.
fn languages_of(record: &csv::ByteRecord) -> Result<Vec<(String, usize)>, Error> {
    if record.len() > MAX_COLUMNS {
        return Err(error!(
            "The header of the stringtable has {} columns; a table has at most {MAX_COLUMNS}.",
            record.len()
        ));
    }
    let mut languages = Vec::new();
    for (at, cell) in record.iter().enumerate() {
        if cell.len() > MAX_CELL {
            return Err(error!(
                "A cell of the header is longer than {MAX_CELL} bytes ({} bytes).",
                cell.len()
            ));
        }
        let name = decode(cell).trim().to_lowercase();
        if at == 0 {
            if name != "language" {
                return Err(error!(
                    "The first column of the header is \"{}\", not \"Language\".",
                    printable(&name)
                ));
            }
        } else if !name.is_empty() {
            languages.push((name, at));
        }
    }
    if languages.is_empty() {
        return Err(error!(
            "The header of the stringtable has no language column."
        ));
    }
    Ok(languages)
}

/// The text of a cell: UTF-8, or windows-1252 when it is not UTF-8.
fn decode(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        text.to_string()
    } else {
        let (text, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
        text.into_owned()
    }
}

/// The key as the table stores it: without the leading `$`, lowercase.
fn normalise_key(key: &str) -> String {
    key.trim()
        .strip_prefix('$')
        .unwrap_or(key.trim())
        .to_lowercase()
}

/// The first line of `body`: the bytes before the first `\r` or `\n`.
fn header_line(body: &[u8]) -> &[u8] {
    body.split(|&byte| byte == b'\r' || byte == b'\n')
        .next()
        .unwrap_or_default()
}

/// The delimiter that `header` selects: a tab when the line has no comma outside quotation marks and has a tab,
/// otherwise a comma.
///
/// Some mods write a `stringtable.csv` with tabs between the cells. The header of a comma file always has a comma
/// outside quotation marks, so a tab in a text of such a file does not select the tab.
fn delimiter_of(header: &[u8]) -> u8 {
    let mut quoted = false;
    let mut has_tab = false;
    for &byte in header {
        match byte {
            b'"' => quoted = !quoted,
            b'\t' => has_tab = true,
            b',' if !quoted => return b',',
            _ => {}
        }
    }
    if has_tab { b'\t' } else { b',' }
}

/// True if `byte` ends a cell of a file with `delimiter`: the delimiter or the end of a line.
fn ends_cell(byte: u8, delimiter: u8) -> bool {
    byte == delimiter || byte == b'\r' || byte == b'\n'
}

/// Checks the limits of the input that the CSV reader does not report: an open cell in quotes, and a record over
/// the cell limit.
///
/// The scan follows the rules of the CSV reader of a file with `delimiter`: a quotation mark in the middle of an
/// unquoted cell is a character of the text, a doubled quotation mark inside a quoted cell is a quotation mark of
/// the text, and text after the closing quotation mark of a cell belongs to that cell (mods write cells such as
/// `""Text"`). A newline inside a quoted cell does not end the record.
///
/// The CSV reader closes a cell that is still open at the end of the input without an error, and it stores one
/// `usize` for each cell of a record, so both checks run before it reads a record.
///
/// # Errors
///
/// Returns an error for a cell that starts with a quotation mark and is still open at the end of the input, and for
/// a record with more than [`MAX_ROW_CELLS`] cells.
fn check_records(body: &[u8], delimiter: u8) -> Result<(), Error> {
    /// Where the scan is in the input.
    enum At {
        /// The start of a cell: the start of the input or of a record, or the byte after a delimiter.
        CellStart,
        /// Inside a cell that does not start with a quotation mark. A quotation mark here is text.
        Text,
        /// Inside a cell that starts with a quotation mark.
        Quoted,
        /// After a quotation mark of a cell in quotes: the cell ends here, the mark is doubled, or text follows.
        AfterQuote,
    }

    let mut at = At::CellStart;
    // the first cell of the first record
    let mut cells = 1usize;
    for &byte in body {
        let in_quotes = matches!(at, At::Quoted);
        at = match at {
            // the start of a cell, and a quotation mark after the closing one of a cell: the mark is doubled, or
            // text follows it and belongs to the cell
            At::CellStart | At::AfterQuote => match byte {
                b'"' => At::Quoted,
                b if ends_cell(b, delimiter) => At::CellStart,
                _ => At::Text,
            },
            At::Text => match byte {
                b if ends_cell(b, delimiter) => At::CellStart,
                _ => At::Text,
            },
            At::Quoted => {
                if byte == b'"' {
                    At::AfterQuote
                } else {
                    At::Quoted
                }
            }
        };
        // a delimiter and a newline of a cell in quotes are characters of its text
        if in_quotes {
            continue;
        }
        if byte == delimiter {
            cells = cells.saturating_add(1);
            if cells > MAX_ROW_CELLS {
                return Err(error!(
                    "A row of the stringtable has more than {MAX_ROW_CELLS} cells."
                ));
            }
        } else if byte == b'\r' || byte == b'\n' {
            // the record ends here
            cells = 1;
        }
    }
    if matches!(at, At::Quoted) {
        return Err(error!("A quotation mark of the stringtable is not closed."));
    }
    Ok(())
}

/// At most [`MAX_BYTES`] of `input`.
fn read_bounded<R: Read>(input: &mut R) -> Result<Vec<u8>, Error> {
    let limit = u64::try_from(MAX_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    input.by_ref().take(limit).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(error!(
            "The stringtable is too large (more than {MAX_BYTES} bytes)."
        ));
    }
    Ok(bytes)
}
