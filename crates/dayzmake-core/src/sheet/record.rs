//! The record of one model.

use std::collections::BTreeMap;
use std::io::Error;
use std::sync::atomic::AtomicBool;

use super::pool;
use super::select::{Candidates, is_short};
use crate::building::{BuildingFilter, BuildingShape, Kind, KindOptions, Meshes, kind};
use crate::error::printable;
use crate::index::catalogue::{Whole, model_key};
use crate::index::load::Loaded;
use crate::measure::{Anchor, Measurement, ModelShape, Placement, placement_height};
use crate::plan::{Plan, PlanOptions};
use crate::render::{Assets, LookupAssets};
use crate::warning::{Warning, WarningSink, Warnings};

/// A class that uses a model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClassUse {
    /// The class path with the names as written, for example `CfgVehicles/Land_Wall_Gate_Wood1`.
    pub class: String,
    /// The source that defines the class first: `vanilla` or the name of a mod.
    pub source: String,
    /// False for a class with a `scope` of 0 or without one.
    pub placeable: bool,
    /// The game turns the model of this class by 180 degrees, as
    /// [`CatalogueEntry::reversed`](crate::index::catalogue::CatalogueEntry::reversed). The record stays in the
    /// axes of the file.
    pub reversed: bool,
    /// The name of the class in the game; empty without one.
    pub display_name: String,
    /// The short description of the class; empty without one.
    pub description: String,
    /// The start state of the class hides all parts, as
    /// [`CatalogueEntry::all_parts_hidden`](crate::index::catalogue::CatalogueEntry::all_parts_hidden).
    pub all_parts_hidden: bool,
}

impl ClassUse {
    /// The use of a model by `class` of `source`: not placeable, not turned and without texts.
    #[must_use]
    pub fn new(class: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            source: source.into(),
            placeable: false,
            reversed: false,
            display_name: String::new(),
            description: String::new(),
            all_parts_hidden: false,
        }
    }

    /// Sets [`ClassUse::placeable`].
    #[must_use]
    pub fn with_placeable(mut self, placeable: bool) -> Self {
        self.placeable = placeable;
        self
    }

    /// Sets [`ClassUse::reversed`].
    #[must_use]
    pub fn with_reversed(mut self, reversed: bool) -> Self {
        self.reversed = reversed;
        self
    }

    /// Sets [`ClassUse::display_name`] and [`ClassUse::description`].
    #[must_use]
    pub fn with_texts(
        mut self,
        display_name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        self.display_name = display_name.into();
        self.description = description.into();
        self
    }

    /// Sets [`ClassUse::all_parts_hidden`].
    #[must_use]
    pub fn with_all_parts_hidden(mut self, all_parts_hidden: bool) -> Self {
        self.all_parts_hidden = all_parts_hidden;
        self
    }
}

/// The building shape of a model and its kind.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Building {
    /// The outline, the foundation, the floor and the doors.
    pub shape: BuildingShape,
    /// The category, the style and the storeys, from the path, the shape and the property `map` of the model.
    pub kind: Kind,
}

impl Building {
    /// A building of this shape and kind.
    #[must_use]
    pub fn new(shape: BuildingShape, kind: Kind) -> Self {
        Self { shape, kind }
    }
}

/// A height to place a model at, as [`placement_height`] gives it for the whole object at scale 1.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Place {
    /// How the object gets into the world.
    pub method: Placement,
    /// Which point of the model stands on the ground.
    pub anchor: Anchor,
    /// The y to write, minus the height of the ground.
    pub y: f32,
}

impl Place {
    /// The height `y` for this method and anchor.
    #[must_use]
    pub fn new(method: Placement, anchor: Anchor, y: f32) -> Self {
        Self { method, anchor, y }
    }
}

/// The proxies of one model that a model has.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProxyUse {
    /// The [`model_key`] of the proxy model.
    pub model: String,
    /// How many proxies of it the model has.
    pub count: usize,
    /// An attachment slot, which is empty on a new object.
    pub slot: bool,
    /// A seat of a vehicle, which is empty too.
    pub seat: bool,
}

impl ProxyUse {
    /// `count` proxies of `model`, which is an attachment slot, a seat or neither.
    #[must_use]
    pub fn new(model: impl Into<String>, count: usize, slot: bool, seat: bool) -> Self {
        Self {
            model: model.into(),
            count,
            slot,
            seat,
        }
    }
}

/// What is known about one model, from [`sheet`].
///
/// The values are those of the whole model in the axes of its file. A value that the model does not give is
/// [`None`] or empty.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ModelRecord {
    /// The path of the model, `\`-separated.
    pub model: String,
    /// The source of the model file: `vanilla` or the name of a mod. It is empty when there is no file.
    pub source: String,
    /// The classes that use the model, ordered by the class path without regard to case. The first placeable one
    /// gives the model its textures in a picture.
    pub classes: Vec<ClassUse>,
    /// The shape: the format, the parts, the centre, the roadway heights, the memory points, the animations, the
    /// proxies and the properties.
    pub shape: Option<ModelShape>,
    /// The boxes of the mesh of the model, and its ground.
    pub measurement: Option<Measurement>,
    /// The boxes of the mesh with its fixed proxies, and the ground that follows.
    pub whole: Option<Whole>,
    /// The placement heights of [`ModelRecord::whole`]: by method, then by anchor. A combination without a height
    /// is not in the list.
    pub places: Vec<Place>,
    /// The proxies by model, sorted.
    pub proxies: Vec<ProxyUse>,
    /// The building shape and its kind; [`None`] when [`building_shape`](crate::building::building_shape) finds
    /// no building, whatever the path says.
    pub building: Option<Building>,
    /// The model is one of the buildings: a candidate of
    /// [`Selection::Buildings`](super::Selection::Buildings) with the filter of [`SheetOptions::buildings`], with a
    /// [`ModelRecord::building`] that is not longer than 150 m.
    pub is_building: bool,
    /// The floor plan; [`None`] without a Geometry LOD, or with a problem.
    pub plan: Option<Plan>,
    /// Why parts of the record are missing. The texts name paths in the game only.
    pub problems: Vec<String>,
}

impl ModelRecord {
    /// The record of the model at `model`, with nothing known.
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            source: String::new(),
            classes: Vec::new(),
            shape: None,
            measurement: None,
            whole: None,
            places: Vec::new(),
            proxies: Vec::new(),
            building: None,
            is_building: false,
            plan: None,
            problems: Vec::new(),
        }
    }
}

/// How [`sheet`] makes the records.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SheetOptions {
    /// Most threads that read models; 0 counts as 1, and more than 64 as 64.
    pub threads: usize,
    /// The filter of [`ModelRecord::is_building`].
    pub buildings: BuildingFilter,
    /// What the floor plans show.
    pub plan: PlanOptions,
}

impl Default for SheetOptions {
    /// 4 threads, or the number of processors when that is smaller, the default plan and the default filter.
    fn default() -> Self {
        Self {
            threads: pool::default_threads(),
            buildings: BuildingFilter::default(),
            plan: PlanOptions::default(),
        }
    }
}

impl SheetOptions {
    /// Reads models with at most `threads` threads.
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }

    /// Marks the buildings by this filter.
    #[must_use]
    pub fn with_buildings(mut self, buildings: BuildingFilter) -> Self {
        self.buildings = buildings;
        self
    }

    /// Draws the floor plans with these options.
    #[must_use]
    pub fn with_plan(mut self, plan: PlanOptions) -> Self {
        self.plan = plan;
        self
    }
}

/// What a thread gives for one model.
type Done = (ModelRecord, Vec<Warning>);

/// Makes the record of each model of `models`, which are paths as [`select`](super::select) gives them, and gives
/// it to `each`.
///
/// `each` runs on the thread of the caller, in the order of `models`. Not more than twice
/// [`SheetOptions::threads`] records are ahead of it. A model that cannot be read has a record that says why in
/// [`ModelRecord::problems`], and each problem is also a warning (`sheet-model`). The warning can name the files of
/// the machine; the problem does not.
///
/// # Errors
///
/// Returns the first error of `each`, and an error when the system refuses a thread. A thread that fails for a model
/// gives that model a problem; it does not end the run.
pub fn sheet(
    loaded: &Loaded,
    models: &[String],
    options: &SheetOptions,
    each: &mut dyn FnMut(ModelRecord) -> Result<(), Error>,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let classes = classes(loaded);
    let candidates = Candidates::new(loaded, &options.buildings);
    let with_classes = |model: &str, mut done: Done| {
        done.0.classes = classes.get(&model_key(model)).cloned().unwrap_or_default();
        done
    };
    pool::run(
        models,
        options.threads,
        &AtomicBool::new(false),
        || LookupAssets::new(&loaded.files, loaded.roots.clone()),
        |assets, model| {
            let mut raised = Warnings::new();
            raised.unlimited(); // the sink of the caller has the quota
            let mut record = record_of(loaded, model, options, assets, &mut raised);
            record.is_building = candidates.contains(&record.model, &record.source)
                && record.building.as_ref().is_some_and(|b| is_short(&b.shape));
            with_classes(model, (record, raised.into_warnings()))
        },
        |model| {
            let mut raised = Warnings::new();
            let mut record = ModelRecord::new(model.as_str());
            problem(
                &mut record,
                "the reader of the model stopped",
                None,
                &mut raised,
            );
            with_classes(model, (record, raised.into_warnings()))
        },
        &mut |(record, raised)| {
            for warning in raised {
                warnings.warn(warning);
            }
            each(record)
        },
    )
}

/// The classes that use each model, by the key of the model, in the order of the catalogue.
fn classes(loaded: &Loaded) -> BTreeMap<String, Vec<ClassUse>> {
    let mut classes: BTreeMap<String, Vec<ClassUse>> = BTreeMap::new();
    for entry in loaded.catalogue.entries() {
        if let Some(class) = &entry.class {
            let of_model = classes.entry(model_key(&entry.model)).or_default();
            let class = ClassUse::new(class, &entry.source)
                .with_placeable(entry.placeable)
                .with_reversed(entry.reversed)
                .with_texts(&entry.display_name, &entry.description)
                .with_all_parts_hidden(entry.all_parts_hidden);
            of_model.push(class);
        }
    }
    classes
}

/// Adds a problem to the record and raises its warning. `detail` is what only the warning says.
fn problem(
    record: &mut ModelRecord,
    text: &str,
    detail: Option<&str>,
    warnings: &mut dyn WarningSink,
) {
    let message = match detail {
        Some(detail) => format!("{}: {text}: {detail}", printable(&record.model)),
        None => format!("{}: {text}", printable(&record.model)),
    };
    warnings.warn(Warning::new(Some("sheet-model"), message));
    record.problems.push(text.to_string());
}

/// The record of one model, without its classes.
fn record_of(
    loaded: &Loaded,
    model: &str,
    options: &SheetOptions,
    assets: &mut LookupAssets<'_>,
    warnings: &mut dyn WarningSink,
) -> ModelRecord {
    let mut record = ModelRecord::new(model);
    let Some(entry) = loaded.catalogue.model(model) else {
        problem(&mut record, "model not found", None, warnings);
        return record;
    };
    record.model.clone_from(&entry.model);
    record.source = entry.model_source;
    match (entry.measurement, loaded.catalogue.shape(&record.model)) {
        (Ok(measurement), Some(shape)) => {
            record.places = places(shape, &entry.whole.measurement);
            record.proxies = proxies(loaded, shape);
            record.shape = Some(shape.clone());
            record.measurement = Some(measurement);
            record.whole = Some(entry.whole);
        }
        (measured, _) => {
            let why = measured.err().unwrap_or_else(|| "it has no shape".into());
            let text = format!("the model cannot be read: {why}");
            problem(&mut record, &text, None, warnings);
        }
    }
    match assets.read(&record.model) {
        Some(Ok(bytes)) => {
            if let Err(why) = draw(&mut record, &bytes, &options.plan) {
                let why = why.to_string();
                // the reason why the model does not read is there already
                if !record.problems.iter().any(|known| known.ends_with(&why)) {
                    let text = format!("no plan: {why}");
                    problem(&mut record, &text, None, warnings);
                }
            }
        }
        // the error of a file can name a folder of this machine
        Some(Err(why)) => {
            let why = why.to_string();
            problem(
                &mut record,
                "the model file cannot be read",
                Some(&why),
                warnings,
            );
        }
        None => problem(&mut record, "model not found", None, warnings),
    }
    record
}

/// The plan and the building of the model in `bytes`. The property `map` is that of the shape of the record.
fn draw(record: &mut ModelRecord, bytes: &[u8], options: &PlanOptions) -> Result<(), Error> {
    let Some(meshes) = Meshes::read(bytes)? else {
        return Ok(());
    };
    let (plan, shape) = Plan::of_building(&meshes, options)?;
    record.plan = Some(plan);
    record.building = shape.map(|shape| {
        let mut known = KindOptions::default();
        let map = record.shape.as_ref().map(|model| model.property("map"));
        if let Some(map) = map.filter(|map| !map.is_empty()) {
            known = known.with_map(map.to_string());
        }
        let kind = kind(&record.model, &shape, &known);
        Building::new(shape, kind)
    });
    Ok(())
}

/// The placement heights of the whole object at scale 1.
fn places(shape: &ModelShape, whole: &Measurement) -> Vec<Place> {
    let methods = [
        Placement::WorldFile,
        Placement::ClassName,
        Placement::ModelPath,
    ];
    let anchors = [Anchor::AuthorZero, Anchor::LowestPoint];
    methods
        .into_iter()
        .flat_map(|method| anchors.map(|anchor| (method, anchor)))
        .filter_map(|(method, anchor)| {
            let y = placement_height(shape, whole, method, anchor, 1.0)?;
            // -0.0 as 0.0
            Some(Place::new(method, anchor, y + 0.0))
        })
        .collect()
}

/// The proxies of `shape` by model.
fn proxies(loaded: &Loaded, shape: &ModelShape) -> Vec<ProxyUse> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for proxy in &shape.proxies {
        let count = counts.entry(model_key(&proxy.model)).or_default();
        *count = count.saturating_add(1);
    }
    let (slots, seats) = (loaded.catalogue.slots(), loaded.catalogue.seats());
    counts
        .into_iter()
        .map(|(model, count)| {
            let seat = seats.contains(&model);
            let slot = !seat && slots.contains(&model);
            ProxyUse::new(model, count, slot, seat)
        })
        .collect()
}
