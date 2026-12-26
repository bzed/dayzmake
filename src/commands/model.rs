//! `dayzmake model`: the text and JSON of the size, the ground and the placement of models, and their pictures.
//! All that is known about a model comes from `dayzmake-core`; this module only prints it.

use std::collections::BTreeMap;
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::api::ApiContext;
use crate::api::cache::pictures;
use crate::api::models::{Loaded, load_catalogue, source_names};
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
    parts_can_be_hidden: bool,
    /// The start state of the class hides all parts, so the sizes are those of all of them.
    all_parts_hidden: bool,
    /// The game turns the class by 180 degrees: x and z are the game's, not those of the file.
    reversed: bool,
    ground: Option<GroundInfo>,
    placement: Vec<Place>,
    with_parts: Option<Parts>,
    roadway_heights: Vec<f32>,
    memory_points: Vec<Point>,
    animations: Vec<Animation>,
    proxies: Vec<ProxyInfo>,
    classes: Vec<ClassUse>,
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
    proxies: usize,
    classes: usize,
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
/// fixed parts.
/// `mesh` and `whole` are in the axes of [`Info::reversed`]; the points of the shape are turned here.
fn describe(info: &mut Info, shape: &ModelShape, mesh: &Measurement, whole: &Measurement) {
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
    info.binarized_center = shape.binarized_center.map(|center| at(center).into());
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
            Some(Point {
                name: name.clone(),
                x: first.x,
                y: first.y,
                z: first.z,
                points,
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

/// Cuts the points of each memory point name to `max`, and counts the ones that it leaves out.
fn cap_points(points: &mut [Point], max: usize, truncated: &mut usize) {
    for point in points {
        let total = point.points.len();
        if total > max {
            *truncated += total - max;
            point.points.truncate(max);
        }
        point.more = total - point.points.len();
    }
}

fn cap_lists(info: &mut Info, max: usize) {
    let mut truncated = 0;
    info.totals = Totals {
        roadway: cap(&mut info.roadway_heights, max, &mut truncated),
        memory: cap(&mut info.memory_points, max, &mut truncated),
        animations: cap(&mut info.animations, max, &mut truncated),
        proxies: cap(&mut info.proxies, max, &mut truncated),
        classes: cap(&mut info.classes, max, &mut truncated),
        left_out: info
            .with_parts
            .as_mut()
            .map_or(0, |parts| cap(&mut parts.left_out, max, &mut truncated)),
    };
    cap_points(&mut info.memory_points, max, &mut truncated);
    info.truncated = truncated;
}

/// The information of one catalogue entry.
fn of_entry(loaded: &Loaded, entry: &CatalogueEntry) -> Info {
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
            describe(&mut info, shape, measurement, &entry.whole.measurement);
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
fn of_file(path: &str, shape: &ModelShape) -> Info {
    let mut info = Info {
        model: path.to_string(),
        ..Info::default()
    };
    let measurement = measure_whole(shape);
    // a loose file has no catalogue, so its parts are not measured
    describe(&mut info, shape, &measurement, &measurement);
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

fn lookup(loaded: &Loaded, name: &str) -> Result<Vec<Info>, Error> {
    let found = resolve(loaded, name)?;
    if found.iter().all(|entry| names_class(name, entry)) {
        return Ok(found.iter().map(|entry| of_entry(loaded, entry)).collect());
    }
    // a model path: the whole model, with the classes that use it
    let first = found.first().ok_or_else(|| error!("nothing found"))?;
    let entry = loaded.catalogue.model(&first.model);
    let mut info = of_entry(loaded, entry.as_ref().unwrap_or(first));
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
/// Returns an error when the name is unknown, when a loose file does not read and when the catalogue cannot
/// be loaded.
pub fn info(
    ctx: &ApiContext,
    name: &str,
    output: Output,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let loose = is_loose(name);
    let mut header = Vec::new();
    let mut entries = if loose {
        let shape = ModelShape::open(Path::new(name))
            .map_err(|why| error!("{}: {why}", printable(name)))?;
        vec![of_file(name, &shape)]
    } else {
        let loaded = load_catalogue(ctx, LANGUAGE, output.verbose, &mut header, warnings)?;
        lookup(&loaded, name)?
    };
    for entry in &mut entries {
        cap_lists(entry, output.max);
    }
    if output.json {
        return json(&InfoAnswer {
            schema: SCHEMA,
            entries: &entries,
        });
    }
    let mut lines = if output.verbose { header } else { Vec::new() };
    for (at, entry) in entries.iter().enumerate() {
        if at > 0 {
            lines.push(String::new());
        }
        render_info(entry, output, &mut lines);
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

fn json<T: Serialize>(value: &T) -> Result<Vec<String>, Error> {
    Ok(vec![
        serde_json::to_string(value).map_err(|why| error!("cannot serialize: {why}"))?,
    ])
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
fn render_list(
    lines: &mut Vec<String>,
    title: &str,
    total: usize,
    items: impl Iterator<Item = String>,
) {
    if total == 0 {
        return;
    }
    lines.push(format!("{title} ({total}):"));
    let before = lines.len();
    lines.extend(items.map(|item| format!("  {item}")));
    let shown = lines.len() - before;
    if shown < total {
        lines.push(format!("  ... {} more (raise --max)", total - shown));
    }
}

fn render_lists(info: &Info, lines: &mut Vec<String>) {
    render_list(
        lines,
        "Roadway heights",
        info.totals.roadway,
        info.roadway_heights
            .iter()
            .map(|height| format!("y = {} m", number(*height))),
    );
    render_list(
        lines,
        "Memory points",
        info.totals.memory,
        info.memory_points.iter().map(|p| {
            let shown = p
                .points
                .iter()
                .map(|at| point([at.x, at.y, at.z]))
                .collect::<Vec<_>>()
                .join(", ");
            let more = if p.more > 0 {
                format!(" ... {} more (raise --max)", p.more)
            } else {
                String::new()
            };
            format!("{}  {shown}{more}", printable(&p.name))
        }),
    );
    render_list(
        lines,
        "Animations",
        info.totals.animations,
        info.animations
            .iter()
            .map(|a| format!("{}  (source {})", printable(&a.name), printable(&a.source))),
    );
    render_list(
        lines,
        "Proxies",
        info.totals.proxies,
        info.proxies.iter().map(|proxy| {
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
        }),
    );
    render_list(
        lines,
        "Classes",
        info.totals.classes,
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

fn render_info(info: &Info, output: Output, lines: &mut Vec<String>) {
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
        render_lists(info, lines);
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
    render_origin(info, lines);
    render_ground(info, lines);
    render_placement(info, lines);
    render_lists(info, lines);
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
