//! The parts of the answer of `dayzmake model info` that come from a model file: the doors and the openings of a
//! building, the place of each proxy and the world place of a value (`--at` and `--yaw`). `Sections` holds what
//! `--only` asks for.
//!
//! All lengths are metres. The doors are in the axes of the answer: x and z count from the zero that `Origin:`
//! names, and they have the sign that the game turns them to. The place of a proxy is in the axes of the model
//! file, as `model edit` takes them.
//!
//! The model file is read for the doors and the places of the proxies only when `--only` asks for them, or when it
//! asks for nothing in particular.

use std::collections::BTreeSet;
use std::io::{Cursor, Error};

use serde::Serialize;

use dayzmake_core::building::{
    CorrectionOptions, Corrections, EntranceKind, Meshes, Point, apply_correction, building_shape,
    fingerprint,
};
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use dayzmake_core::p3d::P3D;

use super::model_plan::{NO_BUILDING, NO_COMPONENTS, corrected};

/// A part of the answer that `--only` can ask for alone. The header of the answer (class, name, model, size,
/// collision, origin) is always there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// The size of the whole object, and what can be hidden.
    Parts,
    /// Where the ground is.
    Ground,
    /// The height to write for each way of placing the object.
    Placement,
    /// The heights of the Roadway LOD.
    RoadwayHeights,
    /// The named selections of the Memory LOD.
    MemoryPoints,
    /// The animations of the model.
    Animations,
    /// The ways into a building and the doors between its rooms.
    Doors,
    /// The models that the object has as parts.
    Proxies,
    /// The proxies that are attachment slots.
    Slots,
    /// The proxies that are seats of a vehicle.
    Seats,
    /// The place and the directions of each proxy.
    ProxyPlacements,
    /// The classes that use the model.
    Classes,
    /// The properties of the model.
    Properties,
}

/// Every section, in the order that `--only` lists them.
const ALL: [Section; 13] = [
    Section::MemoryPoints,
    Section::Animations,
    Section::Doors,
    Section::Proxies,
    Section::Slots,
    Section::Seats,
    Section::ProxyPlacements,
    Section::Ground,
    Section::Placement,
    Section::Parts,
    Section::RoadwayHeights,
    Section::Classes,
    Section::Properties,
];

impl Section {
    /// The name of this section, as `--only` takes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Section::Parts => "parts",
            Section::Ground => "ground",
            Section::Placement => "placement",
            Section::RoadwayHeights => "roadway-heights",
            Section::MemoryPoints => "memory-points",
            Section::Animations => "animations",
            Section::Doors => "doors",
            Section::Proxies => "proxies",
            Section::Slots => "slots",
            Section::Seats => "seats",
            Section::ProxyPlacements => "proxy-placements",
            Section::Classes => "classes",
            Section::Properties => "properties",
        }
    }

    /// The section that `name` names, ignoring case.
    fn of(name: &str) -> Option<Self> {
        ALL.into_iter()
            .find(|section| section.name().eq_ignore_ascii_case(name))
    }

    /// The fields of the JSON answer that this section owns.
    #[must_use]
    pub fn json_fields(self) -> &'static [&'static str] {
        match self {
            Section::Parts => &["with_parts", "parts_can_be_hidden", "all_parts_hidden"],
            Section::Ground => &["ground"],
            Section::Placement => &["placement", "follows_slope"],
            Section::RoadwayHeights => &["roadway_heights"],
            Section::MemoryPoints => &["memory_points"],
            Section::Animations => &["animations"],
            Section::Doors => &["doors"],
            Section::Proxies | Section::Slots | Section::Seats => &["proxies"],
            Section::ProxyPlacements => &["proxy_placements"],
            Section::Classes => &["classes"],
            Section::Properties => &["properties"],
        }
    }
}

/// The names of the sections, as an error lists them.
fn section_names() -> String {
    let names: Vec<&str> = ALL.iter().map(|section| section.name()).collect();
    names.join(", ")
}

/// The sections that the answer shows: all of them, or those that `--only` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sections {
    /// The sections of `--only`; empty when it shows all.
    chosen: BTreeSet<Section>,
}

impl Default for Sections {
    fn default() -> Self {
        Self::all()
    }
}

impl Sections {
    /// Every section.
    #[must_use]
    pub fn all() -> Self {
        Self {
            chosen: BTreeSet::new(),
        }
    }

    /// The sections that `value` names: one name, or several separated by `,`.
    ///
    /// # Errors
    ///
    /// Returns an error for a name that is no section, and for a value without a name. The error names the
    /// sections that are valid.
    pub fn parse(value: &str) -> Result<Self, Error> {
        let mut chosen = BTreeSet::new();
        for name in value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            let section = Section::of(name).ok_or_else(|| {
                error!(
                    "--only: \"{}\" is not a section; the sections are {}",
                    printable(name),
                    section_names()
                )
            })?;
            chosen.insert(section);
        }
        if chosen.is_empty() {
            return Err(error!(
                "--only needs the name of a section, or several separated by \",\": {}",
                section_names()
            ));
        }
        Ok(Self { chosen })
    }

    /// Whether the answer shows `section`.
    #[must_use]
    pub fn shows(&self, section: Section) -> bool {
        self.chosen.is_empty() || self.chosen.contains(&section)
    }

    /// The fields of the JSON answer that the answer leaves out.
    #[must_use]
    pub fn hidden_fields(&self) -> BTreeSet<&'static str> {
        let mut hidden = BTreeSet::new();
        if self.chosen.is_empty() {
            return hidden;
        }
        for section in ALL.into_iter().filter(|section| !self.shows(*section)) {
            hidden.extend(section.json_fields().iter().copied());
        }
        for section in ALL.into_iter().filter(|section| self.shows(*section)) {
            for field in section.json_fields() {
                hidden.remove(*field);
            }
        }
        hidden
    }
}

/// Three values in metres, unrounded, in the JSON answer: a position or a direction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Meters {
    /// x.
    pub x: f64,
    /// y.
    pub y: f64,
    /// z.
    pub z: f64,
}

impl From<[f64; 3]> for Meters {
    fn from([x, y, z]: [f64; 3]) -> Self {
        Self { x, y, z }
    }
}

impl Meters {
    /// These values.
    #[must_use]
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}

/// Where the object stands in the world, from `--at` and `--yaw`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[non_exhaustive]
pub struct World {
    /// The position that the game gives the object.
    pub at: Meters,
    /// Clockwise degrees, seen from above.
    pub yaw: f64,
    /// A value `v` of the answer is at `at + yaw(v + offset)`. The offset is zero for a model that stores its
    /// centre, and the centre that `binarize.exe` computes for an MLOD model, with the sign of the axes of the
    /// answer.
    pub offset: Meters,
}

impl World {
    /// The world place of `point`, a value of the answer.
    #[must_use]
    pub fn place(&self, point: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = [
            point[0] + self.offset.x,
            point[1] + self.offset.y,
            point[2] + self.offset.z,
        ];
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        [
            self.at.x + x * cos + z * sin,
            self.at.y + y,
            self.at.z - x * sin + z * cos,
        ]
    }

    /// The world direction of `direction`, a direction of the answer.
    #[must_use]
    pub fn turn(&self, direction: [f64; 3]) -> [f64; 3] {
        let (x, z) = (direction[0], direction[2]);
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        [x * cos + z * sin, direction[1], -x * sin + z * cos]
    }
}

/// The value of `--at` and `--yaw`: the position of the object and its turn, clockwise seen from above.
///
/// # Errors
///
/// Returns an error for a position that is not three finite numbers, for a yaw that is not a finite number, and
/// for a yaw without a position.
pub fn scenario(at: Option<&str>, yaw: Option<&str>) -> Result<Option<(Meters, f64)>, Error> {
    let position = at
        .map(|value| {
            position3(value).ok_or_else(|| {
                error!(
                    "--at must be three numbers x,y,z in metres, not \"{}\"",
                    printable(value)
                )
            })
        })
        .transpose()?;
    let yaw = yaw
        .map(|value| {
            value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|degrees| degrees.is_finite())
                .ok_or_else(|| {
                    error!(
                        "--yaw must be a number of degrees, not \"{}\"",
                        printable(value)
                    )
                })
        })
        .transpose()?;
    match (position, yaw) {
        (None, Some(_)) => Err(error!(
            "--yaw needs --at: the yaw turns the object that stands at a position"
        )),
        (None, None) => Ok(None),
        (Some(at), yaw) => Ok(Some((at, yaw.unwrap_or(0.0)))),
    }
}

/// Three numbers `x,y,z`, each finite.
fn position3(value: &str) -> Option<Meters> {
    let mut numbers = value.split(',').map(|part| {
        part.trim()
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
    });
    let at = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then(|| Meters::from(at))
}

/// How one gets into a building, or how a door leads from one room of it to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum DoorKind {
    /// A door that leads outside.
    Door,
    /// An open side or a gap in a wall.
    Opening,
    /// A door between two rooms.
    InnerDoor,
}

/// A direction in the plane: x and z.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Across {
    /// x.
    pub x: f64,
    /// z.
    pub z: f64,
}

/// The world place of a door, with the direction that the door has in the world.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[non_exhaustive]
pub struct WorldDoor {
    /// The middle of the door, at the height of its sill.
    pub at: Meters,
    /// The direction out of the building, or across the leaf of an inner door.
    pub dir: Meters,
}

/// A way in, or a door between two rooms, in the axes of the answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Door {
    /// Door, opening or inner door.
    pub kind: DoorKind,
    /// x of the middle.
    pub x: f64,
    /// z of the middle.
    pub z: f64,
    /// The height of the lower edge, or of the floor in an opening.
    pub sill: f64,
    /// The height of the upper edge of an inner door; [`None`] for a way in.
    pub top: Option<f64>,
    /// The width.
    pub width: f64,
    /// The direction out of the building, or across the leaf of an inner door.
    pub dir: Across,
    /// Whether the model has steps or a ramp in front; [`None`] for an inner door.
    pub steps: Option<bool>,
    /// The place in the world; [`None`] without `--at`.
    pub world: Option<WorldDoor>,
}

/// The ways into a building and the doors between its rooms.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Doors {
    /// The ways in, then the doors between two rooms, as the floor plan has them.
    pub items: Vec<Door>,
    /// Whether a way in leads to a floor.
    pub enterable: bool,
    /// `centre` or `author`: the zero that `x` and `z` count from.
    pub zero: &'static str,
    /// `game` or `file`: whose sign `x` and `z` have.
    pub axes: &'static str,
    /// Why there are no doors, and what a correction changed.
    pub notes: Vec<String>,
}

/// The doors of the model in `bytes`, with the shipped correction of `model` when `corrections` has one.
///
/// A note says why there are no doors; the answer of `model info` still holds what it knows. `centre` is the
/// centre that the file stores, in the axes of the file, and `reversed` says whether the game turns the class: the
/// doors then have the sign of the game, as the memory points have.
#[must_use]
pub fn doors_of(
    bytes: &[u8],
    model: &str,
    corrections: Option<&Corrections>,
    centre: Option<[f32; 3]>,
    reversed: bool,
) -> Doors {
    let mut doors = match Meshes::read(bytes) {
        Ok(Some(meshes)) => doors_in(&meshes, model, corrections, centre, reversed),
        Ok(None) => {
            let mut doors = Doors::default();
            doors.notes.push(
                "No doors:   the model has no collision mesh, so doors are not searched."
                    .to_string(),
            );
            doors
        }
        Err(why) => {
            let mut doors = Doors::default();
            doors.notes.push(format!(
                "No doors:   the model does not read: {}",
                printable(&why.to_string())
            ));
            doors
        }
    };
    doors.zero = if centre.is_some() { "centre" } else { "author" };
    doors.axes = if reversed { "game" } else { "file" };
    doors
}

/// The doors of `meshes`, in the axes of the answer: `centre` and `reversed` are those of [`doors_of`].
///
/// The meshes count from the zero of the author, so the lift of a model that is centred by itself comes off the
/// heights too: a sill then counts from the same zero as `x`, `z` and the memory points.
fn doors_in(
    meshes: &Meshes,
    model: &str,
    corrections: Option<&Corrections>,
    centre: Option<[f32; 3]>,
    reversed: bool,
) -> Doors {
    /// The value of `point` of the file in the axes of the answer. `centre` is [`None`] for a model without one.
    fn in_axes(point: Point, centre: Option<[f32; 3]>, reversed: bool) -> (f64, f64) {
        let (x, z) = match centre {
            Some([x, _, z]) => (point.0 - f64::from(x), point.1 - f64::from(z)),
            None => (point.0, point.1),
        };
        if reversed {
            // a subtraction from 0, so that there is no -0
            (0.0 - x, 0.0 - z)
        } else {
            (x, z)
        }
    }
    let mut doors = Doors::default();
    // the meshes count from the zero of the author: the lift takes them back to that zero
    let lift = f64::from(meshes.lift);
    let found = match building_shape(meshes) {
        Ok(found) => found,
        Err(why) => {
            doors
                .notes
                .push(format!("No doors:   {}", printable(&why.to_string())));
            return doors;
        }
    };
    let Some(shape) = found else {
        let why = if meshes.collision.has_components() {
            NO_BUILDING
        } else {
            NO_COMPONENTS
        };
        doors.notes.push(why.to_string());
        return doors;
    };
    let mut options = CorrectionOptions::default();
    let corrected_by = corrections.and_then(|all| all.get(model));
    if let Some(correction) = corrected_by {
        options = options.with_correction(correction, fingerprint(meshes));
    }
    let building = apply_correction(model, shape, &options);
    if corrected_by.is_some() {
        doors.notes.push(corrected(&building));
    }
    let shape = &building.shape;
    doors.enterable = shape.enterable;
    for entrance in &shape.entrances {
        let (x, z) = in_axes(entrance.at, centre, reversed);
        let (dx, dz) = in_axes(entrance.dir, None, reversed);
        doors.items.push(Door {
            kind: match entrance.kind {
                EntranceKind::Opening => DoorKind::Opening,
                _ => DoorKind::Door,
            },
            x,
            z,
            sill: entrance.sill - lift,
            top: None,
            width: entrance.width,
            dir: Across { x: dx, z: dz },
            steps: Some(entrance.stairs),
            world: None,
        });
    }
    for inner in &shape.inner_doors {
        let (x, z) = in_axes(inner.at, centre, reversed);
        let (dx, dz) = in_axes(inner.dir, None, reversed);
        doors.items.push(Door {
            kind: DoorKind::InnerDoor,
            x,
            z,
            sill: inner.sill - lift,
            top: Some(inner.top - lift),
            width: inner.width,
            dir: Across { x: dx, z: dz },
            steps: None,
            world: None,
        });
    }
    doors
}

/// A LOD that has a proxy.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[non_exhaustive]
pub struct LodRef {
    /// The position of the LOD in the file, from 0.
    pub index: usize,
    /// The name of the LOD, as `dayzmake inspect` gives it.
    pub name: String,
}

/// The place of the proxies of one selection, and the LODs that have it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ProxyPlace {
    /// The name of the selection, as `model edit --move-proxy` and `--turn-proxy` take it; [`None`] for a proxy
    /// of a binarized model that has no such selection.
    pub selection: Option<String>,
    /// The path of the model that stands here.
    pub model: String,
    /// The anchor of the proxy.
    pub position: Meters,
    /// The direction that the attached model looks along.
    pub forward: Meters,
    /// The direction that is up for the attached model.
    pub up: Meters,
    /// The LODs that have this proxy in this place, in file order.
    pub lods: Vec<LodRef>,
}

/// One proxy of one LOD, before the LODs of the same place are one item.
#[derive(PartialEq)]
struct Placed {
    selection: Option<String>,
    model: String,
    position: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
}

impl Placed {
    /// Whether the same selection is in the same place, so that only the LODs differ. The bits compare the
    /// numbers, so that two values that are not a number count as different.
    fn same(&self, other: &Self) -> bool {
        let bits = |values: [f32; 3]| values.map(f32::to_bits);
        self.selection == other.selection
            && self.model == other.model
            && bits(self.position) == bits(other.position)
            && bits(self.forward) == bits(other.forward)
            && bits(self.up) == bits(other.up)
    }
}

/// Adds one proxy of one LOD, or one more LOD to the place that it is in.
fn add(places: &mut Vec<(Placed, Vec<LodRef>)>, one: Placed, lod: LodRef) {
    match places.iter_mut().find(|(have, _)| have.same(&one)) {
        Some((_, lods)) => {
            if !lods.contains(&lod) {
                lods.push(lod);
            }
        }
        None => places.push((one, vec![lod])),
    }
}

/// The place of each proxy of the model in `bytes`, in the order of the file: a selection that two LODs place
/// differently gives one item for each place.
///
/// The values have the axes of the model file, which is what `model edit --move-proxy` and `--turn-proxy` take.
/// They count from the zero of the file: for a binarized model, from its centre.
///
/// The note says why the places are not the whole answer: the LODs whose mesh a binarized model does not hold, so
/// that their proxies are not known.
///
/// # Errors
///
/// Returns an error for bytes that are neither an MLOD nor an ODOL model, and for a model that does not read.
pub fn proxy_places(bytes: &[u8]) -> Result<(Vec<ProxyPlace>, Option<String>), Error> {
    let mut places: Vec<(Placed, Vec<LodRef>)> = Vec::new();
    let mut not_read: Vec<String> = Vec::new();
    if bytes.starts_with(b"MLOD") {
        let model = P3D::read(&mut Cursor::new(bytes))?;
        for (index, lod) in model.lods.iter().enumerate() {
            let name = LodRef {
                index,
                name: lod.name(),
            };
            for proxy in lod.proxies() {
                // the rows of the engine frame are the right, the up and the forward axis of the proxy
                let [_, up, forward] = proxy.engine_frame();
                add(
                    &mut places,
                    Placed {
                        selection: Some(proxy.selection),
                        model: proxy.model,
                        position: proxy.position,
                        forward,
                        up,
                    },
                    name.clone(),
                );
            }
        }
    } else if bytes.starts_with(b"ODOL") {
        // the proxies of a binarized model come with the meshes of the LODs
        let options = ReadOptions::new().meshes(MeshLods::All);
        let model = Odol::read_with(&mut Cursor::new(bytes), &options)?;
        for (index, lod) in model.lods.iter().enumerate() {
            let name = LodRef {
                index,
                name: lod.name(),
            };
            let Some(mesh) = &lod.mesh else {
                if let Some(why) = &lod.mesh_error {
                    not_read.push(format!("the {} LOD: {}", lod.name(), printable(why)));
                }
                continue;
            };
            for proxy in &mesh.proxies {
                // the columns of the matrix are the x, the y and the z axis, and then the position
                let [x, y, z] = proxy.transform;
                let selection = usize::try_from(proxy.selection)
                    .ok()
                    .and_then(|index| mesh.selections.get(index))
                    .map(|selection| selection.name.clone());
                add(
                    &mut places,
                    Placed {
                        selection,
                        model: proxy.model.clone(),
                        position: [x[3], y[3], z[3]],
                        forward: [x[2], y[2], z[2]],
                        up: [x[1], y[1], z[1]],
                    },
                    name.clone(),
                );
            }
        }
    } else {
        return Err(error!("not a model: it is neither ODOL nor MLOD"));
    }
    let note = (!not_read.is_empty()).then(|| {
        format!(
            "not every LOD was read, so some proxies are not listed: {}",
            not_read.join("; ")
        )
    });
    Ok((
        places
            .into_iter()
            .map(|(placed, lods)| ProxyPlace {
                selection: placed.selection,
                model: placed.model,
                position: Meters::from(placed.position.map(f64::from)),
                forward: Meters::from(placed.forward.map(f64::from)),
                up: Meters::from(placed.up.map(f64::from)),
                lods,
            })
            .collect(),
        note,
    ))
}

#[cfg(test)]
use super::{house, house_mlod};

#[cfg(test)]
mod tests {
    use super::*;
    use dayzmake_core::building::{Mesh, Meshes};
    use dayzmake_core::p3d::{LOD, P3D};

    const MODEL: &str = r"dz\structures\residential\houses\a.p3d";
    /// An MLOD model with three proxies, and the same model as `binarize.exe` writes it (see
    /// `tests/fixtures/bi/README.md`).
    const PROXY_MLOD: &[u8] =
        include_bytes!("../../tests/fixtures/bi/binarize/proxy/t22/model.p3d");
    const PROXY_ODOL: &[u8] =
        include_bytes!("../../tests/fixtures/bi/binarize/proxy/model.expected.p3d");

    fn shown(sections: &Sections) -> Vec<&'static str> {
        ALL.into_iter()
            .filter(|section| sections.shows(*section))
            .map(Section::name)
            .collect()
    }

    #[test]
    fn only_takes_the_names_of_the_sections() {
        assert_eq!(shown(&Sections::default()).len(), ALL.len());
        let some = Sections::parse("doors, memory-points").unwrap();
        assert_eq!(shown(&some), ["memory-points", "doors"]);
        assert!(some.shows(Section::Doors) && !some.shows(Section::Ground));
        // case and blanks do not count
        let some = Sections::parse(" Ground , Parts ").unwrap();
        assert_eq!(shown(&some), ["ground", "parts"]);
    }

    #[test]
    fn only_names_the_sections_when_a_name_is_wrong() {
        let why = Sections::parse("door").unwrap_err().to_string();
        assert!(why.contains("\"door\" is not a section"), "{why}");
        assert!(why.contains("doors"), "{why}");
        assert!(why.contains("proxy-placements"), "{why}");
        let why = Sections::parse(" , ").unwrap_err().to_string();
        assert!(why.contains("--only needs the name of a section"), "{why}");
    }

    #[test]
    fn the_fields_of_a_shown_section_are_not_hidden() {
        assert!(Sections::default().hidden_fields().is_empty());
        let some = Sections::parse("doors,slots").unwrap();
        let hidden = some.hidden_fields();
        assert!(!hidden.contains("doors"), "{hidden:?}");
        assert!(!hidden.contains("proxies"), "{hidden:?}");
        assert!(hidden.contains("ground"), "{hidden:?}");
        assert!(hidden.contains("memory_points"), "{hidden:?}");
        // the header stays, whatever `--only` says
        assert!(!hidden.contains("size"), "{hidden:?}");
        assert!(!hidden.contains("center"), "{hidden:?}");
    }

    #[test]
    fn the_yaw_turns_a_point_clockwise_seen_from_above() {
        // 90 degrees takes +x to -z, as the heading of an object does
        let world = World {
            at: Meters::new(100.0, 0.0, 50.0),
            yaw: 90.0,
            offset: Meters::new(0.0, 0.0, 0.0),
        };
        let place = world.place([2.0, 1.0, 0.0]);
        assert!((place[0] - 100.0).abs() < 1e-9, "{place:?}");
        assert!((place[1] - 1.0).abs() < 1e-9, "{place:?}");
        assert!((place[2] - 48.0).abs() < 1e-9, "{place:?}");
        let turned = world.turn([1.0, 0.0, 0.0]);
        assert!(turned[0].abs() < 1e-9, "{turned:?}");
        assert!((turned[2] + 1.0).abs() < 1e-9, "{turned:?}");
        // the offset moves the value before the turn
        let moved = World {
            offset: Meters::new(1.0, 0.0, 0.0),
            ..world
        };
        assert!((moved.place([0.0, 0.0, 0.0])[2] - 49.0).abs() < 1e-9);
        // 180 degrees is the game's turn of a reversed class
        let back = World {
            yaw: 180.0,
            ..world
        };
        let place = back.place([1.0, 0.0, 2.0]);
        assert!((place[0] - 99.0).abs() < 1e-9, "{place:?}");
        assert!((place[2] - 48.0).abs() < 1e-9, "{place:?}");
    }

    #[test]
    fn a_yaw_needs_a_position_and_both_need_finite_numbers() {
        assert_eq!(scenario(None, None).unwrap(), None);
        let (at, yaw) = scenario(Some("1,2,3"), None).unwrap().unwrap();
        assert_eq!(at, Meters::new(1.0, 2.0, 3.0));
        assert!(yaw.abs() < 1e-9, "{yaw}");
        let (_, yaw) = scenario(Some("1, 2, 3"), Some("-90")).unwrap().unwrap();
        assert!((yaw + 90.0).abs() < 1e-9, "{yaw}");
        let why = scenario(None, Some("90")).unwrap_err().to_string();
        assert!(why.contains("--yaw needs --at"), "{why}");
        let why = scenario(Some("1,2"), None).unwrap_err().to_string();
        assert!(
            why.contains("--at must be three numbers x,y,z in metres"),
            "{why}"
        );
        let why = scenario(Some("1,2,nan"), None).unwrap_err().to_string();
        assert!(why.contains("--at must be three numbers"), "{why}");
        let why = scenario(Some("1,2,3,4"), None).unwrap_err().to_string();
        assert!(why.contains("--at must be three numbers"), "{why}");
        let why = scenario(Some("1,2,3"), Some("inf"))
            .unwrap_err()
            .to_string();
        assert!(why.contains("--yaw must be a number of degrees"), "{why}");
    }

    /// The synthetic house of the tests of the floor plan, as the bytes of an MLOD file.
    fn house_bytes() -> Vec<u8> {
        house_mlod::mlod(&house::house())
    }

    #[test]
    fn the_house_has_ways_in_and_doors_between_its_rooms() {
        let doors = doors_of(&house_bytes(), MODEL, None, None, false);
        assert!(doors.notes.is_empty(), "{:?}", doors.notes);
        assert_eq!(doors.zero, "author");
        assert_eq!(doors.axes, "file");
        assert!(doors.enterable, "{doors:?}");
        let kinds: Vec<DoorKind> = doors.items.iter().map(|door| door.kind).collect();
        assert!(kinds.contains(&DoorKind::Door), "{kinds:?}");
        assert!(kinds.contains(&DoorKind::Opening), "{kinds:?}");
        assert!(kinds.contains(&DoorKind::InnerDoor), "{kinds:?}");
        // the door in the south wall is at z = -3, 1 m wide, with a sill at 0.1 m
        let first = &doors.items[0];
        assert_eq!(first.kind, DoorKind::Door);
        assert!((first.z + 3.0).abs() < 1e-4, "{first:?}");
        assert!((first.width - 1.0).abs() < 1e-4, "{first:?}");
        assert!((first.sill - 0.1).abs() < 1e-4, "{first:?}");
        assert_eq!(first.steps, Some(false));
        // its direction points out of the building
        assert!((first.dir.z + 1.0).abs() < 1e-4, "{first:?}");
        // an inner door has a top and no steps
        let inner = doors
            .items
            .iter()
            .find(|door| door.kind == DoorKind::InnerDoor)
            .unwrap();
        assert_eq!(inner.steps, None);
        assert!(inner.top.is_some(), "{inner:?}");
    }

    #[test]
    fn a_model_that_is_no_building_says_why_it_has_no_doors() {
        // a model without a collision mesh
        let mut model = P3D::new(0x101);
        model.lods.push(LOD::new(1.0));
        let mut bytes = Vec::new();
        model.write(&mut bytes).unwrap();
        let doors = doors_of(&bytes, MODEL, None, None, false);
        assert_eq!(doors.items, []);
        assert!(
            doors.notes[0].contains("no collision mesh"),
            "{:?}",
            doors.notes
        );
        // a collision mesh without components
        let plain = Meshes::new(
            Mesh::new(vec![[0.0; 3], [4.0, 3.0, 4.0]], vec![[0, 1, 1]], Vec::new()),
            None,
            0.0,
        );
        let doors = doors_of(&house_mlod::mlod(&plain), MODEL, None, None, false);
        assert!(doors.notes[0].contains("Component01"), "{:?}", doors.notes);
        // bytes that are no model
        let doors = doors_of(b"//*int", MODEL, None, None, false);
        assert!(doors.notes[0].starts_with("No doors:"), "{:?}", doors.notes);
    }

    #[test]
    fn a_correction_of_the_catalogue_changes_the_doors() {
        let bytes = house_bytes();
        let version = fingerprint(&Meshes::read(&bytes).unwrap().unwrap()).to_string();
        let corrections = Corrections::parse(&format!(
            "[model.'{MODEL}']\nmade_for = [{{ fingerprint = \"{version}\", build = \"b\" }}]\n\
             entrances = [{{ at = [0, 9], dir = [0, 1], width = 2, kind = \"opening\" }}]\n"
        ))
        .unwrap();
        let doors = doors_of(&bytes, MODEL, Some(&corrections), None, false);
        assert_eq!(doors.notes, ["Corrected:  entrances (shipped correction)."]);
        let openings: Vec<&Door> = doors
            .items
            .iter()
            .filter(|door| door.kind == DoorKind::Opening)
            .collect();
        assert_eq!(openings.len(), 1, "{:?}", doors.items);
        assert!((openings[0].z - 9.0).abs() < 1e-4, "{:?}", openings[0]);
        // a correction of another version of the model does not count
        let other = Corrections::parse(&format!(
            "[model.'{MODEL}']\nmade_for = [{{ fingerprint = \"1:{}\", build = \"b\" }}]\nstoreys = 2\n",
            "0".repeat(40)
        ))
        .unwrap();
        let doors = doors_of(&bytes, MODEL, Some(&other), None, false);
        assert_eq!(
            doors.notes,
            [
                "Corrected:  nothing. The shipped correction is for another version of the model: \
                 its entrances and storeys do not count."
            ]
        );
    }

    #[test]
    fn the_doors_have_the_zero_and_the_sign_of_the_answer() {
        let plain = doors_of(&house_bytes(), MODEL, None, None, false);
        // a centred model counts from its centre
        let moved = doors_of(&house_bytes(), MODEL, None, Some([1.0, 0.0, 2.0]), false);
        assert_eq!(moved.zero, "centre");
        for (plain, moved) in plain.items.iter().zip(&moved.items) {
            assert!((moved.x - (plain.x - 1.0)).abs() < 1e-4, "{moved:?}");
            assert!((moved.z - (plain.z - 2.0)).abs() < 1e-4, "{moved:?}");
            // a direction has no zero
            assert!((moved.dir.x - plain.dir.x).abs() < 1e-4, "{moved:?}");
        }
        // a turned class has the sign of the game
        let turned = doors_of(&house_bytes(), MODEL, None, None, true);
        assert_eq!(turned.axes, "game");
        for (plain, turned) in plain.items.iter().zip(&turned.items) {
            assert!((turned.x + plain.x).abs() < 1e-4, "{turned:?}");
            assert!((turned.dir.z + plain.dir.z).abs() < 1e-4, "{turned:?}");
        }
        // the centre moves the value before the turn gives it the sign of the game
        let both = doors_of(&house_bytes(), MODEL, None, Some([1.0, 0.0, 2.0]), true);
        assert_eq!(both.zero, "centre");
        assert_eq!(both.axes, "game");
        for (plain, both) in plain.items.iter().zip(&both.items) {
            assert!((both.x + (plain.x - 1.0)).abs() < 1e-4, "{both:?}");
            assert!((both.z + (plain.z - 2.0)).abs() < 1e-4, "{both:?}");
        }
    }

    /// The meshes of the house as it is in a binarized file that is centred by itself: every height of the file is
    /// `lift` lower than in the coordinates of the author, and the lift of the meshes brings it back.
    fn centred(lift: f32) -> Meshes {
        let meshes = Meshes::read(&house_bytes()).unwrap().unwrap();
        let lower = |mesh: &Mesh| {
            Mesh::new(
                mesh.positions
                    .iter()
                    .map(|[x, y, z]| [*x, y - lift, *z])
                    .collect(),
                mesh.triangles.clone(),
                mesh.selections.clone(),
            )
        };
        Meshes::new(
            lower(&meshes.collision),
            meshes.roadway.as_ref().map(lower),
            lift,
        )
    }

    #[test]
    fn the_heights_of_the_doors_count_from_the_zero_of_the_answer() {
        // a model that is centred by itself holds its heights in the file, as it holds x and z: the lift of the
        // meshes comes off, so that a door and a memory point at one height agree
        let plain = doors_in(&centred(0.0), MODEL, None, None, false);
        let low = doors_in(&centred(2.5), MODEL, None, None, false);
        assert_eq!(plain.items.len(), 3, "{:?}", plain.items);
        assert_eq!(plain.items.len(), low.items.len());
        for (plain, low) in plain.items.iter().zip(&low.items) {
            assert!((low.sill - (plain.sill - 2.5)).abs() < 1e-4, "{low:?}");
            match (plain.top, low.top) {
                (Some(plain), Some(low)) => assert!((low - (plain - 2.5)).abs() < 1e-4),
                (None, None) => {}
                other => panic!("the doors differ: {other:?}"),
            }
            // the places and the directions do not move
            assert!((low.x - plain.x).abs() < 1e-4, "{low:?}");
            assert!((low.z - plain.z).abs() < 1e-4, "{low:?}");
        }
        // the same model read from its bytes is the one of the author: its sills are those of the author
        let read = doors_of(&house_bytes(), MODEL, None, None, false);
        assert_eq!(read.items.len(), plain.items.len());
        for (read, plain) in read.items.iter().zip(&plain.items) {
            assert!((read.sill - plain.sill).abs() < 1e-4, "{read:?}");
        }
    }

    #[test]
    fn a_proxy_has_its_selection_its_place_and_its_lods() {
        let (places, note) = proxy_places(PROXY_MLOD).unwrap();
        assert_eq!(note, None);
        let names: Vec<&str> = places
            .iter()
            .map(|place| place.selection.as_deref().unwrap_or_default())
            .collect();
        assert_eq!(
            names,
            ["proxy:t22\\a.001", "proxy:t22\\b.001", "proxy:t22\\c.001"],
            "{places:?}"
        );
        let first = &places[0];
        assert_eq!(first.model, "t22\\a");
        assert_eq!(
            first.lods,
            [LodRef {
                index: 0,
                name: "Resolution 1".to_string()
            }]
        );
        // the forward direction is a unit vector, and the up direction is square to it
        for place in &places {
            let dot = place.forward.x * place.up.x
                + place.forward.y * place.up.y
                + place.forward.z * place.up.z;
            assert!(dot.abs() < 1e-4, "{place:?}");
            let length = (place.forward.x * place.forward.x
                + place.forward.y * place.forward.y
                + place.forward.z * place.forward.z)
                .sqrt();
            assert!((length - 1.0).abs() < 1e-4, "{place:?}");
        }
    }

    #[test]
    fn a_binarized_model_gives_the_same_places_as_the_mlod_model() {
        let (mlod, _) = proxy_places(PROXY_MLOD).unwrap();
        let (odol, note) = proxy_places(PROXY_ODOL).unwrap();
        assert_eq!(note, None);
        assert_eq!(odol.len(), mlod.len(), "{odol:?}");
        for (mlod, odol) in mlod.iter().zip(&odol) {
            // a binarized model keeps the selection of the proxy
            assert_eq!(odol.selection.as_deref(), mlod.selection.as_deref());
            assert_eq!(odol.model, mlod.model);
            for (odol, mlod) in [
                (odol.position.x, mlod.position.x),
                (odol.position.y, mlod.position.y),
                (odol.position.z, mlod.position.z),
            ] {
                assert!((odol - mlod).abs() < 1e-3, "{odol} {mlod}");
            }
        }
    }

    #[test]
    fn two_lods_that_place_a_proxy_differently_give_two_items() {
        let mut model = P3D::read(&mut Cursor::new(PROXY_MLOD.to_vec())).unwrap();
        // the same proxy, 5 m higher in a second visual LOD
        let moved = model.lods[0].clone();
        let mut moved = moved;
        moved.resolution = 2.0;
        for point in &mut moved.points {
            point.coords.1 += 5.0;
        }
        model.lods.push(moved);
        let mut bytes = Vec::new();
        model.write(&mut bytes).unwrap();
        let (places, _) = proxy_places(&bytes).unwrap();
        let a: Vec<&ProxyPlace> = places
            .iter()
            .filter(|place| place.model == "t22\\a")
            .collect();
        assert_eq!(a.len(), 2, "{places:?}");
        assert!(
            (a[1].position.y - a[0].position.y - 5.0).abs() < 1e-4,
            "{a:?}"
        );
        assert_eq!(a[0].lods.len(), 1, "{a:?}");
        assert_eq!(a[1].lods.len(), 1, "{a:?}");
        assert_ne!(a[0].lods, a[1].lods, "{a:?}");
        // a LOD that has the same proxy in the same place only adds its name
        let mut model = P3D::read(&mut Cursor::new(PROXY_MLOD.to_vec())).unwrap();
        let copy = model.lods[0].clone();
        let mut copy = copy;
        copy.resolution = 2.0;
        model.lods.push(copy);
        let mut bytes = Vec::new();
        model.write(&mut bytes).unwrap();
        let (places, _) = proxy_places(&bytes).unwrap();
        assert_eq!(places.len(), 3, "{places:?}");
        assert_eq!(places[0].lods.len(), 2, "{places:?}");
    }

    #[test]
    fn proxy_places_reject_what_is_no_model() {
        let why = proxy_places(b"//*int").unwrap_err().to_string();
        assert!(why.contains("neither ODOL nor MLOD"), "{why}");
        // a model without a proxy gives no place
        assert_eq!(proxy_places(&house_bytes()).unwrap(), (Vec::new(), None));
    }
}
