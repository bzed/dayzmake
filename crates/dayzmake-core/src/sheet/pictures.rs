//! The pictures of a sheet: drawn once, stored with the list of their inputs, and drawn again only when an item
//! of the list differs.
//!
//! The list of a model is a JSON file in [`PictureOptions::dir`]. It has a hash of the options and of the versions,
//! the game path of each file that the drawing asked for with the PBO, its size and time and the place of the file
//! in it (or "not found"), the proxies that were left out, the warnings and the names of the pictures. A picture is
//! a lossless WebP file, named by the SHA-1 of its content.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::record::{ModelRecord, problem};
use crate::error::printable;
use crate::image::ImageFormat;
use crate::index::cache::write_unsynced;
use crate::index::catalogue::{CatalogueEntry, model_key};
use crate::index::headers::Located;
use crate::index::load::Loaded;
use crate::index::recorded::{Noted, Recorded};
use crate::render::{
    Assets, Budget, DRAWING_FORMAT, LookupAssets, RenderOptions, SceneOptions, Turn, View,
    WARNINGS, entry_scene_options, hex, model_scene, render,
};
use crate::warning::WarningSink;

/// The version of the lists. Bump it when what a list means changes.
const LIST_FORMAT: u32 = 1;
/// The most bytes of a list that is read; no drawing gives more.
const MAX_LIST: u64 = 4 * 1024 * 1024;
/// A picture that no list names stays this long: another program can be about to name it.
const UNUSED_AGE: Duration = Duration::from_mins(10);
/// A temporary file of this age was left by a process that was stopped; a write takes much less.
const OLD_TEMP: Duration = Duration::from_hours(1);
/// The length of a name without its extension: a SHA-1 as hex digits.
const NAME: usize = 40;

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
/// version of this library, the version of its drawing, the shots, [`PictureOptions::render`] or the textures and
/// materials of the class differ, or when an item of the list differs: a file that the drawing asked for is in
/// another PBO, its PBO has another size or time, its place in the PBO moved, or a file that was not there is
/// there now. Also when a proxy that was left out is no slot or seat any more, or a drawn proxy is one now. A
/// model whose drawing could not read a file is drawn again each time [`PictureOptions::draw`] is on.
///
/// A picture is not read when its length and time are those of the list. Else its SHA-1 is compared, and a
/// picture that differs is drawn again. So damage that keeps the length and the time is not found;
/// [`PictureOptions::refresh`] draws it again.
///
/// Many programs can use one folder: each file is written as a temporary file and then renamed.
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

    fn render_of(&self, shot: Shot) -> RenderOptions {
        let mut options = self.render.with_turn(shot.turn);
        options.view = Some(shot.view);
        options
    }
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

/// Removes the pictures of `dir` that no list names, and old temporary files of pictures and lists. Returns the
/// number of removed files.
///
/// Only files with the names that [`sheet`](super::sheet) gives are removed. A picture that is younger than 10
/// minutes stays, because another program can be about to name it. The lists stay, so the pictures of a model
/// that is not in a later sheet stay too. A list that is damaged names no picture. A folder that is not there has
/// nothing to remove.
///
/// # Errors
///
/// Returns an error when the folder or a list cannot be read. Then nothing is removed.
pub fn remove_unused_pictures(dir: &Path) -> Result<usize, Error> {
    let failed = |why: Error| error!("{}: {why}", dir.display());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(0),
        Err(why) => return Err(failed(why)),
    };
    let mut named = BTreeSet::new();
    let mut pictures = Vec::new();
    let mut temporary = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if let Some(stem) = stem_of(&name, ".json") {
            if let Some(list) = List::read(&dir.join(format!("{stem}.json"))).map_err(failed)? {
                named.extend(list.pictures.into_iter().map(|picture| picture.sha1));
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
        .map(|(_, path)| (path, UNUSED_AGE))
        .chain(temporary.into_iter().map(|path| (path, OLD_TEMP)));
    let mut removed = 0_usize;
    for (path, age) in unused {
        let old = fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|since| since > age);
        // another program can remove a file at any time
        if old && fs::remove_file(&path).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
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
    /// The file is there and cannot be read.
    Failed,
    Found {
        /// The source and the PBO of the file, as [`PboRef`](crate::index::config::PboRef) has them.
        source: String,
        pbo: String,
        at: Located,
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
    pictures: Vec<Stored>,
}

impl List {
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

    /// Whether the drawing could not read a file, so that another try can give other pictures.
    fn incomplete(&self) -> bool {
        self.files.values().any(|asked| *asked == Asked::Failed)
    }

    /// Whether each file that the drawing asked for is the one that it would get now, and the same proxies are
    /// left out.
    fn inputs_current(&self, loaded: &Loaded, assets: &mut LookupAssets<'_>) -> bool {
        let (slots, seats) = (loaded.catalogue.slots(), loaded.catalogue.seats());
        let left_out = |model: &str| slots.contains(model) || seats.contains(model);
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
                    Asked::Failed => loaded.files.get(path).is_some(),
                    Asked::Found { source, pbo, at } => {
                        assets.locate(path).is_some_and(|(entry, now)| {
                            entry.pbo.source == *source && entry.pbo.pbo == *pbo && now == Some(*at)
                        })
                    }
                }
            })
    }

    /// The pictures of the list in `dir`; [`None`] when one is missing or damaged, or they are not those of
    /// `options`.
    fn stored_pictures(&self, options: &PictureOptions) -> Option<Vec<Picture>> {
        if self.failed.is_some() {
            return Some(Vec::new());
        }
        if self.pictures.len() != options.shots.len() {
            return None;
        }
        options
            .shots
            .iter()
            .zip(&self.pictures)
            .map(|(shot, stored)| {
                if stored.shot != shot.name || !is_sha1(&stored.sha1) {
                    return None;
                }
                let file = options.dir.join(format!("{}.webp", stored.sha1));
                let meta = fs::metadata(&file).ok()?;
                if !meta.is_file() || meta.len() != stored.size {
                    return None;
                }
                if time_of(&meta) != stored.mtime_ns
                    && hex(&Sha1::digest(fs::read(&file).ok()?)) != stored.sha1
                {
                    return None;
                }
                Some(Picture::new(shot.name, file, stored.sha1.clone()))
            })
            .collect()
    }
}

fn time_of(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|time: SystemTime| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos())
}

/// The files of the drawing, with what each was.
struct Recorder<'r, 'a> {
    assets: &'r mut LookupAssets<'a>,
    files: BTreeMap<String, Asked>,
    /// Why the last read failed; it can name a folder of this machine.
    failure: Option<String>,
}

impl Assets for Recorder<'_, '_> {
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>> {
        let Some((entry, read)) = self.assets.read_located(path) else {
            self.files.insert(path.to_string(), Asked::NotFound);
            return None;
        };
        let (asked, read) = match read {
            Ok((bytes, at)) => {
                let found = Asked::Found {
                    source: entry.pbo.source.clone(),
                    pbo: entry.pbo.pbo.clone(),
                    at,
                };
                (found, Ok(bytes))
            }
            Err(why) => {
                self.failure = Some(why.to_string());
                // the warnings of the drawing are stored in the list, which names no path of this machine
                let why = error!(
                    "it cannot be read from the PBO {} of {}",
                    printable(&entry.pbo.pbo),
                    printable(&entry.pbo.source)
                );
                (Asked::Failed, Err(why))
            }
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

/// Draws the shots of the model of `scene_options`.
fn draw(
    assets: &mut LookupAssets<'_>,
    scene_options: &SceneOptions,
    options: &PictureOptions,
    key: String,
    warnings: &mut dyn WarningSink,
) -> Drawn {
    let mut recorder = Recorder {
        assets,
        files: BTreeMap::new(),
        failure: None,
    };
    let mut sink = Recorded {
        inner: warnings,
        kept: Budget::default(),
    };
    let path = scene_options.model_path.as_str();
    let mut skipped = BTreeSet::new();
    let mut detail = None;
    let images = match recorder.read(&model_key(path)) {
        None => Err("model not found".to_string()),
        Some(Err(_)) => {
            detail = recorder.failure.take();
            Err("the model file cannot be read".to_string())
        }
        Some(Ok(model)) => model_scene(&model, &mut recorder, scene_options, &mut sink)
            .and_then(|scene| {
                skipped.clone_from(&scene.skipped);
                options
                    .shots
                    .iter()
                    .map(|shot| {
                        let image = render(&scene, &options.render_of(*shot))?;
                        let mut bytes = Cursor::new(Vec::new());
                        image
                            .write_to(&mut bytes, ImageFormat::WebP)
                            .map_err(|why| error!("cannot encode the picture: {why}"))?;
                        Ok(bytes.into_inner())
                    })
                    .collect::<Result<Vec<_>, Error>>()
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
        pictures: Vec::new(),
    };
    Drawn {
        list,
        images,
        detail,
    }
}

/// Where the list of a model is.
fn list_path(dir: &Path, model: &str) -> (PathBuf, String) {
    let name = format!("{}.json", hex(&Sha1::digest(model_key(model))));
    (dir.join(&name), name)
}

/// Writes the picture, unless it is there; gives its length and time.
fn write_picture(dir: &Path, name: &str, bytes: &[u8]) -> Result<(u64, u128), Error> {
    let path = dir.join(name);
    // another model or program can have written it; keeping it keeps the time that their lists have
    if fs::read(&path).map_or(true, |there| there != bytes) {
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
    assets: &mut LookupAssets<'_>,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let Drawn {
        mut list,
        images,
        detail,
    } = drawn;
    if !list.inputs_current(loaded, assets) {
        let text = "no pictures: a file of the model changed while it was drawn";
        problem(record, text, None, warnings);
        return Ok(());
    }
    let dir = &options.dir;
    let failed = |why: Error| error!("cannot store a picture in {}: {why}", dir.display());
    for (shot, bytes) in options.shots.iter().zip(&images) {
        let sha1 = hex(&Sha1::digest(bytes));
        let name = format!("{sha1}.webp");
        let (size, mtime_ns) = write_picture(dir, &name, bytes).map_err(failed)?;
        record
            .pictures
            .push(Picture::new(shot.name, dir.join(&name), sha1.clone()));
        list.pictures.push(Stored {
            shot: shot.name.to_string(),
            sha1,
            size,
            mtime_ns,
        });
    }
    let bytes = serde_json::to_vec(&list).map_err(|why| error!("{why}"))?;
    write_unsynced(dir, &list_path(dir, &list.model).1, &bytes).map_err(failed)?;
    if let Some(why) = &list.failed {
        no_pictures(record, why, detail.as_deref(), warnings);
    }
    Ok(())
}

/// The problem of a model that cannot be drawn. A reason that the record has already is not said twice.
fn no_pictures(
    record: &mut ModelRecord,
    why: &str,
    detail: Option<&str>,
    warnings: &mut dyn WarningSink,
) {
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
        render.theme == crate::render::Theme::Dark,
        render.background,
    );
    let class = (&scene.textures, &scene.materials);
    let bytes = serde_json::to_vec(&(versions, look, shots, class))
        .map_err(|why| error!("{}: {why}", printable(&scene.model_path)))?;
    Ok(hex(&Sha1::digest(bytes)))
}

/// Gives `record` the pictures of its model, drawn with the textures of `class`, the first placeable class.
///
/// An error is one of the folder of the pictures.
pub(super) fn make(
    loaded: &Loaded,
    record: &mut ModelRecord,
    class: Option<&CatalogueEntry>,
    options: &PictureOptions,
    assets: &mut LookupAssets<'_>,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let of_model;
    let entry = if let Some(entry) = class {
        entry
    } else {
        let Some(entry) = loaded.catalogue.model(&record.model) else {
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
        let (path, _) = list_path(&options.dir, &record.model);
        // a list that cannot be read is like none
        let list = List::read(&path).ok().flatten().filter(|list| {
            list.key == key
                && !(options.draw && list.incomplete())
                && list.inputs_current(loaded, assets)
        });
        if let Some(list) = list
            && let Some(pictures) = list.stored_pictures(options)
            && let Some(noted) = list
                .warnings
                .into_iter()
                .map(|noted| noted.warning(&WARNINGS))
                .collect::<Option<Vec<_>>>()
        {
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
    let drawn = draw(assets, &scene, options, key, warnings);
    finish(loaded, record, drawn, options, assets, warnings)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::*;
    use crate::index::cache::CacheOptions;
    use crate::index::load::{LoadOptions, load};
    use crate::index::steam::Branch;
    use crate::p3d::{Face, LOD, P3D, Point, Vertex};
    use crate::pbo::PBO;
    use crate::warning::Warnings;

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
        let drawn = draw(&mut assets, &scene, &options, "key".into(), &mut warnings);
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
            &mut assets,
            &mut warnings,
        )
        .unwrap();
        assert_eq!(record.pictures, []);
        assert_eq!(
            record.problems,
            ["no pictures: a file of the model changed while it was drawn"]
        );
        assert_eq!(fs::read_dir(&options.dir).unwrap().count(), 0);
    }
}
