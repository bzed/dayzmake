//! The JSON cache of the indexes: the cache directory of this user, and the entry point of `api` and the MCP
//! server.
//!
//! The cache itself is [`dayzmake_core::index::cache`]; this module reads the environment for the directory
//! and gives the core what it needs.

use std::fs;
use std::io::Error;
use std::path::PathBuf;

use dayzmake_core::error;
pub use dayzmake_core::index::cache::{CacheOptions, Cacheable, InputStamp, dir_hash, stamps};
use dayzmake_core::render::PictureCache;
use dayzmake_core::warning::WarningSink;

/// The version of this program; a cache of another version is stale.
const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The names of the warnings of this program. A test reads the sources and fails when one is missing.
const WARNINGS: &[&str] = &[
    "api-bad-config",
    "api-bad-entry",
    "api-bad-mod",
    "api-bad-pbo",
    "api-cache",
    "api-stringtable-row",
    "api-unsafe-entry",
    "api-unsafe-prefix",
    "prebinarized-file",
    "prerapified-file",
];

/// The cache directory, created (mode 0700 on unix) when missing: `$DAYZMAKE_CACHE`, else
/// `$XDG_CACHE_HOME/dayzmake/api`, else `$HOME/.cache/dayzmake/api` (Windows: `%LOCALAPPDATA%\dayzmake\api`).
///
/// # Errors
///
/// Returns an error when no location can be determined or the directory cannot be created.
pub fn cache_dir() -> Result<PathBuf, Error> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let dir = if let Some(d) = var("DAYZMAKE_CACHE") {
        PathBuf::from(d)
    } else if cfg!(windows) {
        var("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join("dayzmake").join("api"))
            .ok_or_else(|| error!("cannot find a cache directory: set DAYZMAKE_CACHE"))?
    } else if let Some(x) = var("XDG_CACHE_HOME") {
        PathBuf::from(x).join("dayzmake/api")
    } else if let Some(h) = var("HOME") {
        PathBuf::from(h).join(".cache/dayzmake/api")
    } else {
        return Err(error!("cannot find a cache directory: set DAYZMAKE_CACHE"));
    };
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&dir)
        .map_err(|e| error!("cannot create the cache directory {}: {e}", dir.display()))?;
    Ok(dir)
}

/// The cache of the pictures: the folder `pictures` of [`cache_dir`].
///
/// # Errors
///
/// As [`cache_dir`].
pub fn pictures() -> Result<PictureCache, Error> {
    Ok(PictureCache::new(
        cache_dir()?.join("pictures"),
        TOOL_VERSION,
    ))
}

/// The folder of the catalogues: the folder `sheet` of [`cache_dir`]. It has one folder for each selection, set of
/// mods and branch, with the pictures of `model sheet` and the versions of `model serve`.
///
/// # Errors
///
/// As [`cache_dir`].
pub fn sheet_dir() -> Result<PathBuf, Error> {
    Ok(cache_dir()?.join("sheet"))
}

/// The options of the index cache of this program: [`cache_dir`], or no cache with the reason when there is
/// none.
#[must_use]
pub fn options() -> CacheOptions {
    match cache_dir() {
        Ok(dir) => CacheOptions::new(dir, TOOL_VERSION),
        Err(e) => CacheOptions::without_dir(e.to_string(), TOOL_VERSION),
    }
    .with_warning_names(WARNINGS)
}

/// The key must be a plain file stem. The core checks it again; this check keeps a bad key from creating the
/// cache directory first.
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
/// format, was made by another dayzmake version, or was made from other inputs (size or mtime). `refresh`
/// always builds. A corrupt cache file is replaced, never an error.
///
/// # Errors
///
/// Returns an error when `key` has characters outside `[A-Za-z0-9_.-]`, an input cannot be read or `build`
/// fails. A cache directory that cannot be found or written is a warning (`api-cache`): the freshly built
/// index is returned.
///
/// A cached index gives the warnings of its build again, see [`dayzmake_core::index::cache::cached`].
pub fn cached<T: Cacheable>(
    key: &str,
    inputs: &[PathBuf],
    refresh: bool,
    warnings: &mut dyn WarningSink,
    build: impl FnOnce(&mut dyn WarningSink) -> Result<T, Error>,
) -> Result<T, Error> {
    check_key(key)?;
    dayzmake_core::index::cache::cached(&options(), key, inputs, refresh, warnings, build)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::{WARNINGS, fs};

    /// The literals after `Some(` in the sources of `dir` that have the form of a warning name.
    fn names_in_sources(dir: &Path, names: &mut BTreeSet<String>) {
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
            for rest in text.split("Some(").skip(1) {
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

    #[test]
    fn the_list_has_every_warning_name_of_the_sources() {
        let mut names = BTreeSet::new();
        names_in_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut names,
        );
        assert!(names.len() >= 8, "the scan found only {names:?}");
        let missing: Vec<&String> = names
            .iter()
            .filter(|name| !WARNINGS.contains(&name.as_str()))
            .collect();
        assert!(missing.is_empty(), "not in WARNINGS: {missing:?}");
    }
}
