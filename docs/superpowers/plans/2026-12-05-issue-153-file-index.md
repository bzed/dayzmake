# Issue #153: File Index, Path Lookup and Batched Reads — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake-core` (feature `index`) lists every PBO entry of an install or a mod, resolves a game path across
the game and the mods, reads many entries with one header read per PBO, and caches the file index.

**Architecture:** A new module `crates/dayzmake-core/src/index/files.rs` takes over the walk of
`index/models.rs` (addons folders, PBO headers, limits, safe names, sorting) and generalises it with an extension
filter. `models` and `models::read_entry` become thin wrappers that keep their types and warning names. A
`FileLookup` resolves paths over sources in load order with the engine rule that Task 1 verifies. `read_entries`
groups the entries by PBO and uses `PBO::read_entries_tolerant`. `FileIndex` is the `Cacheable` form.

**Tech Stack:** Rust 1.99, edition 2024; existing `serde`, `PBO::read_headers`, `PBO::read_entries_tolerant`,
`index::cache`. No new dependency.

**Spec:** GitHub issue bzed/dayzmake#153 (title "index: a file index for every entry …"). The user added
(2026-12-05): every #153 feature is in `dayzmake-core`, not only in the CLI.

## Global Constraints

- All new API is in `dayzmake-core` under the `index` feature, additive. `models`, `ModelEntry`,
  `ModelIndexOptions`, `models::read_entry` keep their signatures and results (existing `tests/index_models.rs`
  passes unchanged).
- Untrusted input: no `unwrap`/`expect`/`panic!`/indexing on file data, checked arithmetic, no allocation from a
  length field, no file-system path built from PBO content (the PBO path goes through `safe_relative_path`).
- Public types `#[non_exhaustive]` with constructors; new parameters go into options structs; no `HashMap`/
  `HashSet` in the public API; sorted, deterministic output.
- Library never prints; warnings go to the `warnings: &mut dyn WarningSink` last parameter.
- Every new warning name has a heading in `docs/book/src/reference/warnings.md` (`tests/book_sources.rs`).
- Tests only under a `tempfile::TempDir`, synthetic PBOs via the library writer (`write_pbo` helper as in
  `tests/index_models.rs`). No game data.
- Docs in ASD-STE100 (about 80 %): rustdoc, `index/mod.rs` `//!`, `crates/dayzmake-core/src/lib.rs`,
  `crates/dayzmake-core/README.md` (features + *Changes*), root `README.md` *Changes*.
- `make check` passes before each commit is pushed. Commits: conventional prefixes, `Co-Authored-By` trailers kept.
- Never write a closing keyword for an issue a commit does not fix; the final commit/PR says `Fixes #153`.

## Review Focus

1. A lookup path with a leading `\` or `/`, mixed separators or non-ASCII upper case (`Ä`) must still match;
   the key uses `to_lowercase`, `/`→`\` and trims leading/trailing separators (Task 4 test
   `lookup_normalises_case_and_separators`).
2. `read_entries` with an entry whose PBO path is unsafe (`../x.pbo`) or whose PBO does not exist returns that
   error for that entry only and keeps the input order of the result (Task 3 test
   `read_entries_keeps_order_and_isolates_errors`).
3. Two PBOs with the same prefix: the engine mounts only one, so the files of the other are gone, not merged
   (Task 4 tests `lookup_same_prefix_hides_the_other_pbo`, `lookup_same_prefix_in_one_source`).
4. An extension filter given as `".PAA"` or `"Paa"` matches `x.paa` (filter is case-insensitive, a leading `.`
   is ignored) (Task 2 test `files_filter_ignores_case_and_dot`).
5. `read_entries` over a huge selection is bounded: the bytes read per PBO stop at
   `ReadEntriesOptions::max_bytes_per_pbo`, the entries past it get an error, the rest are returned
   (Task 3 test `read_entries_bounds_bytes_per_pbo`).

---

### Task 1 (controller, not delegated): verify the engine rule for a duplicate file path

The issue requires the rule "verified and documented, not guessed". This needs a real DayZ server; AGENTS.md allows
the game for manual testing (own folders, non-default port, remove links afterwards).

**Files:**
- Modify: this plan, section *Findings of Task 1* (below)

- [ ] **Step 1:** Build three test mods in `mktemp -d /var/tmp/dzdup.XXXXXX` with `dayzmake pack`:
  `@dupA` and `@dupB`, each with `addons/dup.pbo`, prefix `dzm_dup`, entry `probe.txt` (text `A` resp. `B`);
  `@dupA` also has `addons/dup2.pbo` (prefix `dzm_dup`, `probe2.txt` = `A1`) and `addons/dup3.pbo`
  (prefix `dzm_dup`, `probe2.txt` = `A2`) for the duplicate inside one mod; `@dupS` with a script mod
  (`CfgMods`, `5_Mission`) that reads `dzm_dup/probe.txt` and `dzm_dup/probe2.txt` with `OpenFile`/`FGets` and
  `Print`s them. For game vs mod, `@dupA` also has a PBO whose prefix and entry shadow a small text entry of a
  vanilla PBO (pick one from `dayzmake inspect` of the server's `addons`), read by `@dupS` too.
- [ ] **Step 2:** Run the Linux `DayZServer` (or DayZDiag under Proton, recipe in memory) from a own server tree
  with a non-default port, `-mod=@dupA;@dupB;@dupS`, then `-mod=@dupB;@dupA;@dupS`; read the script log.
  If `OpenFile` cannot read PBO paths, make `@dupA`/`@dupB` each ship `dzm_dup/scripts/5_Mission/probe.c` with a
  different `Print` and let `@dupS` load `dzm_dup/scripts/5_Mission`.
- [ ] **Step 3:** Write the result (which source wins game-vs-mod, mod-vs-mod, PBO-vs-PBO in one mod, and the
  evidence: log lines) into *Findings of Task 1*. Remove the server tree and the links.

#### Findings of Task 1

Observed 2026-12-05 on the Linux `DayZServer` (Steam build 26871320) with synthetic mods packed by
`dayzmake pack`; a script mod printed the first line of `OpenFile(path)` for each probe path. Runs and results:

| Case | Setup | Result |
|---|---|---|
| mod vs mod, same prefix | `@dupA` and `@dupB` each `dup.pbo`, prefix `dzm_dup`, `probe.txt` | `-mod=A;B` → `B`, `-mod=B;A` → `A` |
| game vs mod, nested prefix | mod prefix `DZ\animals\animconfig`, `config_def.xml` | the mod's file; vanilla `animconfig\config.xml` (not in the mod) still opens |
| game vs mod, same prefix | mod prefix `DZ\animals`, only `animconfig\config_def.xml` | the mod's file; vanilla `animconfig\config.xml` **cannot be opened** |
| same prefix, one mod | `dup.pbo` (`probe.txt`), `dup2.pbo`/`dup3.pbo` (`probe2.txt`), all prefix `dzm_dup` | `probe.txt` from `dup.pbo`; `probe2.txt` **cannot be opened** |
| same prefix, one mod, listing order | tmpfs folder, `p1.pbo`/`p2.pbo`, listing order `p2,p1` resp. `p1,p2` | `p2` resp. `p1` (first listed wins) |
| nested prefixes, two mods | prefix `dzm_m` (`sub\w.txt`) and prefix `dzm_m\sub` (`w.txt`) | the later mod wins, either way round |
| nested prefixes, one mod | same two PBOs in one mod, listing order swapped | the first listed PBO wins |
| case | `DZM_H/SUB/W.TXT` | same file as `dzm_h/sub/w.txt` |

**Rule.** Put the PBOs in engine order: the sources from the **last** to the first (the last `-mod` first, the
game last); inside one source, the PBOs in the order of the folder listing. Then:
1. **One PBO owns an exact prefix** (prefixes compared without case, `/` = `\`): the first PBO in engine order
   with that prefix. Every other PBO with the same prefix is not mounted: none of its files can be opened.
2. **A path resolves to the first mounted PBO in engine order that holds it** (paths compared without case,
   `/` = `\`). So a later source wins, also over a nested prefix.

The listing order is the order of the file system. On Windows (NTFS) that is the order of the names; on Linux it
depends on the file system. The library uses the PBO path compared in lowercase, then as is. The rustdoc says this.
A PBO without a prefix owns no prefix (not observed; such PBOs are rare); its files compete by path only.

---

### Task 2: `index::files` — the file index and `read_entry`

**Files:**
- Create: `crates/dayzmake-core/src/index/files.rs`
- Modify: `crates/dayzmake-core/src/index/models.rs` (walk moves out; `models`/`read_entry` delegate)
- Modify: `crates/dayzmake-core/src/index/mod.rs` (`pub mod files;`, module list)
- Modify: `docs/book/src/reference/warnings.md` (headings `api-files-capped`, `api-unsafe-file`, same style as
  `api-models-capped`/`api-unsafe-model`)
- Test: `crates/dayzmake-core/tests/index_files.rs` (new), `crates/dayzmake-core/tests/index_models.rs` unchanged

**Interfaces:**
- Produces (all in `dayzmake_core::index::files`):
  - `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)] #[non_exhaustive] pub struct FileEntry { pub path: String, pub pbo: PboRef }`
    with `FileEntry::new(path: impl Into<String>, pbo: PboRef) -> FileEntry`. `path` = prefix + `\` + entry
    name, `\`-separated, case as stored (same as `ModelEntry::path`).
  - `#[derive(Debug, Clone, PartialEq, Eq)] #[non_exhaustive] pub struct FileIndexOptions { pub max_entries: usize, pub extensions: Vec<String> }`;
    `FileIndexOptions::new(max_entries: usize) -> Self` (no filter), `with_extensions<I, S>(self, extensions: I) -> Self where I: IntoIterator<Item = S>, S: Into<String>`;
    `Default` = 2 000 000 entries, no filter. Empty `extensions` = every entry.
  - `pub fn files(root: &Path, source: &str, options: &FileIndexOptions, warnings: &mut dyn WarningSink) -> Result<Vec<FileEntry>, Error>`
  - `pub fn read_entry(root: &Path, entry: &FileEntry) -> Result<Vec<u8>, Error>`
  - `pub fn pbo_files(root: &Path, warnings: &mut dyn WarningSink) -> Result<Vec<PathBuf>, Error>`: the sorted
    PBO files the walk reads (absolute = `root`-joined), for cache inputs. Same limits as the walk.
  - `pub(crate)` helpers that `models.rs` and later tasks use: `walk(root, source, filter: &dyn Fn(&str) -> bool, max_entries, names: &WarningNames, warnings)`
    where `WarningNames { capped: &'static str, unsafe_path: &'static str, noun: &'static str }` keeps the texts
    of `models` (`"api-models-capped"`, `"api-unsafe-model"`, `"model"`) and gives `files` its own
    (`"api-files-capped"`, `"api-unsafe-file"`, `"file"`); `prefix_of`, `inner_name`, `same_path` move here.
  - Unreadable PBO keeps `api-bad-pbo` for both.

- [ ] **Step 1: Write the failing tests** in `tests/index_files.rs` (copy `write_pbo` from `index_models.rs`):
  - `files_without_filter_lists_every_entry`: root with `addons/a.pbo` (prefix `dz\plants`, entries
    `tree\t.p3d`, `tree\data\t_co.paa`, `tree\data\t.rvmat`) and `addons/b.pbo` (prefix `dz\gear`,
    `bag.p3d`); `files(root, "vanilla", &FileIndexOptions::default(), …)` paths ==
    `["dz\\gear\\bag.p3d", "dz\\plants\\tree\\data\\t.rvmat", "dz\\plants\\tree\\data\\t_co.paa", "dz\\plants\\tree\\t.p3d"]`,
    every `pbo.source == "vanilla"`, `pbo.pbo` is `addons/a.pbo` / `addons/b.pbo`. Same call on a mod folder
    (`@m/addons/m.pbo`, prefix `mymod`, `x.paa`) with source `@m` lists `mymod\x.paa`.
  - `files_filter_selects_extensions`: same root, `with_extensions(["paa", "rvmat"])` → only the `.paa`/`.rvmat`.
  - `files_filter_ignores_case_and_dot`: `with_extensions([".PAA"])` lists `t_co.paa`.
  - `files_skips_unsafe_and_caps`: an entry `x\..\x.paa` is skipped with warning name `api-unsafe-file`;
    `FileIndexOptions::new(1)` lists one entry and warns `api-files-capped`.
  - `files_read_entry_returns_bytes`: `read_entry(root, &listed[i])` gives the entry bytes; unsafe PBO path
    `../evil.pbo` and a missing entry are errors.
  - `models_equals_files_with_p3d_filter`: `models(...)` paths and PBOs == `files(... with_extensions(["p3d"]))`.
  - `pbo_files_lists_the_walked_pbos`: returns `[root/addons/a.pbo, root/addons/b.pbo]`, not a `.pbo` outside
    an addons folder.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --features index --test index_files` — FAIL (module missing).
- [ ] **Step 3: Implement** `files.rs` by moving the walk out of `models.rs` and adding the filter (extension of
  the last name component after its last `.`, non-empty stem, compared with `eq_ignore_ascii_case` against the
  filter entries with a leading `.` stripped). `models` = `walk` with the `p3d` filter and the model
  `WarningNames`, mapped to `ModelEntry`. `models::read_entry` calls `files::read_entry` on a `FileEntry` built
  from the model entry. Add the two warning headings to `warnings.md`.
- [ ] **Step 4: Run** `cargo test -p dayzmake-core --features index --test index_files --test index_models` and
  `cargo test --test book_sources` — PASS.
- [ ] **Step 5: Commit** `feat(core): index::files lists every PBO entry with an extension filter`.

---

### Task 3: `read_entries` — many entries, one header read per PBO

**Files:**
- Modify: `crates/dayzmake-core/src/index/files.rs`
- Test: `crates/dayzmake-core/tests/index_files.rs`; unit test in `files.rs` `#[cfg(test)] mod tests`

**Interfaces:**
- Consumes: `FileEntry`, `prefix_of`, `inner_name`, `same_path` (Task 2).
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive] pub struct ReadEntriesOptions { pub max_bytes_per_pbo: u64 }`,
    `ReadEntriesOptions::new(max_bytes_per_pbo: u64)`, `Default` = 1 GiB (`1 << 30`).
  - `pub fn read_entries(root: &Path, entries: &[FileEntry], options: &ReadEntriesOptions) -> Vec<(FileEntry, Result<Vec<u8>, Error>)>`
    — one result per input entry, in input order.
  - private `fn read_grouped<R: Read + Seek>(root: &Path, entries: &[FileEntry], options: &ReadEntriesOptions, open: &mut dyn FnMut(&Path) -> Result<R, Error>) -> Vec<(FileEntry, Result<Vec<u8>, Error>)>`;
    `read_entries` passes `|p| File::open(p).map(BufReader::new)` with the error context of `read_entry`.

- [ ] **Step 1: Write the failing tests**
  - `read_entries_reads_many_entries_of_two_pbos` (integration): 3 entries in 2 PBOs plus 1 entry the PBO does
    not hold → 4 results in input order, 3 `Ok` with the right bytes, the missing one `Err` whose text names the
    entry.
  - `read_entries_keeps_order_and_isolates_errors`: entries `[ok in a.pbo, ../x.pbo, missing.pbo, ok in b.pbo]`
    → `[Ok, Err, Err, Ok]`.
  - `read_entries_bounds_bytes_per_pbo`: PBO with 3 entries of 10 bytes, `ReadEntriesOptions::new(15)` → first
    `Ok`, the other two `Err`.
  - unit `read_grouped_opens_each_pbo_once`: 3 entries over 2 PBOs (written to a temp dir), `open` closure counts
    calls per path → each PBO path counted exactly once.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --features index read_entries read_grouped` — FAIL.
- [ ] **Step 3: Implement** `read_grouped`: group the input indices by `pbo.pbo` in a `BTreeMap<&str, Vec<usize>>`;
  per group, an unsafe PBO path or a failed open/`read_headers` is that error for every entry of the group (error
  text cloned via `error!` with the same message); otherwise check each entry's prefix/safe name like
  `read_entry`, call `PBO::read_entries_tolerant(reader, |c| wanted names contain c by same_path, &TolerantRead::new(max_bytes_per_pbo))`,
  match the selected entries back by `same_path`, and give `Err` ("does not hold the entry", or the entry's own
  data error / not read past the limit) for the rest. One header read only: do **not** call `read_headers` first.
  The prefix is unknown inside the `wanted` closure, so the closure accepts an entry name `c` when some wanted
  `entry.path` equals `c` or ends with `\` + `c` (by `same_path`); after the call, take the prefix from
  `PboSelection::header_extension("prefix")` (trimmed like `prefix_of`), compute each wanted entry's
  `inner_name`, and keep only exact `same_path` matches. An entry whose path does not start with the prefix is an
  `Err` like in `read_entry`.
- [ ] **Step 4: Run** the tests of Step 2 — PASS.
- [ ] **Step 5: Commit** `feat(core): index::files::read_entries reads many entries per PBO in one pass`.

---

### Task 4: `FileLookup` — resolve a game path across sources

**Files:**
- Modify: `crates/dayzmake-core/src/index/files.rs`
- Test: `crates/dayzmake-core/tests/index_files.rs`

**Interfaces:**
- Consumes: `FileEntry`, `walk`, `prefix_of` (Task 2); the rule in *Findings of Task 1*.
- Produces:
  - New field `pub prefix: String` in `FileEntry` (the trimmed, `\`-separated prefix of the PBO as `prefix_of`
    gives it, `""` for none), set by the walk; `FileEntry::new` sets `""`; builder
    `pub fn with_prefix(self, prefix: impl Into<String>) -> FileEntry`. `files` tests of Task 2 still pass;
    add an assertion that a listed entry carries its prefix (`"dz\\plants"`).
  - `#[derive(Debug, Clone, Default)] #[non_exhaustive] pub struct FileLookup` (private `BTreeMap<String, FileEntry>`).
  - `FileLookup::new<I>(sources: I) -> FileLookup where I: IntoIterator<Item = Vec<FileEntry>>` — the game first,
    then the mods in `-mod` load order. Implements the *Rule* of Task 1: walk the sources in reverse; inside a
    source, group the entries by `pbo.pbo` and walk the PBOs ordered by (`pbo.pbo` lowercase, `pbo.pbo`); a PBO
    whose non-empty prefix key (`lookup_key(prefix)`) is already claimed is skipped whole, else it claims it;
    each entry of a mounted PBO is inserted under `lookup_key(path)` only if the key is still free.
  - `pub fn get(&self, path: &str) -> Option<&FileEntry>`
  - `pub fn len(&self) -> usize`, `pub fn is_empty(&self) -> bool`, `pub fn iter(&self) -> impl Iterator<Item = &FileEntry>` (sorted by key).
  - `pub fn lookup_key(path: &str) -> String`: `to_lowercase`, `/`→`\`, trimmed of leading/trailing `\`.

- [ ] **Step 1: Write the failing tests** (entries built with `FileEntry::new(..).with_prefix(..)`; sources are
  `vanilla`, `@a`, `@b`):
  - `lookup_normalises_case_and_separators`: entry `dz\plants\tree\data\x_co.paa`;
    `get("DZ/Plants/Tree/Data/X_co.paa")` and `get("\\dz\\plants\\tree\\data\\X_CO.PAA")` find it; `get("dz/plants/x.paa")` is `None`.
  - `lookup_later_source_wins`: `@a` and `@b`, prefix `dzm_dup`, both `dzm_dup\probe.txt`:
    `new([vanilla, a, b])` → `@b`; `new([vanilla, b, a])` → `@a`.
  - `lookup_same_prefix_hides_the_other_pbo`: vanilla PBO prefix `DZ\animals` with `animconfig\config.xml` and
    `animconfig\config_def.xml`; `@a` PBO prefix `dz\animals` with only `animconfig\config_def.xml` →
    `config_def.xml` from `@a`, `config.xml` is `None`.
  - `lookup_same_prefix_in_one_source`: one source, `addons/dup.pbo` (prefix `dzm_dup`, `probe.txt`) and
    `addons/dup2.pbo` (prefix `dzm_dup`, `probe2.txt`) → `probe.txt` found in `dup.pbo`, `probe2.txt` `None`.
  - `lookup_nested_prefix_later_source_wins`: vanilla prefix `m` with `m\sub\w.txt`, `@a` prefix `m\sub` with
    `m\sub\w.txt` → `@a`; with the two sources swapped (the `m` PBO in `@a`, `m\sub` in vanilla) → `@a` again.
  - `lookup_duplicate_inside_one_source`: one source, `addons/a_inner.pbo` (prefix `m\sub`, `m\sub\w.txt`) and
    `addons/b_outer.pbo` (prefix `m`, `m\sub\w.txt`, `m\y.txt`) → `w.txt` from `a_inner.pbo`, `y.txt` from `b_outer.pbo`.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --features index --test index_files lookup` — FAIL.
- [ ] **Step 3: Implement**; the rustdoc of `FileLookup` states the rule (STE), that it was observed on the
  DayZ server build 26871320 on 2026-12-05, and the listing-order note for Linux.
- [ ] **Step 4: Run** the tests — PASS.
- [ ] **Step 5: Commit** `feat(core): index::files::FileLookup resolves a game path the way the engine does`.

---

### Task 5: `FileIndex` — the cacheable file index, docs

**Files:**
- Modify: `crates/dayzmake-core/src/index/files.rs`, `crates/dayzmake-core/src/index/mod.rs`,
  `crates/dayzmake-core/src/lib.rs` (module list / `index` feature text), `crates/dayzmake-core/README.md`
  (index section + *Changes*), `README.md` (*Changes*: "dayzmake-core: file index, path lookup and batched
  reads (#153)")
- Test: `crates/dayzmake-core/tests/index_files.rs`

**Interfaces:**
- Consumes: `files`, `pbo_files` (Task 2); `index::cache::{Cacheable, InputStamp, cached, CacheOptions}`.
- Produces:
  - `pub const FILES_FORMAT: u32 = 1;`
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] #[non_exhaustive] pub struct FileIndex { pub format: u32, pub version: String, pub source: String, pub inputs: Vec<InputStamp>, pub files: Vec<FileEntry> }`
  - `FileIndex::build(root: &Path, source: &str, options: &FileIndexOptions, warnings: &mut dyn WarningSink) -> Result<FileIndex, Error>` (`format = FILES_FORMAT`, `version = env!("CARGO_PKG_VERSION")`, `inputs` empty — `cached` sets them).
  - `impl Cacheable for FileIndex` exactly like `ConfigSource` (format, crate version, inputs equal; tool version ignored).

- [ ] **Step 1: Write the failing test** `file_index_is_cached_and_rebuilt`: `cached(&CacheOptions::new(tmp/cache, "t"), "files-vanilla", &pbo_files(root, …)?, false, …, |w| FileIndex::build(root, "vanilla", &FileIndexOptions::default(), w))`
  twice → the build closure runs once (counter); after rewriting `a.pbo` with another entry, the third call
  rebuilds and lists the new entry.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --features index --test index_files file_index` — FAIL.
- [ ] **Step 3: Implement**, then the docs listed under *Files* (STE, mention the Task 1 rule once in the
  README of the core).
- [ ] **Step 4: Run** `make check` — PASS (incl. `make features`, `make doc`, `make docsrs`, coverage ≥ 70 %).
- [ ] **Step 5: Commit** `feat(core): index::files::FileIndex for the index cache` with `Fixes #153` in the body.

---

## Execution

- Branch `fix/issue-153-file-index` from `main`. Task 1 by the controller; Tasks 2–5 by `deepseek-flash`
  (T3 `delegate_task`, Mistral Vibe) one task at a time, each reviewed by the controller before the next.
- PR to `main` with the documentation checklist of `.github/pull_request_template.md`; merge when CI is green.
- Later bugs get their own plan file and PR in the same way.
