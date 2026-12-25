//! Which models a sheet has.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;

use regex::RegexBuilder;

use crate::building::{BuildingFilter, Meshes, building_shape};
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
    /// of a mod is one when the filter accepts its path, as for a model that replaces one of the game, or when its
    /// name fits ([`BuildingFilter::accepts_name`]) and a placeable class that inherits from `House` uses it.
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

/// The paths of the models that `selection` takes, each once, sorted by path without regard to case.
///
/// [`Selection::Buildings`] reads the meshes of each candidate.
///
/// # Errors
///
/// A name of [`Selection::Names`] is no class and no model path, and no model path matches it as a regular
/// expression.
pub fn select(loaded: &Loaded, selection: &Selection) -> Result<Vec<String>, Error> {
    // by key, so that the order and the number of a model do not depend on the case
    let mut models = BTreeMap::new();
    match selection {
        Selection::All => models = existing(loaded),
        Selection::Buildings(filter) => models = buildings(loaded, filter),
        Selection::Names(names) => {
            let all = existing(loaded);
            for name in names {
                for model in named(loaded, &all, name)? {
                    models.entry(model_key(&model)).or_insert(model);
                }
            }
        }
    }
    Ok(models.into_values().collect())
}

/// The models that have a file, by their keys.
fn existing(loaded: &Loaded) -> BTreeMap<String, String> {
    loaded
        .catalogue
        .entries()
        .iter()
        .filter(|entry| !entry.model_source.is_empty())
        .map(|entry| (model_key(&entry.model), entry.model.clone()))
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
        .build();
    let found: Vec<String> = regex
        .map(|regex| {
            let matching = all.values().filter(|model| regex.is_match(model));
            matching.cloned().collect()
        })
        // a text that is no regular expression is only a name
        .unwrap_or_default();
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

fn buildings(loaded: &Loaded, filter: &BuildingFilter) -> BTreeMap<String, String> {
    let houses = houses(loaded, loaded.catalogue.entries());
    let sources: BTreeMap<String, &str> = loaded
        .catalogue
        .entries()
        .iter()
        .map(|entry| (model_key(&entry.model), entry.model_source.as_str()))
        .collect();
    let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
    let mut models = existing(loaded);
    models.retain(|key, model| {
        let of_mod = sources.get(key).is_some_and(|source| *source != "vanilla");
        let candidate = filter.accepts(model)
            || of_mod && houses.contains(key) && BuildingFilter::accepts_name(model);
        candidate && is_building(&mut assets, model)
    });
    models
}

/// Whether the model is a building; also true when it cannot be read, so that the record says why.
fn is_building(assets: &mut LookupAssets<'_>, model: &str) -> bool {
    let Some(Ok(bytes)) = assets.read(model) else {
        return true;
    };
    let shape = Meshes::read(&bytes)
        .and_then(|meshes| meshes.map_or(Ok(None), |meshes| building_shape(&meshes)));
    match shape {
        Ok(shape) => {
            shape.is_some_and(|shape| 2.0 * shape.rect.half.0.max(shape.rect.half.1) <= MAX_SIDE_M)
        }
        Err(_) => true,
    }
}
