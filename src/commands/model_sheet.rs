//! `dayzmake model sheet`: writes a catalogue of models into a folder. The records and the pictures come from
//! `dayzmake-core`, the pages from [`crate::sheet`]; this module chooses the models and writes each file when it
//! is made.

use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use super::model::LANGUAGE;
use crate::api::ApiContext;
use crate::api::cache::cache_dir;
use crate::api::models::{Loaded, load_catalogue_with_build, source_names};
use crate::sheet::{GeneratedFile, PageOptions, Pages, Store, hex, picture_path};
use dayzmake_core::building::BuildingFilter;
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, SelectOptions, Selection, SheetOptions, UnusedOptions,
    remove_unused_pictures, select, sheet,
};
use dayzmake_core::warning::{Warning, WarningSink};

/// The options of a sheet as the user gives them.
#[derive(Debug, Clone, Copy, Default)]
pub struct SheetArgs<'a> {
    /// The models of the sheet; without one, the buildings.
    pub names: &'a [String],
    /// All models.
    pub all: bool,
    /// The most threads; 4 without it, or the number of processors when that is smaller.
    pub threads: Option<&'a str>,
    /// Replace the sheet that the folder has.
    pub force: bool,
}

/// Makes the sheet in `folder` and gives the lines of the answer. With `verbose`, they start with what was read.
///
/// # Errors
///
/// Returns an error for a bad number of threads, a name together with all models, a folder that is not free for
/// a sheet, a name without a model, when the catalogue cannot be loaded and when a file cannot be written. The
/// folder is not changed before the first file of the sheet is made.
pub fn cmd_sheet(
    ctx: &ApiContext,
    folder: &Path,
    args: SheetArgs<'_>,
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    if args.all && !args.names.is_empty() {
        return Err(error!("--all takes all models; give it or names, not both"));
    }
    let threads = args
        .threads
        .map(|threads| {
            let number = threads.parse().ok().filter(|number: &usize| *number > 0);
            number.ok_or_else(|| {
                error!(
                    "--threads must be a number from 1, not \"{}\"",
                    printable(threads)
                )
            })
        })
        .transpose()?;
    let mut store = Store::open(folder, args.force)?;

    let mut lines = Vec::new();
    let (loaded, build) = load_catalogue_with_build(ctx, LANGUAGE, verbose, &mut lines, warnings)?;
    let (selection, title) = if args.all {
        (Selection::All, "Models")
    } else if args.names.is_empty() {
        let filter = BuildingFilter::default();
        (Selection::Buildings(filter), "Building models")
    } else {
        (Selection::Names(args.names.to_vec()), "Models")
    };
    let mut options = SheetOptions::default();
    let mut select_options = SelectOptions::default();
    if let Some(threads) = threads {
        options = options.with_threads(threads);
        select_options = select_options.with_threads(threads);
    }
    let models = select(&loaded, &selection, &select_options)?;
    let pictures = picture_folder(ctx, &loaded, &args)?;
    let options = options.with_pictures(
        PictureOptions::new(pictures.clone(), env!("CARGO_PKG_VERSION")).with_refresh(ctx.refresh),
    );

    let mods = source_names(&loaded)
        .into_iter()
        .filter(|name| name != "vanilla")
        .collect();
    let mut pages = Pages::new(
        PageOptions::new(title, build)
            .with_mods(mods)
            .with_cut(options.plan.cut),
    );
    let mut problems = 0_usize;
    sheet(
        &loaded,
        &models,
        &options,
        &mut |record| {
            if !record.problems.is_empty() {
                problems = problems.saturating_add(1);
            }
            write_record(&mut store, &mut pages, &record)
        },
        warnings,
    )?;
    for file in pages.finish()? {
        store.write(file)?;
    }
    let manifest = store.finish()?;
    // the run is complete; what it did not name can go
    if let Err(why) = remove_unused_pictures(&pictures, &UnusedOptions::new(models.clone())) {
        warnings.warn(Warning::new(
            Some("api-cache"),
            format!("cannot remove the unused pictures: {why}"),
        ));
    }

    if !verbose {
        lines.clear();
    }
    lines.push(format!(
        "Sheet:      {} models, {} files in {}",
        models.len(),
        manifest.files.len(),
        printable(&folder.display().to_string())
    ));
    if problems > 0 {
        lines.push(format!(
            "Problems:   {problems} models; the page of each says why."
        ));
    }
    Ok(lines)
}

/// Writes the page, the plan and the pictures of a model.
fn write_record(store: &mut Store, pages: &mut Pages, record: &ModelRecord) -> Result<(), Error> {
    for file in pages.add(record)? {
        store.write(file)?;
    }
    for picture in &record.pictures {
        let Some(path) = picture_path(picture) else {
            continue;
        };
        if store.has(&path) {
            continue;
        }
        let body = fs::read(&picture.file).map_err(|why| {
            let file = printable(&picture.file.display().to_string());
            error!("cannot read the picture {file}: {why}")
        })?;
        store.write(GeneratedFile::new(path, body, "image/webp"))?;
    }
    Ok(())
}

/// The folder of the pictures in the cache: one for each selection, set of mods and branch of a game. The options
/// of the pictures are fixed, and a list in the folder says which version made a picture.
fn picture_folder(
    ctx: &ApiContext,
    loaded: &Loaded,
    args: &SheetArgs<'_>,
) -> Result<PathBuf, Error> {
    let mut hash = Sha1::new();
    let mut add = |part: &[u8]| {
        hash.update(part);
        hash.update([0]);
    };
    add(ctx.branch.name().as_bytes());
    add(if args.all { b"all" } else { b"" });
    let mut names: Vec<&String> = args.names.iter().collect();
    names.sort();
    names.dedup();
    for name in names {
        add(name.as_bytes());
    }
    // the mods in their order, which says which file wins
    for source in &loaded.sources {
        add(b"source");
        add(source.name.as_bytes());
        if let Some(root) = loaded.roots.get(&source.name) {
            add(root.as_os_str().as_encoded_bytes());
        }
    }
    Ok(cache_dir()?.join("sheet").join(hex(&hash.finalize())))
}
