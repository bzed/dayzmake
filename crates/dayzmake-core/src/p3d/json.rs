//! The JSON form of an MLOD model, for scripts in any language (feature `p3d-json`).
//!
//! [`to_json`] writes a model and [`from_json`] reads it. For each model that [`P3D::write`]
//! accepts, `write` gives the same bytes before and after the two calls. The limit is
//! 256 MiB of MLOD data: both functions refuse a larger model.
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
//!
//! All other fields are necessary, and an unknown field is an error. [`to_json`] puts each LOD on
//! its own line.
//!
//! [`Weights`]: super::Weights

use std::fmt;
use std::io::Error;
use std::marker::PhantomData;

use serde::de::value::MapAccessDeserializer;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use super::{Face, LOD, LodCounts, P3D, Point, TagData, Tagg, Vertex, Weights, invalid};
use crate::error::printable;
use crate::measure::MAX_MODEL_BYTES;

const FORMAT: &str = "dayzmake-mlod";
const FORMAT_VERSION: u32 = 1;

/// The most characters of a message of the JSON parser that an error shows.
const MESSAGE_CHARS: usize = 200;

/// An `f32` with the same bits after a round trip: a JSON number, or the bits as a string if the
/// value is not finite.
#[derive(Clone, Copy)]
struct Num(f32);

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() {
            serializer.serialize_f32(self.0)
        } else {
            serializer.serialize_str(&format!("0x{:08x}", self.0.to_bits()))
        }
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The text of the value: `str::parse` rounds it to the nearest `f32` in one step.
        let text = <&RawValue>::deserialize(deserializer)?.get();
        let value = match text.strip_prefix('"') {
            Some(quoted) => quoted
                .strip_suffix('"')
                .and_then(|hex| hex.strip_prefix("0x"))
                .filter(|hex| hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .map(f32::from_bits)
                .filter(|value| !value.is_finite()),
            None => text.parse::<f32>().ok().filter(|value| value.is_finite()),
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileJson {
    format: String,
    format_version: u32,
    version: u32,
    lods: Vec<Obj<LodJson>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LodJson {
    resolution: Num,
    name: Option<String>,
    version: [u32; 2],
    flags: u32,
    points: Vec<(Num, Num, Num, u32)>,
    normals: Vec<[Num; 3]>,
    faces: Vec<Obj<FaceJson>>,
    tags: Vec<TagJson>,
}

type Corner = (u32, u32, Num, Num);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceJson {
    corners: Vec<Corner>,
    flags: u32,
    texture: String,
    material: String,
    spare: Option<Corner>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TagJson {
    Property(String, String),
    Mass(Vec<Num>),
    SharpEdges(Vec<[u32; 2]>),
    UvSet(Obj<UvSetJson>),
    Animation(Obj<AnimationJson>),
    Selection(Obj<SelectionJson>),
    Raw(Obj<RawJson>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UvSetJson {
    id: u32,
    uvs: Vec<[Num; 2]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnimationJson {
    time: Num,
    points: Vec<[Num; 3]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionJson {
    name: String,
    points: Vec<(u32, u8)>,
    faces: Vec<(u32, u8)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawJson {
    name: String,
    active: u8,
    hex: String,
}

/// Writes `model` as JSON, see the [module](self) for the format.
///
/// # Errors
///
/// Returns an error of kind `InvalidData` if [`P3D::write`] refuses the model, or if the model
/// has more than 256 MiB of MLOD data, which [`from_json`] does not take.
pub fn to_json(model: &P3D) -> Result<String, Error> {
    for (index, lod) in model.lods.iter().enumerate() {
        lod.validate(index)?;
    }
    check_size(model_size(model))?;

    let mut out = format!(
        "{{\"format\":\"{FORMAT}\",\"format_version\":{FORMAT_VERSION},\"version\":{},\"lods\":[",
        model.version
    );
    for (index, lod) in model.lods.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        let lod = serde_json::to_string(&lod_json(lod))
            .map_err(|e| invalid(format!("LOD {index}: {e}")))?;
        out.push_str(&lod);
    }
    if !model.lods.is_empty() {
        out.push('\n');
    }
    out.push_str("]}\n");
    Ok(out)
}

/// Reads a model from its JSON form, see the [module](self) for the format.
///
/// The model that this function returns is one that [`P3D::write`] accepts.
///
/// # Errors
///
/// Returns an error of kind `InvalidData` in these cases. The message gives the place: the line
/// and the column, or the LOD and the tag or face.
///
/// - The text is not JSON of the format, or it has an unknown field or another format version.
/// - A number does not fit in its field.
/// - A typed tag does not agree with the counts of its LOD, or a selection has an index out of
///   range or two times.
/// - [`P3D::write`] refuses the model.
/// - The model has more than 256 MiB of MLOD data.
pub fn from_json(text: &str) -> Result<P3D, Error> {
    let Obj(file) = serde_json::from_str::<Obj<FileJson>>(text).map_err(|e| parse_error(&e))?;
    if file.format != FORMAT {
        return Err(invalid(format!(
            "invalid model JSON: the format is not \"{FORMAT}\""
        )));
    }
    if file.format_version != FORMAT_VERSION {
        return Err(invalid(format!(
            "invalid model JSON: format_version {} is not supported, only {FORMAT_VERSION}",
            file.format_version
        )));
    }
    // A selection needs one byte for each point and face, also if it has no entry. So the size of
    // the whole model is checked before the first tag is built.
    check_size(file_size(&file))?;

    let mut model = P3D::new(file.version);
    for (index, Obj(lod)) in file.lods.into_iter().enumerate() {
        let lod = build_lod(index, lod)?;
        lod.validate(index)?;
        model.lods.push(lod);
    }
    Ok(model)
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

fn check_size(size: Option<u64>) -> Result<(), Error> {
    match size {
        Some(size) if size <= MAX_MODEL_BYTES => Ok(()),
        _ => Err(invalid(format!(
            "the model has more than {MAX_MODEL_BYTES} bytes as MLOD"
        ))),
    }
}

/// The counts of a LOD that fix its size as MLOD.
struct LodSize {
    points: usize,
    normals: usize,
    faces: usize,
    /// The bytes of all texture and material names.
    names: u64,
}

impl LodSize {
    /// The size of the LOD as MLOD, without the data of its tags, which the caller gives as the
    /// length of the name and of the data of each tag. `None` on overflow.
    fn bytes(&self, tags: impl Iterator<Item = (usize, Option<u64>)>) -> Option<u64> {
        let many = |count: usize, size: u64| u64::try_from(count).ok()?.checked_mul(size);
        // The header of the LOD, "TAGG", the end tag and the resolution.
        let mut size: u64 = 28 + 4 + 17 + 4;
        // Each face has 4 vertices in the file, its flags, the count and two NULs.
        for part in [
            many(self.points, 16)?,
            many(self.normals, 12)?,
            many(self.faces, 74)?,
            self.names,
        ] {
            size = size.checked_add(part)?;
        }
        for (name, data) in tags {
            // The active byte, the name, its NUL and the size of the data.
            size = size
                .checked_add(u64::try_from(name).ok()?)?
                .checked_add(6)?
                .checked_add(data?)?;
        }
        Some(size)
    }
}

/// The size of the file as MLOD: its header and its LODs.
fn total(mut lods: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    lods.try_fold(12u64, |sum, lod| sum.checked_add(lod?))
}

fn names_size<'a>(mut lengths: impl Iterator<Item = (&'a str, &'a str)>) -> u64 {
    // `u64::MAX` on overflow, which is above each limit.
    lengths
        .try_fold(0u64, |sum, (texture, material)| {
            sum.checked_add(u64::try_from(texture.len()).ok()?)?
                .checked_add(u64::try_from(material.len()).ok()?)
        })
        .unwrap_or(u64::MAX)
}

fn model_size(model: &P3D) -> Option<u64> {
    total(model.lods.iter().map(|lod| {
        LodSize {
            points: lod.points.len(),
            normals: lod.face_normals.len(),
            faces: lod.faces.len(),
            names: names_size(
                lod.faces
                    .iter()
                    .map(|face| (face.texture.as_str(), face.material.as_str())),
            ),
        }
        .bytes(
            lod.taggs
                .iter()
                .map(|tagg| (tagg.name.len(), u64::try_from(tagg.data.len()).ok())),
        )
    }))
}

fn file_size(file: &FileJson) -> Option<u64> {
    total(file.lods.iter().map(|Obj(lod)| {
        let selection = u64::try_from(lod.points.len())
            .ok()?
            .checked_add(u64::try_from(lod.faces.len()).ok()?);
        let sized = |count: usize, size: u64, header: u64| {
            u64::try_from(count)
                .ok()?
                .checked_mul(size)?
                .checked_add(header)
        };
        LodSize {
            points: lod.points.len(),
            normals: lod.normals.len(),
            faces: lod.faces.len(),
            names: names_size(
                lod.faces
                    .iter()
                    .map(|Obj(face)| (face.texture.as_str(), face.material.as_str())),
            ),
        }
        .bytes(lod.tags.iter().map(|tag| match tag {
            TagJson::Property(..) => ("#Property#".len(), Some(128)),
            TagJson::Mass(masses) => ("#Mass#".len(), sized(masses.len(), 4, 0)),
            TagJson::SharpEdges(edges) => ("#SharpEdges#".len(), sized(edges.len(), 8, 0)),
            TagJson::UvSet(Obj(set)) => ("#UVSet#".len(), sized(set.uvs.len(), 8, 4)),
            TagJson::Animation(Obj(frame)) => {
                ("#Animation#".len(), sized(frame.points.len(), 12, 4))
            }
            TagJson::Selection(Obj(set)) => (set.name.len(), selection),
            TagJson::Raw(Obj(raw)) => (raw.name.len(), sized(raw.hex.len() / 2, 1, 0)),
        }))
    }))
}

fn lod_json(lod: &LOD) -> LodJson {
    let counts = lod.counts();
    let corner = |vertex: &Vertex| {
        (
            vertex.point_index,
            vertex.normal_index,
            Num(vertex.uv.0),
            Num(vertex.uv.1),
        )
    };
    LodJson {
        resolution: Num(lod.resolution),
        name: Some(lod.name()),
        version: [lod.version_major, lod.version_minor],
        flags: lod.flags,
        points: lod
            .points
            .iter()
            .map(|point| {
                let (x, y, z) = point.coords;
                (Num(x), Num(y), Num(z), point.flags)
            })
            .collect(),
        normals: lod
            .face_normals
            .iter()
            .map(|&(x, y, z)| [Num(x), Num(y), Num(z)])
            .collect(),
        faces: lod
            .faces
            .iter()
            .map(|face| {
                Obj(FaceJson {
                    corners: face.vertices.iter().map(corner).collect(),
                    flags: face.flags,
                    texture: face.texture.clone(),
                    material: face.material.clone(),
                    spare: face.spare_vertex.as_ref().map(corner),
                })
            })
            .collect(),
        tags: lod
            .taggs
            .iter()
            .map(|tagg| typed(tagg, counts).unwrap_or_else(|| raw(tagg)))
            .collect(),
    }
}

/// The typed form of `tagg`, if it is active and the typed form gives the same bytes.
fn typed(tagg: &Tagg, counts: LodCounts) -> Option<TagJson> {
    if tagg.active != 1 {
        return None;
    }
    // A tag that does not decode or does not encode stays raw, so the errors are not necessary.
    let data = TagData::decode(tagg, counts).ok()?;
    if data.encode().ok()? != tagg.data {
        return None;
    }
    let entries = |bytes: &[u8]| {
        bytes
            .iter()
            .enumerate()
            .filter(|&(_, &byte)| byte != 0)
            .map(|(index, &byte)| Some((u32::try_from(index).ok()?, byte)))
            .collect::<Option<Vec<_>>>()
    };
    Some(match data {
        TagData::Property { name, value } => TagJson::Property(name, value),
        TagData::Mass(masses) => TagJson::Mass(masses.into_iter().map(Num).collect()),
        TagData::SharpEdges(edges) => TagJson::SharpEdges(edges),
        TagData::UvSet { id, uvs } => TagJson::UvSet(Obj(UvSetJson {
            id,
            uvs: uvs.into_iter().map(|(u, v)| [Num(u), Num(v)]).collect(),
        })),
        TagData::Animation { time, points } => TagJson::Animation(Obj(AnimationJson {
            time: Num(time),
            points: points
                .into_iter()
                .map(|(x, y, z)| [Num(x), Num(y), Num(z)])
                .collect(),
        })),
        TagData::Weights(weights) => TagJson::Selection(Obj(SelectionJson {
            name: tagg.name.clone(),
            points: entries(&weights.points)?,
            faces: entries(&weights.faces)?,
        })),
        TagData::Other(_) => return None,
    })
}

fn raw(tagg: &Tagg) -> TagJson {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digit = |nibble: u8| {
        DIGITS
            .get(usize::from(nibble))
            .map_or('0', |&d| char::from(d))
    };
    TagJson::Raw(Obj(RawJson {
        name: tagg.name.clone(),
        active: tagg.active,
        hex: tagg
            .data
            .iter()
            .flat_map(|&byte| [digit(byte >> 4), digit(byte & 0x0f)])
            .collect(),
    }))
}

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

fn vertex((point_index, normal_index, u, v): Corner) -> Vertex {
    Vertex {
        point_index,
        normal_index,
        uv: (u.0, v.0),
    }
}

fn build_lod(index: usize, json: LodJson) -> Result<LOD, Error> {
    let mut lod = LOD::new(json.resolution.0);
    [lod.version_major, lod.version_minor] = json.version;
    lod.flags = json.flags;
    lod.points = json
        .points
        .into_iter()
        .map(|(x, y, z, flags)| Point {
            coords: (x.0, y.0, z.0),
            flags,
        })
        .collect();
    lod.face_normals = json
        .normals
        .into_iter()
        .map(|[x, y, z]| (x.0, y.0, z.0))
        .collect();
    lod.faces = json
        .faces
        .into_iter()
        .map(|Obj(face)| Face {
            vertices: face.corners.into_iter().map(vertex).collect(),
            flags: face.flags,
            texture: face.texture,
            material: face.material,
            spare_vertex: face.spare.map(vertex),
        })
        .collect();
    let counts = lod.counts();
    lod.taggs = json
        .tags
        .into_iter()
        .enumerate()
        .map(|(tag, json)| {
            build_tag(json, counts)
                .map_err(|reason| invalid(format!("LOD {index}: tag {tag}: {reason}")))
        })
        .collect::<Result<_, _>>()?;
    Ok(lod)
}

/// The tag of its JSON form, in a LOD with these counts. The error is the reason.
fn build_tag(json: TagJson, counts: LodCounts) -> Result<Tagg, String> {
    let right_count = |what: &str, got: usize, expected: usize| {
        if got == expected {
            Ok(())
        } else {
            Err(format!("{what} has {got} entries, expected {expected}"))
        }
    };
    let (name, data) = match json {
        TagJson::Property(name, value) => ("#Property#", TagData::Property { name, value }),
        TagJson::Mass(masses) => {
            right_count("mass", masses.len(), counts.points)?;
            let masses = masses.into_iter().map(|mass| mass.0).collect();
            ("#Mass#", TagData::Mass(masses))
        }
        TagJson::SharpEdges(edges) => ("#SharpEdges#", TagData::SharpEdges(edges)),
        TagJson::UvSet(Obj(set)) => {
            right_count("uv_set", set.uvs.len(), counts.corners)?;
            let uvs = set.uvs.into_iter().map(|[u, v]| (u.0, v.0)).collect();
            ("#UVSet#", TagData::UvSet { id: set.id, uvs })
        }
        TagJson::Animation(Obj(frame)) => {
            right_count("animation", frame.points.len(), counts.points)?;
            let points = frame
                .points
                .into_iter()
                .map(|[x, y, z]| (x.0, y.0, z.0))
                .collect();
            let time = frame.time.0;
            ("#Animation#", TagData::Animation { time, points })
        }
        TagJson::Selection(Obj(set)) => {
            if set.name.starts_with('#')
                && !["#Selected#", "#Lock#", "#Hide#"].contains(&set.name.as_str())
            {
                return Err(format!(
                    "\"{}\" is not the name of a selection, use \"raw\"",
                    printable(&set.name)
                ));
            }
            let weights = Weights::new(
                weight_bytes("point", &set.points, counts.points)?,
                weight_bytes("face", &set.faces, counts.faces)?,
            );
            return encoded(set.name, &TagData::Weights(weights));
        }
        TagJson::Raw(Obj(raw)) => {
            let data = from_hex(&raw.hex).ok_or("hex is not pairs of hexadecimal digits")?;
            return Ok(Tagg::new(raw.active, raw.name, data));
        }
    };
    encoded(name.to_string(), &data)
}

fn encoded(name: String, data: &TagData) -> Result<Tagg, String> {
    let data = data.encode().map_err(|e| e.to_string())?;
    Ok(Tagg::new(1, name, data))
}

/// One weight byte for each of `count` points or faces, from the entries of a selection.
fn weight_bytes(what: &str, entries: &[(u32, u8)], count: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0; count];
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
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computed_size_is_the_written_size() {
        let mut model = P3D::new(257);
        let mut lod = LOD::new(1.0);
        lod.points = vec![Point::new(); 5];
        lod.face_normals = vec![(0.0, 0.0, 1.0); 2];
        let mut face = Face::new();
        face.vertices = vec![Vertex::new(); 3];
        face.texture = "texture".to_string();
        face.material = "material".to_string();
        lod.faces = vec![face; 2];
        lod.taggs = vec![Tagg::new(1, "name", vec![0; 7])];
        model.lods = vec![lod, LOD::new(2.0)];
        let mut bytes = Vec::new();
        model.write(&mut bytes).expect("write");
        assert_eq!(model_size(&model), u64::try_from(bytes.len()).ok());

        let file = serde_json::from_str::<FileJson>(&to_json(&model).expect("to JSON"));
        assert_eq!(file_size(&file.expect("JSON")), model_size(&model));
    }
}
