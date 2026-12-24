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

/// The largest sum of points times triangles of the parts of a LOD that are tested.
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
pub(super) fn check(lod: &LOD, proxies: &[bool], report: &mut Report<'_>) {
    if !lod.kind().is_some_and(LodKind::is_collision) {
        return;
    }
    let mesh = Mesh::without(lod, proxies);
    components(&mesh, report);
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

#[derive(Default)]
struct Totals {
    /// Points times triangles of the parts that were tested.
    work: u64,
    /// The parts that are above the work limit.
    large: usize,
    /// The components that are above the limit of faces.
    skipped: usize,
    /// The components with more than one part, and the name of the first one.
    several: usize,
    first_several: Option<String>,
}

fn components(mesh: &Mesh<'_>, report: &mut Report<'_>) {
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
        component(mesh.lod, &tagg.name, &found, &mut totals, report);
    }

    let mut untested = Vec::new();
    if totals.large > 0 {
        untested.push(format!(
            "{} too large to test",
            count(totals.large, "closed part is", "closed parts are")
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
fn component(lod: &LOD, name: &str, parts: &[Part], totals: &mut Totals, report: &mut Report<'_>) {
    let mut worst: Option<(f64, usize)> = None;
    for part in parts.iter().filter(|part| part.closed) {
        // Once a part is above the limit, no other part is tested.
        if totals.large > 0 {
            totals.large = totals.large.saturating_add(1);
            continue;
        }
        let points = points(lod, part);
        let triangles: usize = part
            .faces
            .iter()
            .filter_map(|&face| lod.faces.get(face))
            .map(|face| face.vertices.len().saturating_sub(2))
            .sum();
        let work = u64::try_from(points.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(triangles).unwrap_or(u64::MAX))
            .saturating_add(totals.work);
        if work > WORK_LIMIT {
            totals.large = 1;
            continue;
        }
        totals.work = work;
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
/// triangle, when the distance is above the tolerance. `points` is from [`points`].
fn bent(lod: &LOD, part: &Part, points: &[[f64; 3]]) -> Option<(f64, usize)> {
    let origin = part
        .faces
        .first()
        .and_then(|&face| lod.faces.get(face))
        .and_then(|face| face.vertices.first())
        .and_then(|vertex| position(lod, vertex.point_index))?;
    let (mut min, mut max) = ([0.0f64; 3], [0.0f64; 3]);
    for point in points {
        for ((min, max), value) in min.iter_mut().zip(&mut max).zip(point) {
            *min = min.min(*value);
            *max = max.max(*value);
        }
    }
    let tolerance = TOLERANCE + TOLERANCE_SHARE * length(sub(max, min));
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
