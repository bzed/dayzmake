//! The GLB file of one LOD of an MLOD model (feature `p3d-json`).
//!
//! [`to_glb`] writes one LOD of a model as a binary glTF 2.0 file (`.glb`), which a 3D editor or a
//! viewer opens. [`GlbOptions`] says which LOD, and whether the proxies are in the file.
//!
//! A GLB file of this module has one mesh, and it is not a model: it has no selection, no other
//! LOD, and no LOD number. A binarized (ODOL) model is not an MLOD model, so it has no GLB file
//! either.
//!
//! # The axes
//!
//! In an MLOD model the x axis is right, the y axis is up and the z axis is forward, and the axes
//! are left-handed: the faces and the normals point into a solid. glTF is right-handed with y up,
//! and its front is +z. A mirror at x = 0 changes the hand of the axes and keeps +z as the front:
//!
//! | MLOD | glTF |
//! |---|---|
//! | point (x, y, z) | (-x, y, z) |
//! | the order of the corners | the same: the cross product points in before the mirror and out after it |
//! | normal (x, y, z), points in | (x, -y, -z), with the length 1 |
//! | u, v | the same |
//! | quad | the triangles (0, 1, 2) and (0, 2, 3) |
//!
//! A normal that is not finite, or that has no length, gets the direction of its face. A face
//! without area keeps its triangles, and its normal is then (0, 1, 0).
//!
//! # The materials
//!
//! Each different pair of texture and material of the LOD is one material and one primitive, in
//! the order of the first face that uses it. Both names can be empty: then the material is called
//! `(none)`. With one empty name, the material has only the other name. `extras` of the material
//! has the two names, as `texture` and `material`.
//!
//! # The limits
//!
//! A file has one LOD with at most 10 000 different pairs of texture and material. The text of the
//! JSON chunk has at most [`MAX_JSON_BYTES`] bytes, and the whole file at most `u32::MAX` bytes.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};

use serde::Serialize;

use super::json::{Bounded, MAX_JSON_BYTES, check_size, lod_size};
use super::proxy::narrow_value;
use super::{Face, LOD, LodKind, P3D, invalid};

/// The most different pairs of texture and material that a LOD can have, and so the most
/// primitives and materials of a GLB file. A model can have millions of faces with a long name
/// each, so the writer refuses a LOD above this count.
const MAX_PAIRS: usize = 10_000;

/// The `target` of a view of vertex data, which a GPU reads as an array of attributes.
const ARRAY_BUFFER: u32 = 34962;
/// The `target` of a view of indexes.
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
/// `componentType` of a 32 bit float.
const FLOAT: u32 = 5126;
/// `componentType` of a 32 bit unsigned integer.
const UNSIGNED_INT: u32 = 5125;

/// The direction of a face without area.
const UP: [f32; 3] = [0.0, 1.0, 0.0];

/// What a GLB export writes.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GlbOptions {
    /// The index of the LOD to write, in the order of the file.
    ///
    /// [`None`] writes the first LOD of the kind [`LodKind::Visual`].
    pub lod: Option<usize>,
    /// Whether the export writes the proxies: their faces, see [`LOD::without_proxies`].
    pub proxies: bool,
}

impl GlbOptions {
    /// The first visual LOD, with its proxies.
    #[must_use]
    pub fn new() -> Self {
        GlbOptions {
            lod: None,
            proxies: true,
        }
    }

    /// This option with the LOD of this index.
    #[must_use]
    pub fn with_lod(mut self, index: usize) -> Self {
        self.lod = Some(index);
        self
    }

    /// This option without the proxies.
    #[must_use]
    pub fn without_proxies(mut self) -> Self {
        self.proxies = false;
        self
    }
}

impl Default for GlbOptions {
    fn default() -> Self {
        GlbOptions::new()
    }
}

/// Writes a LOD of `model` as a GLB file, see the [module](self) for the format.
///
/// # Errors
///
/// Returns an error of kind `InvalidInput` if `options.lod` is an index that the model has not.
/// Returns an error of kind `InvalidData` in these cases:
///
/// - The model has no visual LOD, and `options.lod` is [`None`].
/// - [`P3D::write`] would refuse the LOD.
/// - A point or a UV of a face of the LOD is not finite.
/// - The LOD has no faces, also after [`LOD::without_proxies`].
/// - The LOD has more than 10 000 different pairs of texture and material.
/// - The LOD has more than 256 MiB of MLOD data, its JSON text has more than [`MAX_JSON_BYTES`]
///   bytes, or the file has more than `u32::MAX` bytes.
pub fn to_glb(model: &P3D, options: &GlbOptions) -> Result<Vec<u8>, Error> {
    let index = match options.lod {
        Some(index) => index,
        None => first_visual(model)?,
    };
    let lod = model.lods.get(index).ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            format!("the model has no LOD {index}, it has {}", model.lods.len()),
        )
    })?;
    lod.validate(index)?;
    let lod = if options.proxies {
        Cow::Borrowed(lod)
    } else {
        Cow::Owned(lod.without_proxies()?)
    };
    let lod = lod.as_ref();
    check_size(lod_size(lod))?;
    if lod.faces.is_empty() {
        return Err(invalid("the LOD has no faces"));
    }
    let label = format!("LOD {index} ({})", lod.name());
    let mesh = mesh(lod, &label)?;
    let binary = mesh.file.data;
    let byte_length = to_u32(binary.len())?;
    let name = lod.name();
    let document = Gltf {
        asset: Asset {
            version: "2.0",
            generator: "dayzmake",
        },
        scene: 0,
        scenes: vec![Scene { nodes: vec![0] }],
        nodes: vec![Node {
            mesh: 0,
            name: &name,
        }],
        meshes: vec![Mesh {
            name: &name,
            primitives: mesh.primitives,
        }],
        materials: mesh.materials,
        accessors: mesh.file.accessors,
        buffer_views: mesh.file.views,
        buffers: vec![Buffer { byte_length }],
    };
    let mut text = Bounded {
        text: Vec::new(),
        limit: MAX_JSON_BYTES,
    };
    serde_json::to_writer(&mut text, &document).map_err(Error::from)?;
    container(text.text, binary)
}

/// The mesh of a LOD: its primitives, its materials and the data of its buffer.
struct MeshOut {
    primitives: Vec<PrimitiveOut>,
    materials: Vec<Material>,
    file: File,
}

/// The data of each primitive goes into one buffer, and each array of data into its own view.
fn mesh(lod: &LOD, label: &str) -> Result<MeshOut, Error> {
    let mut file = File::default();
    let mut json = Vec::new();
    let mut materials = Vec::new();
    for (at, piece) in primitives(lod, label)?.into_iter().enumerate() {
        let mut data = Vec::new();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for position in &piece.positions {
            for (low, &value) in min.iter_mut().zip(position) {
                *low = low.min(value);
            }
            for (high, &value) in max.iter_mut().zip(position) {
                *high = high.max(value);
            }
            for value in position {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        let position = file.push(
            Array::Positions,
            &data,
            piece.positions.len(),
            Some(min),
            Some(max),
        )?;

        let mut data = Vec::new();
        for normal in &piece.normals {
            for value in normal {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        let normal = file.push(Array::Normals, &data, piece.normals.len(), None, None)?;

        let mut data = Vec::new();
        for texcoord in &piece.texcoords {
            for value in texcoord {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        let texcoord = file.push(Array::Texcoords, &data, piece.texcoords.len(), None, None)?;

        let mut data = Vec::new();
        for index in &piece.indices {
            data.extend_from_slice(&index.to_le_bytes());
        }
        let indices = file.push(Array::Indices, &data, piece.indices.len(), None, None)?;

        json.push(PrimitiveOut {
            attributes: Attributes {
                position,
                normal,
                texcoord,
            },
            indices,
            material: to_u32(at)?,
        });
        materials.push(material(piece.texture, piece.material));
    }
    Ok(MeshOut {
        primitives: json,
        materials,
        file,
    })
}

/// The index of the first LOD of the kind [`LodKind::Visual`].
fn first_visual(model: &P3D) -> Result<usize, Error> {
    model
        .lods
        .iter()
        .position(|lod| lod.kind() == Some(LodKind::Visual))
        .ok_or_else(|| invalid("the model has no visual LOD; select a LOD"))
}

/// The material, the primitive and the data of one pair of texture and material.
struct Piece<'a> {
    texture: &'a str,
    material: &'a str,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    texcoords: Vec<[f32; 2]>,
    indices: Vec<u32>,
    /// The vertex of each key, so that corners with equal values share one vertex.
    seen: BTreeMap<Key, u32>,
}

impl<'a> Piece<'a> {
    fn new(texture: &'a str, material: &'a str) -> Piece<'a> {
        Piece {
            texture,
            material,
            positions: Vec::new(),
            normals: Vec::new(),
            texcoords: Vec::new(),
            indices: Vec::new(),
            seen: BTreeMap::new(),
        }
    }
}

/// The bits of the position, the normal and the UV of a corner.
type Key = ([u32; 3], [u32; 3], [u32; 2]);

/// The primitives of a LOD in the order of their first face.
fn primitives<'a>(lod: &'a LOD, label: &str) -> Result<Vec<Piece<'a>>, Error> {
    let mut pieces: BTreeMap<(&'a str, &'a str), Piece<'a>> = BTreeMap::new();
    let mut order: Vec<(&'a str, &'a str)> = Vec::new();
    for (number, face) in lod.faces.iter().enumerate() {
        let pair = (face.texture.as_str(), face.material.as_str());
        if !pieces.contains_key(&pair) {
            if order.len() == MAX_PAIRS {
                return Err(invalid(format!(
                    "{label}: the LOD has {} different pairs of texture and material, more than \
                     the limit of {MAX_PAIRS}",
                    MAX_PAIRS + 1
                )));
            }
            order.push(pair);
        }
        let piece = pieces
            .entry(pair)
            .or_insert_with(|| Piece::new(pair.0, pair.1));
        add_face(lod, number, face, piece, label)?;
    }
    // Each pair of the order is in the map, so each one gives one primitive.
    Ok(order
        .into_iter()
        .filter_map(|pair| pieces.remove(&pair))
        .collect())
}

/// Adds the corners of `face` to `piece`.
fn add_face(
    lod: &LOD,
    number: usize,
    face: &Face,
    piece: &mut Piece<'_>,
    label: &str,
) -> Result<(), Error> {
    let mut positions = Vec::new();
    let mut texcoords = Vec::new();
    for (corner, vertex) in face.vertices.iter().enumerate() {
        let point = usize::try_from(vertex.point_index)
            .ok()
            .and_then(|at| lod.points.get(at));
        let Some(point) = point else {
            return Err(invalid(format!(
                "{label}: face {number} corner {corner} has the point {} but there are {} points",
                vertex.point_index,
                lod.points.len()
            )));
        };
        let (px, py, pz) = point.coords;
        let (pu, pv) = vertex.uv;
        if ![px, py, pz, pu, pv].into_iter().all(f32::is_finite) {
            return Err(invalid(format!(
                "{label}: face {number} corner {corner} has a point or a UV that is not finite"
            )));
        }
        // The mirror at x = 0 makes the axes right-handed; a zero is written as `0.0`.
        positions.push([zero(-px), zero(py), zero(pz)]);
        texcoords.push([zero(pu), zero(pv)]);
    }
    // The direction of a face points in before the mirror, so it points out after it.
    let direction = face_direction(&positions);
    let mut corners = Vec::new();
    for ((vertex, position), texcoord) in face.vertices.iter().zip(&positions).zip(&texcoords) {
        let normal = usize::try_from(vertex.normal_index)
            .ok()
            .and_then(|at| lod.face_normals.get(at))
            .copied()
            .unwrap_or_default();
        let (nx, ny, nz) = normal;
        // The normal points in before the mirror, so its y and z turn round.
        let normal = unit([nx, -ny, -nz].map(f64::from)).unwrap_or(direction);
        let [vx, vy, vz] = *position;
        let [tu, tv] = *texcoord;
        let key = (
            [vx.to_bits(), vy.to_bits(), vz.to_bits()],
            normal.map(f32::to_bits),
            [tu.to_bits(), tv.to_bits()],
        );
        if let Some(&at) = piece.seen.get(&key) {
            corners.push(at);
            continue;
        }
        let at = to_u32(piece.positions.len())?;
        piece.seen.insert(key, at);
        piece.positions.push(*position);
        piece.normals.push(normal);
        piece.texcoords.push(*texcoord);
        corners.push(at);
    }
    // A quad gives the two triangles (0, 1, 2) and (0, 2, 3). `validate` refused a face that has
    // fewer than 3 or more than 4 corners.
    if let [a, b, c, d] = corners.as_slice() {
        piece.indices.extend([*a, *b, *c, *a, *c, *d]);
    } else if let [a, b, c] = corners.as_slice() {
        piece.indices.extend([*a, *b, *c]);
    }
    Ok(())
}

/// `value` with `-0.0` as `0.0`, so that the corners with equal values share one vertex.
fn zero(value: f32) -> f32 {
    if value.to_bits() == (-0.0_f32).to_bits() {
        0.0
    } else {
        value
    }
}

/// The direction of the face with these positions, with the length 1; [`UP`] for a face without
/// area.
fn face_direction(positions: &[[f32; 3]]) -> [f32; 3] {
    let normal = match positions {
        [a, b, c] => cross(offset(*a, *b), offset(*a, *c)),
        // The diagonals give the direction of the whole quad, also when three of its corners are
        // on one line.
        [a, b, c, d] => cross(offset(*a, *c), offset(*b, *d)),
        _ => return UP,
    };
    unit(normal).unwrap_or(UP)
}

/// `to` from `from`.
fn offset(from: [f32; 3], to: [f32; 3]) -> [f64; 3] {
    let [from_x, from_y, from_z] = from.map(f64::from);
    let [to_x, to_y, to_z] = to.map(f64::from);
    [to_x - from_x, to_y - from_y, to_z - from_z]
}

/// The cross product of two vectors.
fn cross(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    let [lx, ly, lz] = left;
    let [rx, ry, rz] = right;
    [ly * rz - lz * ry, lz * rx - lx * rz, lx * ry - ly * rx]
}

/// `vector` with the length 1, or [`None`] if it is not finite or has no length.
///
/// The squares of values that come from an `f32` stay in the range of an `f64`. It is not
/// `hypot`, whose last bit can differ between platforms.
fn unit(vector: [f64; 3]) -> Option<[f32; 3]> {
    let [vx, vy, vz] = vector;
    let length = (vx * vx + vy * vy + vz * vz).sqrt();
    (length.is_finite() && length > 0.0)
        .then(|| vector.map(|value| zero(narrow_value(value / length))))
}

/// What an accessor holds.
#[derive(Clone, Copy)]
enum Array {
    /// The position of each vertex, with its box.
    Positions,
    /// The normal of each vertex.
    Normals,
    /// The UV of each vertex.
    Texcoords,
    /// The indexes of the triangles.
    Indices,
}

impl Array {
    fn kind(self) -> &'static str {
        match self {
            Array::Positions | Array::Normals => "VEC3",
            Array::Texcoords => "VEC2",
            Array::Indices => "SCALAR",
        }
    }

    fn component_type(self) -> u32 {
        match self {
            Array::Positions | Array::Normals | Array::Texcoords => FLOAT,
            Array::Indices => UNSIGNED_INT,
        }
    }

    fn target(self) -> u32 {
        match self {
            Array::Positions | Array::Normals | Array::Texcoords => ARRAY_BUFFER,
            Array::Indices => ELEMENT_ARRAY_BUFFER,
        }
    }
}

/// The binary chunk and the views and accessors that describe it.
#[derive(Default)]
struct File {
    data: Vec<u8>,
    views: Vec<BufferView>,
    accessors: Vec<Accessor>,
}

impl File {
    /// Adds `data` to the binary chunk, with a view and an accessor of `count` elements. The
    /// result is the index of the accessor.
    fn push(
        &mut self,
        array: Array,
        data: &[u8],
        count: usize,
        min: Option<[f32; 3]>,
        max: Option<[f32; 3]>,
    ) -> Result<u32, Error> {
        let view = to_u32(self.views.len())?;
        let accessor = to_u32(self.accessors.len())?;
        // Each length is a multiple of 4, so each view starts at a multiple of 4.
        self.views.push(BufferView {
            buffer: 0,
            byte_offset: to_u32(self.data.len())?,
            byte_length: to_u32(data.len())?,
            target: array.target(),
        });
        self.accessors.push(Accessor {
            buffer_view: view,
            component_type: array.component_type(),
            count: to_u32(count)?,
            kind: array.kind(),
            min,
            max,
        });
        self.data.extend_from_slice(data);
        Ok(accessor)
    }
}

/// `value` as a 32 bit number, which the file format needs.
fn to_u32(value: usize) -> Result<u32, Error> {
    u32::try_from(value).map_err(|_| invalid("the GLB file would have more than 4294967295 bytes"))
}

/// The GLB container of a JSON chunk and a binary chunk.
fn container(mut json: Vec<u8>, mut binary: Vec<u8>) -> Result<Vec<u8>, Error> {
    // Each chunk starts at a multiple of 4 and ends at one: the JSON is padded with spaces and
    // the binary chunk with zeros.
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    while !binary.len().is_multiple_of(4) {
        binary.push(0);
    }
    let json_length = to_u32(json.len())?;
    let binary_length = to_u32(binary.len())?;
    // 12 bytes of header and 8 bytes of chunk header for each chunk.
    let length = 12_u32
        .checked_add(8)
        .and_then(|total| total.checked_add(json_length))
        .and_then(|total| total.checked_add(8))
        .and_then(|total| total.checked_add(binary_length))
        .ok_or_else(|| invalid("the GLB file would have more than 4294967295 bytes"))?;
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2_u32.to_le_bytes());
    glb.extend_from_slice(&length.to_le_bytes());
    glb.extend_from_slice(&json_length.to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&binary_length.to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&binary);
    Ok(glb)
}

/// The material of one pair of texture and material.
fn material(texture: &str, material: &str) -> Material {
    let name = match (texture.is_empty(), material.is_empty()) {
        (true, true) => "(none)".to_string(),
        (true, false) => material.to_string(),
        (false, true) => texture.to_string(),
        (false, false) => format!("{texture} | {material}"),
    };
    Material {
        name,
        pbr: Pbr {
            metallic_factor: 0.0,
        },
        extras: Extras {
            texture: texture.to_string(),
            material: material.to_string(),
        },
    }
}

// The JSON chunk. The fields go in the order of these structures, so the same model gives the
// same bytes.

#[derive(Serialize)]
struct Gltf<'a> {
    asset: Asset,
    scene: u32,
    scenes: Vec<Scene>,
    nodes: Vec<Node<'a>>,
    meshes: Vec<Mesh<'a>>,
    materials: Vec<Material>,
    accessors: Vec<Accessor>,
    #[serde(rename = "bufferViews")]
    buffer_views: Vec<BufferView>,
    buffers: Vec<Buffer>,
}

#[derive(Serialize)]
struct Asset {
    version: &'static str,
    generator: &'static str,
}

#[derive(Serialize)]
struct Scene {
    nodes: Vec<u32>,
}

#[derive(Serialize)]
struct Node<'a> {
    mesh: u32,
    name: &'a str,
}

#[derive(Serialize)]
struct Mesh<'a> {
    name: &'a str,
    primitives: Vec<PrimitiveOut>,
}

#[derive(Serialize)]
struct PrimitiveOut {
    attributes: Attributes,
    indices: u32,
    material: u32,
}

#[derive(Serialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: u32,
    #[serde(rename = "NORMAL")]
    normal: u32,
    #[serde(rename = "TEXCOORD_0")]
    texcoord: u32,
}

#[derive(Serialize)]
struct Material {
    name: String,
    #[serde(rename = "pbrMetallicRoughness")]
    pbr: Pbr,
    extras: Extras,
}

#[derive(Serialize)]
struct Pbr {
    #[serde(rename = "metallicFactor")]
    metallic_factor: f32,
}

#[derive(Serialize)]
struct Extras {
    texture: String,
    material: String,
}

#[derive(Serialize)]
struct Accessor {
    #[serde(rename = "bufferView")]
    buffer_view: u32,
    #[serde(rename = "componentType")]
    component_type: u32,
    count: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<[f32; 3]>,
}

#[derive(Serialize)]
struct BufferView {
    buffer: u32,
    #[serde(rename = "byteOffset")]
    byte_offset: u32,
    #[serde(rename = "byteLength")]
    byte_length: u32,
    target: u32,
}

#[derive(Serialize)]
struct Buffer {
    #[serde(rename = "byteLength")]
    byte_length: u32,
}
