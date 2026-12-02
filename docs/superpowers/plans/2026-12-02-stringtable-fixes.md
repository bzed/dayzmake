# Stringtable reader fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the two bugs found in the review of the stringtable reader (`dayzmake_core::index::stringtable`, PR #136):
issues #138 and #139.

**Architecture:** Both fixes are local to `crates/dayzmake-core/src/index/stringtable.rs`. No public API changes.

**Tech Stack:** Rust 1.99, the `csv` crate (already a dependency of the feature `index`).

## Global Constraints

- All of `AGENTS.md` applies. Test first; `make check` passes per commit.
- Commit messages name the issue without a closing keyword in a commit that does not fix it.

### Task 1: an empty language name in the header does not shift the columns (#138)

**Files:** Modify `crates/dayzmake-core/src/index/stringtable.rs`; Test `crates/dayzmake-core/tests/index_stringtable.rs`

- [ ] **Step 1:** test `an_empty_header_cell_does_not_shift_the_languages`: header `"Language","original","","english"`,
  row `"STR_a","A orig","x","A"` → `lookup("STR_a", "english") == Some("A")`. Run → FAIL (gives `x`).
- [ ] **Step 2:** keep the column index of each language (`languages_of` returns `(name, column)`); read the row cell at
  that column. Run → PASS.
- [ ] **Step 3: Commit** `fix: an empty stringtable header cell does not shift the languages (#138)`.

### Task 2: a quotation mark inside an unquoted cell reads (#139)

**Files:** Modify `crates/dayzmake-core/src/index/stringtable.rs`; Test `crates/dayzmake-core/tests/index_stringtable.rs`

- [ ] **Step 1:** test `a_quote_inside_an_unquoted_cell_reads`: row `STR_size,12" pipe,12" pipe` (one `"` per cell, three in
  the file with a quoted header) → reads, `lookup("STR_size", "english") == Some("12\" pipe")`. The unclosed-quote case
  of `a_broken_stringtable_is_skipped_with_a_warning` must stay an error. Run → FAIL.
- [ ] **Step 2:** replace the raw parity count by a check of the parse: only a quoted field that is still open at the end
  of the input is an error (for example with `csv_core::Reader` state, or by counting only the quotation marks that open
  a field at its first byte and their closing partners). Run → PASS; fuzz `stringtable_read` 60 s.
- [ ] **Step 3: Commit** `fix: a quotation mark inside an unquoted stringtable cell reads (#139)`.

### Task 3: a row with more cells than the header reads (#140)

Found by reading the stringtables of 463 installed workshop mods: 9 mods lose all strings because one row has more
cells than the header (a trailing comma, or unquoted commas in a text). This replaces the rule of the first plan that
such a row is an error.

**Files:** Modify `crates/dayzmake-core/src/index/stringtable.rs`, `docs/book/src/reference/warnings.md` (section
`api-stringtable-row`); Test `crates/dayzmake-core/tests/index_stringtable.rs`

- [ ] **Step 1:** test `a_row_with_more_cells_than_the_header_reads`: header with 2 languages, one row with a trailing
  comma and one with two extra cells → the table reads, the texts of the languages are right, and exactly one
  `api-stringtable-row` warning names the first such row. Change the "more cells than the header" case of
  `a_broken_stringtable_is_skipped_with_a_warning` to expect this. Run → FAIL.
- [ ] **Step 2:** ignore the cells after the header's columns; warn once for each file. Keep the 64-column and the cell
  limits as errors. Update the `read_csv` rustdoc and the warning section in the book. Run → PASS.
- [ ] **Step 3: Commit** `fix: a stringtable row with more cells than the header reads (#140)`.

### Task 4: a tab-separated stringtable reads (#141)

Found in the same scan: 6 mods ship a `stringtable.csv` with tabs between the cells.

**Files:** Modify `crates/dayzmake-core/src/index/stringtable.rs`; Test `crates/dayzmake-core/tests/index_stringtable.rs`;
seed `fuzz/corpus/stringtable_read/tabs.csv`

- [ ] **Step 1:** test `a_tab_separated_stringtable_reads`: `language\toriginal\tenglish\nSTR_a\tA orig\tA\n` →
  `lookup("STR_a", "english") == Some("A")`; a comma file whose texts contain tabs still reads with commas. Run → FAIL.
- [ ] **Step 2:** choose the delimiter from the header line: tab if the line has no comma outside quotation marks and has
  a tab, else comma. The quotation-mark scan uses the same delimiter. Run → PASS; add the seed; fuzz 60 s.
- [ ] **Step 3: Commit** `fix: a tab-separated stringtable reads (#141)`.

### Task 5 (queued, not in the first PR): a row of only delimiters does not grow the record (#142)

**Files:** Modify `crates/dayzmake-core/src/index/stringtable.rs`; Test `crates/dayzmake-core/tests/index_stringtable.rs`

- [ ] **Step 1:** test `a_row_of_only_delimiters_is_an_error`: a header with 2 languages and a row of 2 000 000 commas
  → `Err` naming the cell limit; run the RED test under a memory cap (`systemd-run --user --scope -p MemoryMax=…`).
- [ ] **Step 2:** count the cells of each row outside quotation marks before the CSV reader reads it (the
  `unclosed_quote` scan with the delimiter), and reject a row with more than 1024 cells. Run → PASS; fuzz 60 s.
- [ ] **Step 3: Commit** `fix: a stringtable row of only delimiters is an error, not a large record (#142)`.
