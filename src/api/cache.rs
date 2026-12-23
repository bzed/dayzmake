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
use dayzmake_core::warning::{Warning, WarningSink};

/// The version of this program; a cache of another version is stale.
const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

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
pub fn cached<T: Cacheable>(
    key: &str,
    inputs: &[PathBuf],
    refresh: bool,
    warnings: &mut dyn WarningSink,
    build: impl FnOnce(&mut dyn WarningSink) -> Result<T, Error>,
) -> Result<T, Error> {
    check_key(key)?;
    let Ok(dir) = cache_dir().inspect_err(|e| {
        warnings.warn(Warning::new(
            Some("api-cache"),
            format!("{e}; the index is built without a cache"),
        ));
    }) else {
        let want = stamps(inputs)?;
        let mut index = build(warnings)?;
        index.set_inputs(want);
        return Ok(index);
    };
    dayzmake_core::index::cache::cached(
        &CacheOptions::new(dir, TOOL_VERSION),
        key,
        inputs,
        refresh,
        warnings,
        build,
    )
}
