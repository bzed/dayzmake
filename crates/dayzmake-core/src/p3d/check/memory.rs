//! The rules for the Memory LOD.

use std::collections::{BTreeMap, BTreeSet};

use super::parts::{Corner, Mesh, corner};
use super::{CheckOptions, Profile, Report, Severity, count};
use crate::error::printable;
use crate::p3d::{LOD, LodKind, P3D, Tagg};

/// The smallest height of `flag_mast_axis`, in metres.
const SHORT_AXIS: f64 = 0.1;

/// The rounding of the file, in metres: the heights 2.0 and 2.1 are 0.0999999 m apart.
const ROUNDING: f64 = 1e-5;

/// The axes with a rule of their own. They do not get `model-axis-no-direction`.
const OWN_RULES: &[&str] = &["flag_mast_axis"];

/// The selections of all visual LODs.
pub(super) struct Visuals {
    /// The model has a visual LOD.
    any: bool,
    /// The name of each selection in lower case, and whether it has a point in one of the LODs.
    selections: BTreeMap<String, bool>,
}

impl Visuals {
    pub(super) fn new(model: &P3D) -> Visuals {
        let mut visuals = Visuals {
            any: false,
            selections: BTreeMap::new(),
        };
        for lod in &model.lods {
            if lod.kind() != Some(LodKind::Visual) {
                continue;
            }
            visuals.any = true;
            for tagg in selections(lod) {
                let filled = point_bytes(lod, tagg).any(|byte| byte != 0);
                *visuals
                    .selections
                    .entry(tagg.name.to_ascii_lowercase())
                    .or_default() |= filled;
            }
        }
        visuals
    }
}

pub(super) fn selections(lod: &LOD) -> impl Iterator<Item = &Tagg> {
    lod.taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && tagg.is_selection())
}

/// The weight bytes of the points of a selection.
pub(super) fn point_bytes<'a>(lod: &LOD, tagg: &'a Tagg) -> impl Iterator<Item = u8> + 'a {
    tagg.data.iter().copied().take(lod.points.len())
}

/// The heights of the points of a selection.
fn heights<'a>(lod: &'a LOD, tagg: &'a Tagg) -> impl Iterator<Item = f32> + 'a {
    point_bytes(lod, tagg)
        .zip(&lod.points)
        .filter(|&(byte, _)| byte != 0)
        .map(|(_, point)| point.coords.1)
}

/// The corners of the points of a selection.
fn corners<'a>(lod: &'a LOD, tagg: &'a Tagg) -> impl Iterator<Item = Corner> + 'a {
    point_bytes(lod, tagg)
        .enumerate()
        .filter(|&(_, byte)| byte != 0)
        .filter_map(|(index, _)| u32::try_from(index).ok())
        .filter_map(|index| corner(lod, index))
}

/// The rules from `model-no-pos-center` to `model-axis-empty-selection`, in the order of the
/// codes of the design. Only a Memory LOD has them. A named point is a selection with a point.
pub(super) fn check(
    lod: &LOD,
    proxies: &[bool],
    visuals: &Visuals,
    options: &CheckOptions,
    report: &mut Report<'_>,
) {
    if lod.kind() != Some(LodKind::Memory) {
        return;
    }
    let filled = |tagg: &Tagg| point_bytes(lod, tagg).any(|byte| byte != 0);
    // For each name the first selection with a point, else the first selection.
    let mut named: BTreeMap<String, &Tagg> = BTreeMap::new();
    for tagg in selections(lod) {
        let first = named.entry(tagg.name.to_ascii_lowercase()).or_insert(tagg);
        if !filled(first) && filled(tagg) {
            *first = tagg;
        }
    }
    let has_point = |name: &str| named.get(name).is_some_and(|tagg| filled(tagg));

    if !has_point("pos center") {
        report.add(
            Severity::Note,
            "model-no-pos-center",
            "the LOD has no point \"pos center\"",
        );
    }
    let (min, max) = ("box_placing_min", "box_placing_max");
    if has_point(min) != has_point(max) {
        let (found, missing) = if has_point(min) {
            (min, max)
        } else {
            (max, min)
        };
        report.add(
            Severity::Warning,
            "model-box-placing",
            format!("the LOD has the point \"{found}\" but not \"{missing}\""),
        );
    }
    if let Some(tagg) = named.get("flag_mast_axis") {
        flag_mast_axis(lod, tagg, report);
    }
    no_direction(
        lod,
        &named,
        options.profile == Some(Profile::Vehicle),
        report,
    );
    let faces = Mesh::without(lod, proxies).faces.len();
    if faces > 0 {
        report.add(
            Severity::Warning,
            "model-memory-faces",
            format!(
                "the LOD has {}, but a Memory LOD has points only",
                count(faces, "face", "faces")
            ),
        );
    }
    if visuals.any {
        axes(lod, visuals, report);
    }
}

fn flag_mast_axis(lod: &LOD, tagg: &Tagg, report: &mut Report<'_>) {
    let mut heights = heights(lod, tagg);
    let (Some(a), Some(b), None) = (heights.next(), heights.next(), heights.next()) else {
        report.add(
            Severity::Error,
            "model-axis-points",
            format!(
                "\"flag_mast_axis\" has {}, not 2",
                count(self::heights(lod, tagg).count(), "point", "points")
            ),
        );
        return;
    };
    let height = (f64::from(a) - f64::from(b)).abs();
    if !height.is_finite() {
        report.add(
            Severity::Warning,
            "model-axis-short",
            "the coordinates of the points of \"flag_mast_axis\" are not finite",
        );
    } else if height < SHORT_AXIS - ROUNDING {
        report.add(
            Severity::Warning,
            "model-axis-short",
            format!(
                "the points of \"flag_mast_axis\" are {height:.3} m apart in y, less than 0.1 m"
            ),
        );
    }
}

/// An axis is a direction: its points are at two different places.
///
/// The rule uses the selection of the axis that `named` has, and it does not need a visual LOD. A
/// wheel of a vehicle turns around its axis, so an axle with fewer than two points is a warning
/// there, and it is apart from the other axes.
fn no_direction(
    lod: &LOD,
    named: &BTreeMap<String, &Tagg>,
    vehicle: bool,
    report: &mut Report<'_>,
) {
    let mut seen = BTreeSet::new();
    let mut few = Vec::new();
    let mut axles = Vec::new();
    let mut one_place = Vec::new();
    for tagg in selections(lod) {
        let lower = tagg.name.to_ascii_lowercase();
        if !lower.ends_with("_axis") || lower == "_axis" || OWN_RULES.contains(&lower.as_str()) {
            continue;
        }
        if !seen.insert(lower.clone()) {
            continue;
        }
        let Some(axis) = named.get(&lower) else {
            continue;
        };
        let mut points = corners(lod, axis);
        let Some(first) = points.next() else {
            few.push(&axis.name);
            continue;
        };
        let mut at_least_two = false;
        let mut same = true;
        for point in points {
            at_least_two = true;
            if point != first {
                same = false;
            }
        }
        if !at_least_two {
            if vehicle && is_wheel_axis(&lower) {
                axles.push(&axis.name);
            } else {
                few.push(&axis.name);
            }
        } else if same {
            one_place.push(&axis.name);
        }
    }
    for (names, severity, one, many) in [
        (
            few,
            Severity::Note,
            "axis has fewer than two points",
            "axes have fewer than two points",
        ),
        (
            axles,
            Severity::Warning,
            "axis has fewer than two points",
            "axes have fewer than two points",
        ),
        (
            one_place,
            Severity::Warning,
            "axis has all points at one place",
            "axes have all points at one place",
        ),
    ] {
        if let Some(first) = names.first() {
            report.add(
                severity,
                "model-axis-no-direction",
                format!(
                    "{}; the first is \"{}\"",
                    count(names.len(), one, many),
                    printable(first)
                ),
            );
        }
    }
}

/// Whether the name (lower case) is `wheel_<digits>_<digits>_axis`: the axle of a wheel.
fn is_wheel_axis(lower: &str) -> bool {
    let Some(rest) = lower
        .strip_prefix("wheel_")
        .and_then(|rest| rest.strip_suffix("_axis"))
    else {
        return false;
    };
    let mut parts = rest.split('_');
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    digits(first) && digits(second)
}

/// A selection `<name>_axis` of the Memory LOD goes with a selection `<name>` of the visual LODs.
fn axes(lod: &LOD, visuals: &Visuals, report: &mut Report<'_>) {
    let mut seen = BTreeSet::new();
    let mut without = Vec::new();
    let mut empty = Vec::new();
    for tagg in selections(lod) {
        let lower = tagg.name.to_ascii_lowercase();
        let Some(part) = lower.strip_suffix("_axis").filter(|part| !part.is_empty()) else {
            continue;
        };
        let part = part.to_owned();
        if !seen.insert(lower) {
            continue;
        }
        match visuals.selections.get(&part) {
            None => without.push(&tagg.name),
            Some(false) => empty.push(&tagg.name),
            Some(true) => {}
        }
    }
    for (names, code, one, many) in [
        (
            without,
            "model-axis-without-selection",
            "axis has no selection of its name in a visual LOD",
            "axes have no selection of their name in a visual LOD",
        ),
        (
            empty,
            "model-axis-empty-selection",
            "axis has a selection without points in the visual LODs",
            "axes have a selection without points in the visual LODs",
        ),
    ] {
        if let Some(first) = names.first() {
            report.add(
                Severity::Warning,
                code,
                format!(
                    "{}; the first is \"{}\"",
                    count(names.len(), one, many),
                    printable(first)
                ),
            );
        }
    }
}
