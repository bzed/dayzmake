//! The catalogue of the models and config classes of a game and of its mods.
//!
//! The work has two steps.
//!
//! 1. [`ShapeIndex::build`] reads every `.p3d` entry of one source and keeps the
//!    [`ModelShape`] of each. [`super::cache::cached`] stores this index for each source and rebuilds it only when
//!    a PBO of that source changes. [`super::files::pbo_files`] lists the input files for the cache.
//! 2. [`Catalogue::new`] joins the indexes of all selected sources with the merged config and the stringtables.
//!    This step depends on the selection of mods, so it is not cached. It measures each model once for each start
//!    state, not once for each class.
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
//! The source of an entry with a class is the source that defines the class first. The source of an entry without a
//! class is the source of the model file.
//!
//! # Limits
//!
//! All input is untrusted. A model file of more than 256 MiB is not read. A name, a model path, a display name and
//! a description have at most 4096 bytes. A class has at most 1024 animation sources. The different start states of
//! all models together have a work limit; a class past it has a reason in place of a measurement.
//! [`Catalogue::with_parts`] follows proxies to a depth of 4 and counts at most 1000 proxies for one entry.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Error, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use super::cache::{Cacheable, InputStamp};
use super::config::{ConfigLayer, PropValue, display_path};
use super::config_query::ClassView;
use super::files::{
    FileEntry, FileLookup, MODEL_NAMES, inner_name, lookup_key, walk, with_extension,
};
use super::stringtable::{Stringtable, resolve};
use crate::error::{ErrorExt, printable};
use crate::measure::{Bounds, Measurement, ModelShape, measure};
use crate::odol::hides_at;
use crate::pbo::{IndexEntry, decompress_entry, read_index, safe_relative_path};
use crate::warning::WarningSink;

/// Version of the shape index layout. Bump it on every change of the model or of what a shape holds; the cache
/// treats other values as stale.
pub const SHAPES_FORMAT: u32 = 1;

/// Models that one worker takes at a time.
const BATCH: usize = 40;
/// Threads of [`ShapeOptions::default`].
const DEFAULT_THREADS: usize = 4;
/// Most bytes of one model file, stored or decompressed.
const MAX_MODEL_BYTES: u64 = 1 << 28;
/// Most bytes of a text that an entry keeps.
const MAX_TEXT: usize = 4096;
/// Most animation sources of one class that [`start_values`] reads.
const MAX_ANIMATION_SOURCES: usize = 1024;
/// Most hide and part entries that all measurements of start states visit together.
const MAX_MEASURE_WORK: usize = 1 << 26;
/// Deepest proxy that [`Catalogue::with_parts`] follows.
const MAX_PROXY_DEPTH: usize = 4;
/// Most proxies that [`Catalogue::with_parts`] looks at for one entry.
const MAX_PROXIES: usize = 1000;
/// Most suggestions of a failed [`Catalogue::resolve`].
const MAX_SUGGESTIONS: usize = 5;

/// The limits of [`ShapeIndex::build`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShapeOptions {
    /// Most threads that read models; 0 counts as 1.
    pub threads: usize,
    /// Most `.p3d` entries that are read; 0 is no limit. The entries past the limit give a warning
    /// (`api-models-capped`). The index does not record this limit, so give each limit its own cache key.
    pub max_models: usize,
}

impl ShapeOptions {
    /// Options with at most `threads` threads and at most `max_models` models (0: no limit).
    #[must_use]
    pub fn new(threads: usize, max_models: usize) -> Self {
        Self {
            threads,
            max_models,
        }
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
}

impl Cacheable for ShapeIndex {
    /// The layout and the builder of a shape index are this crate's, so this crate's version decides;
    /// `_tool_version` is the caller's and has no say.
    fn is_current(&self, want: &[InputStamp], _tool_version: &str) -> bool {
        self.format == SHAPES_FORMAT
            && self.version == env!("CARGO_PKG_VERSION")
            && self.inputs == want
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
    /// Returns an error when the folder of `root` cannot be listed.
    pub fn build(
        root: &Path,
        source: &str,
        options: &ShapeOptions,
        warnings: &mut dyn WarningSink,
    ) -> Result<Self, Error> {
        let limit = match options.max_models {
            0 => usize::MAX,
            limit => limit,
        };
        let files = walk(
            root,
            source,
            &|name| with_extension(name, "p3d"),
            limit,
            &MODEL_NAMES,
            warnings,
        )?;
        let jobs = locate(root, &files);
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
            }
        }
        Ok(Self {
            format: SHAPES_FORMAT,
            version: env!("CARGO_PKG_VERSION").to_string(),
            source: source.to_string(),
            inputs: Vec::new(),
            models,
            not_models,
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
}

/// The position of each file, or why there is none. Each PBO header is read once.
fn locate(root: &Path, files: &[FileEntry]) -> Vec<Result<Stored, String>> {
    let mut by_pbo: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        by_pbo.entry(file.pbo.pbo.as_str()).or_default().push(at);
    }
    let mut jobs: Vec<Result<Stored, String>> = files
        .iter()
        .map(|_| Err("the entry is not in the PBO".to_string()))
        .collect();
    for (pbo, wanted) in by_pbo {
        let index = open_pbo(root, pbo)
            .and_then(|mut reader| read_index(&mut reader).prepend_error("the PBO does not read:"));
        let index = match index {
            Ok(index) => index,
            Err(why) => {
                for at in wanted {
                    if let Some(job) = jobs.get_mut(at) {
                        *job = Err(why.to_string());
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
    jobs
}

fn open_pbo(root: &Path, pbo: &str) -> Result<BufReader<File>, Error> {
    let relative = safe_relative_path(pbo)
        .ok_or_else(|| error!("unsafe path \"{}\" of the PBO", printable(pbo)))?;
    File::open(root.join(relative))
        .map(BufReader::new)
        .prepend_error("the PBO does not open:")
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
                    let mut open: Option<(&str, BufReader<File>)> = None;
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
    open: &mut Option<(&'a str, BufReader<File>)>,
) -> Outcome {
    let stored = match job {
        Ok(stored) => *stored,
        Err(why) => return Outcome::Shape(Err(why.clone())),
    };
    if open.as_ref().is_none_or(|(name, _)| *name != pbo) {
        match open_pbo(root, pbo) {
            Ok(reader) => *open = Some((pbo, reader)),
            Err(why) => return Outcome::Shape(Err(why.to_string())),
        }
    }
    let Some((_, reader)) = open.as_mut() else {
        return Outcome::Shape(Err("the PBO does not open".into()));
    };
    match model_bytes(reader, stored) {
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
fn model_bytes(reader: &mut BufReader<File>, stored: Stored) -> Result<Option<Vec<u8>>, Error> {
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
        reader.take(stored.size.min(4)).read_to_end(&mut data)?;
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
    reader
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
    /// False for a class with a `scope` of 0 or without one; a model without a class is placeable.
    pub placeable: bool,
    /// The values of the model properties `class` and `map` that are not empty.
    pub tags: Vec<String>,
    /// The animation sources of the start state that the hide animations of the model use and that are not 0,
    /// with lower-case names. Empty for a model without a class.
    pub start_values: BTreeMap<String, f32>,
    /// The measurement of the start state (of the whole model without a class), or why there is none.
    pub measurement: Result<Measurement, String>,
}

/// The model file that wins for one path.
struct Model {
    path: String,
    source: String,
    shape: Result<ModelShape, String>,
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

/// The number of a property value; a string counts when it is a number.
#[expect(
    clippy::cast_possible_truncation,
    reason = "config numbers are small; a value out of range becomes infinite, which is left out"
)]
fn number(value: &PropValue) -> Option<f32> {
    let number = match value {
        PropValue::Integer(value) => value.to_string().parse().ok()?,
        PropValue::Number(value) => *value as f32,
        PropValue::String(value) => value.trim().parse().ok()?,
        PropValue::Array(_) => return None,
    };
    number.is_finite().then_some(number)
}

/// The string of the property `name` of `class`, unless it is empty.
fn text(view: &mut ClassView<'_>, class: &str, name: &str) -> Option<String> {
    match view.property(class, name)? {
        PropValue::String(value) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// At most [`MAX_TEXT`] bytes of `text`.
fn bounded(text: &str) -> String {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_string()
}

/// The value of `initPhase` of each animation source in `AnimationSources` of `class` (own or inherited), by
/// lower-case name. A source without `initPhase` is not in the map: its value is 0. At most 1024 sources are read.
pub fn start_values(view: &mut ClassView<'_>, class: &str) -> BTreeMap<String, f32> {
    view.children(&format!("{class}/AnimationSources"))
        .into_iter()
        .take(MAX_ANIMATION_SOURCES)
        .filter_map(|source| {
            let value = number(&view.property(&source, "initPhase")?)?;
            let name = source.rsplit('/').next()?;
            Some((name.to_string(), value))
        })
        .collect()
}

/// The [`model_key`]s of the models of the `CfgNonAIVehicles` classes that have an `inventorySlot`: these proxies
/// are attachment slots, which are empty on a new object.
pub fn slot_proxies(view: &mut ClassView<'_>) -> BTreeSet<String> {
    view.children("CfgNonAIVehicles")
        .into_iter()
        .filter_map(|class| {
            let slot = match view.property(&class, "inventorySlot")? {
                PropValue::String(slot) => !slot.is_empty(),
                PropValue::Array(slots) => !slots.is_empty(),
                _ => false,
            };
            let model = text(view, &class, "model")?;
            slot.then(|| model_key(&model))
        })
        .collect()
}

/// The measurement of the whole model: no part is hidden.
fn whole(shape: &ModelShape) -> Measurement {
    if shape.hides.is_empty() {
        return measure(shape, &|_| 0.0);
    }
    let mut all = shape.clone();
    all.hides.clear();
    measure(&all, &|_| 0.0)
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

/// The measurements of the classes, one for each pair of model and start state.
struct Measurer<'a> {
    models: &'a BTreeMap<String, Model>,
    /// The lower-case sources of the hides of a model.
    sources: BTreeMap<&'a str, BTreeSet<String>>,
    measured: BTreeMap<StateKey<'a>, Measurement>,
    /// What is left of [`MAX_MEASURE_WORK`].
    work: usize,
}

impl Measurer<'_> {
    /// The start state that matters for the model `key`, and the measurement for it.
    fn of(
        &mut self,
        view: &mut ClassView<'_>,
        class: &str,
        key: &str,
    ) -> (BTreeMap<String, f32>, Result<Measurement, String>) {
        let Some((key, model)) = self.models.get_key_value(key) else {
            return (BTreeMap::new(), Err("model not found".to_string()));
        };
        let shape = match &model.shape {
            Ok(shape) => shape,
            Err(why) => return (BTreeMap::new(), Err(why.clone())),
        };
        let mut start = BTreeMap::new();
        if !shape.hides.is_empty() {
            let sources = self.sources.entry(key.as_str()).or_insert_with(|| {
                shape
                    .hides
                    .iter()
                    .map(|hide| hide.source.to_ascii_lowercase())
                    .collect()
            });
            start = start_values(view, class);
            start.retain(|name, value| *value != 0.0 && sources.contains(name));
        }
        let state: Vec<(String, u32)> = start
            .iter()
            .map(|(name, value)| (name.clone(), value.to_bits()))
            .collect();
        if let Some(measurement) = self.measured.get(&(key.as_str(), state.clone())) {
            return (start, Ok(*measurement));
        }
        let cost = shape
            .visual
            .iter()
            .chain(&shape.collision)
            .fold(shape.hides.len().saturating_add(1), |cost, part| {
                cost.saturating_add(part.hides.len()).saturating_add(1)
            });
        let Some(left) = self.work.checked_sub(cost) else {
            return (
                start,
                Err("too many different start states of models with many parts".to_string()),
            );
        };
        self.work = left;
        let measurement = measure(shape, &|source| {
            start
                .get(&source.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.0)
        });
        self.measured.insert((key.as_str(), state), measurement);
        (start, Ok(measurement))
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
        for index in shapes {
            for entry in index.models {
                if lookup.get(&entry.file.path) == Some(&entry.file) {
                    models
                        .entry(lookup_key(&entry.file.path))
                        .or_insert_with(|| Model {
                            path: entry.file.path,
                            source: entry.file.pbo.source,
                            shape: entry.shape,
                        });
                }
            }
        }
        let mut entries = class_entries(lookup, &models, config, table, language);
        let used: BTreeSet<String> = entries
            .iter()
            .filter(|entry| entry.placeable)
            .map(|entry| model_key(&entry.model))
            .collect();
        entries.extend(
            models
                .iter()
                .filter(|(key, _)| !used.contains(*key))
                .map(|(_, model)| CatalogueEntry {
                    class: None,
                    display_name: String::new(),
                    description: String::new(),
                    model: model.path.clone(),
                    source: model.source.clone(),
                    placeable: true,
                    tags: model.shape.as_ref().map(tags).unwrap_or_default(),
                    start_values: BTreeMap::new(),
                    measurement: model.shape.as_ref().map(whole).map_err(Clone::clone),
                }),
        );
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
        }
    }

    /// All entries, in the order that the module documentation gives.
    #[must_use]
    pub fn entries(&self) -> &[CatalogueEntry] {
        &self.entries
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

    /// The size with the fixed parts: the visual box of `entry` united with the visual boxes of its fixed
    /// proxies, and of their proxies.
    ///
    /// A proxy whose [`model_key`] is in `slots` is an attachment slot and is left out (see [`slot_proxies`]).
    /// For a class, a proxy that the start state hides is left out too; the proxies of a proxy use the start state 0.
    /// The transform of a proxy places the coordinates of the author of the proxy model, so a point of the proxy
    /// is at `transform * (vertex + centre)`. The proxies of an MLOD model have no transform and are left out, and so
    /// is a proxy that contains itself. The walk has a depth of 4 and looks at 1000 proxies.
    ///
    /// The result is [`None`] when the entry has no visual box or no fixed proxy has a box.
    #[must_use]
    pub fn with_parts(&self, entry: &CatalogueEntry, slots: &BTreeSet<String>) -> Option<Bounds> {
        let own = entry.measurement.as_ref().ok()?.visual?;
        let shape = self.shape(&entry.model)?;
        // without a class nothing is hidden
        let hidden = match entry.class {
            Some(_) => hidden_hides(shape, &entry.start_values),
            None => Vec::new(),
        };
        let mut walk = Proxies {
            catalogue: self,
            slots,
            left: MAX_PROXIES,
            ancestors: vec![model_key(&entry.model)],
            measured: BTreeMap::new(),
            found: None,
        };
        walk.visit(shape, &hidden, &IDENTITY, 1);
        walk.found.map(|found| own.union(found))
    }
}

/// Whether each hide of `shape` hides at the values `start`.
fn hidden_hides(shape: &ModelShape, start: &BTreeMap<String, f32>) -> Vec<bool> {
    shape
        .hides
        .iter()
        .map(|hide| {
            let value = start
                .get(&hide.source.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.0);
            hides_at(
                value,
                (hide.min_value, hide.max_value),
                hide.source_address,
                hide.hide_value,
            )
        })
        .collect()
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

/// The matrix that applies `inner` and then `outer`, with `inner` applied to `v + centre`.
fn compose(outer: &Affine, inner: &Affine, centre: [f32; 3]) -> Affine {
    let origin = apply(outer, apply(inner, centre));
    let column = |at: usize| {
        let mut unit = [0.0; 3];
        if let Some(value) = unit.get_mut(at) {
            *value = 1.0;
        }
        let end = apply(outer, apply(inner, unit));
        let start = apply(outer, apply(inner, [0.0; 3]));
        [end[0] - start[0], end[1] - start[1], end[2] - start[2]]
    };
    let (x, y, z) = (column(0), column(1), column(2));
    [
        [x[0], y[0], z[0], origin[0]],
        [x[1], y[1], z[1], origin[1]],
        [x[2], y[2], z[2], origin[2]],
    ]
}

/// The box of the eight corners of `bounds` after `matrix`; [`None`] when a corner is not finite.
fn placed(matrix: &Affine, bounds: Bounds) -> Option<Bounds> {
    let [x0, y0, z0] = bounds.min;
    let [x1, y1, z1] = bounds.max;
    let mut found: Option<Bounds> = None;
    for x in [x0, x1] {
        for y in [y0, y1] {
            for z in [z0, z1] {
                let point = apply(matrix, [x, y, z]);
                if !point.iter().all(|value| value.is_finite()) {
                    return None;
                }
                let corner = Bounds::new(point, point);
                found = Some(found.map_or(corner, |found| found.union(corner)));
            }
        }
    }
    found
}

/// The box and the hidden hides of a proxy model at the start state 0.
type Child = Rc<(Option<Bounds>, Vec<bool>)>;

/// The walk over the proxies of one entry.
struct Proxies<'a> {
    catalogue: &'a Catalogue,
    slots: &'a BTreeSet<String>,
    /// What is left of [`MAX_PROXIES`].
    left: usize,
    /// The model keys of the models on the path to the current one.
    ancestors: Vec<String>,
    measured: BTreeMap<String, Child>,
    found: Option<Bounds>,
}

impl Proxies<'_> {
    /// Adds the boxes of the proxies of `shape`, which `place` puts into the space of the entry.
    fn visit(&mut self, shape: &ModelShape, hidden: &[bool], place: &Affine, depth: usize) {
        for proxy in &shape.proxies {
            let Some(left) = self.left.checked_sub(1) else {
                return;
            };
            self.left = left;
            let Some(transform) = proxy.transform else {
                continue;
            };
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
            let catalogue = self.catalogue;
            let Some(child) = catalogue.shape(&key) else {
                continue;
            };
            let measured = Rc::clone(self.measured.entry(key.clone()).or_insert_with(|| {
                Rc::new((
                    measure(child, &|_| 0.0).visual,
                    hidden_hides(child, &BTreeMap::new()),
                ))
            }));
            // an MLOD model holds the coordinates of the author
            let place = compose(place, &transform, child.center.unwrap_or_default());
            if let Some(bounds) = measured.0.and_then(|bounds| placed(&place, bounds)) {
                self.found = Some(self.found.map_or(bounds, |found| found.union(bounds)));
            }
            if depth < MAX_PROXY_DEPTH {
                self.ancestors.push(key);
                self.visit(child, &measured.1, &place, depth + 1);
                self.ancestors.pop();
            }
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

/// The entries of the classes of each top-level class that have a `model`.
fn class_entries(
    lookup: &FileLookup,
    models: &BTreeMap<String, Model>,
    config: &ConfigLayer,
    table: &Stringtable,
    language: &str,
) -> Vec<CatalogueEntry> {
    let mut view = ClassView::new(config);
    let mut measurer = Measurer {
        models,
        sources: BTreeMap::new(),
        measured: BTreeMap::new(),
        work: MAX_MEASURE_WORK,
    };
    let mut entries = Vec::new();
    for (class, node) in &config.nodes {
        let Some((root, name)) = class.split_once('/') else {
            continue;
        };
        if node.deleted || name.contains('/') || config.live(root).is_none() {
            continue;
        }
        let Some(written) = text(&mut view, class, "model").map(|model| bounded(&model)) else {
            continue;
        };
        let key = model_key(&written);
        let found = models.get(&key);
        let (start_values, measurement) = if found.is_none() && lookup.get(&key).is_some() {
            (
                BTreeMap::new(),
                Err("the file is not a model, or it is past the model limit".to_string()),
            )
        } else {
            measurer.of(&mut view, class, &key)
        };
        let placeable = view
            .property(class, "scope")
            .and_then(|value| number(&value))
            .is_some_and(|scope| scope != 0.0);
        let mut shown = |property: &str| {
            text(&mut view, class, property)
                .map(|value| bounded(resolve(table, &bounded(&value), language)))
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
        entries.push(CatalogueEntry {
            class: Some(bounded(&display_path(config, class))),
            display_name,
            description,
            model: found.map_or(written, |model| model.path.clone()),
            source,
            placeable,
            tags: found
                .and_then(|model| model.shape.as_ref().ok())
                .map(tags)
                .unwrap_or_default(),
            start_values,
            measurement,
        });
    }
    entries
}
