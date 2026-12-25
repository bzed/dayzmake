//! Outline, foundation, entrances and inner doors of a building model, from its collision mesh and its floors.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;

use crate::error;

use super::entrances::{self, Building, Turn};
use super::grid::Budget;
use super::meshes::{Mesh, Meshes, sane};
use super::plane::{Point, Rect, hull, smallest_rect};

/// The body of a building is what stands between these heights over the zero.
const BODY_M: (f64, f64) = (0.3, 2.5);
/// A smaller outline is no building.
const MIN_AREA_M2: f64 = 9.0;
/// A lower model is no building.
const MIN_HEIGHT_M: f64 = 1.8;
/// A model that is longer, wider or higher is no building, and no grid is made for it.
pub(super) const MAX_EXTENT_M: f64 = 300.0;
/// The sides of the walls show a direction when at least this part of their length agrees on it.
const CLEAR_DIRECTION: f64 = 0.1;
/// The work for one model, see [`Budget`]. The largest model of the game needs 25 million, a tenth of it.
const MAX_WORK: u64 = 250_000_000;
/// The work for one triangle or vertex of a selection.
const TRIANGLE_WORK: usize = 10;
/// A triangle whose normal has at least this part upwards is level enough for a floor.
const LEVEL_NORMAL: f64 = 0.7;

/// How one gets in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EntranceKind {
    /// Through a door.
    Door,
    /// Through an open side or a gap in the wall.
    Opening,
}

/// A way into a building from outside.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Entrance {
    /// The middle of the door or of the opening.
    pub at: Point,
    /// Unit vector out of the building.
    pub dir: Point,
    /// The width.
    pub width: f64,
    /// Height of the lower edge of the door, or of the floor in an opening.
    pub sill: f64,
    /// Whether the model has steps or a ramp of its own in front: a place to stand on that is at least 0.15 m over the
    /// zero and under the sill. Not for a level slab, however high its edge is.
    pub stairs: bool,
    /// Door or opening.
    pub kind: EntranceKind,
}

impl Entrance {
    /// An entrance with its sill at the zero and without stairs.
    #[must_use]
    pub fn new(at: Point, dir: Point, width: f64, kind: EntranceKind) -> Self {
        Self {
            at,
            dir,
            width,
            sill: 0.0,
            stairs: false,
            kind,
        }
    }
}

/// A door between two places inside a building: it is no way in.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct InnerDoor {
    /// The middle of the door.
    pub at: Point,
    /// Unit vector across the leaf. Its z, else its x, is over zero: a leaf has no outer side.
    pub dir: Point,
    /// The width.
    pub width: f64,
    /// Height of the lower edge.
    pub sill: f64,
    /// Height of the upper edge.
    pub top: f64,
}

impl InnerDoor {
    /// An inner door with this middle, direction, width, lower and upper edge.
    #[must_use]
    pub fn new(at: Point, dir: Point, width: f64, sill: f64, top: f64) -> Self {
        Self {
            at,
            dir,
            width,
            sill,
            top,
        }
    }
}

/// The shape of a building model, from [`building_shape`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct BuildingShape {
    /// The smallest rectangle around `outline`.
    pub rect: Rect,
    /// The convex outline of the body near the ground, counter-clockwise.
    pub outline: Vec<Point>,
    /// Height of the highest point.
    pub height: f64,
    /// How far the foundation reaches below the zero; never below 0.
    pub depth: f64,
    /// Height of the lowest floor inside. When none is known there, that of the floor just behind a door, which
    /// can be only its threshold. None when no floor is known at all.
    pub floor: Option<f64>,
    /// The ways in: the doors, then the openings.
    pub entrances: Vec<Entrance>,
    /// Whether an entrance leads to a floor.
    pub enterable: bool,
    /// The doors that lead outside on no side, the leaves of one door together. A leaf with walls on both sides is
    /// not in the list.
    pub inner_doors: Vec<InnerDoor>,
}

impl BuildingShape {
    /// A shape of this rectangle, outline and height, with no foundation, floor or entrance.
    #[must_use]
    pub fn new(rect: Rect, outline: Vec<Point>, height: f64) -> Self {
        Self {
            rect,
            outline,
            height,
            depth: 0.0,
            floor: None,
            entrances: Vec::new(),
            enterable: false,
            inner_doors: Vec::new(),
        }
    }
}

/// The model has so many large parts, floors or doors that reading its shape is given up. No model of the game
/// comes near that: the largest needs a tenth of the limit.
#[derive(Debug)]
pub(super) struct TooMuchWork;

/// The outline, the foundation, the entrances and the inner doors of a model.
///
/// [`None`] when the model is no building: it has no body between 0.3 and 2.5 m, is under 9 m² or 1.8 m, or is
/// longer, wider or higher than 300 m. It is [`None`] also when a coordinate or the lift is not a number, or a
/// coordinate is more than 1000 m out. Indices that point past a mesh are passed over.
///
/// # Errors
/// The model has so many large parts, floors or doors that the work limit is reached. The limit bounds the time
/// for a hostile model; no model of the game needs more than a tenth of it.
pub fn building_shape(meshes: &Meshes) -> Result<Option<BuildingShape>, Error> {
    checked_shape(meshes, &Budget::new(MAX_WORK))
        .map_err(|TooMuchWork| error!("the model has too many large parts to read its shape"))
}

fn checked_shape(m: &Meshes, budget: &Budget) -> Result<Option<BuildingShape>, TooMuchWork> {
    let Some(points) = lifted(&m.collision, m.lift) else {
        return Ok(None);
    };
    let doors = doors(&m.collision, budget)?;
    for door in doors.values() {
        // so does the smallest rectangle around it
        budget.spend(door.len().saturating_mul(door.len()))?;
    }
    let parts = parts(&m.collision, &points, &doors, budget)?;
    let body: Vec<Vec<Point>> = parts
        .iter()
        .filter(|part| !part.door && part.high > BODY_M.0 && part.low < BODY_M.1)
        .map(|part| solid(&part.plan()))
        .collect();
    let outline = hull(&body.concat());
    // the smallest rectangle compares every side with every corner
    budget.spend(outline.len().saturating_mul(outline.len()))?;
    let (Some(rect), Some((low, high))) = (smallest_rect(&outline), extent(points.iter())) else {
        return Ok(None);
    };
    let (low, high) = (at(&low, 1), at(&high, 1));
    if area(&outline) < MIN_AREA_M2 || high < MIN_HEIGHT_M || high - low > MAX_EXTENT_M {
        return Ok(None);
    }
    // The floors are read only for a building, and their work is charged first.
    let road = match &m.roadway {
        Some(mesh) => {
            let listed = mesh.positions.len().saturating_add(mesh.triangles.len());
            budget.spend(listed.saturating_mul(TRIANGLE_WORK))?;
            match lifted(mesh, m.lift) {
                Some(points) => road(mesh, &points),
                None => return Ok(None),
            }
        }
        None => Vec::new(),
    };

    let building = Building {
        turn: Turn::to(main_direction(&body, rect.along)),
        parts,
        road,
        doors: &doors,
        points,
    };
    let Some(found) = entrances::find(building, budget)? else {
        return Ok(None);
    };
    Ok(Some(BuildingShape {
        rect,
        outline,
        height: high,
        depth: (-low).max(0.0),
        floor: found.floor,
        entrances: found.entrances,
        enterable: found.enterable,
        inner_doors: found.inner_doors,
    }))
}

/// The direction that most sides of `polygons` run along or square to, by their length; `else_to` when there is
/// none, as for a round building.
fn main_direction(polygons: &[Vec<Point>], else_to: Point) -> Point {
    // Four times the angle is the same for a side, its reverse and what is square to it.
    let mut sum = (0.0, 0.0);
    let mut whole = 0.0;
    for polygon in polygons {
        for (a, b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
            let (x, z) = (b.0 - a.0, b.1 - a.1);
            let length = x.hypot(z);
            let (sin, cos) = (4.0 * z.atan2(x)).sin_cos();
            sum = (sum.0 + length * cos, sum.1 + length * sin);
            whole += length;
        }
    }
    if sum.0.hypot(sum.1) < CLEAR_DIRECTION * whole {
        return else_to;
    }
    let (sin, cos) = (sum.1.atan2(sum.0) / 4.0).sin_cos();
    (cos, sin)
}

/// The hull of `points`; a sheet without thickness gets one, so that it stands in the way like a thin wall.
pub(super) fn solid(points: &[Point]) -> Vec<Point> {
    const THIN_M: f64 = 0.001;
    let flat = hull(points);
    if !flat.is_empty() {
        return flat;
    }
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let thick: Vec<Point> = points
        .iter()
        .flat_map(|p| corners.map(|(x, z)| (p.0 + x * THIN_M, p.1 + z * THIN_M)))
        .collect();
    hull(&thick)
}

/// The points of a mesh over the author's zero; None when one is not a number or too far out.
fn lifted(mesh: &Mesh, lift: f32) -> Option<Vec<[f64; 3]>> {
    let ok = lift.is_finite() && sane(&mesh.positions);
    ok.then(|| {
        mesh.positions
            .iter()
            .map(|[x, y, z]| {
                [
                    f64::from(*x),
                    f64::from(*y) + f64::from(lift),
                    f64::from(*z),
                ]
            })
            .collect()
    })
}

pub(super) fn at(point: &[f64; 3], axis: usize) -> f64 {
    point.get(axis).copied().unwrap_or_default()
}

/// The lowest and the highest value on each axis; None without a point.
pub(super) fn extent<'a>(
    points: impl Iterator<Item = &'a [f64; 3]>,
) -> Option<([f64; 3], [f64; 3])> {
    points.fold(None, |bounds, p| {
        let (low, high) = bounds.unwrap_or((*p, *p));
        Some((
            std::array::from_fn(|axis| at(&low, axis).min(at(p, axis))),
            std::array::from_fn(|axis| at(&high, axis).max(at(p, axis))),
        ))
    })
}

pub(super) fn area(polygon: &[Point]) -> f64 {
    let next = polygon.iter().cycle().skip(1);
    let twice: f64 = polygon
        .iter()
        .zip(next)
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    twice / 2.0
}

/// Whether a selection of this name is a door: `^(doors?|gate|vrata|dvere)[_a-z]*\d*$`, in any case.
fn is_door_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
    ["door", "gate", "vrata", "dvere"]
        .iter()
        .any(|start| name.starts_with(start))
        && name.chars().all(|c| c == '_' || c.is_ascii_lowercase())
}

/// The corners of the triangles with these indices. A triangle with a corner that is not there is passed over.
fn corners<'a>(mesh: &'a Mesh, triangles: &'a [u32]) -> impl Iterator<Item = [u32; 3]> + 'a {
    triangles
        .iter()
        .filter_map(|t| mesh.triangles.get(usize::try_from(*t).ok()?).copied())
        .filter(|corners| {
            corners
                .iter()
                .all(|i| usize::try_from(*i).is_ok_and(|i| i < mesh.positions.len()))
        })
}

/// The vertices of each door selection, by its name in lower case.
fn doors(mesh: &Mesh, budget: &Budget) -> Result<BTreeMap<String, BTreeSet<u32>>, TooMuchWork> {
    let mut doors: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for s in mesh.selections.iter().filter(|s| is_door_name(&s.name)) {
        let listed = s.triangles.len().saturating_add(s.vertices.len());
        budget.spend(listed.saturating_mul(TRIANGLE_WORK))?;
        let door = doors.entry(s.name.to_ascii_lowercase()).or_default();
        if s.triangles.is_empty() {
            door.extend(&s.vertices);
        } else {
            door.extend(corners(mesh, &s.triangles).flatten());
        }
    }
    Ok(doors)
}

/// One convex part of the collision mesh.
pub(super) struct Part {
    triangles: Vec<[[f64; 3]; 3]>,
    low: f64,
    high: f64,
    door: bool,
}

impl Part {
    /// All its corners, seen from above.
    fn plan(&self) -> Vec<Point> {
        self.corners().map(|[x, _, z]| (*x, *z)).collect()
    }

    /// The outline of what the part has between two heights, empty when that is nothing.
    pub(super) fn between(&self, low: f64, high: f64) -> Vec<Point> {
        if self.low >= high || self.high <= low {
            return Vec::new();
        }
        let mut points = Vec::new();
        for [a, b, c] in &self.triangles {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if (low..=high).contains(&at(from, 1)) {
                    points.push((at(from, 0), at(from, 2)));
                }
                points.extend([low, high].iter().filter_map(|y| crossing(from, to, *y)));
            }
        }
        solid(&points)
    }

    pub(super) fn turned(&mut self, turn: Turn) {
        for corner in self.triangles.iter_mut().flatten() {
            *corner = turn.space(*corner);
        }
    }

    /// How much work a cut is.
    pub(super) fn size(&self) -> usize {
        self.triangles.len() * 3
    }

    /// All corners.
    pub(super) fn corners(&self) -> impl Iterator<Item = &[f64; 3]> {
        self.triangles.iter().flatten()
    }
}

/// Where the edge between two corners crosses the height `y`. A corner at `y` counts as under it, so that it is
/// met by the edge that goes up from it.
fn crossing(from: &[f64; 3], to: &[f64; 3], y: f64) -> Option<Point> {
    ((at(from, 1) <= y) != (at(to, 1) <= y)).then(|| {
        let part = (y - at(from, 1)) / (at(to, 1) - at(from, 1));
        let on = |axis| at(from, axis) + part * (at(to, axis) - at(from, axis));
        (on(0), on(2))
    })
}

/// The parts of the collision mesh: the selections `Component…`. A part with over half of its points in one
/// door selection is a door.
fn parts(
    mesh: &Mesh,
    points: &[[f64; 3]],
    doors: &BTreeMap<String, BTreeSet<u32>>,
    budget: &Budget,
) -> Result<Vec<Part>, TooMuchWork> {
    let mut parts = Vec::new();
    for s in &mesh.selections {
        let is_part = s
            .name
            .get(..9)
            .is_some_and(|start| start.eq_ignore_ascii_case("component"));
        if !is_part {
            continue;
        }
        // Before the copy: many parts can name the same triangles.
        budget.spend(s.triangles.len().saturating_mul(TRIANGLE_WORK))?;
        let used: BTreeSet<u32> = corners(mesh, &s.triangles).flatten().collect();
        let triangles: Vec<[[f64; 3]; 3]> = corners(mesh, &s.triangles)
            .filter_map(|[a, b, c]| {
                let point = |i: u32| points.get(usize::try_from(i).ok()?).copied();
                Some([point(a)?, point(b)?, point(c)?])
            })
            .collect();
        budget.spend(used.len().saturating_mul(doors.len()))?;
        if let Some((low, high)) = extent(triangles.iter().flatten()) {
            parts.push(Part {
                low: at(&low, 1),
                high: at(&high, 1),
                door: doors
                    .values()
                    .any(|door| 2 * used.iter().filter(|i| door.contains(i)).count() > used.len()),
                triangles,
            });
        }
    }
    Ok(parts)
}

/// A triangle of the floors.
pub(super) struct Tread {
    /// Seen from above, counter-clockwise.
    pub(super) plan: Vec<Point>,
    corner: [f64; 3],
    normal: [f64; 3],
    pub(super) low: f64,
    pub(super) high: f64,
}

impl Tread {
    /// The height at `p`, for a `p` near the triangle.
    pub(super) fn height(&self, p: Point) -> f64 {
        let [x, y, z] = self.corner;
        let [nx, ny, nz] = self.normal;
        (y - (nx * (p.0 - x) + nz * (p.1 - z)) / ny).clamp(self.low, self.high)
    }

    pub(super) fn turned(&mut self, turn: Turn) {
        for p in &mut self.plan {
            *p = turn.plane(*p);
        }
        self.corner = turn.space(self.corner);
        self.normal = turn.space(self.normal);
    }

    pub(super) fn is_level(&self) -> bool {
        let [x, y, z] = self.normal;
        y.abs() > LEVEL_NORMAL * x.hypot(y).hypot(z)
    }
}

/// The triangles of the floors that are seen from above.
fn road(mesh: &Mesh, points: &[[f64; 3]]) -> Vec<Tread> {
    let mut treads = Vec::new();
    for [a, b, c] in &mesh.triangles {
        let point = |i: &u32| points.get(usize::try_from(*i).ok()?).copied();
        let (Some(a), Some(b), Some(c)) = (point(a), point(b), point(c)) else {
            continue;
        };
        let plan = hull(&[(a[0], a[2]), (b[0], b[2]), (c[0], c[2])]);
        let [ux, uy, uz]: [f64; 3] = std::array::from_fn(|i| at(&b, i) - at(&a, i));
        let [vx, vy, vz]: [f64; 3] = std::array::from_fn(|i| at(&c, i) - at(&a, i));
        let normal = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
        if !plan.is_empty() && normal[1].abs() > 0.0 {
            treads.push(Tread {
                plan,
                corner: a,
                normal,
                low: a[1].min(b[1]).min(c[1]),
                high: a[1].max(b[1]).max(c[1]),
            });
        }
    }
    treads
}

#[cfg(test)]
mod tests {
    use super::super::meshes::{Mesh, Meshes, Selection};
    use super::{Budget, MAX_WORK, checked_shape};

    /// A block of 10 m x 3 m x 6 m as one part, with these floors.
    fn block(roadway: Option<Mesh>) -> Meshes {
        let positions = (0..8_u8)
            .map(|i| {
                let pick = |bit, high| if i & bit == 0 { 0.0 } else { high };
                [pick(1, 10.0), pick(2, 3.0), pick(4, 6.0)]
            })
            .collect();
        let faces = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let triangles: Vec<[u32; 3]> = faces
            .iter()
            .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
            .collect();
        let part = Selection::new("Component01", Vec::new(), (0..12).collect());
        Meshes::new(Mesh::new(positions, triangles, vec![part]), roadway, 0.0)
    }

    /// Floors of 10,000 triangles without a surface: they cost work and change nothing.
    fn floors() -> Mesh {
        Mesh::new(vec![[0.0; 3]], vec![[0; 3]; 10_000], Vec::new())
    }

    fn fits(meshes: &Meshes, work: u64) -> bool {
        checked_shape(meshes, &Budget::new(work)).is_ok()
    }

    #[test]
    fn the_work_for_the_floors_counts() {
        // the least work that the model without floors needs
        let (mut low, mut high) = (0, MAX_WORK);
        while low < high {
            let work = u64::midpoint(low, high);
            if fits(&block(None), work) {
                high = work;
            } else {
                low = work + 1;
            }
        }
        assert!(checked_shape(&block(None), &Budget::new(low)).is_ok_and(|s| s.is_some()));
        assert!(!fits(&block(Some(floors())), low + 10_000));
        assert!(fits(&block(Some(floors())), low + 1_000_000));
    }

    #[test]
    fn the_floors_of_what_is_no_building_cost_nothing() {
        let mut low = block(Some(floors()));
        for [_, y, _] in &mut low.collision.positions {
            *y /= 10.0;
        }
        assert!(checked_shape(&low, &Budget::new(10_000)).is_ok_and(|s| s.is_none()));
    }
}
