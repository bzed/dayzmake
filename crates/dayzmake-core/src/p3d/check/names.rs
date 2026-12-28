//! The rules for the structure and the names of a LOD.

use std::collections::BTreeSet;

use super::{CheckOptions, Report, Severity};
use crate::error::printable;
use crate::p3d::{LOD, LodKind, TagData, Tagg};

/// The length from which other tools cut the name or the value of a property.
const LONG_PROPERTY: usize = 63;

/// The rules from `model-bad-tag` to `model-no-autocenter`, in the order of the codes of the design.
pub(super) fn check(lod: &LOD, proxies: &[bool], options: &CheckOptions, report: &mut Report<'_>) {
    bad_tags(lod, report);
    let kind = lod.kind();
    if kind.is_none() {
        report.add(
            Severity::Warning,
            "model-unknown-lod",
            "dayzmake does not know this LOD number",
        );
    }
    if kind != Some(LodKind::Geometry) {
        mass_outside_geometry(lod, report);
    }
    long_properties(lod, report);
    if lod.face_normals.len() > options.normals_budget {
        report.add(
            Severity::Warning,
            "model-normals-budget",
            format!(
                "the LOD has {} normals, more than {}",
                lod.face_normals.len(),
                options.normals_budget
            ),
        );
    }
    if kind == Some(LodKind::Visual) {
        vertex_budget(lod, proxies, options, report);
    }
    absolute_paths(lod, proxies, report);
    if kind == Some(LodKind::Geometry) && !has_property(lod, "autocenter") {
        report.add(
            Severity::Note,
            "model-no-autocenter",
            "the LOD has no property \"autocenter\"",
        );
    }
}

/// The active tags of the LOD with this name.
fn active<'a>(lod: &'a LOD, name: &'a str) -> impl Iterator<Item = &'a Tagg> {
    lod.taggs
        .iter()
        .filter(move |tagg| tagg.active != 0 && tagg.name == name)
}

/// The size of a named selection is a matter of `LOD::validate`, so this reads the other tags.
fn bad_tags(lod: &LOD, report: &mut Report<'_>) {
    let counts = lod.counts();
    let mut faults = lod.taggs.iter().enumerate().filter_map(|(index, tagg)| {
        // An inactive tag decodes to its raw bytes, so there is no need to copy them.
        if tagg.active == 0 || tagg.is_selection() {
            return None;
        }
        TagData::decode(tagg, counts)
            .err()
            .map(|error| (index, error))
    });
    let Some((index, error)) = faults.next() else {
        return;
    };
    let count = faults.count().saturating_add(1);
    let tags = if count == 1 { "tag does" } else { "tags do" };
    report.add(
        Severity::Warning,
        "model-bad-tag",
        format!("{count} {tags} not decode (the first is tag {index}): {error}"),
    );
}

fn mass_outside_geometry(lod: &LOD, report: &mut Report<'_>) {
    let mut tags = lod
        .taggs
        .iter()
        .enumerate()
        .filter(|(_, tagg)| tagg.active != 0 && tagg.name == "#Mass#");
    let Some((first, _)) = tags.next() else {
        return;
    };
    let count = tags.count().saturating_add(1);
    let tags = if count == 1 {
        format!("1 #Mass# tag (tag {first})")
    } else {
        format!("{count} #Mass# tags (the first is tag {first})")
    };
    report.add(
        Severity::Error,
        "model-mass-outside-geometry",
        format!("{tags}, but only the Geometry LOD can have a mass"),
    );
}

/// The bytes of a property field up to the first NUL.
fn until_nul(field: &[u8]) -> &[u8] {
    field.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// The raw name and value of each active `#Property#` tag of the correct size.
fn properties(lod: &LOD) -> impl Iterator<Item = (&[u8], &[u8])> {
    active(lod, "#Property#")
        .filter(|tagg| tagg.data.len() == 128)
        .filter_map(|tagg| tagg.data.split_at_checked(64))
        .map(|(name, value)| (until_nul(name), until_nul(value)))
}

/// The value of the property with this name, without regard to the case of the name.
pub(super) fn property<'a>(lod: &'a LOD, wanted: &str) -> Option<&'a [u8]> {
    properties(lod)
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted.as_bytes()))
        .map(|(_, value)| value)
}

fn has_property(lod: &LOD, wanted: &str) -> bool {
    property(lod, wanted).is_some()
}

fn long_properties(lod: &LOD, report: &mut Report<'_>) {
    let is_long = |bytes: &[u8]| bytes.len() >= LONG_PROPERTY;
    let mut long = properties(lod).filter(|(name, value)| is_long(name) || is_long(value));
    let Some((name, value)) = long.next() else {
        return;
    };
    let count = long.count().saturating_add(1);
    let properties = if count == 1 {
        "property has"
    } else {
        "properties have"
    };
    let lengths: Vec<String> = [("name", name), ("value", value)]
        .iter()
        .filter(|(_, bytes)| is_long(bytes))
        .map(|(what, bytes)| format!("the {what} has {} bytes", bytes.len()))
        .collect();
    report.add(
        Severity::Warning,
        "model-long-property",
        format!(
            "{count} {properties} a name or a value that other tools cut; the first is \"{}\": {}",
            printable(&String::from_utf8_lossy(name)),
            lengths.join(" and ")
        ),
    );
}

/// Whether `path` starts with a drive letter, as in `P:\`.
fn has_drive_letter(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

/// The triangle of a proxy does not count: it is not drawn.
fn absolute_paths(lod: &LOD, proxies: &[bool], report: &mut Report<'_>) {
    let faces = lod.faces.iter().enumerate();
    let mut found = faces.filter_map(|(index, face)| {
        if proxies.get(index) == Some(&true) {
            return None;
        }
        [&face.texture, &face.material]
            .into_iter()
            .find(|path| has_drive_letter(path))
            .map(|path| (index, path))
    });
    let Some((index, path)) = found.next() else {
        return;
    };
    let count = found.count().saturating_add(1);
    let faces = if count == 1 { "face has" } else { "faces have" };
    report.add(
        Severity::Warning,
        "model-absolute-path",
        format!(
            "{count} {faces} a path with a drive letter; the first is face {index}: \"{}\"",
            printable(path)
        ),
    );
}

/// The bits of a coordinate, with the two zeros equal.
fn without_zero_sign(value: f32) -> u32 {
    if value == 0.0 {
        0.0f32.to_bits()
    } else {
        value.to_bits()
    }
}

/// The rule `model-vertex-budget`. Only a visual LOD has it.
///
/// A vertex is a point with its normal and its UV. The game gives a visual LOD 16-bit indices, so
/// a LOD with more vertices than the budget cannot be drawn. Two faces that use the same point,
/// normal and UV use one vertex, and the UVs `-0.0` and `0.0` are the same. The triangle of a proxy
/// does not count, because the game does not draw it.
fn vertex_budget(lod: &LOD, proxies: &[bool], options: &CheckOptions, report: &mut Report<'_>) {
    let mut distinct: BTreeSet<(u32, u32, u32, u32)> = BTreeSet::new();
    for (index, face) in lod.faces.iter().enumerate() {
        if proxies.get(index) == Some(&true) {
            continue;
        }
        for vertex in &face.vertices {
            distinct.insert((
                vertex.point_index,
                vertex.normal_index,
                without_zero_sign(vertex.uv.0),
                without_zero_sign(vertex.uv.1),
            ));
        }
    }
    if distinct.len() > options.vertex_budget {
        report.add(
            Severity::Error,
            "model-vertex-budget",
            format!(
                "the LOD has {} distinct vertices (point, normal and UV), more than {}",
                distinct.len(),
                options.vertex_budget
            ),
        );
    }
}
