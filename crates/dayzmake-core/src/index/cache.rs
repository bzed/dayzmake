//! The index cache: one JSON file per index, rebuilt automatically when an input file changes.
//!
//! The caller names the cache directory and the version of the program that builds the indexes
//! ([`CacheOptions`]); the library reads no environment variable.
//!
//! A cache file holds the index and the warnings of its build. [`cached`] gives these warnings again when it
//! uses the file. Thus each call gives the warnings of its index.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::recorded::{Keep, Noted, Recorded};
use crate::warning::{Warning, WarningKind, WarningSink};

/// The name of the warnings about the cache itself. They are about one call, so the cache does not store them.
const CACHE_WARNING: &str = "api-cache";
/// The most warnings of one name in a cache file. Notes and warnings without a name are one group.
const MAX_OF_A_NAME: usize = 100;
/// The names of the warnings of this library. A test reads the sources and fails when one is missing.
const WARNINGS: &[&str] = &[
    CACHE_WARNING,
    "api-bad-config",
    "api-bad-mod",
    "api-bad-pbo",
    "api-bad-stringtable",
    "api-config-base-changed",
    "api-config-include-unreadable",
    "api-config-includes-capped",
    "api-config-limit",
    "api-config-order",
    "api-files-capped",
    "api-models-capped",
    "api-stringtable-row",
    "api-unsafe-file",
    "api-unsafe-model",
    "binarize-missing-file",
    "binarize-missing-texture",
    "derapify-failed",
    "duplicate-entry",
    "duplicate-path",
    "empty-value",
    "extract-folder-unreadable",
    "extract-path-clash",
    "include-case",
    "leading-separator",
    "macro-arg-count",
    "missing-material",
    "missing-texture",
    "model-unreadable",
    "navmesh-seed",
    "navmesh-stray-part",
    "navmesh-tile-failed",
    "non-utf8-filename",
    "non-windows-binarization",
    "old-tree-left",
    "prebinarized-file",
    "prefix-slash",
    "prerapified-file",
    "render-file-limit",
    "render-missing-proxy",
    "render-missing-texture",
    "render-texture-budget",
    "sheet-model",
    "unquoted-string",
    "unsafe-header",
    "unsafe-path",
    "unsupported-file",
    "unterminated-comment",
];

/// Where the cache lives, and which program version the cache files belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CacheOptions {
    /// The directory of the cache files. The caller creates it; dayzmake creates it with mode 0700 on unix.
    pub dir: PathBuf,
    /// The version of the program that builds the indexes, for the cached types of that program.
    pub tool_version: String,
    /// The names of the warnings that the program raises in a build, in addition to those of this library.
    pub warning_names: Vec<&'static str>,
    /// Why there is no directory, see [`CacheOptions::without_dir`].
    unavailable: Option<String>,
}

impl CacheOptions {
    /// The cache of the program `tool_version` in `dir`.
    #[must_use]
    pub fn new(dir: PathBuf, tool_version: impl Into<String>) -> Self {
        CacheOptions {
            dir,
            tool_version: tool_version.into(),
            warning_names: Vec::new(),
            unavailable: None,
        }
    }

    /// No cache, for a program that finds no directory for it. [`cached`] then builds each index again, and
    /// gives the warning `api-cache` with `reason`. [`CacheOptions::dir`] is empty.
    #[must_use]
    pub fn without_dir(reason: impl Into<String>, tool_version: impl Into<String>) -> Self {
        CacheOptions {
            unavailable: Some(reason.into()),
            ..CacheOptions::new(PathBuf::new(), tool_version)
        }
    }

    /// Adds the names of the warnings that the program raises in a build. [`cached`] does not store an index
    /// whose build gave a warning with a name that it does not know.
    #[must_use]
    pub fn with_warning_names(mut self, names: &[&'static str]) -> Self {
        self.warning_names.extend_from_slice(names);
        self
    }

    /// All names that a cache file can hold.
    fn known_names(&self) -> impl Iterator<Item = &&'static str> {
        WARNINGS
            .iter()
            .chain(crate::p3d::check::codes())
            .chain(&self.warning_names)
    }
}

/// Size and modification time of a file an index was built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct InputStamp {
    /// Path of the input file.
    pub path: PathBuf,
    /// Size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: u128,
}

impl InputStamp {
    /// The stamp of `path`, `size` bytes long, last changed at `mtime_ns` nanoseconds after the Unix epoch.
    #[must_use]
    pub fn new(path: PathBuf, size: u64, mtime_ns: u128) -> Self {
        InputStamp {
            path,
            size,
            mtime_ns,
        }
    }
}

/// Size and modification time of each input.
///
/// # Errors
///
/// Returns an error when an input cannot be read.
pub fn stamps(inputs: &[PathBuf]) -> Result<Vec<InputStamp>, Error> {
    inputs
        .iter()
        .map(|path| {
            let meta = fs::metadata(path).map_err(|e| error!("{}: {e}", path.display()))?;
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            Ok(InputStamp {
                path: path.clone(),
                size: meta.len(),
                mtime_ns,
            })
        })
        .collect()
}

/// An index the cache can store: it knows its format and inputs.
pub trait Cacheable: Serialize + DeserializeOwned {
    /// Whether this is of the current format and was made from exactly `want` by the program
    /// `tool_version`.
    fn is_current(&self, want: &[InputStamp], tool_version: &str) -> bool;
    /// Records the inputs the index was built from.
    fn set_inputs(&mut self, inputs: Vec<InputStamp>);
}

/// A cache file, as it is read.
#[derive(Deserialize)]
struct Stored<T> {
    warnings: Vec<Noted>,
    index: T,
}

/// A cache file, as it is written.
#[derive(Serialize)]
struct Storing<'a, T> {
    warnings: &'a [Noted],
    index: &'a T,
}

/// The warnings of a build, up to [`MAX_OF_A_NAME`] of each name.
#[derive(Default)]
struct PerName {
    warnings: Vec<Noted>,
    counts: BTreeMap<Option<&'static str>, usize>,
}

impl Keep for PerName {
    fn keep(&mut self, warning: &Warning) {
        if warning.name == Some(CACHE_WARNING) {
            return;
        }
        let group = match warning.kind {
            WarningKind::Note => None,
            WarningKind::Warning => warning.name,
        };
        let count = self.counts.entry(group).or_default();
        *count = count.saturating_add(1);
        if *count <= MAX_OF_A_NAME {
            self.warnings.push(Noted::of(warning));
        } else if *count == MAX_OF_A_NAME + 1 {
            let more = Warning::new(
                group,
                format!(
                    "the build of this index gave more than {MAX_OF_A_NAME} warnings of this kind; \
                     the cache does not keep them"
                ),
            );
            self.warnings.push(Noted::of(&more));
        }
    }

    fn is_full(&self, name: Option<&str>) -> bool {
        self.counts
            .iter()
            .any(|(group, count)| *group == name && *count > MAX_OF_A_NAME)
    }
}

/// The index of `file` with the warnings of its build.
fn load<T: Cacheable>(
    file: &Path,
    want: &[InputStamp],
    options: &CacheOptions,
) -> Option<(T, Vec<Warning>)> {
    let bytes = fs::read(file).ok()?;
    let stored: Stored<T> = serde_json::from_slice(&bytes).ok()?;
    if !stored.index.is_current(want, &options.tool_version) {
        return None;
    }
    let warnings = stored
        .warnings
        .into_iter()
        .map(|noted| noted.warning(options.known_names()))
        .collect::<Option<Vec<_>>>()?;
    Some((stored.index, warnings))
}

/// Write `index` and `warnings` as JSON into `<key>.json` of `dir`, atomically.
fn store<T: Serialize>(dir: &Path, key: &str, index: &T, warnings: &[Noted]) -> Result<(), Error> {
    let json = serde_json::to_vec(&Storing { warnings, index })
        .map_err(|e| error!("cannot serialize the index: {e}"))?;
    write_atomic(dir, &format!("{key}.json"), &json)
}

/// Write `bytes` to the file `name` of `dir` through an exclusively created temp file in the same directory
/// and a rename.
pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    write_renamed(dir, name, bytes, true)
}

/// [`write_atomic`] that does not wait for the disk. After a power loss the file can be empty or damaged, so use
/// it only for a file that its reader checks. The picture cache does: it reads the start and the end of a PNG
/// file and the SHA-1 of the picture in the notes, and draws a damaged picture again.
#[cfg(feature = "render")]
pub(crate) fn write_unsynced(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    write_renamed(dir, name, bytes, false)
}

/// The body of [`write_atomic`]; `sync` waits until the bytes are on the disk before the rename.
fn write_renamed(dir: &Path, name: &str, bytes: &[u8], sync: bool) -> Result<(), Error> {
    let mut attempts = 0;
    let (tmp, mut file) = loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tmp = dir.join(format!(".{name}.{}.{nanos}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => break (tmp, f),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempts < 5 => attempts += 1,
            Err(e) => return Err(error!("{}: {e}", tmp.display())),
        }
    };
    // Whatever fails from here on, do not leave the temp file behind. Its removal error adds nothing.
    let result = file
        .write_all(bytes)
        .and_then(|()| if sync { file.sync_all() } else { Ok(()) })
        .map_err(|e| error!("{}: {e}", tmp.display()))
        .and_then(|()| {
            fs::rename(&tmp, dir.join(name)).map_err(|e| error!("cannot store {name}: {e}"))
        });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn cache_warning(warnings: &mut dyn WarningSink, msg: &str) {
    warnings.warn(Warning::new(Some(CACHE_WARNING), msg));
}

/// The key of a cache file: only `[A-Za-z0-9_.-]`, never empty, so that it cannot leave `options.dir`.
fn check_key(key: &str) -> Result<(), Error> {
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return Err(error!("invalid cache key \"{key}\""));
    }
    Ok(())
}

/// The cached index `key`, or the result of `build` when there is none, it does not parse, has another
/// format, was made by another program version, or was made from other inputs (size or mtime). `refresh`
/// always builds. A corrupt cache file is replaced, never an error.
///
/// The warnings of `build` go to `warnings`, and the cache file keeps them. A call that uses the file gives them
/// again, in the same order. Thus a program must not store them itself, or it gets each one twice.
///
/// - The file keeps the warnings that `warnings` drops (a muted name, a full quota). Thus
///   [`WarningSink::is_suppressed`] of the sink of `build` is false until the file is full for that name.
/// - The file keeps 100 warnings of each name; notes and warnings without a name are one group. After more, a
///   call that uses the file gives one more warning of this name, which says so.
/// - The file does not keep `api-cache`.
/// - `build` can give the names of this library and those of [`CacheOptions::with_warning_names`]. With
///   another name, the index is not stored, and the caller gets `api-cache` with the name.
///
/// # Errors
///
/// Returns an error when `key` has characters outside `[A-Za-z0-9_.-]`, an input cannot be read or `build`
/// fails. A cache that cannot be written is a warning (`api-cache`): the freshly built index is returned.
pub fn cached<T: Cacheable>(
    options: &CacheOptions,
    key: &str,
    inputs: &[PathBuf],
    refresh: bool,
    warnings: &mut dyn WarningSink,
    build: impl FnOnce(&mut dyn WarningSink) -> Result<T, Error>,
) -> Result<T, Error> {
    check_key(key)?;
    if let Some(reason) = &options.unavailable {
        cache_warning(
            warnings,
            &format!("{reason}; the index is built without a cache"),
        );
        let want = stamps(inputs)?;
        let mut index = build(warnings)?;
        index.set_inputs(want);
        return Ok(index);
    }
    let want = stamps(inputs)?;
    let file = options.dir.join(format!("{key}.json"));
    if !refresh && let Some((index, stored)) = load(&file, &want, options) {
        for warning in stored {
            warnings.warn(warning);
        }
        return Ok(index);
    }
    let mut recorded = Recorded {
        inner: warnings,
        kept: PerName::default(),
    };
    let mut index = build(&mut recorded)?;
    index.set_inputs(want);
    let PerName {
        warnings: noted,
        counts,
    } = recorded.kept;
    let unknown = counts
        .keys()
        .flatten()
        .find(|name| !options.known_names().any(|have| have == *name));
    // The index is right either way; a cache that cannot be written only costs time.
    if let Some(name) = unknown {
        // an older index of the key must not come back; most calls have none
        let _ = fs::remove_file(&file);
        cache_warning(
            warnings,
            &format!(
                "the index is not stored: the cache does not know the warning name \"{name}\""
            ),
        );
    } else if let Err(e) = store(&options.dir, key, &index, &noted) {
        cache_warning(warnings, &format!("cannot write the cache: {e}"));
    }
    Ok(index)
}

/// The first 8 hex digits of the SHA-1 of the canonical `dir`, for cache keys of mods.
#[must_use]
pub fn dir_hash(dir: &Path) -> String {
    use sha1::{Digest, Sha1};
    let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let text = canonical.to_string_lossy();
    let mut hex = String::new();
    for b in Sha1::digest(text.as_bytes()).iter().take(4) {
        let _ = write!(hex, "{b:02x}"); // writing to a String cannot fail
    }
    hex
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The names in the sources of `dir`: the literal after one of the markers that raise a warning.
    fn names_in_sources(dir: &Path, names: &mut BTreeSet<String>) {
        const MARKERS: [&str; 6] = [
            "Some(",
            "(\"texture\", ",
            "(\"material\", ",
            "capped: ",
            "unsafe_path: ",
            ": &str = ",
        ];
        for entry in fs::read_dir(dir).expect("a source folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                names_in_sources(&path, names);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path).expect("a source file");
            for marker in MARKERS {
                for rest in text.split(marker).skip(1) {
                    if let Some((name, _)) = rest
                        .trim_start()
                        .strip_prefix('"')
                        .and_then(|lit| lit.split_once('"'))
                        && name.contains('-')
                        && !name.starts_with('-')
                        && !name.ends_with('-')
                        && name
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                    {
                        names.insert(name.to_string());
                    }
                }
            }
        }
    }

    #[test]
    fn the_list_has_every_warning_name_of_the_sources() {
        let mut names = BTreeSet::new();
        names_in_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut names,
        );
        // the `format` of the JSON of a model, not a warning
        names.remove("dayzmake-mlod");
        assert!(names.len() >= 40, "the scan found only {names:?}");
        let missing: Vec<&String> = names
            .iter()
            .filter(|name| !WARNINGS.contains(&name.as_str()))
            .collect();
        assert!(missing.is_empty(), "not in WARNINGS: {missing:?}");
    }

    /// The cache key must not change between releases: `printf %s /nonexistent/dayzmake-pin/mod | sha1sum`.
    #[test]
    fn dir_hash_is_the_first_eight_hex_digits_of_the_sha1_of_the_path() {
        assert_eq!(
            dir_hash(Path::new("/nonexistent/dayzmake-pin/mod")),
            "996712c3"
        );
    }
}
