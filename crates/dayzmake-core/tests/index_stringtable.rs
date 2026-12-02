//! The `index` feature: the stringtable of a source, read from the `stringtable.csv` files of its PBOs.
#![cfg(feature = "index")]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use dayzmake_core::index::config::stringtable_files;
use dayzmake_core::index::stringtable::{Stringtable, read_source, resolve};
use dayzmake_core::warning::Warnings;

#[path = "support/mod.rs"]
mod support;

/// The languages of `table`, in file order.
fn languages(table: &Stringtable) -> Vec<&str> {
    table.languages().iter().map(String::as_str).collect()
}

/// A vanilla-like stringtable: the key column, then three languages.
const VANILLA: &str = "\"Language\",\"original\",\"english\",\"german\"\n\
                       \"STR_house\",\"Haus orig\",\"House\",\"Haus\"\n";

/// A key is found with and without `$`, in any case, and a missing language falls back to `english`, then
/// to `original`.
#[test]
fn english_is_found_by_key_without_dollar() {
    let mut warnings = Warnings::new();
    let table = Stringtable::read_csv(VANILLA.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(table.lookup("$str_HOUSE", "english"), Some("House"));
    // `czech` is not in the header: `english` answers
    assert_eq!(table.lookup("STR_house", "czech"), Some("House"));
    assert_eq!(table.lookup("STR_house", "german"), Some("Haus"));
    assert_eq!(table.lookup("STR_house", "original"), Some("Haus orig"));
    assert_eq!(table.lookup("STR_barn", "english"), None);
    assert_eq!(languages(&table), ["original", "english", "german"]);
    assert_eq!(table.len(), 1);
    assert_eq!(warnings.warnings(), []);

    // an empty cell is not an answer, so `english` falls through to `original`
    let sparse = "\"Language\",\"original\",\"english\"\n\"STR_a\",\"Orig\",\"\"\n";
    let table = Stringtable::read_csv(sparse.as_bytes(), &mut warnings).expect("the table reads");
    assert_eq!(table.lookup("STR_a", "english"), Some("Orig"));
    assert_eq!(table.lookup("STR_a", "german"), Some("Orig"));

    // `resolve` leaves everything but a found key alone
    assert_eq!(resolve(&table, "$STR_a", "english"), "Orig");
    assert_eq!(resolve(&table, "$STR_b", "english"), "$STR_b");
    assert_eq!(resolve(&table, "no key", "english"), "no key");
}

/// The table of a later PBO is merged over the earlier one: a cell it has wins, a cell it does not have is
/// kept, and its new languages are added.
#[test]
fn a_later_table_wins() {
    let mut warnings = Warnings::new();
    let earlier = "\"Language\",\"original\",\"english\",\"german\"\n\
                   \"STR_house\",\"Haus orig\",\"House\",\"Haus\"\n\
                   \"STR_barn\",\"Scheune orig\",\"Barn\",\"Scheune\"\n";
    let later = "\"Language\",\"original\",\"french\"\n\
                 \"STR_house\",\"Maison orig\",\"Maison\"\n\
                 \"STR_tree\",\"Arbre\",\"Arbre\"\n";
    let mut table =
        Stringtable::read_csv(earlier.as_bytes(), &mut warnings).expect("the table reads");
    let over = Stringtable::read_csv(later.as_bytes(), &mut warnings).expect("the table reads");
    table.merge(over);

    assert_eq!(table.lookup("STR_house", "original"), Some("Maison orig"));
    assert_eq!(table.lookup("STR_house", "english"), Some("House"));
    assert_eq!(table.lookup("STR_house", "german"), Some("Haus"));
    assert_eq!(table.lookup("STR_house", "french"), Some("Maison"));
    assert_eq!(table.lookup("STR_barn", "german"), Some("Scheune"));
    assert_eq!(table.lookup("STR_tree", "french"), Some("Arbre"));
    assert_eq!(
        languages(&table),
        ["original", "english", "german", "french"]
    );
    assert_eq!(table.len(), 3);
    assert_eq!(warnings.warnings(), []);
}

/// A cell in quotes holds a comma and a doubled quote.
#[test]
fn quoted_cells_with_commas_and_doubled_quotes_read() {
    let mut warnings = Warnings::new();
    let csv = "\"Language\",\"original\",\"english\"\n\
               \"STR_greet\",\"Hallo, Welt\",\"He said \"\"hi\"\", twice\"\n";
    let table = Stringtable::read_csv(csv.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(table.lookup("STR_greet", "original"), Some("Hallo, Welt"));
    assert_eq!(
        table.lookup("STR_greet", "english"),
        Some("He said \"hi\", twice")
    );
    assert_eq!(warnings.warnings(), []);
}

/// The file name of a PBO that holds `text` as its `stringtable.csv`, under `name` in `dir`.
fn stringtable_pbo(dir: &Path, name: &str, text: &str) -> (PathBuf, String) {
    let path = dir.join(name);
    let bytes = support::raw_pbo(&[("stringtable.csv", text.as_bytes())], &[("prefix", "x")]);
    fs::write(&path, bytes).expect("the PBO file is written");
    (path, name.to_string())
}

/// A quotation mark in the middle of a cell without quotation marks is a character of the text, not the start
/// of a cell in quotes.
#[test]
fn a_quote_inside_an_unquoted_cell_reads() {
    let mut warnings = Warnings::new();
    let csv = "\"Language\",\"original\",\"english\",\"german\"\n\
               STR_size,12\" pipe,12\" pipe,12\" pipe\n";
    let table = Stringtable::read_csv(csv.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english", "german"]);
    assert_eq!(table.lookup("STR_size", "original"), Some("12\" pipe"));
    assert_eq!(table.lookup("STR_size", "english"), Some("12\" pipe"));
    assert_eq!(table.lookup("STR_size", "german"), Some("12\" pipe"));
    assert_eq!(warnings.warnings(), []);
}

/// A stringtable that cannot be read is an error of its own, and the index build warns and merges the other
/// files.
#[test]
fn a_broken_stringtable_is_skipped_with_a_warning() {
    let mut warnings = Warnings::new();
    // a quotation mark that is not closed
    // a quoted cell that is still open at the end of the file
    let unbalanced = "\"Language\",\"original\",\"english\"\n\"STR_a\",\"A,B\n";
    let error = Stringtable::read_csv(unbalanced.as_bytes(), &mut warnings)
        .expect_err("the quotation mark is not closed");
    assert!(
        error.to_string().contains("quotation mark"),
        "the error names the quotation mark: {error}"
    );
    // a cell over the cell limit
    let huge = format!(
        "\"Language\",\"original\",\"english\"\n\"STR_a\",\"A\",\"{}\"\n",
        "x".repeat(70 * 1024)
    );
    let error =
        Stringtable::read_csv(huge.as_bytes(), &mut warnings).expect_err("the cell is too long");
    assert!(
        error.to_string().contains("cell"),
        "the error names the cell limit: {error}"
    );
    // more cells than the header: the row reads, and the extra cells are ignored
    let extra = "\"Language\",\"original\",\"english\"\n\"STR_a\",\"A\",\"B\",\"C\"\n";
    let mut extra_warnings = Warnings::new();
    let table = Stringtable::read_csv(extra.as_bytes(), &mut extra_warnings)
        .expect("a row with more cells than the header reads");
    assert_eq!(table.lookup("STR_a", "english"), Some("B"));
    assert_eq!(extra_warnings.warnings().len(), 1);
    assert_eq!(warnings.warnings(), []);

    // the index build of a source: the good PBO is merged, the broken one is a warning
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let pbos = vec![
        stringtable_pbo(tmp.path(), "a_good.pbo", VANILLA),
        stringtable_pbo(tmp.path(), "b_broken.pbo", unbalanced),
        stringtable_pbo(
            tmp.path(),
            "c_good.pbo",
            "\"Language\",\"english\"\n\"STR_barn\",\"Barn\"\n",
        ),
    ];
    let table = read_source(&pbos, &mut warnings);

    assert_eq!(table.lookup("STR_house", "english"), Some("House"));
    assert_eq!(table.lookup("STR_barn", "english"), Some("Barn"));
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let first = raised.first().expect("the warning");
    assert_eq!(first.name, Some("api-bad-stringtable"));
    assert!(
        first
            .file
            .as_deref()
            .is_some_and(|f| f.ends_with("b_broken.pbo")),
        "the warning names the PBO: {first:?}"
    );
}

/// A byte order mark and CRLF line ends are accepted.
#[test]
fn bom_and_crlf_are_accepted() {
    let mut warnings = Warnings::new();
    let csv = "\u{feff}\"Language\",\"original\",\"english\"\r\n\
               \"STR_house\",\"Haus orig\",\"House\"\r\n\
               \"STR_barn\",\"Scheune orig\",\"Barn\"\r\n";
    let table = Stringtable::read_csv(csv.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english"]);
    assert_eq!(table.lookup("STR_house", "english"), Some("House"));
    // `german` is not a column here: `english` answers
    assert_eq!(table.lookup("STR_barn", "german"), Some("Barn"));
    assert_eq!(warnings.warnings(), []);
}

/// A cell that is not UTF-8 is read as windows-1252, which is what the tools of the game write.
#[test]
fn a_windows_1252_cell_reads() {
    let mut warnings = Warnings::new();
    let csv = b"\"Language\",\"original\",\"english\"\n\"STR_cafe\",\"Caf\xe9\",\"Caf\xe9\"\n";
    let table = Stringtable::read_csv(&csv[..], &mut warnings).expect("the table reads");
    assert_eq!(table.lookup("STR_cafe", "english"), Some("Café"));
}

/// The listing of the `stringtable.csv` entries of a source, in load order, and the limits of the reader.
#[test]
fn stringtable_files_lists_the_entries_of_a_source() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let mut warnings = Warnings::new();
    let nested = support::raw_pbo(
        &[
            ("data/stringtable.csv", b"\"Language\",\"english\"\n"),
            ("readme.txt", b"text"),
            ("StringTable.CSV", b"\"Language\",\"english\"\n"),
        ],
        &[("prefix", "x")],
    );
    let nested_path = tmp.path().join("b_nested.pbo");
    fs::write(&nested_path, nested).expect("the PBO file is written");
    let unreadable = tmp.path().join("c_junk.pbo");
    fs::write(&unreadable, b"not a PBO").expect("the junk file is written");
    let pbos = vec![
        stringtable_pbo(tmp.path(), "a_plain.pbo", VANILLA),
        (nested_path, "b_nested.pbo".to_string()),
        (unreadable, "c_junk.pbo".to_string()),
    ];

    let files = stringtable_files("mod", &pbos, &mut warnings);
    let listed: Vec<(&str, &str)> = files
        .iter()
        .map(|(pbo, entry)| (pbo.pbo.as_str(), entry.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("a_plain.pbo", "stringtable.csv"),
            ("b_nested.pbo", "data/stringtable.csv"),
            ("b_nested.pbo", "StringTable.CSV"),
        ]
    );
    assert!(files.iter().all(|(pbo, _)| pbo.source == "mod"));
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(
        raised.first().expect("the warning").name,
        Some("api-bad-stringtable")
    );
}

/// The reader stops at its column, cell, row and byte limits.
#[test]
fn the_limits_are_enforced() {
    let mut warnings = Warnings::new();
    // more columns than the header may have
    let header: Vec<String> = std::iter::once("\"Language\"".to_string())
        .chain((0..64).map(|i| format!("\"lang{i}\"")))
        .collect();
    let wide = format!("{}\n", header.join(","));
    assert!(Stringtable::read_csv(wide.as_bytes(), &mut warnings).is_err());

    // more rows than a table may have (the file limit does not stop this one first)
    let mut rows = String::with_capacity(16 * 1_000_001);
    rows.push_str("\"Language\",\"english\"\n");
    for i in 0..=1_000_000 {
        writeln!(rows, "\"{i}\",\"b\"").expect("a String takes the text");
    }
    let error =
        Stringtable::read_csv(rows.as_bytes(), &mut warnings).expect_err("there are too many rows");
    assert!(
        error.to_string().contains("row"),
        "the error names the row limit: {error}"
    );

    // a file over the byte limit
    let large = "x".repeat(17 * 1024 * 1024);
    let error =
        Stringtable::read_csv(large.as_bytes(), &mut warnings).expect_err("the file is too large");
    assert!(
        error.to_string().contains("too large"),
        "the error names the size limit: {error}"
    );
    assert_eq!(warnings.warnings(), []);
}

/// A row with fewer cells than the header reads: the missing languages are empty and fall back to `english`.
#[test]
fn a_short_row_reads_with_empty_languages() {
    let text = "\"Language\",\"original\",\"english\",\"german\"\n\
                \"STR_short\",\"Kurz orig\",\"Short\"\n\
                \"STR_house\",\"Haus orig\",\"House\",\"Haus\"\n";
    let mut warnings = Warnings::new();
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(table.lookup("STR_short", "german"), Some("Short"));
    assert_eq!(table.lookup("STR_house", "german"), Some("Haus"));
    assert_eq!(table.len(), 2);
}

/// A row with more cells than the header reads: the cells after the columns of the header are ignored, and one
/// warning for each file names the first such row.
#[test]
fn a_row_with_more_cells_than_the_header_reads() {
    let text = "\"Language\",\"original\",\"english\"\n\
                \"STR_a\",\"A orig\",\"A\",\n\
                \"STR_b\",\"B orig\",\"B\",\"x\",\"y\"\n";
    let mut warnings = Warnings::new();
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english"]);
    assert_eq!(table.lookup("STR_a", "original"), Some("A orig"));
    assert_eq!(table.lookup("STR_a", "english"), Some("A"));
    assert_eq!(table.lookup("STR_b", "original"), Some("B orig"));
    assert_eq!(table.lookup("STR_b", "english"), Some("B"));
    assert_eq!(table.len(), 2);
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let first = raised.first().expect("the warning");
    assert_eq!(first.name, Some("api-stringtable-row"));
    assert!(
        first.message.contains("row 1"),
        "the warning names the first such row: {first:?}"
    );
}

/// A row of only delimiters is an error, not a record of a few million cells: each cell costs a `usize` of the CSV
/// reader, so a row grows about 8 bytes for each byte of the input.
#[test]
fn a_row_of_only_delimiters_is_an_error() {
    let mut warnings = Warnings::new();
    let mut text = String::from("\"Language\",\"original\",\"english\"\n");
    text.push_str(&",".repeat(2_000_000));
    text.push('\n');
    let error = Stringtable::read_csv(text.as_bytes(), &mut warnings)
        .expect_err("a row of only delimiters is an error");

    assert!(
        error.to_string().contains("1024"),
        "the error names the cell limit: {error}"
    );
    assert_eq!(warnings.warnings(), []);
}

/// Commas inside a cell in quotes are not cells: a cell of 2000 commas reads.
#[test]
fn commas_inside_quotes_are_not_cells() {
    let mut warnings = Warnings::new();
    let inside = ",".repeat(2000);
    let text = format!("\"Language\",\"original\",\"english\"\n\"STR_a\",\"{inside}\",\"A\"\n");
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(table.lookup("STR_a", "original"), Some(inside.as_str()));
    assert_eq!(table.lookup("STR_a", "english"), Some("A"));
    assert_eq!(warnings.warnings(), []);
}

/// A row with the most cells a row may have reads, and one cell more is an error.
#[test]
fn a_row_of_1024_cells_reads() {
    let mut warnings = Warnings::new();
    let text = format!(
        "\"Language\",\"original\",\"english\"\n\"STR_a\",\"A orig\",\"A\"{}\n",
        ",\"x\"".repeat(1021)
    );
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(table.lookup("STR_a", "original"), Some("A orig"));
    assert_eq!(table.lookup("STR_a", "english"), Some("A"));
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");

    // one cell more than the limit
    let text = format!(
        "\"Language\",\"original\",\"english\"\n\"STR_a\",\"A orig\",\"A\"{}\n",
        ",\"x\"".repeat(1022)
    );
    let error = Stringtable::read_csv(text.as_bytes(), &mut warnings)
        .expect_err("1025 cells of a row are too many");
    assert!(
        error.to_string().contains("1024"),
        "the error names the cell limit: {error}"
    );
}

/// A file whose cells are separated by tabs reads: the header line selects the delimiter. A comma file whose texts
/// contain tabs keeps the comma.
#[test]
fn a_tab_separated_stringtable_reads() {
    let mut warnings = Warnings::new();
    let text = "language\toriginal\tenglish\nSTR_a\tA orig\tA\n";
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english"]);
    assert_eq!(table.lookup("STR_a", "original"), Some("A orig"));
    assert_eq!(table.lookup("STR_a", "english"), Some("A"));
    assert_eq!(warnings.warnings(), []);

    // a tab in a text of a comma file is a character of the text
    let text = "\"Language\",\"original\",\"english\"\n\
                \"STR_a\",\"A\torig\",\"A\twith\ttabs\"\n";
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english"]);
    assert_eq!(table.lookup("STR_a", "original"), Some("A\torig"));
    assert_eq!(table.lookup("STR_a", "english"), Some("A\twith\ttabs"));
    assert_eq!(warnings.warnings(), []);
}

/// An empty header cell is a column without a language: the languages after it keep the column of their own
/// header cell.
#[test]
fn an_empty_header_cell_does_not_shift_the_languages() {
    let mut warnings = Warnings::new();
    let text = "\"Language\",\"original\",\"\",\"english\"\n\
                \"STR_a\",\"A orig\",\"x\",\"A\"\n";
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");

    assert_eq!(languages(&table), ["original", "english"]);
    assert_eq!(table.lookup("STR_a", "original"), Some("A orig"));
    assert_eq!(table.lookup("STR_a", "english"), Some("A"));
    assert_eq!(warnings.warnings(), []);
}

/// A cell that starts with a doubled quotation mark and has text after it reads, as a mod on the workshop writes it:
/// only a quoted cell that is still open at the end of the file is an error.
#[test]
fn text_after_a_closing_quotation_mark_reads() {
    let text = "\"Language\",\"original\",\"english\",\"german\"\n\
                \"STR_logout\",\"Logout\",\"Logout\",\"\"Anmeldung ist hier gesperrt.\"\n";
    let mut warnings = Warnings::new();
    let table = Stringtable::read_csv(text.as_bytes(), &mut warnings).expect("the table reads");
    assert_eq!(table.lookup("STR_logout", "english"), Some("Logout"));
    let german = table.lookup("STR_logout", "german").expect("a german text");
    assert!(german.starts_with("Anmeldung"), "{german}");
}
