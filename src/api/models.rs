//! Loads the catalogue of the models and classes of the game and of the selected mods, for `dayzmake model`.
//!
//! The catalogue itself is [`dayzmake_core::index::catalogue`]; this module finds the sources, reads their
//! caches and joins them.

use std::io::Error;
use std::path::{Path, PathBuf};

use dayzmake_core::error::printable;
use dayzmake_core::index::catalogue::{Catalogue, ShapeIndex, ShapeOptions};
use dayzmake_core::index::files::{FileEntry, FileIndexOptions, FileLookup, files, pbo_files_with};
use dayzmake_core::index::stringtable::{self, Stringtable};
use dayzmake_core::warning::{Warning, WarningSink, Warnings};

use super::{ApiContext, cache, config_of, locate_mods, mod_key, relative_pbos};

/// The catalogue and what the commands need besides it.
#[non_exhaustive]
pub struct Loaded {
    /// The catalogue.
    pub catalogue: Catalogue,
    /// The sources that are selected: `vanilla`, then the mods.
    pub sources: Vec<String>,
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
    // the walks of `files` and of the build give the warnings of the folders
    let inputs = pbo_files_with(root, &options, &mut Warnings::new())?;
    let mut listed = Warnings::new();
    let list = files(root, name, &options, &mut listed)?;
    let mut built = Warnings::new();
    let shapes = cache::cached(key, &inputs, refresh, warnings, |w| {
        let index = ShapeIndex::build(root, name, &shape_options, &mut built);
        for warning in built.into_warnings() {
            // the walk of `files` gave this one already
            if !listed.warnings().contains(&warning) {
                w.warn(warning);
            }
        }
        index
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
    let config = config_of(ctx, &found, lines, warnings)?;
    let key = format!("shapes-vanilla-{}", ctx.branch.name());
    let vanilla = source(&found.game, "vanilla", &key, true, ctx.refresh, warnings)?;
    let pbos = dayzmake_core::index::config::vanilla_config_pbos(&found.game)?;
    let mut table = Stringtable::new();
    table.merge(table_of(&pbos, verbose, warnings));
    let mut loaded = vec![vanilla];
    for m in &found.mods {
        let key = format!("shapes-{}", mod_key(m, ctx.branch));
        match source(&m.dir, &m.name, &key, false, ctx.refresh, warnings) {
            Ok(one) => {
                loaded.push(one);
                table.merge(table_of(&relative_pbos(m), verbose, warnings));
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
    Ok(Loaded { catalogue, sources })
}
