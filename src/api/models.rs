//! Loads the catalogue of the models and classes of the game and of the selected mods, for `dayzmake model`.
//!
//! The catalogue is [`dayzmake_core::index::load`]; this module chooses the game and the mods.

use std::io::Error;
use std::path::PathBuf;

use dayzmake_core::error::printable;
use dayzmake_core::index::load::{self, SourceInfo};
pub use dayzmake_core::index::load::{Inputs, Loaded};
use dayzmake_core::warning::WarningSink;

use super::{ApiContext, SourceId, config_lines, load_options, locate_mod_folders, locate_mods};

/// A catalogue that [`load_catalogue_with_build`] read, with the build of the game and what identifies its folder.
pub struct Catalogue {
    /// The catalogue of the game and of the mods.
    pub loaded: Loaded,
    /// What the game is, for example `stable build 123`.
    pub build: String,
    /// What identifies the game and the mods, in their order: the game first. See
    /// [`catalogue_key`](super::catalogue_key).
    pub ids: Vec<SourceId>,
}

/// The game and the mods of a context, as a search found them.
pub struct Sources {
    /// The folder of the game.
    pub game: PathBuf,
    /// What identifies the game, then the mods in their order: the game first. See
    /// [`catalogue_key`](super::catalogue_key).
    pub ids: Vec<SourceId>,
}

/// The names of the sources whose models were read: `vanilla`, then the mods.
#[must_use]
pub fn source_names(loaded: &Loaded) -> Vec<String> {
    loaded
        .sources
        .iter()
        .filter(|source| source.models.is_some())
        .map(|source| source.name.clone())
        .collect()
}

/// The `# models` line of each source whose models were read.
fn model_lines(sources: &[SourceInfo]) -> impl Iterator<Item = String> {
    sources.iter().filter_map(|source| {
        let models = source.models?;
        Some(format!(
            "# models {}: {models} models, {} .p3d {}",
            printable(&source.name),
            source.not_models,
            if source.not_models == 1 {
                "entry that is not a model"
            } else {
                "entries that are not models"
            }
        ))
    })
}

/// The catalogue of the game and of the mods of `ctx`, with the texts in `language`, see [`load::load`]. With
/// `lines`, one line for each source says what was read, for `-v`; `verbose` also passes on the warnings about
/// single stringtable rows.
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
    load_catalogue_with_build(ctx, language, verbose, lines, warnings)
        .map(|catalogue| catalogue.loaded)
}

/// The game and the mods of `ctx`, with what identifies each one for the folder of a catalogue, and the folder of
/// the game. It reads no model and no config.
///
/// # Errors
///
/// Returns an error when the install or a selected mod is missing.
pub fn locate_sources(ctx: &ApiContext, warnings: &mut dyn WarningSink) -> Result<Sources, Error> {
    let found = locate_mods(ctx, true, warnings)?;
    Ok(Sources {
        game: found.game,
        ids: found.ids,
    })
}

/// The folders that the catalogue of `ctx` reads: the game, then the selected mods. A game or a mod that moves,
/// and a mod that is installed later, change this list. It reads directory listings and `meta.cpp` files only,
/// so a check of a running command opens no PBO.
///
/// # Errors
///
/// Returns an error when the install is not there, when a mod of the list is missing, and when a folder of it
/// cannot be read.
pub fn locate_source_folders(
    ctx: &ApiContext,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    locate_mod_folders(ctx, warnings)
}

/// As [`load_catalogue`], and the branch and the build of the game, for example `stable build 123`, and what
/// identifies the folder of the catalogue.
///
/// # Errors
///
/// The errors of [`load_catalogue`].
pub fn load_catalogue_with_build(
    ctx: &ApiContext,
    language: &str,
    verbose: bool,
    lines: &mut Vec<String>,
    warnings: &mut dyn WarningSink,
) -> Result<Catalogue, Error> {
    let found = locate_mods(ctx, true, warnings)?;
    let options = load_options(ctx, &found)
        .with_language(language)
        .with_verbose(verbose);
    let loaded = load::load(&found.game, &found.mods, &options, warnings)?;
    lines.extend(config_lines(&loaded.sources));
    lines.extend(model_lines(&loaded.sources));
    Ok(Catalogue {
        loaded,
        build: found.build,
        ids: found.ids,
    })
}
