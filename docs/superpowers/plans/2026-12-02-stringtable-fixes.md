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
