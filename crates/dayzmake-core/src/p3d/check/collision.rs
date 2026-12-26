//! The rules for collision geometry.

use std::collections::BTreeSet;

use super::components::Component;
use super::parts::{self, Mesh, Part};
use super::{Report, Severity, count};
use crate::error::printable;
use crate::p3d::{LOD, LodKind};

/// A face whose area is below this value, in square metres, has no area.
pub(super) const NO_AREA: f64 = 5e-9;

/// The rules from `model-no-component` to `model-part-inside-out`, in the order of the codes of
/// the design. A visual LOD gets the last one only. `components` is from
/// [`components`](super::components).
pub(super) fn check(
    lod: &LOD,
    proxies: &[bool],
    components: &[Component],
    report: &mut Report<'_>,
) {
    let Some(kind) = lod.kind() else {
        return;
    };
    let collision = kind.is_collision();
    if !collision && kind != LodKind::Visual {
        return;
    }
    let mesh = Mesh::without(lod, proxies);
    let parts = parts::parts(&mesh);
    if collision {
        component_selections(&mesh, &parts, report);
        open_edges(&mesh, report);
        degenerate_faces(&mesh, report);
    }
    inside_out(&mesh, &parts, components, collision, report);
}

/// Whether `name` is `component` and then zero or more other characters, in any case. Gives the
/// other characters.
fn after_component(name: &str) -> Option<&str> {
    let (prefix, rest) = name.split_at_checked("component".len())?;
    prefix.eq_ignore_ascii_case("component").then_some(rest)
}

pub(super) fn is_component(name: &str) -> bool {
    after_component(name)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

fn component_selections(mesh: &Mesh<'_>, parts: &[Part], report: &mut Report<'_>) {
    // A LOD without faces has no component rules.
    if mesh.faces.is_empty() {
        return;
    }
    let lod = mesh.lod;
    let named: Vec<_> = lod
        .taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && after_component(&tagg.name).is_some())
        .collect();
    let Some(first) = named.first() else {
        report.add(
            Severity::Error,
            "model-no-component",
            format!(
                "{} and no selection \"Component01\", \"Component02\" and so on",
                count(mesh.faces.len(), "face", "faces")
            ),
        );
        return;
    };
    if !named.iter().any(|tagg| is_component(&tagg.name)) {
        report.add(
            Severity::Warning,
            "model-component-name",
            format!(
                "no selection is \"Component\" and a number; {} \"component\", the first is \"{}\"",
                count(named.len(), "name starts with", "names start with"),
                printable(&first.name)
            ),
        );
        return;
    }

    // Each selection is read once. An active selection has one byte for each point and face.
    let mut point_covered = vec![false; lod.points.len()];
    let mut face_covered = vec![false; lod.faces.len()];
    for tagg in named.iter().filter(|tagg| is_component(&tagg.name)) {
        let covered = point_covered.iter_mut().chain(face_covered.iter_mut());
        for (covered, &byte) in covered.zip(&tagg.data) {
            *covered |= byte != 0;
        }
    }
    let point = |index: u32| usize::try_from(index).ok();
    let is_covered = |index: u32| point(index).and_then(|at| point_covered.get(at)) == Some(&true);
    let face_is = |face: usize| face_covered.get(face) == Some(&true);
    let corners = |face: usize| {
        lod.faces
            .get(face)
            .map(|face| face.vertices.as_slice())
            .unwrap_or_default()
    };

    let mut reported = vec![false; lod.faces.len()];
    let mut alone = 0usize;
    let mut first_alone = None;
    for part in parts.iter().filter(|part| part.closed) {
        let touched = part
            .faces
            .iter()
            .any(|&face| face_is(face) || corners(face).iter().any(|v| is_covered(v.point_index)));
        if touched {
            continue;
        }
        alone = alone.saturating_add(1);
        first_alone = first_alone.or_else(|| part.faces.first().copied());
        for &face in &part.faces {
            if let Some(reported) = reported.get_mut(face) {
                *reported = true;
            }
        }
    }
    if let Some(face) = first_alone {
        report.add(
            Severity::Error,
            "model-part-without-component",
            format!(
                "{} in no component; the first has face {face}",
                count(alone, "closed part is", "closed parts are")
            ),
        );
    }

    let mut uncovered = mesh.faces.iter().copied().filter(|&face| {
        reported.get(face) != Some(&true)
            && (!face_is(face) || corners(face).iter().any(|v| !is_covered(v.point_index)))
    });
    if let Some(face) = uncovered.next() {
        let faces = uncovered.count().saturating_add(1);
        report.add(
            Severity::Warning,
            "model-face-without-component",
            format!(
                "{} not fully in a component; the first is face {face}",
                count(faces, "face is", "faces are")
            ),
        );
    }
}

fn open_edges(mesh: &Mesh<'_>, report: &mut Report<'_>) {
    let lod = mesh.lod;
    let edges = parts::edges(lod, &mesh.faces, |vertex| {
        parts::corner(lod, vertex.point_index)
    });
    let mut open = 0usize;
    let mut first = None;
    for ((a, b), uses) in &edges {
        // This counts the uses of an edge, not the faces: a face `[A, B, B]` uses A-B twice.
        // An edge from a corner to itself is not an edge.
        if a == b || uses.forward.saturating_add(uses.backward) % 2 == 0 {
            continue;
        }
        open = open.saturating_add(1);
        first = Some(first.map_or(uses.face, |face: usize| face.min(uses.face)));
    }
    if let Some(face) = first {
        report.add(
            Severity::Warning,
            "model-open-edges",
            format!(
                "{} an odd number of faces; the first is at face {face}",
                count(open, "edge has", "edges have")
            ),
        );
    }
}

fn degenerate_faces(mesh: &Mesh<'_>, report: &mut Report<'_>) {
    let mut flat = mesh
        .faces
        .iter()
        .copied()
        .filter(|&face| parts::length(parts::vector_area(mesh.lod, face)) < NO_AREA);
    if let Some(face) = flat.next() {
        let faces = flat.count().saturating_add(1);
        report.add(
            Severity::Warning,
            "model-degenerate-face",
            format!(
                "{} no area; the first is face {face}",
                count(faces, "face has", "faces have")
            ),
        );
    }
}

/// One solid: a closed part, and the component that holds it, if one does.
struct Solid<'a> {
    /// The name of the component of the part, or `None` if no component holds it.
    component: Option<&'a str>,
    part: &'a Part,
}

/// The faces of a solid point in, so the signed volume of a healthy part is negative.
///
/// The solids of a collision LOD are the closed parts of each component and the closed parts of the
/// faces that remain. The volume of a part is a sum, so a turned part that
/// touches a healthy one cancels it in the whole mesh; each component is tested alone, so that
/// this does not hide the turned part. Components that share faces can leave an open remainder, so
/// a turned part of the whole mesh is a solid too when none of its own solids is turned.
fn inside_out(
    mesh: &Mesh<'_>,
    parts: &[Part],
    components: &[Component],
    collision: bool,
    report: &mut Report<'_>,
) {
    let mut solids: Vec<Solid<'_>> = Vec::new();
    // Two components can use the same faces, so a part counts one time.
    let mut counted: BTreeSet<&[usize]> = BTreeSet::new();
    let mut covered: BTreeSet<usize> = BTreeSet::new();
    for component in components {
        for part in component.parts.iter().filter(|part| part.closed) {
            covered.extend(part.faces.iter().copied());
            if counted.insert(part.faces.as_slice()) {
                solids.push(Solid {
                    component: Some(&component.name),
                    part,
                });
            }
        }
    }
    let remaining = if covered.is_empty() {
        Vec::new()
    } else {
        parts::parts(&Mesh {
            lod: mesh.lod,
            faces: mesh
                .faces
                .iter()
                .copied()
                .filter(|face| !covered.contains(face))
                .collect(),
        })
    };
    let others = if covered.is_empty() {
        parts
    } else {
        &remaining
    };
    for part in others.iter().filter(|part| part.closed) {
        solids.push(Solid {
            component: None,
            part,
        });
    }
    if !covered.is_empty() {
        let turned: BTreeSet<usize> = solids
            .iter()
            .filter(|solid| solid.part.volume > 0.0)
            .filter_map(|solid| solid.part.faces.first().copied())
            .collect();
        for part in parts.iter().filter(|part| part.closed && part.volume > 0.0) {
            if !part.faces.iter().any(|face| turned.contains(face)) {
                solids.push(Solid {
                    component: None,
                    part,
                });
            }
        }
    }
    solids.sort_by_key(|solid| solid.part.faces.first().copied().unwrap_or(usize::MAX));

    let mut turned = solids.iter().filter(|solid| solid.part.volume > 0.0);
    let Some(first) = turned.next() else {
        return;
    };
    let Some(&face) = first.part.faces.first() else {
        return;
    };
    let turned = turned.count().saturating_add(1);
    let all = turned == solids.len();
    let severity = match (collision, all) {
        (true, true) => Severity::Error,
        (true, false) | (false, true) => Severity::Warning,
        (false, false) => Severity::Note,
    };
    let first = match first.component {
        Some(name) => format!("the first, in \"{}\", has face {face}", printable(name)),
        None => format!("the first has face {face}"),
    };
    report.add(
        severity,
        "model-part-inside-out",
        format!(
            "{turned} of {} {} inside out; {first}",
            count(solids.len(), "closed part", "closed parts"),
            if turned == 1 { "is" } else { "are" }
        ),
    );
}
