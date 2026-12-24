//! The rules for the form of components: convex, one part, and no very thin triangles.

use std::collections::BTreeSet;

use super::collision::{self, NO_AREA};
use super::parts::{self, Mesh, Part, cross, dot, length, position, sub};
use super::{Report, Severity, count};
use crate::error::printable;
use crate::p3d::{Face, LOD, LodKind, Tagg};

/// The largest distance of a point in front of a triangle, in metres, without the share of the
/// diagonal of the part.
const TOLERANCE: f64 = 0.001;

/// The share of the diagonal of a part that adds to [`TOLERANCE`].
const TOLERANCE_SHARE: f64 = 0.001;

/// The factor of the rounding of the coordinates in the tolerance of a triangle. A coordinate is
/// wrong by up to half of `f32::EPSILON` times the reach, a point by 0.87 times that product. Such
/// errors turn the plane of a triangle of the height `h` and move it by up to 1.8 times the
/// product times `diagonal / h` at the other end of the part. The factor 4 also covers the error of
/// the tested point.
const ROUNDING: f64 = 4.0;

/// The largest sum of points times triangles of the parts of a model that are tested.
const WORK_LIMIT: u64 = 200_000_000;

/// The components of a LOD can use each face this many times on the average, so that a file with
/// thousands of components on the same faces does not take a long time. Healthy components do not
/// share faces.
const FACE_USES: usize = 4;

/// The number of faces that the components of a small LOD can use.
const MIN_FACE_USES: usize = 100_000;

/// A triangle is very thin below this share of the square of its longest edge.
const THIN: f64 = 1e-4;

/// The rules `model-part-not-convex`, `model-component-parts` and `model-thin-face`. Only a
/// collision LOD has them.
pub(super) fn check(lod: &LOD, proxies: &[bool], work: &mut Work, report: &mut Report<'_>) {
    if !lod.kind().is_some_and(LodKind::is_collision) {
        return;
    }
    let mesh = Mesh::without(lod, proxies);
    components(&mesh, work, report);
    thin_faces(&mesh, report);
}

/// The faces of the selection.
fn selected(mesh: &Mesh<'_>, tagg: &Tagg) -> Vec<usize> {
    let points = mesh.lod.points.len();
    mesh.faces
        .iter()
        .copied()
        .filter(|&face| {
            tagg.data
                .get(points.saturating_add(face))
                .is_some_and(|&byte| byte != 0)
        })
        .collect()
}

/// The work of the test for convex parts, for all LODs of a model.
#[derive(Default)]
pub(super) struct Work {
    /// Points times triangles of the parts that were tested.
    used: u64,
    /// A part was above the work limit, so no other part is tested.
    reached: bool,
}

/// What the components of one LOD give.
#[derive(Default)]
struct Totals {
    /// The parts that were not tested because of the work limit.
    untested: usize,
    /// The components that are above the limit of faces.
    skipped: usize,
    /// The components with more than one part, and the name of the first one.
    several: usize,
    first_several: Option<String>,
}

fn components(mesh: &Mesh<'_>, work: &mut Work, report: &mut Report<'_>) {
    let mut totals = Totals::default();
    let mut faces_left = mesh
        .faces
        .len()
        .saturating_mul(FACE_USES)
        .max(MIN_FACE_USES);
    let named = mesh
        .lod
        .taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && collision::is_component(&tagg.name));
    for tagg in named {
        let faces = selected(mesh, tagg);
        let Some(left) = faces_left.checked_sub(faces.len()) else {
            faces_left = 0;
            totals.skipped = totals.skipped.saturating_add(1);
            continue;
        };
        faces_left = left;
        let found = parts::parts(&Mesh {
            lod: mesh.lod,
            faces,
        });
        if found.len() > 1 {
            totals.several = totals.several.saturating_add(1);
            totals
                .first_several
                .get_or_insert_with(|| tagg.name.clone());
        }
        component(mesh.lod, &tagg.name, &found, work, &mut totals, report);
    }

    let mut untested = Vec::new();
    if totals.untested > 0 {
        untested.push(format!(
            "{} not tested: the work limit is reached",
            count(totals.untested, "closed part is", "closed parts are")
        ));
    }
    if totals.skipped > 0 {
        untested.push(format!(
            "{} not tested: the components use too many faces more than once",
            count(totals.skipped, "component is", "components are")
        ));
    }
    if !untested.is_empty() {
        report.add(Severity::Note, "model-part-not-convex", untested.join("; "));
    }
    if let Some(first) = totals.first_several {
        report.add(
            Severity::Warning,
            "model-component-parts",
            format!(
                "{} more than one part; the first is \"{}\"",
                count(totals.several, "component has", "components have"),
                printable(&first)
            ),
        );
    }
}

/// Tests each closed part of a component alone.
fn component(
    lod: &LOD,
    name: &str,
    parts: &[Part],
    work: &mut Work,
    totals: &mut Totals,
    report: &mut Report<'_>,
) {
    let mut worst: Option<(f64, usize)> = None;
    for part in parts.iter().filter(|part| part.closed) {
        if work.reached {
            totals.untested = totals.untested.saturating_add(1);
            continue;
        }
        let points = points(lod, part);
        let triangles: usize = part
            .faces
            .iter()
            .filter_map(|&face| lod.faces.get(face))
            .map(|face| face.vertices.len().saturating_sub(2))
            .sum();
        let used = u64::try_from(points.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(triangles).unwrap_or(u64::MAX))
            .saturating_add(work.used);
        if used > WORK_LIMIT {
            work.reached = true;
            totals.untested = totals.untested.saturating_add(1);
            continue;
        }
        work.used = used;
        if let Some(found) = bent(lod, part, &points)
            && worst.is_none_or(|(distance, _)| found.0 > distance)
        {
            worst = Some(found);
        }
    }
    if let Some((distance, face)) = worst {
        report.add(
            Severity::Warning,
            "model-part-not-convex",
            format!(
                "{} is not convex: a point is {distance:.3} m in front of face {face}",
                printable(name)
            ),
        );
    }
}

/// The positions of the corners of a part, each one once, relative to its first corner.
fn points(lod: &LOD, part: &Part) -> Vec<[f64; 3]> {
    let mut seen = BTreeSet::new();
    let mut points = Vec::new();
    let mut origin = None;
    for face in part.faces.iter().filter_map(|&face| lod.faces.get(face)) {
        for vertex in &face.vertices {
            let new = parts::corner(lod, vertex.point_index).is_some_and(|key| seen.insert(key));
            if new && let Some(at) = position(lod, vertex.point_index) {
                let origin = *origin.get_or_insert(at);
                points.push(sub(at, origin));
            }
        }
    }
    points
}

/// The triangles of a face: the fan from its first corner.
fn triangles(lod: &LOD, face: &Face) -> impl Iterator<Item = [[f64; 3]; 3]> {
    let mut corners = face
        .vertices
        .iter()
        .filter_map(|vertex| position(lod, vertex.point_index));
    let first = corners.next();
    let mut before = corners.next();
    corners.filter_map(move |after| {
        let triangle = [first?, before?, after];
        before = Some(after);
        Some(triangle)
    })
}

/// The largest distance of a point in front of a triangle of the part, and the face of that
/// triangle, of the distances above the tolerance of their triangle. `points` is from [`points`].
///
/// The tolerance grows for a narrow triangle: the rounding of the file turns its plane, so that
/// small distances to it say nothing. It grows more for a part far from the origin. Near the origin
/// it still grows, because the reach is at least 1.
fn bent(lod: &LOD, part: &Part, points: &[[f64; 3]]) -> Option<(f64, usize)> {
    let origin = part
        .faces
        .first()
        .and_then(|&face| lod.faces.get(face))
        .and_then(|face| face.vertices.first())
        .and_then(|vertex| position(lod, vertex.point_index))?;
    let (mut min, mut max) = ([0.0f64; 3], [0.0f64; 3]);
    // The largest absolute coordinate, at least 1.
    let mut reach = 1.0f64;
    for point in points {
        for ((min, max), value) in min.iter_mut().zip(&mut max).zip(point) {
            *min = min.min(*value);
            *max = max.max(*value);
        }
        for (value, origin) in point.iter().zip(origin) {
            reach = reach.max((value + origin).abs());
        }
    }
    let diagonal = length(sub(max, min));
    let tolerance = TOLERANCE + TOLERANCE_SHARE * diagonal;
    let rounding = ROUNDING * f64::from(f32::EPSILON) * reach * diagonal;
    // The faces of a healthy part point in and its volume is negative.
    let out = if part.volume > 0.0 { 1.0 } else { -1.0 };
    let mut worst: Option<(f64, usize)> = None;
    for &index in &part.faces {
        let Some(face) = lod.faces.get(index) else {
            continue;
        };
        for [a, b, c] in triangles(lod, face) {
            let normal = cross(sub(b, a), sub(c, a));
            let size = length(normal);
            if size / 2.0 < NO_AREA {
                continue;
            }
            let longest = [sub(b, a), sub(c, b), sub(a, c)]
                .map(length)
                .into_iter()
                .fold(0.0, f64::max);
            // The height on the longest edge is twice the area, `size`, divided by that edge.
            let tolerance = tolerance + rounding * longest / size;
            let a = sub(a, origin);
            let distance = points
                .iter()
                .map(|&point| out * dot(normal, sub(point, a)) / size)
                .fold(0.0f64, f64::max);
            if distance > tolerance && worst.is_none_or(|(other, _)| distance > other) {
                worst = Some((distance, index));
            }
        }
    }
    worst
}

/// Whether the triangle has an area, but is very thin.
fn is_thin([a, b, c]: [[f64; 3]; 3]) -> bool {
    let area = length(cross(sub(b, a), sub(c, a))) / 2.0;
    let longest = [sub(b, a), sub(c, b), sub(a, c)]
        .into_iter()
        .map(|edge| dot(edge, edge))
        .fold(0.0, f64::max);
    area >= NO_AREA && area < THIN * longest
}

fn thin_faces(mesh: &Mesh<'_>, report: &mut Report<'_>) {
    let lod = mesh.lod;
    let mut thin = mesh.faces.iter().copied().filter(|&index| {
        parts::length(parts::vector_area(lod, index)) >= NO_AREA
            && lod
                .faces
                .get(index)
                .is_some_and(|face| triangles(lod, face).any(is_thin))
    });
    if let Some(face) = thin.next() {
        let faces = thin.count().saturating_add(1);
        report.add(
            Severity::Warning,
            "model-thin-face",
            format!(
                "{} a very thin triangle; the first is face {face}",
                count(faces, "face has", "faces have")
            ),
        );
    }
}
