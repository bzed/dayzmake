//! The file index: every entry of every PBO of a game or of a mod, with the way to read one back.
//!
//! [`files`] lists the entries of the `*.pbo` files of every addons folder below a root, with an optional filter
//! of extensions, so a program can show what an install or a mod holds. [`read_entry`] reads one of them out of
//! its PBO, and [`pbo_files`] gives the PBO files the walk reads.
//!
//! Only the header block of each PBO is read, never the entry data, so the listing is cheap for an install with
//! many hundred MB of PBOs. The walk has a depth limit, a limit of folders and a limit of PBOs. It does not follow
//! a symbolic link to a folder, so that a link loop cannot keep it running.
//!
//! All input is untrusted: PBO bytes and the names in a folder. An entry name that is not a safe relative path
//! (`..`, an absolute path, a drive letter, a device name, a control character) is skipped, the number of entries
//! is bounded by [`FileIndexOptions::max_entries`], and no file-system path is built from PBO content.
//!
//! [`super::models`] is this index with a `p3d` filter.

use std::fs::{self, File};
use std::io::{BufReader, Error};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::config::PboRef;
use crate::error::{ErrorExt, printable};
use crate::pbo::{PBO, safe_relative_path};
use crate::warning::{Warning, WarningSink};

/// Most entries [`FileIndexOptions::default`] lists.
const DEFAULT_MAX_ENTRIES: usize = 2_000_000;

/// Deepest folder below the root that the walk reads (an addons folder of a map is two levels down).
const MAX_DEPTH: usize = 6;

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
}

impl FileEntry {
    /// The file at `path` in `pbo`.
    ///
    /// [`read_entry`] checks that `path` is a safe relative path and that it starts with the prefix of the PBO.
    #[must_use]
    pub fn new(path: impl Into<String>, pbo: PboRef) -> FileEntry {
        FileEntry {
            path: path.into(),
            pbo,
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
}

impl FileIndexOptions {
    /// Options that list at most `max_entries` files of every extension.
    #[must_use]
    pub fn new(max_entries: usize) -> FileIndexOptions {
        FileIndexOptions {
            max_entries,
            extensions: Vec::new(),
        }
    }

    /// The same limits, with a filter: only the entries whose extension is in `extensions`.
    #[must_use]
    pub fn with_extensions<I, S>(self, extensions: I) -> FileIndexOptions
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        FileIndexOptions {
            max_entries: self.max_entries,
            extensions: extensions.into_iter().map(Into::into).collect(),
        }
    }
}

impl Default for FileIndexOptions {
    fn default() -> FileIndexOptions {
        FileIndexOptions::new(DEFAULT_MAX_ENTRIES)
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

/// The PBO files that the walk of [`files`] reads, sorted, as absolute paths.
///
/// A program uses the result as the input of [`crate::index::cache`], so a cache of the index is rebuilt when
/// one of these files changes.
///
/// # Errors
///
/// Returns an error when the folder of `root` cannot be listed.
pub fn pbo_files(root: &Path, warnings: &mut dyn WarningSink) -> Result<Vec<PathBuf>, Error> {
    walked_pbos(root, &FILE_NAMES, warnings)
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
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<FileEntry>, Error> {
    let mut out: Vec<FileEntry> = Vec::new();
    let mut skipped = Skipped::default();
    for file in walked_pbos(root, names, warnings)? {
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
            out.push(FileEntry::new(path, reference.clone()));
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
    Ok(out)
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
/// The walk reads the folders down to [`MAX_DEPTH`] levels below the root, opens at most [`MAX_FOLDERS`]
/// folders and returns at most [`MAX_PBOS`] PBO files.
///
/// # Errors
///
/// Returns an error when `root` cannot be listed.
fn walked_pbos(
    root: &Path,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stopped = false;
    for folder in addon_folders(root, names, warnings)? {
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
/// The walk reads the folders down to [`MAX_DEPTH`] levels below the root and opens at most [`MAX_FOLDERS`]
/// folders. It does not follow a symbolic link to a folder, so a link loop stops.
///
/// # Errors
///
/// Returns an error when `root` cannot be listed.
fn addon_folders(
    root: &Path,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut opened = 0usize;
    let mut stopped = false;
    while let Some((folder, depth)) = stack.pop() {
        if is_addons(&folder) {
            out.push(folder.clone());
        }
        if depth >= MAX_DEPTH {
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
                warnings.warn(Warning::new(
                    Some(names.capped),
                    format!(
                        "a folder of the walk is not listed; some {}s are missing: {why}",
                        names.noun
                    ),
                ));
                continue;
            }
        };
        for entry in listed.filter_map(Result::ok) {
            // a symbolic link to a folder is a link, not a folder, so it is not walked
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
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

/// The regular files of `folder` whose name ends in `.pbo` in any case, sorted, at most [`MAX_PBOS`] of them.
fn pbo_files_of(
    folder: &Path,
    names: &WarningNames,
    warnings: &mut dyn WarningSink,
) -> Vec<PathBuf> {
    let listed = match fs::read_dir(folder) {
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
    let mut out: Vec<PathBuf> = listed
        .filter_map(Result::ok)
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
        .map(|(_, value)| value.as_str())?;
    let trimmed = value.trim().trim_matches(['\\', '/']);
    (!trimmed.is_empty()).then(|| trimmed.replace('/', "\\"))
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
