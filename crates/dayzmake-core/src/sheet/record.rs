//! The record of one model.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::pictures::{self, Picture, PictureOptions};
use super::pool;
use super::select::{Candidates, is_short};
use crate::building::{
    Building, BuildingFilter, CorrectionOptions, Corrections, KindOptions, Meshes,
    apply_correction, building_shape, fingerprint,
};
use crate::error::printable;
use crate::index::catalogue::{CatalogueEntry, Whole, model_key};
use crate::index::headers::Located;
use crate::index::load::Loaded;
use crate::measure::{Anchor, Measurement, ModelShape, Placement, placement_height};
use crate::pbo::safe_relative_path;
use crate::plan::{Plan, PlanOptions, marks_of};
use crate::render::LookupAssets;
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
    ///
    /// The texts of one run are shared: classes that inherit one text hold one copy of it, so the copies of all
    /// records of a hostile mod cannot take more memory than its texts.
    pub display_name: Arc<str>,
    /// The short description of the class; empty without one. Its copies are shared as those of
    /// [`ClassUse::display_name`].
    pub description: Arc<str>,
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
            display_name: Arc::from(""),
            description: Arc::from(""),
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
        display_name: impl Into<Arc<str>>,
        description: impl Into<Arc<str>>,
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

/// What became of the pictures of a record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureState {
    /// The run had no [`SheetOptions::pictures`].
    #[default]
    NotAsked,
    /// [`ModelRecord::pictures`] has them.
    Drawn,
    /// [`PictureOptions::draw`] is off and no valid pictures are stored: a run that draws can give them.
    Waiting,
    /// The model cannot be drawn, or its file changed after it was indexed; [`ModelRecord::problems`] says why.
    Failed,
}

/// The floor plan of one storey of a model.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct StoreyPlan {
    /// The number of the storey: 1 for the lowest.
    pub number: usize,
    /// The height over the zero of the author at which the walls of this plan are cut: 1.2 m over the floor of the
    /// storey. See [`PlanOptions::storey_cuts`].
    pub cut: f64,
    /// The plan.
    pub plan: Plan,
}

impl StoreyPlan {
    /// The plan of storey `number`, with the walls cut at `cut`.
    #[must_use]
    pub fn new(number: usize, cut: f64, plan: Plan) -> Self {
        Self { number, cut, plan }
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
    /// [`ModelRecord::building`] that is not longer than 150 m. It stays true for a model that a correction
    /// excludes: see [`Building::excluded`].
    pub is_building: bool,
    /// The floor plan of the lowest storey; [`None`] without a Geometry LOD, or with a problem. Its doors and
    /// openings are those of the corrected shape. It is the plan of the first [`ModelRecord::storeys`] entry.
    pub plan: Option<Plan>,
    /// The plan of each storey, the lowest storey first: one for each storey of the model, each with its own cut.
    /// Empty without a Geometry LOD, or with a problem.
    pub storeys: Vec<StoreyPlan>,
    /// The model has no Geometry LOD, so it has no plan. Without a plan and with this false, a problem is the
    /// reason.
    pub no_collision_mesh: bool,
    /// Why parts of the record are missing. The texts name paths in the game only.
    pub problems: Vec<String>,
    /// The pictures of the model, in the order of [`PictureOptions::shots`]. Empty without
    /// [`SheetOptions::pictures`], with a problem, and with [`PictureOptions::draw`] off when no valid pictures
    /// are stored. Also empty when the model file changed after it was indexed: see [`sheet`].
    pub pictures: Vec<Picture>,
    /// Why [`ModelRecord::pictures`] is as it is.
    pub picture_state: PictureState,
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
            storeys: Vec::new(),
            no_collision_mesh: false,
            problems: Vec::new(),
            pictures: Vec::new(),
            picture_state: PictureState::NotAsked,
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
    /// What the floor plans show: the layers, and the cut of a model without a floor. A model with floors has one
    /// plan for each storey, and the cut of a plan is 1.2 m over the floor of its storey: see
    /// [`PlanOptions::storey_cuts`].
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
/// The shape, the measurements and the places of a record are those of the index. When the PBO of the model file
/// has another size or time than [`index::load`](crate::index::load::load) saw, the file is not the indexed one:
/// the record has a problem and no plan, building or pictures. Load again to get them. Other files can change too;
/// [`Inputs::unchanged`](crate::index::load::Inputs::unchanged) after the run tells it.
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
    let indexed = indexed(loaded);
    // one run of the drawings: the limits of work of the mods, and the proxies that its models share
    let run = pictures.map(|pictures| pictures::Run::new(loaded, pictures, &indexed));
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
            let (mut record, changed) =
                record_of(loaded, model, options, &indexed, assets, &mut raised);
            record.is_building = candidates.contains(&record.model, &record.source)
                && record.building.as_ref().is_some_and(|b| is_short(&b.shape));
            let drawn = match (&run, changed) {
                (Some(run), false) => {
                    let class = textured.get(&model_key(&record.model)).copied();
                    let (made, whole) =
                        pictures::guarded(&mut record, &mut raised, |record, warnings| {
                            run.make(record, class, assets, warnings)
                        });
                    if !whole {
                        *assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
                    }
                    made
                }
                _ => Ok(()),
            };
            if pictures.is_some() {
                if changed {
                    record.picture_state = PictureState::Failed;
                }
                set_picture_state(&mut record);
            }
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
            if pictures.is_some() {
                record.picture_state = PictureState::Failed;
            }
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

/// The state of the pictures of a record that was asked for them: the drawing sets [`PictureState::Failed`], all
/// else follows from the list of pictures.
fn set_picture_state(record: &mut ModelRecord) {
    if !record.pictures.is_empty() {
        record.picture_state = PictureState::Drawn;
    } else if record.picture_state != PictureState::Failed {
        record.picture_state = PictureState::Waiting;
    }
}

/// The classes that use each model, by the key of the model, in the order of [`class_order`].
///
/// The texts of the classes of one run are shared: a text that two classes have, also one that they inherit from
/// one class, is one `Arc` for the whole run. The clone of the classes of a record then copies no text.
fn classes(loaded: &Loaded) -> BTreeMap<String, Vec<ClassUse>> {
    let mut classes: BTreeMap<String, Vec<ClassUse>> = BTreeMap::new();
    let mut texts: BTreeSet<Arc<str>> = BTreeSet::new();
    let mut share = |text: &str| -> Arc<str> {
        if let Some(known) = texts.get(text) {
            return Arc::clone(known);
        }
        let text: Arc<str> = Arc::from(text);
        texts.insert(Arc::clone(&text));
        text
    };
    for entry in loaded.catalogue.entries() {
        if let Some(class) = &entry.class {
            let of_model = classes.entry(model_key(&entry.model)).or_default();
            let class = ClassUse::new(class, &entry.source)
                .with_placeable(entry.placeable)
                .with_reversed(entry.reversed)
                .with_texts(share(&entry.display_name), share(&entry.description))
                .with_all_parts_hidden(entry.all_parts_hidden);
            of_model.push(class);
        }
    }
    for of_model in classes.values_mut() {
        of_model.sort_by_cached_key(|class| class_order(&class.class));
    }
    classes
}

/// The order of the classes of a model: the class path without regard to case.
fn class_order(class: &str) -> (String, String) {
    (class.to_lowercase(), class.to_string())
}

/// The first placeable class of each model that has one, by the key of the model. Its textures are those of the
/// pictures.
fn first_placeable(loaded: &Loaded) -> BTreeMap<String, &CatalogueEntry> {
    let mut placeable: Vec<_> = loaded
        .catalogue
        .entries()
        .iter()
        .filter(|entry| entry.placeable)
        .filter_map(|entry| Some((class_order(entry.class.as_deref()?), entry)))
        .collect();
    placeable.sort_by(|a, b| a.0.cmp(&b.0));
    let mut first = BTreeMap::new();
    for (_, entry) in placeable {
        first.entry(model_key(&entry.model)).or_insert(entry);
    }
    first
}

/// The problem of a model whose file is not the one of the index.
const CHANGED: &str = "the model file changed after it was indexed";

/// Says that the file is not the one of the index, and removes what was read from the file.
pub(super) fn file_changed(record: &mut ModelRecord, warnings: &mut dyn WarningSink) {
    record.plan = None;
    record.storeys.clear();
    record.building = None;
    record.is_building = false;
    record.no_collision_mesh = false;
    record.pictures.clear();
    problem(record, CHANGED, None, warnings);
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

/// The size and the time of each PBO as [`index::load`](crate::index::load::load) saw it.
pub(super) type Indexed = BTreeMap<PathBuf, (u64, u128)>;

pub(super) fn indexed(loaded: &Loaded) -> Indexed {
    let stamps = loaded.inputs.stamps().into_iter();
    stamps.map(|s| (s.path, (s.size, s.mtime_ns))).collect()
}

/// Whether the PBO that a file was read from, at `at`, is the one that was indexed.
pub(super) fn is_indexed(
    loaded: &Loaded,
    indexed: &Indexed,
    source: &str,
    pbo: &str,
    at: Located,
) -> bool {
    let path = loaded
        .roots
        .get(source)
        .zip(safe_relative_path(pbo))
        .map(|(root, pbo)| root.join(pbo));
    path.and_then(|path| indexed.get(&path)) == Some(&(at.size, at.mtime_ns))
}

/// The record of one model, without its classes. The flag is true when the model file is not the indexed one.
fn record_of(
    loaded: &Loaded,
    model: &str,
    options: &SheetOptions,
    indexed: &Indexed,
    assets: &mut LookupAssets<'_>,
    warnings: &mut dyn WarningSink,
) -> (ModelRecord, bool) {
    let mut record = ModelRecord::new(model);
    let Some(entry) = loaded.catalogue.model(model) else {
        problem(&mut record, "model not found", None, warnings);
        return (record, false);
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
    let mut changed = false;
    match assets.read_located(&record.model) {
        Some((file, Ok((_, at))))
            if !is_indexed(loaded, indexed, &file.pbo.source, &file.pbo.pbo, at) =>
        {
            changed = true;
            file_changed(&mut record, warnings);
        }
        Some((_, Ok((bytes, _)))) => {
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
        Some((_, Err(failed))) => {
            let why = failed.why.to_string();
            problem(
                &mut record,
                "the model file cannot be read",
                Some(&why),
                warnings,
            );
        }
        None => problem(&mut record, "model not found", None, warnings),
    }
    (record, changed)
}

/// The plan and the building of the model in `bytes`. The property `map` is that of the shape of the record.
fn draw(record: &mut ModelRecord, bytes: &[u8], options: &SheetOptions) -> Result<(), Error> {
    let Some(meshes) = Meshes::read(bytes)? else {
        record.no_collision_mesh = true;
        return Ok(());
    };
    let building = building_shape(&meshes)?.map(|shape| {
        let mut known = KindOptions::default();
        let map = record.shape.as_ref().map(|model| model.property("map"));
        if let Some(map) = map.filter(|map| !map.is_empty()) {
            known = known.with_map(map.to_string());
        }
        let mut applied = CorrectionOptions::new(known);
        let corrections = options.corrections.as_ref();
        if let Some(correction) = corrections.and_then(|all| all.get(&record.model)) {
            applied = applied.with_correction(correction, fingerprint(&meshes));
        }
        apply_correction(&record.model, shape, &applied)
    });
    let shape = building.as_ref().map(|building| &building.shape);
    let rect = shape.map(|shape| &shape.rect);
    // one plan for each storey: the cut of a plan is 1.2 m over the floor of its storey
    for (at, cut) in options
        .plan
        .storey_cuts(&meshes, shape)
        .into_iter()
        .enumerate()
    {
        let marks = shape.map_or_else(Vec::new, |shape| marks_of(shape, cut));
        let drawn = Plan::new(&meshes, rect, &marks, &options.plan.clone().with_cut(cut))?;
        record
            .storeys
            .push(StoreyPlan::new(at.saturating_add(1), cut, drawn));
    }
    record.plan = record.storeys.first().map(|storey| storey.plan.clone());
    record.building = building;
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

#[cfg(test)]
mod tests {
    use super::{ModelRecord, file_changed};
    use crate::warning::Warnings;

    #[test]
    fn a_changed_file_has_no_word_about_its_collision_mesh() {
        let mut record = ModelRecord::new("dz\\s\\a.p3d");
        record.no_collision_mesh = true;
        file_changed(&mut record, &mut Warnings::new());
        assert!(!record.no_collision_mesh);
    }
}
