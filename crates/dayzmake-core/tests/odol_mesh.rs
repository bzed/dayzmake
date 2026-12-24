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

use dayzmake_core::rvmat::UvTransform;

use dayzmake_core::odol::{
    MeshLods, Odol, RESOLUTION_GEOMETRY, RESOLUTION_MEMORY, RESOLUTION_ROADWAY, ReadOptions,
};
use odol_builder::{
    IDENTITY_UV, Knobs, MaterialSpec, Mesh, build, build_lods, build_mesh, build_mesh_with,
};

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

/// The resolution of the memory LOD as the game files store it (10¹⁵, a little less).
const STORED_MEMORY: f32 = 999_999_986_991_104.0;
/// The resolution of the Geometry LOD as the game files store it (10¹³, a little less).
const STORED_GEOMETRY: f32 = 9_999_999_827_968.0;
/// The resolution of the Roadway LOD as the game files store it (3·10¹⁵, a little less).
const STORED_ROADWAY: f32 = 2_999_999_983_755_264.0;

#[test]
fn memory_points_are_named_and_sorted() {
    let positions = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    // the file stores the names out of order and in mixed case
    let selections: [(&str, &[u16]); 3] = [
        ("Wheel_Back", &[3]),
        ("Axis", &[0]),
        ("Wheel_Front", &[1, 2]),
    ];
    let memory = Mesh {
        positions: &positions,
        selections: &selections,
        ..Mesh::default()
    };
    let bytes = build_lods(&[(1.0, Mesh::default()), (STORED_MEMORY, memory)]);
    let model = read_all(&bytes);
    let points = model.memory_points();
    let names: Vec<&str> = points.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["axis", "wheel_back", "wheel_front"]);
    // the points are the positions of the vertices of each selection, in file order
    let expected: [&[[f32; 3]]; 3] = [&positions[0..1], &positions[3..4], &positions[1..3]];
    for ((_, got), want) in points.iter().zip(expected) {
        assert_eq!(got.len(), want.len());
        for (got, want) in got.iter().zip(want) {
            for axis in 0..3 {
                assert!(near(got[axis], want[axis]), "{got:?} for {want:?}");
            }
        }
    }

    // the constant names the memory LOD too
    let bytes = build_lods(&[(RESOLUTION_MEMORY, memory)]);
    assert_eq!(read_all(&bytes).memory_points().len(), 3);
    // a model without a memory LOD has no points
    let bytes = build_lods(&[(1.0, Mesh::default())]);
    assert_eq!(read_all(&bytes).memory_points(), Vec::new());
    // and the listing alone decodes no mesh, so it has no points either
    let bytes = build_lods(&[(STORED_MEMORY, memory)]);
    let listing = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    assert_eq!(listing.memory_points(), Vec::new());
}

#[test]
fn geometry_is_the_1e13_lod_only() {
    let geometry_positions = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
    let memory_positions = [[5.0, 0.0, 0.0]];
    let roadway_positions = [[7.0, 0.0, 0.0], [8.0, 0.0, 0.0]];
    let bytes = build_lods(&[
        (1.0, Mesh::default()),
        (
            STORED_GEOMETRY,
            Mesh {
                positions: &geometry_positions,
                faces: &[&[0, 1, 2]],
                ..Mesh::default()
            },
        ),
        (
            STORED_MEMORY,
            Mesh {
                positions: &memory_positions,
                ..Mesh::default()
            },
        ),
        (
            STORED_ROADWAY,
            Mesh {
                positions: &roadway_positions,
                ..Mesh::default()
            },
        ),
    ]);
    let model = read_all(&bytes);
    let geometry = model.geometry().expect("the Geometry LOD");
    assert_eq!(geometry.positions.len(), 3);
    assert!(near(geometry.positions[1][0], 2.0));
    assert_eq!(geometry.triangles, vec![[0, 1, 2]]);
    let roadway = model.roadway().expect("the Roadway LOD");
    assert_eq!(roadway.positions.len(), 2);
    assert!(near(roadway.positions[1][0], 8.0));

    // the listing decodes no mesh, so there is no LOD to return
    let listing = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    assert!(listing.geometry().is_none());
    assert!(listing.roadway().is_none());

    // the constants name the LODs that the files store a little below them
    let exact = build_lods(&[
        (
            RESOLUTION_GEOMETRY,
            Mesh {
                positions: &geometry_positions,
                ..Mesh::default()
            },
        ),
        (
            RESOLUTION_ROADWAY,
            Mesh {
                positions: &roadway_positions,
                ..Mesh::default()
            },
        ),
    ]);
    let model = read_all(&exact);
    assert_eq!(
        model.geometry().expect("the Geometry LOD").positions.len(),
        3
    );
    assert_eq!(model.roadway().expect("the Roadway LOD").positions.len(), 2);

    // a model without these LODs has none
    let bytes = build_lods(&[(1.0, Mesh::default())]);
    let model = read_all(&bytes);
    assert!(model.geometry().is_none());
    assert!(model.roadway().is_none());
}

#[test]
fn first_property_wins() {
    let geometry: [(&str, &str); 2] = [("class", "house"), ("lod", "geometry")];
    let memory: [(&str, &str); 2] = [("class", "road"), ("type", "bridge")];
    let visual: [(&str, &str); 1] = [("visual", "yes")];
    let bytes = build_lods(&[
        (
            1.0,
            Mesh {
                properties: Some(&visual),
                ..Mesh::default()
            },
        ),
        (
            STORED_GEOMETRY,
            Mesh {
                properties: Some(&geometry),
                ..Mesh::default()
            },
        ),
        (
            STORED_MEMORY,
            Mesh {
                properties: Some(&memory),
                ..Mesh::default()
            },
        ),
    ]);
    // the properties come from the listing: no mesh is needed
    let model = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    let found = model.geometry_properties();
    let properties: Vec<(&str, &str)> = found
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    // `class` keeps the value of the first LOD that sets it; the keys are sorted
    assert_eq!(
        properties,
        [("class", "house"), ("lod", "geometry"), ("type", "bridge")]
    );
}

#[test]
fn every_supported_version_reads_the_same_model() {
    let lod = Mesh {
        positions: &POSITIONS,
        normals: &[[0.0, -1.0, 0.0]; 4],
        uvs: &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        faces: &[&[0, 1, 2, 3]],
        sections: &[(0, 10, 0, 0)],
        selections: &[("body", &[0, 1, 2, 3])],
        ..Mesh::default()
    };
    let knobs = |version| Knobs {
        version,
        centre: Some([0.0, 0.18, 0.0]),
        ..Knobs::default()
    };
    let with_mesh = |version| read_all(&build_mesh_with(knobs(version), &lod, &Mesh::default()));
    let listing = |version| Odol::read(&mut Cursor::new(build(knobs(version)))).unwrap();

    let want = with_mesh(56);
    let mesh = want.lods[0].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.positions.len(), 4);
    assert_eq!(mesh.triangles, [[0, 1, 2], [0, 2, 3]]);
    assert_eq!(want.bounding_center, [0.0, 0.18, 0.0]);
    assert_eq!(want.hides.len(), 1);
    for version in [53, 54, 55] {
        for (mut got, want) in [
            (with_mesh(version), want.clone()),
            (listing(version), listing(56)),
        ] {
            assert_eq!(got.version, version);
            got.version = 56;
            assert_eq!(got, want, "version {version}");
        }
    }
}

/// A quad and a triangle: the triangles 0 and 1 are the quad, the triangle 2 is the face 1.
const QUAD_AND_TRIANGLE: &[&[u16]] = &[&[0, 1, 2, 3], &[0, 2, 3]];

/// The model with [`QUAD_AND_TRIANGLE`] and these face lists for the selections `a`, `b` and `c`.
fn model_with_face_lists(face_lists: &[(&str, &[u16])]) -> Odol {
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            faces: QUAD_AND_TRIANGLE,
            selections: &[("a", &[]), ("b", &[]), ("c", &[1])],
            selection_faces: face_lists,
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    read_all(&bytes)
}

#[test]
fn a_selection_has_the_triangles_of_its_faces() {
    let model = model_with_face_lists(&[("a", &[1]), ("b", &[1, 0, 1])]);
    let mesh = model.lods[0].mesh.as_ref().expect("a mesh");
    let triangles: Vec<&[u32]> = mesh
        .selections
        .iter()
        .map(|selection| selection.triangles.as_slice())
        .collect();
    // a quad gives both its triangles; the list is ascending and has no duplicates
    assert_eq!(triangles, [&[2][..], &[0, 1, 2], &[]]);
    assert_eq!(mesh.selections[2].vertices, [1]);
}

#[test]
fn a_face_index_past_the_faces_does_not_count() {
    let model = model_with_face_lists(&[("a", &[2, 1, u16::MAX]), ("b", &[7])]);
    let lod = &model.lods[0];
    assert_eq!(lod.mesh_error, None);
    let mesh = lod.mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.selections[0].triangles, [2]);
    assert_eq!(mesh.selections[1].triangles, [0_u32; 0]);
}

#[test]
fn the_triangles_of_all_selections_of_a_lod_are_limited() {
    // 170 selections with 50,000 entries each, and two triangles for an entry: 17 million
    let names: Vec<String> = (0..170).map(|i| format!("s{i}")).collect();
    let faces = vec![0_u16; 50_000];
    let selections: Vec<(&str, &[u16])> =
        names.iter().map(|name| (name.as_str(), &[][..])).collect();
    let face_lists: Vec<(&str, &[u16])> = names
        .iter()
        .map(|name| (name.as_str(), faces.as_slice()))
        .collect();
    let bytes = build_mesh(
        &Mesh {
            positions: &POSITIONS,
            faces: QUAD_AND_TRIANGLE,
            selections: &selections,
            selection_faces: &face_lists,
            ..Mesh::default()
        },
        &Mesh::default(),
    );
    let model = read_all(&bytes);
    let error = model.lods[0].mesh_error.as_deref().expect("an error");
    assert!(error.contains("triangles"), "{error}");
}

#[test]
fn the_limit_of_the_selection_triangles_is_one_for_all_lods() {
    // each LOD holds 50 selections with 50,000 entries of two triangles: 5 million, so only the
    // two LODs together are above the limit of 2^23
    let names: Vec<String> = (0..50).map(|i| format!("s{i}")).collect();
    let faces = vec![0_u16; 50_000];
    let selections: Vec<(&str, &[u16])> =
        names.iter().map(|name| (name.as_str(), &[][..])).collect();
    let face_lists: Vec<(&str, &[u16])> = names
        .iter()
        .map(|name| (name.as_str(), faces.as_slice()))
        .collect();
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: QUAD_AND_TRIANGLE,
        selections: &selections,
        selection_faces: &face_lists,
        ..Mesh::default()
    };
    let model = read_all(&build_mesh(&mesh, &mesh));
    assert!(
        model.lods[0].mesh.is_some(),
        "{:?}",
        model.lods[0].mesh_error
    );
    let error = model.lods[1].mesh_error.as_deref().expect("an error");
    assert!(error.contains("triangles"), "{error}");
}

/// A triangle with a second UV set and one material.
fn two_sets<'a>(second: &'a [[f32; 2]], materials: &'a [MaterialSpec<'a>]) -> Mesh<'a> {
    Mesh {
        positions: &[[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        uvs: &[[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
        faces: &[&[0, 1, 2]],
        second_uvs: Some(second),
        materials: Some(materials),
        ..Mesh::default()
    }
}

#[test]
fn the_second_uv_set_is_read_in_every_version() {
    let second = [[0.25, 0.5], [0.75, 0.5], [0.25, 1.0]];
    for version in 53..=56 {
        let knobs = Knobs {
            version,
            ..Knobs::default()
        };
        let mesh = two_sets(&second, &[]);
        let odol = read_all(&build_mesh_with(knobs, &mesh, &Mesh::default()));
        let read = odol.lods[0].mesh.as_ref().expect("a mesh");
        assert_eq!(read.second_uvs.len(), 3, "v{version}");
        for (got, want) in read.second_uvs.iter().zip(&second) {
            assert!(near(got[0], want[0]) && near(got[1], want[1]), "{got:?}");
        }
        assert!(near(read.uvs[2][0], 1.0));
    }
}

#[test]
fn one_uv_set_gives_no_second_set() {
    let mesh = Mesh {
        second_uvs: None,
        ..two_sets(&[], &[])
    };
    let odol = read_all(&build_mesh(&mesh, &Mesh::default()));
    let mesh = odol.lods[0].mesh.as_ref().expect("a mesh");
    assert_eq!(mesh.second_uvs, [] as [[f32; 2]; 0]);
}

#[test]
fn a_second_set_that_does_not_match_the_vertices_is_an_error() {
    for (second, filled) in [(Some(&[[0.0, 0.0]; 2][..]), None), (None, Some(u32::MAX))] {
        let mesh = Mesh {
            second_uvs: second,
            filled_second_uvs: filled,
            ..two_sets(&[], &[])
        };
        let odol = read_all(&build_mesh(&mesh, &Mesh::default()));
        assert!(odol.lods[0].mesh.is_none(), "{filled:?}");
        assert!(odol.lods[0].mesh_error.is_some(), "{filled:?}");
    }
}

#[test]
fn a_hostile_uv_set_count_is_an_error() {
    let mesh = Mesh {
        uv_set_count: Some(u32::MAX),
        ..two_sets(&[], &[])
    };
    let odol = read_all(&build_mesh(&mesh, &Mesh::default()));
    assert!(odol.lods[0].mesh.is_none());
}

#[test]
fn a_material_has_its_shader_stages_and_transforms() {
    let mut matrix = IDENTITY_UV;
    matrix[0] = 2.0;
    matrix[10] = 0.25;
    let stages = [("a_co.paa", 0), ("", 7), ("mask.paa", 1)];
    let transforms = [(1, matrix), (5, IDENTITY_UV)];
    let materials = [MaterialSpec {
        name: "m.rvmat",
        pixel_shader: 103,
        stages: &stages,
        transforms: &transforms,
    }];
    let odol = read_all(&build_mesh(&two_sets(&[], &materials), &Mesh::default()));
    let material = &odol.lods[0].materials[0];
    assert_eq!(material.pixel_shader, 103);
    assert_eq!(material.textures, ["a_co.paa", "mask.paa"]);
    assert_eq!(material.stages.len(), 3);
    assert_eq!(material.stages[0].uv_source, 1);
    assert_eq!(material.stages[0].transform.aside, [2.0, 0.0, 0.0]);
    assert_eq!(material.stages[0].transform.pos, [0.0, 0.25, 0.0]);
    // an id past the transforms: no source and the identity
    assert_eq!(material.stages[1].uv_source, 0);
    assert_eq!(material.stages[1].transform, UvTransform::IDENTITY);
    assert_eq!(material.stages[2].uv_source, 5);
}

#[test]
fn a_material_keeps_its_first_32_stages() {
    let stages = [("a_co.paa", 0); 40];
    let materials = [MaterialSpec {
        name: "m.rvmat",
        pixel_shader: 103,
        stages: &stages,
        transforms: &[],
    }];
    let odol = read_all(&build_mesh(&two_sets(&[], &materials), &Mesh::default()));
    let material = &odol.lods[0].materials[0];
    assert_eq!(material.stages.len(), 32);
    assert_eq!(material.textures.len(), 40);
}

/// The ODOL that `binarize.exe` made from an own MLOD with three turned proxies (see
/// `tests/fixtures/bi/README.md`). The expected values are the engine frame of the design: `M` times the raw
/// frame of `mkproxy.py`, with its rows as the local axes of the proxy.
#[test]
fn a_turned_proxy_has_its_axes_as_columns() {
    let want = [
        (
            "t22\\a",
            [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
            [3.0, 0.0, 0.0],
        ),
        (
            "t22\\b",
            [[-0.8660, 0.0, -0.5], [-0.5, 0.0, 0.8660], [0.0, 1.0, 0.0]],
            [0.0, 2.0, 1.0],
        ),
        (
            "t22\\c",
            [
                [-0.9130, 0.3255, -0.2460],
                [-0.2058, 0.1531, 0.9665],
                [0.3522, 0.9331, -0.0728],
            ],
            [-1.0, 0.5, 2.0],
        ),
    ];
    let model = read_all(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/model.expected.p3d"
    ));
    let proxies = &model.lods[0].mesh.as_ref().expect("a mesh").proxies;
    assert_eq!(proxies.len(), want.len());
    for (name, axes, anchor) in want {
        let proxy = proxies.iter().find(|proxy| proxy.model == name).unwrap();
        for (column, axis) in axes.iter().enumerate() {
            let got = [0, 1, 2].map(|row| proxy.transform[row][column]);
            assert!(
                (0..3).all(|row| near(got[row], axis[row])),
                "{name} column {column}: {got:?} for {axis:?}"
            );
        }
        let got = [0, 1, 2].map(|row| proxy.transform[row][3] + model.bounding_center[row]);
        assert!(
            (0..3).all(|row| near(got[row], anchor[row])),
            "{name}: {got:?} for {anchor:?}"
        );
    }
}
