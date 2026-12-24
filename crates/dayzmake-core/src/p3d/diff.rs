//! The differences between two MLOD models.
//!
//! [`diff`] lists what is different. With the default tolerance 0, the list is empty if and only if
//! [`P3D::write`] gives the same bytes for both models. (This statement is about each model that
//! [`P3D::write`] accepts.)
//!
//! LODs pair by the bits of their resolution number. LODs with the same number pair in file order.
//! A tag pairs by its name. A `#Property#` tag of 128 bytes pairs also by the name of the property,
//! and a `#UVSet#` tag of 4 or more bytes also by the number of the UV set. Equal tags pair in file
//! order. The `active` byte of a tag is not part of this key.
//!
//! Two values are equal when their bits are equal. With a tolerance above 0, they are also equal
//! when they differ by not more than the tolerance. The tolerance applies to each component of
//! points, normals, UVs, masses and the points of animation frames. It does not apply to the time
//! of a frame, to the resolution number or to the unused fourth corner of a triangle.
//!
//! When two LODs have a different number of points, normals or faces, the elements of that list are
//! not compared. The tags whose size depends on that number are then not compared. This also
//! applies to UV sets when the number of face corners differs. A pair with an inactive tag is
//! compared in all cases, and a tag that is only in one model is still in the list.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use super::{Face, LOD, LodCounts, P3D, TagData, Tagg, Vertex, Weights};
use crate::error::printable;

/// The size of the name field of a `#Property#` tag, and also of its value field.
const PROPERTY_FIELD: usize = 64;

/// The options of [`diff`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct DiffOptions {
    /// The largest difference of two values that are equal, see the [module](self). The default
    /// is 0.0. A tolerance of 0.0 or less, or NaN, compares the bits.
    pub tolerance: f32,
}

impl DiffOptions {
    /// Creates options with this tolerance.
    #[must_use]
    pub fn new(tolerance: f32) -> Self {
        DiffOptions { tolerance }
    }
}

/// One difference between two models.
///
/// It shows as `LOD 1 (Geometry): points: 1 of 4 differ, at most 0.25 m, first 2: (1, 1, 0) !=
/// (1, 1.25, 0)`. The value of model `a` is at the left of `!=`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Difference {
    /// What is different: `version`, `lod-only-in-a`, `lod-only-in-b`, `lod-order`, `lod-header`
    /// (versions and flags), `point-count`, `points`, `point-flags`, `normal-count`, `normals`,
    /// `face-count`, `corners` (corner count, point or normal index), `uvs`, `spare-corner`,
    /// `face-flags`, `textures`, `materials`, `property`, `mass`, `selection` (also `#Selected#`,
    /// `#Lock#` and `#Hide#`), `uv-set`, `tag` or `tag-order`.
    ///
    /// A LOD has at most one difference of each kind. Only `property`, `selection`, `uv-set` and
    /// `tag` can occur for each pair of tags.
    pub what: &'static str,
    /// The index of the LOD in model `a`, from 0.
    pub lod_a: Option<usize>,
    /// The index of the LOD in model `b`, from 0.
    pub lod_b: Option<usize>,
    /// The name of the LOD, see [`LOD::name`](crate::p3d::LOD::name).
    pub lod_name: Option<String>,
    /// The details. Text from the files is safe to print.
    pub message: String,
}

impl Difference {
    /// Creates a difference without a LOD.
    #[must_use]
    pub fn new(what: &'static str, message: impl Into<String>) -> Difference {
        Difference {
            what,
            lod_a: None,
            lod_b: None,
            lod_name: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(lod) = self.lod_a.or(self.lod_b) {
            write!(f, "LOD {lod}")?;
            if let Some(name) = &self.lod_name {
                write!(f, " ({})", printable(name))?;
            }
            f.write_str(": ")?;
        }
        write!(f, "{}: {}", self.what, printable(&self.message))
    }
}

/// The differences between model `a` and model `b`.
///
/// `version` and `lod-order` come first. Then the differences of the LODs follow in the order of
/// the LODs of `a`, and the LODs that are only in `b` come last, in their order.
///
/// The list is empty if the models are equal, see the [module](self). The time grows with the size
/// of the models, times the logarithm of the number of tags and LODs.
#[must_use]
pub fn diff(a: &P3D, b: &P3D, options: &DiffOptions) -> Vec<Difference> {
    let mut out = Vec::new();
    if a.version != b.version {
        let message = format!("{} != {}", a.version, b.version);
        out.push(Difference::new("version", message));
    }
    let lods = Pairing::new(
        a.lods.iter().map(|lod| lod.resolution.to_bits()),
        b.lods.iter().map(|lod| lod.resolution.to_bits()),
    );
    if let Some((in_a, in_b)) = lods.out_of_order() {
        let message = format!(
            "the LODs come in another order; the first is LOD {in_a} of a, which is LOD {in_b} of b"
        );
        let mut difference = Difference::new("lod-order", message);
        difference.lod_a = Some(in_a);
        difference.lod_b = Some(in_b);
        difference.lod_name = a.lods.get(in_a).map(LOD::name);
        out.push(difference);
    }
    let mut pairs = lods.pairs.iter().peekable();
    for (index, lod) in a.lods.iter().enumerate() {
        let Some(&(in_a, in_b)) = pairs.next_if(|pair| pair.0 == index) else {
            let mut difference = only_in_one("lod-only-in-a", lod);
            difference.lod_a = Some(index);
            out.push(difference);
            continue;
        };
        if let Some(lod_b) = b.lods.get(in_b) {
            let mut report = Report {
                out: &mut out,
                indices: (in_a, in_b),
                lod,
                mass_reported: false,
            };
            compare_lods(lod, lod_b, options.tolerance, &mut report);
        }
    }
    for &index in &lods.only_b {
        if let Some(lod) = b.lods.get(index) {
            let mut difference = only_in_one("lod-only-in-b", lod);
            difference.lod_b = Some(index);
            out.push(difference);
        }
    }
    out
}

/// The difference of a LOD that has no partner, without its index.
fn only_in_one(what: &'static str, lod: &LOD) -> Difference {
    let message = format!("{} points, {} faces", lod.points.len(), lod.faces.len());
    let mut difference = Difference::new(what, message);
    difference.lod_name = Some(lod.name());
    difference
}

/// Which items of two lists belong together: equal keys, in the order of the lists.
struct Pairing {
    /// The indices in `a` and `b`, in the order of `a`.
    pairs: Vec<(usize, usize)>,
    only_a: Vec<usize>,
    only_b: Vec<usize>,
}

impl Pairing {
    fn new<K: Ord>(a: impl Iterator<Item = K>, b: impl Iterator<Item = K>) -> Pairing {
        let mut free: BTreeMap<K, VecDeque<usize>> = BTreeMap::new();
        let mut in_b = 0;
        for (index, key) in b.enumerate() {
            free.entry(key).or_default().push_back(index);
            in_b += 1;
        }
        let mut pairs = Vec::new();
        let mut only_a = Vec::new();
        let mut paired = vec![false; in_b];
        for (index, key) in a.enumerate() {
            match free.get_mut(&key).and_then(VecDeque::pop_front) {
                Some(other) => {
                    pairs.push((index, other));
                    if let Some(taken) = paired.get_mut(other) {
                        *taken = true;
                    }
                }
                None => only_a.push(index),
            }
        }
        let only_b = paired
            .iter()
            .enumerate()
            .filter(|&(_, &taken)| !taken)
            .map(|(index, _)| index)
            .collect();
        Pairing {
            pairs,
            only_a,
            only_b,
        }
    }

    /// The first pair that comes before an earlier pair in `b`.
    fn out_of_order(&self) -> Option<(usize, usize)> {
        let mut last = 0;
        self.pairs.iter().copied().find(|&(_, in_b)| {
            let before = in_b < last;
            last = last.max(in_b);
            before
        })
    }
}

/// Adds the differences of one pair of LODs.
struct Report<'a> {
    out: &'a mut Vec<Difference>,
    indices: (usize, usize),
    /// The LOD of model `a`.
    lod: &'a LOD,
    mass_reported: bool,
}

impl Report<'_> {
    fn add(&mut self, what: &'static str, message: impl Into<String>) {
        // There can be several `#Mass#` tags, but a LOD has one `mass` difference.
        if what == "mass" && std::mem::replace(&mut self.mass_reported, true) {
            return;
        }
        let mut difference = Difference::new(what, message);
        difference.lod_a = Some(self.indices.0);
        difference.lod_b = Some(self.indices.1);
        difference.lod_name = Some(self.lod.name());
        self.out.push(difference);
    }

    fn add_some(&mut self, what: &'static str, message: Option<String>) {
        if let Some(message) = message {
            self.add(what, message);
        }
    }
}

/// The sizes of the lists of two LODs that agree, or do not.
#[derive(Clone, Copy)]
struct Sizes {
    a: LodCounts,
    b: LodCounts,
    normals: (usize, usize),
}

fn compare_lods(a: &LOD, b: &LOD, tolerance: f32, report: &mut Report<'_>) {
    let header = |lod: &LOD| (lod.version_major, lod.version_minor, lod.flags);
    if header(a) != header(b) {
        let show = |(major, minor, flags)| format!("version {major}.{minor}, flags {flags}");
        report.add(
            "lod-header",
            format!("{} != {}", show(header(a)), show(header(b))),
        );
    }
    let sizes = Sizes {
        a: a.counts(),
        b: b.counts(),
        normals: (a.face_normals.len(), b.face_normals.len()),
    };
    for (what, count_a, count_b) in [
        ("point-count", sizes.a.points, sizes.b.points),
        ("normal-count", sizes.normals.0, sizes.normals.1),
        ("face-count", sizes.a.faces, sizes.b.faces),
    ] {
        if count_a != count_b {
            report.add(what, format!("{count_a} != {count_b}"));
        }
    }
    if sizes.a.points == sizes.b.points {
        let points = a.points.iter().zip(&b.points).enumerate();
        let coords = |(x, y, z): (f32, f32, f32)| [x, y, z];
        report.add_some(
            "points",
            floats(
                points
                    .clone()
                    .map(|(i, (a, b))| (i, coords(a.coords), coords(b.coords))),
                tolerance,
                " m",
            ),
        );
        report.add_some(
            "point-flags",
            values(
                points.map(|(i, (a, b))| (i, a.flags, b.flags)),
                u32::to_string,
            ),
        );
    }
    if sizes.normals.0 == sizes.normals.1 {
        let normals = a.face_normals.iter().zip(&b.face_normals).enumerate();
        report.add_some(
            "normals",
            floats(
                normals.map(|(i, (&a, &b))| (i, [a.0, a.1, a.2], [b.0, b.1, b.2])),
                tolerance,
                "",
            ),
        );
    }
    if sizes.a.faces == sizes.b.faces {
        compare_faces(&a.faces, &b.faces, tolerance, report);
    }
    compare_tags(a, b, sizes, tolerance, report);
}

fn compare_faces(a: &[Face], b: &[Face], tolerance: f32, report: &mut Report<'_>) {
    let faces = a
        .iter()
        .zip(b)
        .enumerate()
        .map(|(i, (a, b))| (FaceAt(i), a, b));
    let corners = |face: &Face| -> Vec<(u32, u32)> {
        face.vertices
            .iter()
            .map(|v| (v.point_index, v.normal_index))
            .collect()
    };
    report.add_some(
        "corners",
        values(
            faces.clone().map(|(i, a, b)| (i, corners(a), corners(b))),
            |corners| {
                let corners: Vec<String> = corners
                    .iter()
                    .map(|(point, normal)| format!("{point}/{normal}"))
                    .collect();
                format!("point/normal {}", corners.join(" "))
            },
        ),
    );
    // The corners of two faces with different corner counts do not belong together.
    let same_shape = faces
        .clone()
        .filter(|(_, a, b)| a.vertices.len() == b.vertices.len());
    report.add_some(
        "uvs",
        floats(
            same_shape.clone().flat_map(|(face, a, b)| {
                a.vertices
                    .iter()
                    .zip(&b.vertices)
                    .enumerate()
                    .map(move |(j, (a, b))| (Corner(face.0, j), [a.uv.0, a.uv.1], [b.uv.0, b.uv.1]))
            }),
            tolerance,
            "",
        ),
    );
    // `Face::write` writes a zero corner for a triangle without a spare corner.
    let spare = |face: &Face| {
        let zero = Vertex::new();
        let v = face.spare_vertex.as_ref().unwrap_or(&zero);
        let uv = [v.uv.0.to_bits(), v.uv.1.to_bits()];
        (v.point_index, v.normal_index, uv)
    };
    report.add_some(
        "spare-corner",
        values(
            same_shape
                .filter(|(_, a, _)| a.vertices.len() == 3)
                .map(|(i, a, b)| (i, spare(a), spare(b))),
            |&(point, normal, uv)| {
                let [u, v] = uv.map(|bits| exact(f32::from_bits(bits)));
                format!("point {point}, normal {normal}, uv ({u}, {v})")
            },
        ),
    );
    report.add_some(
        "face-flags",
        values(
            faces.clone().map(|(i, a, b)| (i, a.flags, b.flags)),
            u32::to_string,
        ),
    );
    let text = |text: &&str| format!("\"{}\"", printable(text));
    report.add_some(
        "textures",
        values(
            faces
                .clone()
                .map(|(i, a, b)| (i, a.texture.as_str(), b.texture.as_str())),
            text,
        ),
    );
    report.add_some(
        "materials",
        values(
            faces.map(|(i, a, b)| (i, a.material.as_str(), b.material.as_str())),
            text,
        ),
    );
}

/// The label of a face.
#[derive(Clone, Copy)]
struct FaceAt(usize);

impl fmt::Display for FaceAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "face {}", self.0)
    }
}

/// A corner of a face.
struct Corner(usize, usize);

impl fmt::Display for Corner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "face {} corner {}", self.0, self.1)
    }
}

/// A float with the bits of a NaN, which all print the same.
fn exact(value: f32) -> String {
    if value.is_nan() {
        format!("NaN {:#010x}", value.to_bits())
    } else {
        value.to_string()
    }
}

/// The message for the items `(label, a, b)` that are not equal. `show` gives the text of a value.
fn values<L: fmt::Display, T: PartialEq>(
    items: impl Iterator<Item = (L, T, T)>,
    show: impl Fn(&T) -> String,
) -> Option<String> {
    let (mut total, mut count) = (0usize, 0usize);
    let mut first = None;
    for (label, a, b) in items {
        total = total.saturating_add(1);
        if a != b {
            count = count.saturating_add(1);
            first.get_or_insert_with(|| format!("{label}: {} != {}", show(&a), show(&b)));
        }
    }
    first.map(|first| format!("{count} of {total} differ, first {first}"))
}

fn equal(a: f32, b: f32, tolerance: f32) -> bool {
    a.to_bits() == b.to_bits() || (tolerance > 0.0 && (a - b).abs() <= tolerance)
}

/// The message for the items `(label, a, b)` of `N` floats that are not equal within the
/// tolerance. It gives the largest distance between the two values.
fn floats<L: fmt::Display, const N: usize>(
    items: impl Iterator<Item = (L, [f32; N], [f32; N])>,
    tolerance: f32,
    unit: &str,
) -> Option<String> {
    let (mut total, mut count) = (0usize, 0usize);
    let mut first = None;
    let mut largest: Option<f32> = None;
    for (label, a, b) in items {
        total = total.saturating_add(1);
        if a.iter().zip(b).all(|(&a, b)| equal(a, b, tolerance)) {
            continue;
        }
        count = count.saturating_add(1);
        let distance = a
            .iter()
            .zip(b)
            // Equal infinities have no distance.
            .filter(|&(&a, b)| a.to_bits() != b.to_bits())
            .fold(0.0f32, |sum, (&a, b)| sum.hypot(a - b));
        if !distance.is_nan() {
            largest = Some(largest.map_or(distance, |old| old.max(distance)));
        }
        first.get_or_insert_with(|| {
            let show = |value: [f32; N]| {
                let parts = value.map(|v| v.to_string()).join(", ");
                if N == 1 { parts } else { format!("({parts})") }
            };
            let (a_text, b_text) = (show(a), show(b));
            let note = if a_text == b_text {
                " (other bits)"
            } else {
                ""
            };
            format!("{label}: {a_text} != {b_text}{note}")
        });
    }
    let most = largest.map_or_else(String::new, |d| format!(", at most {d}{unit}"));
    first.map(|first| format!("{count} of {total} differ{most}, first {first}"))
}

/// The key that pairs two tags.
fn key(tag: &Tagg) -> (&str, Option<&[u8]>) {
    let part = match tag.name.as_str() {
        "#Property#" if tag.data.len() == 2 * PROPERTY_FIELD => {
            tag.data.get(..PROPERTY_FIELD).map(until_nul)
        }
        "#UVSet#" => tag.data.get(..4),
        _ => None,
    };
    (&tag.name, part)
}

fn until_nul(field: &[u8]) -> &[u8] {
    field.split(|&byte| byte == 0).next().unwrap_or(field)
}

/// The text of the value of a `#Property#` tag, as bytes.
fn value_field(tag: &Tagg) -> Option<&[u8]> {
    tag.data.get(PROPERTY_FIELD..).map(until_nul)
}

/// The [`Difference::what`] of a tag with this name.
fn kind_of(name: &str) -> &'static str {
    match name {
        "#Property#" => "property",
        "#Mass#" => "mass",
        "#UVSet#" => "uv-set",
        "#Selected#" | "#Lock#" | "#Hide#" => "selection",
        _ if name.starts_with('#') => "tag",
        _ => "selection",
    }
}

/// A tag in a message.
fn label(tag: &Tagg) -> String {
    match key(tag) {
        ("#Property#", Some(name)) => {
            format!("property \"{}\"", printable(&String::from_utf8_lossy(name)))
        }
        ("#UVSet#", Some(id)) => match <[u8; 4]>::try_from(id) {
            Ok(id) => format!("UV set {}", u32::from_le_bytes(id)),
            Err(_) => "UV set".to_string(),
        },
        (name, _) => format!("\"{}\"", printable(name)),
    }
}

/// Whether the size of a tag with this name fits both LODs, as far as their counts say.
fn comparable(name: &str, Sizes { a, b, .. }: Sizes) -> bool {
    let points = a.points == b.points;
    let faces = a.faces == b.faces;
    match kind_of(name) {
        "selection" => points && faces,
        "mass" => points,
        "uv-set" => faces && a.corners == b.corners,
        _ => name != "#Animation#" || points,
    }
}

/// The [`Difference::what`] of a tag that is only in one model.
fn kind_of_only(tag: &Tagg) -> &'static str {
    if tag.active == 0 {
        "tag"
    } else {
        kind_of(&tag.name)
    }
}

fn compare_tags(a: &LOD, b: &LOD, sizes: Sizes, tolerance: f32, report: &mut Report<'_>) {
    let tags = Pairing::new(a.taggs.iter().map(key), b.taggs.iter().map(key));
    let mut only_a = tags.only_a.iter().copied().peekable();
    let mut pairs = tags.pairs.iter().copied().peekable();
    // In the order of the tags of `a`.
    for (index, tag) in a.taggs.iter().enumerate() {
        if only_a.next_if_eq(&index).is_some() {
            report.add(kind_of_only(tag), format!("{} is only in a", label(tag)));
        } else if let Some((_, in_b)) = pairs.next_if(|&(in_a, _)| in_a == index)
            && let Some(other) = b.taggs.get(in_b)
            && (tag.active != other.active || tag.data != other.data)
            // the size of an inactive tag does not depend on the counts
            && (tag.active == 0 || other.active == 0 || comparable(&tag.name, sizes))
        {
            compare_pair(tag, other, sizes, tolerance, report);
        }
    }
    for tag in tags.only_b.iter().filter_map(|&index| b.taggs.get(index)) {
        report.add(kind_of_only(tag), format!("{} is only in b", label(tag)));
    }
    if let Some((in_a, in_b)) = tags.out_of_order()
        && let Some(tag) = a.taggs.get(in_a)
    {
        report.add(
            "tag-order",
            format!(
                "the tags come in another order; the first is {}, tag {in_a} of a and tag {in_b} of b",
                label(tag)
            ),
        );
    }
}

/// The message for two tags whose bytes are compared.
fn bytes_differ(a: &Tagg, b: &Tagg) -> String {
    let differ = a.data.iter().zip(&b.data).position(|(a, b)| a != b);
    let first = differ.unwrap_or_else(|| a.data.len().min(b.data.len()));
    format!(
        "{}: the bytes differ ({} and {} bytes, first at byte {first})",
        label(a),
        a.data.len(),
        b.data.len(),
    )
}

/// Compares two tags with the same key, of which the `active` byte or the data differ.
fn compare_pair(a: &Tagg, b: &Tagg, sizes: Sizes, tolerance: f32, report: &mut Report<'_>) {
    // The active byte changes what the data means, so the data is then not decoded.
    if a.active != b.active {
        let mut message = format!(
            "{}: the active byte is {} in a and {} in b",
            label(a),
            a.active,
            b.active
        );
        if a.data != b.data {
            message.push_str("; the bytes differ too");
        }
        report.add("tag", message);
        return;
    }
    if a.active == 0 {
        report.add("tag", bytes_differ(a, b));
        return;
    }
    let decoded = (TagData::decode(a, sizes.a), TagData::decode(b, sizes.b));
    match decoded {
        (
            Ok(TagData::Property { value, .. }),
            Ok(TagData::Property {
                value: other_value, ..
            }),
        ) => {
            let what = if value_field(a) == value_field(b) {
                "the bytes after the text differ".to_string()
            } else if value == other_value {
                "the value differs in bytes that are not UTF-8".to_string()
            } else {
                format!(
                    "value \"{}\" != \"{}\"",
                    printable(&value),
                    printable(&other_value)
                )
            };
            report.add("property", format!("{}: {what}", label(a)));
        }
        (Ok(TagData::Mass(masses)), Ok(TagData::Mass(others))) => {
            let items = masses.iter().zip(&others).enumerate();
            report.add_some(
                "mass",
                floats(items.map(|(i, (&a, &b))| (i, [a], [b])), tolerance, " kg"),
            );
        }
        (Ok(TagData::SharpEdges(edges)), Ok(TagData::SharpEdges(others))) => {
            let message = if edges.len() == others.len() {
                let items = edges.iter().zip(&others).enumerate();
                values(items.map(|(i, (&a, &b))| (i, a, b)), |&[from, to]| {
                    format!("({from}, {to})")
                })
            } else {
                Some(format!("{} != {} edges", edges.len(), others.len()))
            };
            report.add_some("tag", message.map(|m| format!("{}: {m}", label(a))));
        }
        (Ok(TagData::UvSet { uvs, .. }), Ok(TagData::UvSet { uvs: others, .. })) => {
            let items = uvs.iter().zip(&others).enumerate();
            let message = floats(
                items.map(|(i, (&a, &b))| (i, [a.0, a.1], [b.0, b.1])),
                tolerance,
                "",
            );
            report.add_some("uv-set", message.map(|m| format!("{}: {m}", label(a))));
        }
        (
            Ok(TagData::Animation { time, points }),
            Ok(TagData::Animation {
                time: other_time,
                points: others,
            }),
        ) => {
            let time = (time.to_bits() != other_time.to_bits())
                .then(|| format!("time {} != {}", exact(time), exact(other_time)));
            let items = points.iter().zip(&others).enumerate();
            let moved = floats(
                items.map(|(i, (&a, &b))| (i, [a.0, a.1, a.2], [b.0, b.1, b.2])),
                tolerance,
                " m",
            )
            .map(|m| format!("points: {m}"));
            let parts: Vec<String> = [time, moved].into_iter().flatten().collect();
            if !parts.is_empty() {
                report.add("tag", format!("{}: {}", label(a), parts.join("; ")));
            }
        }
        (Ok(TagData::Weights(weights)), Ok(TagData::Weights(others))) => {
            report.add("selection", selection(&label(a), &weights, &others));
        }
        // Unknown tags, and tags whose size is wrong.
        _ => report.add("tag", bytes_differ(a, b)),
    }
}

fn selection(label: &str, a: &Weights, b: &Weights) -> String {
    let count = |a: &[u8], b: &[u8]| {
        let (mut added, mut removed, mut weight) = (0usize, 0usize, 0usize);
        for (&a, &b) in a.iter().zip(b) {
            let counter = match (a, b) {
                _ if a == b => continue,
                (0, _) => &mut added,
                (_, 0) => &mut removed,
                _ => &mut weight,
            };
            *counter = counter.saturating_add(1);
        }
        format!("{added} added, {removed} removed, {weight} with another weight")
    };
    format!(
        "{label}: points: {}; faces: {}",
        count(&a.points, &b.points),
        count(&a.faces, &b.faces)
    )
}
