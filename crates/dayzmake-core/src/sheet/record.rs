//! The record of one model.

use std::collections::BTreeMap;
use std::io::Error;
use std::sync::atomic::AtomicBool;

use super::pictures::{self, Picture, PictureOptions};
use super::pool;
use super::select::{Candidates, is_short};
use crate::building::{
    BuildingFilter, BuildingShape, CorrectionState, Corrections, Field, Kind, KindOptions, Meshes,
    building_shape, fingerprint, kind_with,
};
use crate::error::printable;
use crate::index::catalogue::{CatalogueEntry, Whole, model_key};
use crate::index::load::Loaded;
use crate::measure::{Anchor, Measurement, ModelShape, Placement, placement_height};
use crate::plan::{Plan, PlanOptions, marks_of};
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

/// The building shape of a model and its kind, with the correction of the model in
/// [`SheetOptions::corrections`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Building {
    /// The values without a correction.
    pub computed: Computed,
    /// The outline, the foundation, the floor and the doors. A current correction can give the entrances.
    pub shape: BuildingShape,
    /// The category, the style and the storeys, from the path, the shape, the property `map` of the model and the
    /// correction.
    pub kind: Kind,
    /// Whether the model has a correction, and whether it fits this version of the model.
    pub correction: CorrectionState,
    /// The values that the correction gives, in the order of [`Field`].
    pub corrected: Vec<Field>,
    /// The correction leaves the model out. The record is there all the same, and [`ModelRecord::is_building`]
    /// does not change: a caller lists such a model apart.
    pub excluded: bool,
}

/// The building shape and kind that the finder and the rules give, without a correction.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Computed {
    /// What [`building_shape`] finds.
    pub shape: BuildingShape,
    /// What [`kind`](crate::building::kind) says about it.
    pub kind: Kind,
}

impl Computed {
    /// The computed values of this shape and kind.
    #[must_use]
    pub fn new(shape: BuildingShape, kind: Kind) -> Self {
        Self { shape, kind }
    }
}

impl Building {
    /// A building of this shape and kind, without a correction.
    #[must_use]
    pub fn new(shape: BuildingShape, kind: Kind) -> Self {
        Self {
            computed: Computed::new(shape.clone(), kind),
            shape,
            kind,
            correction: CorrectionState::None,
            corrected: Vec::new(),
            excluded: false,
        }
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
    /// no building, whatever the path says. It has the corrected and the computed values.
    pub building: Option<Building>,
    /// The model is one of the buildings: a candidate of
    /// [`Selection::Buildings`](super::Selection::Buildings) with the filter of [`SheetOptions::buildings`], with a
    /// [`ModelRecord::building`] that is not longer than 150 m.
    pub is_building: bool,
    /// The floor plan; [`None`] without a Geometry LOD, or with a problem. Its doors and openings are those of the
    /// corrected shape.
    pub plan: Option<Plan>,
    /// Why parts of the record are missing. The texts name paths in the game only.
    pub problems: Vec<String>,
    /// The pictures of the model, in the order of [`PictureOptions::shots`]. Empty without
    /// [`SheetOptions::pictures`], with a problem, and with [`PictureOptions::draw`] off when no valid pictures
    /// are stored.
    pub pictures: Vec<Picture>,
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
            pictures: Vec::new(),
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
    /// Draws pictures of each model, or takes the stored ones; [`None`] for records without pictures.
    pub pictures: Option<PictureOptions>,
    /// The corrections of the building models; [`None`] for the computed values only.
    pub corrections: Option<Corrections>,
}

impl Default for SheetOptions {
    /// 4 threads, or the number of processors when that is smaller, the default plan, the default filter, no
    /// pictures and the shipped corrections ([`Corrections::shipped`]).
    fn default() -> Self {
        Self {
            threads: pool::default_threads(),
            buildings: BuildingFilter::default(),
            plan: PlanOptions::default(),
            pictures: None,
            // a test of the crate reads the shipped file, so there is no error to lose
            corrections: Corrections::shipped().ok(),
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

    /// Gives each record the pictures of its model: see [`PictureOptions`].
    #[must_use]
    pub fn with_pictures(mut self, pictures: PictureOptions) -> Self {
        self.pictures = Some(pictures);
        self
    }

    /// Corrects the buildings by these corrections, or not at all.
    #[must_use]
    pub fn with_corrections(mut self, corrections: Option<Corrections>) -> Self {
        self.corrections = corrections;
        self
    }

    /// Draws the floor plans with these options.
    #[must_use]
    pub fn with_plan(mut self, plan: PlanOptions) -> Self {
        self.plan = plan;
        self
    }
}

/// What a thread gives for one model: the record, its warnings and an error that ends the run.
type Done = (ModelRecord, Vec<Warning>, Result<(), Error>);

/// Makes the record of each model of `models`, which are paths as [`select`](super::select) gives them, and gives
/// it to `each`.
///
/// `each` runs on the thread of the caller, in the order of `models`. Not more than twice
/// [`SheetOptions::threads`] records are ahead of it. A model that cannot be read has a record that says why in
/// [`ModelRecord::problems`], and each problem is also a warning (`sheet-model`). The warning can name the files of
/// the machine; the problem does not.
///
/// With [`SheetOptions::pictures`], each record also has the pictures of its model, and the warnings of their
/// drawing go to `warnings`, also for stored pictures.
///
/// # Errors
///
/// Returns the first error of `each`, an error when the system refuses a thread, an error for picture options that
/// [`RenderOptions::check`](crate::render::RenderOptions::check) refuses, and an error when the folder of the
/// pictures cannot be written. A thread that fails for a model gives that model a problem; it does not end the
/// run.
pub fn sheet(
    loaded: &Loaded,
    models: &[String],
    options: &SheetOptions,
    each: &mut dyn FnMut(ModelRecord) -> Result<(), Error>,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let pictures = options.pictures.as_ref();
    if let Some(pictures) = pictures {
        pictures.prepare()?;
    }
    let textured = pictures
        .map(|_| first_placeable(loaded))
        .unwrap_or_default();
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
            let drawn = pictures.map_or(Ok(()), |options| {
                let class = textured.get(&model_key(&record.model)).copied();
                let (made, whole) =
                    pictures::guarded(&mut record, &mut raised, |record, warnings| {
                        pictures::make(loaded, record, class, options, assets, warnings)
                    });
                if !whole {
                    *assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
                }
                made
            });
            with_classes(model, (record, raised.into_warnings(), drawn))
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
            with_classes(model, (record, raised.into_warnings(), Ok(())))
        },
        &mut |(record, raised, drawn)| {
            for warning in raised {
                warnings.warn(warning);
            }
            drawn?;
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

/// The first placeable class of each model that has one, by the key of the model. Its textures are those of the
/// pictures.
fn first_placeable(loaded: &Loaded) -> BTreeMap<String, &CatalogueEntry> {
    let mut first = BTreeMap::new();
    for entry in loaded.catalogue.entries() {
        if entry.class.is_some() && entry.placeable {
            first.entry(model_key(&entry.model)).or_insert(entry);
        }
    }
    first
}

/// Adds a problem to the record and raises its warning. `detail` is what only the warning says.
pub(super) fn problem(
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
            if let Err(why) = draw(&mut record, &bytes, options) {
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
fn draw(record: &mut ModelRecord, bytes: &[u8], options: &SheetOptions) -> Result<(), Error> {
    let Some(meshes) = Meshes::read(bytes)? else {
        return Ok(());
    };
    let building = building_shape(&meshes)?.map(|shape| {
        let mut known = KindOptions::default();
        let map = record.shape.as_ref().map(|model| model.property("map"));
        if let Some(map) = map.filter(|map| !map.is_empty()) {
            known = known.with_map(map.to_string());
        }
        let corrections = options.corrections.as_ref();
        corrected(&record.model, &meshes, shape, known, corrections)
    });
    let shape = building.as_ref().map(|building| &building.shape);
    let marks = shape.map_or_else(Vec::new, |shape| marks_of(shape, options.plan.cut));
    let rect = shape.map(|shape| &shape.rect);
    record.plan = Some(Plan::new(&meshes, rect, &marks, &options.plan)?);
    record.building = building;
    Ok(())
}

/// The building of the model at `model` with these meshes: the computed values, and over them those of its
/// correction. Entrances and storeys count only for the version of the model that they were made for.
fn corrected(
    model: &str,
    meshes: &Meshes,
    shape: BuildingShape,
    mut known: KindOptions,
    corrections: Option<&Corrections>,
) -> Building {
    let computed = kind_with(model, &shape, &known, None, None);
    let mut building = Building::new(shape, computed);
    let Some(correction) = corrections.and_then(|all| all.get(model)) else {
        return building;
    };
    let current = correction.is_made_for(fingerprint(meshes));
    building.correction = if current {
        CorrectionState::Current
    } else {
        CorrectionState::Outdated
    };
    let storeys = correction.storeys.filter(|_| current);
    let entrances = correction.entrances.as_ref().filter(|_| current);
    if let Some(entrances) = entrances {
        building.shape.enterable = !entrances.is_empty();
        building.shape.entrances.clone_from(entrances);
    }
    if let Some(storeys) = storeys {
        known = known.with_storeys(storeys);
    }
    building.kind = kind_with(
        model,
        &building.shape,
        &known,
        correction.category,
        correction.style,
    );
    building.excluded = correction.exclude;
    building.corrected = [
        (Field::Category, correction.category.is_some()),
        (Field::Style, correction.style.is_some()),
        (Field::Storeys, storeys.is_some()),
        (Field::Entrances, entrances.is_some()),
        (Field::Exclusion, correction.exclude),
    ]
    .into_iter()
    .filter_map(|(field, given)| given.then_some(field))
    .collect();
    building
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
