//! Test helper: a model for the copies of a collision LOD (`P3D::copy_lod`, `model edit
//! --copy-lod`).
//!
//! The Geometry LOD is a box of 1 m in `Component01` with the face 3 without a material, the moving
//! selection `lid`, a proxy triangle, the mass, the tags that follow the points and the faces, and
//! the properties `autocenter` and `class`. The visual LOD is a box of 2 m, so the box of that LOD
//! is no box of the Geometry LOD. `model check` reports notes only.
#![allow(
    dead_code,
    reason = "shared by several test crates; not all of them use every item"
)]

use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};

/// The resolution number of a Geometry LOD.
pub const GEOMETRY: f32 = 1.0e13;
/// The resolution number of a View Geometry LOD.
pub const VIEW_GEOMETRY: f32 = 6.0e15;
/// The resolution number of a Fire Geometry LOD.
pub const FIRE_GEOMETRY: f32 = 7.0e15;

/// The material of the faces of the fixture, except the face 3.
pub const MATERIAL: &str = "dz\\data\\data\\penetration\\wood.rvmat";
/// The material that a copy gives the faces that have none.
pub const COPY_MATERIAL: &str = "dz\\data\\data\\penetration\\metal.rvmat";

/// The name of the selection of the proxy triangle of the Geometry LOD.
pub const PROXY: &str = "proxy:dz\\x\\lid.001";

/// The points of the Geometry LOD: eight of the box and three of the proxy triangle.
pub const POINTS: usize = 11;
/// The faces of the Geometry LOD: six quads of the box and the triangle of the proxy.
pub const FACES: usize = 7;
/// The corners of the faces of the Geometry LOD.
pub const CORNERS: usize = 27;

/// The quads of a closed box. The bit 2 of a point index is its x, the bit 1 its y and the bit 0 its
/// z. Each quad has its inward normal.
const QUADS: [([u32; 4], (f32, f32, f32)); 6] = [
    ([2, 3, 1, 0], (1.0, 0.0, 0.0)),
    ([5, 7, 6, 4], (-1.0, 0.0, 0.0)),
    ([1, 5, 4, 0], (0.0, 1.0, 0.0)),
    ([6, 7, 3, 2], (0.0, -1.0, 0.0)),
    ([4, 6, 2, 0], (0.0, 0.0, 1.0)),
    ([3, 7, 5, 1], (0.0, 0.0, -1.0)),
];

fn floats(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn indices(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// The 128 bytes of a `#Property#` tag.
fn property(name: &str, value: &str) -> Vec<u8> {
    let mut data = Vec::new();
    for field in [name, value] {
        let mut bytes = field.as_bytes().to_vec();
        bytes.resize(64, 0);
        data.extend(bytes);
    }
    data
}

/// The weight bytes of a selection of a LOD with these counts, for these points and faces.
fn weights(points: usize, faces: usize, in_points: &[usize], in_faces: &[usize]) -> Vec<u8> {
    let mut data = vec![0; points];
    for &point in in_points {
        if let Some(byte) = data.get_mut(point) {
            *byte = 1;
        }
    }
    data.resize(points + faces, 0);
    for &face in in_faces {
        if let Some(byte) = data.get_mut(points + face) {
            *byte = 1;
        }
    }
    data
}

/// A closed box from the origin to `size` in each axis, with `material` on each face.
fn box_lod(resolution: f32, size: f32, material: Option<&str>) -> LOD {
    let mut lod = LOD::new(resolution);
    for index in 0..8u32 {
        let at = |bit: u32| if index >> bit & 1 == 0 { 0.0 } else { size };
        let mut point = Point::new();
        point.coords = (at(2), at(1), at(0));
        lod.points.push(point);
    }
    for (normal_index, (corners, normal)) in (0u32..).zip(QUADS) {
        lod.face_normals.push(normal);
        let mut face = Face::new();
        for &point in &corners {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            vertex.normal_index = normal_index;
            face.vertices.push(vertex);
        }
        if let Some(material) = material {
            face.material = material.to_string();
        }
        lod.faces.push(face);
    }
    lod
}

/// The visual LOD of the fixture: a closed box of 2 m.
pub fn visual_lod() -> LOD {
    box_lod(1.0, 2.0, Some(MATERIAL))
}

/// The Geometry LOD of the fixture: see the module documentation.
pub fn house_lod(resolution: f32) -> LOD {
    let mut lod = box_lod(resolution, 1.0, Some(MATERIAL));
    if let Some(face) = lod.faces.get_mut(3) {
        face.material.clear();
    }
    // the three points and the triangle of the proxy
    for coords in [[10.0, 10.0, 10.0], [10.0, 10.5, 10.0], [10.5, 10.0, 10.0]] {
        let mut point = Point::new();
        point.coords = coords.into();
        lod.points.push(point);
    }
    let mut triangle = Face::new();
    for point_index in 8..11u32 {
        let mut vertex = Vertex::new();
        vertex.point_index = point_index;
        vertex.normal_index = 6;
        triangle.vertices.push(vertex);
    }
    // a file has a fourth, unused vertex for a triangle
    triangle.spare_vertex = Some(Vertex::new());
    lod.faces.push(triangle);
    lod.face_normals.push((0.0, 0.0, 1.0));

    let box_points: Vec<usize> = (0..8).collect();
    let box_faces: Vec<usize> = (0..6).collect();
    let mut frame = 0.5f32.to_le_bytes().to_vec();
    frame.extend(floats(&[0.0; POINTS * 3]));
    let mut uvs = 0u32.to_le_bytes().to_vec();
    for corner in 0..CORNERS {
        let at = u8::try_from(corner).map_or(0.0, f32::from);
        uvs.extend(floats(&[at, at + 0.5]));
    }
    lod.taggs = vec![
        Tagg::new(1, "#SharpEdges#", indices(&[0, 1, 1, 2])),
        Tagg::new(1, "#Property#", property("autocenter", "0")),
        Tagg::new(1, "#Property#", property("class", "house")),
        Tagg::new(1, "#Mass#", floats(&[1.0; POINTS])),
        Tagg::new(1, "#UVSet#", uvs),
        Tagg::new(1, "#Animation#", frame),
        Tagg::new(1, "#Selected#", weights(POINTS, FACES, &[8], &[])),
        Tagg::new(1, "lid", weights(POINTS, FACES, &[2, 3], &[])),
        Tagg::new(
            1,
            "Component01",
            weights(POINTS, FACES, &box_points, &box_faces),
        ),
        Tagg::new(1, PROXY, weights(POINTS, FACES, &[8, 9, 10], &[6])),
    ];
    lod
}

/// The model of the fixture: the visual LOD and the Geometry LOD.
pub fn house_model() -> P3D {
    let mut model = P3D::new(0x101);
    model.lods.push(visual_lod());
    model.lods.push(house_lod(GEOMETRY));
    model
}
