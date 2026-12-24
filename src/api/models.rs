//! Loads the catalogue of the models and classes of the game and of the selected mods, for `dayzmake model`.
//!
//! The catalogue itself is [`dayzmake_core::index::catalogue`]; this module finds the sources, reads their
//! caches and joins them.

use std::collections::BTreeMap;
use std::io::Error;
use std::path::{Path, PathBuf};

use dayzmake_core::error::printable;
use dayzmake_core::index::catalogue::{Catalogue, ShapeIndex, ShapeOptions};
use dayzmake_core::index::config::ConfigLayer;
use dayzmake_core::index::files::{FileEntry, FileIndexOptions, FileLookup, files, pbo_files_with};
use dayzmake_core::index::stringtable::{self, Stringtable};
use dayzmake_core::warning::{Warning, WarningSink, Warnings};

use super::cache::{InputStamp, stamps};
use super::{ApiContext, cache, config_of, locate_mods, mod_key, relative_pbos};

/// The catalogue and what the commands need besides it.
#[non_exhaustive]
pub struct Loaded {
    /// The catalogue.
    pub catalogue: Catalogue,
    /// The sources that are selected: `vanilla`, then the mods.
    pub sources: Vec<String>,
    /// The file that wins for each path.
    pub files: FileLookup,
    /// The folder of each source, by its name.
    pub roots: BTreeMap<String, PathBuf>,
    /// The config of the sources.
    pub config: ConfigLayer,
    /// The PBOs of the sources as they were before the catalogue was read. A picture can be drawn from any
    /// of them.
    pub inputs: Inputs,
}

/// The files that pictures are drawn from, with their sizes and times.
///
/// [`Inputs`] is taken before a file is listed or read. So a file that changes later has a stamp that is not
/// the taken one, and [`Inputs::unchanged`] tells it.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// The folders whose PBOs are listed, with the options of the walk.
    walks: Vec<(PathBuf, FileIndexOptions)>,
    /// The PBOs that are known without a walk.
    files: Vec<PathBuf>,
    /// The stamps of `files` and of the PBOs of `walks`, in the order in which the sources load.
    listed: Vec<InputStamp>,
    /// The stamps of the files that [`Inputs::add`] added.
    added: Vec<InputStamp>,
}

impl Inputs {
    /// Stamps `files` and the PBOs below the folders of `walks`. A folder that cannot be listed adds
    /// nothing; loading it gives the error or the warning.
    ///
    /// # Errors
    ///
    /// Returns an error when a file cannot be read.
    fn take(walks: Vec<(PathBuf, FileIndexOptions)>, files: Vec<PathBuf>) -> Result<Self, Error> {
        let mut inputs = Inputs {
            walks,
            files,
            listed: Vec::new(),
            added: Vec::new(),
        };
        inputs.listed = inputs.list()?;
        Ok(inputs)
    }

    fn list(&self) -> Result<Vec<InputStamp>, Error> {
        let mut list = self.files.clone();
        for (root, options) in &self.walks {
            // the walk of the load gives the warnings of the folder
            list.extend(pbo_files_with(root, options, &mut Warnings::new()).unwrap_or_default());
        }
        stamps(&list)
    }

    /// Adds one more file, as it is now.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read.
    pub fn add(&mut self, file: PathBuf) -> Result<(), Error> {
        self.added.extend(stamps(&[file])?);
        Ok(())
    }

    /// The stamps of all the files.
    #[must_use]
    pub fn stamps(&self) -> Vec<InputStamp> {
        self.listed.iter().chain(&self.added).cloned().collect()
    }

    /// True if the folders still have the same PBOs and no file changed since its stamp was taken.
    #[must_use]
    pub fn unchanged(&self) -> bool {
        let added: Vec<PathBuf> = self.added.iter().map(|stamp| stamp.path.clone()).collect();
        // a file that is gone is a change
        self.list().is_ok_and(|now| now == self.listed)
            && stamps(&added).is_ok_and(|now| now == self.added)
    }
}

/// Passes on the warnings that are not in `listed`.
struct Unlisted<'a> {
    inner: &'a mut dyn WarningSink,
    listed: &'a [Warning],
}

impl WarningSink for Unlisted<'_> {
    fn warn(&mut self, warning: Warning) {
        if !self.listed.contains(&warning) {
            self.inner.warn(warning);
        }
    }

    fn is_suppressed(&self, name: Option<&str>) -> bool {
        self.inner.is_suppressed(name)
    }
}

/// The files and the shapes of one source.
fn source(
    root: &Path,
    name: &str,
    key: &str,
    game: bool,
    refresh: bool,
    warnings: &mut dyn WarningSink,
) -> Result<(Vec<FileEntry>, ShapeIndex), Error> {
    // the game folder can hold mods, which are not part of the game
    let (mut options, mut shape_options) = (FileIndexOptions::default(), ShapeOptions::default());
    if game {
        options = options.without_mod_folders();
        shape_options = shape_options.without_mod_folders();
    }
    // the walk of `files` gives the warnings of the folders on each run; the cache must not keep them
    shape_options = shape_options.without_folder_warnings();
    let inputs = pbo_files_with(root, &options, &mut Warnings::new())?;
    // no quota: the sink of the caller has one
    let mut listed = Warnings::new();
    listed.unlimited();
    let list = files(root, name, &options, &mut listed)?;
    let shapes = cache::cached(key, &inputs, refresh, warnings, |w| {
        // the walk of `files` gives the warnings about damaged PBOs too
        let mut unlisted = Unlisted {
            inner: w,
            listed: listed.warnings(),
        };
        ShapeIndex::build(root, name, &shape_options, &mut unlisted)
    })?;
    for warning in listed.into_warnings() {
        warnings.warn(warning);
    }
    Ok((list, shapes))
}

/// The stringtable of `pbos`. The warnings about single rows (`api-stringtable-row`) are passed on only when
/// `verbose` is set: the tables of the game have such rows, and the user cannot change them.
fn table_of(
    pbos: &[(PathBuf, String)],
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Stringtable {
    let mut all = Warnings::new();
    let table = stringtable::read_source(pbos, &mut all);
    for warning in all.into_warnings() {
        if verbose || warning.name != Some("api-stringtable-row") {
            warnings.warn(warning);
        }
    }
    table
}

/// The catalogue of the game and of the mods of `ctx`, with the texts in `language`. The caches of the
/// config and of the shapes of each source are built again when they are stale. With `lines`, one line for
/// each source says what was read, for `-v`; `verbose` also passes on the warnings about single stringtable rows.
///
/// # Errors
///
/// Returns an error when the install or a selected mod is missing or the game cannot be read. A mod whose
/// models cannot be read is skipped with a warning (`api-bad-mod`).
pub fn load_catalogue(
    ctx: &ApiContext,
    language: &str,
    verbose: bool,
    lines: &mut Vec<String>,
    warnings: &mut dyn WarningSink,
) -> Result<Loaded, Error> {
    let found = locate_mods(ctx, true, warnings)?;
    // the stamps come before anything is read, so that a change during the load is seen
    let pbos = dayzmake_core::index::config::vanilla_config_pbos(&found.game)?;
    let mut walks = vec![(
        found.game.clone(),
        FileIndexOptions::default().without_mod_folders(),
    )];
    let mut known: Vec<PathBuf> = pbos.iter().map(|(file, _)| file.clone()).collect();
    for m in &found.mods {
        walks.push((m.dir.clone(), FileIndexOptions::default()));
        known.extend(relative_pbos(m).into_iter().map(|(file, _)| file));
    }
    let inputs = Inputs::take(walks, known)?;
    let config = config_of(ctx, &found, lines, warnings)?;
    let key = format!("shapes-vanilla-{}", ctx.branch.name());
    let vanilla = source(&found.game, "vanilla", &key, true, ctx.refresh, warnings)?;
    let mut table = Stringtable::new();
    table.merge(table_of(&pbos, verbose, warnings));
    let mut roots = BTreeMap::from([("vanilla".to_string(), found.game.clone())]);
    let mut loaded = vec![vanilla];
    for m in &found.mods {
        let key = format!("shapes-{}", mod_key(m, ctx.branch));
        match source(&m.dir, &m.name, &key, false, ctx.refresh, warnings) {
            Ok(one) => {
                loaded.push(one);
                let pbos = relative_pbos(m);
                table.merge(table_of(&pbos, verbose, warnings));
                roots.insert(m.name.clone(), m.dir.clone());
            }
            Err(e) => warnings.warn(
                Warning::new(
                    Some("api-bad-mod"),
                    format!("skipping the models of mod {}: {e}", printable(&m.name)),
                )
                .in_file(m.dir.display().to_string()),
            ),
        }
    }

    let mut sources = Vec::new();
    let (mut lists, mut shapes) = (Vec::new(), Vec::new());
    for (list, index) in loaded {
        sources.push(index.source.clone());
        lines.push(format!(
            "# models {}: {} models, {} .p3d {}",
            printable(&index.source),
            index.models.len(),
            index.not_models,
            if index.not_models == 1 {
                "entry that is not a model"
            } else {
                "entries that are not models"
            }
        ));
        lists.push(list);
        shapes.push(index);
    }
    let lookup = FileLookup::new(lists);
    let catalogue = Catalogue::new(&lookup, shapes, &config, &table, language);
    Ok(Loaded {
        catalogue,
        sources,
        files: lookup,
        roots,
        config,
        inputs,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{FileIndexOptions, Inputs};

    #[test]
    fn a_file_that_changes_or_appears_after_the_stamps_is_seen() {
        let tmp = tempfile::tempdir().expect("tmp");
        let addons = tmp.path().join("game/Addons");
        fs::create_dir_all(&addons).expect("mkdir");
        let pbo = addons.join("a.pbo");
        let loose = tmp.path().join("m.p3d");
        fs::write(&pbo, b"one").expect("write");
        fs::write(&loose, b"one").expect("write");
        let take = || {
            let walks = vec![(tmp.path().join("game"), FileIndexOptions::default())];
            let mut inputs = Inputs::take(walks, vec![pbo.clone()]).expect("stamps");
            inputs.add(loose.clone()).expect("stamp");
            inputs
        };
        let taken = take();
        assert!(taken.unchanged());
        assert_eq!(taken.stamps().len(), 3);

        fs::write(&pbo, b"three").expect("write");
        assert!(!taken.unchanged());
        let taken = take();
        fs::write(&loose, b"three").expect("write");
        assert!(!taken.unchanged());
        let taken = take();
        fs::write(addons.join("b.pbo"), b"new").expect("write");
        assert!(!taken.unchanged());
        let taken = take();
        fs::remove_file(addons.join("b.pbo")).expect("remove");
        assert!(!taken.unchanged());
    }
}
