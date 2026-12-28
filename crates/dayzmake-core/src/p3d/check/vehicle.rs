//! The rules for the models that a player can drive or sit in.
//!
//! A vehicle of the game has the property `class` = `vehicle` in the Geometry LOD, the four points
//! of a get-in in the Memory LOD, a selection of each seat in a View Geometry LOD or in the
//! Geometry LOD, and a selection of each wheel to the slots of its config.
//!
//! The names of a vehicle depend on the config of the vehicle: a vehicle can use other names.
//! For that reason the rules need the profile [`Profile::Vehicle`], and the three findings about the
//! names are notes. The models of the game show that a name can be absent without a fault: the two
//! buses have no `seat_codriver`, and `offroad_02` has no axle.
//!
//! The slots of the wheels come from the config of the vehicle, so the rule needs the profile and
//! [`CheckOptions::wheel_slots`]. Each slot names a selection, and the faces of that selection in a
//! Fire Geometry LOD hold the wheel. A selection with points only holds no face, so the wheel has no
//! collision and the finding is an error.

use super::memory;
use super::names::property;
use super::{CheckOptions, Finding, Profile, Report, Severity};
use crate::p3d::{LOD, LodKind, P3D, Tagg};

/// The points of the Memory LOD for the driver and for the seat beside it.
const GET_IN: &[&str] = &[
    "pos_driver",
    "pos_driver_dir",
    "pos_codriver",
    "pos_codriver_dir",
];

/// The selections of the two seats of the front of a vehicle.
const SEATS: &[&str] = &["seat_driver", "seat_codriver"];

/// Whether the check tests the model as a vehicle.
fn is_vehicle(options: &CheckOptions) -> bool {
    options.profile == Some(Profile::Vehicle)
}

/// `"a"` or `"a", "b"`.
fn quoted(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether the LOD has a selection with this name and with a point in it.
fn has_selection(lod: &LOD, name: &str) -> bool {
    memory::selections(lod).any(|tagg| tagg.name.eq_ignore_ascii_case(name) && has_point(lod, tagg))
}

/// Whether a selection has a point: one of its weight bytes is not zero.
fn has_point(lod: &LOD, tagg: &Tagg) -> bool {
    memory::point_bytes(lod, tagg).any(|byte| byte != 0)
}

/// Adds the finding about the seats and the wheels of a vehicle. A name in one LOD of a kind counts
/// for all LODs of that kind, and a model without a View Geometry LOD and without a Geometry LOD has
/// no seat.
pub(super) fn check_model(model: &P3D, options: &CheckOptions, findings: &mut Vec<Finding>) {
    if !is_vehicle(options) {
        return;
    }
    seats(model, findings);
    if !options.wheel_slots.is_empty() {
        wheel_slots(model, options, findings);
    }
}

/// Adds the finding about the seats of a vehicle.
fn seats(model: &P3D, findings: &mut Vec<Finding>) {
    let seat_lods: Vec<&LOD> = model
        .lods
        .iter()
        .filter(|lod| matches!(lod.kind(), Some(LodKind::ViewGeometry | LodKind::Geometry)))
        .collect();
    if seat_lods.is_empty() {
        return;
    }
    let missing: Vec<&str> = SEATS
        .iter()
        .copied()
        .filter(|seat| !seat_lods.iter().any(|lod| has_selection(lod, seat)))
        .collect();
    if missing.is_empty() {
        return;
    }
    findings.push(Finding::new(
        Severity::Note,
        "model-vehicle-seat",
        format!(
            "no selection {} in View Geometry or Geometry",
            quoted(&missing)
        ),
    ));
}

/// Adds the finding about the wheel slots of a vehicle. A slot of the config names a selection of a
/// Fire Geometry LOD, and the faces of that selection hold the wheel. A selection with points only
/// holds no face, so the wheel has no collision.
fn wheel_slots(model: &P3D, options: &CheckOptions, findings: &mut Vec<Finding>) {
    let fire: Vec<&LOD> = model
        .lods
        .iter()
        .filter(|lod| lod.kind() == Some(LodKind::FireGeometry))
        .collect();
    let missing: Vec<&str> = options
        .wheel_slots
        .iter()
        .map(String::as_str)
        .filter(|slot| !fire.iter().any(|lod| holds_face(lod, slot)))
        .collect();
    if missing.is_empty() {
        return;
    }
    findings.push(Finding::new(
        Severity::Error,
        "model-vehicle-wheel-slot",
        format!(
            "no Fire Geometry selection with a face for wheel slot {}",
            quoted(&missing)
        ),
    ));
}

/// Whether a selection with this name has a face in the LOD.
fn holds_face(lod: &LOD, name: &str) -> bool {
    if lod.faces.is_empty() {
        return false;
    }
    memory::selections(lod)
        .filter(|tagg| tagg.name.eq_ignore_ascii_case(name))
        .any(|tagg| face_bytes(lod, tagg).any(|byte| byte != 0))
}

/// The weight bytes of the faces of a selection.
fn face_bytes<'a>(lod: &LOD, tagg: &'a Tagg) -> impl Iterator<Item = u8> + 'a {
    tagg.data
        .get(lod.points.len()..)
        .unwrap_or_default()
        .iter()
        .copied()
        .take(lod.faces.len())
}

/// Adds the finding of one LOD: the class in the Geometry LOD and the points of a get-in in the
/// Memory LOD.
pub(super) fn check_lod(lod: &LOD, options: &CheckOptions, report: &mut Report<'_>) {
    if !is_vehicle(options) {
        return;
    }
    match lod.kind() {
        Some(LodKind::Geometry) => class(lod, report),
        Some(LodKind::Memory) => get_in(lod, report),
        _ => {}
    }
}

/// The Geometry LOD names the class `vehicle`, and the case of the letters does not count.
fn class(lod: &LOD, report: &mut Report<'_>) {
    let named = property(lod, "class").is_some_and(|value| value.eq_ignore_ascii_case(b"vehicle"));
    if !named {
        report.add(
            Severity::Note,
            "model-vehicle-class",
            "the LOD has no property \"class\" = \"vehicle\"",
        );
    }
}

/// The Memory LOD has a point for each part of a get-in. An empty selection is no point.
fn get_in(lod: &LOD, report: &mut Report<'_>) {
    let missing: Vec<&str> = GET_IN
        .iter()
        .copied()
        .filter(|name| !has_selection(lod, name))
        .collect();
    if missing.is_empty() {
        return;
    }
    report.add(
        Severity::Note,
        "model-vehicle-get-in",
        format!("the LOD has no point {}", quoted(&missing)),
    );
}
