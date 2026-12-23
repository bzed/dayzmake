//! The model index: every `.p3d` of a game or of a mod, with the way to read it back.
//!
//! [`models`] lists the `*.p3d` entries of the `*.pbo` files of every addons folder below a root, so a model
//! browser can show what an install has. [`read_entry`] reads one of them out of its PBO.
//!
//! The index is [`super::files`] with a `p3d` filter: the walk, its limits and the reading of the headers are
//! the same. Only the header block of each PBO is read, never the entry data, so the listing is cheap for an
//! install with many hundred MB of PBOs.
//!
//! All input is untrusted: PBO bytes and the names in a folder. An entry name that is not a safe relative path
//! (`..`, an absolute path, a drive letter, a device name, a control character) is skipped, the number of models
//! is bounded by [`ModelIndexOptions::max_entries`], and no file-system path is built from PBO content.

use std::io::Error;
use std::path::Path;

use super::config::PboRef;
use super::files::{self, FileEntry, MODEL_NAMES, walk};
use crate::warning::WarningSink;

/// Most models [`ModelIndexOptions::default`] lists.
const DEFAULT_MAX_ENTRIES: usize = 2_000_000;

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
    let listed = walk(
        root,
        source,
        &|name| files::with_extension(name, "p3d"),
        options.max_entries,
        false,
        &MODEL_NAMES,
        warnings,
    )?;
    Ok(listed
        .into_iter()
        .map(|entry| ModelEntry::new(entry.path, entry.pbo))
        .collect())
}

/// The bytes of the model `entry` of `root`.
///
/// # Errors
///
/// Returns an error when the PBO of the entry cannot be opened or read, when the path of the entry is not safe,
/// when the path does not start with the prefix of the PBO, when the PBO does not hold the entry, or when the
/// data of the entry does not lie inside the file.
pub fn read_entry(root: &Path, entry: &ModelEntry) -> Result<Vec<u8>, Error> {
    files::read_entry(root, &FileEntry::new(entry.path.clone(), entry.pbo.clone()))
}
