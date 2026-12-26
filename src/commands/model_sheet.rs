//! `dayzmake model sheet`: writes a catalogue of models into a folder. The records and the pictures come from
//! `dayzmake-core`, the pages from [`crate::sheet`]; this module chooses the models and writes each file when it
//! is made.

use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use super::model::LANGUAGE;
use crate::api::ApiContext;
use crate::api::cache::sheet_dir;
use crate::api::models::{Loaded, load_catalogue_with_build, source_names};
use crate::sheet::{Manifest, PageOptions, Pages, Store, hex, picture_path};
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
    let threads = check_args(args.all, args.names, args.threads)?;
    let mut store = Store::open(folder, args.force)?;

    let mut lines = Vec::new();
    let (loaded, build) = load_catalogue_with_build(ctx, LANGUAGE, verbose, &mut lines, warnings)?;
    let chosen = Chosen::new(args.all, args.names, threads);
    let models = select(&loaded, &chosen.selection, &chosen.select)?;
    let roots = loaded.sources.iter().map(|source| {
        let root = loaded.roots.get(&source.name).map(PathBuf::as_path);
        (source.name.as_str(), root)
    });
    let pictures = catalogue_folder(ctx, args.all, args.names, roots)?;
    let options = chosen.sheet.with_pictures(
        PictureOptions::new(pictures.clone(), env!("CARGO_PKG_VERSION")).with_refresh(ctx.refresh),
    );

    let mut pages = pages(&loaded, chosen.title, &build, options.plan.cut);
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
    let manifest = finish_site(store, pages)?;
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

/// The number of threads of `--threads`, after the check of the names against `--all`.
pub(super) fn check_args(
    all: bool,
    names: &[String],
    threads: Option<&str>,
) -> Result<Option<usize>, Error> {
    if all && !names.is_empty() {
        return Err(error!("--all takes all models; give it or names, not both"));
    }
    threads
        .map(|threads| {
            let number = threads.parse().ok().filter(|number: &usize| *number > 0);
            number.ok_or_else(|| {
                error!(
                    "--threads must be a number from 1, not \"{}\"",
                    printable(threads)
                )
            })
        })
        .transpose()
}

/// The models of a catalogue, the name of its site and how its records are made.
pub(super) struct Chosen {
    pub(super) selection: Selection,
    pub(super) title: &'static str,
    pub(super) select: SelectOptions,
    pub(super) sheet: SheetOptions,
}

impl Chosen {
    pub(super) fn new(all: bool, names: &[String], threads: Option<usize>) -> Self {
        let (selection, title) = if all {
            (Selection::All, "Models")
        } else if names.is_empty() {
            let filter = BuildingFilter::default();
            (Selection::Buildings(filter), "Building models")
        } else {
            (Selection::Names(names.to_vec()), "Models")
        };
        let mut sheet = SheetOptions::default();
        let mut select = SelectOptions::default();
        if let Some(threads) = threads {
            sheet = sheet.with_threads(threads);
            select = select.with_threads(threads);
        }
        Self {
            selection,
            title,
            select,
            sheet,
        }
    }
}

/// The pages of a catalogue of the models that `loaded` has, with plans cut at `cut`.
pub(super) fn pages(loaded: &Loaded, title: &str, build: &str, cut: f64) -> Pages {
    let mods = source_names(loaded)
        .into_iter()
        .filter(|name| name != "vanilla")
        .collect();
    Pages::new(PageOptions::new(title, build).with_mods(mods).with_cut(cut))
}

/// Writes the page, the plan and the pictures of a model.
pub(super) fn write_record(
    store: &mut Store,
    pages: &mut Pages,
    record: &ModelRecord,
) -> Result<(), Error> {
    for file in pages.add(record)? {
        store.write(file)?;
    }
    for picture in &record.pictures {
        let Some(path) = picture_path(picture) else {
            continue;
        };
        store.copy(&path, &picture.file, &picture.sha1, "image/webp")?;
    }
    Ok(())
}

/// Writes the lists of the site and finishes its version.
pub(super) fn finish_site(mut store: Store, pages: Pages) -> Result<Manifest, Error> {
    pages.finish(&mut |file| store.write(file))?;
    store.finish()
}

/// The folder of a catalogue in the cache: one for each selection, set of mods and branch of a game. `sources`
/// are the game and the mods in their order, which says which file wins, with their folders.
pub(super) fn catalogue_folder<'a>(
    ctx: &ApiContext,
    all: bool,
    names: &[String],
    sources: impl IntoIterator<Item = (&'a str, Option<&'a Path>)>,
) -> Result<PathBuf, Error> {
    let mut hash = Sha1::new();
    let mut add = |part: &[u8]| {
        hash.update(part);
        hash.update([0]);
    };
    add(ctx.branch.name().as_bytes());
    add(if all { b"all" } else { b"" });
    let mut names: Vec<&String> = names.iter().collect();
    names.sort();
    names.dedup();
    for name in names {
        add(name.as_bytes());
    }
    for (name, root) in sources {
        add(b"source");
        add(name.as_bytes());
        if let Some(root) = root {
            add(root.as_os_str().as_encoded_bytes());
        }
    }
    let sheets = sheet_dir()?;
    make_own_folder(&sheets)?;
    let folder = sheets.join(hex(&hash.finalize()));
    make_own_folder(&folder)?;
    Ok(folder)
}

/// Makes the folder of the cache at `path`, not writable for others whatever the umask is, and checks it as
/// [`own_folder`] does.
pub(super) fn make_own_folder(path: &Path) -> Result<(), Error> {
    own_folder(path)?;
    folder_builder()
        .recursive(true)
        .create(path)
        .map_err(|why| {
            error!(
                "cannot make {}: {why}",
                printable(&path.display().to_string())
            )
        })?;
    own_folder(path)
}

/// Makes folders of the cache: on Unix with the mode 0775, from which the umask can only take bits away.
pub(super) fn folder_builder() -> fs::DirBuilder {
    #[cfg_attr(not(unix), expect(unused_mut, reason = "Windows has no mode"))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o775);
    }
    builder
}

/// An error when something else than a folder of the cache is at `path`: files in it are replaced, removed and
/// served, so a symbolic link must not lead elsewhere. On Unix also an error for a folder that another user owns or
/// that all users can write to: its files can be those of another user.
pub(super) fn own_folder(path: &Path) -> Result<(), Error> {
    let shown = || printable(&path.display().to_string());
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt as _;
                let user = rustix::process::geteuid().as_raw();
                if let Some(why) = foreign(meta.uid(), meta.mode(), user) {
                    return Err(error!(
                        "{} {why}; remove it, or set DAYZMAKE_CACHE to a folder of your own",
                        shown()
                    ));
                }
            }
            Ok(())
        }
        Ok(_) => Err(error!(
            "{} is a symbolic link or no folder; remove it",
            shown()
        )),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(()),
        Err(why) => Err(error!("{}: {why}", shown())),
    }
}

/// Why a folder of the user `owner` with this mode is not one of the user `user`. A group that can write to it is
/// usual, with a umask of 002.
#[cfg(unix)]
fn foreign(owner: u32, mode: u32, user: u32) -> Option<&'static str> {
    if owner != user {
        Some("is a folder of another user")
    } else if mode & 0o002 != 0 {
        Some("is a folder that others can write to")
    } else {
        None
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::foreign;

    #[test]
    fn a_folder_of_another_user_or_open_for_others_is_foreign() {
        assert_eq!(foreign(1000, 0o40700, 1000), None);
        assert_eq!(foreign(1000, 0o40775, 1000), None);
        assert!(foreign(1001, 0o40700, 1000).is_some());
        assert!(foreign(0, 0o40755, 1000).is_some());
        assert!(foreign(1000, 0o40777, 1000).is_some());
        assert!(foreign(1000, 0o41777, 1000).is_some());
    }
}
