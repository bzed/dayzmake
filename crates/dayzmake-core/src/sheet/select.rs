//! Which models a sheet has.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;
use std::sync::atomic::AtomicBool;

use regex::RegexBuilder;

use super::pool;
use crate::building::{BuildingFilter, BuildingShape, Meshes, building_shape};
use crate::error::printable;
use crate::index::catalogue::{CatalogueEntry, model_key};
use crate::index::config_query::ClassView;
use crate::index::find::MAX_REGEX_BYTES;
use crate::index::load::Loaded;
use crate::render::{Assets, LookupAssets};

/// A building with a longer side of its smallest rectangle is none for [`Selection::Buildings`]: it is a
/// structure of a map, such as a dam. The limit is that of Náves.
const MAX_SIDE_M: f64 = 150.0;

/// Which models [`select`] takes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Selection {
    /// The buildings.
    ///
    /// A model of the game is a candidate when the filter accepts its path ([`BuildingFilter::accepts`]). A model
    /// of a mod is one when the filter accepts its path, at the path of a game model or at a new path below the
    /// roots. It is also one when its name fits ([`BuildingFilter::accepts_name`]) and a placeable class that
    /// inherits from `House` uses it.
    ///
    /// A candidate is selected when [`building_shape`] gives a shape and no side of its rectangle is longer than
    /// 150 m. A candidate that cannot be read is selected too, so that its record says why.
    Buildings(BuildingFilter),
    /// All models.
    All,
    /// Exactly these models, buildings or not. A name is a class, a model path or a regular expression on the
    /// model path, tried in this order, without regard to case.
    Names(Vec<String>),
}

/// How [`select`] works.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SelectOptions {
    /// Most threads that read the candidates of [`Selection::Buildings`]; 0 counts as 1, and more than 64 as 64.
    pub threads: usize,
}

impl Default for SelectOptions {
    /// 4 threads, or the number of processors when that is smaller.
    fn default() -> Self {
        Self {
            threads: pool::default_threads(),
        }
    }
}

impl SelectOptions {
    /// Reads the candidates with at most `threads` threads.
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }
}

/// The paths of the models that `selection` takes, each once, sorted by path without regard to case. A path has no
/// separator at its start.
///
/// [`Selection::Buildings`] reads the meshes of each candidate. The result is the same for each number of threads.
///
/// # Errors
///
/// A name of [`Selection::Names`] is no class and no model path, and no model path matches it as a regular
/// expression, or it does not compile as one. The system refuses a thread.
pub fn select(
    loaded: &Loaded,
    selection: &Selection,
    options: &SelectOptions,
) -> Result<Vec<String>, Error> {
    // by key, so that the order and the number of a model do not depend on the case
    let mut models = BTreeMap::new();
    match selection {
        Selection::All => models = existing(loaded),
        Selection::Buildings(filter) => models = buildings(loaded, filter, options.threads)?,
        Selection::Names(names) => {
            let all = existing(loaded);
            for name in names {
                for model in named(loaded, &all, name)? {
                    let model = relative(&model);
                    models.entry(model_key(&model)).or_insert(model);
                }
            }
        }
    }
    Ok(models.into_values().collect())
}

/// `model` without a separator at its start, as the config of a class can write it.
fn relative(model: &str) -> String {
    model.trim_start_matches(['\\', '/']).to_string()
}

/// The models that have a file, by their keys.
fn existing(loaded: &Loaded) -> BTreeMap<String, String> {
    loaded
        .catalogue
        .entries()
        .iter()
        .filter(|entry| !entry.model_source.is_empty())
        .map(|entry| (model_key(&entry.model), relative(&entry.model)))
        .collect()
}

/// The models that `name` names.
fn named(
    loaded: &Loaded,
    all: &BTreeMap<String, String>,
    name: &str,
) -> Result<Vec<String>, Error> {
    let shown = printable(name);
    // an empty regular expression matches every model
    if name.trim().is_empty() {
        return Err(error!("\"{shown}\" is no name of a model"));
    }
    let why = match loaded.catalogue.resolve(name) {
        Ok(entries) => return Ok(entries.iter().map(|entry| entry.model.clone()).collect()),
        Err(why) => why,
    };
    let regex = RegexBuilder::new(name)
        .case_insensitive(true)
        .size_limit(MAX_REGEX_BYTES)
        .dfa_size_limit(MAX_REGEX_BYTES)
        .build()
        .map_err(|error| {
            // the last line has the reason; those before show the place
            let text = error.to_string();
            let reason = text.lines().last().unwrap_or_default();
            error!(
                "\"{shown}\": {why}; it is no regular expression either: {}",
                printable(reason)
            )
        })?;
    let found: Vec<String> = all
        .values()
        .filter(|model| regex.is_match(model))
        .cloned()
        .collect();
    if found.is_empty() {
        return Err(error!(
            "\"{shown}\": {why}; it matches no model path as a regular expression"
        ));
    }
    Ok(found)
}

/// The models of the mods that a placeable class that inherits from `House` uses, by their keys.
fn houses(loaded: &Loaded, entries: &[CatalogueEntry]) -> BTreeSet<String> {
    let mut view = ClassView::new(&loaded.config);
    entries
        .iter()
        .filter(|entry| entry.placeable && entry.model_source != "vanilla")
        .filter(|entry| {
            let class = entry.class.as_deref();
            class.is_some_and(|class| view.derives_from(class, "House"))
        })
        .map(|entry| model_key(&entry.model))
        .collect()
}

/// The rule of [`Selection::Buildings`] by the path and the classes of a model.
pub(super) struct Candidates<'a> {
    filter: &'a BuildingFilter,
    /// The keys of the models of the mods that a house class uses.
    houses: BTreeSet<String>,
}

impl<'a> Candidates<'a> {
    pub(super) fn new(loaded: &Loaded, filter: &'a BuildingFilter) -> Self {
        Self {
            filter,
            houses: houses(loaded, loaded.catalogue.entries()),
        }
    }

    /// Whether the model at `model` of the source `source` is a candidate.
    pub(super) fn contains(&self, model: &str, source: &str) -> bool {
        self.filter.accepts(model)
            || source != "vanilla"
                && self.houses.contains(&model_key(model))
                && BuildingFilter::accepts_name(model)
    }
}

/// Whether the shape is short enough for a building.
pub(super) fn is_short(shape: &BuildingShape) -> bool {
    2.0 * shape.rect.half.0.max(shape.rect.half.1) <= MAX_SIDE_M
}

fn buildings(
    loaded: &Loaded,
    filter: &BuildingFilter,
    threads: usize,
) -> Result<BTreeMap<String, String>, Error> {
    let candidates = Candidates::new(loaded, filter);
    let sources: BTreeMap<String, &str> = loaded
        .catalogue
        .entries()
        .iter()
        .map(|entry| (model_key(&entry.model), entry.model_source.as_str()))
        .collect();
    let jobs: Vec<(String, String)> = existing(loaded)
        .into_iter()
        .filter(|(key, model)| {
            let source = sources.get(key).copied().unwrap_or_default();
            candidates.contains(model, source)
        })
        .collect();
    let mut selected = Vec::with_capacity(jobs.len());
    pool::run(
        &jobs,
        threads,
        &AtomicBool::new(false),
        || LookupAssets::new(&loaded.files, loaded.roots.clone()),
        |assets, (_, model)| is_building(assets, model),
        // its record says why
        |_| true,
        &mut |building| {
            selected.push(building);
            Ok(())
        },
    )?;
    Ok(jobs
        .into_iter()
        .zip(selected)
        .filter_map(|(job, building)| building.then_some(job))
        .collect())
}

/// Whether the model is a building; also true when it cannot be read, so that the record says why.
fn is_building(assets: &mut LookupAssets<'_>, model: &str) -> bool {
    let Some(Ok(bytes)) = assets.read(model) else {
        return true;
    };
    let shape = Meshes::read(&bytes)
        .and_then(|meshes| meshes.map_or(Ok(None), |meshes| building_shape(&meshes)));
    match shape {
        Ok(shape) => shape.is_some_and(|shape| is_short(&shape)),
        Err(_) => true,
    }
}
