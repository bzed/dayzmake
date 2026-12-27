//! `dayzmake model`: the text and JSON of the size, the ground, the doors, the proxies and the placement of models,
//! and their pictures. All that is known about a model comes from `dayzmake-core`; this module only prints it.

use std::collections::BTreeMap;
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::model_info::{
    Door, DoorKind, Doors, Meters, ProxyPlace, Section, Sections, World, WorldDoor, doors_of,
    proxy_places, scenario,
};
use crate::api::ApiContext;
use crate::api::cache::pictures;
use crate::api::models::{Loaded, load_catalogue, source_names};
use dayzmake_core::building::Corrections;
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::image::ImageFormat;
use dayzmake_core::index::catalogue::{CatalogueEntry, model_key};
use dayzmake_core::index::find::{Query, find, parse_size};
use dayzmake_core::measure::{
    Anchor, Bounds, Ground, Measurement, ModelFormat, ModelShape, Placement, measure_whole,
    placement_height, read_model_file, reversed_point,
};
use dayzmake_core::render::{
    Assets, Drawing, LookupAssets, MAX_SIDE, MIN_SIDE, PictureKey, RenderOptions, SceneOptions,
    Theme, Turn, View, entry_scene_options, model_scene, render as draw,
};
use dayzmake_core::warning::{Warning, WarningSink};

/// The language of the in-game names and descriptions.
pub(super) const LANGUAGE: &str = "english";
/// A length below this is not shown: it rounds to 0.00.
const SHOWN: f32 = 0.005;
/// The version of the JSON output.
const SCHEMA: u32 = 1;
/// The label width of the text of `info`.
const INDENT: &str = "            ";

/// How to print an answer.
#[derive(Debug, Clone, Copy)]
pub struct Output {
    /// Most lines of a list, and most results of `find`.
    pub max: usize,
    /// JSON instead of text.
    pub json: bool,
    /// The sources and the left out proxies.
    pub verbose: bool,
    /// The answer is for the MCP server, which has `json` and no `-v`.
    pub mcp: bool,
}

/// The query of `find` as the user gives it.
#[derive(Debug, Clone, Default)]
pub struct FindArgs {
    /// The words.
    pub words: Vec<String>,
    /// The regular expression.
    pub regex: Option<String>,
    /// The smallest size, as `WxHxL`.
    pub min_size: Option<String>,
    /// The largest size, as `WxHxL`.
    pub max_size: Option<String>,
    /// The source.
    pub source: Option<String>,
    /// Also the entries that are not placeable.
    pub all: bool,
}

/// The options of `info` as the user gives them.
#[derive(Debug, Clone, Copy, Default)]
pub struct InfoArgs<'a> {
    /// The position of the object, as `x,y,z` in metres; [`None`] without `--at`.
    pub at: Option<&'a str>,
    /// The turn of the object in degrees, clockwise seen from above; 0 without it.
    pub yaw: Option<&'a str>,
    /// The sections of the answer, separated by `,`; all of them without it.
    pub only: Option<&'a str>,
}

/// The checked options of the answer of `info`.
#[derive(Debug, Clone)]
struct Request {
    /// The sections that the answer shows.
    sections: Sections,
    /// The position of the object and its yaw; [`None`] without `--at`.
    scenario: Option<(Meters, f64)>,
}

impl Request {
    /// The checked value of [`InfoArgs`].
    ///
    /// # Errors
    ///
    /// Returns the errors of [`scenario`] and of [`Sections::parse`].
    fn new(args: &InfoArgs<'_>) -> Result<Self, Error> {
        Ok(Self {
            sections: match args.only {
                Some(only) => Sections::parse(only)?,
                None => Sections::all(),
            },
            scenario: scenario(args.at, args.yaw)?,
        })
    }

    /// The world place of the values of a model whose centre and binarized centre are `centre` and
    /// `binarized`; both are in the axes of the answer, the signs of the game included; [`None`] without `--at`.
    ///
    /// A model that stores its centre counts from it, so the position of the object is the zero of the answer. An
    /// MLOD model stores no centre: its values are those of the author, and the game places the centre that
    /// `binarize.exe` computes there.
    fn world(&self, centre: Option<[f32; 3]>, binarized: Option<[f32; 3]>) -> Option<World> {
        let (at, yaw) = self.scenario?;
        let offset = match (centre, binarized) {
            (Some(_), _) | (None, None) => [0.0; 3],
            (None, Some([x, y, z])) => [0.0 - x, 0.0 - y, 0.0 - z],
        };
        Some(World {
            at,
            yaw,
            offset: Meters::from(offset.map(f64::from)),
        })
    }

    /// Whether the answer needs the bytes of the model file.
    fn reads_the_file(&self) -> bool {
        self.sections.shows(Section::Doors) || self.sections.shows(Section::ProxyPlacements)
    }
}

#[derive(Serialize, Clone, Copy)]
struct Xyz {
    x: f32,
    y: f32,
    z: f32,
}

impl From<[f32; 3]> for Xyz {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self { x, y, z }
    }
}

#[derive(Serialize)]
struct Box3 {
    min: Xyz,
    max: Xyz,
}

impl From<Bounds> for Box3 {
    fn from(bounds: Bounds) -> Self {
        Self {
            min: bounds.min.into(),
            max: bounds.max.into(),
        }
    }
}

#[derive(Serialize)]
struct GroundInfo {
    /// The zero of the author minus the lowest visible point of the whole object.
    offset: f32,
    /// The same for the mesh of the model without its parts; `null` without a mesh.
    mesh_offset: Option<f32>,
    /// A fixed part reaches lower than the mesh.
    #[serde(skip)]
    lower_part: bool,
    can_sink: bool,
    follows_slope: bool,
    /// The `placement` property of the model.
    placement_property: Option<String>,
}

#[derive(Serialize)]
struct Place {
    /// `world_file`, `class_name` and `model_path`.
    methods: Vec<&'static str>,
    /// `author_zero` or `lowest_point`.
    anchor: &'static str,
    /// The y to write, minus the height of the ground, at scale 1.
    y: f32,
}

#[derive(Serialize)]
struct Parts {
    size: Option<Xyz>,
    #[serde(rename = "box")]
    bounds: Option<Box3>,
    left_out: Vec<String>,
    cut: bool,
}

#[derive(Serialize)]
struct Point {
    name: String,
    /// The first point, as `points` has it first.
    x: f32,
    y: f32,
    z: f32,
    /// All points of the selection, in the order of the file.
    points: Vec<Xyz>,
    /// The place of each point of `points` in the world, in the same order; `null` without `--at`.
    world: Option<Vec<Meters>>,
    /// The number of points that `--max` left out.
    #[serde(skip)]
    more: usize,
}

#[derive(Serialize)]
struct Animation {
    name: String,
    source: String,
}

#[derive(Serialize)]
struct ProxyInfo {
    model: String,
    count: usize,
    /// An attachment slot; `null` when the config is not read.
    slot: Option<bool>,
    /// A seat of a vehicle, which is empty like a slot; `null` when the config is not read.
    seat: Option<bool>,
}

/// A property of a model.
#[derive(Serialize)]
struct Property {
    name: String,
    value: String,
}

/// The places of the proxies, and why they are not the whole answer.
#[derive(Serialize)]
struct ProxyPlaces {
    items: Vec<ProxyPlace>,
    /// Why the file has no places, or which LODs of it do not read; `null` when every place is there.
    note: Option<String>,
}

#[derive(Serialize)]
struct ClassUse {
    class: String,
    source: String,
    placeable: bool,
}

/// What `info` knows about one class or model.
#[derive(Serialize, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the answer, not states"
)]
struct Info {
    class: Option<String>,
    display_name: String,
    description: String,
    source: Option<String>,
    placeable: Option<bool>,
    model: String,
    model_source: Option<String>,
    format: Option<String>,
    error: Option<String>,
    size: Option<Xyz>,
    /// The size of the whole object, as `find` gives it; `None` for a loose file with proxies.
    whole_size: Option<Xyz>,
    collision: Option<Xyz>,
    #[serde(rename = "box")]
    bounds: Option<Box3>,
    collision_box: Option<Box3>,
    center: Option<Xyz>,
    /// The centre that `binarize.exe` computes for an MLOD model.
    binarized_center: Option<Xyz>,
    /// The centre that the file stores, in the axes of the file; `None` for a file that stores none.
    #[serde(skip)]
    file_center: Option<[f32; 3]>,
    parts_can_be_hidden: bool,
    /// The start state of the class hides all parts, so the sizes are those of all of them.
    all_parts_hidden: bool,
    /// The game turns the class by 180 degrees: x and z are the game's, not those of the file.
    reversed: bool,
    /// Where the object stands in the world, from `--at`; `null` without `--at`.
    world: Option<World>,
    ground: Option<GroundInfo>,
    placement: Vec<Place>,
    with_parts: Option<Parts>,
    roadway_heights: Vec<f32>,
    memory_points: Vec<Point>,
    animations: Vec<Animation>,
    doors: Option<Doors>,
    proxies: Vec<ProxyInfo>,
    proxy_placements: Option<ProxyPlaces>,
    classes: Vec<ClassUse>,
    properties: Vec<Property>,
    /// The number of list items that `--max` left out.
    truncated: usize,
    /// The number of items of each list before the cut.
    #[serde(skip)]
    totals: Totals,
    /// [`ModelShape::follows_slope`]; an MLOD model has it without a `ground`.
    follows_slope: bool,
}

#[derive(Default)]
struct Totals {
    roadway: usize,
    memory: usize,
    animations: usize,
    doors: usize,
    proxies: usize,
    proxy_placements: usize,
    classes: usize,
    properties: usize,
    left_out: usize,
}

#[derive(Serialize)]
struct InfoAnswer<'a> {
    schema: u32,
    entries: &'a [Info],
}

/// Cuts `list` to `max` items; returns how many it had and counts the ones left out.
fn cap<T>(list: &mut Vec<T>, max: usize, truncated: &mut usize) -> usize {
    let total = list.len();
    list.truncate(max);
    *truncated += total - list.len();
    total
}

fn format_name(format: ModelFormat) -> String {
    match format {
        ModelFormat::Odol(version) => format!("ODOL v{version}"),
        ModelFormat::Mlod => "MLOD".to_string(),
        _ => "unknown format".to_string(),
    }
}

/// `-0.0` as `0.0`.
fn unsigned(value: f32) -> f32 {
    value + 0.0
}

/// The placement heights at scale 1, one item for each distinct height of an anchor. Only equal values share
/// an item, so that the JSON output has every value unrounded.
fn placements(shape: &ModelShape, measurement: &Measurement) -> Vec<Place> {
    const METHODS: [(Placement, &str); 3] = [
        (Placement::WorldFile, "world_file"),
        (Placement::ClassName, "class_name"),
        (Placement::ModelPath, "model_path"),
    ];
    const ANCHORS: [(Anchor, &str); 2] = [
        (Anchor::AuthorZero, "author_zero"),
        (Anchor::LowestPoint, "lowest_point"),
    ];
    let mut places: Vec<Place> = Vec::new();
    for (method, method_name) in METHODS {
        for (anchor, anchor_name) in ANCHORS {
            let Some(y) = placement_height(shape, measurement, method, anchor, 1.0).map(unsigned)
            else {
                continue;
            };
            let same = places
                .iter_mut()
                .find(|place| place.anchor == anchor_name && place.y.to_bits() == y.to_bits());
            match same {
                Some(place) => place.methods.push(method_name),
                None => places.push(Place {
                    methods: vec![method_name],
                    anchor: anchor_name,
                    y,
                }),
            }
        }
    }
    places
}

/// The zero of the author minus the lowest visible point of `measurement`, and whether the model can sink.
fn offset(measurement: &Measurement) -> Option<(f32, bool)> {
    match measurement.ground? {
        Ground::Offset(offset) => Some((unsigned(offset), false)),
        Ground::CanSink { depth, .. } => Some((unsigned(depth), true)),
        _ => None,
    }
}

/// What the shape and its measurements say: `mesh` is that of the model, `whole` that of the model with its
/// fixed parts. `request` gives the world place of the values.
/// `mesh` and `whole` are in the axes of [`Info::reversed`]; the points of the shape are turned here.
fn describe(
    info: &mut Info,
    shape: &ModelShape,
    mesh: &Measurement,
    whole: &Measurement,
    request: &Request,
) {
    let turned = info.reversed;
    let at = |point| {
        if turned { reversed_point(point) } else { point }
    };
    info.format = Some(format_name(shape.format));
    info.size = mesh.visual.map(|bounds| bounds.size().into());
    info.collision = mesh.collision.map(|bounds| bounds.size().into());
    info.bounds = mesh.visual.map(Box3::from);
    info.collision_box = mesh.collision.map(Box3::from);
    info.center = shape.center.map(|center| at(center).into());
    info.file_center = shape.center;
    info.binarized_center = shape.binarized_center.map(|center| at(center).into());
    // the answer gives a turned class the sign of the game, so the centre that the position counts comes turned
    // as well
    info.world = request.world(shape.center, shape.binarized_center.map(at));
    info.follows_slope = shape.follows_slope();
    info.ground = offset(whole).map(|(value, can_sink)| GroundInfo {
        offset: value,
        mesh_offset: offset(mesh).map(|(value, _)| value),
        lower_part: matches!(
            (mesh.visual, whole.visual),
            (Some(own), Some(all)) if own.min[1] - all.min[1] > SHOWN
        ),
        can_sink,
        follows_slope: shape.follows_slope(),
        placement_property: shape.placement().map(str::to_string),
    });
    info.placement = placements(shape, whole);
    info.roadway_heights.clone_from(&shape.roadway_heights);
    info.memory_points = shape
        .memory_points
        .iter()
        .filter_map(|(name, points)| {
            let points: Vec<Xyz> = points.iter().map(|&point| at(point).into()).collect();
            // a selection without a point is not in the list of the shape
            let first = points.first().copied()?;
            let world = info.world.map(|world| {
                points
                    .iter()
                    .map(|point| {
                        Meters::from(world.place([point.x, point.y, point.z].map(f64::from)))
                    })
                    .collect()
            });
            Some(Point {
                name: name.clone(),
                x: first.x,
                y: first.y,
                z: first.z,
                points,
                world,
                more: 0,
            })
        })
        .collect();
    info.animations = shape
        .animations
        .iter()
        .map(|(name, source)| Animation {
            name: name.clone(),
            source: source.clone(),
        })
        .collect();
    info.properties = shape
        .properties
        .iter()
        .map(|(name, value)| Property {
            name: name.clone(),
            value: value.clone(),
        })
        .collect();
}

/// The proxies of `shape` by model. `kind` says whether a model is an attachment slot and whether it is a seat,
/// when the config is read.
fn proxies(shape: &ModelShape, kind: impl Fn(&str) -> Option<(bool, bool)>) -> Vec<ProxyInfo> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for proxy in &shape.proxies {
        *counts.entry(model_key(&proxy.model)).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(model, count)| {
            let kind = kind(&model);
            ProxyInfo {
                slot: kind.map(|(slot, _)| slot),
                seat: kind.map(|(_, seat)| seat),
                model,
                count,
            }
        })
        .collect()
}

/// Cuts the points of each memory point name to `max`, with their places in the world, and counts the ones that
/// it leaves out.
fn cap_points(points: &mut [Point], max: usize, truncated: &mut usize) {
    for point in points {
        let total = point.points.len();
        if total > max {
            *truncated += total - max;
            point.points.truncate(max);
            // the place of a point that is not in the answer is not either
            if let Some(world) = &mut point.world {
                world.truncate(max);
            }
        }
        point.more = total - point.points.len();
    }
}

/// Whether the answer holds the list of the proxies: `proxies` asks for all of them, `slots` and `seats` for
/// those alone.
fn takes_proxies(sections: &Sections) -> bool {
    sections.shows(Section::Proxies)
        || sections.shows(Section::Slots)
        || sections.shows(Section::Seats)
}

/// Keeps the proxies that `sections` asks for, before `--max` cuts the list: a slot or a seat that comes after a
/// proxy that the answer leaves out is then still there, and the number of the list and its cut count its items.
fn keep_proxies(info: &mut Info, sections: &Sections) {
    if sections.shows(Section::Proxies) {
        return;
    }
    let (slots, seats) = (
        sections.shows(Section::Slots),
        sections.shows(Section::Seats),
    );
    info.proxies
        .retain(|proxy| (slots && proxy.slot == Some(true)) || (seats && proxy.seat == Some(true)));
}

fn cap_lists(info: &mut Info, max: usize) {
    let mut truncated = 0;
    info.totals = Totals {
        roadway: cap(&mut info.roadway_heights, max, &mut truncated),
        memory: cap(&mut info.memory_points, max, &mut truncated),
        animations: cap(&mut info.animations, max, &mut truncated),
        doors: info
            .doors
            .as_mut()
            .map_or(0, |doors| cap(&mut doors.items, max, &mut truncated)),
        proxies: cap(&mut info.proxies, max, &mut truncated),
        proxy_placements: info
            .proxy_placements
            .as_mut()
            .map_or(0, |places| cap(&mut places.items, max, &mut truncated)),
        classes: cap(&mut info.classes, max, &mut truncated),
        properties: cap(&mut info.properties, max, &mut truncated),
        left_out: info
            .with_parts
            .as_mut()
            .map_or(0, |parts| cap(&mut parts.left_out, max, &mut truncated)),
    };
    cap_points(&mut info.memory_points, max, &mut truncated);
    info.truncated = truncated;
}

/// The bytes of the model file of `entry`, or why they are not there.
fn model_file(loaded: &Loaded, model: &str) -> Result<Vec<u8>, String> {
    match LookupAssets::new(&loaded.files, loaded.roots.clone()).read(model) {
        Some(Ok(bytes)) => Ok(bytes),
        Some(Err(why)) => Err(why.to_string()),
        None => Err("model not found".to_string()),
    }
}

/// Adds the doors and the places of the proxies that `request` asks for, from the bytes of the model file.
/// `corrections` are the shipped corrections of the buildings of the game; a loose file has none.
fn details(info: &mut Info, bytes: &[u8], corrections: Option<&Corrections>, request: &Request) {
    if request.sections.shows(Section::Doors) {
        let mut doors = doors_of(
            bytes,
            &info.model,
            corrections,
            info.file_center,
            info.reversed,
        );
        if let Some(world) = &info.world {
            for door in &mut doors.items {
                door.world = Some(place_door(door, world));
            }
        }
        info.doors = Some(doors);
    }
    if request.sections.shows(Section::ProxyPlacements) {
        info.proxy_placements = Some(match proxy_places(bytes) {
            Ok((items, note)) => ProxyPlaces { items, note },
            Err(why) => ProxyPlaces {
                items: Vec::new(),
                note: Some(why.to_string()),
            },
        });
    }
}

/// The notes of a model whose file cannot be read: no doors and no places of the proxies.
fn no_file(info: &mut Info, why: &str, request: &Request) {
    let why = printable(why);
    if request.sections.shows(Section::Doors) {
        info.doors = Some(Doors {
            notes: vec![format!("No doors:   the model file does not read: {why}")],
            enterable: false,
            zero: if info.file_center.is_some() {
                "centre"
            } else {
                "author"
            },
            axes: if info.reversed { "game" } else { "file" },
            items: Vec::new(),
        });
    }
    if request.sections.shows(Section::ProxyPlacements) {
        info.proxy_placements = Some(ProxyPlaces {
            items: Vec::new(),
            note: Some(format!("the model file does not read: {why}")),
        });
    }
}

/// The place of `door` in the world: its middle at the height of its sill, and its direction.
fn place_door(door: &Door, world: &World) -> WorldDoor {
    let at = world.place([door.x, door.sill, door.z]);
    let dir = world.turn([door.dir.x, 0.0, door.dir.z]);
    WorldDoor {
        at: at.into(),
        dir: dir.into(),
    }
}

/// The information of one catalogue entry.
fn of_entry(loaded: &Loaded, entry: &CatalogueEntry, request: &Request) -> Info {
    let mut info = Info {
        class: entry.class.clone(),
        display_name: entry.display_name.clone(),
        description: entry.description.clone(),
        source: Some(entry.source.clone()),
        placeable: entry.class.is_some().then_some(entry.placeable),
        model: entry.model.clone(),
        model_source: (!entry.model_source.is_empty()).then(|| entry.model_source.clone()),
        all_parts_hidden: entry.all_parts_hidden,
        reversed: entry.reversed,
        ..Info::default()
    };
    let shape = loaded.catalogue.shape(&entry.model);
    info.format = shape.map(|shape| format_name(shape.format));
    match (&entry.measurement, shape) {
        (Ok(measurement), Some(shape)) => {
            describe(
                &mut info,
                shape,
                measurement,
                &entry.whole.measurement,
                request,
            );
            if request.reads_the_file() {
                // the shipped corrections are a help, not a part of the answer: a fault in them must not stop it
                let corrections = Corrections::shipped().ok();
                // a model file that does not read has no doors and no places of the proxies
                match model_file(loaded, &entry.model) {
                    Ok(bytes) => details(&mut info, &bytes, corrections.as_ref(), request),
                    Err(why) => no_file(&mut info, &why, request),
                }
            }
            info.parts_can_be_hidden = entry.class.is_none() && !shape.hides.is_empty();
            info.proxies = proxies(shape, |model| {
                let seat = loaded.catalogue.seats().contains(model);
                Some((!seat && loaded.catalogue.slots().contains(model), seat))
            });
            info.whole_size = entry
                .whole
                .measurement
                .visual
                .map(|bounds| bounds.size().into());
            if !shape.proxies.is_empty() {
                let visual = entry.whole.measurement.visual;
                info.with_parts = Some(Parts {
                    size: visual.map(|bounds| bounds.size().into()),
                    bounds: visual.map(Box3::from),
                    left_out: entry.whole.left_out.clone(),
                    cut: entry.whole.cut,
                });
            }
        }
        (Err(why), _) => info.error = Some(why.clone()),
        (Ok(_), None) => info.error = Some("model not found".to_string()),
    }
    info
}

/// The information of a model file that is read directly.
fn of_file(path: &str, bytes: &[u8], shape: &ModelShape, request: &Request) -> Info {
    let mut info = Info {
        model: path.to_string(),
        ..Info::default()
    };
    let measurement = measure_whole(shape);
    // a loose file has no catalogue, so its parts are not measured
    describe(&mut info, shape, &measurement, &measurement, request);
    if request.reads_the_file() {
        // a loose file is no model of the game, whatever its name is
        details(&mut info, bytes, None, request);
    }
    if shape.proxies.is_empty() {
        info.whole_size = measurement.visual.map(|bounds| bounds.size().into());
    }
    info.parts_can_be_hidden = !shape.hides.is_empty();
    info.proxies = proxies(shape, |_| None);
    info
}

/// The classes that use the model of `entries`.
fn classes(entries: &[&CatalogueEntry]) -> Vec<ClassUse> {
    entries
        .iter()
        .filter_map(|entry| {
            Some(ClassUse {
                class: entry.class.clone()?,
                source: entry.source.clone(),
                placeable: entry.placeable,
            })
        })
        .collect()
}

/// True when `name` names the class of `entry`, not its model.
pub(super) fn names_class(name: &str, entry: &CatalogueEntry) -> bool {
    let name = name.trim();
    entry.class.as_deref().is_some_and(|class| {
        class.eq_ignore_ascii_case(name)
            || class
                .rsplit('/')
                .next()
                .is_some_and(|last| last.eq_ignore_ascii_case(name))
    })
}

/// The entries that `name` names, a class or a model path.
pub(super) fn resolve<'a>(
    loaded: &'a Loaded,
    name: &str,
) -> Result<Vec<&'a CatalogueEntry>, Error> {
    loaded.catalogue.resolve(name).map_err(|why| {
        error!("{why}; search with \"dayzmake model find <word>\" (MCP tool model_find)")
    })
}

fn lookup(loaded: &Loaded, name: &str, request: &Request) -> Result<Vec<Info>, Error> {
    let found = resolve(loaded, name)?;
    if found.iter().all(|entry| names_class(name, entry)) {
        return Ok(found
            .iter()
            .map(|entry| of_entry(loaded, entry, request))
            .collect());
    }
    // a model path: the whole model, with the classes that use it
    let first = found.first().ok_or_else(|| error!("nothing found"))?;
    let entry = loaded.catalogue.model(&first.model);
    let mut info = of_entry(loaded, entry.as_ref().unwrap_or(first), request);
    if entry.is_none() {
        // the model is not found, so what the first class says about it counts
        info.class = None;
        info.display_name.clear();
        info.description.clear();
        info.source = None;
        info.placeable = None;
        info.reversed = false;
    }
    info.classes = classes(&found);
    Ok(vec![info])
}

/// True if `name` is a `.p3d` file on disk, which is read directly.
pub(super) fn is_loose(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("p3d"))
        && Path::new(name).is_file()
}

/// `dayzmake model info`: the lines of the answer for a class, a model path or a loose `.p3d` file.
///
/// # Errors
///
/// Returns an error when the name is unknown, when a loose file does not read, when `--at`, `--yaw` or `--only`
/// is wrong and when the catalogue cannot be loaded.
pub fn info(
    ctx: &ApiContext,
    name: &str,
    args: &InfoArgs<'_>,
    output: Output,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let request = Request::new(args)?;
    let loose = is_loose(name);
    let mut header = Vec::new();
    let mut entries = if loose {
        let bytes =
            read_model_file(Path::new(name)).map_err(|why| error!("{}: {why}", printable(name)))?;
        let shape = ModelShape::read(&bytes).map_err(|why| error!("{}: {why}", printable(name)))?;
        vec![of_file(name, &bytes, &shape, &request)]
    } else {
        let loaded = load_catalogue(ctx, LANGUAGE, output.verbose, &mut header, warnings)?;
        lookup(&loaded, name, &request)?
    };
    for entry in &mut entries {
        keep_proxies(entry, &request.sections);
        cap_lists(entry, output.max);
    }
    if output.json {
        return json_entries(&entries, &request.sections);
    }
    let mut lines = if output.verbose { header } else { Vec::new() };
    for (at, entry) in entries.iter().enumerate() {
        if at > 0 {
            lines.push(String::new());
        }
        render_info(entry, &request.sections, output, &mut lines);
    }
    Ok(lines)
}

/// The statement about a class that the game turns.
fn turned_lines() -> [String; 2] {
    [
        "Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1); x and z are the \
         game's."
            .to_string(),
        format!("{INDENT}An object in the world file or placed by its model path has the axes of the model."),
    ]
}

/// The side of a picture without `--size`, in pixels.
const PICTURE_SIDE: u32 = 1024;

/// A picture of a model.
pub struct Picture {
    /// The PNG file.
    pub png: Vec<u8>,
    /// The file of the picture cache; [`None`] when the picture is not stored.
    pub cached: Option<PathBuf>,
    /// The width and the height in pixels.
    pub side: u32,
    /// What was read, one line for each source, as for `-v`.
    pub header: Vec<String>,
    /// The proxies of attachment slots, which are empty on a new object.
    empty_slots: usize,
    /// The picture has the axes of the game, turned against those of the file.
    reversed: bool,
}

impl Picture {
    /// The lines of the text answer: that the class is turned, as `model info` says it, and what the picture
    /// leaves out.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.reversed {
            lines.extend(turned_lines());
        }
        match self.empty_slots {
            0 => {}
            1 => lines.push("Not drawn: 1 attachment (empty slot)".to_string()),
            count => lines.push(format!("Not drawn: {count} attachments (empty slots)")),
        }
        lines
    }
}

/// The options of a picture as the user gives them.
#[derive(Debug, Clone, Copy, Default)]
pub struct PictureArgs<'a> {
    /// The view; all four without it.
    pub view: Option<&'a str>,
    /// The turn of the camera in degrees.
    pub turn: Option<&'a str>,
    /// The background, `light` or `dark`; light without it.
    pub background: Option<&'a str>,
    /// The width and height in pixels.
    pub size: Option<&'a str>,
}

/// The theme of `--background`; light without it.
pub(super) fn background_theme(background: Option<&str>) -> Result<Theme, Error> {
    match background {
        None | Some("light") => Ok(Theme::Light),
        Some("dark") => Ok(Theme::Dark),
        Some(other) => Err(error!(
            "the background must be light or dark, not \"{}\"",
            printable(other)
        )),
    }
}

/// The side of `--size` in pixels; [`PICTURE_SIDE`] without it.
pub(super) fn picture_side(size: Option<&str>) -> Result<u32, Error> {
    let Some(size) = size else {
        return Ok(PICTURE_SIDE);
    };
    size.parse()
        .ok()
        .filter(|side| (MIN_SIDE..=MAX_SIDE).contains(side))
        .ok_or_else(|| {
            error!(
                "the size must be {MIN_SIDE} to {MAX_SIDE} pixels, not \"{}\"",
                printable(size)
            )
        })
}

/// The checked options of a picture.
fn render_options(args: PictureArgs<'_>) -> Result<RenderOptions, Error> {
    let view = match args.view {
        None => None,
        Some("front") => Some(View::Front),
        Some("side") => Some(View::Side),
        Some("top") => Some(View::Top),
        Some("angled") => Some(View::Angled),
        Some(other) => {
            return Err(error!(
                "the view must be front, side, top or angled, not \"{}\"",
                printable(other)
            ));
        }
    };
    let turn = match args.turn {
        None => Turn::default(),
        Some(turn) => turn
            .parse()
            .ok()
            .and_then(|degrees| Turn::from_degrees(degrees).ok())
            .ok_or_else(|| {
                error!(
                    "the turn must be a number of degrees, not \"{}\"",
                    printable(turn)
                )
            })?,
    };
    let theme = background_theme(args.background)?;
    let pixels = picture_side(args.size)?;
    let options = RenderOptions::new(pixels, pixels, view)
        .with_turn(turn)
        .with_theme(theme);
    options.check()?;
    Ok(options)
}

/// The error for a `name` whose classes `found` do not show the same.
pub(super) fn several_classes(name: &str, found: &[&CatalogueEntry]) -> Error {
    let classes: Vec<String> = found
        .iter()
        .filter_map(|entry| entry.class.as_deref())
        .map(printable)
        .collect();
    error!(
        "{} names several classes; give one of {}",
        printable(name),
        classes.join(", ")
    )
}

/// The one object that `name` names: the path of its model and what the renderer is told about it.
///
/// A class is drawn as it is in a new object; a model path is drawn whole, as `info` measures it.
fn object(loaded: &Loaded, name: &str) -> Result<(Option<String>, SceneOptions), Error> {
    let found = resolve(loaded, name)?;
    let first = found.first().ok_or_else(|| error!("nothing found"))?;
    let by_class = found.iter().all(|entry| names_class(name, entry));
    let whole = if by_class {
        None
    } else {
        loaded.catalogue.model(&first.model)
    };
    let entry = whole.as_ref().unwrap_or(first);
    if let Err(why) = &entry.measurement {
        return Err(error!(
            "cannot draw {}: {}",
            printable(&entry.model),
            printable(why)
        ));
    }
    let options = entry_scene_options(&loaded.catalogue, &loaded.config, entry);
    // classes of one name in several roots give one picture only if they look the same
    let differs = by_class
        && found.iter().skip(1).any(|other| {
            let other = entry_scene_options(&loaded.catalogue, &loaded.config, other);
            format!("{other:?}") != format!("{options:?}")
        });
    if differs {
        return Err(several_classes(name, &found));
    }
    Ok((Some(entry.model.clone()), options))
}

/// `dayzmake model render`: the picture of a class, a model path or a loose `.p3d` file, from the picture
/// cache or drawn.
///
/// # Errors
///
/// Returns an error for a bad view, turn, background or size, an unknown name, a model that does not read and
/// when the catalogue cannot be loaded.
pub fn render(
    ctx: &ApiContext,
    name: &str,
    args: PictureArgs<'_>,
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Picture, Error> {
    let options = render_options(args)?;
    let loose = is_loose(name).then(|| Path::new(name));
    let mut header = Vec::new();
    let loaded = load_catalogue(ctx, LANGUAGE, verbose, &mut header, warnings)?;
    let mut inputs = loaded.inputs.clone();
    let (model, scene_options) = match loose {
        Some(path) => {
            let path = path
                .canonicalize()
                .map_err(|why| error!("{}: {why}", printable(name)))?;
            inputs.add(path)?;
            let mut options = SceneOptions::default();
            options.skip_proxies.clone_from(loaded.catalogue.slots());
            options.skip_seats.clone_from(loaded.catalogue.seats());
            (None, options)
        }
        None => object(&loaded, name)?,
    };
    let key = PictureKey::new(format!("{scene_options:?}"), options, inputs.stamps());
    let draw_picture = |warnings: &mut dyn WarningSink| {
        let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
        let bytes = match (&model, loose) {
            (Some(model), _) => assets
                .read(model)
                .unwrap_or_else(|| Err(error!("model not found"))),
            (None, Some(path)) => read_model_file(path),
            (None, None) => Err(error!("model not found")),
        };
        let shown = printable(model.as_deref().unwrap_or(name));
        let scene = bytes
            .and_then(|bytes| model_scene(&bytes, &mut assets, &scene_options, warnings))
            .map_err(|why| error!("cannot draw {shown}: {why}"))?;
        let picture = draw(&scene, &options)?;
        let mut png = Cursor::new(Vec::new());
        picture
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|why| error!("cannot encode the picture: {why}"))?;
        let mut drawing = Drawing::new(png.into_inner(), scene.empty_slots);
        // a file that changed while it was read can give a picture that the key does not stand for
        drawing.keep = inputs.unchanged();
        Ok(drawing)
    };
    let (cached, drawing) = match pictures() {
        Ok(cache) => {
            let (path, drawing) = cache.get_or_draw(&key, ctx.refresh, warnings, draw_picture)?;
            (path.is_file().then_some(path), drawing)
        }
        Err(why) => {
            warnings.warn(Warning::new(
                Some("api-cache"),
                format!("{why}; the picture is drawn without a cache"),
            ));
            (None, draw_picture(warnings)?)
        }
    };
    Ok(Picture {
        png: drawing.png,
        cached,
        side: options.width,
        header,
        empty_slots: drawing.empty_slots,
        reversed: scene_options.reversed,
    })
}

/// The JSON answer of `info`, without the fields of the sections that `--only` leaves out.
fn json_entries(entries: &[Info], sections: &Sections) -> Result<Vec<String>, Error> {
    let answer = InfoAnswer {
        schema: SCHEMA,
        entries,
    };
    let hidden = sections.hidden_fields();
    if hidden.is_empty() {
        return json(&answer);
    }
    let mut value =
        serde_json::to_value(&answer).map_err(|why| error!("cannot serialize: {why}"))?;
    let listed = value
        .get_mut("entries")
        .and_then(serde_json::Value::as_array_mut);
    for entry in listed.into_iter().flatten() {
        if let Some(fields) = entry.as_object_mut() {
            fields.retain(|name, _| !hidden.contains(name.as_str()));
        }
    }
    json(&value)
}

fn json<T: Serialize>(value: &T) -> Result<Vec<String>, Error> {
    Ok(vec![
        serde_json::to_string(value).map_err(|why| error!("cannot serialize: {why}"))?,
    ])
}

/// Two decimals, never `-0.00`.
fn number64(value: f64) -> String {
    let text = format!("{value:.2}");
    match text.as_str() {
        "-0.00" => "0.00".to_string(),
        _ => text,
    }
}

/// Two decimals, never `-0.00`.
fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    match text.as_str() {
        "-0.00" => "0.00".to_string(),
        _ => text,
    }
}

fn point([x, y, z]: [f32; 3]) -> String {
    format!("({}, {}, {})", number(x), number(y), number(z))
}

/// `y = ground + n` or `y = ground - n`.
fn above_ground(y: f32) -> String {
    let text = number(y);
    match text.strip_prefix('-') {
        Some(below) => format!("y = ground - {below}"),
        None => format!("y = ground + {text}"),
    }
}

fn method_text(methods: &[&str]) -> &'static str {
    match methods {
        ["world_file", "class_name"] => "world file or class name (SetPosition, spawner, .dze)",
        ["model_path"] => "model path (CreateStaticObjectUsingP3D, spawner, .dze)",
        ["world_file", "class_name", "model_path"] => {
            "world file, class name or model path (all methods)"
        }
        ["world_file"] => "world file",
        ["class_name"] => "class name (SetPosition, spawner, .dze)",
        _ => "several methods",
    }
}

/// The heights of `places` as the text shows them: heights of one anchor that show the same share an item.
fn shown(places: &[Place]) -> Vec<Place> {
    let mut merged: Vec<Place> = Vec::new();
    for place in places {
        let same = merged
            .iter_mut()
            .find(|have| have.anchor == place.anchor && number(have.y) == number(place.y));
        match same {
            Some(have) => have.methods.extend_from_slice(&place.methods),
            None => merged.push(Place {
                methods: place.methods.clone(),
                anchor: place.anchor,
                y: place.y,
            }),
        }
    }
    merged
}

/// The lines of the placement, grouped by the methods that share a rule.
fn render_placement(info: &Info, lines: &mut Vec<String>) {
    let places = shown(&info.placement);
    let mut groups: Vec<&[&str]> = Vec::new();
    for place in &places {
        if !groups.contains(&place.methods.as_slice()) {
            groups.push(&place.methods);
        }
    }
    for (at, methods) in groups.iter().enumerate() {
        let label = if at == 0 { "To place:   " } else { INDENT };
        lines.push(format!("{label}{}:", method_text(methods)));
        for place in places.iter().filter(|p| p.methods == *methods) {
            let anchor = if place.anchor == "author_zero" {
                "author's zero"
            } else {
                "lowest point"
            };
            lines.push(format!(
                "{INDENT}  {} puts the {anchor} on the ground",
                above_ground(place.y)
            ));
        }
    }
    if !info.placement.is_empty() && info.follows_slope {
        lines.push(format!(
            "{INDENT}The model follows the slope, so these heights are accurate to some centimetres."
        ));
    }
}

fn render_ground(info: &Info, lines: &mut Vec<String>) {
    let Some(ground) = &info.ground else {
        lines.push("Ground:     none".to_string());
        return;
    };
    let offset = ground.offset;
    lines.push(if offset > SHOWN {
        format!(
            "Ground:     author's zero is {} m above the lowest point",
            number(offset)
        )
    } else if offset < -SHOWN {
        format!(
            "Ground:     the lowest point is {} m above the author's zero",
            number(-offset)
        )
    } else {
        "Ground:     author's zero is at the lowest point".to_string()
    });
    if ground.lower_part {
        lines.push(format!("{INDENT}a part reaches lower than the mesh"));
    }
    let slope = ground.follows_slope.then(|| {
        format!(
            "follows the slope (placement = {})",
            printable(ground.placement_property.as_deref().unwrap_or_default())
        )
    });
    // a depth that is shown as 0.00 is not named
    if ground.can_sink && offset > SHOWN {
        let slope = slope.map(|slope| format!("; {slope}")).unwrap_or_default();
        lines.push(format!(
            "{INDENT}can sink up to {} m{slope}",
            number(offset)
        ));
    } else if let Some(slope) = slope {
        lines.push(format!("{INDENT}{slope}"));
    }
}

/// `W 4.10      H 2.36      L 0.32 m`, with `axes` after each value.
fn sizes(size: &Xyz, axes: bool) -> String {
    let [x, y, z] = if axes {
        [" (x)", " (y)", " (z)"]
    } else {
        ["    ", "    ", ""]
    };
    format!(
        "W {}{x}  H {}{y}  L {}{z} m",
        number(size.x),
        number(size.y),
        number(size.z)
    )
}

fn render_with_parts(info: &Info, output: Output, lines: &mut Vec<String>) {
    let Some(parts) = &info.with_parts else {
        return;
    };
    let total = info.totals.left_out;
    let complete = total == 0 && !parts.cut;
    let differs = match (&parts.size, &info.size) {
        (Some(with), Some(own)) => [with.x - own.x, with.y - own.y, with.z - own.z]
            .iter()
            .any(|difference| difference.abs() > SHOWN),
        (Some(_), None) => true,
        _ => false,
    };
    if complete && !differs {
        return;
    }
    let option = if output.mcp { "json" } else { "-v" };
    let mut why = Vec::new();
    match total {
        0 => {}
        1 => why.push(format!("1 proxy model is not measured ({option} names it)")),
        n => why.push(format!(
            "{n} proxy models are not measured ({option} names them)"
        )),
    }
    if parts.cut {
        why.push("a limit cut the proxies".to_string());
    }
    let why = why.join(", ");
    lines.push(match parts.size.as_ref().filter(|_| differs) {
        Some(size) if complete => format!("With parts: {}", sizes(size, false)),
        Some(size) => format!("With parts: {} (not complete: {why})", sizes(size, false)),
        None => format!("With parts: not complete: {why}"),
    });
    if output.verbose {
        lines.extend(
            parts
                .left_out
                .iter()
                .map(|model| format!("{INDENT}left out: {}", printable(model))),
        );
    }
}

/// A list with its number, each item on its own line.
/// A list with its number, each item on its own line. `note` is a line about the values, under the title.
fn render_list(
    lines: &mut Vec<String>,
    title: &str,
    total: usize,
    note: Option<&str>,
    items: impl Iterator<Item = String>,
) {
    if total == 0 {
        return;
    }
    lines.push(format!("{title} ({total}):"));
    if let Some(note) = note {
        lines.push(format!("{INDENT}{note}"));
    }
    let before = lines.len();
    lines.extend(items.map(|item| format!("  {item}")));
    let shown = lines.len() - before;
    if shown < total {
        lines.push(format!("  ... {} more (raise --max)", total - shown));
    }
}

/// `(x, y, z)` in metres, two decimals.
fn place3([x, y, z]: [f64; 3]) -> String {
    format!("({}, {}, {})", number64(x), number64(y), number64(z))
}

/// One door: the kind, x, z, the direction, the width, the sill, the top of an inner door, its steps and its place
/// in the world.
fn door_line(door: &Door) -> String {
    let kind = match door.kind {
        DoorKind::Door => "door",
        DoorKind::Opening => "opening",
        DoorKind::InnerDoor => "inner-door",
    };
    // the leaf of an inner door has no outer side, so only the axis across it counts
    let direction = match door.kind {
        DoorKind::InnerDoor if door.dir.x.abs() >= door.dir.z.abs() => "across x".to_string(),
        DoorKind::InnerDoor => "across z".to_string(),
        _ => format!("dir ({}, {})", number64(door.dir.x), number64(door.dir.z)),
    };
    let top = door
        .top
        .map(|top| format!("  top {} m", number64(top)))
        .unwrap_or_default();
    let steps = if door.steps == Some(true) {
        "  steps"
    } else {
        ""
    };
    let place = door.world.map_or_else(String::new, |world| {
        format!("  at {}", place3([world.at.x, world.at.y, world.at.z]))
    });
    format!(
        "{kind}  x {}  z {}  {direction}  width {} m  sill {} m{top}{steps}{place}",
        number64(door.x),
        number64(door.z),
        number64(door.width),
        number64(door.sill)
    )
}

/// The doors and the openings of a building, or why there are none. A note about a correction is a line of its own.
fn render_doors(info: &Info, lines: &mut Vec<String>) {
    let Some(doors) = &info.doors else {
        return;
    };
    for note in &doors.notes {
        lines.push(note.clone());
    }
    let total = info.totals.doors;
    if total == 0 {
        return;
    }
    // the zero and the axes belong to the doors, because they can differ from those of the other values
    let zero = if doors.zero == "centre" {
        "the centre"
    } else {
        "the author's zero"
    };
    let axes = if doors.axes == "game" {
        "the axes of the game"
    } else {
        "the axes of the model file"
    };
    let floor = if doors.enterable {
        "a way in leads to a floor"
    } else {
        "no way in leads to a floor"
    };
    let note = format!(
        "positions in metres from {zero}, along {axes}; a direction points out of the building; {floor}"
    );
    render_list(
        lines,
        "Doors",
        total,
        Some(&note),
        doors.items.iter().map(door_line),
    );
}

/// The place and the directions of each proxy, as `model edit` takes them.
fn render_proxy_places(info: &Info, lines: &mut Vec<String>) {
    let Some(places) = &info.proxy_placements else {
        return;
    };
    // a model that reads still has a note when a LOD of it does not: the places of the others are there
    if places.items.is_empty() {
        if let Some(note) = &places.note {
            lines.push(format!("No proxy places: {}", printable(note)));
        }
        return;
    }
    render_list(
        lines,
        "Proxy places",
        info.totals.proxy_placements,
        Some(
            "positions and directions in the axes of the model file, as model edit --move-proxy and \
             --turn-proxy take them",
        ),
        places.items.iter().map(proxy_line),
    );
    if let Some(note) = &places.note {
        lines.push(format!("{INDENT}{}", printable(note)));
    }
}

/// One proxy: its selection, its place, its forward and up directions and the LODs that have it.
fn proxy_line(place: &ProxyPlace) -> String {
    let name = match &place.selection {
        Some(selection) => printable(selection),
        None => format!("{} (no selection)", printable(&place.model)),
    };
    let lods: Vec<String> = place
        .lods
        .iter()
        .map(|lod| format!("LOD {} ({})", lod.index, printable(&lod.name)))
        .collect();
    format!(
        "{name}  {}  forward {}  up {}  {}",
        place3([place.position.x, place.position.y, place.position.z]),
        place3([place.forward.x, place.forward.y, place.forward.z]),
        place3([place.up.x, place.up.y, place.up.z]),
        lods.join(", ")
    )
}

/// The lines of one memory point: each point, and its place in the world with `--at`.
fn point_line(selection: &Point) -> String {
    let shown = selection
        .points
        .iter()
        .enumerate()
        .map(|(at, value)| {
            let shown = point([value.x, value.y, value.z]);
            match selection.world.as_ref().and_then(|world| world.get(at)) {
                Some(world) => format!("{shown} at {}", place3([world.x, world.y, world.z])),
                None => shown,
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let more = if selection.more > 0 {
        format!(" ... {} more (raise --max)", selection.more)
    } else {
        String::new()
    };
    format!("{}  {shown}{more}", printable(&selection.name))
}

/// The Memory points list.
fn render_points(info: &Info, lines: &mut Vec<String>) {
    let note = info
        .world
        .map(|_| "a place after \"at\" is the value in the world, in the order of the points");
    render_list(
        lines,
        "Memory points",
        info.totals.memory,
        note,
        info.memory_points.iter().map(point_line),
    );
}

/// One proxy of the Proxies list: its model, how many times it is there, and what it is.
fn proxy_item(proxy: &ProxyInfo) -> String {
    let mut line = printable(&proxy.model);
    if proxy.count > 1 {
        line = format!("{line}  x{}", proxy.count);
    }
    if proxy.slot == Some(true) {
        line.push_str(" (attachment slot)");
    }
    if proxy.seat == Some(true) {
        line.push_str(" (seat)");
    }
    line
}

/// The Proxies list. The answer holds the proxies that `sections` asks for, and its number is the one before the
/// cut, so that `--max` says how many it left out.
fn render_proxies(info: &Info, sections: &Sections, lines: &mut Vec<String>) {
    if !takes_proxies(sections) {
        return;
    }
    render_list(
        lines,
        "Proxies",
        info.totals.proxies,
        None,
        info.proxies.iter().map(proxy_item),
    );
}

fn render_lists(info: &Info, sections: &Sections, lines: &mut Vec<String>) {
    if sections.shows(Section::RoadwayHeights) {
        render_list(
            lines,
            "Roadway heights",
            info.totals.roadway,
            None,
            info.roadway_heights
                .iter()
                .map(|height| format!("y = {} m", number(*height))),
        );
    }
    if sections.shows(Section::MemoryPoints) {
        render_points(info, lines);
    }
    if sections.shows(Section::Animations) {
        render_list(
            lines,
            "Animations",
            info.totals.animations,
            None,
            info.animations
                .iter()
                .map(|a| format!("{}  (source {})", printable(&a.name), printable(&a.source))),
        );
    }
    render_proxies(info, sections, lines);
    render_proxy_places(info, lines);
    if sections.shows(Section::Classes) {
        render_list(
            lines,
            "Classes",
            info.totals.classes,
            None,
            info.classes.iter().map(|class| {
                let hidden = if class.placeable {
                    ""
                } else {
                    ", not placeable"
                };
                format!(
                    "{} ({}{hidden})",
                    printable(&class.class),
                    printable(&class.source)
                )
            }),
        );
    }
    if sections.shows(Section::Properties) {
        render_list(
            lines,
            "Properties",
            info.totals.properties,
            None,
            info.properties.iter().map(|property| {
                format!(
                    "{}  {}",
                    printable(&property.name),
                    printable(&property.value)
                )
            }),
        );
    }
}

/// Where the object stands in the world, from `--at` and `--yaw`, and how a value becomes a place.
fn render_world(info: &Info, lines: &mut Vec<String>) {
    let Some(world) = &info.world else {
        return;
    };
    lines.push(format!(
        "World:      at {}, yaw {} degrees clockwise seen from above",
        place3([world.at.x, world.at.y, world.at.z]),
        number64(world.yaw)
    ));
    let offset = [world.offset.x, world.offset.y, world.offset.z];
    if offset.iter().all(|value| value.abs() <= f64::from(SHOWN)) {
        lines.push(format!(
            "{INDENT}a value v of this answer is at at + yaw(v)"
        ));
    } else {
        lines.push(format!(
            "{INDENT}a value v of this answer is at at + yaw(v + {}): an MLOD file stores",
            place3(offset)
        ));
        lines.push(format!(
            "{INDENT}no centre, so v counts from the centre that binarize.exe computes"
        ));
    }
}

fn render_info(info: &Info, sections: &Sections, output: Output, lines: &mut Vec<String>) {
    if let Some(class) = &info.class {
        let (root, name) = class.split_once('/').unwrap_or(("", class));
        let hidden = if info.placeable == Some(false) {
            ", not placeable: scope is 0 or missing"
        } else {
            ""
        };
        lines.push(format!(
            "Class:      {} ({}, {}{hidden})",
            printable(name),
            printable(root),
            printable(info.source.as_deref().unwrap_or_default()),
        ));
    }
    if !info.display_name.is_empty() {
        lines.push(format!("Name:       {}", printable(&info.display_name)));
    }
    let mut model = format!("Model:      {}", printable(&info.model));
    if let Some(format) = &info.format {
        model = format!("{model}   {format}");
    }
    // a model path or a loose file names no other source than the one of the model
    if let Some(source) = &info.model_source
        && info.source.as_ref() != Some(source)
    {
        model = format!("{model}   (file from {})", printable(source));
    }
    lines.push(model);
    if let Some(why) = &info.error {
        lines.push(format!("Size:       unreadable: {}", printable(why)));
        render_lists(info, sections, lines);
        return;
    }
    if info.reversed {
        lines.extend(turned_lines());
    }
    lines.push(match &info.size {
        Some(size) => format!("Size:       {}", sizes(size, true)),
        None => "Size:       none".to_string(),
    });
    lines.push(match &info.collision {
        Some(size) => format!("Collision:  {}", sizes(size, false)),
        None => "Collision:  none".to_string(),
    });
    if sections.shows(Section::Parts) {
        render_with_parts(info, output, lines);
        // `--max` can cut the list, so the number before the cut counts
        if info.class.is_none() && info.source.is_none() && info.totals.proxies > 0 {
            lines.push("With parts: not measured for a loose file".to_string());
        }
        if info.parts_can_be_hidden {
            lines.push("Parts:      some parts can be hidden".to_string());
        }
        if info.all_parts_hidden {
            lines.push(
                "Parts:      the start state hides all parts; this is the size of all of them"
                    .to_string(),
            );
        }
    }
    render_origin(info, lines);
    render_world(info, lines);
    if sections.shows(Section::Ground) {
        render_ground(info, lines);
    }
    if sections.shows(Section::Placement) {
        render_placement(info, lines);
    }
    if sections.shows(Section::Doors) {
        render_doors(info, lines);
    }
    render_lists(info, sections, lines);
}

fn render_origin(info: &Info, lines: &mut Vec<String>) {
    let origin = match &info.center {
        None => "author's coordinates (MLOD stores no centre)".to_string(),
        Some(c) if [c.x, c.y, c.z].iter().all(|value| value.abs() <= SHOWN) => {
            "not centred, the origin is the author's zero".to_string()
        }
        // the engine adds this centre to the position of an object that is created by path
        Some(c) => format!("centred, centre {}", point([c.x, c.y, c.z])),
    };
    lines.push(match &info.bounds {
        Some(b) => format!(
            "Origin:     {origin}; box from {} to {}",
            point([b.min.x, b.min.y, b.min.z]),
            point([b.max.x, b.max.y, b.max.z])
        ),
        None => format!("Origin:     {origin}"),
    });
}

#[derive(Serialize)]
struct Hit {
    class: Option<String>,
    display_name: String,
    model: String,
    source: String,
    model_source: String,
    placeable: bool,
    /// The size of the whole object.
    size: Option<Xyz>,
    /// False when a fixed part is not in the size and the depth.
    complete: bool,
    /// The start state hides all parts, so the size and the depth are those of all of them.
    all_parts_hidden: bool,
    /// How far the lowest point is below the zero of the author.
    depth: Option<f32>,
    error: Option<String>,
}

#[derive(Serialize)]
struct FindAnswer {
    schema: u32,
    results: Vec<Hit>,
    left_out: usize,
    without_size: usize,
}

fn hit(entry: &CatalogueEntry) -> Hit {
    let whole = &entry.whole.measurement;
    Hit {
        class: entry.class.clone(),
        display_name: entry.display_name.clone(),
        model: entry.model.clone(),
        source: entry.source.clone(),
        model_source: entry.model_source.clone(),
        placeable: entry.placeable,
        size: whole.visual.map(|bounds| bounds.size().into()),
        complete: entry.whole.is_complete(),
        all_parts_hidden: entry.all_parts_hidden,
        depth: offset(whole).map(|(value, _)| value.max(0.0)),
        error: entry.measurement.as_ref().err().cloned(),
    }
}

/// One line for a result: class, name, size, depth, model and source.
fn hit_line(hit: &Hit) -> String {
    let class = match hit.class.as_deref() {
        None => "-".to_string(),
        // a bare class name is looked up in CfgVehicles first
        Some(class) => printable(class.strip_prefix("CfgVehicles/").unwrap_or(class)),
    };
    let mut parts = vec![class];
    if !hit.display_name.is_empty() {
        parts.push(format!("\"{}\"", printable(&hit.display_name)));
    }
    parts.push(match (&hit.error, &hit.size) {
        (Some(why), _) => format!("unreadable: {}", printable(why)),
        (None, Some(size)) => format!(
            "{} x {} x {} m",
            number(size.x),
            number(size.y),
            number(size.z)
        ),
        (None, None) => "no size".to_string(),
    });
    if !hit.complete
        && let Some(size) = parts.last_mut()
    {
        size.push_str(" (not complete)");
    }
    if hit.all_parts_hidden
        && let Some(size) = parts.last_mut()
    {
        size.push_str(" (all parts hidden at start)");
    }
    if let Some(depth) = hit.depth.filter(|depth| *depth > SHOWN) {
        parts.push(format!("{} m below zero", number(depth)));
    }
    parts.push(printable(&hit.model));
    parts.push(printable(&hit.source));
    parts.join("  ")
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// `dayzmake model find`: the entries of the catalogue that match, the best first.
///
/// # Errors
///
/// Returns an error for a bad query, an unknown source and a catalogue that cannot be loaded.
pub fn search(
    ctx: &ApiContext,
    args: &FindArgs,
    output: Output,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let size = |text: &Option<String>| text.as_deref().map(parse_size).transpose();
    let mut query = Query::default();
    query.words.clone_from(&args.words);
    query.regex.clone_from(&args.regex);
    query.min_size = size(&args.min_size)?.unwrap_or_default();
    query.max_size = size(&args.max_size)?.unwrap_or_default();
    query.source.clone_from(&args.source);
    query.all = args.all;
    // a bad query fails before anything is read
    find(&[], &query)?;
    let mut header = Vec::new();
    let loaded = load_catalogue(ctx, LANGUAGE, output.verbose, &mut header, warnings)?;
    if let Some(source) = &args.source
        && let sources = source_names(&loaded)
        && !sources.iter().any(|one| one.eq_ignore_ascii_case(source))
    {
        return Err(error!(
            "no source \"{}\"; the sources are: {}",
            printable(source),
            printable(&sources.join(", "))
        ));
    }
    let found = find(loaded.catalogue.entries(), &query)?;
    // `--max 0` shows no result, as in the api commands
    let results: Vec<Hit> = found.hits.iter().take(output.max).map(|e| hit(e)).collect();
    let left_out = found.left_out + found.hits.len() - results.len();
    let without_size = found.without_size;
    if output.json {
        return json(&FindAnswer {
            schema: SCHEMA,
            results,
            left_out,
            without_size,
        });
    }
    let mut lines = if output.verbose { header } else { Vec::new() };
    lines.extend(results.iter().map(hit_line));
    if results.is_empty() && left_out == 0 {
        lines.push("no results".to_string());
    }
    if left_out > 0 {
        lines.push(format!(
            "{} left out (raise --max or narrow the query)",
            plural(left_out, "more result", "more results")
        ));
    }
    if without_size > 0 {
        lines.push(format!(
            "{} not checked against the size limit",
            plural(
                without_size,
                "entry without a size is",
                "entries without a size are"
            )
        ));
    }
    Ok(lines)
}
