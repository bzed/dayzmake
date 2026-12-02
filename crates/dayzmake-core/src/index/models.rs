//! The model index: every `.p3d` of a game or of a mod, with the way to read it back.
//!
//! [`models`] lists the `*.p3d` entries of the `*.pbo` files of every addons folder below a root, so a model
//! browser can show what an install has. [`read_entry`] reads one of them out of its PBO.
//!
//! Only the header block of each PBO is read, never the entry data, so the listing is cheap for an install with
//! many hundred MB of PBOs. The walk has a depth limit, a limit of folders and a limit of PBOs. It does not follow
//! a symbolic link to a folder, so that a link loop cannot keep it running.
//!
//! All input is untrusted: PBO bytes and the names in a folder. An entry name that is not a safe relative path
//! (`..`, an absolute path, a drive letter, a device name, a control character) is skipped, the number of models
//! is bounded by [`ModelIndexOptions::max_entries`], and no file-system path is built from PBO content.

use std::fs::{self, File};
use std::io::{BufReader, Error};
use std::path::{Component, Path, PathBuf};

use super::config::PboRef;
use crate::error::{ErrorExt, printable};
use crate::pbo::{PBO, safe_relative_path};
use crate::warning::{Warning, WarningSink};

/// Most models [`ModelIndexOptions::default`] lists.
const DEFAULT_MAX_ENTRIES: usize = 2_000_000;

/// Deepest folder below the root that the walk reads (an addons folder of a map is two levels down).
const MAX_DEPTH: usize = 6;

/// Most folders the walk opens.
const MAX_FOLDERS: usize = 100_000;

/// Most PBOs the index reads, in one addons folder and in the whole walk.
const MAX_PBOS: usize = 100_000;

/// One model of an install or of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelEntry {
    /// The path of the model as the game names it: the prefix of its PBO, then the name of the entry,
    /// `\`-separated, in the case of the PBO.
    pub path: String,
    /// The PBO the model is in.
    pub pbo: PboRef,
}

impl ModelEntry {
    /// The model at `path` in `pbo`.
    ///
    /// [`read_entry`] checks that `path` is a safe relative path and that it starts with the prefix of the PBO.
    #[must_use]
    pub fn new(path: impl Into<String>, pbo: PboRef) -> ModelEntry {
        ModelEntry {
            path: path.into(),
            pbo,
        }
    }
}

/// The limits of [`models`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelIndexOptions {
    /// Most models the index lists. The models past the limit are skipped with a warning.
    pub max_entries: usize,
}

impl ModelIndexOptions {
    /// Options that list at most `max_entries` models.
    #[must_use]
    pub fn new(max_entries: usize) -> ModelIndexOptions {
        ModelIndexOptions { max_entries }
    }
}

impl Default for ModelIndexOptions {
    fn default() -> ModelIndexOptions {
        ModelIndexOptions {
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }
}

/// Every `*.p3d` entry of every `*.pbo` of every addons folder below `root`.
///
/// `root` is the folder of the game or of a mod; `source` is the name the result uses for it (for example
/// `vanilla` or the name of the mod). A folder is an addons folder when its name is `addons` in any case, so
/// `addons` and a folder of a map such as `sakhal/addons` are both read. The result is sorted by the path of
/// the model in lowercase, then by the path and then by the PBO, so the same install always gives the same
/// list.
///
/// A PBO that cannot be read, an entry whose path is not safe, and a model past a limit are skipped with a
/// warning: `options.max_entries` models, 100 000 folders and 100 000 PBOs. The caller gets the other models.
///
/// # Errors
///
/// Returns an error when the folder of `root` cannot be listed.
pub fn models(
    root: &Path,
    source: &str,
    options: &ModelIndexOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<ModelEntry>, Error> {
    let mut out: Vec<ModelEntry> = Vec::new();
    let mut skipped = Skipped::default();
    let mut read = 0usize;
    'folders: for folder in addon_folders(root, warnings)? {
        for file in pbo_files(&folder, warnings) {
            if read >= MAX_PBOS {
                warnings.warn(Warning::new(
                    Some("api-models-capped"),
                    format!(
                        "the model index stops at {MAX_PBOS} PBOs; the models after them are not listed"
                    ),
                ));
                break 'folders;
            }
            read = read.saturating_add(1);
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
            let (extensions, names) = headers;
            let prefix = prefix_of(&extensions);
            for name in names {
                if !is_model(&name) {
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
                if out.len() >= options.max_entries {
                    skipped.capped = skipped.capped.saturating_add(1);
                    continue;
                }
                out.push(ModelEntry::new(path, reference.clone()));
            }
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
                Some("api-unsafe-model"),
                format!(
                    "skipping unsafe model paths ({} of them; first: \"{}\")",
                    skipped.unsafe_count,
                    printable(&path)
                ),
            )
            .in_file(file),
        );
    }
    if skipped.capped > 0 {
        warnings.warn(Warning::new(
            Some("api-models-capped"),
            format!(
                "the model index stops at {} models of {}; the rest is not listed",
                options.max_entries,
                out.len().saturating_add(skipped.capped)
            ),
        ));
    }
    Ok(out)
}

/// The bytes of the model `entry` of `root`.
///
/// # Errors
///
/// Returns an error when the PBO of the entry cannot be opened or read, when the path of the entry is not safe,
/// when the path does not start with the prefix of the PBO, when the PBO does not hold the entry, or when the
/// data of the entry does not lie inside the file.
pub fn read_entry(root: &Path, entry: &ModelEntry) -> Result<Vec<u8>, Error> {
    let relative = safe_relative_path(&entry.pbo.pbo).ok_or_else(|| {
        error!(
            "Unsafe path \"{}\" of the PBO of the model.",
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
            "The path \"{}\" of the model does not start with the prefix of the PBO \"{}\".",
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

/// The number of models the index skipped, and the first unsafe path with its PBO.
#[derive(Debug, Default)]
struct Skipped {
    /// How many entry paths are not safe.
    unsafe_count: usize,
    /// The first unsafe path and the PBO it is in.
    unsafe_first: Option<(String, String)>,
    /// How many models the limit skipped.
    capped: usize,
}

/// The addons folders below `root`, sorted.
///
/// The walk reads the folders down to [`MAX_DEPTH`] levels below the root and opens at most [`MAX_FOLDERS`]
/// folders. It does not follow a symbolic link to a folder, so a link loop stops.
///
/// # Errors
///
/// Returns an error when `root` cannot be listed.
fn addon_folders(root: &Path, warnings: &mut dyn WarningSink) -> Result<Vec<PathBuf>, Error> {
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
                    Some("api-models-capped"),
                    format!("a folder of the walk is not listed; some models are missing: {why}"),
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
            Some("api-models-capped"),
            format!(
                "the model index stops the folder walk at {MAX_FOLDERS} folders; some models are missing"
            ),
        ));
    }
    out.sort();
    Ok(out)
}

/// The regular files of `folder` whose name ends in `.pbo` in any case, sorted, at most [`MAX_PBOS`] of them.
fn pbo_files(folder: &Path, warnings: &mut dyn WarningSink) -> Vec<PathBuf> {
    let listed = match fs::read_dir(folder) {
        Ok(listed) => listed,
        Err(why) => {
            warnings.warn(
                Warning::new(
                    Some("api-models-capped"),
                    format!(
                        "skipping the addons folder \"{}\": {why}; some models are missing",
                        printable(&folder.display().to_string())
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
fn prefix_of(extensions: &[(String, String)]) -> Option<String> {
    let value = extensions
        .iter()
        .find(|(key, _)| key == "prefix")
        .map(|(_, value)| value.as_str())?;
    let trimmed = value.trim().trim_matches(['\\', '/']);
    (!trimmed.is_empty()).then(|| trimmed.replace('/', "\\"))
}

/// The path of a model: the prefix of its PBO, then the name of the entry, `\`-separated.
fn entry_path(prefix: Option<&str>, name: &str) -> String {
    let name = name.replace('/', "\\");
    match prefix {
        Some(prefix) => format!("{prefix}\\{name}"),
        None => name,
    }
}

/// The name of an entry from the path of a model, or `None` when the path does not start with `prefix`.
fn inner_name(prefix: Option<&str>, path: &str) -> Option<String> {
    match prefix {
        None => Some(path.to_string()),
        Some(prefix) => path
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('\\'))
            .map(str::to_string),
    }
}

/// True if two entry names are the same path, with `\` and `/` as the same separator.
fn same_path(one: &str, other: &str) -> bool {
    one.chars().map(separator).eq(other.chars().map(separator))
}

/// The separator a comparison uses.
fn separator(letter: char) -> char {
    if letter == '/' { '\\' } else { letter }
}

/// True if the name of an entry is the name of a model (`*.p3d`, any case).
fn is_model(name: &str) -> bool {
    name.rsplit(['\\', '/'])
        .next()
        .and_then(|file| file.rsplit_once('.'))
        .is_some_and(|(stem, extension)| !stem.is_empty() && extension.eq_ignore_ascii_case("p3d"))
}
