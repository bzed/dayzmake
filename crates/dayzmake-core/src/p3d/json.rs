//! The JSON form of an MLOD model, for scripts in any language (feature `p3d-json`).
//!
//! [`to_json`] writes a model and [`from_json`] reads it. For each model that [`P3D::write`]
//! accepts and that is in the two limits, `write` gives the same bytes before and after the two
//! calls.
//!
//! [`to_json_with`] writes some LODs, or the model without its proxies, as [`ExportOptions`] say.
//! Such an export is partial: its text has `"partial": true` and the `index` of each LOD, and
//! [`from_json`] refuses it.
//!
//! The limits are 256 MiB of MLOD data and [`MAX_JSON_BYTES`] of text. Both functions refuse a
//! larger model or text. So [`from_json`] reads each text that [`to_json`] gives.
//!
//! # The format
//!
//! ```json
//! {"format": "dayzmake-mlod", "format_version": 1, "version": 257,
//!  "lods": [{"resolution": 1.0, "name": "Resolution 1", "version": [28, 256], "flags": 0,
//!    "points": [[0.0, 0.0, 0.0, 0]], "normals": [[0.0, 0.0, -1.0]],
//!    "faces": [{"corners": [[0, 0, 0.0, 0.0], [0, 0, 1.0, 0.0], [0, 0, 0.0, 1.0]],
//!               "flags": 0, "texture": "", "material": "", "spare": null}],
//!    "tags": [{"property": ["autocenter", "0"]}, {"mass": [1.0]}, {"sharp_edges": [[0, 0]]},
//!             {"uv_set": {"id": 0, "uvs": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]}},
//!             {"animation": {"time": 0.0, "points": [[0.0, 0.0, 0.0]]}},
//!             {"selection": {"name": "Component01", "points": [[0, 1]], "faces": [[0, 1]]}},
//!             {"raw": {"name": "#X#", "active": 1, "hex": "00ff"}}]}]}
//! ```
//!
//! - A point is x, y, z and its flags. A corner is the index of its point, the index of its
//!   normal, u and v.
//! - `spare` is the unused fourth corner of a triangle. It can be missing.
//! - `name` of a LOD is for the reader of the file. [`from_json`] ignores it. It can be missing.
//! - An entry of a selection is an index and its weight byte (see [`Weights`]). The tags
//!   `#Selected#`, `#Lock#` and `#Hide#` are selections too.
//! - A tag has a typed form only if it is active (the active byte is 1) and if the typed form
//!   gives the same bytes. Each other tag is `raw`, with its bytes in hexadecimal.
//! - A number that is not finite is a string with its bits, for example `"0x7fc00000"`.
//! - `index` is the index of the LOD in the whole model. Only a partial export has it, and
//!   [`from_json`] ignores it.
//! - `partial` is `true` in a partial export, and [`from_json`] refuses such a text. A whole
//!   export does not have the field.
//!
//! All other fields are necessary, and an unknown field is an error. [`to_json`] puts each LOD on
//! its own line.
//!
//! [`Weights`]: super::Weights

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;
use std::io::{self, Error, ErrorKind, Write};
use std::marker::PhantomData;
use std::ops::Range;

use serde::de::value::MapAccessDeserializer;
use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use super::{Face, LOD, LodCounts, P3D, Point, TagData, Tagg, Vertex, invalid, shown};
use crate::error::printable;
use crate::measure::MAX_MODEL_BYTES;

/// The most bytes of the JSON text of a model: 512 MiB.
pub const MAX_JSON_BYTES: usize = 1 << 29;

const FORMAT: &str = "dayzmake-mlod";
const FORMAT_VERSION: u32 = 1;

/// The reason why [`from_json`] refuses a partial export.
const PARTIAL: &str = "this is a partial export; import needs an export with all LODs and proxies";

/// The most characters of a message of the JSON parser that an error shows.
const MESSAGE_CHARS: usize = 200;

/// The longest JSON text of a quoted number: its 10 characters as `\u` escapes, and the quotes.
const MAX_QUOTED_NUMBER: usize = 62;

/// The bytes of the MLOD header.
const FILE_BYTES: u64 = 12;
/// The bytes of a LOD without content: its header, "TAGG", the end tag and the resolution.
const LOD_BYTES: u64 = 28 + 4 + 17 + 4;
const POINT_BYTES: u64 = 16;
const NORMAL_BYTES: u64 = 12;
/// A face without its names: 4 corners, its flags, the count and two NULs.
const FACE_BYTES: u64 = 74;
/// A tag without its name and data: the active byte, the NUL of the name and the size.
const TAG_BYTES: u64 = 6;

/// An `f32` with the same bits after a round trip: a JSON number, or the bits as a string if the
/// value is not finite.
#[derive(Clone, Copy)]
struct Num(f32);

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() {
            serializer.serialize_f32(self.0)
        } else {
            serializer.collect_str(&format_args!("0x{:08x}", self.0.to_bits()))
        }
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The text of the value: `str::parse` rounds it to the nearest `f32` in one step.
        let text = <&RawValue>::deserialize(deserializer)?.get();
        let value = if text.starts_with('"') {
            // A long string is never a number, so it is not copied to decode its escapes.
            Some(text)
                .filter(|text| text.len() <= MAX_QUOTED_NUMBER)
                .and_then(|text| serde_json::from_str::<String>(text).ok())
                .as_deref()
                .and_then(|string| string.strip_prefix("0x"))
                .filter(|hex| hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .map(f32::from_bits)
                .filter(|value| !value.is_finite())
        } else {
            text.parse::<f32>().ok().filter(|value| value.is_finite())
        };
        value.map(Num).ok_or_else(|| {
            de::Error::custom(
                "not a number that fits in 32 bits, and not \"0x\" with the 8 digits of a value \
                 that is not finite",
            )
        })
    }
}

/// A `T` that is a JSON object. Without it, `serde` also takes an array for a structure.
struct Obj<T>(T);

impl<T: Serialize> Serialize for Obj<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Obj<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjVisitor<T> {
            type Value = Obj<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Obj<T>, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Obj)
            }
        }

        deserializer.deserialize_map(ObjVisitor(PhantomData))
    }
}

// The writer: it reads the model through iterators, so it holds no copy of a LOD.

/// The items of an iterator as a JSON array.
struct Seq<I>(I);

impl<I> Serialize for Seq<I>
where
    I: Iterator + Clone,
    I::Item: Serialize,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.clone())
    }
}

/// Bytes as pairs of hexadecimal digits.
struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl Serialize for Hex<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Serialize)]
struct LodOut<'a, P: Serialize, N: Serialize, F: Serialize, T: Serialize> {
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    resolution: Num,
    name: &'a str,
    version: [u32; 2],
    flags: u32,
    points: P,
    normals: N,
    faces: F,
    tags: T,
}

type Corner = (u32, u32, Num, Num);

#[derive(Serialize)]
struct FaceOut<'a, C: Serialize> {
    corners: C,
    flags: u32,
    texture: &'a str,
    material: &'a str,
    spare: Option<Corner>,
}

fn corner(vertex: &Vertex) -> Corner {
    (
        vertex.point_index,
        vertex.normal_index,
        Num(vertex.uv.0),
        Num(vertex.uv.1),
    )
}

/// A tag in its typed form, or raw.
struct TagOut<'a> {
    tagg: &'a Tagg,
    counts: LodCounts,
}

#[derive(Serialize)]
struct UvSetOut<U: Serialize> {
    id: u32,
    uvs: U,
}

#[derive(Serialize)]
struct AnimationOut<P: Serialize> {
    time: Num,
    points: P,
}

#[derive(Serialize)]
struct SelectionOut<'a, E: Serialize> {
    name: &'a str,
    points: E,
    faces: E,
}

#[derive(Serialize)]
struct RawOut<'a> {
    name: &'a str,
    active: u8,
    hex: Hex<'a>,
}

/// The decoded form of `tagg`, if it is active and the typed form gives the same bytes.
fn typed(tagg: &Tagg, counts: LodCounts) -> Option<TagData> {
    if tagg.active != 1 {
        return None;
    }
    // A tag that does not decode or does not encode stays raw, so the errors are not necessary.
    let data = TagData::decode(tagg, counts).ok()?;
    (data.encode().ok()? == tagg.data).then_some(data)
}

/// The index and the byte of each member of a selection.
fn entries(bytes: &[u8]) -> impl Iterator<Item = (usize, u8)> + Clone + '_ {
    bytes
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, byte)| byte != 0)
}

impl Serialize for TagOut<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        macro_rules! variant {
            ($name:literal, $value:expr) => {
                serializer.serialize_newtype_variant("Tag", 0, $name, $value)
            };
        }
        match typed(self.tagg, self.counts) {
            Some(TagData::Property { name, value }) => variant!("property", &(name, value)),
            Some(TagData::Mass(masses)) => {
                variant!("mass", &Seq(masses.iter().map(|&mass| Num(mass))))
            }
            Some(TagData::SharpEdges(edges)) => variant!("sharp_edges", &edges),
            Some(TagData::UvSet { id, uvs }) => {
                let uvs = Seq(uvs.iter().map(|&(u, v)| [Num(u), Num(v)]));
                variant!("uv_set", &UvSetOut { id, uvs })
            }
            Some(TagData::Animation { time, points }) => {
                let points = Seq(points.iter().map(|&(x, y, z)| [Num(x), Num(y), Num(z)]));
                let time = Num(time);
                variant!("animation", &AnimationOut { time, points })
            }
            Some(TagData::Weights(weights)) => variant!(
                "selection",
                &SelectionOut {
                    name: &self.tagg.name,
                    points: Seq(entries(&weights.points)),
                    faces: Seq(entries(&weights.faces)),
                }
            ),
            Some(TagData::Other(_)) | None => variant!(
                "raw",
                &RawOut {
                    name: &self.tagg.name,
                    active: self.tagg.active,
                    hex: Hex(&self.tagg.data),
                }
            ),
        }
    }
}

fn write_lod<W: Write>(out: W, lod: &LOD, index: Option<usize>) -> serde_json::Result<()> {
    let counts = lod.counts();
    let lod_out = LodOut {
        index,
        resolution: Num(lod.resolution),
        name: &lod.name(),
        version: [lod.version_major, lod.version_minor],
        flags: lod.flags,
        points: Seq(lod.points.iter().map(|point| {
            let (x, y, z) = point.coords;
            (Num(x), Num(y), Num(z), point.flags)
        })),
        normals: Seq(lod
            .face_normals
            .iter()
            .map(|&(x, y, z)| [Num(x), Num(y), Num(z)])),
        faces: Seq(lod.faces.iter().map(|face| FaceOut {
            corners: Seq(face.vertices.iter().map(corner)),
            flags: face.flags,
            texture: &face.texture,
            material: &face.material,
            spare: face.spare_vertex.as_ref().map(corner),
        })),
        tags: Seq(lod.taggs.iter().map(move |tagg| TagOut { tagg, counts })),
    };
    serde_json::to_writer(out, &lod_out)
}

/// A buffer that takes at most `limit` bytes.
pub(super) struct Bounded {
    pub(super) text: Vec<u8>,
    pub(super) limit: usize,
}

impl Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let length = self
            .text
            .len()
            .checked_add(bytes.len())
            .filter(|&length| length <= self.limit)
            .ok_or_else(|| {
                invalid(format!(
                    "the JSON of the model has more than {} bytes",
                    self.limit
                ))
            })?;
        if length > self.text.capacity() {
            // Grow by doubling, but not above the limit.
            let capacity = self.text.capacity().saturating_mul(2);
            let capacity = capacity.clamp(length, self.limit);
            self.text.reserve_exact(capacity - self.text.len());
        }
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a JSON export writes.
///
/// [`ExportOptions::new`] writes the whole model, with its proxies. A text of such an export is
/// one that [`from_json`] reads.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ExportOptions {
    /// The LODs to write, by the index of each in the model; [`None`] writes all LODs.
    ///
    /// The LODs go in the order of the file, also if this list has another order, and an index
    /// that is here twice counts one time. An export of some LODs is partial, also if the list
    /// has all of them.
    pub lods: Option<Vec<usize>>,
    /// Whether the export writes the proxies: their faces, their selections, and the points that
    /// nothing else uses, see [`LOD::without_proxies`].
    ///
    /// An export without the proxies is partial.
    pub proxies: bool,
}

impl ExportOptions {
    /// All LODs, with their proxies.
    #[must_use]
    pub fn new() -> Self {
        ExportOptions {
            lods: None,
            proxies: true,
        }
    }
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions::new()
    }
}

/// Writes `model` as JSON, see the [module](self) for the format.
///
/// This is [`to_json_with`] with [`ExportOptions::new`], so the text has all LODs and their
/// proxies.
///
/// # Errors
///
/// Returns an error of kind `InvalidData` if [`P3D::write`] refuses the model, if the model has
/// more than 256 MiB of MLOD data, or if the text would have more than [`MAX_JSON_BYTES`].
pub fn to_json(model: &P3D) -> Result<String, Error> {
    to_json_with(model, &ExportOptions::new())
}

/// Writes the LODs and the proxies that `options` names, see the [module](self) for the format.
///
/// An export of some LODs, or without the proxies, is partial: its text has `"partial": true`
/// after `version`, and each LOD has its `index` in front. [`from_json`] refuses such a text.
/// The text of a whole export is the one of [`to_json`], byte for byte.
///
/// Only the LODs that the export writes count for the limits.
///
/// # Errors
///
/// Returns an error of kind `InvalidInput` if `options.lods` has an index that the model has not.
/// Returns an error of kind `InvalidData` if [`P3D::write`] refuses a LOD that the export writes,
/// if that LOD cannot be written without its proxies (see [`LOD::without_proxies`]), if the LODs
/// have more than 256 MiB of MLOD data, or if the text would have more than [`MAX_JSON_BYTES`].
pub fn to_json_with(model: &P3D, options: &ExportOptions) -> Result<String, Error> {
    to_json_within(model, options, MAX_JSON_BYTES)
}

/// The LODs that an export writes, with the index of each in the file, in the order of the file.
fn exported<'a>(model: &'a P3D, options: &ExportOptions) -> Result<Vec<(usize, &'a LOD)>, Error> {
    let Some(lods) = &options.lods else {
        return Ok(model.lods.iter().enumerate().collect());
    };
    let mut wanted = vec![false; model.lods.len()];
    for &index in lods {
        let slot = wanted.get_mut(index).ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidInput,
                format!("the model has no LOD {index}, it has {}", model.lods.len()),
            )
        })?;
        *slot = true;
    }
    Ok(model
        .lods
        .iter()
        .enumerate()
        .filter(|(index, _)| wanted.get(*index) == Some(&true))
        .collect())
}

/// The LODs that an export writes, without their proxies if the options say so, ready to write.
fn prepared<'a>(
    model: &'a P3D,
    options: &ExportOptions,
) -> Result<Vec<(usize, Cow<'a, LOD>)>, Error> {
    let mut lods = Vec::new();
    for (index, lod) in exported(model, options)? {
        lod.validate(index)?;
        let lod = if options.proxies {
            Cow::Borrowed(lod)
        } else {
            Cow::Owned(lod.without_proxies()?)
        };
        lods.push((index, lod));
    }
    Ok(lods)
}

fn to_json_within(model: &P3D, options: &ExportOptions, limit: usize) -> Result<String, Error> {
    let lods = prepared(model, options)?;
    check_size(total_size(lods.iter().map(|(_, lod)| lod.as_ref())))?;
    let partial = options.lods.is_some() || !options.proxies;

    let mut out = Bounded {
        text: Vec::new(),
        limit,
    };
    write!(
        out,
        "{{\"format\":\"{FORMAT}\",\"format_version\":{FORMAT_VERSION},\"version\":{}",
        model.version
    )?;
    if partial {
        out.write_all(b",\"partial\":true")?;
    }
    out.write_all(b",\"lods\":[")?;
    for (at, (index, lod)) in lods.iter().enumerate() {
        out.write_all(if at == 0 { b"\n" } else { b",\n" })?;
        // The error of the buffer comes back with its kind.
        write_lod(&mut out, lod, partial.then_some(*index)).map_err(Error::from)?;
    }
    if !lods.is_empty() {
        out.write_all(b"\n")?;
    }
    out.write_all(b"]}\n")?;
    String::from_utf8(out.text).map_err(|e| invalid(e.to_string()))
}

pub(super) fn check_size(size: Option<u64>) -> Result<(), Error> {
    match size {
        Some(size) if size <= MAX_MODEL_BYTES => Ok(()),
        _ => Err(invalid(too_large())),
    }
}

fn too_large() -> String {
    format!("the model has more than {MAX_MODEL_BYTES} bytes as MLOD")
}

/// The size of these LODs as MLOD, with the header of the file. `None` on overflow.
fn total_size<'a>(lods: impl IntoIterator<Item = &'a LOD>) -> Option<u64> {
    lods.into_iter()
        .try_fold(FILE_BYTES, |sum, lod| sum.checked_add(lod_size(lod)?))
}

/// The size of one LOD as MLOD. `None` on overflow.
pub(super) fn lod_size(lod: &LOD) -> Option<u64> {
    let many = |count: usize, size: u64| u64::try_from(count).ok()?.checked_mul(size);
    let mut sum = LOD_BYTES
        .checked_add(many(lod.points.len(), POINT_BYTES)?)?
        .checked_add(many(lod.face_normals.len(), NORMAL_BYTES)?)?
        .checked_add(many(lod.faces.len(), FACE_BYTES)?)?;
    for face in &lod.faces {
        sum = sum
            .checked_add(many(face.texture.len(), 1)?)?
            .checked_add(many(face.material.len(), 1)?)?;
    }
    for tagg in &lod.taggs {
        sum = sum
            .checked_add(TAG_BYTES)?
            .checked_add(many(tagg.name.len(), 1)?)?
            .checked_add(many(tagg.data.len(), 1)?)?;
    }
    Some(sum)
}

// The reader. It charges the MLOD size of each part to a budget while it reads, and stops when the
// model is too large. A small part of the model can need much more memory than its MLOD size. With
// texts of `MAX_JSON_BYTES`, the largest measured peak of the address space is below 3 GiB, the
// text included (see the ignored `flood_*` tests).

/// The bytes of MLOD data that the model can still have.
struct Budget(Cell<u64>);

impl Budget {
    fn take(&self, size: u64) -> Result<(), String> {
        let left = self.0.get().checked_sub(size).ok_or_else(too_large)?;
        self.0.set(left);
        Ok(())
    }

    fn charge<E: de::Error>(&self, size: u64) -> Result<(), E> {
        self.take(size).map_err(E::custom)
    }

    /// Charges `fixed` bytes and the `length` bytes of a name.
    fn charge_name<E: de::Error>(&self, fixed: u64, length: usize) -> Result<(), E> {
        let length = u64::try_from(length).unwrap_or(u64::MAX);
        self.charge(fixed.saturating_add(length))
    }

    /// Gives back what was charged before.
    fn refund(&self, size: u64) {
        self.0.set(self.0.get().saturating_add(size));
    }
}

/// An array whose items go to a function one by one.
struct Each<T, F>(F, PhantomData<T>);

fn each<T, F: FnMut(T) -> Result<(), String>>(item: F) -> Each<T, F> {
    Each(item, PhantomData)
}

impl<'de, T: Deserialize<'de>, F: FnMut(T) -> Result<(), String>> DeserializeSeed<'de>
    for Each<T, F>
{
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, T: Deserialize<'de>, F: FnMut(T) -> Result<(), String>> Visitor<'de> for Each<T, F> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an array")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
        while let Some(item) = seq.next_element()? {
            (self.0)(item).map_err(de::Error::custom)?;
        }
        Ok(())
    }
}

/// An error if the field `name` is there a second time.
fn once<E: de::Error>(present: bool, name: &'static str) -> Result<(), E> {
    if present {
        return Err(E::duplicate_field(name));
    }
    Ok(())
}

/// The value of a field that must be there.
fn need<T, E: de::Error>(slot: Option<T>, name: &'static str) -> Result<T, E> {
    slot.ok_or_else(|| E::missing_field(name))
}

/// Implements `DeserializeSeed` and `Visitor` for a seed that reads a JSON object. An array is
/// not an object, so it is an error.
macro_rules! object {
    ($seed:ident, $value:ty, |$this:ident, $map:ident| $body:block) => {
        impl<'de> DeserializeSeed<'de> for $seed<'_> {
            type Value = $value;

            fn deserialize<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<$value, D::Error> {
                deserializer.deserialize_map(self)
            }
        }

        impl<'de> Visitor<'de> for $seed<'_> {
            type Value = $value;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut $map: A) -> Result<$value, A::Error> {
                let $this = self;
                $body
            }
        }
    };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceJson {
    #[serde(deserialize_with = "corners")]
    corners: Vec<Corner>,
    flags: u32,
    texture: String,
    material: String,
    spare: Option<Corner>,
}

/// At most the 4 corners that [`FACE_BYTES`] has room for.
fn corners<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Corner>, D::Error> {
    let mut corners = Vec::with_capacity(4);
    each(|corner: Corner| {
        if corners.len() == 4 {
            return Err("a face has more than 4 vertices".to_string());
        }
        corners.push(corner);
        Ok(())
    })
    .deserialize(deserializer)?;
    Ok(corners)
}

fn vertex((point_index, normal_index, u, v): Corner) -> Vertex {
    Vertex {
        point_index,
        normal_index,
        uv: (u.0, v.0),
    }
}

/// An array of items that are `size` bytes each as MLOD: charges each one and gives it to a
/// function.
struct Charged<'a, T, F> {
    budget: &'a Budget,
    size: u64,
    item: F,
    items: PhantomData<T>,
}

fn charged<T, F: FnMut(T)>(budget: &Budget, size: u64, item: F) -> Charged<'_, T, F> {
    Charged {
        budget,
        size,
        item,
        items: PhantomData,
    }
}

impl<'de, T: Deserialize<'de>, F: FnMut(T)> DeserializeSeed<'de> for Charged<'_, T, F> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(mut self, deserializer: D) -> Result<(), D::Error> {
        each(|item: T| {
            self.budget.take(self.size)?;
            (self.item)(item);
            Ok(())
        })
        .deserialize(deserializer)
    }
}

/// The data of a UV set.
struct UvSetSeed<'a>(&'a Budget);

object!(UvSetSeed, Vec<u8>, |seed, map| {
    let budget = seed.0;
    budget.charge(4)?;
    // The first 4 bytes are for the id, which can come after the pairs.
    let (mut id, mut data) = (None::<u32>, None);
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "id" => {
                once(id.is_some(), "id")?;
                id = Some(map.next_value()?);
            }
            "uvs" => {
                once(data.is_some(), "uvs")?;
                let mut bytes = vec![0; 4];
                map.next_value_seed(charged(budget, 8, |uv: [Num; 2]| {
                    bytes.extend(uv.into_iter().flat_map(|n| n.0.to_le_bytes()));
                }))?;
                data = Some(bytes);
            }
            other => return Err(de::Error::unknown_field(other, &["id", "uvs"])),
        }
    }
    with_header(need(data, "uvs")?, need(id, "id")?.to_le_bytes())
});

/// The data of an animation frame.
struct AnimationSeed<'a>(&'a Budget);

object!(AnimationSeed, Vec<u8>, |seed, map| {
    let budget = seed.0;
    budget.charge(4)?;
    let (mut time, mut data) = (None::<Num>, None);
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "time" => {
                once(time.is_some(), "time")?;
                time = Some(map.next_value()?);
            }
            "points" => {
                once(data.is_some(), "points")?;
                let mut bytes = vec![0; 4];
                map.next_value_seed(charged(budget, 12, |point: [Num; 3]| {
                    bytes.extend(point.into_iter().flat_map(|n| n.0.to_le_bytes()));
                }))?;
                data = Some(bytes);
            }
            other => return Err(de::Error::unknown_field(other, &["time", "points"])),
        }
    }
    with_header(need(data, "points")?, need(time, "time")?.0.to_le_bytes())
});

/// `data` with `header` in its first 4 bytes.
fn with_header<E: de::Error>(mut data: Vec<u8>, header: [u8; 4]) -> Result<Vec<u8>, E> {
    data.first_chunk_mut()
        .map(|first| *first = header)
        .ok_or_else(|| E::custom("no room for the header of a tag"))?;
    Ok(data)
}

/// The name and the entries of a selection. It puts the entries at the end of the list of the LOD
/// and charges each one; the end of the LOD gives the charge back.
struct SelectionSeed<'a>(&'a Budget, &'a mut Vec<(u32, u8)>);

/// The name, and where the entries of the points and of the faces are in the list.
type Selected = (String, Range<usize>, Range<usize>);

object!(SelectionSeed, Selected, |seed, map| {
    let SelectionSeed(budget, all) = seed;
    let (mut name, mut points, mut faces) = (None, None, None);
    while let Some(key) = map.next_key::<String>()? {
        let (slot, field) = match key.as_str() {
            "name" => {
                once(name.is_some(), "name")?;
                name = Some(map.next_value()?);
                continue;
            }
            "points" => (&mut points, "points"),
            "faces" => (&mut faces, "faces"),
            other => {
                return Err(de::Error::unknown_field(
                    other,
                    &["name", "points", "faces"],
                ));
            }
        };
        once(slot.is_some(), field)?;
        let start = all.len();
        map.next_value_seed(charged(budget, 1, |entry: (u32, u8)| {
            push_tight(all, entry);
        }))?;
        *slot = Some(start..all.len());
    }
    Ok((
        need(name, "name")?,
        need(points, "points")?,
        need(faces, "faces")?,
    ))
});

/// The hexadecimal digits of a raw tag, as bytes.
struct HexSeed<'a>(&'a Budget);

impl<'de> DeserializeSeed<'de> for HexSeed<'_> {
    type Value = Vec<u8>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<u8>, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for HexSeed<'_> {
    type Value = Vec<u8>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string of hexadecimal digits")
    }

    fn visit_str<E: de::Error>(self, hex: &str) -> Result<Vec<u8>, E> {
        self.0.charge_name(0, hex.len() / 2)?;
        from_hex(hex).ok_or_else(|| E::custom("hex is not pairs of hexadecimal digits"))
    }
}

struct RawSeed<'a>(&'a Budget);

object!(RawSeed, Tagg, |seed, map| {
    let budget = seed.0;
    budget.charge(TAG_BYTES)?;
    let (mut name, mut active, mut data) = (None::<String>, None, None);
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "name" => {
                once(name.is_some(), "name")?;
                let value: String = map.next_value()?;
                budget.charge_name(0, value.len())?;
                name = Some(value);
            }
            "active" => {
                once(active.is_some(), "active")?;
                active = Some(map.next_value()?);
            }
            "hex" => {
                once(data.is_some(), "hex")?;
                data = Some(map.next_value_seed(HexSeed(budget))?);
            }
            other => {
                return Err(de::Error::unknown_field(other, &["name", "active", "hex"]));
            }
        }
    }
    Ok(Tagg::new(
        need(active, "active")?,
        need(name, "name")?,
        need(data, "hex")?,
    ))
});

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let nibble = |digit: u8| {
        char::from(digit)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[high, low]| Some((nibble(high)? << 4) | nibble(low)?))
        .collect()
}

/// What the end of the LOD must check or build for a tag.
#[derive(Clone, Copy)]
enum Check {
    Nothing,
    Mass,
    UvSet,
    Animation,
    Selection,
}

/// A selection that has entries: its tag and its ranges in the list of entries.
struct Members {
    tag: usize,
    points: Range<usize>,
    faces: Range<usize>,
}

/// The tags of a LOD while it is read. A tag has its data at once; only the data of a selection
/// needs the counts of the LOD, which can come after the tags.
#[derive(Default)]
struct Tags {
    taggs: Vec<Tagg>,
    /// One for each tag.
    checks: Vec<Check>,
    members: Vec<Members>,
    /// The entries of all selections.
    entries: Vec<(u32, u8)>,
    selections: u64,
}

/// Adds `item` to a list that can get very long. It grows by a quarter, not by doubling.
fn push_tight<T>(list: &mut Vec<T>, item: T) {
    if list.len() == list.capacity() {
        list.reserve_exact((list.len() / 4).max(4));
    }
    list.push(item);
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Property,
    Mass,
    SharpEdges,
    UvSet,
    Animation,
    Selection,
    Raw,
}

const KINDS: &[&str] = &[
    "property",
    "mass",
    "sharp_edges",
    "uv_set",
    "animation",
    "selection",
    "raw",
];

struct TagSeed<'a> {
    budget: &'a Budget,
    tags: &'a mut Tags,
}

impl<'de> DeserializeSeed<'de> for TagSeed<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_enum("Tag", KINDS, self)
    }
}

impl<'de> Visitor<'de> for TagSeed<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a tag")
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<(), A::Error> {
        let TagSeed { budget, tags } = self;
        let (kind, content) = data.variant::<Kind>()?;
        let index = tags.taggs.len();
        let mut check = Check::Nothing;
        // The tag and its name; the data is charged while it is read.
        let named = |name: &str| budget.charge_name::<A::Error>(TAG_BYTES, name.len());
        let tagg = match kind {
            Kind::Property => {
                named("#Property#")?;
                let (name, value) = content.newtype_variant()?;
                let data = TagData::Property { name, value }
                    .encode()
                    .map_err(de::Error::custom)?;
                budget.charge_name(0, data.len())?;
                Tagg::new(1, "#Property#", data)
            }
            Kind::Mass => {
                named("#Mass#")?;
                check = Check::Mass;
                let mut data = Vec::new();
                content.newtype_variant_seed(charged(budget, 4, |mass: Num| {
                    data.extend_from_slice(&mass.0.to_le_bytes());
                }))?;
                Tagg::new(1, "#Mass#", data)
            }
            Kind::SharpEdges => {
                named("#SharpEdges#")?;
                let mut data = Vec::new();
                content.newtype_variant_seed(charged(budget, 8, |edge: [u32; 2]| {
                    data.extend(edge.into_iter().flat_map(u32::to_le_bytes));
                }))?;
                Tagg::new(1, "#SharpEdges#", data)
            }
            Kind::UvSet => {
                named("#UVSet#")?;
                check = Check::UvSet;
                let data = content.newtype_variant_seed(UvSetSeed(budget))?;
                Tagg::new(1, "#UVSet#", data)
            }
            Kind::Animation => {
                named("#Animation#")?;
                check = Check::Animation;
                let data = content.newtype_variant_seed(AnimationSeed(budget))?;
                Tagg::new(1, "#Animation#", data)
            }
            Kind::Selection => {
                check = Check::Selection;
                let (name, points, faces) =
                    content.newtype_variant_seed(SelectionSeed(budget, &mut tags.entries))?;
                if name.starts_with('#')
                    && !["#Selected#", "#Lock#", "#Hide#"].contains(&name.as_str())
                {
                    return Err(de::Error::custom(format_args!(
                        "\"{}\" is not the name of a selection, use \"raw\"",
                        shown(&name)
                    )));
                }
                named(&name)?;
                tags.selections = tags.selections.saturating_add(1);
                if !points.is_empty() || !faces.is_empty() {
                    push_tight(
                        &mut tags.members,
                        Members {
                            tag: index,
                            points,
                            faces,
                        },
                    );
                }
                Tagg::new(1, name, Vec::new())
            }
            Kind::Raw => content.newtype_variant_seed(RawSeed(budget))?,
        };
        push_tight(&mut tags.checks, check);
        push_tight(&mut tags.taggs, tagg);
        Ok(())
    }
}

/// The array of the tags of a LOD.
struct TagsSeed<'a>(&'a Budget, &'a mut Tags, usize);

impl<'de> DeserializeSeed<'de> for TagsSeed<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for TagsSeed<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let TagsSeed(budget, tags, lod) = self;
        loop {
            let tag = tags.taggs.len();
            let seed = TagSeed {
                budget,
                tags: &mut *tags,
            };
            // The place of a fault in a tag; the parser adds the line and the column.
            let next = seq
                .next_element_seed(seed)
                .map_err(|e| de::Error::custom(format_args!("LOD {lod}: tag {tag}: {e}")))?;
            if next.is_none() {
                return Ok(());
            }
        }
    }
}

/// The LOD with the number `.1`.
struct LodSeed<'a>(&'a Budget, usize);

object!(LodSeed, LOD, |seed, map| {
    let LodSeed(budget, index) = seed;
    budget.charge(LOD_BYTES)?;
    let mut lod = LOD::new(0.0);
    let mut tags = Tags::default();
    let (mut resolution, mut version, mut flags, mut name) = (None::<Num>, None, None, None);
    // The index of the LOD in the file: only a partial export has it, and import ignores it.
    let mut given = None::<u64>;
    let (mut points, mut normals, mut faces, mut tagged) = (false, false, false, false);
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "resolution" => {
                once(resolution.is_some(), "resolution")?;
                resolution = Some(map.next_value()?);
            }
            // only for the reader of the file
            "name" => {
                once(name.is_some(), "name")?;
                name = Some(map.next_value::<Option<String>>()?.is_some());
            }
            "index" => {
                once(given.is_some(), "index")?;
                given = Some(map.next_value()?);
            }
            "version" => {
                once(version.is_some(), "version")?;
                version = Some(map.next_value::<[u32; 2]>()?);
            }
            "flags" => {
                once(flags.is_some(), "flags")?;
                flags = Some(map.next_value()?);
            }
            "points" => {
                once(points, "points")?;
                points = true;
                map.next_value_seed(charged(
                    budget,
                    POINT_BYTES,
                    |(x, y, z, flags): (Num, Num, Num, u32)| {
                        lod.points.push(Point {
                            coords: (x.0, y.0, z.0),
                            flags,
                        });
                    },
                ))?;
            }
            "normals" => {
                once(normals, "normals")?;
                normals = true;
                map.next_value_seed(charged(budget, NORMAL_BYTES, |[x, y, z]: [Num; 3]| {
                    lod.face_normals.push((x.0, y.0, z.0));
                }))?;
            }
            "faces" => {
                once(faces, "faces")?;
                faces = true;
                map.next_value_seed(each(|Obj(face): Obj<FaceJson>| {
                    let names = face.texture.len().saturating_add(face.material.len());
                    budget.take(
                        FACE_BYTES.saturating_add(u64::try_from(names).unwrap_or(u64::MAX)),
                    )?;
                    lod.faces.push(Face {
                        vertices: face.corners.into_iter().map(vertex).collect(),
                        flags: face.flags,
                        texture: face.texture,
                        material: face.material,
                        spare_vertex: face.spare.map(vertex),
                    });
                    Ok(())
                }))?;
            }
            "tags" => {
                once(tagged, "tags")?;
                tagged = true;
                map.next_value_seed(TagsSeed(budget, &mut tags, index))?;
            }
            other => return Err(de::Error::unknown_field(other, LOD_FIELDS)),
        }
    }
    lod.resolution = need(resolution, "resolution")?.0;
    [lod.version_major, lod.version_minor] = need(version, "version")?;
    lod.flags = need(flags, "flags")?;
    for (present, field) in [
        (points, "points"),
        (normals, "normals"),
        (faces, "faces"),
        (tagged, "tags"),
    ] {
        if !present {
            return Err(de::Error::missing_field(field));
        }
    }
    finish(&mut lod, tags, budget, index).map_err(de::Error::custom)?;
    Ok(lod)
});

const LOD_FIELDS: &[&str] = &[
    "resolution",
    "name",
    "index",
    "version",
    "flags",
    "points",
    "normals",
    "faces",
    "tags",
];

/// Checks the typed tags against the counts of the LOD and builds the data of the selections.
fn finish(lod: &mut LOD, mut tags: Tags, budget: &Budget, index: usize) -> Result<(), String> {
    let counts = lod.counts();
    let fault = |tag: usize, reason: String| format!("LOD {index}: tag {tag}: {reason}");
    // A selection needs one byte for each point and face, also if it has no entry. All of them
    // are charged before the first one is built.
    budget.refund(u64::try_from(tags.entries.len()).unwrap_or(u64::MAX));
    let size = counts.points.saturating_add(counts.faces);
    let all = u64::try_from(size)
        .ok()
        .and_then(|size| size.checked_mul(tags.selections))
        .ok_or_else(too_large)?;
    budget.take(all)?;

    for (tag, (typed_tag, check)) in tags.taggs.iter_mut().zip(&tags.checks).enumerate() {
        let length = typed_tag.data.len();
        let (what, got, expected) = match check {
            Check::Nothing => continue,
            Check::Mass => ("mass", length / 4, counts.points),
            Check::UvSet => ("uv_set", length.saturating_sub(4) / 8, counts.corners),
            Check::Animation => ("animation", length.saturating_sub(4) / 12, counts.points),
            Check::Selection => {
                typed_tag.data = vec![0; size];
                continue;
            }
        };
        if got != expected {
            let reason = format!("{what} has {got} entries, expected {expected}");
            return Err(fault(tag, reason));
        }
    }
    for members in &tags.members {
        let Some((points, faces)) = tags
            .taggs
            .get_mut(members.tag)
            .and_then(|tagg| tagg.data.split_at_mut_checked(counts.points))
        else {
            continue;
        };
        let entries = |range: &Range<usize>| tags.entries.get(range.clone()).unwrap_or_default();
        set_weights("point", entries(&members.points), points)
            .and_then(|()| set_weights("face", entries(&members.faces), faces))
            .map_err(|reason| fault(members.tag, reason))?;
    }
    lod.taggs = tags.taggs;
    Ok(())
}

/// Puts the weight of each entry into its byte.
fn set_weights(what: &str, entries: &[(u32, u8)], bytes: &mut [u8]) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    let count = bytes.len();
    let mut seen = vec![false; count];
    for &(index, weight) in entries {
        let slot = usize::try_from(index)
            .ok()
            .and_then(|at| Some((bytes.get_mut(at)?, seen.get_mut(at)?)));
        let Some((byte, seen)) = slot else {
            return Err(format!(
                "{what} index {index} is out of range, there are {count}"
            ));
        };
        if std::mem::replace(seen, true) {
            return Err(format!("{what} index {index} is in the selection twice"));
        }
        *byte = weight;
    }
    Ok(())
}

/// The array of the LODs.
struct LodsSeed<'a>(&'a Budget);

impl<'de> DeserializeSeed<'de> for LodsSeed<'_> {
    type Value = Vec<LOD>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<LOD>, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for LodsSeed<'_> {
    type Value = Vec<LOD>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<LOD>, A::Error> {
        let mut lods = Vec::new();
        while let Some(lod) = seq.next_element_seed(LodSeed(self.0, lods.len()))? {
            lods.push(lod);
        }
        Ok(lods)
    }
}

/// The whole file.
struct FileSeed<'a>(&'a Budget);

struct FileJson {
    format: String,
    format_version: u32,
    model: P3D,
}

object!(FileSeed, FileJson, |seed, map| {
    let budget = seed.0;
    budget.charge(FILE_BYTES)?;
    let (mut format, mut format_version, mut version, mut lods) = (None, None, None, None);
    let mut partial = None::<bool>;
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "format" => {
                once(format.is_some(), "format")?;
                format = Some(map.next_value()?);
            }
            // The export writes this field before the LODs, so the import stops there.
            "partial" => {
                once(partial.is_some(), "partial")?;
                if map.next_value::<bool>()? {
                    return Err(de::Error::custom(PARTIAL));
                }
                partial = Some(false);
            }
            "format_version" => {
                once(format_version.is_some(), "format_version")?;
                format_version = Some(map.next_value()?);
            }
            "version" => {
                once(version.is_some(), "version")?;
                version = Some(map.next_value()?);
            }
            "lods" => {
                once(lods.is_some(), "lods")?;
                lods = Some(map.next_value_seed(LodsSeed(budget))?);
            }
            other => {
                return Err(de::Error::unknown_field(
                    other,
                    &["format", "format_version", "version", "partial", "lods"],
                ));
            }
        }
    }
    let format = need(format, "format")?;
    let format_version = need(format_version, "format_version")?;
    let mut model = P3D::new(need(version, "version")?);
    model.lods = need(lods, "lods")?;
    Ok(FileJson {
        format,
        format_version,
        model,
    })
});

/// The format and its version, whatever else the file holds.
#[derive(Deserialize)]
struct Header {
    format: String,
    format_version: u32,
}

/// The error for another format or format version.
fn check_header(format: &str, format_version: u32) -> Result<(), Error> {
    if format != FORMAT {
        return Err(invalid(format!(
            "invalid model JSON: the format is not \"{FORMAT}\""
        )));
    }
    if format_version != FORMAT_VERSION {
        return Err(invalid(format!(
            "invalid model JSON: format_version {format_version} is not supported, only \
             {FORMAT_VERSION}"
        )));
    }
    Ok(())
}

/// Reads a model from its JSON form, see the [module](self) for the format.
///
/// The model that this function returns is one that [`P3D::write`] accepts. The function checks
/// the size of the model while it reads, and stops when the model is too large.
///
/// # Errors
///
/// Returns an error of kind `InvalidData` in these cases. The message gives the place: the line
/// and the column, or the LOD and the tag or face.
///
/// - The text has more than [`MAX_JSON_BYTES`].
/// - The text is not JSON of the format, or it has an unknown field or another format version.
/// - A number does not fit in its field.
/// - A typed tag does not agree with the counts of its LOD, or a selection has an index out of
///   range or two times.
/// - The text is a partial export, see [`to_json_with`].
/// - [`P3D::write`] refuses the model.
/// - The model has more than 256 MiB of MLOD data.
pub fn from_json(text: &str) -> Result<P3D, Error> {
    if text.len() > MAX_JSON_BYTES {
        return Err(invalid(format!(
            "invalid model JSON: the text has more than {MAX_JSON_BYTES} bytes"
        )));
    }
    read_within(text, MAX_MODEL_BYTES)
}

/// [`from_json`] with a budget of `budget` bytes of MLOD data.
fn read_within(text: &str, budget: u64) -> Result<P3D, Error> {
    let budget = Budget(Cell::new(budget));
    let mut parser = serde_json::Deserializer::from_str(text);
    let file = FileSeed(&budget)
        .deserialize(&mut parser)
        .and_then(|file| parser.end().map(|()| file));
    let file = match file {
        Ok(file) => file,
        Err(error) => {
            // A later format can have fields that this reader does not know.
            if let Ok(Obj(header)) = serde_json::from_str::<Obj<Header>>(text) {
                check_header(&header.format, header.format_version)?;
            }
            return Err(parse_error(&error));
        }
    };
    check_header(&file.format, file.format_version)?;
    for (index, lod) in file.model.lods.iter().enumerate() {
        lod.validate(index)?;
    }
    Ok(file.model)
}

/// The error of the JSON parser. Its message can hold text of the file, of any length.
fn parse_error(error: &serde_json::Error) -> Error {
    let mut message = error.to_string();
    if let Some((end, _)) = message.char_indices().nth(MESSAGE_CHARS) {
        message.truncate(end);
        message = format!(
            "{message}... at line {} column {}",
            error.line(),
            error.column()
        );
    }
    invalid(format!("invalid model JSON: {}", printable(&message)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::p3d::Weights;

    /// A model with each part that the budget counts.
    fn model() -> P3D {
        let mut model = P3D::new(257);
        let mut lod = LOD::new(1.0);
        lod.points = vec![Point::new(); 5];
        lod.face_normals = vec![(0.0, 0.0, 1.0); 2];
        let mut face = Face::new();
        face.vertices = vec![Vertex::new(); 3];
        face.texture = "texture".to_string();
        face.material = "material".to_string();
        lod.faces = vec![face; 2];
        let tag = |name: &str, data: &TagData| Tagg::new(1, name, data.encode().expect("encode"));
        let members = TagData::Weights(Weights::new(vec![1, 0, 0, 0, 2], vec![0, 3]));
        lod.taggs = vec![
            tag(
                "#Property#",
                &TagData::Property {
                    name: "a".into(),
                    value: "b".into(),
                },
            ),
            tag("#Mass#", &TagData::Mass(vec![1.0; 5])),
            tag("#SharpEdges#", &TagData::SharpEdges(vec![[0, 1]; 3])),
            tag(
                "#UVSet#",
                &TagData::UvSet {
                    id: 1,
                    uvs: vec![(0.0, 1.0); 6],
                },
            ),
            tag(
                "#Animation#",
                &TagData::Animation {
                    time: 1.0,
                    points: vec![(0.0, 0.0, 0.0); 5],
                },
            ),
            tag("members", &members),
            tag(
                "empty",
                &TagData::Weights(Weights::new(vec![0; 5], vec![0; 2])),
            ),
            Tagg::new(3, "#X#", vec![0; 9]),
        ];
        model.lods = vec![lod, LOD::new(2.0)];
        model
    }

    #[test]
    fn the_budget_is_the_written_size() {
        let model = model();
        let mut bytes = Vec::new();
        model.write(&mut bytes).expect("write");
        let size = u64::try_from(bytes.len()).expect("size");
        assert_eq!(total_size(&model.lods), Some(size));

        let text = to_json(&model).expect("to JSON");
        assert_eq!(read_within(&text, size).expect("enough"), model);
        let error = read_within(&text, size - 1).expect_err("one byte short");
        assert!(error.to_string().contains("bytes as MLOD"), "{error}");
    }

    #[test]
    fn the_read_stops_where_the_budget_ends() {
        // The text is broken after the third tag, so a reader of the whole text fails on that.
        let tags = "{\"mass\":[]},".repeat(3);
        let text = format!(
            "{{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"lods\":[\
             {{\"resolution\":1,\"version\":[28,256],\"flags\":0,\"points\":[],\"normals\":[],\
             \"faces\":[],\"tags\":[{tags}!"
        );
        let error = read_within(&text, FILE_BYTES + LOD_BYTES + 2 * 12).expect_err("budget");
        assert!(error.to_string().contains("tag 2: "), "{error}");
        assert!(error.to_string().contains("bytes as MLOD"), "{error}");
        let error = read_within(&text, MAX_MODEL_BYTES).expect_err("syntax");
        assert!(!error.to_string().contains("bytes as MLOD"), "{error}");
    }

    #[test]
    fn the_writer_stops_at_the_limit_of_the_text() {
        let model = model();
        let text = to_json(&model).expect("to JSON");
        let options = ExportOptions::new();
        assert_eq!(
            to_json_within(&model, &options, text.len()).expect("fits"),
            text
        );
        for limit in [0, 100, text.len() - 1] {
            let error = to_json_within(&model, &options, limit).expect_err("limit");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(
                error
                    .to_string()
                    .contains(&format!("more than {limit} bytes")),
                "{error}"
            );
        }
    }
}
