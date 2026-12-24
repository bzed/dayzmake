//! The comparison of two MLOD models.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test helpers; the allow-in-tests settings only cover #[test] functions"
)]

use std::collections::BTreeSet;

use dayzmake_core::p3d::diff::{DiffOptions, Difference, diff};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};

const GEOMETRY: f32 = 1.0e13;

fn floats(values: &[f32]) -> Vec<u8> {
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

fn uv_set(id: u32, pairs: usize) -> Vec<u8> {
    let mut data = id.to_le_bytes().to_vec();
    data.extend(floats(&vec![0.5; pairs * 2]));
    data
}

fn vertex(point: u32, normal: u32) -> Vertex {
    let mut vertex = Vertex::new();
    vertex.point_index = point;
    vertex.normal_index = normal;
    vertex.uv = (0.25, 0.5);
    vertex
}

/// A LOD with 4 points, 2 normals, a triangle and a quad, and each kind of tag.
fn lod(resolution: f32) -> LOD {
    let mut lod = LOD::new(resolution);
    for coords in [
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
    ] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals = vec![(0.0, 0.0, 1.0), (0.0, 1.0, 0.0)];
    for corners in [&[0, 1, 2][..], &[0, 1, 2, 3]] {
        let mut face = Face::new();
        face.vertices = corners.iter().map(|&point| vertex(point, 0)).collect();
        face.texture = "a\\t_co.paa".to_string();
        face.material = "a\\m.rvmat".to_string();
        lod.faces.push(face);
    }
    lod.faces[0].spare_vertex = Some(Vertex::new());
    let weights = vec![1, 0, 1, 0, 1, 0];
    let tags: Vec<(&str, Vec<u8>)> = vec![
        ("#Property#", property("autocenter", "0")),
        ("#Property#", property("class", "house")),
        ("#Mass#", floats(&[1.0, 2.0, 3.0, 4.0])),
        (
            "#SharpEdges#",
            [0u32, 1, 1, 2]
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect(),
        ),
        ("#UVSet#", uv_set(0, 7)),
        ("#UVSet#", uv_set(1, 7)),
        (
            "#Animation#",
            floats(&[
                0.5, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
            ]),
        ),
        ("#Selected#", weights.clone()),
        ("#Lock#", weights.clone()),
        ("#Hide#", weights.clone()),
        ("door", weights.clone()),
        ("wing", weights.clone()),
        ("door", weights),
        ("#Foo#", vec![1, 2, 3]),
    ];
    lod.taggs = tags
        .into_iter()
        .map(|(name, data)| Tagg::new(1, name, data))
        .collect();
    lod.taggs.push(Tagg::new(0, "gone", vec![7, 8]));
    lod
}

/// Two LODs with the same number and a geometry LOD.
fn model() -> P3D {
    let mut p3d = P3D::new(0x101);
    p3d.lods = vec![lod(1.0), lod(GEOMETRY), lod(1.0)];
    p3d
}

fn bytes(p3d: &P3D) -> Vec<u8> {
    let mut out = Vec::new();
    p3d.write(&mut out).unwrap();
    out
}

fn compare(change: impl FnOnce(&mut P3D)) -> Vec<Difference> {
    let mut b = model();
    change(&mut b);
    bytes(&b);
    diff(&model(), &b, &DiffOptions::default())
}

fn tag<'a>(lod: &'a mut LOD, name: &str) -> &'a mut Tagg {
    lod.taggs.iter_mut().find(|t| t.name == name).unwrap()
}

/// The only difference of a change, which must have this `what`.
fn one(what: &str, change: impl FnOnce(&mut P3D)) -> Difference {
    let found = compare(change);
    assert_eq!(found.len(), 1, "{what}: {found:?}");
    assert_eq!(found[0].what, what, "{found:?}");
    found[0].clone()
}

#[test]
fn equal_models_have_no_difference() {
    assert_eq!(compare(|_| {}), []);
}

#[test]
fn a_moved_point_is_found() {
    let found = one("points", |p| p.lods[1].points[2].coords.1 = 1.25);
    assert_eq!(
        found.to_string(),
        "LOD 1 (Geometry): points: 1 of 4 differ, at most 0.25 m, first 2: (1, 1, 0) != (1, 1.25, 0)"
    );
    assert_eq!((found.lod_a, found.lod_b), (Some(1), Some(1)));
    assert_eq!(found.lod_name.as_deref(), Some("Geometry"));
}

#[test]
fn the_largest_move_is_the_euclidean_distance() {
    let found = one("points", |p| {
        p.lods[0].points[0].coords = (3.0, 4.0, 0.0);
        p.lods[0].points[1].coords.0 = 2.0;
    });
    assert!(
        found
            .message
            .starts_with("2 of 4 differ, at most 5 m, first 0: "),
        "{found}"
    );
}

#[test]
fn each_field_has_its_what() {
    one("version", |p| p.version = 0x100);
    one("lod-header", |p| p.lods[0].flags = 1);
    one("lod-header", |p| p.lods[0].version_major = 1);
    one("lod-header", |p| p.lods[0].version_minor = 1);
    one("point-flags", |p| p.lods[0].points[0].flags = 1);
    one("normals", |p| p.lods[0].face_normals[1].0 = 1.0);
    one("corners", |p| {
        p.lods[0].faces[0].vertices[0].point_index = 3;
    });
    one("corners", |p| {
        p.lods[0].faces[0].vertices[0].normal_index = 1;
    });
    one("uvs", |p| p.lods[0].faces[1].vertices[3].uv.1 = 1.0);
    one("spare-corner", |p| {
        p.lods[0].faces[0].spare_vertex.as_mut().unwrap().uv.0 = 1.0;
    });
    one("face-flags", |p| p.lods[0].faces[0].flags = 1);
    one("textures", |p| p.lods[0].faces[0].texture.clear());
    one("materials", |p| p.lods[0].faces[0].material.push('x'));
    one("property", |p| {
        p.lods[0].taggs[1].data = property("class", "tree");
    });
    one("mass", |p| {
        tag(&mut p.lods[0], "#Mass#").data = floats(&[1.0, 2.0, 3.0, 5.0]);
    });
    one("selection", |p| {
        tag(&mut p.lods[0], "#Selected#").data[0] = 2;
    });
    one("selection", |p| tag(&mut p.lods[0], "#Lock#").data[1] = 1);
    one("selection", |p| tag(&mut p.lods[0], "#Hide#").data[0] = 0);
    one("uv-set", |p| tag(&mut p.lods[0], "#UVSet#").data[5] = 1);
    one("tag", |p| tag(&mut p.lods[0], "#SharpEdges#").data[0] = 1);
    one("tag", |p| tag(&mut p.lods[0], "#Animation#").data[0] = 1);
    one("tag", |p| tag(&mut p.lods[0], "#Foo#").data[0] = 9);
    one("tag", |p| tag(&mut p.lods[0], "gone").data[0] = 9);
    one("tag", |p| tag(&mut p.lods[0], "#Foo#").active = 0);
    one("tag", |p| tag(&mut p.lods[0], "door").active = 2);
    one("tag-order", |p| p.lods[0].taggs.swap(10, 11));
    one("point-count", |p| {
        let lod = &mut p.lods[0];
        lod.points.push(Point::new());
        for tag in &mut lod.taggs {
            match tag.name.as_str() {
                "#Mass#" => tag.data.extend(floats(&[1.0])),
                "#Animation#" => tag.data.extend(floats(&[0.0; 3])),
                "#Selected#" | "#Lock#" | "#Hide#" | "door" | "wing" => tag.data.insert(4, 0),
                _ => {}
            }
        }
    });
    one("normal-count", |p| {
        p.lods[0].face_normals.push((0.0, 0.0, 0.0));
    });
    let found = compare(|p| {
        let lod = &mut p.lods[0];
        lod.faces.pop();
        for tag in &mut lod.taggs {
            match tag.name.as_str() {
                "#UVSet#" => tag.data.truncate(4 + 3 * 8),
                "#Selected#" | "#Lock#" | "#Hide#" | "door" | "wing" => tag.data.truncate(5),
                _ => {}
            }
        }
    });
    let whats: Vec<&str> = found.iter().map(|d| d.what).collect();
    assert_eq!(whats, ["face-count"], "{found:?}");
}

#[test]
fn another_corner_count_is_a_corner_difference() {
    let found = compare(|p| {
        let lod = &mut p.lods[0];
        lod.faces[1].vertices.pop();
        for tag in &mut lod.taggs {
            if tag.name == "#UVSet#" {
                tag.data.truncate(4 + 6 * 8);
            }
        }
    });
    let whats: Vec<&str> = found.iter().map(|d| d.what).collect();
    assert_eq!(whats, ["corners"], "{found:?}");
}

#[test]
fn a_tag_that_depends_on_a_count_is_still_missed() {
    let found = compare(|p| {
        let lod = &mut p.lods[0];
        lod.face_normals.pop();
        lod.points.push(Point::new());
        lod.taggs.retain(|t| t.name == "#Property#");
    });
    let count = |what| found.iter().filter(|d| d.what == what).count();
    assert_eq!(count("point-count"), 1);
    assert_eq!(count("normal-count"), 1);
    assert_eq!(count("selection"), 6, "{found:?}");
    assert_eq!(count("uv-set"), 2);
    assert_eq!(count("mass"), 1);
    assert_eq!(count("tag"), 4);
}

#[test]
fn inactive_tags_are_compared_when_a_count_differs() {
    // the size of an inactive tag does not depend on the counts
    let small = |points: usize, data: &[u8]| {
        let mut lod = LOD::new(1.0);
        lod.points = (0..points).map(|_| Point::new()).collect();
        lod.taggs.push(Tagg::new(0, "door", data.to_vec()));
        let mut p3d = P3D::new(0x101);
        p3d.lods.push(lod);
        p3d
    };
    let found = diff(&small(1, b"x"), &small(2, b"yy"), &DiffOptions::new(0.0));
    let whats: Vec<&str> = found.iter().map(|d| d.what).collect();
    assert_eq!(whats, ["point-count", "tag"], "{found:?}");
}

#[test]
fn a_selection_that_is_active_on_one_side_is_compared_when_a_count_differs() {
    for in_a in [true, false] {
        let mut b = model();
        b.lods[0].points.push(Point::new());
        for tag in &mut b.lods[0].taggs {
            match tag.name.as_str() {
                // an inactive selection, of any size
                "door" => tag.active = 0,
                // the other tags that depend on the number of points stay healthy
                "#Mass#" => tag.data.extend(floats(&[1.0])),
                "#Animation#" => tag.data.extend(floats(&[0.0; 3])),
                "#Selected#" | "#Lock#" | "#Hide#" => tag.data.insert(4, 0),
                name if !name.starts_with('#') && tag.active != 0 => tag.data.insert(4, 0),
                _ => {}
            }
        }
        bytes(&b);
        let a = model();
        let found = if in_a {
            diff(&a, &b, &DiffOptions::new(0.0))
        } else {
            diff(&b, &a, &DiffOptions::new(0.0))
        };
        let tags: Vec<&Difference> = found.iter().filter(|d| d.what == "tag").collect();
        // the model has two tags "door"
        assert_eq!(tags.len(), 2, "{found:?}");
        assert!(
            tags[0].message.contains("\"door\": the active byte"),
            "{found:?}"
        );
    }
}

#[test]
fn only_in_one_model() {
    let found = one("property", |p| {
        p.lods[0].taggs.remove(0);
    });
    assert!(
        found.message.contains("autocenter") && found.message.contains("only in a"),
        "{found}"
    );
    let found = one("selection", |p| {
        p.lods[0].taggs.push(Tagg::new(1, "new", vec![0; 6]));
    });
    assert!(
        found.message.contains("\"new\"") && found.message.contains("only in b"),
        "{found}"
    );
    let found = one("lod-only-in-a", |p| {
        p.lods.remove(1);
    });
    assert_eq!((found.lod_a, found.lod_b), (Some(1), None));
    let found = one("lod-only-in-b", |p| p.lods.push(lod(2.0)));
    assert_eq!((found.lod_a, found.lod_b), (None, Some(3)));
    assert!(
        found
            .to_string()
            .starts_with("LOD 3 (Resolution 2): lod-only-in-b: "),
        "{found}"
    );
}

#[test]
fn the_differences_are_in_the_order_of_the_lods_of_a() {
    let found = compare(|p| {
        p.lods[0].flags = 1;
        p.lods[2].flags = 1;
        p.lods.remove(1);
        p.lods.push(lod(2.0));
    });
    let found: Vec<_> = found.iter().map(|d| (d.what, d.lod_a, d.lod_b)).collect();
    assert_eq!(
        found,
        [
            ("lod-header", Some(0), Some(0)),
            ("lod-only-in-a", Some(1), None),
            ("lod-header", Some(2), Some(1)),
            ("lod-only-in-b", None, Some(2)),
        ]
    );
}

#[test]
fn lods_in_another_order_are_one_difference() {
    one("lod-order", |p| p.lods.swap(0, 1));
}

#[test]
fn lods_with_the_same_number_pair_in_file_order() {
    let found = one("point-flags", |p| p.lods[2].points[0].flags = 1);
    assert_eq!((found.lod_a, found.lod_b), (Some(2), Some(2)));
    // Swapped, the first LOD 1.0 of a pairs with the first one of b.
    let mut a = model();
    a.lods[2].flags = 5;
    let mut b = model();
    b.lods[0].flags = 5;
    let found = diff(&a, &b, &DiffOptions::default());
    let whats: Vec<(&str, Option<usize>)> = found.iter().map(|d| (d.what, d.lod_a)).collect();
    assert_eq!(whats, [("lod-header", Some(0)), ("lod-header", Some(2))]);
}

#[test]
fn the_same_nan_is_no_difference() {
    let mut a = model();
    let mut b = model();
    for p3d in [&mut a, &mut b] {
        p3d.lods[0].points[0].coords.0 = f32::from_bits(0x7fc0_0001);
        tag(&mut p3d.lods[0], "#Mass#").data = floats(&[f32::NAN; 4]);
    }
    assert_eq!(diff(&a, &b, &DiffOptions::default()), []);
    assert_eq!(diff(&a, &b, &DiffOptions::new(0.1)), []);
    b.lods[0].points[0].coords.0 = f32::from_bits(0x7fc0_0002);
    for tolerance in [0.0, 1.0e9] {
        let found = diff(&a, &b, &DiffOptions::new(tolerance));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].message.contains("other bits"), "{}", found[0]);
    }
}

#[test]
fn the_tolerance_hides_small_moves() {
    let mut b = model();
    let lod = &mut b.lods[0];
    lod.points[0].coords.0 = 0.001;
    lod.points[1].coords.1 = -0.0;
    lod.face_normals[0].0 = 0.001;
    lod.faces[0].vertices[0].uv.0 = 0.251;
    tag(lod, "#Mass#").data = floats(&[1.001, 2.0, 3.0, 4.0]);
    tag(lod, "#UVSet#").data[4..8].copy_from_slice(&0.501f32.to_le_bytes());
    tag(lod, "#Animation#").data[4..8].copy_from_slice(&0.001f32.to_le_bytes());
    assert_eq!(diff(&model(), &b, &DiffOptions::default()).len(), 6);
    assert_eq!(diff(&model(), &b, &DiffOptions::new(0.01)), []);
    assert_eq!(diff(&model(), &b, &DiffOptions::new(0.0001)).len(), 6);
    // A negative tolerance or NaN is exact.
    assert_eq!(diff(&model(), &b, &DiffOptions::new(-1.0)).len(), 6);
    assert_eq!(diff(&model(), &b, &DiffOptions::new(f32::NAN)).len(), 6);
}

#[test]
fn the_tolerance_is_not_for_time_resolution_and_spare_corner() {
    let mut b = model();
    tag(&mut b.lods[0], "#Animation#").data[0..4].copy_from_slice(&0.501f32.to_le_bytes());
    b.lods[0].faces[0].spare_vertex.as_mut().unwrap().uv.0 = 0.001;
    b.lods[1].resolution = 1.000_001e13;
    let found = diff(&model(), &b, &DiffOptions::new(1.0e9));
    let whats: Vec<&str> = found.iter().map(|d| d.what).collect();
    assert_eq!(
        whats,
        ["spare-corner", "tag", "lod-only-in-a", "lod-only-in-b"]
    );
}

#[test]
fn the_bytes_after_the_text_of_a_property_differ_at_each_tolerance() {
    let mut b = model();
    b.lods[0].taggs[0].data[127] = 1;
    let found = diff(&model(), &b, &DiffOptions::new(1.0e9));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].what, "property");
    assert!(found[0].message.contains("after the text"), "{}", found[0]);
}

#[test]
fn values_that_are_not_utf8_differ() {
    let mut a = model();
    let mut b = model();
    a.lods[0].taggs[0].data[64] = 0xfe;
    b.lods[0].taggs[0].data[64] = 0xff;
    let found = diff(&a, &b, &DiffOptions::default());
    assert_eq!(found.len(), 1);
    assert!(found[0].message.contains("not UTF-8"), "{}", found[0]);
}

#[test]
fn a_missing_spare_corner_is_a_zero_corner() {
    assert_eq!(compare(|p| p.lods[0].faces[0].spare_vertex = None), []);
    assert_eq!(
        compare(|p| p.lods[0].faces[1].spare_vertex = Some(vertex(1, 1))),
        []
    );
}

#[test]
fn a_selection_says_how_many_points_and_faces_changed() {
    let found = one("selection", |p| {
        tag(&mut p.lods[0], "wing").data = vec![0, 1, 2, 0, 1, 1];
    });
    assert!(found.message.contains("\"wing\""), "{found}");
    assert!(
        found
            .message
            .contains("points: 1 added, 1 removed, 1 with another weight"),
        "{found}"
    );
    assert!(
        found
            .message
            .contains("faces: 1 added, 0 removed, 0 with another weight"),
        "{found}"
    );
}

#[test]
fn names_from_the_file_are_printable() {
    let found = compare(|p| {
        p.lods[0].taggs.push(Tagg::new(1, "a\u{1b}[2J", vec![0; 6]));
        p.lods[0].faces[0].texture = "x\ny".to_string();
    });
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .all(|d| !d.to_string().contains(['\u{1b}', '\n'])),
        "{found:?}"
    );
}

#[test]
fn a_pair_of_tags_has_one_difference() {
    let found = one("tag", |p| {
        let tag = tag(&mut p.lods[0], "#Animation#");
        tag.active = 2;
        tag.data[0] = 1;
    });
    assert!(
        found.message.contains("active byte is 1 in a and 2 in b"),
        "{found}"
    );
}

/// Many tags of one name must not make the time quadratic.
#[test]
fn many_tags_of_one_name() {
    const COUNT: u32 = 200_000;
    let make = |reverse: bool| {
        let mut lod = LOD::new(1.0);
        lod.taggs = (0..COUNT)
            .map(|i| {
                let i = if reverse { COUNT - 1 - i } else { i };
                Tagg::new(1, "#Foo#", i.to_le_bytes().to_vec())
            })
            .collect();
        for _ in 0..COUNT / 2 {
            lod.taggs.push(Tagg::new(1, "#Mass#", Vec::new()));
        }
        let mut p3d = P3D::new(0x101);
        p3d.lods = vec![lod];
        p3d
    };
    let found = diff(&make(false), &make(true), &DiffOptions::default());
    assert_eq!(found.len(), usize::try_from(COUNT).unwrap());
}

fn pick(rng: &mut ChaCha20Rng, count: usize) -> usize {
    usize::try_from(rng.next_u32()).unwrap() % count
}

fn any_float(rng: &mut ChaCha20Rng, old: f32) -> f32 {
    match pick(rng, 8) {
        0 => -0.0,
        1 => 0.0,
        2 => f32::from_bits(0x7fc0_0000),
        3 => f32::from_bits(0x7fc0_0001),
        4 => f32::from_bits(old.to_bits() ^ 1),
        5 => old,
        6 => 1.0,
        _ => f32::from_bits(rng.next_u32()),
    }
}

fn any_string(rng: &mut ChaCha20Rng, old: &str) -> String {
    ["", old, "a\\t_co.paa", "x"][pick(rng, 4)].to_string()
}

fn mutate_vertex(rng: &mut ChaCha20Rng, vertex: &mut Vertex, points: usize, normals: usize) {
    match pick(rng, 4) {
        0 => vertex.point_index = u32::try_from(pick(rng, points)).unwrap(),
        1 => vertex.normal_index = u32::try_from(pick(rng, normals)).unwrap(),
        2 => vertex.uv.0 = any_float(rng, vertex.uv.0),
        _ => vertex.uv.1 = any_float(rng, vertex.uv.1),
    }
}

/// A selection of the writer must keep `points + faces` bytes.
fn has_fixed_size(tag: &Tagg) -> bool {
    tag.active != 0 && tag.is_selection()
}

/// Changes one field of one model. Indices stay in range, so that the model can be written.
#[expect(clippy::too_many_lines, reason = "one arm for each mutation")]
fn mutate(rng: &mut ChaCha20Rng, p3d: &mut P3D) {
    let lods = p3d.lods.len();
    let at = pick(rng, lods);
    let lod = &mut p3d.lods[at];
    let (points, normals, faces) = (lod.points.len(), lod.face_normals.len(), lod.faces.len());
    let tags = lod.taggs.len();
    let (point, normal, face, t) = (
        pick(rng, points),
        pick(rng, normals),
        pick(rng, faces),
        pick(rng, tags),
    );
    let corner = pick(rng, lod.faces[face].vertices.len());
    match pick(rng, 28) {
        0 => p3d.version ^= rng.next_u32() & 1,
        1 => lod.version_major ^= rng.next_u32() & 1,
        2 => lod.version_minor ^= rng.next_u32() & 1,
        3 => lod.flags ^= rng.next_u32() & 1,
        4 => lod.resolution = [1.0, 2.0, GEOMETRY, f32::NAN, -0.0, 0.0][pick(rng, 6)],
        5 => {
            let c = &mut lod.points[point].coords;
            let v = match pick(rng, 3) {
                0 => &mut c.0,
                1 => &mut c.1,
                _ => &mut c.2,
            };
            *v = any_float(rng, *v);
        }
        6 => lod.points[point].flags ^= rng.next_u32() & 1,
        7 => {
            let n = &mut lod.face_normals[normal];
            n.1 = any_float(rng, n.1);
        }
        8 => mutate_vertex(rng, &mut lod.faces[face].vertices[corner], points, normals),
        9 => {
            let spare = &mut lod.faces[face].spare_vertex;
            match pick(rng, 3) {
                0 => *spare = None,
                1 => *spare = Some(Vertex::new()),
                _ => mutate_vertex(rng, spare.get_or_insert_with(Vertex::new), points, normals),
            }
        }
        10 => lod.faces[face].flags ^= rng.next_u32() & 1,
        11 => {
            let f = &mut lod.faces[face];
            f.texture = any_string(rng, &f.texture);
        }
        12 => {
            let f = &mut lod.faces[face];
            f.material = any_string(rng, &f.material);
        }
        13 => {
            // Any byte of any tag: values, names of properties, bytes after a NUL, invalid UTF-8.
            let data = &mut lod.taggs[t].data;
            if !data.is_empty() {
                let i = pick(rng, data.len());
                data[i] = [0, 1, 0x80, 0xff, data[i], data[i] ^ 1][pick(rng, 6)];
            }
        }
        14 => {
            // A float of a tag, at a 4 byte step.
            let data = &mut lod.taggs[t].data;
            if data.len() >= 4 {
                let i = pick(rng, data.len() / 4) * 4;
                let old = f32::from_le_bytes(data[i..i + 4].try_into().unwrap());
                let new = any_float(rng, old).to_le_bytes();
                data[i..i + 4].copy_from_slice(&new);
            }
        }
        15 => {
            let tag = &mut lod.taggs[t];
            if !has_fixed_size(tag) {
                if pick(rng, 2) == 0 {
                    tag.data.push(0);
                } else {
                    tag.data.pop();
                }
            }
        }
        16 => {
            let tag = &mut lod.taggs[t];
            let active = [0, 1, 2][pick(rng, 3)];
            if active == 0 || !tag.is_selection() || tag.data.len() == points + faces {
                tag.active = active;
            }
        }
        17 => {
            let tag = &mut lod.taggs[t];
            let name = [
                "door",
                "wing",
                "#Selected#",
                "#Mass#",
                "#Foo#",
                "#Property#",
            ][pick(rng, 6)];
            let old = std::mem::replace(&mut tag.name, name.to_string());
            if has_fixed_size(tag) && tag.data.len() != points + faces {
                tag.name = old;
            }
        }
        18 => {
            let other = pick(rng, tags);
            lod.taggs.swap(t, other);
        }
        19 => {
            if tags > 1 {
                lod.taggs.remove(t);
            }
        }
        20 => {
            let copy = lod.taggs[t].clone();
            lod.taggs.insert(pick(rng, tags + 1), copy);
        }
        21 => {
            let other = pick(rng, lods);
            p3d.lods.swap(at, other);
        }
        22 => {
            if lods > 1 {
                p3d.lods.remove(at);
            }
        }
        23 => p3d.lods.push(self::lod([1.0, 2.0, GEOMETRY][pick(rng, 3)])),
        24 => lod.face_normals.push((0.0, 0.0, 1.0)),
        25 => {
            lod.points.push(Point::new());
            for tag in &mut lod.taggs {
                if has_fixed_size(tag) {
                    tag.data.insert(points, 0);
                }
            }
        }
        26 => {
            // Adds or removes the last face. Selections keep `points + faces` bytes.
            let add = faces == 1 || pick(rng, 2) == 0;
            if add {
                let mut face = Face::new();
                face.vertices = (0..3).map(|_| vertex(0, 0)).collect();
                lod.faces.push(face);
            } else {
                lod.faces.pop();
            }
            for tag in &mut lod.taggs {
                if has_fixed_size(tag) {
                    if add {
                        tag.data.push(0);
                    } else {
                        tag.data.pop();
                    }
                }
            }
        }
        _ => {
            // Changes the corner count of a face.
            let vertices = &mut lod.faces[face].vertices;
            if vertices.len() == 4 {
                vertices.pop();
            } else {
                vertices.push(vertex(0, 0));
            }
        }
    }
}

#[test]
fn no_difference_means_the_same_bytes() {
    let mut rng = ChaCha20Rng::seed_from_u64(0x0d1f);
    let (mut same, mut different) = (0, 0);
    let mut whats = BTreeSet::new();
    for round in 0..2000 {
        let (mut a, mut b) = (model(), model());
        // Some rounds start from a model that already has odd content.
        for _ in 0..pick(&mut rng, 3) {
            let seed = rng.next_u64();
            mutate(&mut ChaCha20Rng::seed_from_u64(seed), &mut a);
            mutate(&mut ChaCha20Rng::seed_from_u64(seed), &mut b);
        }
        mutate(&mut rng, &mut b);
        let equal = bytes(&a) == bytes(&b);
        for (a, b) in [(&a, &b), (&b, &a)] {
            let found = diff(a, b, &DiffOptions::default());
            assert_eq!(found.is_empty(), equal, "round {round}: {found:?}");
            whats.extend(found.iter().map(|d| d.what));
        }
        *(if equal { &mut same } else { &mut different }) += 1;
    }
    assert!(same > 100 && different > 1000, "{same} {different}");
    // The mutations reach each kind of difference.
    assert_eq!(whats.len(), 23, "{whats:?}");
}
