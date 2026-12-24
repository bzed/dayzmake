//! Shapes and measurements of models.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests; a failure is the point"
)]

#[cfg(test)]
#[path = "support/odol_builder.rs"]
mod odol_builder;

use std::io::Cursor;

use dayzmake_core::measure::{
    Anchor, Bounds, Ground, Measurement, ModelFormat, ModelShape, Placement, measure,
    measure_whole, placement_height,
};
use dayzmake_core::odol::{MeshLods, Odol, RESOLUTION_GEOMETRY, RESOLUTION_MEMORY, ReadOptions};
use dayzmake_core::p3d::{P3D, Tagg};
use odol_builder::{HideAnimation, Knobs, Mesh, build_lods, build_lods_with};

const LAND_CONTACT: f32 = 2.0e15;
const ROADWAY: f32 = 3.0e15;
const NO_PROPERTIES: Option<&[(&str, &str)]> = Some(&[]);

/// Two opposite corners of a box, as the vertices of a mesh.
fn corners(min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 2] {
    [min, max]
}

/// The faces for 2 and for 4 vertices: every vertex is a corner.
const FACES_2: &[&[u16]] = &[&[0, 1, 1]];
const FACES_4: &[&[u16]] = &[&[0, 1, 2], &[1, 2, 3]];

/// A mesh with these vertices (2 or 4, or any number without faces) and no properties.
fn points(positions: &[[f32; 3]]) -> Mesh<'_> {
    Mesh {
        positions,
        faces: match positions.len() {
            2 => FACES_2,
            4 => FACES_4,
            _ => &[],
        },
        properties: NO_PROPERTIES,
        ..Mesh::default()
    }
}

fn shape(bytes: &[u8]) -> ModelShape {
    ModelShape::read(bytes).unwrap()
}

/// The measurement with every source at `value`.
fn measured(shape: &ModelShape, value: f32) -> Measurement {
    measure(shape, &|_| value)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the measurements to compare with are options"
)]
fn bounds(min: [f32; 3], max: [f32; 3]) -> Option<Bounds> {
    Some(Bounds::new(min, max))
}

/// The box of the gate: y from -1.18 to 1.18.
const GATE: [[f32; 3]; 2] = [[-2.0, -1.18, -0.1], [2.0, 1.18, 0.1]];

/// The gate with the centre at `centre_y` and the LODs `extra` after the visual LOD.
fn gate(centre_y: f32, properties: &[(&str, &str)], extra: &[(f32, Mesh<'_>)]) -> ModelShape {
    let knobs = Knobs {
        centre: Some([0.0, centre_y, 0.0]),
        empty_class_damage: true,
        ..Knobs::default()
    };
    let visual = Mesh {
        positions: &GATE,
        faces: FACES_2,
        properties: Some(properties),
        ..Mesh::default()
    };
    let mut lods = vec![(1.0, visual)];
    lods.extend_from_slice(extra);
    shape(&build_lods_with(knobs, &lods))
}

#[test]
fn bounds_give_size_and_union() {
    let a = Bounds::new([0.0, 1.0, 2.0], [1.0, 3.0, 5.0]);
    assert_eq!(a.size(), [1.0, 2.0, 3.0]);
    let b = Bounds::new([-1.0, 2.0, 2.0], [0.0, 4.0, 4.0]);
    assert_eq!(a.union(b), Bounds::new([-1.0, 1.0, 2.0], [1.0, 4.0, 5.0]));
}

#[test]
fn the_first_visual_lod_gives_the_size() {
    let first = corners([0.0; 3], [1.0, 2.0, 3.0]);
    let second = corners([0.0; 3], [7.0, 7.0, 7.0]);
    let geometry = corners([0.0; 3], [0.5, 1.5, 2.5]);
    // the first visual LOD is the one with the lowest resolution, not the first in the file
    let shape = shape(&build_lods(&[
        (2.0, points(&second)),
        (1.0, points(&first)),
        (RESOLUTION_GEOMETRY, points(&geometry)),
    ]));
    assert_eq!(shape.format, ModelFormat::Odol(56));
    assert_eq!(shape.center, Some([0.0; 3]));
    let result = measured(&shape, 0.0);
    assert_eq!(result.visual, bounds([0.0; 3], [1.0, 2.0, 3.0]));
    assert_eq!(result.collision, bounds([0.0; 3], [0.5, 1.5, 2.5]));
}

#[test]
fn the_wooden_gate_can_sink_one_metre() {
    let contact = [(LAND_CONTACT, points(&[]))];
    let result = measured(
        &gate(0.18, &[("placement", "SlopeLandContact")], &contact),
        0.0,
    );
    let Some(Ground::CanSink {
        depth,
        follows_slope,
    }) = result.ground
    else {
        panic!("{:?}", result.ground);
    };
    assert!((depth - 1.0).abs() < 1e-4, "{depth}");
    assert!(follows_slope);
}

/// The offset of a gate that only has an offset.
fn offset(shape: &ModelShape) -> f32 {
    match measured(shape, 0.0).ground {
        Some(Ground::Offset(offset)) => offset,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_lamp_built_around_its_centre_only_has_an_offset() {
    assert!((offset(&gate(0.18, &[], &[])) - 1.0).abs() < 1e-4);
    // an empty `placement` is no sign
    assert!((offset(&gate(0.18, &[("placement", "")], &[])) - 1.0).abs() < 1e-4);
}

#[test]
fn land_contact_or_class_house_allows_sinking() {
    let land_contact = gate(0.18, &[], &[(LAND_CONTACT, points(&[]))]);
    assert!(land_contact.land_contact);
    for shape in [
        land_contact,
        gate(0.18, &[("class", "House")], &[]),
        gate(0.18, &[("placement", "vertical")], &[]),
    ] {
        assert!(matches!(
            measured(&shape, 0.0).ground,
            Some(Ground::CanSink {
                follows_slope: false,
                ..
            })
        ));
    }
}

#[test]
fn which_models_follow_the_slope() {
    let follows = |placement: &str, land_contact: bool| {
        let contact = [(LAND_CONTACT, points(&[]))];
        let extra = if land_contact { &contact[..] } else { &[] };
        let shape = gate(0.18, &[("placement", placement)], extra);
        match measured(&shape, 0.0).ground {
            Some(Ground::CanSink { follows_slope, .. }) => follows_slope,
            other => panic!("{other:?}"),
        }
    };
    assert!(follows("slope", false));
    assert!(follows("SlopeZ", false));
    // the engine ignores `slopelandcontact` without a Land Contact LOD
    assert!(!follows("slopelandcontact", false));
    assert!(follows("slopelandcontact", true));
    assert!(!follows("landcontact", true));
    assert!(!follows("", true));
}

#[test]
fn a_zero_at_or_below_the_lowest_point_never_sinks() {
    let house = [("class", "house")];
    assert_eq!(offset(&gate(1.18, &house, &[])), 0.0);
    assert!((offset(&gate(1.99, &house, &[])) + 0.81).abs() < 1e-4);
}

#[test]
fn a_model_that_stands_on_its_zero_up_to_one_millimetre_does_not_sink() {
    let house = [("class", "house")];
    // the lowest point is 0.5 mm below the zero, then 2 mm
    assert!((offset(&gate(1.1795, &house, &[])) - 0.0005).abs() < 1e-5);
    assert!(matches!(
        measured(&gate(1.178, &house, &[]), 0.0).ground,
        Some(Ground::CanSink { .. })
    ));
}

/// A base of 1 m and a part of 3 m in the selection `bone_b`, in the visual and in the Geometry LOD.
/// The triangle 0 is the base, 1 is the part, 2 is a proxy triangle far outside. The vertices 2 and 3 of
/// the selection `bone_b` are those of the part and of the proxy; it lists no face.
fn model_with_a_part(knobs: Knobs) -> Vec<u8> {
    const POSITIONS: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 3.0, 0.0],
        [9.0, 9.0, 9.0],
    ];
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 1], &[2, 2, 2], &[3, 3, 3]],
        selections: &[("Bone_B", &[2, 3]), ("Proxy:\\dz\\proxy\\thing.001", &[3])],
        proxy: Some((
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 4.0, 5.0, 6.0],
            1,
        )),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    build_lods_with(knobs, &[(1.0, mesh), (RESOLUTION_GEOMETRY, mesh)])
}

#[test]
fn a_hidden_part_does_not_count() {
    let shape = shape(&model_with_a_part(Knobs::default()));
    let shown = measured(&shape, 0.0);
    assert_eq!(shown.visual, bounds([0.0; 3], [1.0, 3.0, 1.0]));
    assert_eq!(shown.collision, bounds([0.0; 3], [1.0, 3.0, 1.0]));
    let hidden = measure(&shape, &|source| {
        assert_eq!(source, "hide");
        1.0
    });
    assert_eq!(hidden.visual, bounds([0.0; 3], [1.0, 1.0, 1.0]));
    assert_eq!(hidden.collision, bounds([0.0; 3], [1.0, 1.0, 1.0]));
    assert_eq!(shape.hides.len(), 1);
    assert_eq!(shape.hides[0].source, "hide");
    assert_eq!(shape.hides[0].hide_value, 0.01);
}

#[test]
fn a_hide_of_a_parent_bone_hides_the_child_bone() {
    let knobs = Knobs {
        hide: Some(HideAnimation {
            bones: [0, 0],
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    };
    let shape = shape(&model_with_a_part(knobs));
    assert_eq!(
        measured(&shape, 1.0).visual,
        bounds([0.0; 3], [1.0, 1.0, 1.0])
    );
}

#[test]
fn a_proxy_has_its_transform_and_hides_and_its_vertices_do_not_count() {
    let shape = shape(&model_with_a_part(Knobs::default()));
    assert_eq!(shape.proxies.len(), 1);
    let proxy = &shape.proxies[0];
    assert_eq!(proxy.model, "\\dz\\proxy\\thing.p3d");
    assert_eq!(
        proxy.transform,
        Some([
            [1.0, 0.0, 0.0, 4.0],
            [0.0, 1.0, 0.0, 5.0],
            [0.0, 0.0, 1.0, 6.0],
        ])
    );
    // the vertex of the proxy selection is also in `bone_b`
    assert_eq!(proxy.hides, [0]);
}

#[test]
fn a_hide_selection_with_faces_and_no_vertices_hides_its_part() {
    let mesh = Mesh {
        positions: &[[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.0, 3.0, 0.0]],
        faces: &[&[0, 1, 1], &[0, 1, 2]],
        selections: &[("bone_b", &[])],
        selection_faces: &[("bone_b", &[1])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let shape = shape(&build_lods(&[(1.0, mesh)]));
    assert_eq!(
        measured(&shape, 0.0).visual,
        bounds([0.0; 3], [1.0, 3.0, 1.0])
    );
    assert_eq!(
        measured(&shape, 1.0).visual,
        bounds([0.0; 3], [1.0, 1.0, 1.0])
    );
}

#[test]
fn a_vertex_without_a_triangle_does_not_count() {
    let mesh = Mesh {
        positions: &[[0.0; 3], [1.0; 3], [9.0; 3]],
        faces: FACES_2,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let shape = shape(&build_lods(&[(1.0, mesh), (RESOLUTION_GEOMETRY, mesh)]));
    let result = measured(&shape, 0.0);
    assert_eq!(result.visual, bounds([0.0; 3], [1.0; 3]));
    assert_eq!(result.collision, bounds([0.0; 3], [1.0; 3]));
}

#[test]
fn too_much_work_for_selections_without_triangles_is_an_error() {
    // 2,000 selections of one vertex that 10,000 triangles share
    let faces: Vec<&[u16]> = vec![&[0, 1, 1]; 10_000];
    let selections: Vec<(&str, &[u16])> = vec![("bone_b", &[0]); 2_000];
    let mesh = Mesh {
        positions: &[[0.0; 3], [1.0; 3]],
        faces: &faces,
        selections: &selections,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let error = ModelShape::read(&build_lods(&[(1.0, mesh)])).unwrap_err();
    assert!(error.to_string().contains("triangle visits"), "{error}");
}

#[test]
fn everything_hidden_is_none_not_zero() {
    let mesh = Mesh {
        positions: &[[0.0; 3], [1.0; 3]],
        faces: FACES_2,
        selections: &[("bone_b", &[0, 1])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let shape = shape(&build_lods(&[(1.0, mesh)]));
    let result = measured(&shape, 1.0);
    assert_eq!((result.visual, result.ground), (None, None));
}

#[test]
fn no_visual_lod_is_none_not_zero() {
    let geometry = corners([0.0; 3], [1.0; 3]);
    let shape = shape(&build_lods(&[(RESOLUTION_GEOMETRY, points(&geometry))]));
    let result = measured(&shape, 0.0);
    assert_eq!(result.visual, None);
    assert_eq!(result.ground, None);
    assert!(result.collision.is_some());
}

#[test]
fn a_position_that_is_not_finite_is_left_out() {
    let positions = [
        [0.0, 0.0, 0.0],
        [f32::NAN, 5.0, 5.0],
        [5.0, f32::INFINITY, 5.0],
        [1.0, 1.0, 1.0],
    ];
    let shape = shape(&build_lods(&[
        (1.0, points(&positions)),
        (ROADWAY, points(&positions)),
    ]));
    // the two points that are not finite are corners of triangles
    assert_eq!(measured(&shape, 0.0).visual, bounds([0.0; 3], [1.0; 3]));
    assert_eq!(shape.roadway_heights, [0.0, 1.0]);
}

#[test]
fn roadway_heights_are_the_lowest_32_in_steps_of_one_centimetre() {
    let mut positions: Vec<[f32; 3]> = (0..40_u8).rev().map(|i| [0.0, f32::from(i), 0.0]).collect();
    positions.push([0.0, 0.004, 0.0]);
    positions.push([0.0, -0.004, 0.0]);
    positions.push([0.0, 0.016, 0.0]);
    let shape = shape(&build_lods(&[(ROADWAY, points(&positions))]));
    let mut want = vec![0.0, 0.02];
    want.extend((1..31_u8).map(f32::from));
    assert_eq!(shape.roadway_heights, want);
}

#[test]
fn memory_points_properties_and_animations_are_listed() {
    let memory = Mesh {
        positions: &[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
        selections: &[("Zed", &[1, 0]), ("axis", &[0, 1]), ("empty", &[])],
        properties: Some(&[("Map", "house")]),
        ..Mesh::default()
    };
    let shape = shape(&build_lods(&[(RESOLUTION_MEMORY, memory)]));
    assert_eq!(
        shape.memory_points,
        [
            ("axis".to_string(), [1.0, 2.0, 3.0]),
            ("zed".to_string(), [4.0, 5.0, 6.0]),
        ]
    );
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    // `class` and `damage` of the model info fill in what no LOD says
    assert_eq!(
        shape.properties,
        [
            pair("class", "ClassName"),
            pair("damage", "DamageName"),
            pair("map", "house"),
        ]
    );
    assert_eq!(
        shape.animations,
        [pair("turn", "door"), pair("vanish", "hide")]
    );
}

#[test]
fn a_mesh_that_does_not_decode_is_an_error_only_if_the_lod_is_needed() {
    let good = corners([0.0; 3], [1.0; 3]);
    let bad = Mesh {
        filled_normals: Some(7),
        ..points(&good)
    };
    let error = ModelShape::read(&build_lods(&[(1.0, bad)])).unwrap_err();
    assert!(error.to_string().contains("normals"), "{error}");
    assert!(ModelShape::read(&build_lods(&[(1.0, points(&good)), (2.0, bad)])).is_ok());
}

#[test]
fn a_shape_of_a_listing_without_meshes_is_an_error() {
    let good = corners([0.0; 3], [1.0; 3]);
    let bytes = build_lods(&[(1.0, points(&good))]);
    let listing = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    assert!(ModelShape::of_odol(&listing).is_err());
    let options = ReadOptions::new().meshes(MeshLods::All);
    let model = Odol::read_with(&mut Cursor::new(&bytes), &options).unwrap();
    assert_eq!(ModelShape::of_odol(&model).unwrap(), shape(&bytes));
}

/// A bone with 20 child bones.
const BONES: &[(&str, &str)] = &[
    ("r", ""),
    ("c00", "r"),
    ("c01", "r"),
    ("c02", "r"),
    ("c03", "r"),
    ("c04", "r"),
    ("c05", "r"),
    ("c06", "r"),
    ("c07", "r"),
    ("c08", "r"),
    ("c09", "r"),
    ("c10", "r"),
    ("c11", "r"),
    ("c12", "r"),
    ("c13", "r"),
    ("c14", "r"),
    ("c15", "r"),
    ("c16", "r"),
    ("c17", "r"),
    ("c18", "r"),
    ("c19", "r"),
];
#[test]
fn too_many_hides_over_the_bones_are_an_error() {
    // 20 child bones of the hidden bone, and 65,000 hides: more than 2^20 entries
    let knobs = Knobs {
        bones: Some(BONES),
        hide: Some(HideAnimation {
            bones: [0, 0],
            ..HideAnimation::default()
        }),
        extra_hides: 65_000,
        ..Knobs::default()
    };
    let good = corners([0.0; 3], [1.0; 3]);
    let error = ModelShape::read(&build_lods_with(knobs, &[(1.0, points(&good))])).unwrap_err();
    assert!(error.to_string().contains("hide"), "{error}");
}

/// The knobs of a model whose `hides` hide animations all hide the bone `bone` of the skeleton.
fn many_hides(hides: usize, bone: i32) -> Knobs {
    Knobs {
        hide: Some(HideAnimation {
            bones: [bone, bone],
            ..HideAnimation::default()
        }),
        extra_hides: hides - 1,
        ..Knobs::default()
    }
}

#[test]
fn too_many_hides_over_the_parts_are_an_error() {
    // The walk over the bones takes 25,000 times 21 entries, about half of the limit. Each of the 20
    // selections then needs the union with the 25,000 hides for its own triangle, and for a triangle
    // that they all share.
    let names: Vec<&str> = BONES.iter().skip(1).map(|(name, _)| *name).collect();
    let faces: Vec<[u16; 3]> = (0..21).map(|i| [i, i, i]).collect();
    let faces: Vec<&[u16]> = faces.iter().map(<[u16; 3]>::as_slice).collect();
    let face_lists: Vec<[u16; 2]> = (0..20).map(|i| [i, 20]).collect();
    let selections: Vec<(&str, &[u16])> = names.iter().map(|name| (*name, &[][..])).collect();
    let selection_faces: Vec<(&str, &[u16])> = names
        .iter()
        .zip(&face_lists)
        .map(|(name, faces)| (*name, faces.as_slice()))
        .collect();
    let positions = [[0.0; 3]; 21];
    let mesh = Mesh {
        positions: &positions,
        faces: &faces,
        selections: &selections,
        selection_faces: &selection_faces,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        bones: Some(BONES),
        ..many_hides(25_000, 0)
    };
    let error = ModelShape::read(&build_lods_with(knobs, &[(1.0, mesh)])).unwrap_err();
    assert!(error.to_string().contains("hide animations own"), "{error}");
}

#[test]
fn too_many_hides_over_the_proxies_are_an_error() {
    // 6,000 proxies of one selection with 200 hides
    let mesh = Mesh {
        positions: &[[0.0; 3], [1.0; 3]],
        faces: FACES_2,
        selections: &[("bone_b", &[0, 1])],
        proxy: Some(([0.0; 12], 0)),
        extra_proxies: 5_999,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let bytes = build_lods_with(many_hides(200, 1), &[(1.0, mesh)]);
    let error = ModelShape::read(&bytes).unwrap_err();
    assert!(error.to_string().contains("hide animations own"), "{error}");
}

/// The properties of a model with these properties in a visual LOD and, after it in the file, in the
/// Geometry LOD.
fn properties_of(visual: &[(&str, &str)], geometry: &[(&str, &str)]) -> Vec<(String, String)> {
    let knobs = Knobs {
        empty_class_damage: true,
        ..Knobs::default()
    };
    let lod = |properties| Mesh {
        properties: Some(properties),
        ..Mesh::default()
    };
    shape(&build_lods_with(
        knobs,
        &[(1.0, lod(visual)), (RESOLUTION_GEOMETRY, lod(geometry))],
    ))
    .properties
}

#[test]
fn a_property_of_the_geometry_lod_counts_before_that_of_a_visual_lod() {
    let properties = properties_of(
        &[("placement", "vertical"), ("class", "tent")],
        &[("Placement", "slope"), ("class", "house")],
    );
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        properties,
        [pair("class", "house"), pair("placement", "slope")]
    );
}

#[test]
fn an_empty_property_value_is_skipped() {
    let properties = properties_of(&[("placement", "slope")], &[("placement", "")]);
    assert_eq!(properties, [("placement".to_string(), "slope".to_string())]);
}

fn small_mlod() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mlod/small.p3d"
    );
    std::fs::read(path).unwrap()
}

#[test]
fn an_mlod_has_no_centre() {
    let shape = shape(&small_mlod());
    assert_eq!(shape.format, ModelFormat::Mlod);
    assert_eq!(shape.center, None);
    let result = measured(&shape, 0.0);
    assert_eq!(result.visual, bounds([0.0; 3], [1.0, 1.0, 0.0]));
    assert_eq!(result.ground, None);
    assert_eq!(result.collision, None);
    // the selection `start` of the fixture selects no point
    assert_eq!(shape.memory_points, []);
}

#[test]
fn a_damaged_mlod_proxy_has_no_transform_and_its_points_do_not_count() {
    // 4 points and the faces (0, 1, 2), (0, 1, 3, 2) and (0, 1, 2); the proxy lists the quad
    let proxy = |weights: [u8; 7]| {
        let mut model = P3D::read(&mut Cursor::new(small_mlod())).unwrap();
        model.lods[0].taggs.push(Tagg::new(
            1,
            "proxy:\\dz\\proxy\\thing.001",
            weights.to_vec(),
        ));
        ModelShape::of_mlod(&model)
    };
    let shape = proxy([1, 1, 1, 1, 0, 1, 0]);
    let all = bounds([0.0; 3], [1.0, 1.0, 0.0]);
    assert_eq!(measured(&shape, 0.0).visual, all);
    // without a face list the faces with all their points in the selection are the proxy
    assert_eq!(measured(&proxy([1, 1, 0, 0, 0, 0, 0]), 0.0).visual, all);
    assert_eq!(measured(&proxy([1, 1, 1, 0, 0, 0, 0]), 0.0).visual, all);
    assert_eq!(measured(&proxy([1, 1, 1, 1, 0, 0, 0]), 0.0).visual, None);
    assert_eq!(shape.proxies.len(), 1);
    assert_eq!(shape.proxies[0].model, "\\dz\\proxy\\thing");
    assert_eq!(shape.proxies[0].transform, None);
}

/// The MLOD and the ODOL that `binarize.exe` made from it place the three proxies alike (#183). The ODOL has its
/// coordinates relative to the centre.
#[test]
fn an_mlod_proxy_has_the_transform_of_the_binarized_model() {
    let mlod = shape(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/t22/model.p3d"
    ));
    let odol = shape(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/model.expected.p3d"
    ));
    let centre = odol.center.unwrap();
    assert_eq!(mlod.proxies.len(), 3);
    for proxy in &mlod.proxies {
        let other = odol
            .proxies
            .iter()
            .find(|other| other.model == proxy.model)
            .unwrap();
        let (got, want) = (proxy.transform.unwrap(), other.transform.unwrap());
        for row in 0..3 {
            for column in 0..4 {
                let moved = if column == 3 { centre[row] } else { 0.0 };
                let difference = got[row][column] - want[row][column] - moved;
                assert!(
                    difference.abs() < 1e-3,
                    "{} row {row} column {column}: {got:?} for {want:?}",
                    proxy.model
                );
            }
        }
    }
}

/// A selection that is off marks no proxy, so it has no place.
#[test]
fn an_inactive_mlod_proxy_has_no_transform() {
    let bytes = include_bytes!("../../../tests/fixtures/bi/binarize/proxy/t22/model.p3d");
    let mut model = P3D::read(&mut Cursor::new(bytes)).unwrap();
    for tagg in &mut model.lods[0].taggs {
        if tagg.name.starts_with("proxy:") {
            tagg.active = 0;
        }
    }
    let shape = ModelShape::of_mlod(&model);
    assert!(shape.proxies.iter().all(|proxy| proxy.transform.is_none()));
}

#[test]
fn read_rejects_what_is_not_a_model() {
    for bytes in [b"//*int".as_slice(), b"", b"OD"] {
        let error = ModelShape::read(bytes).unwrap_err();
        assert!(error.to_string().contains("not a model"), "{error}");
    }
}

/// The gate of the check in the game: the centre is at y 0.178 and the lowest visual point at -0.163.
fn checked_gate() -> ModelShape {
    let positions = [[-2.0, -0.163_175_12, -0.1], [2.0, 1.0, 0.1]];
    let knobs = Knobs {
        centre: Some([0.0, 0.177_855_01, 0.0]),
        ..Knobs::default()
    };
    shape(&build_lods_with(knobs, &[(1.0, points(&positions))]))
}

/// Compares the heights of `shape` at the scales 1 and 2 with `want`, as (author's zero, lowest point).
#[track_caller]
fn heights(shape: &ModelShape, method: Placement, want: [(f32, f32); 2]) {
    let measurement = measured(shape, 0.0);
    for (scale, (author_zero, lowest_point)) in [1.0, 2.0].into_iter().zip(want) {
        for (anchor, want) in [
            (Anchor::AuthorZero, author_zero),
            (Anchor::LowestPoint, lowest_point),
        ] {
            let got = placement_height(shape, &measurement, method, anchor, scale).unwrap();
            assert!(
                (got - want).abs() < 1e-4,
                "{method:?} {anchor:?} {scale}: {got}, not {want}"
            );
        }
    }
}

#[test]
fn the_gate_in_a_world_file() {
    let gate = checked_gate();
    for method in [Placement::WorldFile, Placement::ClassName] {
        heights(&gate, method, [(0.1779, 0.1632), (0.3557, 0.3264)]);
    }
}

#[test]
fn the_gate_by_the_path_of_its_model() {
    // the engine adds the centre, which the scale does not change
    heights(
        &checked_gate(),
        Placement::ModelPath,
        [(0.0, -0.0147), (0.1779, 0.1485)],
    );
}

#[test]
fn a_model_without_autocentre_only_needs_its_lowest_point() {
    let positions = [[0.0, -0.5, 0.0], [1.0, 1.0, 1.0]];
    let shape = shape(&build_lods(&[(1.0, points(&positions))]));
    for method in [
        Placement::WorldFile,
        Placement::ClassName,
        Placement::ModelPath,
    ] {
        heights(&shape, method, [(0.0, 0.5), (0.0, 1.0)]);
    }
}

#[test]
fn no_height_without_a_centre_a_box_or_a_good_scale() {
    let methods = [
        Placement::WorldFile,
        Placement::ClassName,
        Placement::ModelPath,
    ];
    let gate = checked_gate();
    let measurement = measured(&gate, 0.0);
    let mlod = shape(&small_mlod());
    let geometry = corners([0.0; 3], [1.0; 3]);
    let invisible = shape(&build_lods(&[(RESOLUTION_GEOMETRY, points(&geometry))]));
    for method in methods {
        for anchor in [Anchor::AuthorZero, Anchor::LowestPoint] {
            let height = |shape: &ModelShape, scale: f32| {
                placement_height(shape, &measured(shape, 0.0), method, anchor, scale)
            };
            assert_eq!(height(&mlod, 1.0), None);
            for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
                assert_eq!(
                    placement_height(&gate, &measurement, method, anchor, scale),
                    None,
                    "{scale}"
                );
            }
        }
        // the zero of the author needs no visible mesh
        let height =
            |anchor| placement_height(&invisible, &measured(&invisible, 0.0), method, anchor, 1.0);
        assert_eq!(height(Anchor::AuthorZero), Some(0.0));
        assert_eq!(height(Anchor::LowestPoint), None);
    }
    // a result that is not finite
    let huge = f32::MAX;
    for method in methods {
        let height = placement_height(&gate, &measurement, method, Anchor::AuthorZero, huge);
        assert!(height.is_none_or(f32::is_finite), "{height:?}");
    }
    let tall = corners([0.0, -2.0, 0.0], [1.0; 3]);
    let tall = shape(&build_lods(&[(1.0, points(&tall))]));
    for method in methods {
        let measurement = measured(&tall, 0.0);
        assert_eq!(
            placement_height(&tall, &measurement, method, Anchor::LowestPoint, huge),
            None
        );
    }
}

/// A shape goes into the cache of the catalogue as JSON, so a hostile number must not break it.
#[cfg(feature = "index")]
#[test]
fn a_shape_survives_json_with_numbers_that_are_not_finite() {
    for (min_value, hide_value) in [(f32::NAN, 0.5), (0.0, f32::NAN), (0.0, f32::NEG_INFINITY)] {
        let knobs = Knobs {
            hide: Some(HideAnimation {
                min_value,
                hide_value,
                ..HideAnimation::default()
            }),
            ..Knobs::default()
        };
        let shape = shape(&model_with_a_part(knobs));
        let json = serde_json::to_string(&shape).unwrap();
        let back: ModelShape = serde_json::from_str(&json).unwrap();
        assert_eq!(back, shape);
        // a hide that is not finite hides nothing; a `hide_value` of minus infinity always hides
        let height = measured(&back, 1.0).visual.unwrap().max[1];
        assert_eq!(
            height,
            if hide_value == f32::NEG_INFINITY {
                1.0
            } else {
                3.0
            }
        );
    }
}

#[test]
fn the_whole_model_has_every_part() {
    let knobs = Knobs {
        hide: Some(HideAnimation::default()),
        ..Knobs::default()
    };
    let positions = [[0.0; 3], [1.0; 3], [0.0, 3.0, 0.0]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("bone_b", &[2])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let shape = shape(&build_lods_with(knobs, &[(1.0, mesh)]));
    assert_eq!(measured(&shape, 1.0).visual, bounds([0.0; 3], [1.0; 3]));
    assert_eq!(
        measure_whole(&shape).visual,
        bounds([0.0; 3], [1.0, 3.0, 1.0])
    );
}

#[test]
fn open_reads_a_file_and_stops_at_a_size_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.p3d");
    std::fs::write(&path, build_lods(&[(1.0, points(&GATE))])).unwrap();
    assert!(ModelShape::open(&path).is_ok());
    // a sparse file above the limit is refused before its bytes are read
    std::fs::File::create(&path)
        .unwrap()
        .set_len((1 << 28) + 1)
        .unwrap();
    let why = ModelShape::open(&path).unwrap_err().to_string();
    assert!(why.contains("more than"), "{why}");
}

/// A part that is hidden at the value 0 of its source still counts for the whole model.
#[test]
fn the_whole_model_has_the_parts_that_are_hidden_at_zero() {
    let knobs = Knobs {
        hide: Some(HideAnimation {
            min_value: -1.0,
            max_value: 0.0,
            hide_value: 0.5,
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    };
    let shape = shape(&model_with_a_part(knobs));
    assert_eq!(
        measured(&shape, 0.0).visual,
        bounds([0.0; 3], [1.0, 1.0, 1.0])
    );
    assert_eq!(
        measure_whole(&shape).visual,
        bounds([0.0; 3], [1.0, 3.0, 1.0])
    );
}

/// Whether a model follows the slope does not depend on whether it can sink.
#[test]
fn a_model_that_cannot_sink_can_follow_the_slope() {
    // the zero is below the lowest point
    let shape = gate(1.99, &[("Placement", "slope")], &[]);
    assert!(matches!(
        measured(&shape, 0.0).ground,
        Some(Ground::Offset(_))
    ));
    assert!(shape.follows_slope());
    assert_eq!(shape.placement(), Some("slope"));
    let ignored = gate(1.99, &[("placement", "slopelandcontact")], &[]);
    assert!(!ignored.follows_slope());
}
