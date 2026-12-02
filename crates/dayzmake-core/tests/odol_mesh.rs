//! Reading the mesh of an ODOL LOD: positions, normals, UVs, triangles, sections, proxies and
//! selections, and the LODs a caller asks for.

#![expect(
    clippy::unwrap_used,
    reason = "tests of the reader; a failure is the point"
)]

#[cfg(test)]
#[path = "support/odol_builder.rs"]
mod odol_builder;

use std::io::Cursor;

use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use odol_builder::{Mesh, build_mesh};

/// The options that decode the mesh of every LOD.
fn all_meshes() -> ReadOptions {
    ReadOptions::new().meshes(MeshLods::All)
}

/// Reads a model with the mesh of every LOD.
fn read_all(bytes: &[u8]) -> Odol {
    Odol::read_with(&mut Cursor::new(bytes), &all_meshes()).unwrap()
}

/// Whether two values agree within the packing error of the format.
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// Four positions of a quad on the ground, for the tests that need vertices.
const POSITIONS: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 0.0, 1.0],
    [0.0, 0.0, 1.0],
];

#[test]
fn positions_normals_and_uvs_round_trip() {
    let normals = [
        [0.0, 0.0, -1.0],
        [0.0, -1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
    ];
    let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            normals: &normals,
            uvs: &uvs,
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let lod = &model.lods[0];
    assert!(lod.mesh_error.is_none(), "{:?}", lod.mesh_error);
    let mesh = lod.mesh.as_ref().expect("a mesh");

    assert_eq!(mesh.positions.len(), POSITIONS.len());
    for (got, want) in mesh.positions.iter().zip(&POSITIONS) {
        for axis in 0..3 {
            assert!(near(got[axis], want[axis]), "{got:?} for {want:?}");
        }
    }
    assert_eq!(mesh.normals.len(), normals.len());
    for (got, want) in mesh.normals.iter().zip(&normals) {
        for axis in 0..3 {
            assert!(near(got[axis], want[axis]), "{got:?} for {want:?}");
        }
    }
    assert_eq!(mesh.uvs.len(), uvs.len());
    for (got, want) in mesh.uvs.iter().zip(&uvs) {
        for axis in 0..2 {
            assert!(near(got[axis], want[axis]), "{got:?} for {want:?}");
        }
    }
    // the listing still reports the counts of the file
    assert_eq!(lod.vertex_count, 4);
    assert_eq!(mesh.triangles.len(), 0);
}

#[test]
fn a_quad_becomes_two_triangles_and_sections_count_them() {
    // a triangle (8 units), a quad (10 units) and another triangle: 26 units in total
    let faces: [&[u16]; 3] = [&[0, 1, 2], &[0, 1, 3, 2], &[2, 1, 0]];
    let sections = [(0u32, 8u32, 0i16, 0i32), (8, 18, 1, 0), (18, 26, -1, -1)];
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            faces: &faces,
            sections: &sections,
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let mesh = model.lods[0].mesh.as_ref().expect("a mesh");
    // the quad `0 1 3 2` becomes `0 1 3` and `0 3 2`, in file order
    assert_eq!(
        mesh.triangles,
        vec![[0, 1, 2], [0, 1, 3], [0, 3, 2], [2, 1, 0]]
    );
    // the sections count triangles, not faces
    let ranges: Vec<(u32, u32)> = mesh
        .sections
        .iter()
        .map(|section| (section.first_triangle, section.triangle_count))
        .collect();
    assert_eq!(ranges, [(0, 1), (1, 2), (3, 1)]);
    // a section names its texture and its material, or neither
    assert_eq!(mesh.sections[0].texture, Some(0));
    assert_eq!(mesh.sections[0].material, Some(0));
    assert_eq!(mesh.sections[1].texture, Some(1));
    assert_eq!(mesh.sections[2].texture, None);
    assert_eq!(mesh.sections[2].material, None);
}

#[test]
fn proxies_carry_their_transform() {
    let matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0];
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            proxy: Some((matrix, 2)),
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let mesh = model.lods[0].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.proxies.len(), 1);
    let proxy = &mesh.proxies[0];
    assert_eq!(proxy.model, "\\dz\\proxy\\thing.p3d");
    assert_eq!(
        proxy.transform,
        [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 2.0],
            [0.0, 0.0, 1.0, 3.0]
        ]
    );
    assert_eq!(proxy.selection, 2);
    // the listing keeps the model path
    assert_eq!(model.lods[0].proxies, ["\\dz\\proxy\\thing.p3d"]);
}

#[test]
fn selections_list_their_vertices() {
    let selections: [(&str, &[u16]); 2] = [("body", &[2, 0]), ("top", &[1])];
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            selections: &selections,
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    assert_eq!(model.lods[0].selections, ["body", "top"]);
    let mesh = model.lods[0].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.selections.len(), 2);
    // the order of the indices is the order of the selection
    assert_eq!(mesh.selections[0].name, "body");
    assert_eq!(mesh.selections[0].vertices, vec![2, 0]);
    assert_eq!(mesh.selections[1].name, "top");
    assert_eq!(mesh.selections[1].vertices, vec![1]);
}

#[test]
fn only_the_asked_lods_get_meshes() {
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            faces: &[&[0, 1, 2]],
            ..Mesh::default()
        },
        &Mesh {
            positions: &POSITIONS,
            faces: &[&[0, 1, 2]],
            ..Mesh::default()
        },
    );
    // the LOD with resolution 1, and not the Geometry LOD
    let options = ReadOptions::new().meshes(MeshLods::Resolutions(vec![1.0]));
    let model = Odol::read_with(&mut Cursor::new(&bytes), &options).unwrap();
    assert!(model.lods[0].mesh.is_some());
    assert!(model.lods[1].mesh.is_none());
    assert!(model.lods[1].mesh_error.is_none());
    // the default asks for no mesh at all
    let model = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    for lod in &model.lods {
        assert!(lod.mesh.is_none() && lod.mesh_error.is_none());
    }
    // and MeshLods::All decodes both
    let model = read_all(&bytes);
    for lod in &model.lods {
        assert!(lod.mesh.is_some(), "{:?}", lod.mesh_error);
        assert!(lod.mesh_error.is_none());
    }
}

#[test]
fn an_undecodable_mesh_keeps_the_listing() {
    // the position table announces more vertices than the reader accepts
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            position_count: Some(0x00FF_FFFF),
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let lod = &model.lods[0];
    assert!(lod.mesh.is_none());
    let reason = lod.mesh_error.as_deref().expect("a reason");
    assert!(reason.contains("vertices"), "{reason}");
    // the listing is complete
    assert_eq!(lod.textures, ["\\dz\\tex_a_co.paa", "\\dz\\tex_b_co.paa"]);
    assert_eq!(lod.properties, [("class".to_string(), "house".to_string())]);
    // the other LOD is unaffected
    assert!(model.lods[1].mesh.is_some());
}

#[test]
fn a_proxy_with_a_nan_transform_is_rejected() {
    for bad in [f32::NAN, f32::INFINITY] {
        let matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, bad, 3.0];
        let bytes = build_mesh(
            &Mesh {
                positions: &POSITIONS,
                proxy: Some((matrix, 1)),
                ..Mesh::default()
            },
            &Mesh::default(),
        );
        let model = read_all(&bytes);
        let lod = &model.lods[0];
        assert!(lod.mesh.is_none(), "{bad} reached the caller");
        let reason = lod.mesh_error.as_deref().expect("a reason");
        assert!(reason.contains("proxy"), "{reason}");
        // the listing keeps the proxy path
        assert_eq!(lod.proxies, ["\\dz\\proxy\\thing.p3d"]);
    }
}

#[test]
fn an_index_past_the_vertices_is_an_error_not_a_panic() {
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            faces: &[&[0, 1, 9]],
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let lod = &model.lods[0];
    assert!(lod.mesh.is_none());
    let reason = lod.mesh_error.as_deref().expect("a reason");
    assert!(reason.contains('9'), "{reason}");
    assert_eq!(lod.face_count, 1);
}

#[test]
fn a_geometry_lod_without_vertices_has_no_faces_to_map() {
    // some models have a Geometry LOD with faces and no vertices: it reads, without triangles
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            ..Mesh::default()
        },
        &Mesh {
            faces: &[&[0, 1, 2]],
            ..Mesh::default()
        },
    );
    let model = read_all(&bytes);
    let mesh = model.lods[1].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.positions.len(), 0);
    assert_eq!(mesh.triangles.len(), 0);
    assert!(model.lods[1].mesh_error.is_none());
}

#[test]
fn compressed_positions_and_normals_are_read() {
    // 120 positions and normals are 1440 and 480 bytes: the format stores arrays of 1024 bytes
    // and more as an LZO stream
    let positions: Vec<[f32; 3]> = (0..120_u8).map(|i| [f32::from(i), 0.0, 1.0]).collect();
    let normals: Vec<[f32; 3]> = (0..120_u8)
        .map(|i| [0.0, 0.0, if i % 2 == 0 { -1.0 } else { 1.0 }])
        .collect();
    let uvs: Vec<[f32; 2]> = (0..120_u8).map(|i| [f32::from(i) / 120.0, 0.5]).collect();
    let bytes = build_mesh(
        &Mesh {
            positions: &positions,
            normals: &normals,
            uvs: &uvs,
            faces: &[&[0, 60, 119]],
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let mesh = model.lods[0].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.positions.len(), 120);
    assert!(near(mesh.positions[119][0], 119.0));
    assert_eq!(mesh.normals.len(), 120);
    assert!(near(mesh.normals[1][2], 1.0));
    assert!(near(mesh.uvs[60][0], 0.5));
    assert_eq!(mesh.triangles, vec![[0, 60, 119]]);
}

#[test]
fn the_geometry_lod_mesh_is_read() {
    let bytes = build_mesh(
        &Mesh::default(),
        &Mesh {
            positions: &POSITIONS,
            faces: &[&[0, 1, 2, 3]],
            sections: &[(0, 10, -1, -1)],
            ..Mesh::default()
        },
    );
    let model = read_all(&bytes);
    let mesh = model.lods[1].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.positions.len(), 4);
    assert_eq!(mesh.triangles, vec![[0, 1, 2], [0, 2, 3]]);
    assert_eq!(mesh.sections.len(), 1);
    assert_eq!(mesh.sections[0].triangle_count, 2);
    // LOD 1 has no texture, so a section names none
    assert_eq!(mesh.sections[0].texture, None);
}

#[test]
fn a_filled_array_longer_than_the_positions_is_a_mesh_error() {
    // one 4-byte value announced for 3 000 000 vertices: the reader must not allocate for the count
    for (filled_uvs, filled_normals, what) in [
        (Some(3_000_000), None, "UV"),
        (None, Some(3_000_000), "normals"),
    ] {
        let bytes = build_mesh(
            &Mesh {
                positions: &POSITIONS,
                normals: &[[0.0, 1.0, 0.0]; 4],
                uvs: &[[0.0, 0.0]; 4],
                filled_uvs,
                filled_normals,
                ..Mesh::default()
            },
            &Mesh::default(),
        );
        let model = read_all(&bytes);
        let lod = &model.lods[0];
        assert!(lod.mesh.is_none(), "{what}: the mesh is refused");
        let reason = lod.mesh_error.as_deref().expect("a reason");
        assert!(reason.contains(what), "{what}: {reason}");
    }
}

#[test]
fn a_filled_array_of_the_vertex_count_reads() {
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            filled_uvs: Some(4),
            filled_normals: Some(4),
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let mesh = model.lods[0].mesh.as_ref().expect("the mesh reads");
    assert_eq!(mesh.normals.len(), 4);
    assert_eq!(mesh.uvs.len(), 4);
}
