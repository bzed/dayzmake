//! The shipped corrections of building models, and the fingerprint that ties each to a version of its model.
//!
//! The file is TOML. A table `[model.'<path>']` corrects one model, and the table `[reviewed]` lists the models
//! that need no correction.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Error;
use std::str::FromStr;

use serde::Deserialize;
use sha1::{Digest, Sha1};
use toml::Spanned;

use super::meshes::{MAX_COORDINATE_M, Mesh, Meshes};
use super::rules::{Category, Kind, KindOptions, Style, kind_with};
use super::shape::{BuildingShape, Entrance, EntranceKind};
use crate::error;
use crate::error::printable;
use crate::measure::model_key;

/// The file that comes with the crate.
const SHIPPED: &str = include_str!("../../data/building-corrections.toml");
/// Largest file.
const MAX_BYTES: usize = 1 << 20;
/// Most models of a file, those with a correction and the reviewed ones together.
const MAX_ENTRIES: usize = 10_000;
/// Most entrances of one entry.
const MAX_ENTRANCES: usize = 32;
/// Most characters of a text of the file that an error repeats.
const MAX_SHOWN: usize = 200;
/// How far the length of a direction can be from 1.
const UNIT_SLACK: f64 = 0.01;

/// The start of the text of a fingerprint: the number of the rule that made it.
const RULE: &str = "1:";

/// A hash of what the building finder reads of a model: see [`fingerprint`]. The text is `1:` and 40 hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fingerprint([u8; 20]);

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(RULE)?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl FromStr for Fingerprint {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let wrong = || error!("a fingerprint is \"1:\" and 40 hex digits");
        let hex = text.strip_prefix(RULE).ok_or_else(wrong)?;
        if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(wrong());
        }
        let mut hash = [0; 20];
        for (i, byte) in hash.iter_mut().enumerate() {
            let pair = hex.get(2 * i..2 * i + 2).ok_or_else(wrong)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| wrong())?;
        }
        Ok(Self(hash))
    }
}

/// A version of a model that a person looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MadeFor {
    /// The [`fingerprint`] of the model.
    pub fingerprint: Fingerprint,
    /// The build of the game, as `stable 27408730`. It is information only.
    pub build: String,
}

impl MadeFor {
    /// The version of this fingerprint and build.
    #[must_use]
    pub fn new(fingerprint: Fingerprint, build: impl Into<String>) -> Self {
        Self {
            fingerprint,
            build: build.into(),
        }
    }
}

/// What a person corrects of one building model. A value that is [`None`] comes from the rules and the finder.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Correction {
    /// The versions of the model that the correction was made for.
    pub made_for: Vec<MadeFor>,
    /// The category.
    pub category: Option<Category>,
    /// The style.
    pub style: Option<Style>,
    /// The number of storeys, 1 to 100.
    pub storeys: Option<u8>,
    /// All ways in: the doors, then the openings. An empty list says that there is no way in.
    pub entrances: Option<Vec<Entrance>>,
    /// The model is no building to use.
    pub exclude: bool,
}

impl Correction {
    /// A correction of these versions that changes nothing yet.
    #[must_use]
    pub fn new(made_for: Vec<MadeFor>) -> Self {
        Self {
            made_for,
            ..Self::default()
        }
    }

    /// Sets [`Correction::category`].
    #[must_use]
    pub fn with_category(mut self, category: Category) -> Self {
        self.category = Some(category);
        self
    }

    /// Sets [`Correction::style`].
    #[must_use]
    pub fn with_style(mut self, style: Style) -> Self {
        self.style = Some(style);
        self
    }

    /// Sets [`Correction::storeys`].
    #[must_use]
    pub fn with_storeys(mut self, storeys: u8) -> Self {
        self.storeys = Some(storeys);
        self
    }

    /// Sets [`Correction::entrances`].
    #[must_use]
    pub fn with_entrances(mut self, entrances: Vec<Entrance>) -> Self {
        self.entrances = Some(entrances);
        self
    }

    /// Sets [`Correction::exclude`].
    #[must_use]
    pub fn excluded(mut self) -> Self {
        self.exclude = true;
        self
    }

    /// Whether it was made for the version of the model with this fingerprint.
    #[must_use]
    pub fn is_made_for(&self, fingerprint: Fingerprint) -> bool {
        self.made_for.iter().any(|m| m.fingerprint == fingerprint)
    }
}

/// Whether a correction fits the model that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CorrectionState {
    /// The model has no correction.
    #[default]
    None,
    /// The correction was made for this version of the model: all of it counts.
    Current,
    /// The model has changed since the correction was made: only its category, style and exclusion count. The
    /// category still decides about the storeys: a hall (a barn, a shed, ...) has 1, also when the computed
    /// category has more.
    Outdated,
}

/// A value that a correction can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Field {
    /// The category.
    Category,
    /// The style.
    Style,
    /// The number of storeys.
    Storeys,
    /// The ways in.
    Entrances,
    /// The model is left out.
    Exclusion,
}

/// The building shape and kind that the finder and the rules give, without a correction.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Computed {
    /// What [`building_shape`](super::building_shape) finds.
    pub shape: BuildingShape,
    /// What [`kind`](super::kind) says about it.
    pub kind: Kind,
}

impl Computed {
    /// The computed values of this shape and kind.
    #[must_use]
    pub fn new(shape: BuildingShape, kind: Kind) -> Self {
        Self { shape, kind }
    }
}

/// The building shape of a model and its kind, with and without its correction: see [`apply_correction`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Building {
    /// The values without a correction.
    pub computed: Computed,
    /// The outline, the foundation, the floor and the doors. A current correction can give the entrances.
    pub shape: BuildingShape,
    /// The category, the style and the storeys, from the path, the shape, the [`KindOptions`] and the
    /// correction.
    pub kind: Kind,
    /// Whether the model has a correction, and whether it fits this version of the model.
    pub correction: CorrectionState,
    /// The values that the correction gives, in the order of [`Field`]. A value that follows from one of them is
    /// not in the list: a corrected category can change the storeys (a hall has 1), also for an outdated
    /// correction, and corrected storeys can change the category. Compare [`Building::kind`] with
    /// [`Computed::kind`] to see all differences.
    pub corrected: Vec<Field>,
    /// The correction leaves the model out. The shape and the kind are there all the same: a caller lists such a
    /// model apart.
    pub excluded: bool,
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

/// What [`apply_correction`] knows about a model besides its path and computed shape.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CorrectionOptions<'a> {
    /// What the rules of [`kind`](super::kind) know: the property `map`, the loot usages and the storeys.
    pub kind: KindOptions,
    /// The correction of the model, and the [`fingerprint`] of the version of the model that was read.
    pub correction: Option<(&'a Correction, Fingerprint)>,
}

impl<'a> CorrectionOptions<'a> {
    /// These options for the rules, and no correction.
    #[must_use]
    pub fn new(kind: KindOptions) -> Self {
        Self {
            kind,
            correction: None,
        }
    }

    /// The same options with the correction of the model, for the version with this fingerprint.
    #[must_use]
    pub fn with_correction(mut self, correction: &'a Correction, fingerprint: Fingerprint) -> Self {
        self.correction = Some((correction, fingerprint));
        self
    }
}

/// The building of the model at `path` with the computed `shape`: the values by the rules, and over them those of
/// its correction.
///
/// Category, style and exclusion of a correction always count. Its entrances and storeys count only for a version
/// of the model that it was made for. A corrected list of entrances also says whether the building can be
/// entered: an empty list says that it cannot.
///
/// # Example
///
/// ```no_run
/// use dayzmake_core::building::{
///     CorrectionOptions, Corrections, KindOptions, Meshes, apply_correction, building_shape, fingerprint,
/// };
///
/// let path = r"dz\structures\residential\houses\house_1w01.p3d";
/// let corrections = Corrections::shipped()?;
/// if let Some(meshes) = Meshes::read(&std::fs::read("house_1w01.p3d")?)?
///     && let Some(shape) = building_shape(&meshes)?
/// {
///     let usage = KindOptions::default().with_usage(vec!["Village".to_string()]);
///     let mut options = CorrectionOptions::new(usage);
///     if let Some(correction) = corrections.get(path) {
///         options = options.with_correction(correction, fingerprint(&meshes));
///     }
///     let building = apply_correction(path, shape, &options);
///     println!("{}, computed {}", building.kind.category.key(), building.computed.kind.category.key());
/// }
/// # Ok::<(), std::io::Error>(())
/// ```
#[must_use]
pub fn apply_correction(
    path: &str,
    shape: BuildingShape,
    options: &CorrectionOptions<'_>,
) -> Building {
    let computed = kind_with(path, &shape, &options.kind, None, None);
    let mut building = Building::new(shape, computed);
    let Some((correction, version)) = options.correction else {
        return building;
    };
    let current = correction.is_made_for(version);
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
    let mut known = options.kind.clone();
    if let Some(storeys) = storeys {
        known = known.with_storeys(storeys);
    }
    building.kind = kind_with(
        path,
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

/// The corrections of a file. A model path is the key, without regard to case and to the kind of separator.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Corrections {
    models: BTreeMap<String, Correction>,
    reviewed: BTreeMap<String, Vec<MadeFor>>,
}

impl Corrections {
    /// The corrections that come with this crate, for the models of the game.
    ///
    /// # Errors
    /// The errors of [`Corrections::parse`]. A test of the crate reads the file, so there are none.
    pub fn shipped() -> Result<Self, Error> {
        Self::parse(SHIPPED)
    }

    /// The corrections of a file.
    ///
    /// ```toml
    /// [model.'dz\structures\...\name.p3d']   # lower case
    /// made_for = [{ fingerprint = "1:...", build = "stable 27408730" }]
    /// category = "house"     # Category::key
    /// style = "village"      # city, village, rural, any
    /// storeys = 2            # 1 to 100
    /// exclude = true
    /// entrances = [{ at = [x, z], dir = [x, z], width = 1.0, sill = 0.1, stairs = false, kind = "door" }]
    ///
    /// [reviewed]
    /// 'dz\structures\...\other.p3d' = [{ fingerprint = "1:...", build = "stable 27408730" }]
    /// ```
    ///
    /// `sill` is 0, `stairs` is false and `kind` is `door` (else `opening`) when they are not there.
    ///
    /// # Errors
    /// The message names the line. The file is over 1 MiB or has more than 10,000 models. It is not TOML, or has
    /// a key, category or style that is not known. A path is not a lower case model path, or is there twice. A
    /// model has no `made_for`, a fingerprint does not read, or a build is empty. The storeys are not 1 to 100.
    /// There are more than 32 entrances. A place, sill or width is not within 1000 m, a width is not above 0,
    /// or a direction does not have the length 1 (by 0.01).
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.len() > MAX_BYTES {
            return Err(error!("the corrections are larger than 1 MiB"));
        }
        let file: File = toml::from_str(text).map_err(|e| {
            let at = e.span().map_or(0, |span| span.start);
            wrong(text, at, &shown(e.message()))
        })?;
        if file.model.len().saturating_add(file.reviewed.len()) > MAX_ENTRIES {
            return Err(error!(
                "the corrections have more than {MAX_ENTRIES} models"
            ));
        }
        let mut all = Self::default();
        // in the order of the file, so that the second of two equal paths is the one that is named
        let mut models: Vec<_> = file.model.into_iter().collect();
        models.sort_by_key(|(path, _)| path.span().start);
        for (path, entry) in models {
            let at = path.span().start;
            let path = path.into_inner();
            let named = |at: usize, why: &str| wrong(text, at, &format!("{}: {why}", shown(&path)));
            let key = key(&path).ok_or_else(|| named(at, NO_PATH))?;
            let entry = entry
                .correction()
                .map_err(|(value, why)| named(value.unwrap_or(at), &why))?;
            if all.models.insert(key, entry).is_some() {
                return Err(named(at, "this model is there twice"));
            }
        }
        let mut reviewed: Vec<_> = file.reviewed.into_iter().collect();
        reviewed.sort_by_key(|(path, _)| path.span().start);
        for (path, versions) in reviewed {
            let at = path.span().start;
            let path = path.into_inner();
            let named = |at: usize, why: &str| wrong(text, at, &format!("{}: {why}", shown(&path)));
            let key = key(&path).ok_or_else(|| named(at, NO_PATH))?;
            let versions =
                made_for(versions).map_err(|(value, why)| named(value.unwrap_or(at), &why))?;
            if all.models.contains_key(&key) {
                return Err(named(
                    at,
                    "this model has a correction and is listed as reviewed",
                ));
            }
            if all.reviewed.insert(key, versions).is_some() {
                return Err(named(at, "this model is there twice"));
            }
        }
        Ok(all)
    }

    /// The correction of the model at `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Correction> {
        self.models.get(&model_key(path))
    }

    /// The versions of the model at `path` that need no correction, when it is listed as reviewed.
    #[must_use]
    pub fn reviewed(&self, path: &str) -> Option<&[MadeFor]> {
        self.reviewed.get(&model_key(path)).map(Vec::as_slice)
    }

    /// All corrections with the paths of their models, sorted by path. A path is in lower case with `\`.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Correction)> {
        self.models.iter().map(|(path, c)| (path.as_str(), c))
    }

    /// All reviewed models with their versions, sorted by path. A path is in lower case with `\`.
    pub fn iter_reviewed(&self) -> impl Iterator<Item = (&str, &[MadeFor])> {
        let reviewed = self.reviewed.iter();
        reviewed.map(|(path, versions)| (path.as_str(), versions.as_slice()))
    }
}

const NO_PATH: &str =
    "a model path is written in lower case, ends with .p3d and does not start with a separator";

/// The key of a path as a file writes it; [`None`] when it is none.
fn key(path: &str) -> Option<String> {
    let key = model_key(path);
    (key == path.replace('/', r"\")
        && key.strip_suffix(".p3d").is_some()
        && !path.chars().any(char::is_control))
    .then_some(key)
}

/// `text` of the file as an error repeats it: printable, and cut when it is long.
fn shown(text: &str) -> String {
    let mut chars = text.chars();
    let start: String = chars.by_ref().take(MAX_SHOWN).collect();
    let cut = if chars.next().is_some() { "..." } else { "" };
    format!("{}{cut}", printable(&start))
}

/// The error of the line that holds the byte `at`.
fn wrong(text: &str, at: usize, why: &str) -> Error {
    let before = text.bytes().take(at);
    let line = before.filter(|b| *b == b'\n').count().saturating_add(1);
    error!("corrections, line {line}: {why}")
}

/// What is wrong with an entry, and the byte of the value that is wrong, when one value is.
type Wrong = (Option<usize>, String);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    model: BTreeMap<Spanned<String>, Entry>,
    #[serde(default)]
    reviewed: BTreeMap<Spanned<String>, Vec<Spanned<Version>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    made_for: Option<Spanned<Vec<Spanned<Version>>>>,
    category: Option<Category>,
    style: Option<Style>,
    storeys: Option<Spanned<u8>>,
    #[serde(default)]
    exclude: bool,
    entrances: Option<Vec<Spanned<Way>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    fingerprint: String,
    build: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Way {
    at: [f64; 2],
    dir: [f64; 2],
    width: f64,
    #[serde(default)]
    sill: f64,
    #[serde(default)]
    stairs: bool,
    #[serde(default)]
    kind: WayKind,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum WayKind {
    #[default]
    Door,
    Opening,
}

fn made_for(versions: Vec<Spanned<Version>>) -> Result<Vec<MadeFor>, Wrong> {
    if versions.is_empty() {
        return Err((
            None,
            "it needs made_for with a fingerprint and a build".into(),
        ));
    }
    versions
        .into_iter()
        .map(|version| {
            let at = Some(version.span().start);
            let version = version.into_inner();
            let fingerprint: Fingerprint = version
                .fingerprint
                .parse()
                .map_err(|why: Error| (at, why.to_string()))?;
            if version.build.is_empty() || version.build.chars().any(char::is_control) {
                return Err((at, "a build is a text without control characters".into()));
            }
            Ok(MadeFor::new(fingerprint, version.build))
        })
        .collect()
}

impl Way {
    fn entrance(&self) -> Result<Entrance, &'static str> {
        // not a number is in no range
        let near = |v: f64| v.abs() <= MAX_COORDINATE_M;
        let [x, z] = self.at;
        if !(near(x) && near(z) && near(self.sill)) {
            return Err("the place and the sill of an entrance are within 1000 m");
        }
        if !(self.width > 0.0 && near(self.width)) {
            return Err("the width of an entrance is above 0 and at most 1000 m");
        }
        let [dx, dz] = self.dir;
        let length = (dx * dx + dz * dz).sqrt();
        if (length - 1.0).abs() > UNIT_SLACK || length.is_nan() {
            return Err("the direction of an entrance has the length 1");
        }
        let kind = match self.kind {
            WayKind::Door => EntranceKind::Door,
            WayKind::Opening => EntranceKind::Opening,
        };
        let mut entrance = Entrance::new((x, z), (dx / length, dz / length), self.width, kind);
        entrance.sill = self.sill;
        entrance.stairs = self.stairs;
        Ok(entrance)
    }
}

impl Entry {
    fn correction(self) -> Result<Correction, Wrong> {
        let storeys = match self.storeys {
            Some(storeys) if !(1..=100).contains(storeys.get_ref()) => {
                return Err((
                    Some(storeys.span().start),
                    "the storeys are 1 to 100".into(),
                ));
            }
            storeys => storeys.map(Spanned::into_inner),
        };
        let entrances = match self.entrances {
            Some(ways) if ways.len() > MAX_ENTRANCES => {
                return Err((None, format!("more than {MAX_ENTRANCES} entrances")));
            }
            Some(ways) => {
                let entrances = ways.iter().map(|way| {
                    let entrance = way.get_ref().entrance();
                    entrance.map_err(|why| (Some(way.span().start), why.to_string()))
                });
                let mut entrances = entrances.collect::<Result<Vec<_>, _>>()?;
                // the order of `BuildingShape::entrances`: the doors, then the openings
                entrances.sort_by_key(|e| e.kind != EntranceKind::Door);
                Some(entrances)
            }
            None => None,
        };
        Ok(Correction {
            made_for: match self.made_for {
                Some(list) => {
                    let at = Some(list.span().start);
                    made_for(list.into_inner()).map_err(|(value, why)| (value.or(at), why))?
                }
                None => made_for(Vec::new())?,
            },
            category: self.category,
            style: self.style,
            storeys,
            entrances,
            exclude: self.exclude,
        })
    }
}

/// The fingerprint of these meshes: the SHA-1 of the lift and then, for the collision mesh and for the floors:
///
/// 1. the positions, in the order of the file,
/// 2. the triangles, sorted by their three indices,
/// 3. the named selections, in the order of the file: the name, the sorted vertex indices and the sorted corners of
///    its triangles.
///
/// Each list has its length, and all numbers are little endian. A triangle index of a selection that points past
/// the mesh does not count.
///
/// The order of the triangles does not count, because the files of the client and of the server of the game differ
/// in it. The path of the model, its visible meshes and its textures do not count. So the same model has the same
/// fingerprint at another path.
///
/// The lift counts. It is the bounding centre of a binarized model that is centred by itself, and it follows also
/// from parts that the finder does not read. So two files of such a model can differ in the fingerprint when their
/// meshes are equal. In the game of 2026-12-25, 7 models differ so between client and server; all have an empty
/// collision mesh and are no buildings.
#[must_use]
pub fn fingerprint(meshes: &Meshes) -> Fingerprint {
    let mut hash = Sha1::new();
    hash.update(meshes.lift.to_le_bytes());
    mesh(&mut hash, &meshes.collision);
    match &meshes.roadway {
        Some(floors) => {
            hash.update([1]);
            mesh(&mut hash, floors);
        }
        None => hash.update([0]),
    }
    Fingerprint(hash.finalize().into())
}

fn length(hash: &mut Sha1, length: usize) {
    // no list is longer than a u64 counts
    hash.update(u64::try_from(length).unwrap_or(u64::MAX).to_le_bytes());
}

fn indices(hash: &mut Sha1, list: &[u32]) {
    length(hash, list.len());
    for i in list {
        hash.update(i.to_le_bytes());
    }
}

fn triangles(hash: &mut Sha1, mut list: Vec<[u32; 3]>) {
    list.sort_unstable();
    length(hash, list.len());
    for corner in list.iter().flatten() {
        hash.update(corner.to_le_bytes());
    }
}

fn mesh(hash: &mut Sha1, mesh: &Mesh) {
    length(hash, mesh.positions.len());
    for coordinate in mesh.positions.iter().flatten() {
        hash.update(coordinate.to_le_bytes());
    }
    triangles(hash, mesh.triangles.clone());
    length(hash, mesh.selections.len());
    for selection in &mesh.selections {
        length(hash, selection.name.len());
        hash.update(selection.name.as_bytes());
        let mut vertices = selection.vertices.clone();
        vertices.sort_unstable();
        indices(hash, &vertices);
        let listed = selection.triangles.iter();
        let corners = listed.filter_map(|t| mesh.triangles.get(usize::try_from(*t).ok()?).copied());
        triangles(hash, corners.collect());
    }
}
