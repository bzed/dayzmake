//! The rules for the normals and the direction of the edges.

use std::collections::BTreeMap;

use super::parts::{self, Corner, Mesh};
use super::{Report, Severity, count};
use crate::p3d::{LOD, LodKind};

/// The rules from `model-normals-against-winding` to `model-edge-direction`, in the order of the
/// codes of the design. The rules for normals read visual LODs only: collision LODs often have one
/// dummy normal. A collision LOD gets the rule for edges only.
pub(super) fn check(lod: &LOD, proxies: &[bool], report: &mut Report<'_>) {
    let Some(kind) = lod.kind() else {
        return;
    };
    if kind != LodKind::Visual && !kind.is_collision() {
        return;
    }
    let mesh = Mesh::without(lod, proxies);
    if kind == LodKind::Visual {
        normals(&mesh, report);
    }
    // Sheets of a visual LOD often share points and run an edge the same way without a fault.
    let severity = if kind == LodKind::Visual {
        Severity::Note
    } else {
        Severity::Warning
    };
    edge_direction(&mesh, severity, report);
}

/// The set of the corner positions of a face, sorted.
fn corners(lod: &LOD, face: usize) -> Vec<Corner> {
    let mut corners: Vec<Corner> = lod
        .faces
        .get(face)
        .into_iter()
        .flat_map(|face| &face.vertices)
        .filter_map(|vertex| parts::corner(lod, vertex.point_index))
        .collect();
    corners.sort_unstable();
    corners.dedup();
    corners
}

/// Whether the normals of the corners of a face point to the same side as its winding. `None`
/// when the face cannot tell.
fn agrees(lod: &LOD, face: usize) -> Option<bool> {
    let area = parts::vector_area(lod, face);
    let mut sum = [0.0f64; 3];
    for vertex in &lod.faces.get(face)?.vertices {
        let at = usize::try_from(vertex.normal_index).ok()?;
        let &(x, y, z) = lod.face_normals.get(at)?;
        for (sum, value) in sum.iter_mut().zip([x, y, z]) {
            *sum += f64::from(value);
        }
    }
    // A zero or non-finite value on either side makes the product zero or non-finite.
    let dot: f64 = area.iter().zip(sum).map(|(a, b)| a * b).sum();
    (dot.is_finite() && dot.abs() > 0.0).then_some(dot > 0.0)
}

fn normals(mesh: &Mesh<'_>, report: &mut Report<'_>) {
    let lod = mesh.lod;
    // A face with a twin on the same corners, such as the other side of a sheet, does not vote:
    // the two often share their normals.
    let sets: Vec<Vec<Corner>> = mesh.faces.iter().map(|&face| corners(lod, face)).collect();
    let mut twins: BTreeMap<&[Corner], usize> = BTreeMap::new();
    for set in &sets {
        let twins = twins.entry(set).or_default();
        *twins = twins.saturating_add(1);
    }
    let mut voting = 0usize;
    let mut agreeing = 0usize;
    for (&face, set) in mesh.faces.iter().zip(&sets) {
        if twins.get(set.as_slice()) != Some(&1) {
            continue;
        }
        if let Some(agrees) = agrees(lod, face) {
            voting = voting.saturating_add(1);
            agreeing = agreeing.saturating_add(usize::from(agrees));
        }
    }
    if voting == 0 {
        return;
    }
    let share = format!("{agreeing} of {voting} faces agree with their normals");
    let tenths = agreeing.saturating_mul(10);
    if tenths < voting {
        report.add(
            Severity::Error,
            "model-normals-against-winding",
            format!(
                "{share}; the normals and the winding disagree, but this does not tell which \
                 one is wrong (model-part-inside-out tells about the winding)"
            ),
        );
    } else if tenths <= voting.saturating_mul(9) {
        report.add(Severity::Warning, "model-normals-mixed", share);
    }
}

/// Edges count by point index: sheets that only touch have no common direction.
fn edge_direction(mesh: &Mesh<'_>, severity: Severity, report: &mut Report<'_>) {
    let edges = parts::edges(mesh.lod, &mesh.faces, |vertex| Some(vertex.point_index));
    let mut same = 0usize;
    let mut first = None;
    for ((a, b), uses) in &edges {
        let one_way = matches!((uses.forward, uses.backward), (2, 0) | (0, 2));
        if a == b || !one_way {
            continue;
        }
        same = same.saturating_add(1);
        first = Some(first.map_or(uses.face, |face: usize| face.min(uses.face)));
    }
    if let Some(face) = first {
        let whose = if same == 1 { "its" } else { "their" };
        report.add(
            severity,
            "model-edge-direction",
            format!(
                "{} the same way in both of {whose} faces; the first is at face {face}",
                count(same, "edge runs", "edges run")
            ),
        );
    }
}
