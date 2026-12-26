//! From the catalogue to a scene: the options of a class and the files of the game and the mods.

use std::collections::BTreeMap;
use std::io::Error;
use std::path::PathBuf;

use super::{Assets, SceneOptions};
use crate::index::catalogue::{Catalogue, CatalogueEntry};
use crate::index::config::{ConfigLayer, PropValue};
use crate::index::config_query::ClassView;
use crate::index::files::{FileEntry, FileLookup};
use crate::index::headers::{Located, PboHeaders, ReadError};

/// Most bytes of one file that [`LookupAssets`] reads.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Most selections of `hiddenSelections` of a class that are used.
const MAX_SELECTIONS: usize = 1024;

/// The [`Assets`] of a [`FileLookup`]: the file that the engine takes for a path, read from its PBO.
///
/// A file of more than 256 MiB is an error.
///
/// The header of each PBO is parsed once and kept, at most 256 MiB for all the PBOs together: the headers that
/// were used longest ago are dropped to make room, and are parsed again when needed. A PBO whose length or time
/// changes is parsed again. The files of a PBO whose header alone does not fit are errors.
#[derive(Debug)]
#[non_exhaustive]
pub struct LookupAssets<'a> {
    lookup: &'a FileLookup,
    roots: BTreeMap<String, PathBuf>,
    headers: PboHeaders,
}

impl<'a> LookupAssets<'a> {
    /// The files of `lookup`. `roots` gives the folder of each source of the lookup (the game or a mod), by
    /// the name of the source.
    #[must_use]
    pub fn new(lookup: &'a FileLookup, roots: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        Self {
            lookup,
            roots: roots.into_iter().collect(),
            headers: PboHeaders::default(),
        }
    }
}

impl LookupAssets<'_> {
    /// The file of the lookup at `path` and where it is in its PBO now; the place is [`None`] when it cannot be
    /// found there.
    pub(crate) fn locate(&mut self, path: &str) -> Option<(&FileEntry, Option<Located>)> {
        let entry = self.lookup.get(path)?;
        let root = self.roots.get(&entry.pbo.source);
        let located = root.and_then(|root| self.headers.locate(root, entry));
        Some((entry, located))
    }

    /// [`Assets::read`] with the file of the lookup and the place that the bytes are from.
    pub(crate) fn read_located(&mut self, path: &str) -> Option<ReadLocated<'_>> {
        let entry = self.lookup.get(path)?;
        let read = match self.roots.get(&entry.pbo.source) {
            Some(root) => self.headers.read_located(root, entry, MAX_FILE_BYTES),
            None => Err(ReadError::from(error!(
                "the folder of its source is not known"
            ))),
        };
        Some((entry, read))
    }
}

/// What [`LookupAssets::read_located`] gives for a file of the lookup.
pub(crate) type ReadLocated<'a> = (&'a FileEntry, Result<(Vec<u8>, Located), ReadError>);

impl Assets for LookupAssets<'_> {
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>> {
        let (_, read) = self.read_located(path)?;
        Some(match read {
            Ok((data, _)) => Ok(data),
            Err(failed) => Err(failed.why),
        })
    }
}

/// The [`SceneOptions`] that draw what `entry` of `catalogue` measures.
///
/// A class has its start state ([`CatalogueEntry::start_values`], or all parts for a class with
/// [`CatalogueEntry::all_parts_hidden`]) and its `hiddenSelectionsTextures` and
/// `hiddenSelectionsMaterials`, also inherited ones. A class with [`CatalogueEntry::reversed`] is turned as in
/// the game. An entry without a class draws the whole model, with the axes of the file. The attachment slots and
/// the seats of `catalogue` are not drawn.
///
/// `config` is the config the catalogue was built from.
#[must_use]
pub fn entry_scene_options(
    catalogue: &Catalogue,
    config: &ConfigLayer,
    entry: &CatalogueEntry,
) -> SceneOptions {
    let mut options = SceneOptions {
        skip_proxies: catalogue.slots().clone(),
        skip_seats: catalogue.seats().clone(),
        reversed: entry.reversed,
        model_path: entry.model.clone(),
        ..SceneOptions::default()
    };
    let Some(class) = &entry.class else {
        return options;
    };
    if !entry.all_parts_hidden {
        options.start_values = Some(entry.start_values.clone());
    }
    let mut view = ClassView::new(config);
    let names = strings(&mut view, class, "hiddenSelections");
    options.textures = by_selection(
        &names,
        strings(&mut view, class, "hiddenSelectionsTextures"),
    );
    options.materials = by_selection(
        &names,
        strings(&mut view, class, "hiddenSelectionsMaterials"),
    );
    options
}

/// The array `name` of the class; an item that is not a string is empty.
fn strings(view: &mut ClassView<'_>, class: &str, name: &str) -> Vec<String> {
    match view.property(class, name) {
        Some(PropValue::Array(items)) => items
            .into_iter()
            .take(MAX_SELECTIONS)
            .map(|item| match item {
                PropValue::String(text) => text,
                _ => String::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `values` by the lower-case name of its selection. The first selection of a name counts.
fn by_selection(names: &[String], values: Vec<String>) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for (name, value) in names.iter().zip(values) {
        found.entry(name.to_ascii_lowercase()).or_insert(value);
    }
    found
}
