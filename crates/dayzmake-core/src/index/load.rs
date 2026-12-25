//! The catalogue, the files and the config of a game folder and of mod folders, in one call ([`load`]).
//!
//! The caller says where the game and the mods are ([`resolve_mod`](super::mods::resolve_mod) gives a
//! [`ModSource`]) and where the cache is ([`LoadOptions`]). Each source has its own cache files for its config
//! and for the shapes of its models.
//!
//! ```
//! use std::fs::{self, File};
//! use dayzmake_core::index::cache::CacheOptions;
//! use dayzmake_core::index::load::{LoadOptions, load};
//! use dayzmake_core::index::steam::Branch;
//! use dayzmake_core::pbo::PBO;
//! use dayzmake_core::warning::Warnings;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // a game folder with one config
//! let tmp = tempfile::tempdir()?;
//! let game = tmp.path().join("game");
//! fs::create_dir_all(game.join("addons"))?;
//! fs::create_dir_all(tmp.path().join("cache"))?;
//! let mut pbo = PBO::new();
//! pbo.insert_entry("config.cpp", b"class CfgVehicles { class House {}; };".to_vec())?;
//! pbo.write(&mut File::create(game.join("addons/config.pbo"))?)?;
//!
//! let cache = CacheOptions::new(tmp.path().join("cache"), "1.0");
//! let options = LoadOptions::new(cache, Branch::Stable, "stable build 1");
//! let loaded = load(&game, &[], &options, &mut Warnings::new())?;
//! assert_eq!(loaded.sources[0].name, "vanilla");
//! assert!(loaded.config.live("cfgvehicles/house").is_some());
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;
use std::io::Error;
use std::path::{Path, PathBuf};

use super::cache::{CacheOptions, InputStamp, cached, stamps};
use super::catalogue::{Catalogue, ShapeIndex, ShapeOptions};
use super::config::{ConfigLayer, ConfigSource, build_source, merge_sources};
use super::config::{vanilla_config_pbos, vanilla_config_pbos_with_warnings};
use super::files::{FileEntry, FileIndexOptions, FileLookup, files, pbo_files_with};
use super::mods::{ModSource, unique_names};
use super::steam::Branch;
use super::stringtable::{self, Stringtable};
use crate::error::printable;
use crate::warning::{Warning, WarningSink, Warnings};

/// What [`load`] and [`load_config`] need besides the folders.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LoadOptions {
    /// The cache of the config and of the shapes of each source.
    pub cache: CacheOptions,
    /// The branch of the game; it is a part of the names of the cache files.
    pub branch: Branch,
    /// What the game is, for example `stable build 123`: the build of the config.
    pub build: String,
    /// The language of the texts of the catalogue, as in the header of `stringtable.csv`.
    pub language: String,
    /// Build the indexes again when the cache is current.
    pub refresh: bool,
    /// Also pass on the warnings about single stringtable rows (`api-stringtable-row`). The tables of the game
    /// have such rows, and a user cannot change them.
    pub verbose: bool,
}

impl LoadOptions {
    /// The options with the cache `cache`, for the game `build` of `branch`: texts in `english`, no refresh,
    /// not verbose.
    #[must_use]
    pub fn new(cache: CacheOptions, branch: Branch, build: impl Into<String>) -> Self {
        LoadOptions {
            cache,
            branch,
            build: build.into(),
            language: "english".to_string(),
            refresh: false,
            verbose: false,
        }
    }

    /// Sets [`LoadOptions::language`].
    #[must_use]
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    /// Sets [`LoadOptions::refresh`].
    #[must_use]
    pub fn with_refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }

    /// Sets [`LoadOptions::verbose`].
    #[must_use]
    pub fn with_verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }
}

/// What was read of one selected source.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceInfo {
    /// `vanilla` or the name of the mod.
    pub name: String,
    /// The classes of its config; `None` when the config of the mod was not read.
    pub classes: Option<usize>,
    /// The build of the game, as the cache file of its config has it; `None` for a mod.
    pub build: Option<String>,
    /// The models of the source; `None` when they were not read ([`load_config`], or a bad mod).
    pub models: Option<usize>,
    /// The `.p3d` entries of the source that are not models.
    pub not_models: u64,
}

impl SourceInfo {
    fn new(name: &str) -> Self {
        SourceInfo {
            name: name.to_string(),
            classes: None,
            build: None,
            models: None,
            not_models: 0,
        }
    }
}

/// The catalogue of the selected sources and what goes with it. It can be shared by threads.
#[non_exhaustive]
pub struct Loaded {
    /// The catalogue.
    pub catalogue: Catalogue,
    /// Every selected source: `vanilla`, then the mods.
    pub sources: Vec<SourceInfo>,
    /// The file that wins for each path.
    pub files: FileLookup,
    /// The folder of each source whose models were read, by its name.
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
    options: &LoadOptions,
    warnings: &mut dyn WarningSink,
) -> Result<(Vec<FileEntry>, ShapeIndex), Error> {
    // the game folder can hold mods, which are not part of the game
    let (mut walk, mut shape_options) = (FileIndexOptions::default(), ShapeOptions::default());
    if game {
        walk = walk.without_mod_folders();
        shape_options = shape_options.without_mod_folders();
    }
    // the walk of `files` gives the warnings of the folders on each run; the cache must not keep them
    shape_options = shape_options.without_folder_warnings();
    let inputs = pbo_files_with(root, &walk, &mut Warnings::new())?;
    // no quota: the sink of the caller has one
    let mut listed = Warnings::new();
    listed.unlimited();
    let list = files(root, name, &walk, &mut listed)?;
    let shapes = cached(
        &options.cache,
        key,
        &inputs,
        options.refresh,
        warnings,
        |w| {
            // the walk of `files` gives the warnings about damaged PBOs too
            let mut unlisted = Unlisted {
                inner: w,
                listed: listed.warnings(),
            };
            ShapeIndex::build(root, name, &shape_options, &mut unlisted)
        },
    )?;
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

/// The merged config of the game at `game` and of `mods`, and what was read of each source. The PBOs of all
/// sources are sorted together by `requiredAddons` (ties: the game, then the mods in order, then the path).
///
/// The names of `mods` are made unique first ([`unique_names`]).
///
/// # Errors
///
/// Returns an error when the game has no PBOs or a file of it cannot be read. A mod or PBO that cannot be read
/// is skipped with a warning (`api-bad-mod`, `api-bad-config`).
pub fn load_config(
    game: &Path,
    mods: &[ModSource],
    options: &LoadOptions,
    warnings: &mut dyn WarningSink,
) -> Result<(ConfigLayer, Vec<SourceInfo>), Error> {
    let mods = named(mods);
    config_of(game, &mods, options, warnings)
}

fn named(mods: &[ModSource]) -> Vec<ModSource> {
    let mut mods = mods.to_vec();
    unique_names(&mut mods);
    mods
}

/// [`load_config`] of mods that have unique names.
fn config_of(
    game: &Path,
    mods: &[ModSource],
    options: &LoadOptions,
    warnings: &mut dyn WarningSink,
) -> Result<(ConfigLayer, Vec<SourceInfo>), Error> {
    let branch = options.branch.name();
    let cached_config = |key: &str,
                         pbos: &[(PathBuf, String)],
                         name: &str,
                         build: &str,
                         vanilla: bool,
                         warnings: &mut dyn WarningSink| {
        let inputs: Vec<PathBuf> = pbos.iter().map(|(p, _)| p.clone()).collect();
        cached::<ConfigSource>(
            &options.cache,
            key,
            &inputs,
            options.refresh,
            warnings,
            |w| build_source(name, build, vanilla, pbos, w),
        )
    };
    let pbos = vanilla_config_pbos_with_warnings(game, warnings)?;
    let key = format!("config-vanilla-{branch}");
    let vanilla = cached_config(&key, &pbos, "vanilla", &options.build, true, warnings)?;
    let mut info = SourceInfo::new("vanilla");
    info.classes = Some(vanilla.class_count());
    info.build = Some(vanilla.build.clone());
    let mut infos = vec![info];
    let mut sources = vec![vanilla];
    for m in mods {
        let mut info = SourceInfo::new(&m.name);
        let key = format!("config-{}", m.cache_key(options.branch));
        match cached_config(&key, &relative_pbos(m), &m.name, branch, false, warnings) {
            Ok(source) => {
                info.classes = Some(source.class_count());
                sources.push(source);
            }
            Err(e) => warnings.warn(
                Warning::new(
                    Some("api-bad-mod"),
                    format!("skipping mod {}: {e}", printable(&m.name)),
                )
                .in_file(m.dir.display().to_string()),
            ),
        }
        infos.push(info);
    }
    let merged = merge_sources(sources, &options.build, warnings);
    Ok((merged, infos))
}

/// The PBOs of a mod, each with its `/`-separated name below the mod folder.
fn relative_pbos(m: &ModSource) -> Vec<(PathBuf, String)> {
    m.pbos
        .iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&m.dir)
                .unwrap_or(p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (p.clone(), rel)
        })
        .collect()
}

/// The catalogue of the game at `game` and of `mods`, with the files, the config and the stamps of the PBOs.
/// The caches of the config and of the shapes of each source are built again when they are stale.
///
/// `game` is the game folder, the one with `dta` and `addons`. Mod folders in it are not a part of the game.
/// The names of `mods` are made unique first ([`unique_names`]); [`Loaded::sources`] has the names.
///
/// # Errors
///
/// Returns an error when the game cannot be read or a PBO of a mod is missing. A mod whose models cannot be
/// read is skipped with a warning (`api-bad-mod`).
pub fn load(
    game: &Path,
    mods: &[ModSource],
    options: &LoadOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Loaded, Error> {
    let mods = named(mods);
    // the stamps come before anything is read, so that a change during the load is seen
    let pbos = vanilla_config_pbos(game)?;
    let mut walks = vec![(
        game.to_path_buf(),
        FileIndexOptions::default().without_mod_folders(),
    )];
    let mut known: Vec<PathBuf> = pbos.iter().map(|(file, _)| file.clone()).collect();
    for m in &mods {
        walks.push((m.dir.clone(), FileIndexOptions::default()));
        known.extend(relative_pbos(m).into_iter().map(|(file, _)| file));
    }
    let inputs = Inputs::take(walks, known)?;
    let (config, mut sources) = config_of(game, &mods, options, warnings)?;
    let key = format!("shapes-vanilla-{}", options.branch.name());
    let vanilla = source(game, "vanilla", &key, true, options, warnings)?;
    let mut table = Stringtable::new();
    table.merge(table_of(&pbos, options.verbose, warnings));
    let mut roots = BTreeMap::from([("vanilla".to_string(), game.to_path_buf())]);
    let mut loaded = vec![vanilla];
    for m in &mods {
        let key = format!("shapes-{}", m.cache_key(options.branch));
        match source(&m.dir, &m.name, &key, false, options, warnings) {
            Ok(one) => {
                loaded.push(one);
                table.merge(table_of(&relative_pbos(m), options.verbose, warnings));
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

    let (mut lists, mut shapes) = (Vec::new(), Vec::new());
    for (list, index) in loaded {
        if let Some(info) = sources.iter_mut().find(|info| info.name == index.source) {
            info.models = Some(index.models.len());
            info.not_models = index.not_models;
        }
        lists.push(list);
        shapes.push(index);
    }
    let lookup = FileLookup::new(lists);
    let catalogue = Catalogue::new(&lookup, shapes, &config, &table, &options.language);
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
