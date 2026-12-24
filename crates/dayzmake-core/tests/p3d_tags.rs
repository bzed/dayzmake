//! LOD kinds and the typed tag data of MLOD models.

use dayzmake_core::p3d::{
    Face, LOD, LodCounts, LodKind, P3D, Point, TagData, Tagg, Vertex, Weights,
};

/// A LOD with 4 points, a triangle and a quad: 7 face corners.
fn lod() -> LOD {
    let mut lod = LOD::new(1.0);
    lod.points = (0..4).map(|_| Point::new()).collect();
    for corners in [3, 4] {
        let mut face = Face::new();
        face.vertices = (0..corners).map(|_| Vertex::new()).collect();
        lod.faces.push(face);
    }
    lod
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn ints(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn property(name: &str, value: &str) -> Vec<u8> {
    let mut data = Vec::new();
    for field in [name, value] {
        let mut bytes = field.as_bytes().to_vec();
        bytes.resize(64, 0);
        data.extend(bytes);
    }
    data
}

#[test]
fn kinds_follow_the_table() {
    let table = [
        (0.0, LodKind::Visual),
        (1.0, LodKind::Visual),
        (999.0, LodKind::Visual),
        (999.95, LodKind::ViewGunner),
        (1.0e3, LodKind::ViewGunner),
        (1.1e3, LodKind::ViewPilot),
        (1.2e3, LodKind::ViewCargo),
        (1.0e4, LodKind::ShadowVolume),
        (10_010.0, LodKind::ShadowVolume),
        (1.0e13, LodKind::Geometry),
        (1.0e15, LodKind::Memory),
        (2.0e15, LodKind::LandContact),
        (3.0e15, LodKind::Roadway),
        (4.0e15, LodKind::Paths),
        (5.0e15, LodKind::HitPoints),
        (6.0e15, LodKind::ViewGeometry),
        (7.0e15, LodKind::FireGeometry),
    ];
    for (resolution, kind) in table {
        assert_eq!(LodKind::of(resolution), Some(kind), "{resolution}");
        assert_eq!(LOD::new(resolution).kind(), Some(kind), "{resolution}");
    }
    for resolution in [2.0e13, -1.0, f32::NAN, f32::INFINITY, 2.0e4, 1.05e3, 8.0e15] {
        assert_eq!(LodKind::of(resolution), None, "{resolution}");
    }
    for kind in table.map(|(_, kind)| kind) {
        let collision = matches!(
            kind,
            LodKind::Geometry | LodKind::ViewGeometry | LodKind::FireGeometry
        );
        assert_eq!(kind.is_collision(), collision, "{kind:?}");
    }
}

#[test]
fn counts_leave_the_spare_vertex_of_a_triangle_out() {
    let mut lod = lod();
    lod.faces[0].spare_vertex = Some(Vertex::new());
    assert_eq!(lod.counts(), LodCounts::new(4, 2, 7));
}

#[test]
fn each_tag_decodes_and_encodes_to_the_same_bytes() {
    let uvs: Vec<(f32, f32)> = (0..7u8).map(|i| (f32::from(i), 0.5)).collect();
    let mut uv_data = ints(&[1]);
    uv_data.extend(uvs.iter().flat_map(|&(u, v)| floats(&[u, v])));
    let mut animation = floats(&[0.25]);
    let points = [
        (1.0, 2.0, 3.0),
        (4.0, 5.0, 6.0),
        (7.0, 8.0, 9.0),
        (0.0, -1.0, -2.0),
    ];
    animation.extend(points.iter().flat_map(|&(x, y, z)| floats(&[x, y, z])));
    let weights = Weights::new(vec![1, 0, 255, 0], vec![0, 1]);

    let cases = [
        (
            "#Property#",
            property("autocenter", "0"),
            TagData::Property {
                name: "autocenter".to_string(),
                value: "0".to_string(),
            },
        ),
        (
            "#Mass#",
            floats(&[1.0, 2.5, 0.0, 4.0]),
            TagData::Mass(vec![1.0, 2.5, 0.0, 4.0]),
        ),
        (
            "#SharpEdges#",
            ints(&[0, 1, 2, 3]),
            TagData::SharpEdges(vec![[0, 1], [2, 3]]),
        ),
        ("#UVSet#", uv_data, TagData::UvSet { id: 1, uvs }),
        (
            "#Animation#",
            animation,
            TagData::Animation {
                time: 0.25,
                points: points.to_vec(),
            },
        ),
        (
            "door",
            vec![1, 0, 255, 0, 0, 1],
            TagData::Weights(weights.clone()),
        ),
        (
            "#Selected#",
            vec![1, 0, 255, 0, 0, 1],
            TagData::Weights(weights.clone()),
        ),
        (
            "#Lock#",
            vec![1, 0, 255, 0, 0, 1],
            TagData::Weights(weights.clone()),
        ),
        (
            "#Hide#",
            vec![1, 0, 255, 0, 0, 1],
            TagData::Weights(weights.clone()),
        ),
        ("#Future#", vec![9, 8, 7], TagData::Other(vec![9, 8, 7])),
    ];
    let lod = lod();
    for (name, data, expected) in cases {
        let tagg = Tagg::new(1, name, data);
        let decoded = lod.decode(&tagg).unwrap();
        assert_eq!(decoded, expected, "{name}");
        assert_eq!(decoded, TagData::decode(&tagg, lod.counts()).unwrap());
        assert_eq!(decoded.encode().unwrap(), tagg.data, "{name}");
    }
    assert_eq!(weights.point_indices().collect::<Vec<_>>(), [0, 2]);
    assert_eq!(weights.face_indices().collect::<Vec<_>>(), [1]);
}

#[test]
fn a_tag_of_the_wrong_size_is_an_error_that_names_it() {
    let lod = lod();
    let mut short_uvs = ints(&[0]);
    short_uvs.extend(floats(&[0.0; 12]));
    let cases = [
        ("#Mass#", vec![0; 15]),
        ("#Mass#", vec![0; 20]),
        ("#UVSet#", vec![0; 3]),
        ("#UVSet#", short_uvs),
        ("#SharpEdges#", vec![0; 12]),
        ("#Property#", vec![0; 127]),
        ("#Animation#", vec![0; 4 + 3 * 12]),
        ("#Selected#", vec![0; 5]),
        ("door", vec![0; 5]),
    ];
    for (name, data) in cases {
        let tagg = Tagg::new(1, name, data);
        let error = lod.decode(&tagg).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains(name), "{name}: {error}");
        assert!(error.to_string().contains("LOD"), "{name}: {error}");
    }
}

#[test]
fn a_tag_of_a_fixed_form_names_the_size_that_it_must_have() {
    for (name, size) in [("#Property#", "128"), ("#SharpEdges#", "a multiple of 8")] {
        let tagg = Tagg::new(1, name, vec![0; 12]);
        let error = lod().decode(&tagg).unwrap_err().to_string();
        assert!(error.contains(&format!("must have {size}")), "{error}");
        assert!(!error.contains("points"), "{error}");
    }
}

#[test]
fn a_name_from_the_file_is_escaped_in_the_message() {
    let tagg = Tagg::new(1, "a\nb", vec![0; 1]);
    let error = lod().decode(&tagg).unwrap_err();
    assert!(!error.to_string().contains('\n'), "{error}");
}

#[test]
fn huge_counts_are_an_error_not_an_overflow() {
    let counts = LodCounts::new(usize::MAX, usize::MAX, usize::MAX);
    for name in ["#Mass#", "#UVSet#", "#Animation#", "door"] {
        let tagg = Tagg::new(1, name, vec![0; 4]);
        assert!(TagData::decode(&tagg, counts).is_err(), "{name}");
    }
}

#[test]
fn an_inactive_tag_is_other() {
    let tagg = Tagg::new(0, "#Mass#", vec![1, 2, 3]);
    assert_eq!(lod().decode(&tagg).unwrap(), TagData::Other(vec![1, 2, 3]));
}

#[test]
fn a_lod_without_faces_has_an_empty_uv_set() {
    let tagg = Tagg::new(1, "#UVSet#", ints(&[2]));
    assert_eq!(
        LOD::new(1.0).decode(&tagg).unwrap(),
        TagData::UvSet {
            id: 2,
            uvs: Vec::new()
        }
    );
}

#[test]
fn weights_convert_both_ways() {
    for byte in 0..=u8::MAX {
        assert_eq!(Weights::byte(Weights::weight(byte)), Some(byte), "{byte}");
    }
    assert!((Weights::weight(0) - 0.0).abs() < 1e-6);
    assert!((Weights::weight(1) - 1.0).abs() < 1e-6);
    assert!((Weights::weight(2) - (1.0 - 1.0 / 255.0)).abs() < 1e-6);
    assert!((Weights::weight(255) - (1.0 - 254.0 / 255.0)).abs() < 1e-6);
    assert_eq!(Weights::byte(0.0001), Some(255));
    assert_eq!(Weights::byte(0.9999), Some(1));
    assert_eq!(Weights::byte(0.5), Some(129));
    assert_eq!(Weights::byte(-0.0), Some(0));
    for weight in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
        assert_eq!(Weights::byte(weight), None, "{weight}");
    }
}

#[test]
fn a_long_or_nul_property_does_not_encode() {
    let encode = |name: &str, value: &str| {
        TagData::Property {
            name: name.to_string(),
            value: value.to_string(),
        }
        .encode()
    };
    let fits = "a".repeat(63);
    assert_eq!(encode(&fits, &fits).unwrap(), property(&fits, &fits));
    // 32 two-byte characters are 64 bytes.
    for bad in ["a".repeat(64), "ä".repeat(32), "a\0b".to_string()] {
        for (name, value) in [(bad.as_str(), "v"), ("n", bad.as_str())] {
            let error = encode(name, value).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }
}

#[test]
fn accessors_read_the_active_tag() {
    let mut lod = lod();
    let weights = vec![1, 0, 255, 0, 0, 1];
    let mut uv_1 = ints(&[1]);
    uv_1.extend(floats(&[0.5; 14]));
    let mut uv_0 = ints(&[0]);
    uv_0.extend(floats(&[0.25; 14]));
    lod.taggs = vec![
        Tagg::new(0, "#Mass#", vec![1]),
        Tagg::new(1, "#Mass#", floats(&[1.0, 2.0, 3.0, 4.0])),
        Tagg::new(0, "#Selected#", vec![1]),
        Tagg::new(1, "#Selected#", weights.clone()),
        Tagg::new(0, "door", vec![1]),
        Tagg::new(1, "door", weights.clone()),
        Tagg::new(0, "#SharpEdges#", vec![1]),
        Tagg::new(1, "#SharpEdges#", ints(&[0, 1])),
        Tagg::new(0, "#UVSet#", vec![1]),
        Tagg::new(1, "#UVSet#", uv_1),
        Tagg::new(1, "#UVSet#", uv_0),
    ];
    let expected = Weights::new(vec![1, 0, 255, 0], vec![0, 1]);
    assert_eq!(lod.masses().unwrap(), Some(vec![1.0, 2.0, 3.0, 4.0]));
    assert_eq!(lod.selected().unwrap(), Some(expected.clone()));
    assert_eq!(lod.selection("door").unwrap(), Some(expected));
    assert_eq!(lod.sharp_edges().unwrap(), [[0, 1]]);
    assert_eq!(
        lod.uv_sets().unwrap(),
        [(1, vec![(0.5, 0.5); 7]), (0, vec![(0.25, 0.25); 7])]
    );
}

#[test]
fn the_first_selection_of_a_name_counts() {
    let mut lod = lod();
    lod.taggs = vec![
        Tagg::new(1, "door", vec![1, 0, 0, 0, 0, 0]),
        Tagg::new(1, "door", vec![0, 1, 0, 0, 0, 0]),
    ];
    let first = lod.selection("door").unwrap().unwrap();
    assert_eq!(first.points, [1, 0, 0, 0]);
    // The name is exact.
    assert_eq!(lod.selection("Door").unwrap(), None);
}

#[test]
fn a_bad_tag_is_an_error_and_a_missing_one_is_none() {
    let mut lod = lod();
    assert_eq!(lod.selection("door").unwrap(), None);
    assert_eq!(lod.selected().unwrap(), None);
    assert_eq!(lod.masses().unwrap(), None);
    assert_eq!(lod.total_mass().unwrap(), None);
    assert_eq!(lod.sharp_edges().unwrap(), Vec::<[u32; 2]>::new());
    assert_eq!(lod.uv_sets().unwrap(), Vec::new());
    // A `#...#` tag is not a selection.
    lod.taggs = vec![Tagg::new(1, "#Mass#", vec![0; 6])];
    assert_eq!(lod.selection("#Mass#").unwrap(), None);

    for name in ["door", "#Selected#", "#Mass#", "#SharpEdges#", "#UVSet#"] {
        lod.taggs = vec![Tagg::new(1, name, vec![0; 3])];
        let error = match name {
            "door" => lod.selection(name).map(drop),
            "#Selected#" => lod.selected().map(drop),
            "#Mass#" => lod.total_mass().map(drop),
            "#SharpEdges#" => lod.sharp_edges().map(drop),
            _ => lod.uv_sets().map(drop),
        }
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        let message = error.to_string();
        assert!(message.contains("LOD Resolution 1"), "{message}");
        assert!(message.contains(name), "{message}");
    }
}

#[test]
fn total_mass_sums() {
    let mut lod = lod();
    // The sum in `f32` is 16777216: each 1 is lost.
    let masses = [16_777_216.0, 1.0, 1.0, 1.0];
    lod.taggs = vec![Tagg::new(1, "#Mass#", floats(&masses))];
    let total = lod.total_mass().unwrap().unwrap();
    assert!((total - 16_777_219.0).abs() < 1e-6, "{total}");
}

#[test]
fn a_model_gives_the_first_lod_of_a_kind_and_the_finest_visual_one() {
    let mut model = P3D::new(257);
    assert!(model.lod(LodKind::Visual).is_none());
    let mut first_memory = LOD::new(1.0e15);
    first_memory.flags = 1;
    model.lods = vec![LOD::new(2.0), first_memory, LOD::new(1.0), LOD::new(1.0e15)];
    let visual = model.lod(LodKind::Visual).unwrap();
    assert!(std::ptr::eq(visual, &raw const model.lods[2]));
    assert_eq!(model.lod(LodKind::Memory).unwrap().flags, 1);
    assert!(model.lod(LodKind::Geometry).is_none());
}

#[test]
fn memory_points_have_their_coordinates() {
    let mut model = P3D::new(257);
    model.lods = vec![lod()];
    assert_eq!(model.memory_points().unwrap(), Vec::new());

    let mut memory = LOD::new(1.0e15);
    for x in [1.0, 2.0, 3.0] {
        let mut point = Point::new();
        point.coords = (x, 2.0 * x, 3.0 * x);
        memory.points.push(point);
    }
    memory.taggs = vec![
        Tagg::new(0, "old", vec![1, 1, 1]),
        Tagg::new(1, "#Selected#", vec![1, 1, 1]),
        Tagg::new(1, "Zeta_axis", vec![1, 0, 255]),
        Tagg::new(1, "empty", vec![0, 0, 0]),
        Tagg::new(1, "alpha", vec![0, 1, 0]),
        Tagg::new(1, "Zeta_axis", vec![0, 1, 0]),
    ];
    model.lods.push(memory);
    assert_eq!(
        model.memory_points().unwrap(),
        [
            (
                "Zeta_axis".to_string(),
                vec![[1.0, 2.0, 3.0], [3.0, 6.0, 9.0]]
            ),
            ("alpha".to_string(), vec![[2.0, 4.0, 6.0]]),
            ("Zeta_axis".to_string(), vec![[2.0, 4.0, 6.0]]),
        ]
    );

    model.lods[1].taggs.push(Tagg::new(1, "bad", vec![1]));
    let message = model.memory_points().unwrap_err().to_string();
    assert!(message.contains("LOD Memory"), "{message}");
    assert!(message.contains("bad"), "{message}");
}
