//! The file index: every entry of every PBO of a game or of a mod, with the way to read one back.
//!
//! [`files`] lists the entries of the `*.pbo` files of every addons folder below a root, with an optional filter
//! of extensions, so a program can show what an install or a mod holds. [`read_entry`] reads one of them out of
//! its PBO, [`read_entries`] reads many of them with one header read per PBO, and [`pbo_files`] gives the PBO
//! files the walk reads. [`FileIndex`] is the index of one source as [`super::cache`] stores it. [`FileLookup`]
//! gives the file that the game opens for a path, over the game and the mods in their load order. [`LookupFiles`]
//! gives these files to a [`Binarizer`](crate::binarize::Binarizer).
//!
//! Only the header block of each PBO is read, never the entry data, so the listing is cheap for an install with
//! many hundred MB of PBOs. The walk has a depth limit, a limit of folders and a limit of PBOs. It does not follow
//! a symbolic link to a folder, so that a link loop cannot keep it running. For a game folder,
//! [`FileIndexOptions::without_mod_folders`] leaves out the mods inside it: the folders whose names start with `@`
//! or `!`, and the addons folders deeper than `<folder>/addons`.
//!
//! All input is untrusted: PBO bytes and the names in a folder. An entry name that is not a safe relative path
//! (`..`, an absolute path, a drive letter, a device name, a control character) is skipped, the number of entries
//! is bounded by [`FileIndexOptions::max_entries`], and no file-system path is built from PBO content.
//!
//! [`super::models`] is this index with a `p3d` filter.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufReader, Error, Read, Seek};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::cache::{Cacheable, InputStamp};
use super::config::PboRef;
use crate::binarize::GameFiles;
use crate::error::{ErrorExt, printable};
use crate::pbo::{PBO, SelectedEntry, TolerantRead, safe_relative_path};
use crate::warning::{Warning, WarningSink, Warnings};

/// Most entries [`FileIndexOptions::default`] lists.
const DEFAULT_MAX_ENTRIES: usize = 2_000_000;

/// Most bytes of entry data [`ReadEntriesOptions::default`] reads for one PBO.
const DEFAULT_MAX_BYTES_PER_PBO: u64 = 1 << 30;

/// Most bytes of one file that [`LookupFiles`] reads.
const MAX_FILE_BYTES: u64 = 256 << 20;

/// Deepest folder below the root that the walk reads (an addons folder of a map is two levels down).
const MAX_DEPTH: usize = 6;

/// Deepest folder below a game folder that the walk reads without the mods: the addons folder of a map.
///
/// `SteamCMD` can put the workshop items of a server into the server folder, at
/// `steamapps/workshop/content/221100/<id>/addons`. They are not part of the game.
const MAX_GAME_DEPTH: usize = 2;

/// Most folders the walk opens.
const MAX_FOLDERS: usize = 100_000;

/// Most PBOs the index reads, in one addons folder and in the whole walk.
const MAX_PBOS: usize = 100_000;

/// The texts and the warning names of the file index.
const FILE_NAMES: WarningNames = WarningNames {
    capped: "api-files-capped",
    unsafe_path: "api-unsafe-file",
    noun: "file",
};

/// The texts and the warning names of the model index, which [`super::models`] keeps.
pub(crate) const MODEL_NAMES: WarningNames = WarningNames {
    capped: "api-models-capped",
    unsafe_path: "api-unsafe-model",
    noun: "model",
};

/// One file of an install or of a mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FileEntry {
    /// The path of the file as the game names it: the prefix of its PBO, then the name of the entry,
    /// `\`-separated, in the case of the PBO.
    pub path: String,
    /// The PBO the file is in.
    pub pbo: PboRef,
    /// The prefix of the PBO, `\`-separated, without a leading or trailing separator, in the case of the PBO.
    /// It is empty when the PBO has no prefix.
    ///
    /// [`FileLookup`] uses the prefix to find the PBO that owns it. A JSON file without this field reads with an
    /// empty prefix.
    #[serde(default)]
    pub prefix: String,
}

impl FileEntry {
    /// The file at `path` in `pbo`, with no prefix.
    ///
    /// [`read_entry`] checks that `path` is a safe relative path and that it starts with the prefix of the PBO.
    #[must_use]
    pub fn new(path: impl Into<String>, pbo: PboRef) -> FileEntry {
        FileEntry {
            path: path.into(),
            pbo,
            prefix: String::new(),
        }
    }

    /// The same file, with `prefix` as the prefix of its PBO.
    #[must_use]
    pub fn with_prefix(self, prefix: impl Into<String>) -> FileEntry {
        FileEntry {
            path: self.path,
            pbo: self.pbo,
            prefix: prefix.into(),
        }
    }
}

/// The limits and the filter of [`files`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileIndexOptions {
    /// Most files the index lists. The files past the limit are skipped with a warning.
    pub max_entries: usize,
    /// The extensions to list; an empty list lists every entry. A leading `.` is ignored, and the comparison
    /// ignores the case.
    pub extensions: Vec<String>,
    /// Leave out the mods inside a game folder, which are not part of the game: every folder below the root whose
    /// name starts with `@` or `!`, and every addons folder deeper than `<folder>/addons`, such as the workshop
    /// items in `steamapps/workshop` of a server. The root itself can have such a name. Set it for a game folder,
    /// not for a mod; see [`FileIndexOptions::without_mod_folders`].
    pub skip_mod_folders: bool,
}

impl FileIndexOptions {
    /// Options that list at most `max_entries` files of every extension.
    #[must_use]
    pub fn new(max_entries: usize) -> FileIndexOptions {
        FileIndexOptions {
            max_entries,
            extensions: Vec::new(),
            skip_mod_folders: false,
        }
    }

    /// The same options for a game folder: without the folders of mods inside it (see
    /// [`FileIndexOptions::skip_mod_folders`]).
    #[must_use]
    pub fn without_mod_folders(mut self) -> FileIndexOptions {
        self.skip_mod_folders = true;
        self
    }

    /// The same limits, with a filter: only the entries whose extension is in `extensions`.
    #[must_use]
    pub fn with_extensions<I, S>(self, extensions: I) -> FileIndexOptions
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        FileIndexOptions {
            extensions: extensions.into_iter().map(Into::into).collect(),
            ..self
        }
    }
}

impl Default for FileIndexOptions {
    fn default() -> FileIndexOptions {
        FileIndexOptions::new(DEFAULT_MAX_ENTRIES)
    }
}

/// The limits of [`read_entries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadEntriesOptions {
    /// Most bytes of entry data the call reads for one PBO. The entries of that PBO past the limit are errors.
    pub max_bytes_per_pbo: u64,
}

impl ReadEntriesOptions {
    /// Options that read at most `max_bytes_per_pbo` bytes of entry data for one PBO.
    #[must_use]
    pub fn new(max_bytes_per_pbo: u64) -> ReadEntriesOptions {
        ReadEntriesOptions { max_bytes_per_pbo }
    }
}

impl Default for ReadEntriesOptions {
    fn default() -> ReadEntriesOptions {
        ReadEntriesOptions::new(DEFAULT_MAX_BYTES_PER_PBO)
    }
}

/// Every entry of every `*.pbo` of every addons folder below `root`, or every entry with one of the extensions
/// of `options`.
///
/// `root` is the folder of the game or of a mod; `source` is the name the result uses for it (for example
/// `vanilla` or the name of the mod). A folder is an addons folder when its name is `addons` in any case, so
/// `addons` and a folder of a map such as `sakhal/addons` are both read. The result is sorted by the path of
/// the file in lowercase, then by the path and then by the PBO, so the same install always gives the same list.
///
/// A PBO that cannot be read, an entry whose path is not safe, and a file past a limit are skipped with a
/// warning: `options.max_entries` files, 100 000 folders and 100 000 PBOs. The caller gets the other files.
///
/// # Errors
///
/// Returns an error when the folder of `root` cannot be listed.
pub fn files(
    root: &Path,
    source: &str,
    options: &FileIndexOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<FileEntry>, Error> {
    let wanted: Vec<&str> = options
        .extensions
        .iter()
        .map(|extension| extension.strip_prefix('.').unwrap_or(extension))
        .collect();
    let filter = |name: &str| {
        if wanted.is_empty() {
            return true;
        }
        extension_of(name).is_some_and(|(_, found)| {
            wanted
                .iter()
                .any(|wanted| wanted.eq_ignore_ascii_case(found))
        })
    };
    walk(
        root,
        source,
        &filter,
        options.max_entries,
        options.skip_mod_folders,
        &FILE_NAMES,
        warnings,
    )
}

/// The bytes of the file `entry` of `root`.
///
/// # Errors
///
/// Returns an error when the PBO of the entry cannot be opened or read, when the path of the entry is not safe,
/// when the path does not start with the prefix of the PBO, when the PBO does not hold the entry, or when the
/// data of the entry does not lie inside the file.
pub fn read_entry(root: &Path, entry: &FileEntry) -> Result<Vec<u8>, Error> {
    let relative = safe_relative_path(&entry.pbo.pbo).ok_or_else(|| {
        error!(
            "Unsafe path \"{}\" of the PBO of the entry.",
            printable(&entry.pbo.pbo)
        )
    })?;
    let path = root.join(relative);
    let shown = printable(&path.display().to_string());
    let file = File::open(&path).prepend_error(format!("Failed to open the PBO \"{shown}\":"))?;
    let mut reader = BufReader::new(file);
    let (extensions, _) = PBO::read_headers(&mut reader)
        .prepend_error(format!("Failed to read the PBO \"{shown}\":"))?;
    let prefix = prefix_of(&extensions);
    let name = inner_name(prefix.as_deref(), &entry.path).ok_or_else(|| {
        error!(
            "The path \"{}\" of the entry does not start with the prefix of the PBO \"{}\".",
            printable(&entry.path),
            printable(&entry.pbo.pbo)
        )
    })?;
    if safe_relative_path(&name).is_none() {
        return Err(error!(
            "Unsafe name \"{}\" of a PBO entry.",
            printable(&name)
        ));
    }
    let selection = PBO::read_entries(&mut reader, |candidate| same_path(candidate, &name))
        .prepend_error(format!("Failed to read the PBO \"{shown}\":"))?;
    let mut found = selection.into_entries().into_iter();
    match found.next() {
        Some(found) => found.into_data(),
        None => Err(error!(
            "The PBO \"{}\" does not hold the entry \"{}\".",
            printable(&entry.pbo.pbo),
            printable(&name)
        )),
    }
}

/// The bytes of every entry of `entries` of `root`, with one result per entry, in the order of the input.
///
/// The call groups the entries by their PBO and opens each PBO once: it reads the header block and then the data of
/// the selected entries only, never the whole file. The bytes it reads for one PBO are bounded by
/// [`ReadEntriesOptions::max_bytes_per_pbo`]; the entries of that PBO past the bound are errors, and the other PBOs
/// are still read.
///
/// A failure is an error of one entry only, so the answer always holds as many results as the input holds entries.
/// An error says whether the PBO cannot be opened or read, whether the path of the entry is not safe or does not
/// start with the prefix of the PBO, whether the PBO does not hold the entry, or whether the data of the entry does
/// not lie inside the file.
///
/// One call reads the entries of the PBOs below one `root`, which is one source: give the entries of the game and
/// the entries of each mod to separate calls. The path of an entry must have the case of the index, because the
/// comparison ignores `/` and `\` but not the case: use [`FileLookup::get`] to find the entry of a path that
/// another program spells differently.
#[must_use]
pub fn read_entries(
    root: &Path,
    entries: &[FileEntry],
    options: &ReadEntriesOptions,
) -> Vec<(FileEntry, Result<Vec<u8>, Error>)> {
    read_grouped(root, entries, *options, &mut |path: &Path| {
        let shown = printable(&path.display().to_string());
        File::open(path)
            .prepend_error(format!("Failed to open the PBO \"{shown}\":"))
            .map(BufReader::new)
    })
}

/// The bytes of every entry of `entries`, with one call of `open` per PBO.
///
/// `open` opens the PBO at a path below `root`, so a test can count the calls. The grouping and the limits are
/// those of [`read_entries`].
fn read_grouped<R: Read + Seek>(
    root: &Path,
    entries: &[FileEntry],
    options: ReadEntriesOptions,
    open: &mut dyn FnMut(&Path) -> Result<R, Error>,
) -> Vec<(FileEntry, Result<Vec<u8>, Error>)> {
    let mut results: Vec<Option<Result<Vec<u8>, Error>>> = entries.iter().map(|_| None).collect();
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        groups
            .entry(entry.pbo.pbo.as_str())
            .or_default()
            .push(index);
    }
    for (pbo, indices) in groups {
        let Some(relative) = safe_relative_path(pbo) else {
            fail_group(
                &mut results,
                &indices,
                &format!(
                    "Unsafe path \"{}\" of the PBO of the entry.",
                    printable(pbo)
                ),
            );
            continue;
        };
        let path = root.join(relative);
        let shown = printable(&path.display().to_string());
        let mut reader = match open(&path) {
            Ok(reader) => reader,
            Err(why) => {
                fail_group(&mut results, &indices, &why.to_string());
                continue;
            }
        };
        // the prefix is unknown before the header block is read, so the selection accepts the tail of a wanted path
        let wanted: Vec<String> = indices
            .iter()
            .filter_map(|index| entries.get(*index))
            .map(|entry| separators(&entry.path))
            .collect();
        let selection = match PBO::read_entries_tolerant(
            &mut reader,
            |candidate: &str| {
                let candidate = separators(candidate);
                wanted
                    .iter()
                    .any(|path| path == &candidate || is_tail(path, &candidate))
            },
            &TolerantRead::new(options.max_bytes_per_pbo),
        ) {
            Ok(selection) => selection,
            Err(why) => {
                fail_group(
                    &mut results,
                    &indices,
                    &format!("Failed to read the PBO \"{shown}\":\n{why}"),
                );
                continue;
            }
        };
        // now the prefix is known: the name of each entry inside the PBO selects its data from the header block
        let prefix = trim_prefix(selection.header_extension("prefix"));
        let mut selected: Vec<Option<SelectedEntry>> =
            selection.into_entries().into_iter().map(Some).collect();
        take_group(
            entries,
            &indices,
            prefix.as_deref(),
            &mut selected,
            &mut results,
        );
    }
    entries
        .iter()
        .cloned()
        .zip(results)
        .map(|(entry, result)| {
            let result = result.unwrap_or_else(|| {
                Err(error!(
                    "The entry \"{}\" is not read.",
                    printable(&entry.path)
                ))
            });
            (entry, result)
        })
        .collect()
}

/// Puts the data of each entry of `indices` from `selected` into `results`, or the reason it has none.
fn take_group(
    entries: &[FileEntry],
    indices: &[usize],
    prefix: Option<&str>,
    selected: &mut [Option<SelectedEntry>],
    results: &mut [Option<Result<Vec<u8>, Error>>],
) {
    for index in indices {
        let Some(entry) = entries.get(*index) else {
            continue;
        };
        let Some(name) = inner_name(prefix, &entry.path) else {
            set_result(
                results,
                *index,
                Err(error!(
                    "The path \"{}\" of the entry does not start with the prefix of the PBO \"{}\".",
                    printable(&entry.path),
                    printable(&entry.pbo.pbo)
                )),
            );
            continue;
        };
        let result = if safe_relative_path(&name).is_none() {
            Err(error!(
                "Unsafe name \"{}\" of a PBO entry.",
                printable(&name)
            ))
        } else {
            take_entry(selected, &name).unwrap_or_else(|| {
                Err(error!(
                    "The PBO \"{}\" does not hold the entry \"{}\".",
                    printable(&entry.pbo.pbo),
                    printable(&name)
                ))
            })
        };
        set_result(results, *index, result);
    }
}

/// Puts `result` into `results` at `index`.
fn set_result(
    results: &mut [Option<Result<Vec<u8>, Error>>],
    index: usize,
    result: Result<Vec<u8>, Error>,
) {
    if let Some(slot) = results.get_mut(index) {
        *slot = Some(result);
    }
}

/// Gives every entry of `indices` the same error text, which the failure of a whole PBO needs.
///
/// An `Error` does not clone, so this builds one error per entry.
fn fail_group(results: &mut [Option<Result<Vec<u8>, Error>>], indices: &[usize], message: &str) {
    for index in indices {
        set_result(results, *index, Err(error!("{message}")));
    }
}

/// The data of the entry `name` of a selection, moved out, or `None` when the selection does not hold it.
fn take_entry(
    selected: &mut [Option<SelectedEntry>],
    name: &str,
) -> Option<Result<Vec<u8>, Error>> {
    let at = selected.iter().position(|entry| {
        entry
            .as_ref()
            .is_some_and(|entry| same_path(entry.name(), name))
    })?;
    selected.get_mut(at)?.take().map(SelectedEntry::into_data)
}

/// True if `path` ends with `candidate` after a separator, the two `\`-separated and not empty.
fn is_tail(path: &str, candidate: &str) -> bool {
    path.strip_suffix(candidate)
        .is_some_and(|rest| rest.ends_with('\\'))
}

/// The PBO files that the walk of [`files`] reads, sorted, as absolute paths.
///
/// A program uses the result as the input of [`crate::index::cache`], so a cache of the index is rebuilt when
/// one of these files changes. For an index with [`FileIndexOptions::skip_mod_folders`], use [`pbo_files_with`].
///
/// # Errors
///
/// Returns an error when the folder of `root` cannot be listed.
pub fn pbo_files(root: &Path, warnings: &mut dyn WarningSink) -> Result<Vec<PathBuf>, Error> {
    walked_pbos(root, false, &FILE_NAMES, warnings)
}

/// [`pbo_files`] for the walk of [`files`] with `options`: with [`FileIndexOptions::skip_mod_folders`], the
/// PBOs of the mod folders are not in the list.
///
/// # Errors
///
/// As [`pbo_files`].
pub fn pbo_files_with(
    root: &Path,
    options: &FileIndexOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    walked_pbos(root, options.skip_mod_folders, &FILE_NAMES, warnings)
}

/// Version of the file index layout. Bump it on every change of the model; the cache treats other values as
/// stale.
pub const FILES_FORMAT: u32 = 1;

/// The files of one source (the game or a mod). This is what the cache stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FileIndex {
    /// Layout version, [`FILES_FORMAT`].
    pub format: u32,
    /// The dayzmake version that built the index; the cache treats other versions as stale.
    pub version: String,
    /// `vanilla` or the mod name.
    pub source: String,
    /// The files the index was built from.
    pub inputs: Vec<InputStamp>,
    /// The files of the source, in the order of [`files`].
    pub files: Vec<FileEntry>,
}

impl FileIndex {
    /// The index of `root`, with `source` as the name of its source and the filter of `options`.
    ///
    /// [`crate::index::cache::cached`] sets `inputs`, so the result of this call has none. The index does not
    /// record the filter of `options`: give each filter its own cache key.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder of `root` cannot be listed.
    pub fn build(
        root: &Path,
        source: &str,
        options: &FileIndexOptions,
        warnings: &mut dyn WarningSink,
    ) -> Result<FileIndex, Error> {
        Ok(FileIndex {
            format: FILES_FORMAT,
            version: env!("CARGO_PKG_VERSION").to_string(),
            source: source.to_string(),
            inputs: Vec::new(),
            files: files(root, source, options, warnings)?,
        })
    }
}

impl Cacheable for FileIndex {
    /// The layout and the builder of a file index are this crate's, so this crate's version decides;
    /// `_tool_version` is the caller's and has no say.
    fn is_current(&self, want: &[InputStamp], _tool_version: &str) -> bool {
        self.format == FILES_FORMAT
            && self.version == env!("CARGO_PKG_VERSION")
            && self.inputs == want
    }

    fn set_inputs(&mut self, inputs: Vec<InputStamp>) {
        self.inputs = inputs;
    }
}

/// The file that the game opens for each path of the game and of the mods.
///
/// The sources are the game first, then the mods in the order of their load. The engine mounts the source that
/// comes last first, so the files of a mod hide the files of the game. [`FileLookup::new`] walks the sources in
/// reverse, and inside one source it walks the PBOs ordered by the PBO path in lowercase and then by the PBO path.
/// This order was verified on the DayZ server build 26871320 on 2026-12-05.
///
/// The engine mounts the PBOs of one source in the order of the folder listing. On Windows that is the order of
/// the names. On Linux it depends on the file system. The library uses the PBO path instead, so a result is the
/// same on both systems.
///
/// The rule of the engine has two parts:
///
/// 1. The first PBO of a prefix owns that prefix. The comparison ignores the case, and `/` is the same as `\`.
///    Every later PBO with the same prefix is not mounted, so none of its files can be opened. The files of the
///    two PBOs are not merged.
/// 2. A path belongs to the first mounted PBO that holds it. A later source wins, also when the prefix of its PBO
///    is nested in the prefix of another PBO. A PBO without a prefix competes by path only.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct FileLookup {
    /// The entry of every key of [`lookup_key`], in the order of the keys.
    entries: BTreeMap<String, FileEntry>,
}

impl FileLookup {
    /// A lookup over `sources`: the entries of the game first, then the entries of the mods in load order.
    ///
    /// [`files`] gives the entries of one source. A path goes to the first PBO that the engine mounts and that
    /// holds it; see [`FileLookup`] for the rule.
    ///
    /// The rule needs the unfiltered index of each source, so build [`FileIndexOptions`] without extensions: a
    /// filtered index leaves out a PBO that holds none of the listed files, and such a PBO cannot claim its
    /// prefix.
    #[must_use]
    pub fn new<I>(sources: I) -> FileLookup
    where
        I: IntoIterator<Item = Vec<FileEntry>>,
    {
        let sources: Vec<Vec<FileEntry>> = sources.into_iter().collect();
        let mut entries: BTreeMap<String, FileEntry> = BTreeMap::new();
        // the prefixes that a PBO owns; every later PBO with the same prefix is not mounted
        let mut claimed: BTreeSet<String> = BTreeSet::new();
        // the engine mounts the last source first, so the walk reads the sources in reverse
        for source in sources.iter().rev() {
            let mut by_pbo: BTreeMap<&str, Vec<&FileEntry>> = BTreeMap::new();
            for entry in source {
                by_pbo
                    .entry(entry.pbo.pbo.as_str())
                    .or_default()
                    .push(entry);
            }
            let mut pbos: Vec<(&str, Vec<&FileEntry>)> = by_pbo.into_iter().collect();
            pbos.sort_by_cached_key(|(pbo, _)| (pbo.to_lowercase(), pbo.to_string()));
            for (_, in_pbo) in pbos {
                // every entry of a PBO has the prefix of that PBO
                let owned = in_pbo
                    .first()
                    .map(|entry| lookup_key(&entry.prefix))
                    .unwrap_or_default();
                if !owned.is_empty() && !claimed.insert(owned) {
                    continue;
                }
                for entry in in_pbo {
                    entries
                        .entry(lookup_key(&entry.path))
                        .or_insert_with(|| entry.clone());
                }
            }
        }
        FileLookup { entries }
    }

    /// The file of the first PBO that holds `path`, or `None` when no mounted PBO holds it.
    ///
    /// The comparison ignores the case, and `/` is the same as `\`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&FileEntry> {
        self.entries.get(&lookup_key(path))
    }

    /// How many paths the lookup holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the lookup holds no path.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The held files, sorted by the key of their path.
    pub fn iter(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries.values()
    }
}

/// The files of a [`FileLookup`] for [`Binarizer::with_game_files`](crate::binarize::Binarizer::with_game_files): the
/// file that the engine takes for a path, read from its PBO.
///
/// A file of more than 256 MiB is an error.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct LookupFiles {
    lookup: FileLookup,
    roots: BTreeMap<String, PathBuf>,
}

impl LookupFiles {
    /// The files of `lookup`. `roots` gives the folder of each source of the lookup (the game or a mod), by the name
    /// of the source.
    #[must_use]
    pub fn new(lookup: FileLookup, roots: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        LookupFiles {
            lookup,
            roots: roots.into_iter().collect(),
        }
    }
}

impl GameFiles for LookupFiles {
    fn read(
        &mut self,
        path: &str,
        _warnings: &mut dyn WarningSink,
    ) -> Option<Result<Vec<u8>, Error>> {
        let entry = self.lookup.get(path)?;
        let Some(root) = self.roots.get(&entry.pbo.source) else {
            return Some(Err(error!("the folder of its source is not known")));
        };
        let options = ReadEntriesOptions::new(MAX_FILE_BYTES);
        read_entries(root, std::slice::from_ref(entry), &options)
            .pop()
            .map(|(_, data)| data)
    }
}

/// The key of a game path: the path in lowercase, with `\` as the separator, and without a leading or trailing
/// separator.
#[must_use]
pub fn lookup_key(path: &str) -> String {
    crate::measure::path_key(path)
}

/// The noun of one entry, and the warning names of the index that raises them.
pub(crate) struct WarningNames {
    /// The warning of a limit and of a folder that the walk cannot list.
    pub(crate) capped: &'static str,
    /// The warning of an entry path that is not safe.
    pub(crate) unsafe_path: &'static str,
    /// The noun the warning texts use for one entry: `model` or `file`.
    pub(crate) noun: &'static str,
}

/// Every entry of every PBO of every addons folder below `root` whose name `filter` accepts.
///
/// The limits of [`files`] apply, and a skipped entry or PBO warns with the names of `names`.
///
/// # Errors
///
/// Returns an error when the folder of `root` cannot be listed.
pub(crate) fn walk(
    root: &Path,
    source: &str,
    filter: &dyn Fn(&str) -> bool,
    max_entries: usize,
    skip_mod_folders: bool,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<FileEntry>, Error> {
    let pbos = walked_pbos(root, skip_mod_folders, names, warnings)?;
    Ok(walk_pbos(
        root,
        source,
        filter,
        max_entries,
        pbos,
        names,
        warnings,
    ))
}

/// [`walk`] over `pbos`, the result of [`walked_pbos`] for `root`.
pub(crate) fn walk_pbos(
    root: &Path,
    source: &str,
    filter: &dyn Fn(&str) -> bool,
    max_entries: usize,
    pbos: Vec<PathBuf>,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Vec<FileEntry> {
    let mut out: Vec<FileEntry> = Vec::new();
    let mut skipped = Skipped::default();
    for file in pbos {
        let shown = printable(&file.display().to_string());
        let reference = PboRef::new(source, relative_name(root, &file));
        let unreadable = |warnings: &mut dyn WarningSink, why: String| {
            warnings.warn(
                Warning::new(
                    Some("api-bad-pbo"),
                    format!("skipping unreadable PBO: {why}"),
                )
                .in_file(shown.clone()),
            );
        };
        let mut reader = match File::open(&file) {
            Ok(file) => BufReader::new(file),
            Err(why) => {
                unreadable(warnings, why.to_string());
                continue;
            }
        };
        let headers = match PBO::read_headers(&mut reader) {
            Ok(headers) => headers,
            Err(why) => {
                unreadable(warnings, why.to_string());
                continue;
            }
        };
        let (extensions, entry_names) = headers;
        let prefix = prefix_of(&extensions);
        for name in entry_names {
            if !filter(&name) {
                continue;
            }
            let path = entry_path(prefix.as_deref(), &name);
            if safe_relative_path(&path).is_none() {
                skipped.unsafe_count = skipped.unsafe_count.saturating_add(1);
                if skipped.unsafe_first.is_none() {
                    skipped.unsafe_first = Some((path, shown.clone()));
                }
                continue;
            }
            if out.len() >= max_entries {
                skipped.capped = skipped.capped.saturating_add(1);
                continue;
            }
            out.push(
                FileEntry::new(path, reference.clone())
                    .with_prefix(prefix.as_deref().unwrap_or_default()),
            );
        }
    }
    out.sort_by_cached_key(|entry| {
        (
            entry.path.to_lowercase(),
            entry.path.clone(),
            entry.pbo.pbo.clone(),
        )
    });
    if let Some((path, file)) = skipped.unsafe_first {
        warnings.warn(
            Warning::new(
                Some(names.unsafe_path),
                format!(
                    "skipping unsafe {} paths ({} of them; first: \"{}\")",
                    names.noun,
                    skipped.unsafe_count,
                    printable(&path)
                ),
            )
            .in_file(file),
        );
    }
    if skipped.capped > 0 {
        warnings.warn(Warning::new(
            Some(names.capped),
            format!(
                "the {} index stops at {} {}s of {}; the rest is not listed",
                names.noun,
                max_entries,
                names.noun,
                out.len().saturating_add(skipped.capped)
            ),
        ));
    }
    out
}

/// The number of files the index skipped, and the first unsafe path with its PBO.
#[derive(Debug, Default)]
struct Skipped {
    /// How many entry paths are not safe.
    unsafe_count: usize,
    /// The first unsafe path and the PBO it is in.
    unsafe_first: Option<(String, String)>,
    /// How many files the limit skipped.
    capped: usize,
}

/// The PBO files of every addons folder below `root`, as absolute paths, sorted.
///
/// The walk reads the folders down to [`MAX_DEPTH`] levels below the root ([`MAX_GAME_DEPTH`] with
/// `skip_mod_folders`), opens at most [`MAX_FOLDERS`] folders and returns at most [`MAX_PBOS`] PBO files.
///
/// # Errors
///
/// Returns an error when `root` cannot be listed.
pub(crate) fn walked_pbos(
    root: &Path,
    skip_mod_folders: bool,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    walked_pbos_without(root, skip_mod_folders, &[], names, warnings)
}

/// [`walked_pbos`] without the folders `reported`: the caller cannot read them and has said so.
pub(crate) fn walked_pbos_without(
    root: &Path,
    skip_mod_folders: bool,
    reported: &[PathBuf],
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stopped = false;
    for folder in addon_folders(root, skip_mod_folders, reported, names, warnings)? {
        for file in pbo_files_of(&folder, names, warnings) {
            if out.len() >= MAX_PBOS {
                stopped = true;
                break;
            }
            out.push(file);
        }
        if stopped {
            break;
        }
    }
    if stopped {
        warnings.warn(Warning::new(
            Some(names.capped),
            format!(
                "the {} index stops at {MAX_PBOS} PBOs; the {}s after them are not listed",
                names.noun, names.noun
            ),
        ));
    }
    Ok(out)
}

/// The addons folders below `root`, sorted.
///
/// The walk reads the folders down to [`MAX_DEPTH`] levels below the root ([`MAX_GAME_DEPTH`] with
/// `skip_mod_folders`) and opens at most [`MAX_FOLDERS`] folders. It does not follow a symbolic link to a folder, so a link loop stops.
///
/// # Errors
///
/// Returns an error when `root` cannot be listed.
fn addon_folders(
    root: &Path,
    skip_mod_folders: bool,
    reported: &[PathBuf],
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut opened = 0usize;
    let mut stopped = false;
    let max_depth = if skip_mod_folders {
        MAX_GAME_DEPTH
    } else {
        MAX_DEPTH
    };
    while let Some((folder, depth)) = stack.pop() {
        if reported.contains(&folder) {
            continue;
        }
        if is_addons(&folder) {
            out.push(folder.clone());
        }
        if depth >= max_depth {
            continue;
        }
        if opened >= MAX_FOLDERS {
            stopped = true;
            break;
        }
        opened = opened.saturating_add(1);
        let listed = match fs::read_dir(&folder) {
            Ok(listed) => listed,
            // the caller passes a folder that it expects to read, so this is a real error
            Err(why) if depth == 0 => {
                return Err(error!(
                    "Failed to list the folder \"{}\": {why}",
                    printable(&folder.display().to_string())
                ));
            }
            Err(why) => {
                // an addons folder is named when its PBOs are listed
                if !is_addons(&folder) {
                    warnings.warn(Warning::new(
                        Some(names.capped),
                        format!(
                            "the folder \"{}\" is not listed; some {}s are missing: {why}",
                            printable(&folder.display().to_string()),
                            names.noun
                        ),
                    ));
                }
                continue;
            }
        };
        // an addons folder is listed again for its PBOs, and that listing gives the warning
        let mut again = Warnings::new();
        let entry_warnings: &mut dyn WarningSink = if is_addons(&folder) {
            &mut again
        } else {
            &mut *warnings
        };
        for entry in readable(listed, &folder, names, entry_warnings) {
            // a symbolic link to a folder is a link, not a folder, so it is not walked
            if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !(skip_mod_folders && is_mod_folder(&entry.file_name()))
            {
                stack.push((entry.path(), depth.saturating_add(1)));
            }
        }
    }
    if stopped {
        warnings.warn(Warning::new(
            Some(names.capped),
            format!(
                "the {} index stops the folder walk at {MAX_FOLDERS} folders; some {}s are missing",
                names.noun, names.noun
            ),
        ));
    }
    out.sort();
    Ok(out)
}

/// The entries of the listing of `folder` that can be read. The first error gives one warning, because the rest of
/// the listing can be missing after it (a stale network mount, a damaged disk).
fn readable<T>(
    listed: impl Iterator<Item = Result<T, Error>>,
    folder: &Path,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Vec<T> {
    let mut failed: Option<Error> = None;
    let entries = listed
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(why) => {
                failed.get_or_insert(why);
                None
            }
        })
        .collect();
    if let Some(why) = failed {
        let shown = printable(&folder.display().to_string());
        warnings.warn(
            Warning::new(
                Some(names.capped),
                format!(
                    "cannot read an entry of the folder \"{shown}\": {why}; some {}s can be missing",
                    names.noun
                ),
            )
            .in_file(shown),
        );
    }
    entries
}

/// The regular files of `folder` whose name ends in `.pbo` in any case, sorted, at most [`MAX_PBOS`] of them.
fn pbo_files_of(
    folder: &Path,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Vec<PathBuf> {
    // `folder/.` fails for a folder that can be listed but whose entries cannot be read
    let listed =
        fs::read_dir(folder).and_then(|listed| fs::metadata(folder.join(".")).map(|_| listed));
    let listed = match listed {
        Ok(listed) => listed,
        Err(why) => {
            warnings.warn(
                Warning::new(
                    Some(names.capped),
                    format!(
                        "skipping the addons folder \"{}\": {why}; some {}s are missing",
                        printable(&folder.display().to_string()),
                        names.noun
                    ),
                )
                .in_file(printable(&folder.display().to_string())),
            );
            return Vec::new();
        }
    };
    let mut out: Vec<PathBuf> = readable(listed, folder, names, warnings)
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pbo"))
        })
        .take(MAX_PBOS)
        .collect();
    out.sort();
    out
}

/// True for the name of a folder that holds mods inside a game folder: it starts with `@` or `!`.
fn is_mod_folder(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with(['@', '!'])
}

/// True if the name of `folder` is `addons` in any case.
fn is_addons(folder: &Path) -> bool {
    folder
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("addons"))
}

/// The path of `path` relative to `root`, `/`-separated, with the case of the folders.
fn relative_name(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.join("/")
}

/// The prefix that the header extensions hold, without a leading or trailing separator and `\`-separated.
///
/// The answer is `None` when the PBO has no prefix or a prefix of separators only.
pub(crate) fn prefix_of(extensions: &[(String, String)]) -> Option<String> {
    let value = extensions
        .iter()
        .find(|(key, _)| key == "prefix")
        .map(|(_, value)| value.as_str());
    trim_prefix(value)
}

/// The prefix that the value of a `prefix` extension holds, without a leading or trailing separator and
/// `\`-separated.
///
/// The answer is `None` when there is no value, or a value of separators only.
pub(super) fn trim_prefix(value: Option<&str>) -> Option<String> {
    let value = value?.trim().trim_matches(['\\', '/']);
    (!value.is_empty()).then(|| value.replace('/', "\\"))
}

/// The path of an entry: the prefix of its PBO, then the name of the entry, `\`-separated.
fn entry_path(prefix: Option<&str>, name: &str) -> String {
    let name = name.replace('/', "\\");
    match prefix {
        Some(prefix) => format!("{prefix}\\{name}"),
        None => name,
    }
}

/// The name of an entry from the path of a file, or `None` when the path does not start with `prefix`.
pub(crate) fn inner_name(prefix: Option<&str>, path: &str) -> Option<String> {
    match prefix {
        None => Some(path.to_string()),
        Some(prefix) => path
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('\\'))
            .map(str::to_string),
    }
}

/// True if two entry names are the same path, with `\` and `/` as the same separator.
pub(crate) fn same_path(one: &str, other: &str) -> bool {
    one.chars().map(separator).eq(other.chars().map(separator))
}

/// The separator a comparison uses.
fn separator(letter: char) -> char {
    if letter == '/' { '\\' } else { letter }
}

/// `name` with every separator as `\`.
pub(super) fn separators(name: &str) -> String {
    name.chars().map(separator).collect()
}

/// The stem and the extension of the last name component of `name`.
///
/// The answer is `None` when the name has no extension (`readme`) or an empty stem (`.paa`).
fn extension_of(name: &str) -> Option<(&str, &str)> {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let (stem, extension) = file.rsplit_once('.')?;
    (!stem.is_empty()).then_some((stem, extension))
}

/// True if the last name component of `name` has `extension`, in any case.
pub(crate) fn with_extension(name: &str, extension: &str) -> bool {
    extension_of(name).is_some_and(|(_, found)| found.eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests {
    //! The reading of many entries keeps one header read per PBO, and an entry reads from an older JSON.

    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::io::BufReader;
    use std::path::Path;

    use super::{
        FILE_NAMES, FileEntry, ReadEntriesOptions, read_grouped, readable, relative_name,
        take_group,
    };
    use crate::index::config::PboRef;
    use crate::pbo::{PBO, SelectedEntry};
    use crate::warning::Warnings;

    /// A listing that fails in the middle (a stale network mount) keeps the other entries and says it one time.
    #[test]
    fn an_entry_that_cannot_be_read_is_a_warning() {
        let failed = || Err(std::io::Error::other("stale"));
        let mut warnings = Warnings::new();
        let listed = [Ok(1), failed(), Ok(2), failed()].into_iter();
        let entries = readable(listed, Path::new("/g/addons"), &FILE_NAMES, &mut warnings);
        assert_eq!(entries, [1, 2]);
        let [warning] = warnings.warnings() else {
            panic!("one warning: {:?}", warnings.warnings());
        };
        assert_eq!(warning.name, Some("api-files-capped"));
        assert!(
            warning.message.contains("\"/g/addons\": stale"),
            "{warning}"
        );
        let none = readable(
            [Ok(1)].into_iter(),
            Path::new("/g"),
            &FILE_NAMES,
            &mut Warnings::new(),
        );
        assert_eq!(none, [1]);
    }

    /// Writes a PBO with `prefix` and `entries` (name, data) into `dir`.
    fn write_pbo(dir: &Path, name: &str, prefix: &str, entries: &[(&str, &[u8])]) {
        let mut pbo = PBO::new();
        pbo.set_header_extension("prefix", prefix);
        for (entry, data) in entries {
            pbo.insert_entry(*entry, data.to_vec()).unwrap();
        }
        fs::create_dir_all(dir).unwrap();
        let mut file = File::create(dir.join(name)).unwrap();
        pbo.write(&mut file).unwrap();
    }

    /// Three entries over two PBOs: the reading opens each PBO of the selection exactly once.
    #[test]
    fn read_grouped_opens_each_pbo_once() {
        let tmp = tempfile::tempdir().unwrap();
        let addons = tmp.path().join("addons");
        write_pbo(
            &addons,
            "a.pbo",
            "a",
            &[("one.paa", b"1"), ("two.paa", b"2")],
        );
        write_pbo(&addons, "b.pbo", "b", &[("three.paa", b"3")]);
        let entries = [
            FileEntry::new("a\\one.paa", PboRef::new("mod", "addons/a.pbo")),
            FileEntry::new("b\\three.paa", PboRef::new("mod", "addons/b.pbo")),
            FileEntry::new("a\\two.paa", PboRef::new("mod", "addons/a.pbo")),
        ];
        let mut opened: BTreeMap<String, usize> = BTreeMap::new();
        let mut open = |path: &Path| {
            *opened.entry(path.display().to_string()).or_default() += 1;
            File::open(path).map(BufReader::new)
        };

        let results = read_grouped(
            tmp.path(),
            &entries,
            ReadEntriesOptions::default(),
            &mut open,
        );
        drop(open);

        assert_eq!(results.len(), entries.len());
        assert!(results.iter().all(|(_, data)| data.is_ok()), "{results:?}");
        assert_eq!(opened.len(), 2, "two PBOs are opened: {opened:?}");
        let counts: Vec<usize> = opened.values().copied().collect();
        assert_eq!(counts, [1, 1], "each PBO is opened once: {opened:?}");
    }

    /// An entry of a JSON that has no `prefix` field reads with an empty prefix.
    #[test]
    fn file_entry_reads_without_a_prefix() {
        let json = r#"{"path":"dz\\x.paa","pbo":{"source":"vanilla","pbo":"addons/x.pbo"}}"#;
        let entry: FileEntry = serde_json::from_str(json).unwrap();

        assert_eq!(entry.prefix, "");
        assert_eq!(entry.path, "dz\\x.paa");
    }

    /// The name of a file of the walk holds the folders of the walk only: a component that is not a folder
    /// (`..` here) is not a name that the walk can give.
    #[test]
    fn relative_name_keeps_the_folder_components_only() {
        let below = relative_name(Path::new("/game"), Path::new("/game/addons/a.pbo"));
        assert_eq!(below, "addons/a.pbo");

        let outside = relative_name(Path::new("/game"), Path::new("../elsewhere/a.pbo"));
        assert_eq!(outside, "elsewhere/a.pbo", "{outside}");
    }

    /// An index that `entries` does not hold leaves the slot empty, so a group cannot write the result of another
    /// entry. The walk never builds such an index; this is the guard of `take_group`.
    #[test]
    fn take_group_ignores_an_index_without_an_entry() {
        let entries: Vec<FileEntry> = Vec::new();
        let mut selected: Vec<Option<SelectedEntry>> = Vec::new();
        let mut results: Vec<Option<Result<Vec<u8>, std::io::Error>>> = vec![None];

        take_group(&entries, &[0], None, &mut selected, &mut results);

        assert!(results.first().is_some_and(Option::is_none), "{results:?}");
    }
}
