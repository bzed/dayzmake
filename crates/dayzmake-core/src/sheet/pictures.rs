//! The pictures of a sheet: drawn once, stored with the list of their inputs, and drawn again only when an item
//! of the list differs.
//!
//! The list of a model is a JSON file in [`PictureOptions::dir`]. It has a hash of the options and of the versions,
//! the game path of each file that the drawing asked for with the PBO, its size and time and the place of the file
//! in it (or "not found"), the proxies that were left out, the warnings, the work of the drawing and the names of
//! the pictures. A picture is a lossless WebP file, named by the SHA-1 of its content.
//!
//! The drawing work of one model has a limit, [`PictureOptions::max_work`], which grows with the size of the
//! pictures. A model above it has no pictures, and its record has a problem that says so.
//!
//! The models of one mod share a second limit, [`PictureOptions::max_mod_work`]: each of them gets an equal part of
//! it, the limit divided by the number of model files of its mod. The part comes from the catalogue and not from the
//! selection, the threads or the stored pictures, so the same inputs give the same pictures. A model of the game
//! that draws a `.p3d` file of a mod has [`GAME_LIMIT_PART`] of [`PictureOptions::max_work`] instead, and not a part
//! of the limit of the mod. A model above its limit has no pictures too.
//!
//! The bytes of each proxy model are read once for the models of a run ([`ProxyCache`]), also with several
//! threads. A hit gives the same bytes as a reading, so it changes no picture and no list.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Error, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::proxies::ProxyCache;
use super::record::{Indexed, ModelRecord, PictureState, file_changed, is_indexed, problem};
use crate::error::printable;
use crate::image::ImageFormat;
use crate::index::cache::write_unsynced;
use crate::index::catalogue::{CatalogueEntry, model_key};
use crate::index::headers::Located;
use crate::index::load::Loaded;
use crate::index::recorded::{Noted, Recorded};
use crate::render::{
    Assets, Budget, DRAWING_FORMAT, LookupAssets, RenderOptions, Scene, SceneOptions, Theme, Turn,
    View, WARNINGS, entry_scene_options, hex, model_scene, render, work as render_work,
};
use crate::warning::WarningSink;

/// The version of the lists. Bump it when what a list means changes.
const LIST_FORMAT: u32 = 2;
/// The most bytes of a list that is read; no drawing gives more.
const MAX_LIST: u64 = 4 * 1024 * 1024;
/// A picture that no list names stays this long: another program can be about to name it.
const UNUSED_AGE: Duration = Duration::from_mins(10);
/// A picture that is used again and is older gets a new time, so that it stays for [`UNUSED_AGE`] more.
const RENEW_AGE: Duration = Duration::from_mins(5);
/// A temporary file of this age was left by a process that was stopped; a write takes much less.
const OLD_TEMP: Duration = Duration::from_hours(1);
/// The default of [`PictureOptions::max_work`]: about five times the most that a model of the game needs.
const MAX_MODEL_WORK: u64 = 1 << 29;
/// The default of [`PictureOptions::max_mod_work`]: 512 times the limit of one model, which is far more than
/// the models of one mod of the game need together.
const MAX_MOD_WORK: u64 = 1 << 38;
/// The pixels of the picture that [`PictureOptions::max_work`] counts for.
const WORK_PIXELS: f64 = 400.0 * 400.0;
/// The length of a name without its extension: a SHA-1 as hex digits.
const NAME: usize = 40;
/// The name of the source of the game.
const VANILLA: &str = "vanilla";
/// Why a model of a mod has no pictures: the shots and the `.p3d` files of the drawing need more work than its part
/// of [`PictureOptions::max_mod_work`] allows. The text has no number: the part changes with the models of the mod.
const MOD_WORK: &str = "the pictures of the model need too much work: more than its part of the work limit of its \
                        mod";
/// Why a model of the game has no pictures: it draws a `.p3d` file of a mod, and the shots and the `.p3d` files of
/// its drawing need more work than [`GAME_LIMIT_PART`] of [`PictureOptions::max_work`] allows.
const GAME_WORK: &str = "the pictures of the model need too much work: more than the limit of a game model with \
                         proxy models of a mod";
/// Why a proxy model is not read: the work of the model is over a limit of work already.
const STOP_WORK: &str = "the work limit of the model is reached";
/// The part of [`PictureOptions::max_work`] that a model of the game may take while it draws a `.p3d` file of a
/// mod: a quarter, which is 2^27 by default and more than each model of the game needs.
const GAME_LIMIT_PART: u64 = 4;

/// One picture of each model: a view and a turn of the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Shot {
    /// The name of the picture.
    pub name: &'static str,
    /// The view.
    pub view: View,
    /// The turn of the camera: see [`RenderOptions::turn`].
    pub turn: Turn,
}

impl Shot {
    /// Four views without perspective and two angled views.
    pub const SIX: [Shot; 6] = [
        Shot::new("front", View::Front, Turn::exact(0.0)),
        Shot::new("right", View::Front, Turn::exact(90.0)),
        Shot::new("back", View::Front, Turn::exact(180.0)),
        Shot::new("left", View::Front, Turn::exact(270.0)),
        Shot::new("angled", View::Angled, Turn::exact(0.0)),
        Shot::new("angled_back", View::Angled, Turn::exact(180.0)),
    ];

    /// The picture `name` of this view and turn.
    #[must_use]
    pub const fn new(name: &'static str, view: View, turn: Turn) -> Self {
        Self { name, view, turn }
    }
}

/// Which pictures [`sheet`](super::sheet) gives, and where it keeps them.
///
/// A picture shows all parts of the model in the axes of its file: no start state hides a part, and no class turns
/// it. The textures and materials are those of the first placeable class that uses the model, by the order of
/// [`ModelRecord::classes`]; without one, those of the model. Attachment slots and seats are empty.
///
/// # What is drawn again
///
/// A model is drawn again when its list is missing or damaged, when [`PictureOptions::tool_version`], the
/// version of this library, the version of its drawing, the shots, [`PictureOptions::render`],
/// [`PictureOptions::max_work`] or the textures and
/// materials of the class differ, or when an item of the list differs: a file that the drawing asked for is in
/// another PBO, its PBO has another size or time, its place in the PBO moved, or a file that was not there is
/// there now. Also when a proxy that was left out is no slot or seat any more, or a drawn proxy is one now. A
/// drawing that asks for more files than a list can name has no picture, and any change of a PBO draws it again. A
/// model with a damaged file (the entry is cut, does not decompress, is too large or has an unsafe name) has its
/// pictures without that file; they are current as long as the PBO does not change. When a file of the model could
/// not be read for another reason, or changed while it was drawn, no picture is kept, and the next run draws it.
///
/// A picture is not read when its length and time are those of the list. Else its SHA-1 is compared, and a
/// picture that differs is drawn again. So damage that keeps the length and the time is not found;
/// [`PictureOptions::refresh`] draws it again.
///
/// # One folder
///
/// One folder is for one selection, one set of mods and one set of options. Several programs can use it at the
/// same time for the same ones: each file is written as a temporary file and then renamed. A program with other
/// ones replaces the lists, and [`remove_unused_pictures`] of one program then removes the pictures of the other.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureOptions {
    /// The folder of the pictures and of their lists.
    pub dir: PathBuf,
    /// The version of the program that draws; a picture of another version is drawn again.
    pub tool_version: String,
    /// The pictures of each model.
    pub shots: Vec<Shot>,
    /// The size, the theme, the background and the decorations. The view and the turn of each shot replace
    /// those of these options.
    pub render: RenderOptions,
    /// Draw again, also when the stored pictures are current.
    pub refresh: bool,
    /// Draw the pictures that are not stored or not current. With false, a record has its stored pictures or none.
    pub draw: bool,
    /// The most work that all pictures of one model may take together: the number of samples of its triangles, each
    /// counted with the maps that it reads, and of their rows. A model that needs more has no pictures and a
    /// problem that says so. It is a number of work and not of time, so the result is the same on each computer
    /// and for each number of threads. The number is for pictures of 400 x 400 pixels; with larger pictures the
    /// limit grows with their pixels. The default, 2^29, is about five times what the largest model of the game
    /// needs.
    pub max_work: u64,
    /// The most work that the models of one mod may take together, in the unit of [`PictureOptions::max_work`].
    ///
    /// Each model of the mod gets an equal part: the limit divided by the number of model files of the mod, which is
    /// the number of model files that the source of the model wins in the catalogue, and not the number of models of
    /// the selection. A model of a mod with 10 model files gets a tenth of the limit, whatever the threads of the run
    /// and whatever pictures are stored. So the same inputs give the same pictures.
    ///
    /// A model of a mod has this limit. The work of a model for it is the work of all its shots and the bytes of the
    /// `.p3d` files of its drawing, and the bytes alone stop the reading of more proxy models. A model over its part
    /// has no pictures, and its record names this limit.
    ///
    /// A model of the game does not have it. A model whose source is `vanilla` that draws a `.p3d` file of a mod has
    /// a quarter of [`PictureOptions::max_work`] instead, which is 2^27 by default and more than each model of the
    /// game needs. A model of the game that draws no
    /// `.p3d` file of a mod has only [`PictureOptions::max_work`]. The default, 2^38, is 512 times the limit of one
    /// model.
    pub max_mod_work: u64,
}

impl PictureOptions {
    /// The six shots of [`Shot::SIX`] at 400 pixels square in `dir`, for the program `tool_version`.
    #[must_use]
    pub fn new(dir: PathBuf, tool_version: impl Into<String>) -> Self {
        Self {
            dir,
            tool_version: tool_version.into(),
            shots: Shot::SIX.to_vec(),
            render: RenderOptions::new(400, 400, None),
            refresh: false,
            draw: true,
            max_work: MAX_MODEL_WORK,
            max_mod_work: MAX_MOD_WORK,
        }
    }

    /// Sets [`PictureOptions::shots`].
    #[must_use]
    pub fn with_shots(mut self, shots: Vec<Shot>) -> Self {
        self.shots = shots;
        self
    }

    /// Sets [`PictureOptions::render`].
    #[must_use]
    pub fn with_render(mut self, render: RenderOptions) -> Self {
        self.render = render;
        self
    }

    /// Sets [`PictureOptions::refresh`].
    #[must_use]
    pub fn with_refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }

    /// Sets [`PictureOptions::max_work`].
    #[must_use]
    pub fn with_max_work(mut self, max_work: u64) -> Self {
        self.max_work = max_work;
        self
    }

    /// Sets [`PictureOptions::max_mod_work`].
    #[must_use]
    pub fn with_max_mod_work(mut self, max_mod_work: u64) -> Self {
        self.max_mod_work = max_mod_work;
        self
    }

    /// Sets [`PictureOptions::draw`].
    #[must_use]
    pub fn with_draw(mut self, draw: bool) -> Self {
        self.draw = draw;
        self
    }

    /// Checks the options and makes the folder, before a thread starts.
    pub(super) fn prepare(&self) -> Result<(), Error> {
        for shot in &self.shots {
            self.render_of(*shot).check()?;
        }
        if self.draw {
            fs::create_dir_all(&self.dir)
                .map_err(|why| error!("cannot make the folder {}: {why}", self.dir.display()))?;
        }
        Ok(())
    }

    /// `work` grown by the pixels of a picture: a limit that is for pictures of 400 x 400 pixels counts more for
    /// larger ones.
    fn grown(&self, work: u64) -> f64 {
        let pixels = f64::from(self.render.width) * f64::from(self.render.height);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a limit; the last digits do not matter"
        )]
        let grown = work as f64 * (pixels / WORK_PIXELS).max(1.0);
        grown
    }

    /// The work of all shots of `scene`, and the work that a list stores for them and for the `bytes` of the
    /// `.p3d` files of the drawing.
    fn work_of(&self, scene: &Scene, bytes: u64) -> Result<(f64, u64), Error> {
        let mut work = 0.0;
        for shot in &self.shots {
            work += render_work(scene, &self.render_of(*shot))?;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a count of bytes; the last digits do not matter for a limit"
        )]
        let total = whole(work + bytes as f64);
        Ok((work, total))
    }

    /// An error when the shots of a model need more work than [`PictureOptions::max_work`] allows.
    fn check_work(&self, shots: f64) -> Result<(), Error> {
        let limit = self.grown(self.max_work);
        if shots > limit {
            return Err(error!(
                "the pictures of the model need too much work: more than {limit:.0} samples and rows (the \
                 work limit of a model)"
            ));
        }
        Ok(())
    }

    /// The pictures of the shots of `scene`, as lossless WebP files.
    fn pictures_of(&self, scene: &Scene) -> Result<Vec<Vec<u8>>, Error> {
        self.shots
            .iter()
            .map(|shot| {
                let image = render(scene, &self.render_of(*shot))?;
                let mut bytes = Cursor::new(Vec::new());
                image
                    .write_to(&mut bytes, ImageFormat::WebP)
                    .map_err(|why| error!("cannot encode the picture: {why}"))?;
                Ok(bytes.into_inner())
            })
            .collect()
    }

    fn render_of(&self, shot: Shot) -> RenderOptions {
        let mut options = self.render.with_turn(shot.turn);
        options.view = Some(shot.view);
        options
    }
}

/// `work` as the whole number that a list stores and that the limit of a mod reads: the same for each run of the
/// same drawing.
fn whole(work: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a sum of counts; a value above u64::MAX is over each limit"
    )]
    let whole = work.ceil() as u64;
    whole
}

/// The work that a list stores, as a number that a limit is compared with.
fn counted(work: u64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a limit; the last digits do not matter"
    )]
    let counted = work as f64;
    counted
}

/// The limit of work that comes from a mod, which a drawing can be over. It names the limit in the problem of the
/// model, and a list keeps it, so that a run does not find the verdict in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Above {
    /// The model is one of a mod, and it is over its part of [`PictureOptions::max_mod_work`].
    Part,
    /// The model is one of the game, and it is over [`GAME_LIMIT_PART`] of [`PictureOptions::max_work`] because it
    /// draws a `.p3d` file of a mod.
    Game,
}

impl Above {
    /// Why a model that is over this limit has no pictures.
    fn why(self) -> &'static str {
        match self {
            Self::Part => MOD_WORK,
            Self::Game => GAME_WORK,
        }
    }
}

/// Whether `source` is a mod: not the game, and not a model that no file wins.
fn in_a_mod(source: &str) -> bool {
    !source.is_empty() && source != VANILLA
}

/// A stored picture of a model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Picture {
    /// The [`Shot::name`].
    pub shot: &'static str,
    /// The lossless WebP file in [`PictureOptions::dir`].
    pub file: PathBuf,
    /// The SHA-1 of the file, as 40 hex digits; it is also the name of the file.
    pub sha1: String,
}

impl Picture {
    /// The picture of `shot` in `file` with this SHA-1.
    #[must_use]
    pub fn new(shot: &'static str, file: PathBuf, sha1: impl Into<String>) -> Self {
        Self {
            shot,
            file,
            sha1: sha1.into(),
        }
    }
}

/// What [`remove_unused_pictures`] keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnusedOptions {
    /// The models that stay, as [`ModelRecord::model`] has them, without regard to case. The list of each other
    /// model is removed. Give all models of the selection.
    pub models: Vec<String>,
    /// The [`Picture::sha1`] of pictures that the caller still uses, for example those of the last version of a
    /// catalogue. They stay also when no list names them.
    pub keep: BTreeSet<String>,
}

impl UnusedOptions {
    /// Keeps the lists of `models` and the pictures that they name.
    #[must_use]
    pub fn new(models: Vec<String>) -> Self {
        Self {
            models,
            keep: BTreeSet::new(),
        }
    }

    /// Adds these SHA-1s to [`UnusedOptions::keep`].
    #[must_use]
    pub fn with_keep(mut self, keep: impl IntoIterator<Item = String>) -> Self {
        self.keep.extend(keep);
        self
    }
}

/// Removes from `dir` the lists of the models that are not in [`UnusedOptions::models`], the pictures that no
/// list and not [`UnusedOptions::keep`] name, and old temporary files of pictures and lists. Returns the number of
/// removed files.
///
/// Call it only after a complete run of [`sheet`](super::sheet) over all the models, without an error: before
/// that, the lists do not name all pictures of the run. Only files with the names that `sheet` gives are removed.
/// A picture that is younger than 10 minutes stays, because another program can be about to name it. A list that
/// is damaged names no picture and stays. A folder that is not there has nothing to remove.
///
/// # Errors
///
/// Returns an error when the folder or a list cannot be read. Then nothing is removed.
pub fn remove_unused_pictures(dir: &Path, options: &UnusedOptions) -> Result<usize, Error> {
    let failed = |why: Error| error!("{}: {why}", dir.display());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(0),
        Err(why) => return Err(failed(why)),
    };
    let stay: BTreeSet<String> = options.models.iter().map(|m| list_name(m)).collect();
    let mut named = options.keep.clone();
    let mut lists = Vec::new();
    let mut pictures = Vec::new();
    let mut temporary = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if let Some(stem) = stem_of(&name, ".json") {
            let Some(list) = List::read(&dir.join(format!("{stem}.json"))).map_err(failed)? else {
                continue;
            };
            if stay.contains(&name) {
                named.extend(list.pictures.into_iter().map(|picture| picture.sha1));
            } else if list_name(&list.model) == name {
                lists.push(entry.path());
            }
        } else if let Some(stem) = stem_of(&name, ".webp") {
            pictures.push((stem.to_string(), entry.path()));
        } else if is_temporary(&name) {
            temporary.push(entry.path());
        }
    }
    let unused = pictures
        .into_iter()
        .filter(|(name, _)| !named.contains(name))
        .map(|(_, path)| (path, Some(UNUSED_AGE)))
        .chain(temporary.into_iter().map(|path| (path, Some(OLD_TEMP))))
        .chain(lists.into_iter().map(|path| (path, None)));
    let mut removed = 0_usize;
    for (path, age) in unused {
        let old = age.is_none_or(|age| older_than(&path, age));
        // another program can remove a file at any time
        if old && fs::remove_file(&path).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}

/// Whether the file at `path` was written more than `age` ago.
fn older_than(path: &Path, age: Duration) -> bool {
    fs::symlink_metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|since| since > age)
}

/// The name without `extension`, when it is a SHA-1 as this module writes it.
fn stem_of<'a>(name: &'a str, extension: &str) -> Option<&'a str> {
    name.strip_suffix(extension).filter(|stem| is_sha1(stem))
}

fn is_sha1(text: &str) -> bool {
    text.len() == NAME && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// True for `.<sha1>.<webp or json>.<process>.<time>.tmp`, as [`write_unsynced`] names its temporary files.
fn is_temporary(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    let mut parts = rest.split('.');
    let mut next = || parts.next().unwrap_or_default();
    let (stem, extension, process, time) = (next(), next(), next(), next());
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    is_sha1(stem)
        && matches!(extension, "webp" | "json")
        && number(process)
        && number(time)
        && parts.next().is_none()
}

/// What the drawing got for a game path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Asked {
    NotFound,
    File {
        /// The source and the PBO of the file, as [`PboRef`](crate::index::config::PboRef) has them.
        source: String,
        pbo: String,
        /// Where the file was; [`None`] when it could not be read, though its content may be right.
        at: Option<Located>,
        /// The file could not be read.
        failed: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    shot: String,
    sha1: String,
    /// The length and the time of the file, so that it is not read while they are these.
    size: u64,
    mtime_ns: u128,
}

#[derive(Debug, Serialize, Deserialize)]
struct List {
    /// A SHA-1 of the options and the versions.
    key: String,
    model: String,
    /// The game path of each file that the drawing asked for.
    files: BTreeMap<String, Asked>,
    /// The proxies that were left out as slots or seats.
    skipped: BTreeSet<String>,
    warnings: Vec<Noted>,
    /// Why there is no picture.
    failed: Option<String>,
    /// The limit of work that the drawing was over: [`None`] when it drew, and when it failed for another reason.
    above: Option<Above>,
    /// For a failure whose list cannot name its files: the hash of [`inputs_hash`], which stands for them.
    inputs: Option<String>,
    /// The work of the drawing: that of all its shots and the bytes of its `.p3d` files, as [`whole`] gives it.
    work: u64,
    pictures: Vec<Stored>,
}

impl List {
    /// The source of the model file of the drawing; [`None`] when it is not found.
    fn model_source(&self) -> Option<&str> {
        match self.files.get(&model_key(&self.model)) {
            Some(Asked::File { source, .. }) => Some(source),
            _ => None,
        }
    }

    /// Whether a `.p3d` file of the drawing is from a mod, read or not.
    fn p3d_of_a_mod(&self) -> bool {
        self.files.iter().any(|(path, asked)| {
            is_model(path) && matches!(asked, Asked::File { source, .. } if in_a_mod(source))
        })
    }

    /// The list at `path`; [`None`] without one and for one that is damaged.
    fn read(path: &Path) -> Result<Option<Self>, Error> {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(why),
        };
        if !meta.is_file() || meta.len() > MAX_LIST {
            return Ok(None);
        }
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// Whether each file that the drawing asked for is the one that it would get now, and the same proxies are
    /// left out.
    fn inputs_current(&self, loaded: &Loaded, assets: &mut LookupAssets<'_>) -> bool {
        let (slots, seats) = (loaded.catalogue.slots(), loaded.catalogue.seats());
        let left_out = |model: &str| slots.contains(model) || seats.contains(model);
        if let Some(inputs) = &self.inputs
            && *inputs != inputs_hash(loaded)
        {
            return false;
        }
        let own = model_key(&self.model);
        self.skipped.iter().all(|model| left_out(model))
            && self.files.iter().all(|(path, asked)| {
                let proxy = model_key(path);
                if Path::new(path).extension().is_some_and(|e| e == "p3d")
                    && proxy != own
                    && left_out(&proxy)
                {
                    return false;
                }
                match asked {
                    Asked::NotFound => loaded.files.get(path).is_none(),
                    Asked::File {
                        source, pbo, at, ..
                    } => assets.locate(path).is_some_and(|(entry, now)| {
                        entry.pbo.source == *source
                            && entry.pbo.pbo == *pbo
                            && at.is_some()
                            && now == *at
                    }),
                }
            })
    }

    /// Whether the model file of the drawing is the indexed one. True when it was not read: the list says why.
    fn model_is_indexed(&self, loaded: &Loaded, indexed: &Indexed) -> bool {
        match self.files.get(&model_key(&self.model)) {
            Some(Asked::File {
                source,
                pbo,
                at: Some(at),
                ..
            }) => is_indexed(loaded, indexed, source, pbo, *at),
            _ => true,
        }
    }

    /// The pictures of the list in `dir`; [`None`] when one is missing or damaged, or they are not those of
    /// `options`. A picture with another time and the same bytes gets this time in the list, and the flag is true.
    fn stored_pictures(&mut self, options: &PictureOptions) -> Option<(Vec<Picture>, bool)> {
        if self.failed.is_some() {
            return Some((Vec::new(), false));
        }
        if self.pictures.len() != options.shots.len() {
            return None;
        }
        let mut retimed = false;
        let pictures = options
            .shots
            .iter()
            .zip(&mut self.pictures)
            .map(|(shot, stored)| {
                if stored.shot != shot.name || !is_sha1(&stored.sha1) {
                    return None;
                }
                let file = options.dir.join(format!("{}.webp", stored.sha1));
                let meta = fs::symlink_metadata(&file).ok()?;
                if !meta.is_file() || meta.len() != stored.size {
                    return None;
                }
                let time = time_of(&meta);
                if time != stored.mtime_ns {
                    if hex(&Sha1::digest(fs::read(&file).ok()?)) != stored.sha1 {
                        return None;
                    }
                    stored.mtime_ns = time;
                    retimed = true;
                }
                Some(Picture::new(shot.name, file, stored.sha1.clone()))
            })
            .collect::<Option<Vec<_>>>()?;
        Some((pictures, retimed))
    }
}

/// The SHA-1 of the stamps of all PBOs, as they were when the index was loaded: the source and the path of each
/// file below the folder of its source, its length and its time. It has no folder of this machine, so a game or a
/// mod that moves keeps the lists that name it.
fn inputs_hash(loaded: &Loaded) -> String {
    let mut hash = Sha1::new();
    for (name, stamp) in loaded.inputs.names().iter().zip(loaded.inputs.stamps()) {
        hash.update(name);
        // a name has no zero byte, and the length and the time follow at fixed places
        hash.update([0]);
        hash.update(stamp.size.to_le_bytes());
        hash.update(stamp.mtime_ns.to_le_bytes());
    }
    hex(&hash.finalize())
}

fn time_of(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|time: SystemTime| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos())
}

/// Whether `path` is the game path of a model: a `.p3d` file.
fn is_model(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "p3d")
}

/// The files of the drawing, with what each was.
struct Recorder<'r, 'a> {
    assets: &'r mut LookupAssets<'a>,
    /// The bytes of the proxy models that the run read already.
    proxies: &'r ProxyCache,
    files: BTreeMap<String, Asked>,
    /// Why the last read failed; it can name a folder of this machine.
    failure: Option<String>,
    /// The bytes of the `.p3d` files that the drawing read.
    bytes: u64,
    /// A `.p3d` file of the drawing is from a mod, read or not.
    of_a_mod: bool,
    /// The limit of work that comes from a mod for this model, which says in its text where the limit is.
    kind: Above,
    /// [`Recorder::kind`] for the pictures of this drawing, grown by their pixels: the part of a model of a mod, or
    /// the limit of a model of the game that draws a `.p3d` file of a mod.
    limit: f64,
    /// The model itself is from a mod, so the limit of its mod applies from its first proxy.
    in_mod: bool,
    /// The game path of the model of the drawing. A model is no proxy of the models of the run, so the run neither
    /// reads it from the cache nor keeps it there.
    main: String,
}

impl Recorder<'_, '_> {
    /// The limit of work that `work` is over, when a limit of a mod applies to the drawing and `work` is over it.
    fn over_limit(&self, work: u64) -> Option<Above> {
        let applies = self.in_mod || self.of_a_mod;
        (applies && counted(work) > self.limit).then_some(self.kind)
    }

    /// Notes that a `.p3d` file of the drawing is from a mod. A file counts also when the drawing does not read it:
    /// the list then says that the model draws a `.p3d` file of a mod, and the next run must apply the same limit.
    fn note(&mut self, source: &str) {
        self.of_a_mod = self.of_a_mod || in_a_mod(source);
    }

    /// Counts the bytes of a `.p3d` file of the drawing, and whether a mod gives them.
    fn count(&mut self, source: &str, length: usize) {
        let length = u64::try_from(length).unwrap_or(u64::MAX);
        self.bytes = self.bytes.saturating_add(length);
        self.note(source);
    }

    /// The bytes of the proxy model at `path` that the run read already, when the file is still at the same place.
    fn shared(&mut self, path: &str) -> Option<Vec<u8>> {
        let (source, pbo, place, bytes) = {
            let (entry, place) = self.assets.locate(path)?;
            let place = place?;
            let bytes = self.proxies.get(path, place)?;
            (
                entry.pbo.source.clone(),
                entry.pbo.pbo.clone(),
                place,
                bytes,
            )
        };
        self.files.insert(
            path.to_string(),
            Asked::File {
                source: source.clone(),
                pbo,
                at: Some(place),
                failed: false,
            },
        );
        self.count(&source, bytes.len());
        Some(bytes.as_ref().clone())
    }

    /// The failure of a proxy model that a limit of a mod stops: it is not read. The place of the file goes into
    /// the list, so that the list stays current while the file does not change.
    fn refused(&mut self, path: &str) -> Result<Vec<u8>, Error> {
        let located = self
            .assets
            .locate(path)
            .map(|(entry, place)| (entry.pbo.source.clone(), entry.pbo.pbo.clone(), place));
        let asked = match located {
            Some((source, pbo, Some(place))) => {
                self.note(&source);
                Asked::File {
                    source,
                    pbo,
                    at: Some(place),
                    failed: true,
                }
            }
            // the next run reads it again
            Some((_, _, None)) | None => Asked::NotFound,
        };
        self.files.insert(path.to_string(), asked);
        Err(error!("{STOP_WORK}"))
    }
}

impl Assets for Recorder<'_, '_> {
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>> {
        let proxy = is_model(path) && path != self.main;
        if proxy {
            // the limit of the mod comes before the cache: a hit counts as many bytes as a reading, so it must not
            // change where the drawing stops
            if self.over_limit(self.bytes).is_some() {
                return Some(self.refused(path));
            }
            if let Some(bytes) = self.shared(path) {
                return Some(Ok(bytes));
            }
        }
        let Some((entry, read)) = self.assets.read_located(path) else {
            self.files.insert(path.to_string(), Asked::NotFound);
            return None;
        };
        let (source, pbo) = (entry.pbo.source.clone(), entry.pbo.pbo.clone());
        let (at, read) = match read {
            Ok((bytes, at)) => {
                if is_model(path) {
                    self.count(&source, bytes.len());
                    if proxy {
                        self.proxies.keep(path, at, &bytes);
                    }
                }
                (Some(at), Ok(bytes))
            }
            Err(failed) => {
                self.failure = Some(failed.why.to_string());
                // the warnings of the drawing are stored in the list, which names no path of this machine
                let why = error!(
                    "it cannot be read from the PBO {} of {}",
                    printable(&pbo),
                    printable(&source)
                );
                // a place only when the content of the file is at fault; then the failure can be stored
                (failed.at, Err(why))
            }
        };
        if is_model(path) {
            // a damaged `.p3d` file of a mod counts too: a list names it, and the next run applies the same limit
            self.note(&source);
        }
        let asked = Asked::File {
            source,
            pbo,
            at,
            failed: read.is_err(),
        };
        self.files.insert(path.to_string(), asked);
        Some(read)
    }
}

/// The pictures of a model before they are stored.
struct Drawn {
    list: List,
    /// The bytes of each shot, in the order of the shots; empty when [`List::failed`] says why.
    images: Vec<Vec<u8>>,
    /// The error of the file that could not be read, when it is the reason of the failure.
    detail: Option<String>,
}

impl Run<'_> {
    /// Draws the shots of the model of `scene_options`, whose file is that of the source `source`.
    fn draw(
        &self,
        assets: &mut LookupAssets<'_>,
        scene_options: &SceneOptions,
        source: &str,
        key: String,
        warnings: &mut dyn WarningSink,
    ) -> Drawn {
        let options = self.options;
        let path = scene_options.model_path.as_str();
        let main = model_key(path);
        let (kind, limit) = self.limit_of(source);
        let mut recorder = Recorder {
            assets,
            proxies: &self.proxies,
            files: BTreeMap::new(),
            failure: None,
            bytes: 0,
            of_a_mod: false,
            kind,
            limit,
            in_mod: in_a_mod(source),
            main: main.clone(),
        };
        let mut sink = Recorded {
            inner: warnings,
            kept: Budget::default(),
        };
        let mut skipped = BTreeSet::new();
        let mut detail = None;
        let mut work = 0;
        let mut above = None;
        let images = match recorder.read(&main) {
            None => Err("model not found".to_string()),
            Some(Err(_)) => {
                detail = recorder.failure.take();
                Err("the model file cannot be read".to_string())
            }
            Some(Ok(model)) => model_scene(&model, &mut recorder, scene_options, &mut sink)
                .and_then(|scene| {
                    skipped.clone_from(&scene.skipped);
                    let (shots, total) = options.work_of(&scene, recorder.bytes)?;
                    work = total;
                    // the limit of the mod comes first: the list keeps its verdict, and it stays current only while
                    // that verdict does not change. The limits read the scene before the first picture is drawn.
                    if let Some(kind) = recorder.over_limit(total) {
                        above = Some(kind);
                        return Err(error!("{}", kind.why()));
                    }
                    options.check_work(shots)?;
                    options.pictures_of(&scene)
                })
                .map_err(|why| why.to_string()),
        };
        let (images, failed) = match images {
            Ok(images) => (images, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        let list = List {
            key,
            model: path.to_string(),
            files: recorder.files,
            skipped,
            warnings: sink.kept.warnings,
            failed,
            above,
            inputs: None,
            work,
            pictures: Vec::new(),
        };
        Drawn {
            list,
            images,
            detail,
        }
    }
}

/// The name of the list of a model.
fn list_name(model: &str) -> String {
    format!("{}.json", hex(&Sha1::digest(model_key(model))))
}

/// Writes the picture, unless it is there and young; gives its length and time.
fn write_picture(dir: &Path, name: &str, bytes: &[u8]) -> Result<(u64, u128), Error> {
    let path = dir.join(name);
    // another model or program can have written it; keeping it keeps the time that their lists have. An old one
    // is written again, so that a removal does not take it before its list is there.
    let there = fs::symlink_metadata(&path).is_ok_and(|meta| {
        meta.is_file() && u64::try_from(bytes.len()).is_ok_and(|length| meta.len() == length)
    });
    let kept =
        there && !older_than(&path, RENEW_AGE) && fs::read(&path).is_ok_and(|there| there == bytes);
    if !kept {
        write_unsynced(dir, name, bytes)?;
    }
    let meta = fs::metadata(&path).map_err(|why| error!("{}: {why}", path.display()))?;
    Ok((meta.len(), time_of(&meta)))
}

/// Stores the pictures of a drawing, unless a file of it changed since it was read.
fn finish(
    loaded: &Loaded,
    record: &mut ModelRecord,
    drawn: Drawn,
    options: &PictureOptions,
    indexed: &Indexed,
    assets: &mut LookupAssets<'_>,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let Drawn {
        mut list,
        images,
        detail,
    } = drawn;
    if !list.inputs_current(loaded, assets) {
        let text =
            "no pictures: a file of the model could not be read or changed while it was drawn";
        record.picture_state = PictureState::Failed;
        problem(record, text, detail.as_deref(), warnings);
        return Ok(());
    }
    // the PBO can be replaced between the reading for the record and that for the drawing
    if !list.model_is_indexed(loaded, indexed) {
        record.picture_state = PictureState::Failed;
        file_changed(record, warnings);
        return Ok(());
    }
    let dir = &options.dir;
    let failed = |why: Error| error!("cannot store a picture in {}: {why}", dir.display());
    list.pictures = options
        .shots
        .iter()
        .zip(&images)
        .map(|(shot, bytes)| Stored {
            shot: shot.name.to_string(),
            sha1: hex(&Sha1::digest(bytes)),
            // the longest values, until the file is written
            size: u64::MAX,
            mtime_ns: u128::MAX,
        })
        .collect();
    if json(&list)?.len() > usize::try_from(MAX_LIST).unwrap_or(usize::MAX) {
        // too many files to name them: the hash of all PBOs stands for them, so that a change of any draws again
        list.inputs = Some(inputs_hash(loaded));
        let own = model_key(&list.model);
        list.files.retain(|path, _| *path == own);
        list.skipped.clear();
        list.warnings.clear();
        list.pictures.clear();
        list.failed = Some("the drawing asks for too many files to list them".to_string());
    }
    for (stored, bytes) in list.pictures.iter_mut().zip(&images) {
        let name = format!("{}.webp", stored.sha1);
        (stored.size, stored.mtime_ns) = write_picture(dir, &name, bytes).map_err(failed)?;
    }
    record.pictures = options
        .shots
        .iter()
        .zip(&list.pictures)
        .map(|(shot, stored)| {
            let file = dir.join(format!("{}.webp", stored.sha1));
            Picture::new(shot.name, file, stored.sha1.clone())
        })
        .collect();
    write_unsynced(dir, &list_name(&list.model), &json(&list)?).map_err(failed)?;
    if let Some(why) = &list.failed {
        no_pictures(record, why, detail.as_deref(), warnings);
    }
    Ok(())
}

fn json(list: &List) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(list).map_err(|why| error!("{why}"))
}

/// Runs `make` for the record. A panic in it takes only the pictures of the record, which then says so; the
/// flag is false, and what `make` used can be half done.
pub(super) fn guarded(
    record: &mut ModelRecord,
    warnings: &mut dyn WarningSink,
    make: impl FnOnce(&mut ModelRecord, &mut dyn WarningSink) -> Result<(), Error>,
) -> (Result<(), Error>, bool) {
    if let Ok(result) = catch_unwind(AssertUnwindSafe(|| make(record, warnings))) {
        return (result, true);
    }
    record.pictures.clear();
    record.picture_state = PictureState::Failed;
    problem(record, "no pictures: the drawing stopped", None, warnings);
    (Ok(()), false)
}

/// The problem of a model that cannot be drawn. A reason that the record has already is not said twice.
fn no_pictures(
    record: &mut ModelRecord,
    why: &str,
    detail: Option<&str>,
    warnings: &mut dyn WarningSink,
) {
    record.picture_state = PictureState::Failed;
    if !record.problems.iter().any(|known| known.ends_with(why)) {
        problem(record, &format!("no pictures: {why}"), detail, warnings);
    }
}

/// The hash of all that changes a picture and is not a file that the drawing asks for.
fn key_of(options: &PictureOptions, scene: &SceneOptions) -> Result<String, Error> {
    let shots: Vec<_> = options
        .shots
        .iter()
        .map(|shot| {
            let options = options.render_of(*shot);
            let view = match shot.view {
                View::Front => 1_u8,
                View::Side => 2,
                View::Top => 3,
                View::Angled => 4,
            };
            (shot.name, view, options.turn.degrees().to_bits())
        })
        .collect();
    let render = options.render;
    let theme = match render.theme {
        Theme::Light => 0_u8,
        Theme::Dark => 1,
    };
    let versions = (
        LIST_FORMAT,
        DRAWING_FORMAT,
        env!("CARGO_PKG_VERSION"),
        &options.tool_version,
    );
    let look = (
        render.width,
        render.height,
        render.decorations,
        theme,
        render.background,
    );
    let class = (&scene.textures, &scene.materials);
    let bytes = serde_json::to_vec(&(versions, look, shots, class, options.max_work))
        .map_err(|why| error!("{}: {why}", printable(&scene.model_path)))?;
    Ok(hex(&Sha1::digest(bytes)))
}

/// What the drawings of one run share: the catalogue, the options, the model files of each source and the bytes of
/// the proxy models.
pub(super) struct Run<'a> {
    loaded: &'a Loaded,
    options: &'a PictureOptions,
    /// The size and the time of each PBO as the index saw it.
    indexed: &'a Indexed,
    /// The number of model files that each source wins, by the name of the source.
    models: BTreeMap<String, u64>,
    /// The bytes of the proxy models that the models of the run read.
    proxies: ProxyCache,
}

impl<'a> Run<'a> {
    /// The drawings of `loaded` with `options`.
    pub(super) fn new(
        loaded: &'a Loaded,
        options: &'a PictureOptions,
        indexed: &'a Indexed,
    ) -> Self {
        Self {
            loaded,
            options,
            indexed,
            models: models_of(loaded),
            proxies: ProxyCache::default(),
        }
    }

    /// The limit of work that comes from a mod for a model of `source`, and which limit it is: the part of
    /// [`PictureOptions::max_mod_work`] of a model of a mod, or [`GAME_LIMIT_PART`] of
    /// [`PictureOptions::max_work`] for a model of the game, which has it only while it draws a `.p3d` file of a
    /// mod. Both are grown by the pixels of the pictures, and they are the same for each thread count and selection.
    fn limit_of(&self, source: &str) -> (Above, f64) {
        if in_a_mod(source) {
            let models = self.models.get(source).copied().unwrap_or(0).max(1);
            (
                Above::Part,
                self.options.grown(self.options.max_mod_work / models),
            )
        } else {
            (
                Above::Game,
                self.options.grown(self.options.max_work / GAME_LIMIT_PART),
            )
        }
    }

    /// The verdict that the drawing of `list` would have now: the limit of work that comes from a mod and that it
    /// is over, if any. The same function gives the limit that the drawing uses, so a list stays current exactly
    /// while its verdict does not change.
    fn verdict(&self, list: &List) -> Option<Above> {
        let source = list.model_source()?;
        let (kind, limit) = self.limit_of(source);
        let applies = in_a_mod(source) || list.p3d_of_a_mod();
        (applies && counted(list.work) > limit).then_some(kind)
    }

    /// Gives `record` the pictures of its model, drawn with the textures of `class`, the first placeable class.
    ///
    /// An error is one of the folder of the pictures.
    pub(super) fn make(
        &self,
        record: &mut ModelRecord,
        class: Option<&CatalogueEntry>,
        assets: &mut LookupAssets<'_>,
        warnings: &mut dyn WarningSink,
    ) -> Result<(), Error> {
        let (loaded, options) = (self.loaded, self.options);
        let of_model;
        let entry = if let Some(entry) = class {
            entry
        } else {
            let Some(entry) = loaded.catalogue.model(&record.model) else {
                record.picture_state = PictureState::Failed;
                return Ok(()); // the record says that the model is not there
            };
            of_model = entry;
            &of_model
        };
        let mut scene = entry_scene_options(&loaded.catalogue, &loaded.config, entry);
        scene.start_values = None;
        scene.reversed = false;
        scene.model_path.clone_from(&record.model);
        let key = key_of(options, &scene)?;
        if !options.refresh {
            let name = list_name(&record.model);
            // a list that cannot be read is like none
            let list = List::read(&options.dir.join(&name))
                .ok()
                .flatten()
                .filter(|list| {
                    list.key == key
                        && model_key(&list.model) == model_key(&record.model)
                        && list.inputs_current(loaded, assets)
                        // the verdict of the list must be the verdict of the limits now
                        && self.verdict(list) == list.above
                });
            // another run can have stored the pictures of a newer file than the record has
            if let Some(list) = &list
                && !list.model_is_indexed(loaded, self.indexed)
            {
                record.picture_state = PictureState::Failed;
                file_changed(record, warnings);
                return Ok(());
            }
            if let Some(mut list) = list
                && let Some((pictures, retimed)) = list.stored_pictures(options)
                && let Some(noted) = list
                    .warnings
                    .iter()
                    .map(|noted| noted.clone().warning(&WARNINGS))
                    .collect::<Option<Vec<_>>>()
            {
                if retimed {
                    // a list that cannot be written only makes the next run read the picture again
                    let _ = write_unsynced(&options.dir, &name, &json(&list)?);
                }
                for warning in noted {
                    warnings.warn(warning);
                }
                record.pictures = pictures;
                if let Some(why) = &list.failed {
                    no_pictures(record, why, None, warnings);
                }
                return Ok(());
            }
        }
        if !options.draw {
            return Ok(());
        }
        let drawn = self.draw(assets, &scene, &record.source, key, warnings);
        finish(
            loaded,
            record,
            drawn,
            options,
            self.indexed,
            assets,
            warnings,
        )
    }
}

/// The number of model files that each source wins, by the name of the source: what the part of
/// [`PictureOptions::max_mod_work`] of one model is divided by. A model that no file wins counts for no source.
fn models_of(loaded: &Loaded) -> BTreeMap<String, u64> {
    let mut sources: BTreeMap<String, &str> = BTreeMap::new();
    for entry in loaded.catalogue.entries() {
        if entry.model_source.is_empty() {
            continue;
        }
        sources
            .entry(model_key(&entry.model))
            .or_insert(entry.model_source.as_str());
    }
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for source in sources.into_values() {
        let count = counts.entry(source.to_string()).or_default();
        *count = count.saturating_add(1);
    }
    counts
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::super::record::indexed;
    use super::*;
    use crate::index::cache::CacheOptions;
    use crate::index::load::{LoadOptions, load};
    use crate::index::steam::Branch;
    use crate::p3d::{Face, LOD, P3D, Point, ProxyPlacement, Vertex};
    use crate::pbo::PBO;
    use crate::warning::Warnings;

    /// A game with the model `dz\a\a.p3d`, which has the proxy `dz\b\b.p3d`, and `dz\b\b.p3d` without a proxy.
    fn a_game_with_a_proxy(tmp: &Path) -> Loaded {
        let game = tmp.join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.join("cache")).unwrap();
        let mut lod = LOD::new(1.0);
        let placement = ProxyPlacement::at([3.0, 0.0, 0.0]).with_size(1.0);
        lod.add_proxy("\\dz\\b\\b", 1, &placement).unwrap();
        let mut proxying = P3D::new(257);
        proxying.lods.push(lod);
        let mut proxying_bytes = Vec::new();
        proxying.write(&mut proxying_bytes).unwrap();
        let mut plain = P3D::new(257);
        plain.lods.push(LOD::new(1.0));
        let mut plain_bytes = Vec::new();
        plain.write(&mut plain_bytes).unwrap();
        for (name, prefix, entry, data) in [
            ("a.pbo", "dz\\a", "a.p3d", proxying_bytes),
            ("b.pbo", "dz\\b", "b.p3d", plain_bytes),
            (
                "config.pbo",
                "dz\\cfg",
                "config.cpp",
                b"class CfgVehicles {};".to_vec(),
            ),
        ] {
            let mut file = PBO::new();
            file.set_header_extension("prefix", prefix);
            file.insert_entry(entry, data).unwrap();
            file.write(&mut File::create(game.join("addons").join(name)).unwrap())
                .unwrap();
        }
        let cache = CacheOptions::new(tmp.join("cache"), "test");
        let load_options = LoadOptions::new(cache, Branch::Stable, "1");
        load(&game, &[], &load_options, &mut Warnings::new()).unwrap()
    }

    #[test]
    fn a_run_keeps_the_proxy_models_and_not_the_model_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let loaded = a_game_with_a_proxy(tmp.path());
        let options = PictureOptions::new(tmp.path().join("pictures"), "test");
        options.prepare().unwrap();
        let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
        let scene = SceneOptions {
            model_path: "dz\\a\\a.p3d".to_string(),
            ..SceneOptions::default()
        };
        let indexed = indexed(&loaded);
        let run = Run::new(&loaded, &options, &indexed);
        let drawn = run.draw(
            &mut assets,
            &scene,
            "vanilla",
            "key".into(),
            &mut Warnings::new(),
        );
        assert_eq!(drawn.images.len(), 6, "{:?}", drawn.list.failed);
        let kept = |path: &str, assets: &mut LookupAssets<'_>| {
            let (_, place) = assets.locate(path).unwrap();
            run.proxies.get(path, place.unwrap()).is_some()
        };
        // the proxy model stays for the models that follow
        assert!(kept("dz\\b\\b.p3d", &mut assets));
        // the model itself does not: thousands of models would push out the proxy models
        assert!(!kept("dz\\a\\a.p3d", &mut assets));
    }

    #[test]
    fn a_panic_of_the_drawing_takes_only_the_pictures() {
        let mut record = ModelRecord::new("a.p3d");
        record.source = "vanilla".to_string();
        let mut warnings = Warnings::new();
        let (result, whole) = guarded(&mut record, &mut warnings, |record, _| {
            record
                .pictures
                .push(Picture::new("front", PathBuf::new(), "a"));
            panic!("the drawing fails");
        });
        assert!(result.is_ok() && !whole);
        assert_eq!(record.source, "vanilla");
        assert_eq!(record.pictures, []);
        assert_eq!(record.problems, ["no pictures: the drawing stopped"]);
        assert_eq!(warnings.warnings().len(), 1);
    }

    #[test]
    fn a_file_that_changes_while_drawing_is_not_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let mut lod = LOD::new(1.0);
        lod.face_normals.push((0.0, 0.0, -1.0));
        let mut face = Face::new();
        for (index, coords) in [(0.0, 0.0, 0.0), (0.0, 2.0, 0.0), (2.0, 0.0, 0.0)]
            .into_iter()
            .enumerate()
        {
            let mut point = Point::new();
            point.coords = coords;
            lod.points.push(point);
            let mut vertex = Vertex::new();
            vertex.point_index = u32::try_from(index).unwrap();
            face.vertices.push(vertex);
        }
        lod.faces.push(face);
        let mut p3d = P3D::new(257);
        p3d.lods.push(lod);
        let mut bytes = Vec::new();
        p3d.write(&mut bytes).unwrap();
        let pbo = game.join("addons/a.pbo");
        for (name, prefix, entry, data) in [
            ("a.pbo", "dz\\a", "a.p3d", bytes),
            (
                "config.pbo",
                "dz\\cfg",
                "config.cpp",
                b"class CfgVehicles {};".to_vec(),
            ),
        ] {
            let mut file = PBO::new();
            file.set_header_extension("prefix", prefix);
            file.insert_entry(entry, data).unwrap();
            file.write(&mut File::create(game.join("addons").join(name)).unwrap())
                .unwrap();
        }
        let cache = CacheOptions::new(tmp.path().join("cache"), "test");
        let load_options = LoadOptions::new(cache, Branch::Stable, "1");
        let loaded = load(&game, &[], &load_options, &mut Warnings::new()).unwrap();
        let options = PictureOptions::new(tmp.path().join("pictures"), "test");
        options.prepare().unwrap();
        let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
        let scene = SceneOptions {
            model_path: "dz\\a\\a.p3d".to_string(),
            ..SceneOptions::default()
        };
        let mut warnings = Warnings::new();
        // the model is one of the game, and the drawing reads no proxy of a mod: no limit of a mod
        let indexed = indexed(&loaded);
        let run = Run::new(&loaded, &options, &indexed);
        let drawn = run.draw(&mut assets, &scene, "vanilla", "key".into(), &mut warnings);
        assert_eq!(drawn.images.len(), 6, "{:?}", drawn.list.failed);
        // the PBO changes after the model was read
        File::options()
            .append(true)
            .open(&pbo)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        let mut record = ModelRecord::new("dz\\a\\a.p3d");
        finish(
            &loaded,
            &mut record,
            drawn,
            &options,
            &indexed,
            &mut assets,
            &mut warnings,
        )
        .unwrap();
        assert_eq!(record.pictures, []);
        assert_eq!(
            record.problems,
            ["no pictures: a file of the model could not be read or changed while it was drawn"]
        );
        assert_eq!(fs::read_dir(&options.dir).unwrap().count(), 0);
    }

    #[test]
    fn the_failure_of_a_list_that_is_too_large_changes_with_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let write = |name: &str, prefix: &str, entry: &str, data: &[u8]| {
            let mut file = PBO::new();
            file.set_header_extension("prefix", prefix);
            file.insert_entry(entry, data.to_vec()).unwrap();
            file.write(&mut File::create(game.join("addons").join(name)).unwrap())
                .unwrap();
        };
        write(
            "config.pbo",
            "dz\\cfg",
            "config.cpp",
            b"class CfgVehicles {};",
        );
        write("a.pbo", "dz\\a", "a.p3d", b"no model");
        write("b.pbo", "dz\\b", "b.paa", b"damaged");
        let cache = CacheOptions::new(tmp.path().join("cache"), "test");
        let load_options = LoadOptions::new(cache, Branch::Stable, "1");
        let reload = || load(&game, &[], &load_options, &mut Warnings::new()).unwrap();
        let loaded = reload();
        let options = PictureOptions::new(tmp.path().join("pictures"), "test");
        options.prepare().unwrap();
        let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
        let scene = SceneOptions {
            model_path: "dz\\a\\a.p3d".to_string(),
            ..SceneOptions::default()
        };
        let mut warnings = Warnings::new();
        // the model is one of the game, and the drawing reads no proxy of a mod: no limit of a mod
        let indexed = indexed(&loaded);
        let run = Run::new(&loaded, &options, &indexed);
        let mut drawn = run.draw(&mut assets, &scene, "vanilla", "key".into(), &mut warnings);
        // a drawing that asks for more files than a list can hold
        let long = "x".repeat(1000);
        for number in 0..5000 {
            let path = format!("dz\\{long}{number}.paa");
            drawn.list.files.insert(path, Asked::NotFound);
        }
        let mut record = ModelRecord::new("dz\\a\\a.p3d");
        finish(
            &loaded,
            &mut record,
            drawn,
            &options,
            &indexed,
            &mut assets,
            &mut warnings,
        )
        .unwrap();
        let path = options.dir.join(list_name("dz\\a\\a.p3d"));
        let list = List::read(&path).unwrap().unwrap();
        assert_eq!(
            list.failed.as_deref(),
            Some("the drawing asks for too many files to list them")
        );
        let current = |loaded: &Loaded| {
            let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
            list.inputs_current(loaded, &mut assets)
        };
        assert!(current(&reload()));
        // the other file is repaired
        write("b.pbo", "dz\\b", "b.paa", b"repaired now");
        assert!(!current(&reload()));
    }

    #[test]
    fn a_model_file_that_is_not_the_indexed_one_gives_no_pictures() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let write = |name: &str, prefix: &str, entry: &str, data: &[u8]| {
            let mut file = PBO::new();
            file.set_header_extension("prefix", prefix);
            file.insert_entry(entry, data.to_vec()).unwrap();
            file.write(&mut File::create(game.join("addons").join(name)).unwrap())
                .unwrap();
        };
        write(
            "config.pbo",
            "dz\\cfg",
            "config.cpp",
            b"class CfgVehicles {};",
        );
        let mut p3d = P3D::new(257);
        p3d.lods.push(LOD::new(1.0));
        let mut model = Vec::new();
        p3d.write(&mut model).unwrap();
        write("a.pbo", "dz\\a", "a.p3d", &model);
        let cache = CacheOptions::new(tmp.path().join("cache"), "test");
        let load_options = LoadOptions::new(cache, Branch::Stable, "1");
        let reload = || load(&game, &[], &load_options, &mut Warnings::new()).unwrap();
        let old = reload();
        // replaced after the load, and after the plan of the record was made
        File::options()
            .append(true)
            .open(game.join("addons/a.pbo"))
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        let options = PictureOptions::new(tmp.path().join("pictures"), "test");
        options.prepare().unwrap();
        let pictures_of = |loaded: &Loaded| {
            let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
            let mut record = ModelRecord::new("dz\\a\\a.p3d");
            record.is_building = true;
            let mut warnings = Warnings::new();
            let indexed = indexed(loaded);
            let run = Run::new(loaded, &options, &indexed);
            run.make(&mut record, None, &mut assets, &mut warnings)
                .unwrap();
            (
                record.pictures.len(),
                record.picture_state,
                record.is_building,
                record.problems,
            )
        };
        // what was read from the old file does not stay
        let changed = (
            0,
            PictureState::Failed,
            false,
            vec!["the model file changed after it was indexed".to_owned()],
        );
        // drawn
        assert_eq!(pictures_of(&old), changed);
        // stored by a run that knows the new file
        // the caller sets the state of drawn pictures
        let drawn = (6, PictureState::NotAsked, true, Vec::new());
        assert_eq!(pictures_of(&reload()), drawn);
        assert_eq!(pictures_of(&old), changed);
    }
}
