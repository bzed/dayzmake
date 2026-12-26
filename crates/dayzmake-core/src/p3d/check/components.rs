//! The parts of the components of a collision LOD.
//!
//! A component is a selection `Component` and a number. The parts of a component are the parts of
//! the faces of its own selection alone. Two components can share faces, and a LOD can have many
//! components, so the work has a limit.

use super::collision;
use super::parts::{self, Mesh, Part};
use crate::p3d::Tagg;

/// The components of a LOD can use each face this many times on the average, so that a file with
/// thousands of components on the same faces does not take a long time. Healthy components do not
/// share faces.
const FACE_USES: usize = 4;

/// The number of faces that the components of a small LOD can use.
const MIN_FACE_USES: usize = 100_000;

/// The parts of one component.
pub(super) struct Component {
    /// The name of its selection.
    pub name: String,
    /// The parts of the faces of its selection alone, in the order of the mesh.
    pub parts: Vec<Part>,
}

/// The parts of each `ComponentNN` alone, and the number of components above the limit of faces.
pub(super) fn components(mesh: &Mesh<'_>) -> (Vec<Component>, usize) {
    let mut found = Vec::new();
    let mut skipped = 0usize;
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
            skipped = skipped.saturating_add(1);
            continue;
        };
        faces_left = left;
        found.push(Component {
            name: tagg.name.clone(),
            parts: parts::parts(&Mesh {
                lod: mesh.lod,
                faces,
            }),
        });
    }
    (found, skipped)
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
