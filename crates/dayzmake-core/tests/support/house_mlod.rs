//! The meshes of a synthetic model as the bytes of an MLOD file, for the tests of the floor plans.

use dayzmake_core::building::{Mesh, Meshes};
use dayzmake_core::odol::{RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};

fn lod(resolution: f32, mesh: &Mesh) -> LOD {
    let mut lod = LOD::new(resolution);
    lod.points = mesh
        .positions
        .iter()
        .map(|&[x, y, z]| {
            let mut point = Point::new();
            point.coords = (x, y, z);
            point
        })
        .collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    for triangle in &mesh.triangles {
        let mut face = Face::new();
        face.vertices = triangle
            .iter()
            .map(|&index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    for selection in &mesh.selections {
        let mut data = vec![0; mesh.positions.len() + mesh.triangles.len()];
        for &face in &selection.triangles {
            data[mesh.positions.len() + face as usize] = 1;
            for &point in &mesh.triangles[face as usize] {
                data[point as usize] = 1;
            }
        }
        lod.taggs.push(Tagg::new(1, selection.name.clone(), data));
    }
    lod
}

/// The collision mesh as the Geometry LOD and the floors as the Roadway LOD.
pub fn mlod(meshes: &Meshes) -> Vec<u8> {
    let mut model = P3D::new(0x101);
    model.lods.push(lod(RESOLUTION_GEOMETRY, &meshes.collision));
    if let Some(road) = &meshes.roadway {
        model.lods.push(lod(RESOLUTION_ROADWAY, road));
    }
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}
