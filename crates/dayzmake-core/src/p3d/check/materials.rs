//! The faces of a collision LOD without a material.
//!
//! The game uses the material of a face for the surface that a bullet or a body touches: its
//! sound, its particles and how far it stops a bullet. A face without a material has no surface.
//!
//! Only a collision LOD has this rule. A visual LOD shows its faces, and its textures are the
//! matter of `build`.

use super::parts::{self, Mesh};
use super::{Report, Severity, count};
use crate::p3d::{LOD, LodKind, P3D};

/// The rule `model-no-surface-material`.
///
/// The finding in a Fire Geometry LOD is a warning. The game uses a Geometry LOD or a View
/// Geometry LOD for the hits only when the model has no Fire Geometry LOD with a face, so the
/// finding there is a note, and `has_fire_faces` takes it away. Most models of the game have no
/// material in the Geometry LOD, and a warning would be wrong for them.
pub(super) fn check(lod: &LOD, proxies: &[bool], has_fire_faces: bool, report: &mut Report<'_>) {
    let Some(kind) = lod.kind() else {
        return;
    };
    if !kind.is_collision() {
        return;
    }
    let severity = if kind == LodKind::FireGeometry {
        Severity::Warning
    } else if has_fire_faces {
        // The game uses these LODs for the hits only when no Fire Geometry LOD has a face.
        return;
    } else {
        Severity::Note
    };
    let mesh = Mesh::without(lod, proxies);
    let mut missing = 0usize;
    let mut first = None;
    for &face in &mesh.faces {
        if lod
            .faces
            .get(face)
            .is_some_and(|face| face.material.is_empty())
        {
            missing = missing.saturating_add(1);
            if first.is_none() {
                first = Some(face);
            }
        }
    }
    let Some(first) = first else {
        return;
    };
    report.add(
        severity,
        "model-no-surface-material",
        format!(
            "{missing} of {} {} no material; the first is face {first}",
            count(mesh.faces.len(), "face", "faces"),
            if missing == 1 { "has" } else { "have" }
        ),
    );
}

/// Whether a Fire Geometry LOD of the model has a face that is not the triangle of a proxy.
///
/// The game uses these LODs for the hits when the model has one of them with a face.
pub(super) fn has_fire_faces(model: &P3D) -> bool {
    model
        .lods
        .iter()
        .filter(|lod| lod.kind() == Some(LodKind::FireGeometry))
        .any(|lod| {
            !Mesh::without(lod, &parts::proxy_faces(lod))
                .faces
                .is_empty()
        })
}
