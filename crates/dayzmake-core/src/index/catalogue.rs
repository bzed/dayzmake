//! The catalogue of the models and config classes of a game and of its mods.
//!
//! The work has two steps.
//!
//! 1. [`ShapeIndex::build`] reads every `.p3d` entry of one source and keeps the
//!    [`ModelShape`] of each. [`super::cache::cached`] stores this index for each source and rebuilds it only when
//!    a PBO of that source changes. [`super::files::pbo_files`] lists the input files for the cache.
//! 2. [`Catalogue::new`] joins the indexes of all selected sources with the merged config and the stringtables.
//!    This step depends on the selection of mods, so it is not cached. It measures each model once for each start
//!    state, not once for each class. It also measures the whole object of each entry, which is the mesh with its
//!    fixed proxies ([`CatalogueEntry::whole`]).
//!
//! The start state of a class follows the rule of [`start_values`]. When it hides all parts of an object, the
//! entry has the size of all of them and [`CatalogueEntry::all_parts_hidden`] is true.
//!
//! # Entries
//!
//! - Each class of a top-level class (`CfgVehicles`, `CfgWeapons`, ...) with a `model` that is a string and not
//!   empty has one entry. A class with a `scope` of 0, or without a `scope`, is not placeable.
//! - A model that no placeable class uses has an entry without a class. Its measurement is that of the whole
//!   model: no part is hidden.
//! - When several sources hold one path, [`FileLookup`] decides which file wins. Only that file is in the
//!   catalogue.
//! - The entries with a class come first, ordered by the class name without regard to case and then by the model.
//!   The entries without a class follow, ordered by the model.
//!
//! The `source` of an entry with a class is the source that defines the class first. Its `model_source` is the source
//! of the model file that wins. For an entry without a class, both are the source of the model file.
//!
//! # Limits
//!
//! All input is untrusted. A model file of more than 256 MiB is not read. A class path, a model path, a display name
//! and a description have at most 4096 bytes. The look-ups of animations and the different start states of
//! all classes together have work limits. A class past a limit has a reason in place of a measurement.
//!
//! The entries copy texts, so the copies of all entries together have limits too:
//!
//! - The display names, descriptions, tags and the model paths that are not found have 64 MiB. Past this limit,
//!   each of these texts keeps its first 64 bytes.
//! - The keys of [`CatalogueEntry::start_values`] have 16 MiB. A class past this limit has a reason in place of
//!   a measurement.
//! - The names in [`Whole::left_out`] have 16 MiB. Past this limit, a [`Whole`] does not name them and says that
//!   a limit cut it.
//!
//! The measurement of a whole object follows proxies to a depth of 4 and looks at not more than 1000 proxies for
//! one entry. All entries together have a work limit too. A [`Whole`] past a limit says so.
//!
//! The box of a turned part can be an upper bound, and no mark says so: for a part without
//! [`ShapePart::hull`](crate::measure::ShapePart::hull), and past the limit of 2²⁶ placed points for all entries
//! together.
//!
//! # Example
//!
//! The catalogue of the game, with the two steps and the caches, as `dayzmake model` builds it. Each mod that
//! is selected adds its files, its shapes, its config and its stringtables, after those of the game. A mod has the
//! default options and cache keys of its own. The example does not run: it needs a game.
//!
//! ```no_run
//! use std::path::PathBuf;
//!
//! use dayzmake_core::index::cache::{CacheOptions, cached};
//! use dayzmake_core::index::catalogue::{Catalogue, ShapeIndex, ShapeOptions};
//! use dayzmake_core::index::config::{build_source, merge_sources, vanilla_config_pbos};
//! use dayzmake_core::index::files::{FileIndexOptions, FileLookup, files, pbo_files_with};
//! use dayzmake_core::index::stringtable;
//! use dayzmake_core::warning::Warnings;
//!
//! let game = PathBuf::from("/path/to/DayZ");
//! let cache = CacheOptions::new(PathBuf::from("/path/to/cache"), env!("CARGO_PKG_VERSION"));
//! std::fs::create_dir_all(&cache.dir)?;
//! let mut warnings = Warnings::new();
//!
//! // the files and the shapes of the game, without the mod folders inside it
//! let options = FileIndexOptions::default().without_mod_folders();
//! let inputs = pbo_files_with(&game, &options, &mut warnings)?;
//! let list = files(&game, "vanilla", &options, &mut warnings)?;
//! let shapes = cached(&cache, "shapes-vanilla", &inputs, false, &mut warnings, |w| {
//!     let options = ShapeOptions::default().without_mod_folders();
//!     ShapeIndex::build(&game, "vanilla", &options, w)
//! })?;
//!
//! // the configs and the stringtables
//! let pbos = vanilla_config_pbos(&game)?;
//! let inputs: Vec<PathBuf> = pbos.iter().map(|(path, _)| path.clone()).collect();
//! let source = cached(&cache, "config-vanilla", &inputs, false, &mut warnings, |w| {
//!     build_source("vanilla", "stable", true, &pbos, w)
//! })?;
//! let config = merge_sources(vec![source], "stable", &mut warnings);
//! let table = stringtable::read_source(&pbos, &mut warnings);
//!
//! let lookup = FileLookup::new(vec![list]);
//! let catalogue = Catalogue::new(&lookup, vec![shapes], &config, &table, "english");
//! for entry in catalogue.resolve("Land_Wall_Gate_Wood1")? {
//!     println!("{:?}", entry.whole.measurement.visual.map(|bounds| bounds.size()));
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use super::cache::{Cacheable, InputStamp};
use super::config::{ConfigLayer, PropValue, display_path};
use super::config_query::ClassView;
use super::files::{
    FileEntry, FileIndexOptions, FileLookup, MODEL_NAMES, inner_name, lookup_key, pbo_files_with,
    walk, with_extension,
};
use super::stringtable::{Stringtable, resolve};
use crate::error::printable;
use crate::measure::{
    Bounds, MAX_MODEL_BYTES, Measurement, ModelShape, ShapePart, ground, hidden_hides,
    measure_hidden, measure_whole, shown_parts,
};
use crate::pbo::{IndexEntry, decompress_entry, read_index, safe_relative_path};
use crate::warning::{Warning, WarningSink, Warnings};

/// Version of the shape index layout. Bump it on every change of the model or of what a shape holds; the cache
/// treats other values as stale.
pub const SHAPES_FORMAT: u32 = 3;

/// Models that one worker takes at a time.
const BATCH: usize = 40;
/// Threads of [`ShapeOptions::default`].
const DEFAULT_THREADS: usize = 4;
/// Most bytes of a text that an entry keeps.
const MAX_TEXT: usize = 4096;
/// Most bytes of the copied texts of all entries together.
const MAX_TEXT_BYTES: usize = 1 << 26;
/// Bytes of a text that an entry keeps past [`MAX_TEXT_BYTES`].
const SHORT_TEXT: usize = 64;
/// Most bytes of the keys of the start values of all classes together.
const MAX_START_BYTES: usize = 1 << 24;
/// Most bytes of the names of left out proxies: those that the walks keep and those that the entries copy.
const MAX_LEFT_OUT_BYTES: usize = 1 << 24;
/// Most look-ups of animation sources for all classes together.
const MAX_SOURCE_LOOKUPS: usize = 1 << 18;
/// Most bytes of a config string that is read as a number.
const MAX_NUMBER: usize = 64;
/// Most hide and part entries that all measurements of start states visit together.
const MAX_MEASURE_WORK: usize = 1 << 26;
/// Deepest proxy that the measurement of the whole object follows.
const MAX_PROXY_DEPTH: usize = 4;
/// Most proxies that the measurement of the whole object looks at for one entry.
const MAX_PROXIES: usize = 1000;
/// Most proxies and their hides that the measurements of all whole objects of a catalogue visit together.
const MAX_PROXY_WORK: usize = 1 << 22;
/// Most points of turned parts that the measurements of all whole objects of a catalogue place together. Past it
/// a part is measured by the corners of its box, which is an upper bound.
const MAX_POINT_WORK: usize = 1 << 26;
/// Most suggestions of a failed [`Catalogue::resolve`].
const MAX_SUGGESTIONS: usize = 5;

/// The limits of [`ShapeIndex::build`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShapeOptions {
    /// Most threads that read models; 0 counts as 1.
    pub threads: usize,
    /// Most `.p3d` entries that are read; 0 is no limit. The entries past the limit give a warning
    /// (`api-models-capped`). See [`ShapeIndex::left_out`].
    pub max_models: usize,
    /// Leave out the folders of mods inside the root, as
    /// [`FileIndexOptions::skip_mod_folders`](super::files::FileIndexOptions::skip_mod_folders) does. Set it for
    /// a game folder.
    pub skip_mod_folders: bool,
}

impl ShapeOptions {
    /// Options with at most `threads` threads and at most `max_models` models (0: no limit).
    #[must_use]
    pub fn new(threads: usize, max_models: usize) -> Self {
        Self {
            threads,
            max_models,
            skip_mod_folders: false,
        }
    }

    /// The same options for a game folder: without the folders of mods inside it.
    #[must_use]
    pub fn without_mod_folders(mut self) -> Self {
        self.skip_mod_folders = true;
        self
    }
}

impl Default for ShapeOptions {
    /// 4 threads and no limit of models.
    fn default() -> Self {
        Self::new(DEFAULT_THREADS, 0)
    }
}

/// One model file of a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ShapeEntry {
    /// The file.
    pub file: FileEntry,
    /// The shape, or why the model does not read.
    pub shape: Result<ModelShape, String>,
}

/// The shapes of the models of one source (the game or a mod). This is what the cache stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ShapeIndex {
    /// Layout version, [`SHAPES_FORMAT`].
    pub format: u32,
    /// The dayzmake version that built the index; the cache treats other versions as stale.
    pub version: String,
    /// `vanilla` or the mod name.
    pub source: String,
    /// The files the index was built from.
    pub inputs: Vec<InputStamp>,
    /// The models, in the order of [`super::files::files`].
    pub models: Vec<ShapeEntry>,
    /// The number of `.p3d` entries that are neither ODOL nor MLOD. They are not in `models`.
    pub not_models: u64,
    /// The [`ShapeOptions::max_models`] that the index was built with.
    pub max_models: u64,
    /// The number of `.p3d` entries past `max_models`, which are not read. An index with such entries is never
    /// current, so [`super::cache::cached`] builds it again. An index without them is complete for every limit.
    pub left_out: u64,
}

impl Cacheable for ShapeIndex {
    /// The layout and the builder of a shape index are this crate's, so this crate's version decides;
    /// `_tool_version` is the caller's and has no say.
    fn is_current(&self, want: &[InputStamp], _tool_version: &str) -> bool {
        self.format == SHAPES_FORMAT
            && self.version == env!("CARGO_PKG_VERSION")
            && self.inputs == want
            && self.left_out == 0
    }

    fn set_inputs(&mut self, inputs: Vec<InputStamp>) {
        self.inputs = inputs;
    }
}

impl ShapeIndex {
    /// The shapes of all `.p3d` entries below `root`, with `source` as the name of the source.
    ///
    /// The threads read [`ModelShape`]s in batches of 40 entries. The result does not depend on the number of
    /// threads. A model that does not read has its reason in place of the shape. An entry whose bytes start with
    /// neither `ODOL` nor `MLOD` is not a model: it counts in [`ShapeIndex::not_models`] only.
    ///
    /// [`super::cache::cached`] sets `inputs`, so the result of this call has none.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder of `root` cannot be listed, and when the system cannot open or read a PBO.
    /// A PBO with damaged data is not such an error.
    pub fn build(
        root: &Path,
        source: &str,
        options: &ShapeOptions,
        warnings: &mut dyn WarningSink,
    ) -> Result<Self, Error> {
        probe(root, options.skip_mod_folders)?;
        let mut files = walk(
            root,
            source,
            &|name| with_extension(name, "p3d"),
            usize::MAX,
            options.skip_mod_folders,
            &MODEL_NAMES,
            warnings,
        )?;
        let total = files.len();
        if options.max_models > 0 && total > options.max_models {
            files.truncate(options.max_models);
            warnings.warn(Warning::new(
                Some(MODEL_NAMES.capped),
                format!(
                    "the model index stops at {} models of {total}; the rest is not listed",
                    options.max_models
                ),
            ));
        }
        let left_out = total - files.len();
        let jobs = locate(root, &files)?;
        let outcomes = read_all(root, &files, &jobs, options.threads);
        let mut models = Vec::new();
        let mut not_models = 0_u64;
        for (file, outcome) in files.into_iter().zip(outcomes) {
            match outcome {
                Outcome::Shape(shape) => models.push(ShapeEntry {
                    file,
                    shape: shape.map(|shape| *shape),
                }),
                Outcome::NotModel => not_models = not_models.saturating_add(1),
                Outcome::Failed(why) => {
                    return Err(cannot_read(root, &file.pbo.pbo, &why));
                }
            }
        }
        Ok(Self {
            format: SHAPES_FORMAT,
            version: env!("CARGO_PKG_VERSION").to_string(),
            source: source.to_string(),
            inputs: Vec::new(),
            models,
            not_models,
            max_models: u64::try_from(options.max_models).unwrap_or(u64::MAX),
            left_out: u64::try_from(left_out).unwrap_or(u64::MAX),
        })
    }
}

/// Where the data of a model is in its PBO.
#[derive(Clone, Copy)]
struct Stored {
    offset: u64,
    size: u64,
    original_size: u32,
    compressed: bool,
    /// The length of the PBO.
    len: u64,
}

impl Stored {
    fn of(entry: &IndexEntry, len: u64) -> Self {
        Self {
            offset: entry.offset,
            size: entry.size,
            original_size: entry.original_size,
            compressed: entry.compressed,
            len,
        }
    }
}

/// What one file gives.
enum Outcome {
    Shape(Result<Box<ModelShape>, String>),
    NotModel,
    /// The system did not open or read the PBO, so the build fails.
    Failed(String),
}

/// A reader that keeps the first error of the reader below it. Such an error is one of the system. Data that
/// ends too soon or that is damaged is not.
struct Watched<R> {
    inner: R,
    failed: Option<String>,
}

impl<R> Watched<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            failed: None,
        }
    }

    fn keep<T>(&mut self, result: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(why) = &result
            && why.kind() != ErrorKind::Interrupted
        {
            self.failed.get_or_insert_with(|| why.to_string());
        }
        result
    }
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let result = self.inner.read(buffer);
        self.keep(result)
    }
}

impl<R: Seek> Seek for Watched<R> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let result = self.inner.seek(position);
        self.keep(result)
    }
}

/// The error of a PBO that the system does not open or read.
fn cannot_read(root: &Path, pbo: &str, why: &str) -> Error {
    let path = root.join(pbo).display().to_string();
    error!("cannot read the PBO \"{}\": {why}", printable(&path))
}

/// Fails when the system cannot open a PBO of `root` or cannot read its header. [`walk`] only warns for such a
/// PBO, and the index would then lack its models.
fn probe(root: &Path, skip_mod_folders: bool) -> Result<(), Error> {
    // the walk that follows gives the warnings of the folders
    let options = FileIndexOptions {
        skip_mod_folders,
        ..FileIndexOptions::default()
    };
    for path in pbo_files_with(root, &options, &mut Warnings::new())? {
        let shown = path.display().to_string();
        let failed = match File::open(&path) {
            Ok(file) => {
                let mut reader = Watched::new(file);
                // a damaged header is a warning of the walk
                let _ = read_index(&mut reader);
                reader.failed
            }
            Err(why) => Some(why.to_string()),
        };
        if let Some(why) = failed {
            return Err(error!(
                "cannot read the PBO \"{}\": {why}",
                printable(&shown)
            ));
        }
    }
    Ok(())
}

/// The position of each file, or why there is none. Each PBO header is read once.
fn locate(root: &Path, files: &[FileEntry]) -> Result<Vec<Result<Stored, String>>, Error> {
    let mut by_pbo: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        by_pbo.entry(file.pbo.pbo.as_str()).or_default().push(at);
    }
    let mut jobs: Vec<Result<Stored, String>> = files
        .iter()
        .map(|_| Err("the entry is not in the PBO".to_string()))
        .collect();
    for (pbo, wanted) in by_pbo {
        let mut reader = open_pbo(root, pbo).map_err(|why| cannot_read(root, pbo, &why))?;
        let index = read_index(&mut reader);
        if let Some(why) = &reader.failed {
            return Err(cannot_read(root, pbo, why));
        }
        let index = match index {
            Ok(index) => index,
            Err(why) => {
                for at in wanted {
                    if let Some(job) = jobs.get_mut(at) {
                        *job = Err(format!("the PBO does not read: {why}"));
                    }
                }
                continue;
            }
        };
        let mut names: BTreeMap<String, &IndexEntry> = BTreeMap::new();
        for entry in &index.entries {
            names.entry(entry.name.replace('/', "\\")).or_insert(entry);
        }
        for at in wanted {
            let Some(file) = files.get(at) else { continue };
            let prefix = (!file.prefix.is_empty()).then_some(file.prefix.as_str());
            let stored = inner_name(prefix, &file.path)
                .and_then(|name| names.get(&name).copied())
                .map(|entry| Stored::of(entry, index.len));
            if let (Some(stored), Some(job)) = (stored, jobs.get_mut(at)) {
                *job = Ok(stored);
            }
        }
    }
    Ok(jobs)
}

/// The PBO `pbo` below `root`, or the reason why it does not open; the caller names the path.
fn open_pbo(root: &Path, pbo: &str) -> Result<Watched<File>, String> {
    let relative = safe_relative_path(pbo).ok_or_else(|| "its path is not safe".to_string())?;
    File::open(root.join(relative))
        .map(Watched::new)
        .map_err(|why| why.to_string())
}

/// The outcome of each job, in the order of the jobs, read by at most `threads` threads.
fn read_all(
    root: &Path,
    files: &[FileEntry],
    jobs: &[Result<Stored, String>],
    threads: usize,
) -> Vec<Outcome> {
    let batches = jobs.len().div_ceil(BATCH);
    let next = AtomicUsize::new(0);
    let mut slots: Vec<Option<Outcome>> = jobs.iter().map(|_| None).collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.max(1).min(batches))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    let mut open: Option<(&str, Watched<File>)> = None;
                    loop {
                        let batch = next.fetch_add(1, Ordering::Relaxed);
                        if batch >= batches {
                            break;
                        }
                        let start = batch.saturating_mul(BATCH);
                        for (at, (file, job)) in
                            files.iter().zip(jobs).enumerate().skip(start).take(BATCH)
                        {
                            done.push((at, read_one(root, &file.pbo.pbo, job, &mut open)));
                        }
                    }
                    done
                })
            })
            .collect();
        for worker in workers {
            // a thread that panicked leaves its slots empty, which the loop below reports
            if let Ok(done) = worker.join() {
                for (at, outcome) in done {
                    if let Some(slot) = slots.get_mut(at) {
                        *slot = Some(outcome);
                    }
                }
            }
        }
    });
    slots
        .into_iter()
        .map(|slot| {
            slot.unwrap_or_else(|| Outcome::Shape(Err("the reader of the model stopped".into())))
        })
        .collect()
}

/// Reads one model; `open` keeps the PBO of the last file.
fn read_one<'a>(
    root: &Path,
    pbo: &'a str,
    job: &Result<Stored, String>,
    open: &mut Option<(&'a str, Watched<File>)>,
) -> Outcome {
    let stored = match job {
        Ok(stored) => *stored,
        Err(why) => return Outcome::Shape(Err(why.clone())),
    };
    if open.as_ref().is_none_or(|(name, _)| *name != pbo) {
        match open_pbo(root, pbo) {
            Ok(reader) => *open = Some((pbo, reader)),
            Err(why) => return Outcome::Failed(why),
        }
    }
    match open.as_mut() {
        Some((_, reader)) => read_model(reader, stored),
        None => Outcome::Failed("the PBO is not open".into()),
    }
}

/// Reads the model at `stored` from the PBO of `reader`.
fn read_model<R: Read + Seek>(reader: &mut Watched<R>, stored: Stored) -> Outcome {
    let data = model_bytes(reader, stored);
    if let Some(why) = &reader.failed {
        return Outcome::Failed(why.clone());
    }
    match data {
        Ok(Some(data)) => Outcome::Shape(
            ModelShape::read(&data)
                .map(Box::new)
                .map_err(|why| why.to_string()),
        ),
        Ok(None) => Outcome::NotModel,
        Err(why) => Outcome::Shape(Err(why.to_string())),
    }
}

/// True if `data` starts with the header of a model.
fn is_model(data: &[u8]) -> bool {
    data.starts_with(b"ODOL") || data.starts_with(b"MLOD")
}

/// The bytes of a model, or `None` when the entry is not a model. A file that is not compressed is read whole only
/// when its first bytes are those of a model.
fn model_bytes<R: Read + Seek>(reader: &mut R, stored: Stored) -> Result<Option<Vec<u8>>, Error> {
    if stored
        .offset
        .checked_add(stored.size)
        .is_none_or(|end| end > stored.len)
    {
        return Err(error!("the data of the entry ends past the end of the PBO"));
    }
    reader.seek(SeekFrom::Start(stored.offset))?;
    let mut data = Vec::new();
    if !stored.compressed {
        (&mut *reader)
            .take(stored.size.min(4))
            .read_to_end(&mut data)?;
        if !is_model(&data) {
            return Ok(None);
        }
    }
    let unpacked = if stored.compressed {
        u64::from(stored.original_size)
    } else {
        stored.size
    };
    if stored.size > MAX_MODEL_BYTES || unpacked > MAX_MODEL_BYTES {
        return Err(error!(
            "the file has more than {MAX_MODEL_BYTES} bytes, which is not read"
        ));
    }
    let read = u64::try_from(data.len()).unwrap_or(u64::MAX);
    (&mut *reader)
        .take(stored.size.saturating_sub(read))
        .read_to_end(&mut data)?;
    if stored.compressed {
        data = decompress_entry(&data, stored.original_size)?;
    }
    Ok(is_model(&data).then_some(data))
}

/// One class of the config, or one model that no placeable class uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CatalogueEntry {
    /// The class path with the names as written, for example `CfgVehicles/Land_Wall_Gate_Wood1`; [`None`] for a
    /// model without a class.
    pub class: Option<String>,
    /// The `displayName`, with a stringtable key replaced by its text; empty without one.
    pub display_name: String,
    /// The `descriptionShort`, with a stringtable key replaced by its text; empty without one.
    pub description: String,
    /// The path of the model file that wins, `\`-separated. For a model that is not found it is the value of
    /// the config as written.
    pub model: String,
    /// `vanilla` or the mod name; see the module documentation.
    pub source: String,
    /// The source of the model file that wins; empty for a model that is not found.
    #[serde(default)]
    pub model_source: String,
    /// False for a class with a `scope` of 0 or without one; a model without a class is placeable.
    pub placeable: bool,
    /// The values of the model properties `class` and `map` that are not empty.
    pub tags: Vec<String>,
    /// The values of the hide animations of the model in a new object of the class, as [`start_values`] gives
    /// them. An animation with the value 0 is not in the map. Empty for a model without a class.
    ///
    /// The keys are those of [`ShapeHide::controller`](crate::measure::ShapeHide::controller): the lower-case source, or `user/<name>` and `/<name>` for
    /// an animation with the source `user` or with an empty source. [`hidden_hides`] with these values gives the
    /// hidden hides:
    ///
    /// ```text
    /// hidden_hides(shape, &|key| entry.start_values.get(key).copied().unwrap_or(0.0))
    /// ```
    pub start_values: BTreeMap<String, f32>,
    /// The measurement of the start state (of the whole model without a class), or why there is none. It is
    /// that of the mesh of the model; see [`CatalogueEntry::whole`].
    pub measurement: Result<Measurement, String>,
    /// The measurement of the whole object: the mesh and its fixed parts.
    pub whole: Whole,
    /// The start state of the class hides all parts of the object, which scripts show later. Then
    /// [`CatalogueEntry::measurement`] and [`CatalogueEntry::whole`] are those of all parts, so
    /// [`CatalogueEntry::start_values`] hides what they measure.
    #[serde(default)]
    pub all_parts_hidden: bool,
    /// The class has a `reversed` value that is a number and not 0, its own or from a base class: the game turns
    /// its model by 180 degrees about the vertical axis. dayzmake takes a class without the value as not turned;
    /// this was not checked in the game.
    ///
    /// This is true for an object that is placed by the class name, and for an object of a world file that the
    /// game gives this class (see [`reversed_point`](crate::measure::reversed_point)). Other objects of a world file
    /// and objects placed by the model path have the axes of the file.
    ///
    /// [`CatalogueEntry::measurement`] and [`CatalogueEntry::whole`] of such an entry are in the axes of the game,
    /// with x and z of the other sign than in the file. The sizes and heights are the same. Turn other points of
    /// the model with [`reversed_point`](crate::measure::reversed_point). An entry without a class has the axes of
    /// the file, and so has [`Catalogue::shape`].
    #[serde(default)]
    pub reversed: bool,
}

/// The measurement of a whole object: the visible mesh and the visible meshes of its fixed proxies, and of
/// their proxies.
///
/// A proxy whose [`model_key`] is in [`Catalogue::slots`] is an attachment slot or a seat, is empty and is left out. For a class,
/// a proxy that the start state hides is left out too; the proxies of a proxy use the start state 0. The
/// transform of a proxy places the coordinates of the author of the proxy model, so a point of the proxy is at
/// `transform * (vertex + centre)`. A proxy model in MLOD format has no centre, so its centre is zero: its
/// coordinates are those of the author. A proxy that contains itself ends there.
///
/// The box of a proxy is that of its vertices after the transform: of their
/// [`ShapePart::hull`](crate::measure::ShapePart::hull), within 1 mm for a transform that scales by at most 37.
/// It is an upper bound, from the corners of the box of a part, when the part has no hull and past 2²⁶ points
/// for all entries together.
///
/// An entry without a measurement has the default value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Whole {
    /// The box of the whole object in [`Measurement::visual`], with the ground that follows from this box.
    /// [`Measurement::collision`] is that of the model itself. An object without an own visible mesh has the
    /// box of its parts.
    pub measurement: Measurement,
    /// The [`model_key`]s of the fixed proxies that are not in the box, sorted: the model is not found or does
    /// not read, the proxy has no transform (MLOD), or the transform puts it at a position that is not finite.
    pub left_out: Vec<String>,
    /// A limit cut the walk over the proxies, so the box can be too small: a depth of 4, 1000 proxies of one
    /// entry, or the limit for all entries together.
    pub cut: bool,
}

impl Whole {
    /// True if no fixed proxy is missing from the box and no limit cut the walk.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.left_out.is_empty() && !self.cut
    }
}

/// The model file that wins for one path.
struct Model {
    path: String,
    source: String,
    shape: Result<ModelShape, String>,
    /// The tags of the shape, found once.
    tags: Vec<String>,
}

/// The entry of a model without a class.
fn bare(model: &Model, texts: &mut Texts) -> CatalogueEntry {
    CatalogueEntry {
        class: None,
        display_name: String::new(),
        description: String::new(),
        model: model.path.clone(),
        source: model.source.clone(),
        model_source: model.source.clone(),
        placeable: true,
        tags: model.tags.iter().map(|tag| texts.copy(tag)).collect(),
        start_values: BTreeMap::new(),
        measurement: model
            .shape
            .as_ref()
            .map(measure_whole)
            .map_err(Clone::clone),
        whole: Whole::default(),
        all_parts_hidden: false,
        reversed: false,
    }
}

/// The catalogue of the models and classes of the selected sources. See the module documentation.
pub struct Catalogue {
    entries: Vec<CatalogueEntry>,
    /// The winning models by [`model_key`].
    models: BTreeMap<String, Model>,
    /// The entries by lower-case class name.
    by_name: BTreeMap<String, Vec<usize>>,
    /// The entries by the [`model_key`] of their model.
    by_model: BTreeMap<String, Vec<usize>>,
    /// The [`slot_proxies`] of the config.
    slots: BTreeSet<String>,
    seats: BTreeSet<String>,
}

/// The key of a model path: [`lookup_key`], with `.p3d` added when the file name has no extension.
#[must_use]
pub fn model_key(model: &str) -> String {
    let mut key = lookup_key(model);
    if !key.is_empty()
        && !key
            .rsplit('\\')
            .next()
            .is_some_and(|name| name.contains('.'))
    {
        key.push_str(".p3d");
    }
    key
}

/// The boxes of `measurement` in the axes of the game, for a class that the game turns.
fn turn(measurement: &mut Measurement) {
    measurement.visual = measurement.visual.map(Bounds::reversed);
    measurement.collision = measurement.collision.map(Bounds::reversed);
}

/// The number of a property value; a string counts when it is a number.
#[expect(
    clippy::cast_possible_truncation,
    reason = "config numbers are small; a value out of range becomes infinite, which is left out"
)]
fn number(value: &PropValue) -> Option<f32> {
    let number = match value {
        PropValue::Integer(value) => value.to_string().parse().ok()?,
        PropValue::Number(value) => *value as f32,
        PropValue::String(value) if value.len() <= MAX_NUMBER => value.trim().parse().ok()?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// The value of the property `name` of `class` in the nearest class that has it. It is not copied.
fn nearest<'a>(view: &mut ClassView<'a>, class: &str, name: &str) -> Option<&'a PropValue> {
    view.definitions(class, name)
        .first()
        .map(|prop| &prop.value)
}

/// The string of the property `name` of `class`, unless it is empty. It is not copied.
fn text<'a>(view: &mut ClassView<'a>, class: &str, name: &str) -> Option<&'a str> {
    match nearest(view, class, name)? {
        PropValue::String(value) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// At most `max` bytes of `text`, cut at a character boundary.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

/// At most [`MAX_TEXT`] bytes of `text`.
fn bounded(text: &str) -> String {
    cut(text, MAX_TEXT).to_string()
}

/// What is left of [`MAX_TEXT_BYTES`].
struct Texts(usize);

impl Texts {
    /// The copy of `text` that an entry keeps.
    fn copy(&mut self, text: &str) -> String {
        let text = cut(text, MAX_TEXT);
        if let Some(left) = self.0.checked_sub(text.len()) {
            self.0 = left;
            text.to_string()
        } else {
            cut(text, SHORT_TEXT).to_string()
        }
    }
}

/// True if `name` can be the name of a config class.
fn is_class_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(|c: char| c == '/' || c.is_whitespace())
}

/// One animation of a model, as the look-up of its start value needs it: the name and the source.
type Animation<'a> = (&'a str, &'a str);

/// The animations of the hides of `shape`, one for each [`ShapeHide::controller`](crate::measure::ShapeHide::controller).
fn animations(shape: &ModelShape) -> BTreeMap<String, Animation<'_>> {
    shape
        .hides
        .iter()
        .filter_map(|hide| {
            let key = hide.controller()?;
            Some((key, (hide.name.as_str(), hide.source.as_str())))
        })
        .collect()
}

/// The start value of an animation in a new object of `class`: the rule of the engine, checked in the game.
///
/// With `AS` as the `AnimationSources` of the class, the name `N` and the source `S` of the animation:
///
/// 1. `AS/S` exists: its `initPhase` when its own `source` is `user`, else 0.
/// 2. `AS/S` does not exist and `S` is `user` or empty: the `initPhase` of `AS/N`, or 0.
/// 3. Else 0.
///
/// No case counts.
fn start_value(view: &mut ClassView<'_>, class: &str, (name, source): Animation<'_>) -> f32 {
    let child = |name: &str| format!("{class}/AnimationSources/{name}");
    let of_source = is_class_name(source).then(|| child(source));
    let path = match of_source {
        Some(path) if view.exists(&path) => {
            let user = text(view, &path, "source")
                .is_some_and(|source| source.eq_ignore_ascii_case("user"));
            user.then_some(path)
        }
        _ => {
            let own = source.is_empty() || source.eq_ignore_ascii_case("user");
            (own && is_class_name(name)).then(|| child(name))
        }
    };
    path.and_then(|path| nearest(view, &path, "initPhase").and_then(number))
        .unwrap_or(0.0)
}

/// The start values of the animations that are not 0, by their keys.
fn start_values_of(
    view: &mut ClassView<'_>,
    class: &str,
    animations: &BTreeMap<String, Animation<'_>>,
) -> BTreeMap<String, f32> {
    animations
        .iter()
        .filter_map(|(key, animation)| {
            let value = start_value(view, class, *animation);
            (value != 0.0).then(|| (key.clone(), value))
        })
        .collect()
}

/// The values of the hide animations of `shape` in a new object of `class`, by [`ShapeHide::controller`](crate::measure::ShapeHide::controller). An
/// animation with the value 0 is not in the map.
///
/// The rule is that of the engine, checked in the game. With `AS` as the `AnimationSources` of the class (own or
/// inherited), the name `N` and the source `S` of an animation, without regard to case:
///
/// 1. `AS/S` exists: its `initPhase` is the value when its own `source` is `user`, else the value is 0.
/// 2. `AS/S` does not exist and `S` is `user` or empty: the `initPhase` of `AS/N`, or 0.
/// 3. Else the value is 0.
pub fn start_values(
    view: &mut ClassView<'_>,
    class: &str,
    shape: &ModelShape,
) -> BTreeMap<String, f32> {
    start_values_of(view, class, &animations(shape))
}

/// The [`model_key`]s of the proxies that are empty on a new object: the models of the `CfgNonAIVehicles` classes
/// that have an `inventorySlot` (attachment slots), and the [`seat_proxies`].
pub fn slot_proxies(view: &mut ClassView<'_>) -> BTreeSet<String> {
    let mut found = proxy_models(view, |view, class| {
        // `+=` can add to an array of a base class
        view.definitions(class, "inventorySlot")
            .iter()
            .any(|prop| match &prop.value {
                PropValue::String(slot) => !slot.is_empty(),
                PropValue::Array(slots) => !slots.is_empty(),
                _ => false,
            })
    });
    found.extend(seat_proxies(view));
    found
}

/// The [`model_key`]s of the models of the `CfgNonAIVehicles` classes that have the base class `ProxyCrew`,
/// directly or not: the seats of the vehicles. The config of the game names this base class, but has no class of
/// this name.
pub fn seat_proxies(view: &mut ClassView<'_>) -> BTreeSet<String> {
    proxy_models(view, |view, class| view.derives_from(class, "ProxyCrew"))
}

/// The [`model_key`]s of the models of the `CfgNonAIVehicles` classes for which `wanted` is true.
fn proxy_models(
    view: &mut ClassView<'_>,
    wanted: impl Fn(&mut ClassView<'_>, &str) -> bool,
) -> BTreeSet<String> {
    view.children("CfgNonAIVehicles")
        .into_iter()
        .filter_map(|class| {
            let found = wanted(view, &class);
            let model = text(view, &class, "model")?;
            found.then(|| model_key(&bounded(model)))
        })
        .collect()
}

fn tags(shape: &ModelShape) -> Vec<String> {
    ["class", "map"]
        .iter()
        .filter_map(|wanted| {
            shape
                .properties
                .iter()
                .find(|(name, value)| name == wanted && !value.is_empty())
                .map(|(_, value)| bounded(value))
        })
        .collect()
}

/// A model key and the start state, with the bits of each value.
type StateKey<'a> = (&'a str, Vec<(String, u32)>);

/// What one pair of model and start state gives. It is found once, not once for each class.
struct State {
    /// The number of the state.
    id: usize,
    /// The measurement of the mesh.
    measurement: Measurement,
    /// The [`hidden_hides`] of the state.
    hidden: Vec<bool>,
}

/// The measurements of the classes, one for each pair of model and start state.
struct Measurer<'a> {
    models: &'a BTreeMap<String, Model>,
    /// The [`animations`] of a model.
    animations: BTreeMap<&'a str, BTreeMap<String, Animation<'a>>>,
    measured: BTreeMap<StateKey<'a>, Rc<State>>,
    /// What is left of [`MAX_MEASURE_WORK`].
    work: usize,
    /// What is left of [`MAX_SOURCE_LOOKUPS`].
    lookups: usize,
    /// What is left of [`MAX_START_BYTES`].
    start_bytes: usize,
}

impl<'a> Measurer<'a> {
    fn new(models: &'a BTreeMap<String, Model>) -> Self {
        Self {
            models,
            animations: BTreeMap::new(),
            measured: BTreeMap::new(),
            work: MAX_MEASURE_WORK,
            lookups: MAX_SOURCE_LOOKUPS,
            start_bytes: MAX_START_BYTES,
        }
    }

    /// The start state that matters for the model `key`, and what it gives.
    fn of(
        &mut self,
        view: &mut ClassView<'_>,
        class: &str,
        key: &str,
    ) -> (BTreeMap<String, f32>, Result<Rc<State>, String>) {
        let none = |why: &str| (BTreeMap::new(), Err(bounded(why)));
        let models = self.models;
        let Some((key, model)) = models.get_key_value(key) else {
            return none("model not found");
        };
        let shape = match &model.shape {
            Ok(shape) => shape,
            Err(why) => return none(why),
        };
        let mut start = BTreeMap::new();
        if !shape.hides.is_empty() {
            let animations = self
                .animations
                .entry(key.as_str())
                .or_insert_with(|| animations(shape));
            // first the look-ups: past their limit, nothing walks the animations for each class
            // one animation can walk the chain of the class for the class, the `source` and the `initPhase`
            let walks = animations.len().saturating_mul(3);
            let Some(left) = self.lookups.checked_sub(walks) else {
                return none("too many animations to look up");
            };
            let long =
                |(name, source): &Animation<'_>| name.len() > MAX_TEXT || source.len() > MAX_TEXT;
            if class.len() > MAX_TEXT || animations.values().any(long) {
                return none("the name of the class or of an animation is too long");
            }
            self.lookups = left;
            start = start_values_of(view, class, animations);
        }
        let bytes = start.keys().map(String::len).sum();
        let Some(left) = self.start_bytes.checked_sub(bytes) else {
            return none("the names of the animations of all start states are too long");
        };
        self.start_bytes = left;
        let state: Vec<(String, u32)> = start
            .iter()
            .map(|(name, value)| (name.clone(), value.to_bits()))
            .collect();
        if let Some(found) = self.measured.get(&(key.as_str(), state.clone())) {
            return (start, Ok(Rc::clone(found)));
        }
        let parts = shape
            .visual
            .iter()
            .chain(&shape.collision)
            .map(|part| part.hides.len().saturating_add(1));
        let proxies = shape.proxies.iter().map(|proxy| proxy.hides.len());
        let cost = parts
            .chain(proxies)
            .fold(shape.hides.len().saturating_add(1), usize::saturating_add);
        let Some(left) = self.work.checked_sub(cost) else {
            return (
                start,
                Err("too many different start states of models with many parts".to_string()),
            );
        };
        self.work = left;
        let hidden = hidden_at(shape, &start);
        let found = Rc::new(State {
            id: self.measured.len(),
            measurement: measure_hidden(shape, &hidden),
            hidden,
        });
        self.measured
            .insert((key.as_str(), state), Rc::clone(&found));
        (start, Ok(found))
    }
}

impl Catalogue {
    /// The catalogue of the models of `shapes` and the classes of `config`, with the texts of `table` in
    /// `language`.
    ///
    /// `lookup` must hold the files of the same sources as `shapes`, built from unfiltered indexes, so that it can
    /// decide which file of a path wins. `config` is the merged layer of the same sources.
    #[must_use]
    pub fn new(
        lookup: &FileLookup,
        shapes: Vec<ShapeIndex>,
        config: &ConfigLayer,
        table: &Stringtable,
        language: &str,
    ) -> Self {
        let mut models = BTreeMap::new();
        // by source: whether a limit cut its index
        let mut indexed = BTreeMap::new();
        for index in shapes {
            indexed.insert(index.source.clone(), index.left_out > 0);
            for entry in index.models {
                if lookup.get(&entry.file.path) == Some(&entry.file) {
                    models
                        .entry(lookup_key(&entry.file.path))
                        .or_insert_with(|| Model {
                            path: entry.file.path,
                            source: entry.file.pbo.source,
                            tags: entry.shape.as_ref().map(tags).unwrap_or_default(),
                            shape: entry.shape,
                        });
                }
            }
        }
        let mut view = ClassView::new(config);
        let slots = slot_proxies(&mut view);
        let seats = seat_proxies(&mut view);
        let mut wholes = Wholes::new(&models, &slots);
        let mut texts = Texts(MAX_TEXT_BYTES);
        let classes = Classes {
            lookup,
            indexed: &indexed,
            models: &models,
            config,
            table,
            language,
        };
        let mut entries = classes.entries(&mut wholes, &mut texts);
        let used: BTreeSet<String> = entries
            .iter()
            .filter(|entry| entry.placeable)
            .map(|entry| model_key(&entry.model))
            .collect();
        for (_, model) in models.iter().filter(|(key, _)| !used.contains(*key)) {
            let mut entry = bare(model, &mut texts);
            wholes.fill(&mut entry, None);
            entries.push(entry);
        }
        entries.sort_by_cached_key(|entry| {
            let class = entry.class.as_deref().unwrap_or_default();
            (
                entry.class.is_none(),
                class_name(class).to_lowercase(),
                model_key(&entry.model),
                class.to_lowercase(),
            )
        });
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut by_model: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (at, entry) in entries.iter().enumerate() {
            if let Some(class) = &entry.class {
                by_name
                    .entry(class_name(class).to_ascii_lowercase())
                    .or_default()
                    .push(at);
            }
            by_model
                .entry(model_key(&entry.model))
                .or_default()
                .push(at);
        }
        Self {
            entries,
            models,
            by_name,
            by_model,
            slots,
            seats,
        }
    }

    /// The [`slot_proxies`] of the config of this catalogue: the proxies that are empty on a new object, the
    /// seats included.
    #[must_use]
    pub fn slots(&self) -> &BTreeSet<String> {
        &self.slots
    }

    /// The [`seat_proxies`] of the config of this catalogue.
    #[must_use]
    pub fn seats(&self) -> &BTreeSet<String> {
        &self.seats
    }

    /// All entries, in the order that the module documentation gives.
    #[must_use]
    pub fn entries(&self) -> &[CatalogueEntry] {
        &self.entries
    }

    /// The entry of the model file at `model` itself, without a class: its measurement is that of the whole
    /// model. [`None`] when no file wins for the path. [`Catalogue::entries`] has such an entry only for a model
    /// that no placeable class uses.
    #[must_use]
    pub fn model(&self, model: &str) -> Option<CatalogueEntry> {
        let model = self.models.get(&model_key(model))?;
        let mut entry = bare(model, &mut Texts(MAX_TEXT_BYTES));
        Wholes::new(&self.models, &self.slots).fill(&mut entry, None);
        Some(entry)
    }

    /// The shape of the model at `model`, if the file that wins reads.
    #[must_use]
    pub fn shape(&self, model: &str) -> Option<&ModelShape> {
        self.models.get(&model_key(model))?.shape.as_ref().ok()
    }

    /// The entries that `name` names, without regard to case.
    ///
    /// A name is one of these, tried in this order:
    ///
    /// 1. A class name. The class of `CfgVehicles` wins; without one, all classes of this name in other roots.
    /// 2. `Root/Class`, for example `CfgWeapons/M4A1`.
    /// 3. A model path, with or without `.p3d`; it gives all entries of that model.
    ///
    /// # Errors
    ///
    /// Returns an error when nothing has this name; the text has up to 5 similar names.
    pub fn resolve(&self, name: &str) -> Result<Vec<&CatalogueEntry>, Error> {
        let name = name.trim();
        let pick = |at: &[usize]| -> Vec<&CatalogueEntry> {
            at.iter().filter_map(|at| self.entries.get(*at)).collect()
        };
        let mut found = Vec::new();
        if !name.contains(['/', '\\']) {
            found = self
                .by_name
                .get(&name.to_ascii_lowercase())
                .map_or_else(Vec::new, |at| pick(at));
            let vehicles: Vec<_> = found
                .iter()
                .copied()
                .filter(|entry| in_root(entry, "cfgvehicles"))
                .collect();
            if !vehicles.is_empty() {
                found = vehicles;
            }
        } else if let Some((root, class)) = name.split_once('/')
            && !class.contains(['/', '\\'])
        {
            found = self
                .by_name
                .get(&class.to_ascii_lowercase())
                .map_or_else(Vec::new, |at| pick(at));
            found.retain(|entry| in_root(entry, root));
        }
        if found.is_empty() {
            found = self
                .by_model
                .get(&model_key(name))
                .map_or_else(Vec::new, |at| pick(at));
        }
        if found.is_empty() {
            return Err(self.not_found(name));
        }
        Ok(found)
    }

    fn not_found(&self, name: &str) -> Error {
        let last = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let wanted = last.strip_suffix(".p3d").unwrap_or(&last);
        let mut similar: Vec<String> = Vec::new();
        if !wanted.is_empty() {
            let classes = self
                .by_name
                .iter()
                .filter(|(key, _)| key.contains(wanted))
                .filter_map(|(_, at)| self.entries.get(*at.first()?)?.class.as_deref())
                .map(class_name);
            let files = self
                .models
                .iter()
                .filter(|(key, _)| {
                    key.rsplit('\\')
                        .next()
                        .is_some_and(|file| file.contains(wanted))
                })
                .map(|(_, model)| model.path.as_str());
            similar = classes
                .chain(files)
                .take(MAX_SUGGESTIONS)
                .map(printable)
                .collect();
        }
        if similar.is_empty() {
            error!("no class and no model \"{}\"", printable(name))
        } else {
            error!(
                "no class and no model \"{}\"; similar: {}",
                printable(name),
                similar.join(", ")
            )
        }
    }
}

/// [`hidden_hides`] at the values `start`.
fn hidden_at(shape: &ModelShape, start: &BTreeMap<String, f32>) -> Vec<bool> {
    hidden_hides(shape, &|key| start.get(key).copied().unwrap_or(0.0))
}

/// The rows of a 3×4 matrix.
type Affine = [[f32; 4]; 3];

const IDENTITY: Affine = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn apply(matrix: &Affine, [x, y, z]: [f32; 3]) -> [f32; 3] {
    matrix.map(|[a, b, c, t]| a * x + b * y + c * z + t)
}

/// The matrix that applies `inner` to `v + centre` and then `outer`.
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the elements of two matrices"
)]
fn compose(outer: &Affine, inner: &Affine, centre: [f32; 3]) -> Affine {
    let [x, y, z] = apply(inner, centre);
    let [[a, b, c, _], [d, e, f, _], [g, h, i, _]] = *inner;
    outer.map(|[p, q, r, t]| {
        [
            p * a + q * d + r * g,
            p * b + q * e + r * h,
            p * c + q * f + r * i,
            p * x + q * y + r * z + t,
        ]
    })
}

/// The box of `points` after `matrix`; [`None`] when there is no point or a point is not finite after it.
fn placed(matrix: &Affine, points: impl IntoIterator<Item = [f32; 3]>) -> Option<Bounds> {
    let mut found: Option<Bounds> = None;
    for point in points {
        let point = apply(matrix, point);
        if !point.iter().all(|value| value.is_finite()) {
            return None;
        }
        let at = Bounds::new(point, point);
        found = Some(found.map_or(at, |found| found.union(at)));
    }
    found
}

/// The eight corners of `bounds`.
fn corners(bounds: Bounds) -> [[f32; 3]; 8] {
    let [x0, y0, z0] = bounds.min;
    let [x1, y1, z1] = bounds.max;
    [
        [x0, y0, z0],
        [x0, y0, z1],
        [x0, y1, z0],
        [x0, y1, z1],
        [x1, y0, z0],
        [x1, y0, z1],
        [x1, y1, z0],
        [x1, y1, z1],
    ]
}

/// The points that give the box of `part` after a matrix: its hull, or the corners of its box without one.
fn outline(part: &ShapePart) -> impl Iterator<Item = [f32; 3]> + '_ {
    let fallback = part.hull.is_empty().then(|| corners(part.bounds));
    part.hull
        .iter()
        .copied()
        .chain(fallback.into_iter().flatten())
}

/// A proxy model at the start state 0.
struct Placed {
    /// The box of its visible mesh.
    bounds: Option<Bounds>,
    /// The hidden hides.
    hidden: Vec<bool>,
    /// What it costs to place the outlines of its visible parts: their parts and points.
    cost: usize,
}

impl Placed {
    fn new(shape: &ModelShape) -> Self {
        let hidden = hidden_hides(shape, &|_| 0.0);
        let cost = shown_parts(&shape.visual, &hidden)
            .map(|part| part.hull.len().max(8))
            .fold(shape.visual.len(), usize::saturating_add);
        Self {
            bounds: measure_hidden(shape, &hidden).visual,
            hidden,
            cost,
        }
    }
}

/// What the walk over the proxies of a model gives.
#[derive(Default)]
struct Walked {
    found: Option<Bounds>,
    left_out: BTreeSet<String>,
    cut: bool,
}

/// The whole object of one start state, without the copy of the names that each entry gets.
struct Fitted {
    /// The measurement of the mesh.
    measurement: Measurement,
    /// The measurement of the whole object.
    whole: Measurement,
    /// The walk over the proxies, for a model that has some.
    walked: Option<Rc<Walked>>,
    /// The measurements are those of all parts, because the start state hides all of them.
    all_parts_hidden: bool,
}

/// The measurements of the whole objects, one for each start state.
struct Wholes<'a> {
    models: &'a BTreeMap<String, Model>,
    slots: &'a BTreeSet<String>,
    measured: BTreeMap<String, Rc<Placed>>,
    walked: BTreeMap<(String, Vec<bool>), Rc<Walked>>,
    /// By [`State::id`].
    fitted: BTreeMap<usize, Rc<Fitted>>,
    /// What is left of [`MAX_PROXY_WORK`].
    work: usize,
    /// What is left of [`MAX_POINT_WORK`].
    points: usize,
    /// What is left of [`MAX_LEFT_OUT_BYTES`].
    bytes: usize,
}

impl<'a> Wholes<'a> {
    fn new(models: &'a BTreeMap<String, Model>, slots: &'a BTreeSet<String>) -> Self {
        Self {
            models,
            slots,
            measured: BTreeMap::new(),
            walked: BTreeMap::new(),
            fitted: BTreeMap::new(),
            work: MAX_PROXY_WORK,
            points: MAX_POINT_WORK,
            bytes: MAX_LEFT_OUT_BYTES,
        }
    }

    /// Sets the measurements of `entry`, which has the start state `state` (none for a model without a class),
    /// and marks an entry whose start state hides all parts.
    fn fill(&mut self, entry: &mut CatalogueEntry, state: Option<&State>) {
        let Ok(measurement) = entry.measurement else {
            return;
        };
        let found = state.and_then(|state| self.fitted.get(&state.id).cloned());
        let fitted = if let Some(fitted) = found {
            fitted
        } else {
            let key = model_key(&entry.model);
            let models = self.models;
            let Some(shape) = models.get(&key).and_then(|model| model.shape.as_ref().ok()) else {
                return;
            };
            let hidden = state.map_or_else(Vec::new, |state| state.hidden.clone());
            let fitted = Rc::new(self.fit(key, shape, measurement, hidden));
            if let Some(state) = state {
                self.fitted.insert(state.id, Rc::clone(&fitted));
            }
            fitted
        };
        entry.measurement = Ok(fitted.measurement);
        entry.all_parts_hidden = fitted.all_parts_hidden;
        entry.whole = Whole {
            measurement: fitted.whole,
            ..Whole::default()
        };
        let Some(walked) = &fitted.walked else {
            return;
        };
        entry.whole.cut = walked.cut;
        // many classes can share one model, so their copies of the names have a limit
        let bytes = walked.left_out.iter().map(String::len).sum();
        match self.bytes.checked_sub(bytes) {
            Some(left) => {
                self.bytes = left;
                entry.whole.left_out = walked.left_out.iter().cloned().collect();
            }
            None => entry.whole.cut = true,
        }
    }

    /// The whole object of the model `key` without the parts that `hidden` marks, or with all parts when nothing
    /// of it is left to see.
    fn fit(
        &mut self,
        key: String,
        shape: &ModelShape,
        measurement: Measurement,
        hidden: Vec<bool>,
    ) -> Fitted {
        let starts_hidden = hidden.contains(&true);
        let (whole, walked) = self.whole(key.clone(), shape, measurement, hidden);
        if starts_hidden && whole.visual.is_none() {
            let measurement = measure_whole(shape);
            let (whole, walked) = self.whole(key, shape, measurement, Vec::new());
            if whole.visual.is_some() {
                return Fitted {
                    measurement,
                    whole,
                    walked,
                    all_parts_hidden: true,
                };
            }
        }
        Fitted {
            measurement,
            whole,
            walked,
            all_parts_hidden: false,
        }
    }

    /// The whole object of the model `key` without the parts that `hidden` marks; `measurement` is that of its
    /// mesh.
    fn whole(
        &mut self,
        key: String,
        shape: &ModelShape,
        mut measurement: Measurement,
        hidden: Vec<bool>,
    ) -> (Measurement, Option<Rc<Walked>>) {
        if shape.proxies.is_empty() {
            return (measurement, None);
        }
        let walked = self.walk(key, shape, hidden);
        let visual = match (measurement.visual, walked.found) {
            (Some(own), Some(found)) => Some(own.union(found)),
            (own, found) => own.or(found),
        };
        measurement.visual = visual;
        measurement.ground = visual.and_then(|visual| ground(shape, visual));
        (measurement, Some(walked))
    }

    fn walk(&mut self, key: String, shape: &ModelShape, hidden: Vec<bool>) -> Rc<Walked> {
        let state = (key, hidden);
        if let Some(walked) = self.walked.get(&state) {
            return Rc::clone(walked);
        }
        let mut walk = Proxies {
            models: self.models,
            slots: self.slots,
            left: MAX_PROXIES,
            work: self.work,
            points: self.points,
            bytes: self.bytes,
            ancestors: vec![state.0.clone()],
            measured: &mut self.measured,
            walked: Walked::default(),
        };
        walk.visit(shape, &state.1, &IDENTITY, 1);
        self.work = walk.work;
        self.points = walk.points;
        self.bytes = walk.bytes;
        let walked = Rc::new(walk.walked);
        self.walked.insert(state, Rc::clone(&walked));
        walked
    }
}

/// The walk over the proxies of one entry.
struct Proxies<'a, 'm> {
    models: &'a BTreeMap<String, Model>,
    slots: &'a BTreeSet<String>,
    /// What is left of [`MAX_PROXIES`].
    left: usize,
    /// What is left of [`MAX_PROXY_WORK`].
    work: usize,
    /// What is left of [`MAX_POINT_WORK`].
    points: usize,
    /// What is left of [`MAX_LEFT_OUT_BYTES`].
    bytes: usize,
    /// The model keys of the models on the path to the current one.
    ancestors: Vec<String>,
    measured: &'m mut BTreeMap<String, Rc<Placed>>,
    walked: Walked,
}

impl Proxies<'_, '_> {
    /// Names the proxy model `key` as not in the box.
    fn leave_out(&mut self, key: &str) {
        let name = cut(key, MAX_TEXT);
        if self.walked.left_out.contains(name) {
            return;
        }
        let Some(left) = self.bytes.checked_sub(name.len()) else {
            self.walked.cut = true;
            return;
        };
        self.bytes = left;
        self.walked.left_out.insert(name.to_string());
    }

    /// Adds the boxes of the proxies of `shape`, which `place` puts into the space of the entry.
    fn visit(&mut self, shape: &ModelShape, hidden: &[bool], place: &Affine, depth: usize) {
        for proxy in &shape.proxies {
            let cost = proxy.hides.len().saturating_add(1);
            let (Some(left), Some(work)) = (self.left.checked_sub(1), self.work.checked_sub(cost))
            else {
                self.walked.cut = true;
                return;
            };
            self.left = left;
            self.work = work;
            if proxy
                .hides
                .iter()
                .any(|hide| hidden.get(*hide).copied().unwrap_or(false))
            {
                continue;
            }
            let key = model_key(&proxy.model);
            if self.slots.contains(&key) || self.ancestors.contains(&key) {
                continue;
            }
            if depth > MAX_PROXY_DEPTH {
                self.walked.cut = true;
                return;
            }
            let models = self.models;
            let child = models.get(&key).and_then(|model| model.shape.as_ref().ok());
            let (Some(transform), Some(child)) = (proxy.transform, child) else {
                self.leave_out(&key);
                continue;
            };
            let measured = Rc::clone(
                self.measured
                    .entry(key.clone())
                    .or_insert_with(|| Rc::new(Placed::new(child))),
            );
            // an MLOD model holds the coordinates of the author
            let place = compose(place, &transform, child.center.unwrap_or_default());
            if let Some(bounds) = measured.bounds {
                let bounds = if let Some(left) = self.points.checked_sub(measured.cost) {
                    self.points = left;
                    let parts = shown_parts(&child.visual, &measured.hidden);
                    placed(&place, parts.flat_map(outline))
                } else {
                    placed(&place, corners(bounds))
                };
                match bounds {
                    Some(bounds) => {
                        let found = self.walked.found;
                        self.walked.found = Some(found.map_or(bounds, |found| found.union(bounds)));
                    }
                    None => {
                        self.leave_out(&key);
                    }
                }
            }
            self.ancestors.push(key);
            self.visit(child, &measured.hidden, &place, depth + 1);
            self.ancestors.pop();
        }
    }
}

/// The last name of a class path.
fn class_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// True if the class of `entry` is in the top-level class `root`.
fn in_root(entry: &CatalogueEntry, root: &str) -> bool {
    entry
        .class
        .as_deref()
        .and_then(|class| class.split_once('/'))
        .is_some_and(|(found, _)| found.eq_ignore_ascii_case(root))
}

/// What the entries of the classes are made from.
struct Classes<'a> {
    lookup: &'a FileLookup,
    /// By source: whether a limit cut its index.
    indexed: &'a BTreeMap<String, bool>,
    models: &'a BTreeMap<String, Model>,
    config: &'a ConfigLayer,
    table: &'a Stringtable,
    language: &'a str,
}

impl Classes<'_> {
    /// The entries of the classes of each top-level class that have a `model`.
    fn entries(&self, wholes: &mut Wholes<'_>, texts: &mut Texts) -> Vec<CatalogueEntry> {
        let Classes {
            lookup,
            indexed,
            models,
            config,
            table,
            language,
        } = *self;
        let mut view = ClassView::new(config);
        let mut measurer = Measurer::new(models);
        let mut entries = Vec::new();
        for (class, node) in &config.nodes {
            let Some((root, name)) = class.split_once('/') else {
                continue;
            };
            if node.deleted || name.contains('/') || config.live(root).is_none() {
                continue;
            }
            let Some(written) = text(&mut view, class, "model").map(bounded) else {
                continue;
            };
            let key = model_key(&written);
            let found = models.get(&key);
            let unread = found
                .is_none()
                .then(|| lookup.get(&key))
                .flatten()
                .map(|file| match indexed.get(&file.pbo.source) {
                    None => "the models of its source are not read",
                    Some(true) => "the model is past the model limit",
                    Some(false) => "not a model: it is neither ODOL nor MLOD",
                });
            let (start_values, state) = match unread {
                Some(why) => (BTreeMap::new(), Err(why.to_string())),
                None => measurer.of(&mut view, class, &key),
            };
            let placeable = nearest(&mut view, class, "scope")
                .and_then(number)
                .is_some_and(|scope| scope != 0.0);
            let mut shown = |property: &str| {
                text(&mut view, class, property)
                    .map(|value| texts.copy(resolve(table, cut(value, MAX_TEXT), language)))
                    .unwrap_or_default()
            };
            let display_name = shown("displayName");
            let description = shown("descriptionShort");
            let source = node
                .pbos
                .first()
                .and_then(|at| config.pbos.get(usize::try_from(*at).ok()?))
                .map(|pbo| pbo.source.clone())
                .unwrap_or_default();
            let mut entry = CatalogueEntry {
                class: Some(bounded(&display_path(config, class))),
                display_name,
                description,
                model: match found {
                    Some(model) => model.path.clone(),
                    None => texts.copy(&written),
                },
                model_source: found.map(|model| model.source.clone()).unwrap_or_default(),
                source,
                placeable,
                tags: found
                    .map(|model| model.tags.iter().map(|tag| texts.copy(tag)).collect())
                    .unwrap_or_default(),
                start_values,
                measurement: state
                    .as_ref()
                    .map(|state| state.measurement)
                    .map_err(Clone::clone),
                whole: Whole::default(),
                all_parts_hidden: false,
                reversed: nearest(&mut view, class, "reversed")
                    .and_then(number)
                    .is_some_and(|reversed| reversed != 0.0),
            };
            wholes.fill(&mut entry, state.ok().as_deref());
            // after the measurements of the parts, which are in the axes of the model
            if entry.reversed {
                if let Ok(measurement) = &mut entry.measurement {
                    turn(measurement);
                }
                turn(&mut entry.whole.measurement);
            }
            entries.push(entry);
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The caller names the path, so the reason does not.
    #[test]
    fn a_pbo_that_does_not_open_gives_the_plain_reason() {
        let tmp = tempfile::tempdir().expect("a temporary directory");
        let why = open_pbo(tmp.path(), "addons/none.pbo")
            .err()
            .expect("no such file");
        assert!(!why.contains("none.pbo"), "{why}");
    }

    /// A reader that the system fails.
    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(Error::new(ErrorKind::PermissionDenied, "broken disk"))
        }
    }

    impl Seek for Broken {
        fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
            Ok(0)
        }
    }

    const STORED: Stored = Stored {
        offset: 0,
        size: 8,
        original_size: 0,
        compressed: false,
        len: 8,
    };

    #[test]
    fn an_error_of_the_system_is_not_the_reason_of_a_model() {
        let outcome = read_model(&mut Watched::new(Broken), STORED);
        assert!(matches!(outcome, Outcome::Failed(why) if why.contains("broken disk")));
        // data that ends too soon is a matter of the model
        let short = std::io::Cursor::new(b"ODOL".to_vec());
        let outcome = read_model(&mut Watched::new(short), STORED);
        assert!(matches!(outcome, Outcome::Shape(Err(_))));
    }

    /// Past the limit of points, a part is measured by the corners of its box.
    #[test]
    fn past_the_limit_of_points_a_part_gives_an_upper_bound() {
        let shape = |proxies: &str, visual: &str| -> Model {
            let shape = serde_json::from_str(&format!(
                r#"{{"format":"Mlod","visual":[{visual}],"collision":[],"center":null,"hides":[],
                    "land_contact":false,"roadway_heights":[],"memory_points":[],"proxies":[{proxies}],
                    "animations":[],"properties":[]}}"#,
            ))
            .unwrap();
            Model {
                path: "a.p3d".into(),
                source: "vanilla".into(),
                shape: Ok(shape),
                tags: Vec::new(),
            }
        };
        // a turn of 45 degrees about y
        let proxy = r#"{"model":"b","transform":[[0.70710677,0,0.70710677,0],[0,1,0,0],
            [-0.70710677,0,0.70710677,0]],"hides":[]}"#;
        let segment =
            r#"{"hides":[],"bounds":{"min":[0,0,0],"max":[1,0,1]},"hull":[[0,0,0],[1,0,1]]}"#;
        let models = BTreeMap::from([
            ("a.p3d".to_string(), shape(proxy, "")),
            ("b.p3d".to_string(), shape("", segment)),
        ]);
        let slots = BTreeSet::new();
        for (points, width) in [(MAX_POINT_WORK, 0.0), (0, 0.707_106_77)] {
            let mut wholes = Wholes::new(&models, &slots);
            wholes.points = points;
            let mut entry = bare(&models["a.p3d"], &mut Texts(MAX_TEXT_BYTES));
            wholes.fill(&mut entry, None);
            let found = entry.whole.measurement.visual.unwrap();
            assert!((found.min[2] + width).abs() < 0.001, "{found:?}");
        }
    }

    #[test]
    fn a_class_past_the_limit_of_look_ups_has_a_reason() {
        let shape: ModelShape = serde_json::from_str(
            r#"{"format":"Mlod","visual":[],"collision":[],"center":null,"hides":[{"name":"a","source":"hide",
                "source_address":0,"min_phase":0,"max_phase":1,"min_value":0,"max_value":1,"hide_value":0.5}],
                "land_contact":false,"roadway_heights":[],"memory_points":[],"proxies":[],"animations":[],
                "properties":[]}"#,
        )
        .unwrap();
        let models = BTreeMap::from([(
            "a.p3d".to_string(),
            Model {
                path: "a.p3d".into(),
                source: "vanilla".into(),
                shape: Ok(shape),
                tags: Vec::new(),
            },
        )]);
        let layer = ConfigLayer::new("merged", "test");
        let mut view = ClassView::new(&layer);
        let mut measurer = Measurer {
            lookups: 3,
            ..Measurer::new(&models)
        };
        assert!(measurer.of(&mut view, "cfgvehicles/a", "a.p3d").1.is_ok());
        let why = measurer.of(&mut view, "cfgvehicles/b", "a.p3d").1;
        assert_eq!(why.err().as_deref(), Some("too many animations to look up"));
    }

    /// The names of a model are not looked at for each class past the limit of look-ups.
    #[test]
    fn past_the_limit_of_look_ups_no_name_is_looked_at() {
        let name = "n".repeat(MAX_TEXT + 1);
        let shape: ModelShape = serde_json::from_str(&format!(
            r#"{{"format":"Mlod","visual":[],"collision":[],"center":null,"hides":[{{"name":"{name}",
                "source":"user","source_address":0,"min_phase":0,"max_phase":1,"min_value":0,"max_value":1,
                "hide_value":0.5}}],"land_contact":false,"roadway_heights":[],"memory_points":[],"proxies":[],
                "animations":[],"properties":[]}}"#,
        ))
        .unwrap();
        let models = BTreeMap::from([(
            "a.p3d".to_string(),
            Model {
                path: "a.p3d".into(),
                source: "vanilla".into(),
                shape: Ok(shape),
                tags: Vec::new(),
            },
        )]);
        let layer = ConfigLayer::new("merged", "test");
        let mut view = ClassView::new(&layer);
        let mut measurer = Measurer {
            lookups: 0,
            ..Measurer::new(&models)
        };
        let why = measurer.of(&mut view, "cfgvehicles/a", "a.p3d").1;
        assert_eq!(why.err().as_deref(), Some("too many animations to look up"));
    }

    /// The hidden hides and the whole object are found once for each model and start state, not once for each
    /// class.
    #[test]
    fn classes_with_one_start_state_share_what_it_gives() {
        let shape: ModelShape = serde_json::from_str(
            r#"{"format":"Mlod","visual":[],"collision":[],"center":null,"hides":[{"name":"a","source":"two words",
                "source_address":0,"min_phase":0,"max_phase":1,"min_value":0,"max_value":1,"hide_value":0.5}],
                "land_contact":false,"roadway_heights":[],"memory_points":[],"proxies":[],"animations":[],
                "properties":[]}"#,
        )
        .unwrap();
        let models = BTreeMap::from([(
            "a.p3d".to_string(),
            Model {
                path: "a.p3d".into(),
                source: "vanilla".into(),
                shape: Ok(shape),
                tags: Vec::new(),
            },
        )]);
        let layer = ConfigLayer::new("merged", "test");
        let mut view = ClassView::new(&layer);
        let mut measurer = Measurer::new(&models);
        // enough for one state only
        measurer.work = 2;
        let first = measurer.of(&mut view, "cfgvehicles/a", "a.p3d").1.unwrap();
        let second = measurer.of(&mut view, "cfgvehicles/b", "a.p3d").1.unwrap();
        assert!(Rc::ptr_eq(&first, &second));
        let slots = BTreeSet::new();
        let mut wholes = Wholes::new(&models, &slots);
        let mut entry = bare(&models["a.p3d"], &mut Texts(MAX_TEXT_BYTES));
        wholes.fill(&mut entry, Some(&*first));
        let kept = Rc::clone(&wholes.fitted[&first.id]);
        wholes.fill(&mut entry, Some(&*second));
        assert!(Rc::ptr_eq(&kept, &wholes.fitted[&first.id]));
    }
}
