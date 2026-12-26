//! The GLB file of one LOD of an MLOD model.
#![cfg(feature = "p3d-json")]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test helpers; the allow-in-tests settings only cover #[test] functions"
)]

use std::io::ErrorKind;

use dayzmake_core::p3d::check::CheckOptions;
use dayzmake_core::p3d::glb::{GlbOptions, to_glb};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, ProxyPlacement, Vertex};
use serde::Deserialize;

/// The parts of the JSON chunk that these tests read.
#[derive(Deserialize)]
struct Doc {
    asset: Asset,
    scene: u32,
    scenes: Vec<Scene>,
    nodes: Vec<Node>,
    meshes: Vec<Mesh>,
    materials: Vec<Material>,
    accessors: Vec<Accessor>,
    #[serde(rename = "bufferViews")]
    buffer_views: Vec<BufferView>,
    buffers: Vec<Buffer>,
}

#[derive(Deserialize)]
struct Asset {
    version: String,
    generator: String,
}

#[derive(Deserialize)]
struct Scene {
    nodes: Vec<u32>,
}

#[derive(Deserialize)]
struct Node {
    mesh: u32,
    name: String,
}

#[derive(Deserialize)]
struct Mesh {
    name: String,
    primitives: Vec<Primitive>,
}

#[derive(Deserialize)]
struct Primitive {
    attributes: Attributes,
    indices: u32,
    material: u32,
}

#[derive(Deserialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: u32,
    #[serde(rename = "NORMAL")]
    normal: u32,
    #[serde(rename = "TEXCOORD_0")]
    texcoord: u32,
}

#[derive(Deserialize)]
struct Material {
    name: String,
    #[serde(rename = "pbrMetallicRoughness")]
    pbr: Pbr,
    extras: Extras,
}

#[derive(Deserialize)]
struct Pbr {
    #[serde(rename = "metallicFactor")]
    metallic_factor: f32,
}

#[derive(Deserialize)]
struct Extras {
    texture: String,
    material: String,
}

#[derive(Deserialize)]
struct Accessor {
    #[serde(rename = "bufferView")]
    buffer_view: u32,
    #[serde(rename = "componentType")]
    component_type: u32,
    count: u32,
    #[serde(rename = "type")]
    kind: String,
    min: Option<[f32; 3]>,
    max: Option<[f32; 3]>,
}

#[derive(Deserialize)]
struct BufferView {
    #[serde(rename = "byteOffset")]
    byte_offset: u32,
    #[serde(rename = "byteLength")]
    byte_length: u32,
    target: u32,
}

#[derive(Deserialize)]
struct Buffer {
    #[serde(rename = "byteLength")]
    byte_length: u32,
}

/// A GLB file that is read: its JSON and its binary chunk.
struct Glb<'a> {
    json: Doc,
    /// The text of the JSON chunk, with its padding.
    text: &'a str,
    json_chunk: &'a [u8],
    binary: &'a [u8],
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut raw = [0; 4];
    raw.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(raw)
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    let mut raw = [0; 4];
    raw.copy_from_slice(&bytes[at..at + 4]);
    f32::from_le_bytes(raw)
}

/// Reads the container of a GLB file and its two chunks.
fn read_glb(glb: &[u8]) -> Glb<'_> {
    assert_eq!(&glb[0..4], b"glTF", "the magic");
    assert_eq!(u32_at(glb, 4), 2, "the version");
    assert_eq!(
        u32_at(glb, 8),
        u32::try_from(glb.len()).expect("a small file"),
        "the length of the file"
    );
    let json_length = usize::try_from(u32_at(glb, 12)).expect("u32");
    assert_eq!(&glb[16..20], b"JSON", "the type of the first chunk");
    let json_chunk = &glb[20..20 + json_length];
    let binary_at = 20 + json_length;
    let binary_length = usize::try_from(u32_at(glb, binary_at)).expect("u32");
    assert_eq!(
        &glb[binary_at + 4..binary_at + 8],
        b"BIN\0",
        "the type of the second chunk"
    );
    let binary = &glb[binary_at + 8..binary_at + 8 + binary_length];
    assert_eq!(
        binary_at + 8 + binary_length,
        glb.len(),
        "nothing after the binary chunk"
    );
    // The JSON is padded with spaces, so the parser sees trailing white space only.
    let text = std::str::from_utf8(json_chunk).expect("the JSON chunk is text");
    let json = serde_json::from_slice(json_chunk).expect("the JSON chunk");
    Glb {
        json,
        text,
        json_chunk,
        binary,
    }
}

impl Glb<'_> {
    /// The bytes of the data of accessor `index`.
    fn data(&self, index: usize) -> &[u8] {
        let accessor = &self.json.accessors[index];
        let view = &self.json.buffer_views[usize::try_from(accessor.buffer_view).expect("u32")];
        let start = usize::try_from(view.byte_offset).expect("u32");
        let end = start + usize::try_from(view.byte_length).expect("u32");
        &self.binary[start..end]
    }

    fn view(&self, index: usize) -> &BufferView {
        &self.json.buffer_views
            [usize::try_from(self.json.accessors[index].buffer_view).expect("u32")]
    }

    fn accessor(&self, index: usize) -> &Accessor {
        &self.json.accessors[index]
    }

    fn primitive(&self, index: usize) -> &Primitive {
        &self.json.meshes[0].primitives[index]
    }

    fn count(&self) -> usize {
        self.json.meshes[0].primitives.len()
    }

    /// The values of an accessor with `width` floats in each element.
    fn floats(&self, accessor: u32, width: usize) -> Vec<Vec<f32>> {
        let index = usize::try_from(accessor).expect("u32");
        let data = self.data(index);
        let count = usize::try_from(self.accessor(index).count).expect("u32");
        (0..count)
            .map(|element| {
                (0..width)
                    .map(|part| f32_at(data, 4 * (element * width + part)))
                    .collect()
            })
            .collect()
    }

    fn positions(&self, primitive: usize) -> Vec<[f32; 3]> {
        let accessor = self.primitive(primitive).attributes.position;
        self.floats(accessor, 3)
            .into_iter()
            .map(|value| [value[0], value[1], value[2]])
            .collect()
    }

    fn normals(&self, primitive: usize) -> Vec<[f32; 3]> {
        let accessor = self.primitive(primitive).attributes.normal;
        self.floats(accessor, 3)
            .into_iter()
            .map(|value| [value[0], value[1], value[2]])
            .collect()
    }

    fn texcoords(&self, primitive: usize) -> Vec<[f32; 2]> {
        let accessor = self.primitive(primitive).attributes.texcoord;
        self.floats(accessor, 2)
            .into_iter()
            .map(|value| [value[0], value[1]])
            .collect()
    }

    fn indices(&self, primitive: usize) -> Vec<u32> {
        let accessor = self.primitive(primitive).indices;
        let data = self.data(usize::try_from(accessor).expect("u32"));
        let count = usize::try_from(self.accessor(usize::try_from(accessor).expect("u32")).count)
            .expect("u32");
        (0..count).map(|index| u32_at(data, 4 * index)).collect()
    }

    /// The triangles of a primitive as the positions of their three corners.
    fn triangles(&self, primitive: usize) -> Vec<[[f32; 3]; 3]> {
        let positions = self.positions(primitive);
        let indices = self.indices(primitive);
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&triangle| {
                [
                    positions[usize::try_from(triangle[0]).expect("u32")],
                    positions[usize::try_from(triangle[1]).expect("u32")],
                    positions[usize::try_from(triangle[2]).expect("u32")],
                ]
            })
            .collect()
    }
}

fn offset(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    [to[0] - from[0], to[1] - from[1], to[2] - from[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A model with this one LOD, and no other.
fn one_lod(lod: LOD) -> P3D {
    let mut model = P3D::new(0x101);
    model.lods.push(lod);
    model
}

/// The corners of the sides of a box, for faces that point in. Bit 0 of a corner is x, bit 1 is
/// y, bit 2 is z.
const SIDES: [[usize; 4]; 6] = [
    [2, 6, 4, 0],
    [5, 7, 3, 1],
    [4, 5, 1, 0],
    [3, 7, 6, 2],
    [1, 3, 2, 0],
    [6, 7, 5, 4],
];

/// A box from `min` to `max` with 6 quads that point in, one normal for each face and one UV for
/// each point.
fn box_lod(min: [f32; 3], max: [f32; 3]) -> LOD {
    let mut lod = LOD::new(1.0);
    for corner in 0..8 {
        let mut point = Point::new();
        let at = |axis: usize| {
            if corner & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        };
        point.coords = (at(0), at(1), at(2));
        lod.points.push(point);
    }
    for side in SIDES {
        let mut face = Face::new();
        face.texture = "box_co.paa".to_string();
        face.material = "box.rvmat".to_string();
        face.vertices = side
            .iter()
            .map(|&corner| {
                let mut vertex = Vertex::new();
                vertex.point_index = u32::try_from(corner).expect("a corner of a box");
                let coords = lod.points[corner].coords;
                vertex.uv = (coords.0, coords.1);
                vertex
            })
            .collect();
        // The direction of the face points into the box, as the faces of an MLOD do.
        let coords = |at: usize| {
            let point = &lod.points[side[at]];
            [point.coords.0, point.coords.1, point.coords.2]
        };
        let normal = cross(offset(coords(0), coords(1)), offset(coords(0), coords(2)));
        let length = dot(normal, normal).sqrt();
        let normal = [normal[0] / length, normal[1] / length, normal[2] / length];
        lod.face_normals.push((normal[0], normal[1], normal[2]));
        let normal_index = u32::try_from(lod.face_normals.len() - 1).expect("a normal");
        for vertex in &mut face.vertices {
            vertex.normal_index = normal_index;
        }
        lod.faces.push(face);
    }
    lod
}

#[test]
fn the_container_is_correct() {
    let model = one_lod(box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    let glb = to_glb(&model, &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);

    // Both chunks are padded to 4 bytes, the JSON with spaces.
    assert_eq!(read.json_chunk.len() % 4, 0, "the JSON chunk is padded");
    assert_eq!(read.binary.len() % 4, 0, "the binary chunk is padded");
    let end = read.text.trim_end_matches(' ').len();
    assert!(
        read.json_chunk[end..].iter().all(|&byte| byte == b' '),
        "the padding of the JSON is spaces"
    );
    let length = usize::try_from(read.json.buffers[0].byte_length).expect("u32");
    assert_eq!(length, read.binary.len(), "the buffer is the binary chunk");

    // The order of the fields is the one of the structures that write them.
    assert!(
        read.text.starts_with(
            "{\"asset\":{\"version\":\"2.0\",\"generator\":\"dayzmake\"},\"scene\":0,\"scenes\":"
        ),
        "{}",
        read.text
    );
    assert_eq!(read.json.asset.version, "2.0");
    assert_eq!(read.json.asset.generator, "dayzmake");

    // One scene with one node and one mesh, whose names are the name of the LOD.
    assert_eq!(read.json.scene, 0);
    assert_eq!(read.json.scenes.len(), 1);
    assert_eq!(read.json.scenes[0].nodes, [0]);
    assert_eq!(read.json.nodes.len(), 1);
    assert_eq!(read.json.nodes[0].mesh, 0);
    assert_eq!(read.json.nodes[0].name, "Resolution 1");
    assert_eq!(read.json.meshes.len(), 1);
    assert_eq!(read.json.meshes[0].name, "Resolution 1");

    // The views of the vertex data and of the indexes have their targets.
    let primitive = read.primitive(0);
    for accessor in [
        primitive.attributes.position,
        primitive.attributes.normal,
        primitive.attributes.texcoord,
    ] {
        let accessor = usize::try_from(accessor).expect("u32");
        assert_eq!(read.view(accessor).target, 34962, "vertex data");
        assert_eq!(read.accessor(accessor).component_type, 5126, "floats");
        assert_eq!(read.view(accessor).byte_offset % 4, 0, "the alignment");
    }
    let indices = usize::try_from(primitive.indices).expect("u32");
    assert_eq!(read.view(indices).target, 34963, "indexes");
    assert_eq!(read.accessor(indices).component_type, 5125, "unsigned int");
    assert_eq!(read.accessor(indices).kind, "SCALAR");
    assert_eq!(read.view(indices).byte_offset % 4, 0, "the alignment");

    // `POSITION` has the box of its values.
    let position = read.accessor(usize::try_from(primitive.attributes.position).expect("u32"));
    assert_eq!(position.kind, "VEC3");
    assert_eq!(position.min, Some([-1.0, 0.0, 0.0]));
    assert_eq!(position.max, Some([0.0, 2.0, 3.0]));

    // A text that is not a multiple of 4 bytes gets the padding, and it reads the same.
    let mut padded = Vec::new();
    for length in 1..=8 {
        let mut lod = box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
        lod.faces[0].texture = "t".repeat(length);
        let glb = to_glb(&one_lod(lod), &GlbOptions::new()).expect("to GLB");
        let read = read_glb(&glb);
        assert_eq!(read.json_chunk.len() % 4, 0);
        assert_eq!(read.json.materials[0].extras.texture, "t".repeat(length));
        padded.push(read.json_chunk.ends_with(b" "));
    }
    assert!(
        padded.contains(&true),
        "one of these names needs the padding"
    );
}

#[test]
fn a_solid_faces_out_and_is_not_mirrored() {
    let model = one_lod(box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    // The box points in, as `model check` wants it.
    let findings: Vec<&str> = model
        .check(&CheckOptions::new())
        .iter()
        .map(|finding| finding.code)
        .filter(|code| *code == "model-part-inside-out")
        .collect();
    assert_eq!(findings, Vec::<&str>::new(), "the box points in");

    let glb = to_glb(&model, &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);
    let position = usize::try_from(read.primitive(0).attributes.position).expect("u32");
    assert_eq!(read.accessor(position).min, Some([-1.0, 0.0, 0.0]));
    assert_eq!(read.accessor(position).max, Some([0.0, 2.0, 3.0]));

    // The volume of the box, from the triangles that point out: 1 * 2 * 3.
    let mut volume = 0.0;
    for [a, b, c] in read.triangles(0) {
        volume += dot(a, cross(b, c)) / 6.0;
    }
    assert!((volume - 6.0).abs() < 1e-4, "the volume is {volume}");

    // Each normal points out of its triangle, and it has the length 1.
    let normals = read.normals(0);
    let index = read.indices(0);
    for triangle in index.as_chunks::<3>().0 {
        let corners: Vec<[f32; 3]> = triangle
            .iter()
            .map(|&at| read.positions(0)[usize::try_from(at).expect("u32")])
            .collect();
        let normal = normals[usize::try_from(triangle[0]).expect("u32")];
        let out = cross(
            offset(corners[0], corners[1]),
            offset(corners[0], corners[2]),
        );
        assert!(dot(normal, out) > 0.0, "{normal:?} against {out:?}");
        let length = dot(normal, normal).sqrt();
        assert!((length - 1.0).abs() < 1e-3, "the length is {length}");
    }

    // A quad gives the two triangles (0, 1, 2) and (0, 2, 3): the second one starts at the first
    // corner of the quad.
    for quad in read.indices(0).as_chunks::<6>().0 {
        assert_eq!(
            quad[3], quad[0],
            "the second triangle starts at the first corner"
        );
    }
}

#[test]
fn there_is_one_material_for_each_pair() {
    let mut lod = LOD::new(1.0);
    lod.points = (0..4).map(|_| Point::new()).collect();
    lod.points[1].coords = (1.0, 0.0, 0.0);
    lod.points[2].coords = (0.0, 1.0, 0.0);
    lod.points[3].coords = (1.0, 1.0, 0.0);
    lod.face_normals.push((0.0, 0.0, -1.0));
    let pairs = [
        ("a.paa", "a.rvmat"),
        ("b.paa", "a.rvmat"),
        ("a.paa", "a.rvmat"),
    ];
    let corners = [[0, 1, 2], [0, 1, 3], [1, 2, 3]];
    for (pair, corners) in pairs.into_iter().zip(corners) {
        let mut face = Face::new();
        face.texture = pair.0.to_string();
        face.material = pair.1.to_string();
        face.vertices = corners
            .iter()
            .map(|&index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    let glb = to_glb(&one_lod(lod), &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);

    assert_eq!(read.count(), 2, "two pairs");
    assert_eq!(read.json.materials.len(), 2);
    assert_eq!(read.json.materials[0].name, "a.paa | a.rvmat");
    assert_eq!(read.json.materials[0].extras.texture, "a.paa");
    assert_eq!(read.json.materials[0].extras.material, "a.rvmat");
    assert_eq!(read.json.materials[1].name, "b.paa | a.rvmat");
    assert_eq!(read.json.materials[1].extras.texture, "b.paa");
    for (index, material) in read.json.materials.iter().enumerate() {
        assert_eq!(material.pbr.metallic_factor, 0.0);
        assert_eq!(
            usize::try_from(read.primitive(index).material).expect("u32"),
            index,
            "the material of a primitive is its own"
        );
    }
    // The order of the primitives is the order of the first face of each pair.
    assert_eq!(read.indices(0).len(), 6, "the first and the third face");
    assert_eq!(read.indices(1).len(), 3);
}

#[test]
fn corners_with_equal_values_share_a_vertex() {
    let glb = to_glb(
        &one_lod(box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0])),
        &GlbOptions::new(),
    )
    .expect("to GLB");
    let read = read_glb(&glb);
    // 8 points, each with one UV and with the normal of each of its 3 faces.
    assert_eq!(read.positions(0).len(), 24);
    assert_eq!(read.normals(0).len(), 24);
    assert_eq!(read.texcoords(0).len(), 24);
    // 6 quads give 12 triangles.
    assert_eq!(read.indices(0).len(), 36);
}

#[test]
fn the_same_model_gives_the_same_bytes() {
    let model = one_lod(box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    let first = to_glb(&model, &GlbOptions::new()).expect("to GLB");
    let second = to_glb(&model, &GlbOptions::default()).expect("to GLB");
    assert_eq!(first, second);
    // A model that a file gives again gives the same bytes.
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    let back = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    assert_eq!(to_glb(&back, &GlbOptions::new()).expect("to GLB"), first);
}

#[test]
fn a_zero_normal_gets_the_direction_of_its_face() {
    let mut lod = LOD::new(1.0);
    lod.points = vec![Point::new(); 4];
    lod.points[1].coords = (1.0, 0.0, 0.0);
    lod.points[2].coords = (0.0, 1.0, 0.0);
    lod.points[3].coords = (1.0, 1.0, 0.0);
    // A zero normal, a normal that is not finite, and a normal that is finite.
    lod.face_normals = vec![
        (0.0, 0.0, 0.0),
        (f32::NAN, 0.0, 0.0),
        (f32::INFINITY, 0.0, 0.0),
        (0.0, 0.0, 1.0),
    ];
    let corners = [[0, 1, 2], [1, 3, 2], [0, 1, 2], [0, 1, 2]];
    for (at, corners) in corners.into_iter().enumerate() {
        let mut face = Face::new();
        face.vertices = corners
            .iter()
            .map(|&index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                vertex.normal_index = u32::try_from(at).expect("a normal");
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    let glb = to_glb(&one_lod(lod), &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);
    // The three corners lie at z = 0 and their face points in before the mirror, so it points
    // out after it: (0, 0, -1). The third normal is the same direction, and it has the length 1.
    for normal in read.normals(0) {
        assert!((normal[2] + 1.0).abs() < 1e-3, "{normal:?}");
        assert!(normal[0].abs() < 1e-3, "{normal:?}");
        assert!(normal[1].abs() < 1e-3, "{normal:?}");
    }
    assert_eq!(read.triangles(0).len(), 4);

    // A face without area has the direction (0, 1, 0).
    let mut flat = LOD::new(1.0);
    flat.points = vec![Point::new(); 3];
    flat.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    flat.faces.push(face);
    let glb = to_glb(&one_lod(flat), &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);
    // The three corners are one vertex, because their position, their normal and their UV are
    // equal.
    assert_eq!(read.normals(0), [[0.0, 1.0, 0.0]]);
    assert_eq!(read.indices(0), [0, 0, 0]);
}

/// The normals of a face with these points and a normal without length.
fn fallback_normals(points: &[(f32, f32, f32)]) -> Vec<[f32; 3]> {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    for (index, &coords) in points.iter().enumerate() {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
        let mut vertex = Vertex::new();
        vertex.point_index = u32::try_from(index).expect("a point");
        face.vertices.push(vertex);
    }
    lod.faces.push(face);
    let glb = to_glb(&one_lod(lod), &GlbOptions::new()).expect("to GLB");
    read_glb(&glb).normals(0)
}

#[test]
fn the_direction_of_a_face_works_for_each_size_and_for_a_quad() {
    for size in [1.0e-30, 1.0, 1.0e30, f32::MAX] {
        let normals = fallback_normals(&[(0.0, 0.0, 0.0), (size, 0.0, 0.0), (0.0, size, 0.0)]);
        assert_eq!(normals, [[0.0, 0.0, -1.0]; 3], "size {size}");
    }
    // The first three corners of this quad are on one line, but the quad has an area.
    let normals = fallback_normals(&[
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (2.0, 0.0, 0.0),
        (0.0, 2.0, 0.0),
    ]);
    assert_eq!(normals, [[0.0, 0.0, -1.0]; 4]);
}

#[test]
fn to_glb_refuses() {
    // A point of a face that is not finite.
    let mut lod = box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
    lod.points[0].coords.0 = f32::INFINITY;
    let error = to_glb(&one_lod(lod), &GlbOptions::new()).expect_err("a point");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("not finite"), "{error}");

    // A UV of a face that is not finite.
    let mut lod = box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
    lod.faces[0].vertices[1].uv.1 = f32::NAN;
    let error = to_glb(&one_lod(lod), &GlbOptions::new()).expect_err("a UV");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("not finite"), "{error}");

    // A point that is not finite and that no face uses is no error.
    let mut lod = box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
    let mut loose = Point::new();
    loose.coords = (f32::NAN, f32::NAN, f32::NAN);
    lod.points.push(loose);
    to_glb(&one_lod(lod), &GlbOptions::new()).expect("a loose point");

    // A model without a visual LOD.
    let mut model_without = P3D::new(0x101);
    let mut geometry = LOD::new(1.0e13);
    geometry.points = vec![Point::new(); 3];
    geometry.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    geometry.faces.push(face);
    model_without.lods.push(geometry);
    let error = to_glb(&model_without, &GlbOptions::new()).expect_err("no visual LOD");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(
        error.to_string(),
        "the model has no visual LOD; select a LOD"
    );
    // With the index it is written.
    let options = GlbOptions::new().with_lod(0);
    to_glb(&model_without, &options).expect("the LOD of the index");

    // An index out of range.
    let options = GlbOptions::new().with_lod(1);
    let error = to_glb(&model_without, &options).expect_err("an index");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);

    // A LOD without faces.
    let error = to_glb(&one_lod(LOD::new(1.0)), &GlbOptions::new()).expect_err("no faces");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "the LOD has no faces");
}

#[test]
fn without_the_proxies_the_triangles_of_the_proxies_are_gone() {
    let mut solid = one_lod(box_lod([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    solid.lods[0]
        .add_proxy("dz\\x", 1, &ProxyPlacement::at([9.0, 9.0, 9.0]))
        .expect("add the proxy");
    let with = to_glb(&solid, &GlbOptions::new()).expect("with the proxy");
    let with = read_glb(&with);
    let all: usize = (0..with.count()).map(|at| with.indices(at).len()).sum();
    assert_eq!(with.count(), 2, "the geometry and the proxy of a model");
    assert_eq!(all, 6 * 6 + 3, "6 quads and the triangle of the proxy");

    let options = GlbOptions::new().without_proxies();
    let without = to_glb(&solid, &options).expect("without the proxy");
    let without = read_glb(&without);
    let all: usize = (0..without.count())
        .map(|at| without.indices(at).len())
        .sum();
    assert_eq!(without.count(), 1, "the proxy has a material of its own");
    assert_eq!(all, 6 * 6, "the faces of the box only");

    // A LOD that has no faces after the proxies are gone.
    let mut only_proxy = one_lod(LOD::new(1.0));
    only_proxy.lods[0]
        .add_proxy("dz\\x", 1, &ProxyPlacement::at([0.0; 3]))
        .expect("add the proxy");
    let error = to_glb(&only_proxy, &options).expect_err("no faces");
    assert_eq!(error.to_string(), "the LOD has no faces");
    to_glb(&only_proxy, &GlbOptions::new()).expect("the triangle of the proxy");
}

#[test]
fn a_lod_with_too_many_pairs_is_refused() {
    // The limit of the pairs of texture and material of one LOD.
    const LIMIT: usize = 10_000;
    let faces = |count: usize| {
        let mut lod = LOD::new(1.0);
        lod.points = vec![Point::new(); 3];
        lod.points[1].coords = (1.0, 0.0, 0.0);
        lod.points[2].coords = (0.0, 1.0, 0.0);
        lod.face_normals.push((0.0, 0.0, 0.0));
        for number in 0..count {
            let mut face = Face::new();
            face.texture = format!("t{number}.paa");
            face.material = "m.rvmat".to_string();
            face.vertices = (0..3)
                .map(|index| {
                    let mut vertex = Vertex::new();
                    vertex.point_index = index;
                    vertex
                })
                .collect();
            lod.faces.push(face);
        }
        lod
    };
    let glb = to_glb(&one_lod(faces(LIMIT)), &GlbOptions::new()).expect("the limit");
    assert_eq!(read_glb(&glb).count(), LIMIT);

    let error = to_glb(&one_lod(faces(LIMIT + 1)), &GlbOptions::new()).expect_err("over the limit");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    let message = error.to_string();
    assert!(message.contains("10001"), "{message}");
    assert!(message.contains("10000"), "{message}");
}

/// The name of a material whose names are empty, see the module of the GLB file.
#[test]
fn a_pair_without_names_has_a_name_of_its_own() {
    let face = |texture: &str, material: &str| {
        let mut face = Face::new();
        face.texture = texture.to_string();
        face.material = material.to_string();
        face.vertices = (0..3)
            .map(|index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                vertex
            })
            .collect();
        face
    };
    let mut lod = LOD::new(1.0);
    lod.points = vec![Point::new(); 3];
    lod.points[1].coords = (1.0, 0.0, 0.0);
    lod.points[2].coords = (0.0, 1.0, 0.0);
    lod.face_normals.push((0.0, 0.0, 0.0));
    lod.faces = vec![face("", ""), face("a.paa", ""), face("", "a.rvmat")];
    let glb = to_glb(&one_lod(lod), &GlbOptions::new()).expect("to GLB");
    let read = read_glb(&glb);
    assert_eq!(read.json.materials[0].name, "(none)");
    assert_eq!(read.json.materials[0].extras.texture, "");
    assert_eq!(read.json.materials[0].extras.material, "");
    assert_eq!(read.json.materials[1].name, "a.paa");
    assert_eq!(read.json.materials[2].name, "a.rvmat");
}
