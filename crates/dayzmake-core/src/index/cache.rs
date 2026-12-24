//! The index cache: one JSON file per index, rebuilt automatically when an input file changes.
//!
//! The caller names the cache directory and the version of the program that builds the indexes
//! ([`CacheOptions`]); the library reads no environment variable.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::warning::{Warning, WarningSink};

/// Where the cache lives, and which program version the cache files belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CacheOptions {
    /// The directory of the cache files. The caller creates it; dayzmake creates it with mode 0700 on unix.
    pub dir: PathBuf,
    /// The version of the program that builds the indexes, for the cached types of that program.
    pub tool_version: String,
}

impl CacheOptions {
    /// The cache of the program `tool_version` in `dir`.
    #[must_use]
    pub fn new(dir: PathBuf, tool_version: impl Into<String>) -> Self {
        CacheOptions {
            dir,
            tool_version: tool_version.into(),
        }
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

fn load<T: Cacheable>(file: &Path, want: &[InputStamp], tool_version: &str) -> Option<T> {
    let bytes = fs::read(file).ok()?;
    let index: T = serde_json::from_slice(&bytes).ok()?;
    index.is_current(want, tool_version).then_some(index)
}

/// Write `index` as JSON into `<key>.json` of `dir`, atomically.
fn store<T: Serialize>(dir: &Path, key: &str, index: &T) -> Result<(), Error> {
    let json = serde_json::to_vec(index).map_err(|e| error!("cannot serialize the index: {e}"))?;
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
    warnings.warn(Warning::new(Some("api-cache"), msg));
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
    let want = stamps(inputs)?;
    if !refresh
        && let Some(index) = load(
            &options.dir.join(format!("{key}.json")),
            &want,
            &options.tool_version,
        )
    {
        return Ok(index);
    }
    let mut index = build(warnings)?;
    index.set_inputs(want);
    // The index is right either way; a cache that cannot be written only costs time.
    let _ = store(&options.dir, key, &index)
        .inspect_err(|e| cache_warning(warnings, &format!("cannot write the cache: {e}")));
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
    use super::*;

    /// The cache key must not change between releases: `printf %s /nonexistent/dayzmake-pin/mod | sha1sum`.
    #[test]
    fn dir_hash_is_the_first_eight_hex_digits_of_the_sha1_of_the_path() {
        assert_eq!(
            dir_hash(Path::new("/nonexistent/dayzmake-pin/mod")),
            "996712c3"
        );
    }
}
