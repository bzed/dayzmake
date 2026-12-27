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
use super::mods::{ModSource, addon_pbo_files, unique_names};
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
    /// The `.p3d` entries of the source that are not models; 0 also when the models were not read.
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
/// [`load`] takes the stamps before it lists or reads a file for the catalogue. So a PBO that changes, appears or
/// goes away later has stamps that are not the taken ones, and [`Inputs::unchanged`] tells it.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// The game folder.
    game: PathBuf,
    /// The names and the folders of the mods, in load order.
    mods: Vec<(String, PathBuf)>,
    /// The stamps of the PBOs, taken by [`Inputs::take`].
    listed: Vec<InputStamp>,
    /// The stamps of the files that [`Inputs::add`] added.
    added: Vec<InputStamp>,
}

impl Inputs {
    /// Stamps the PBOs of the game and of the mods.
    ///
    /// # Errors
    ///
    /// Returns an error when the game has no PBOs or a file cannot be read.
    fn take(game: &Path, mods: &[ModSource]) -> Result<Self, Error> {
        let mut inputs = Inputs {
            game: game.to_path_buf(),
            mods: mods
                .iter()
                .map(|m| (m.name.clone(), m.dir.clone()))
                .collect(),
            listed: Vec::new(),
            added: Vec::new(),
        };
        inputs.listed = inputs.list()?;
        Ok(inputs)
    }

    /// The stamps of the PBOs as they are now: first those that have the configs (of the game, then of each
    /// mod), then those below the game folder and below each mod folder. A mod folder that cannot be listed
    /// adds nothing; loading it gives the error or the warning.
    fn list(&self) -> Result<Vec<InputStamp>, Error> {
        let mut list: Vec<PathBuf> = vanilla_config_pbos(&self.game)?
            .into_iter()
            .map(|(file, _)| file)
            .collect();
        for (_, dir) in &self.mods {
            list.extend(addon_pbo_files(dir).unwrap_or_default()); // the load warns about the mod
        }
        let game = FileIndexOptions::default().without_mod_folders();
        let mods = FileIndexOptions::default();
        let walks = std::iter::once((&self.game, &game))
            .chain(self.mods.iter().map(|(_, dir)| (dir, &mods)));
        for (root, options) in walks {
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

    /// The stamps of all the files, as they were taken: the PBOs that have the configs, the PBOs below the
    /// folders, and then the added files. So most PBOs are in the list two times. The order is a part of the
    /// key of a cached picture, so it does not change.
    #[must_use]
    pub fn stamps(&self) -> Vec<InputStamp> {
        self.listed.iter().chain(&self.added).cloned().collect()
    }

    /// The stamps of all the files as they are now, in the order of [`Inputs::stamps`]. A PBO that is new or
    /// gone changes the list. Compare the two lists to find a change.
    ///
    /// # Errors
    ///
    /// Returns an error when the game folder is not there or has no PBOs, when an added file is gone, and when a
    /// file cannot be read.
    pub fn current(&self) -> Result<Vec<InputStamp>, Error> {
        let added: Vec<PathBuf> = self.added.iter().map(|stamp| stamp.path.clone()).collect();
        let mut now = self.list()?;
        now.extend(stamps(&added)?);
        Ok(now)
    }

    /// The name of each file of [`Inputs::stamps`], in the same order: the name of its source and its path below the
    /// folder of that source, with `/`. The name has no folder of this machine, so a game or a mod that moves gives
    /// the same names. A file below no folder of the sources gives the name of its file only.
    #[cfg(feature = "render")]
    #[must_use]
    pub(crate) fn names(&self) -> Vec<Vec<u8>> {
        self.listed
            .iter()
            .chain(&self.added)
            .map(|stamp| self.name_of(&stamp.path))
            .collect()
    }

    /// The name of the file at `path`: its source, `/`, and its path below the folder of that source. The deepest
    /// folder wins, so a mod inside the game folder is the source of its files. A name of a source has no `/`.
    #[cfg(feature = "render")]
    fn name_of(&self, path: &Path) -> Vec<u8> {
        let roots = std::iter::once(("vanilla", &self.game))
            .chain(self.mods.iter().map(|(name, dir)| (name.as_str(), dir)));
        let mut found: Option<(usize, &str, &Path)> = None;
        for (name, dir) in roots {
            let Ok(rest) = path.strip_prefix(dir) else {
                continue;
            };
            let deep = dir.components().count();
            if found.is_none_or(|(known, _, _)| deep > known) {
                found = Some((deep, name, rest));
            }
        }
        let Some((_, source, rest)) = found else {
            return path
                .file_name()
                .map_or_else(Vec::new, |name| name.as_encoded_bytes().to_vec());
        };
        let mut name = source.as_bytes().to_vec();
        for part in rest.components() {
            name.push(b'/');
            name.extend_from_slice(part.as_os_str().as_encoded_bytes());
        }
        name
    }

    /// True if the folders still have the same PBOs and no file changed since its stamp was taken.
    #[must_use]
    pub fn unchanged(&self) -> bool {
        // a file that is gone is a change
        self.current()
            .is_ok_and(|now| now.iter().eq(self.listed.iter().chain(&self.added)))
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
/// The names of `mods` are made unique first ([`unique_names`]). The PBOs of the mods are listed again, so
/// [`ModSource::pbos`] is not used.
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
    let config = config_of(game, &mods, options, warnings)?;
    Ok((config.layer, config.sources))
}

/// What [`config_of`] read.
struct Configs {
    layer: ConfigLayer,
    sources: Vec<SourceInfo>,
    /// The PBOs of the game, as they were listed for the config.
    game_pbos: Vec<(PathBuf, String)>,
    /// The PBOs of each mod, in the order of the mods; empty for a mod that cannot be listed.
    mod_pbos: Vec<Vec<(PathBuf, String)>>,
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
) -> Result<Configs, Error> {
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
    let mut mod_pbos = Vec::new();
    for m in mods {
        let mut info = SourceInfo::new(&m.name);
        let key = format!("config-{}", m.cache_key(options.branch));
        // listed now: the mod can have other PBOs than when it was resolved
        let (list, read) = match relative_pbos(&m.dir) {
            Ok(list) => {
                let read = cached_config(&key, &list, &m.name, branch, false, warnings);
                (list, read)
            }
            Err(e) => (Vec::new(), Err(e)),
        };
        mod_pbos.push(list);
        match read {
            Ok(source) => {
                info.classes = Some(source.class_count());
                sources.push(source);
            }
            Err(e) => {
                warnings.warn(
                    Warning::new(
                        Some("api-bad-mod"),
                        format!("skipping mod {}: {e}", printable(&m.name)),
                    )
                    .in_file(m.dir.display().to_string()),
                );
            }
        }
        infos.push(info);
    }
    Ok(Configs {
        layer: merge_sources(sources, &options.build, warnings),
        sources: infos,
        game_pbos: pbos,
        mod_pbos,
    })
}

/// The PBOs of the mod in `dir`, each with its `/`-separated name below the folder.
fn relative_pbos(dir: &Path) -> Result<Vec<(PathBuf, String)>, Error> {
    Ok(addon_pbo_files(dir)?
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(dir)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (p, rel)
        })
        .collect())
}

/// The catalogue of the game at `game` and of `mods`, with the files, the config and the stamps of the PBOs.
/// The caches of the config and of the shapes of each source are built again when they are stale.
///
/// `game` is the game folder, the one with `dta` and `addons`. Mod folders in it are not a part of the game.
/// The names of `mods` are made unique first ([`unique_names`]); [`Loaded::sources`] has the names.
///
/// The PBOs of the mods are listed again here, so [`ModSource::pbos`] is not used: the mod can have changed
/// since it was resolved.
///
/// # Errors
///
/// Returns an error when the game cannot be read. A mod whose models cannot be
/// read is skipped with a warning (`api-bad-mod`).
pub fn load(
    game: &Path,
    mods: &[ModSource],
    options: &LoadOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Loaded, Error> {
    let mods = named(mods);
    // the stamps come before anything is read, so that a change during the load is seen
    let inputs = Inputs::take(game, &mods)?;
    let Configs {
        layer: config,
        mut sources,
        game_pbos,
        mod_pbos,
    } = config_of(game, &mods, options, warnings)?;
    let key = format!("shapes-vanilla-{}", options.branch.name());
    let vanilla = source(game, "vanilla", &key, true, options, warnings)?;
    let mut table = Stringtable::new();
    table.merge(table_of(&game_pbos, options.verbose, warnings));
    let mut roots = BTreeMap::from([("vanilla".to_string(), game.to_path_buf())]);
    let mut loaded = vec![vanilla];
    for (m, pbos) in mods.iter().zip(&mod_pbos) {
        let key = format!("shapes-{}", m.cache_key(options.branch));
        match source(&m.dir, &m.name, &key, false, options, warnings) {
            Ok(one) => {
                loaded.push(one);
                table.merge(table_of(pbos, options.verbose, warnings));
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

    use super::Inputs;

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
            let mut inputs = Inputs::take(&tmp.path().join("game"), &[]).expect("stamps");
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

    #[cfg(feature = "render")]
    #[test]
    fn the_names_of_the_inputs_have_no_folder_of_the_machine() {
        use super::ModSource;

        let tmp = tempfile::tempdir().expect("tmp");
        let game = tmp.path().join("game");
        let folder = tmp.path().join("m");
        fs::create_dir_all(game.join("Addons")).expect("mkdir");
        fs::create_dir_all(folder.join("addons")).expect("mkdir");
        fs::write(game.join("Addons/a.pbo"), b"one").expect("write");
        fs::write(folder.join("addons/b.pbo"), b"two").expect("write");
        let mods = [ModSource {
            name: "m".to_string(),
            dir: folder,
            pbos: Vec::new(),
            workshop: None,
        }];
        let taken = Inputs::take(&game, &mods).expect("stamps");
        let names = taken.names();
        assert_eq!(names.len(), taken.stamps().len());
        for name in &names {
            let text = String::from_utf8_lossy(name);
            assert!(!text.contains(&*tmp.path().to_string_lossy()), "{text}");
        }
        assert!(
            names.iter().any(|name| name.ends_with(b"/a.pbo")),
            "{names:?}"
        );
        assert!(
            names.iter().any(|name| name.starts_with(b"m/")),
            "{names:?}"
        );

        // the game moves with its times: the names stay, and the stamps with their folders do not
        let moved = tmp.path().join("elsewhere");
        fs::create_dir_all(&moved).expect("mkdir");
        fs::rename(&game, moved.join("game")).expect("move");
        let again = Inputs::take(&moved.join("game"), &mods).expect("stamps");
        assert_eq!(again.names(), names);
        assert_ne!(again.stamps(), taken.stamps());
    }
}
