//! The edits of MLOD models.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test helpers; the allow-in-tests settings only cover #[test] functions"
)]

use std::io::{Cursor, ErrorKind};

use dayzmake_core::p3d::check::CheckOptions;
use dayzmake_core::p3d::diff::{DiffOptions, diff};
use dayzmake_core::p3d::{Face, LOD, LodKind, Movement, P3D, Point, ProxyPlacement, Tagg, Vertex};

#[path = "support/collision_lods.rs"]
mod collision_lods;

const GEOMETRY: f32 = 1.0e13;

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn indices(values: &[u32]) -> Vec<u8> {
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

/// The corners of the faces of [`lod`], in file order: a triangle, a quad and a proxy.
const FACES: [&[u32]; 3] = [&[0, 1, 4], &[0, 1, 2, 3], &[5, 6, 7]];

/// The UV pair of corner `corner` (counted over all faces) of set `set`.
fn uv(set: u16, corner: u16) -> (f32, f32) {
    let base = f32::from(set) * 100.0 + f32::from(corner);
    (base, base + 0.5)
}

fn uv_set(set: u16, corners: u16) -> Vec<u8> {
    let mut data = u32::from(set).to_le_bytes().to_vec();
    for corner in 0..corners {
        let (u, v) = uv(set, corner);
        data.extend(floats(&[u, v]));
    }
    data
}

/// Weights of a LOD with 9 points and 3 faces.
fn weights(points: &[(usize, u8)], faces: &[(usize, u8)]) -> Vec<u8> {
    weights_of(9, 3, points, faces)
}

/// Weights of a LOD with this many points and faces.
fn weights_of(
    points: usize,
    faces: usize,
    in_points: &[(usize, u8)],
    in_faces: &[(usize, u8)],
) -> Vec<u8> {
    let mut data = vec![0; points];
    for &(index, byte) in in_points {
        data[index] = byte;
    }
    data.resize(points + faces, 0);
    for &(index, byte) in in_faces {
        data[points + index] = byte;
    }
    data
}

const COORDS: [(f32, f32, f32); 9] = [
    (0.0, 0.0, 0.0),
    (1.0, 0.0, 0.0),
    (1.0, 1.0, 0.0),
    (0.0, 1.0, 0.0),
    (0.5, 0.5, 1.0),
    (2.0, 0.0, 0.0),
    (2.0, 0.1, 0.0),
    (2.0, 0.0, 0.2),
    // A point that only the selection "free" uses.
    (3.0, 3.0, 3.0),
];

/// A visual LOD with a triangle, a quad, a proxy triangle and each kind of tag.
fn lod() -> LOD {
    let mut lod = LOD::new(1.0);
    for coords in COORDS {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals = vec![(0.0, 0.0, 1.0), (0.0, 0.0, -1.0), (1.0, 0.0, 0.0)];
    let mut corner = 0u16;
    for (index, points) in FACES.iter().enumerate() {
        let mut face = Face::new();
        for &point in *points {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            vertex.normal_index = [0, 0, 2][index];
            vertex.uv = uv(9, corner);
            corner += 1;
            face.vertices.push(vertex);
        }
        if index < 2 {
            face.texture = "a\\t_co.paa".to_string();
            face.material = "a\\m.rvmat".to_string();
        }
        face.flags = u32::try_from(index).unwrap() + 7;
        if face.vertices.len() == 3 {
            face.spare_vertex = Some(Vertex::new());
        }
        lod.faces.push(face);
    }
    let animation: Vec<f32> = COORDS
        .iter()
        .flat_map(|&(x, y, z)| [x + 10.0, y, z])
        .collect();
    let mut frame = 0.5f32.to_le_bytes().to_vec();
    frame.extend(floats(&animation));
    let tags: Vec<(&str, Vec<u8>)> = vec![
        ("#SharpEdges#", indices(&[0, 1, 1, 2])),
        ("#Property#", property("autocenter", "0")),
        (
            "#Mass#",
            floats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]),
        ),
        ("#UVSet#", uv_set(0, 10)),
        ("#UVSet#", uv_set(1, 10)),
        ("#Animation#", frame),
        ("#Selected#", weights(&[(8, 1)], &[])),
        ("one", weights(&[(0, 1), (1, 128)], &[(0, 200)])),
        ("two", weights(&[(1, 1), (2, 1), (3, 1)], &[(1, 1)])),
        (
            "proxy:dz\\x.001",
            weights(&[(5, 1), (6, 1), (7, 1)], &[(2, 1)]),
        ),
        ("free", weights(&[(8, 1)], &[])),
    ];
    lod.taggs = tags
        .into_iter()
        .map(|(name, data)| Tagg::new(1, name, data))
        .collect();
    lod
}

fn model(lod: LOD) -> P3D {
    let mut p3d = P3D::new(0x101);
    p3d.lods.push(lod);
    p3d
}

fn written(p3d: &P3D) -> Vec<u8> {
    let mut out = Vec::new();
    p3d.write(&mut out).unwrap();
    out
}

/// `write` accepts the model, the model reads back without a difference, and each tag decodes.
fn healthy(lod: &LOD) {
    let p3d = model(lod.clone());
    let read = P3D::read(&mut Cursor::new(written(&p3d))).unwrap();
    assert_eq!(diff(&p3d, &read, &DiffOptions::new(0.0)), []);
    for tagg in &lod.taggs {
        lod.decode(tagg).unwrap();
    }
}

fn names(lod: &LOD) -> Vec<&str> {
    lod.taggs.iter().map(|tagg| tagg.name.as_str()).collect()
}

fn tag<'a>(lod: &'a LOD, name: &str) -> &'a Tagg {
    lod.taggs.iter().find(|tagg| tagg.name == name).unwrap()
}

fn coords(lod: &LOD, point: u32) -> (f32, f32, f32) {
    lod.points[point as usize].coords
}

fn frame_of(lod: &LOD) -> Vec<(f32, f32, f32)> {
    let data = &tag(lod, "#Animation#").data[4..];
    data.chunks(12)
        .map(|c| {
            let f = |i: usize| f32::from_le_bytes(c[i..i + 4].try_into().unwrap());
            (f(0), f(4), f(8))
        })
        .collect()
}

#[test]
fn the_helper_lod_is_healthy() {
    healthy(&lod());
}

#[test]
fn set_selection_goes_before_the_first_property_mass_or_uv_set() {
    let mut l = lod();
    l.set_selection("new", &[0, 4], &[1], 1.0).unwrap();
    healthy(&l);
    let names = names(&l);
    let at = names.iter().position(|&n| n == "new").unwrap();
    assert_eq!(names[at + 1], "#Property#");
    let selection = l.selection("new").unwrap().unwrap();
    assert_eq!(selection.points, [1, 0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(selection.faces, [0, 1, 0]);
}

#[test]
fn set_selection_goes_to_the_end_without_these_tags() {
    let mut l = lod();
    l.taggs
        .retain(|t| !matches!(t.name.as_str(), "#Property#" | "#Mass#" | "#UVSet#"));
    l.set_selection("new", &[0], &[], 0.5).unwrap();
    healthy(&l);
    assert_eq!(names(&l).last(), Some(&"new"));
}

#[test]
fn set_selection_replaces_in_place() {
    let mut l = lod();
    let before = names(&l)
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    l.set_selection("one", &[3], &[], 0.5).unwrap();
    healthy(&l);
    assert_eq!(names(&l), before);
    let selection = l.selection("one").unwrap().unwrap();
    assert_eq!(selection.points, [0, 0, 0, 129, 0, 0, 0, 0, 0]);
    assert_eq!(selection.faces, [0, 0, 0]);
}

#[test]
fn names_of_selections_compare_exactly() {
    let mut l = lod();
    l.set_selection("One", &[3], &[], 1.0).unwrap();
    assert_eq!(l.selection("one").unwrap(), lod().selection("one").unwrap());
    assert!(!l.remove_selection("ONE"));
}

#[test]
fn set_selection_refuses_bad_arguments() {
    let original = lod();
    let cases: [(&str, &[u32], &[u32], f32); 9] = [
        ("", &[0], &[], 1.0),
        ("#x", &[0], &[], 1.0),
        ("a#b", &[0], &[], 1.0),
        ("a\0b", &[0], &[], 1.0),
        ("a", &[9], &[], 1.0),
        ("a", &[0], &[3], 1.0),
        ("a", &[0], &[], 0.0),
        ("a", &[0], &[], 1.5),
        ("a", &[0], &[], f32::NAN),
    ];
    for (name, points, faces, weight) in cases {
        let mut l = lod();
        let error = l.set_selection(name, points, faces, weight).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{name:?}");
        assert_eq!(l, original, "{name:?} {weight}");
    }
}

#[test]
fn remove_selection_removes_the_active_tags() {
    let mut l = lod();
    l.taggs.push(Tagg::new(0, "one", vec![1]));
    assert!(l.remove_selection("one"));
    healthy(&l);
    assert!(l.selection("one").unwrap().is_none());
    assert_eq!(tag(&l, "one").active, 0);
    assert!(!l.remove_selection("one"));
    assert!(!l.remove_selection("#Selected#"));
    assert!(!l.remove_selection("#Mass#"));
}

#[test]
fn set_property_replaces_in_place_without_regard_to_case() {
    let mut l = lod();
    let at = names(&l).iter().position(|&n| n == "#Property#").unwrap();
    l.set_property("AutoCenter", "1").unwrap();
    healthy(&l);
    assert_eq!(
        l.properties(),
        [("AutoCenter".to_string(), "1".to_string())]
    );
    assert_eq!(names(&l)[at], "#Property#");
}

#[test]
fn a_new_property_goes_after_the_last_property_or_selection() {
    let mut l = lod();
    l.set_property("class", "house").unwrap();
    healthy(&l);
    let at = names(&l).iter().position(|&n| n == "#Property#").unwrap();
    assert_eq!(names(&l)[at + 1], "#Property#");
    assert_eq!(l.properties()[1].0, "class");

    let mut l = lod();
    l.taggs.retain(|t| t.name != "#Property#");
    l.set_property("class", "house").unwrap();
    healthy(&l);
    let names_now = names(&l);
    let at = names_now.iter().position(|&n| n == "#Property#").unwrap();
    assert_eq!(names_now[at - 1], "free");

    let mut l = LOD::new(GEOMETRY);
    l.set_property("class", "house").unwrap();
    healthy(&l);
    assert_eq!(names(&l), ["#Property#"]);
}

#[test]
fn set_property_refuses_long_and_nul_text() {
    let original = lod();
    let long = "x".repeat(64);
    for (name, value) in [("a", long.as_str()), (long.as_str(), "a"), ("a\0", "b")] {
        let mut l = lod();
        let error = l.set_property(name, value).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(l, original);
    }
}

#[test]
fn remove_property_ignores_case() {
    let mut l = lod();
    assert!(l.remove_property("AUTOCENTER"));
    healthy(&l);
    assert_eq!(l.properties(), []);
    assert!(!l.remove_property("autocenter"));
}

#[test]
fn set_total_mass_gives_each_point_the_same_mass() {
    let mut l = lod();
    l.set_total_mass(18.0).unwrap();
    healthy(&l);
    assert_eq!(l.masses().unwrap().unwrap(), [2.0; 9]);

    let mut l = lod();
    l.taggs.retain(|t| t.name != "#Mass#");
    l.set_total_mass(0.0).unwrap();
    healthy(&l);
    let names_now = names(&l);
    let at = names_now.iter().position(|&n| n == "#Mass#").unwrap();
    assert_eq!(names_now[at + 1], "#UVSet#");

    let mut l = lod();
    l.taggs.clear();
    l.set_total_mass(9.0).unwrap();
    healthy(&l);
    assert_eq!(names(&l), ["#Mass#"]);
}

#[test]
fn set_total_mass_refuses_bad_arguments() {
    let original = lod();
    for mass in [-1.0, f32::NAN, f32::INFINITY] {
        let mut l = lod();
        let error = l.set_total_mass(mass).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(l, original);
    }
    let mut empty = LOD::new(GEOMETRY);
    let error = empty.set_total_mass(1.0).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(empty.taggs, []);
}

#[test]
fn remove_mass_removes_the_tag() {
    let mut l = lod();
    assert!(l.remove_mass());
    healthy(&l);
    assert!(l.masses().unwrap().is_none());
    assert!(!l.remove_mass());
}

#[test]
fn set_memory_point_adds_a_point() {
    let mut l = lod();
    let index = l.set_memory_point("axis", [4.0, 5.0, 6.0]).unwrap();
    healthy(&l);
    assert_eq!(index, 9);
    assert_eq!(l.points.len(), 10);
    assert_eq!(coords(&l, 9), (4.0, 5.0, 6.0));
    assert_eq!(l.points[9].flags, 0);
    assert!(l.masses().unwrap().unwrap()[9].abs() < f32::EPSILON);
    assert_eq!(frame_of(&l)[9], (4.0, 5.0, 6.0));
    let new = l.selection("axis").unwrap().unwrap();
    assert_eq!(new.points, [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(new.faces, [0, 0, 0]);
    assert_eq!(l.selected().unwrap().unwrap().points[9], 0);
    assert_eq!(l.selection("one").unwrap().unwrap().points[9], 0);
    let names_now = names(&l);
    let at = names_now.iter().position(|&n| n == "axis").unwrap();
    assert_eq!(names_now[at + 1], "#Property#");
}

#[test]
fn set_memory_point_moves_a_free_point_of_the_selection() {
    let mut l = lod();
    let index = l.set_memory_point("free", [4.0, 5.0, 6.0]).unwrap();
    healthy(&l);
    assert_eq!(index, 8);
    assert_eq!(l.points.len(), 9);
    assert_eq!(coords(&l, 8), (4.0, 5.0, 6.0));
    assert_eq!(frame_of(&l)[8], (4.0, 5.0, 6.0));
    assert_eq!(frame_of(&l)[0], (10.0, 0.0, 0.0));
    let selection = l.selection("free").unwrap().unwrap();
    assert_eq!(selection.points, [0, 0, 0, 0, 0, 0, 0, 0, 1]);
}

#[test]
fn set_memory_point_refuses_a_selection_with_several_points() {
    // An axis needs both positions, so one position is not enough.
    let mut l = lod();
    l.set_selection("free", &[8, 0, 1], &[0], 0.5).unwrap();
    let original = l.clone();
    let error = l.set_memory_point("free", [1.0, 2.0, 3.0]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(error.to_string().contains("free"), "{error}");
    assert_eq!(l, original);
}

/// The resolution number of a Memory LOD.
const MEMORY: f32 = 1.0e15;

/// The points that `P3D::memory_points` gives for the selection `name` of `lod`.
fn memory_points_of(lod: &LOD, name: &str) -> Vec<[f32; 3]> {
    let mut lod = lod.clone();
    lod.resolution = MEMORY;
    model(lod)
        .memory_points()
        .unwrap()
        .into_iter()
        .find(|(found, _)| found == name)
        .map_or_else(Vec::new, |(_, points)| points)
}

#[test]
fn set_memory_points_writes_the_points_of_an_axis_in_their_order() {
    let mut l = lod();
    let points = l
        .set_memory_points("axis", &[[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]])
        .unwrap();
    healthy(&l);
    assert_eq!(points, [9, 10]);
    assert_eq!(l.points.len(), 11);
    assert_eq!(coords(&l, 9), (0.0, 0.0, 0.0));
    assert_eq!(coords(&l, 10), (0.0, 1.0, 0.0));
    assert_eq!(frame_of(&l)[10], (0.0, 1.0, 0.0));
    assert_eq!(l.points[10].flags, 0);
    let selection = l.selection("axis").unwrap().unwrap();
    assert_eq!(selection.points, [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
    assert_eq!(selection.faces, [0, 0, 0]);
    assert_eq!(
        memory_points_of(&l, "axis"),
        [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    // both points are free, so the edit moves them and keeps the order of the positions
    let points = l
        .set_memory_points("axis", &[[0.0, 2.0, 0.0], [0.0, 3.0, 0.0]])
        .unwrap();
    healthy(&l);
    assert_eq!(points, [9, 10]);
    assert_eq!(l.points.len(), 11);
    assert_eq!(coords(&l, 9), (0.0, 2.0, 0.0));
    assert_eq!(coords(&l, 10), (0.0, 3.0, 0.0));
    assert_eq!(frame_of(&l)[9], (0.0, 2.0, 0.0));
    assert_eq!(
        memory_points_of(&l, "axis"),
        [[0.0, 2.0, 0.0], [0.0, 3.0, 0.0]]
    );
}

#[test]
fn one_point_becomes_an_axis() {
    let mut l = lod();
    assert_eq!(l.set_memory_point("axis", [0.0, 0.0, 0.0]).unwrap(), 9);
    let points = l
        .set_memory_points("axis", &[[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]])
        .unwrap();
    healthy(&l);
    // the free point 9 keeps the first position; the second point is new
    assert_eq!(points, [9, 10]);
    assert_eq!(l.points.len(), 11);
    assert_eq!(
        memory_points_of(&l, "axis"),
        [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]
    );
}

#[test]
fn set_memory_points_keeps_the_order_when_a_point_is_shared() {
    let mut l = lod();
    // the selection "free" of the fixture uses point 8; without it, only point 8 is free
    l.remove_selection("free");
    l.set_selection("axis", &[0, 8], &[], 1.0).unwrap();
    // a face uses point 0, so only point 8 moves; the second position gets a new point
    let points = l
        .set_memory_points("axis", &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]])
        .unwrap();
    healthy(&l);
    assert_eq!(points, [8, 9]);
    assert_eq!(coords(&l, 0), COORDS[0]);
    assert_eq!(coords(&l, 8), (1.0, 1.0, 1.0));
    assert_eq!(coords(&l, 9), (2.0, 2.0, 2.0));
    assert_eq!(
        memory_points_of(&l, "axis"),
        [[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]]
    );
}

#[test]
fn set_memory_points_refuses_more_points_than_positions() {
    let mut l = lod();
    let original = l.clone();
    let error = l
        .set_memory_points("two", &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]])
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    let message = error.to_string();
    assert!(message.contains("two"), "{message}");
    assert!(message.contains("3 positions"), "{message}");
    assert!(message.contains("3 points"), "{message}");
    assert!(message.contains("not 2"), "{message}");
    assert_eq!(l, original);
    // the three positions of the three points are accepted
    let points = l
        .set_memory_points("two", &[[4.0, 4.0, 4.0], [5.0, 5.0, 5.0], [6.0, 6.0, 6.0]])
        .unwrap();
    healthy(&l);
    assert_eq!(points, [9, 10, 11]);
    assert_eq!(
        memory_points_of(&l, "two"),
        [[4.0, 4.0, 4.0], [5.0, 5.0, 5.0], [6.0, 6.0, 6.0]]
    );
}

#[test]
fn set_memory_points_refuses_bad_arguments() {
    let original = lod();
    for (name, positions) in [
        ("", vec![[0.0; 3]]),
        ("#x", vec![[0.0; 3]]),
        ("a\0", vec![[0.0; 3]]),
        ("free", Vec::new()),
        ("free", vec![[f32::NAN, 0.0, 0.0]]),
        ("new", vec![[0.0, f32::INFINITY, 0.0]]),
    ] {
        let mut l = lod();
        let error = l.set_memory_points(name, &positions).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{name}");
        assert_eq!(l, original, "{name} {positions:?}");
    }
}

#[test]
fn a_shared_point_does_not_move() {
    // A face uses point 0, a sharp edge uses point 2, and another selection uses point 8.
    let mut sharp = lod();
    sharp.faces.clear();
    sharp
        .taggs
        .retain(|t| matches!(t.name.as_str(), "#SharpEdges#"));
    let mut other = lod();
    other
        .taggs
        .push(Tagg::new(1, "three", weights(&[(8, 1)], &[])));
    let cases = [
        ("face", lod(), 0),
        ("edge", sharp, 2),
        ("selection", other, 8),
    ];
    for (what, mut l, point) in cases {
        l.set_selection("target", &[point], &[], 1.0).unwrap();
        let index = l.set_memory_point("target", [7.0, 7.0, 7.0]).unwrap();
        healthy(&l);
        assert_eq!(index, 9, "{what}");
        assert_eq!(coords(&l, point), COORDS[point as usize], "{what}");
        let selection = l.selection("target").unwrap().unwrap();
        assert_eq!(selection.points[9], 1, "{what}");
        assert_eq!(selection.points[point as usize], 0, "{what}");
    }
}

#[test]
fn selected_lock_and_hide_do_not_keep_a_point() {
    let mut l = lod();
    l.taggs
        .push(Tagg::new(1, "#Lock#", weights(&[(8, 1)], &[])));
    l.taggs
        .push(Tagg::new(1, "#Hide#", weights(&[(8, 1)], &[])));
    assert_eq!(l.set_memory_point("free", [0.0, 0.0, 0.0]).unwrap(), 8);
}

#[test]
fn set_memory_point_refuses_bad_arguments() {
    let original = lod();
    for (name, position) in [
        ("", [0.0; 3]),
        ("#x", [0.0; 3]),
        ("a\0", [0.0; 3]),
        ("free", [f32::NAN, 0.0, 0.0]),
        ("new", [0.0, f32::INFINITY, 0.0]),
    ] {
        let mut l = lod();
        let error = l.set_memory_point(name, position).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(l, original);
    }
}

#[test]
fn set_memory_point_in_an_empty_lod() {
    let mut l = LOD::new(1.0e15);
    assert_eq!(l.set_memory_point("a", [1.0, 0.0, 0.0]).unwrap(), 0);
    assert_eq!(l.set_memory_point("b", [2.0, 0.0, 0.0]).unwrap(), 1);
    assert_eq!(l.set_memory_point("a", [3.0, 0.0, 0.0]).unwrap(), 0);
    healthy(&l);
}

/// Each corner of each face as (point, UV of the vertex, UV of each set), sorted.
fn corner_uvs(lod: &LOD) -> Vec<(u32, Vec<(f32, f32)>)> {
    let sets = lod.uv_sets().unwrap();
    let mut corner = 0;
    let mut out = Vec::new();
    for face in &lod.faces {
        for vertex in &face.vertices {
            let mut uvs = vec![vertex.uv];
            uvs.extend(sets.iter().map(|(_, pairs)| pairs[corner]));
            out.push((vertex.point_index, uvs));
            corner += 1;
        }
    }
    out
}

/// The UVs that the corners of face `face` of the original have, by point index.
fn original_uvs(face: usize, point: u32) -> Vec<(f32, f32)> {
    let before: usize = FACES[..face].iter().map(|f| f.len()).sum();
    let at = FACES[face].iter().position(|&p| p == point).unwrap();
    let corner = u16::try_from(before + at).unwrap();
    vec![uv(9, corner), uv(0, corner), uv(1, corner)]
}

#[test]
fn every_corner_keeps_its_uv() {
    let mut l = lod();
    assert_eq!(l.triangulate().unwrap(), 1);
    healthy(&l);
    // The faces are: triangle, the two halves of the quad, proxy.
    let origin = [0, 1, 1, 2];
    let mut uvs = corner_uvs(&l).into_iter();
    for (face, &from) in l.faces.iter().zip(&origin) {
        for _ in &face.vertices {
            let (point, got) = uvs.next().unwrap();
            assert_eq!(got, original_uvs(from, point), "face of {from}");
        }
    }

    let mut l = lod();
    assert_eq!(l.make_double_sided().unwrap(), 2);
    healthy(&l);
    // The faces are: triangle, quad, proxy, twin of the triangle, twin of the quad.
    let origin = [0, 1, 2, 0, 1];
    let mut uvs = corner_uvs(&l).into_iter();
    for (face, &from) in l.faces.iter().zip(&origin) {
        for _ in &face.vertices {
            let (point, got) = uvs.next().unwrap();
            assert_eq!(got, original_uvs(from, point), "face of {from}");
        }
    }
}

fn points_of(face: &Face) -> Vec<u32> {
    face.vertices.iter().map(|v| v.point_index).collect()
}

#[test]
fn triangulate_splits_each_quad_in_its_place() {
    let mut l = lod();
    assert_eq!(l.triangulate().unwrap(), 1);
    healthy(&l);
    let faces: Vec<Vec<u32>> = l.faces.iter().map(points_of).collect();
    assert_eq!(
        faces,
        [vec![0, 1, 4], vec![0, 1, 2], vec![0, 2, 3], vec![5, 6, 7]]
    );
    for half in &l.faces[1..3] {
        assert_eq!(half.flags, 8);
        assert_eq!(half.texture, "a\\t_co.paa");
        assert_eq!(half.material, "a\\m.rvmat");
        assert!(half.spare_vertex.is_none());
    }
    assert_eq!(l.selection("one").unwrap().unwrap().faces, [200, 0, 0, 0]);
    assert_eq!(l.selection("two").unwrap().unwrap().faces, [0, 1, 1, 0]);
    assert_eq!(l.proxies().len(), 1);
    assert_eq!(l.triangulate().unwrap(), 0);
}

#[test]
fn triangulate_without_a_quad_reads_no_tag() {
    let mut l = lod();
    l.faces.remove(1);
    l.taggs = vec![Tagg::new(1, "#New#", vec![1])];
    assert_eq!(l.triangulate().unwrap(), 0);
}

#[test]
fn make_double_sided_adds_a_twin_for_each_face() {
    let mut l = lod();
    // The negation of the first normal is (-0.0, -0.0, -1.0), which is equal to the second.
    l.face_normals = vec![(0.0, 0.0, 1.0), (0.0, 0.0, -1.0), (1.0, 0.0, 0.0)];
    assert_eq!(l.make_double_sided().unwrap(), 2);
    healthy(&l);
    assert_eq!(l.faces.len(), 5);
    assert_eq!(points_of(&l.faces[3]), [4, 1, 0]);
    assert_eq!(points_of(&l.faces[4]), [3, 2, 1, 0]);
    // The negated normal is in the list already, although -0.0 has other bits than 0.0.
    assert_eq!(l.face_normals.len(), 3);
    assert!(l.faces[3].vertices.iter().all(|v| v.normal_index == 1));
    for (twin, original) in [(3, 0), (4, 1)] {
        let (twin, original) = (&l.faces[twin], &l.faces[original]);
        assert_eq!(twin.flags, original.flags);
        assert_eq!(twin.texture, original.texture);
        assert_eq!(twin.material, original.material);
    }
    assert_eq!(
        l.selection("one").unwrap().unwrap().faces,
        [200, 0, 0, 200, 0]
    );
    assert_eq!(l.selection("two").unwrap().unwrap().faces, [0, 1, 0, 0, 1]);
}

#[test]
fn make_double_sided_adds_a_missing_normal_once() {
    let mut l = lod();
    l.face_normals = vec![(0.0, 0.0, 1.0), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)];
    l.make_double_sided().unwrap();
    healthy(&l);
    assert_eq!(l.face_normals.len(), 4);
    assert!(l.faces[3].vertices.iter().all(|v| v.normal_index == 3));
    assert!(l.faces[4].vertices.iter().all(|v| v.normal_index == 3));
}

/// The normal of each corner of the face, as (point index, normal), sorted by point index.
fn corner_normals(lod: &LOD, face: usize) -> Vec<(u32, (f32, f32, f32))> {
    let mut out: Vec<_> = lod.faces[face]
        .vertices
        .iter()
        .map(|v| (v.point_index, lod.face_normals[v.normal_index as usize]))
        .collect();
    out.sort_by_key(|&(point, _)| point);
    out
}

#[test]
fn each_corner_keeps_its_own_normal() {
    let mut start = lod();
    start.face_normals = vec![
        (0.0, 0.0, 1.0),
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.6, 0.8, 0.0),
        (0.0, 0.6, 0.8),
    ];
    for (normal, vertex) in (1..).zip(&mut start.faces[1].vertices) {
        vertex.normal_index = normal;
    }
    let quad = corner_normals(&start, 1);

    let mut l = start.clone();
    l.triangulate().unwrap();
    healthy(&l);
    for half in [1, 2] {
        let got = corner_normals(&l, half);
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|corner| quad.contains(corner)), "{got:?}");
    }

    let mut l = start;
    l.make_double_sided().unwrap();
    healthy(&l);
    assert_eq!(corner_normals(&l, 1), quad);
    let negated: Vec<_> = quad
        .iter()
        .map(|&(point, (x, y, z))| (point, (-x, -y, -z)))
        .collect();
    assert_eq!(corner_normals(&l, 4), negated);
}

#[test]
fn a_proxy_gets_no_twin() {
    let mut l = lod();
    l.make_double_sided().unwrap();
    assert_eq!(l.proxies().len(), 1);
    assert_eq!(
        l.selection("proxy:dz\\x.001").unwrap().unwrap().faces,
        [0, 0, 1, 0, 0]
    );
}

#[test]
fn make_double_sided_refuses_a_lod_that_is_not_visual() {
    let mut l = lod();
    l.resolution = GEOMETRY;
    let original = l.clone();
    let error = l.make_double_sided().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(l, original);
}

#[test]
fn make_double_sided_refuses_a_normal_index_out_of_range() {
    let mut l = lod();
    l.faces[1].vertices[0].normal_index = 3;
    let original = l.clone();
    let error = l.make_double_sided().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(l, original);
}

#[test]
fn a_failed_edit_changes_nothing() {
    let mut l = lod();
    // A UV set of the wrong size: an edit that changes the counts cannot keep it.
    l.taggs.push(Tagg::new(1, "#UVSet#", uv_set(2, 3)));
    let original = l.clone();
    for error in [
        l.triangulate().map(drop),
        l.make_double_sided().map(drop),
        l.set_memory_point("new", [0.0; 3]).map(drop),
    ] {
        let error = error.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("#UVSet#"), "{error}");
        assert!(error.to_string().contains("Resolution 1"), "{error}");
    }
    assert_eq!(l, original);
    // A move changes only positions.
    assert_eq!(l.set_memory_point("free", [0.0; 3]).unwrap(), 8);
}

#[test]
fn a_bad_tag_stops_only_edits_that_need_it() {
    let bad = |name: &str| {
        let mut l = lod();
        l.taggs.retain(|t| t.name != name);
        l.taggs.push(Tagg::new(1, name, vec![0; 5]));
        l
    };
    let mut l = bad("#Animation#");
    let original = l.clone();
    let error = l.set_memory_point("free", [0.0; 3]).unwrap_err();
    assert!(error.to_string().contains("#Animation#"), "{error}");
    assert_eq!(l, original);
    l.set_total_mass(1.0).unwrap();
    l.set_selection("new", &[0], &[], 1.0).unwrap();

    for name in ["#Mass#", "#SharpEdges#", "#Selected#", "two"] {
        let mut l = bad(name);
        let original = l.clone();
        let error = l.triangulate().unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
        assert_eq!(l, original);
    }
    // A bad selection or bad sharp edges may use the point, so it does not move.
    for name in ["#SharpEdges#", "two"] {
        let mut l = bad(name);
        let original = l.clone();
        let error = l.set_memory_point("free", [0.0; 3]).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
        assert_eq!(l, original);
    }
}

#[test]
fn an_unknown_tag_stops_only_edits_that_change_counts() {
    let mut l = lod();
    l.taggs.push(Tagg::new(1, "#New#", vec![1, 2, 3]));
    let original = l.clone();
    for error in [
        l.triangulate().map(drop),
        l.make_double_sided().map(drop),
        l.set_memory_point("new", [0.0; 3]).map(drop),
    ] {
        let error = error.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("#New#"), "{error}");
    }
    assert_eq!(l, original);
    l.set_memory_point("free", [0.0; 3]).unwrap();
    l.set_selection("new", &[0], &[], 1.0).unwrap();
    l.set_property("class", "house").unwrap();
    l.set_total_mass(1.0).unwrap();
    assert!(l.remove_selection("new"));
    assert!(l.remove_property("class"));
    assert!(l.remove_mass());
    healthy(&l);
    assert_eq!(tag(&l, "#New#").data, [1, 2, 3]);
}

#[test]
fn an_edit_keeps_the_bytes_of_other_tags() {
    let mut long = property("long", "");
    long.truncate(64);
    long.extend([b'v'; 64]);
    let mut garbage = property("g", "1");
    garbage[100] = 9;
    let kept = [
        Tagg::new(1, "#Property#", long),
        Tagg::new(1, "#Property#", garbage),
        Tagg::new(0, "one", vec![7, 7]),
        Tagg::new(0, "#Animation#", vec![1]),
    ];
    let mut l = lod();
    l.taggs.extend(kept.clone());
    let others = |l: &LOD| {
        l.taggs
            .iter()
            .filter(|t| kept.contains(t))
            .cloned()
            .collect::<Vec<_>>()
    };
    l.triangulate().unwrap();
    l.make_double_sided().unwrap();
    l.set_memory_point("new", [0.0; 3]).unwrap();
    l.set_memory_point("free", [1.0; 3]).unwrap();
    l.set_total_mass(1.0).unwrap();
    l.set_property("class", "house").unwrap();
    l.set_selection("one", &[0], &[], 1.0).unwrap();
    assert!(l.remove_selection("one"));
    assert_eq!(others(&l), kept);
    // A tag that the edit does not change keeps its bytes also if it decodes.
    let mut l = lod();
    l.triangulate().unwrap();
    for name in ["#SharpEdges#", "#Property#"] {
        assert_eq!(tag(&l, name), tag(&lod(), name));
    }
}

#[test]
fn duplicate_names_become_one() {
    let mut l = lod();
    l.taggs.push(Tagg::new(1, "one", weights(&[(4, 1)], &[])));
    l.taggs
        .push(Tagg::new(1, "#Property#", property("AUTOCENTER", "1")));
    l.taggs.push(Tagg::new(1, "#Mass#", floats(&[1.0; 9])));
    let at = names(&l).iter().position(|&n| n == "one").unwrap();
    l.set_selection("one", &[2], &[], 1.0).unwrap();
    l.set_property("autocenter", "0").unwrap();
    l.set_total_mass(9.0).unwrap();
    healthy(&l);
    let count = |name| names(&l).iter().filter(|&&n| n == name).count();
    assert_eq!(
        (count("one"), count("#Property#"), count("#Mass#")),
        (1, 1, 1)
    );
    assert_eq!(names(&l)[at], "one");

    let mut l = lod();
    l.taggs.push(Tagg::new(1, "free", weights(&[(0, 1)], &[])));
    l.set_memory_point("free", [0.0; 3]).unwrap();
    healthy(&l);
    assert_eq!(names(&l).iter().filter(|&&n| n == "free").count(), 1);
}

const PROXY: &str = "proxy:dz\\x.001";

type Frame = [[f32; 3]; 3];

const IDENTITY: Frame = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// Rotations: a quarter turn around y, and two turns around tilted axes.
const FRAMES: [Frame; 3] = [
    [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
    [[0.6, 0.8, 0.0], [-0.8, 0.6, 0.0], [0.0, 0.0, 1.0]],
    [[0.36, 0.48, -0.8], [-0.8, 0.6, 0.0], [0.48, 0.64, 0.6]],
];

#[track_caller]
fn close(got: [f32; 3], want: [f32; 3]) {
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4),
        "{got:?} {want:?}"
    );
}

#[track_caller]
fn close_frames(got: Frame, want: Frame) {
    for (got, want) in got.into_iter().zip(want) {
        close(got, want);
    }
}

#[test]
fn add_then_read_gives_the_placement() {
    let position = [1.0, -2.0, 3.0];
    for frame in FRAMES {
        for engine in [false, true] {
            let placement = if engine {
                ProxyPlacement::engine(position, frame)
            } else {
                ProxyPlacement::raw(position, frame)
            };
            let mut l = lod();
            let name = l.add_proxy("dz\\y", 7, &placement.with_size(0.5)).unwrap();
            assert_eq!(name, "proxy:dz\\y.007");
            healthy(&l);
            let proxy = l.proxy(&name).unwrap();
            assert_eq!((proxy.model.as_str(), proxy.index), ("dz\\y", Some(7)));
            close(proxy.position, position);
            assert!((proxy.size - 0.5).abs() < 1e-5);
            let got = if engine {
                proxy.engine_frame()
            } else {
                proxy.frame
            };
            close_frames(got, frame);
            assert!(!proxy.ambiguous);

            // One face of three new points, with its own normal and nothing else.
            assert_eq!((l.points.len(), l.faces.len()), (12, 4));
            let face = &l.faces[3];
            assert_eq!(points_of(face), [9, 10, 11]);
            assert!(face.texture.is_empty() && face.material.is_empty());
            assert!(face.vertices.iter().all(|v| v.normal_index == 3));
            assert_eq!(l.face_normals.len(), 4);
            let (x, y, z) = l.face_normals[3];
            close([x, y, z], proxy.frame[0]);
            let selection = l.selection(&name).unwrap().unwrap();
            assert_eq!(selection.points, [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1]);
            assert_eq!(selection.faces, [0, 0, 0, 1]);
            assert_eq!(l.selection("one").unwrap().unwrap().faces, [200, 0, 0, 0]);
            assert_eq!(l.masses().unwrap().unwrap()[9..], [0.0; 3]);
            assert_eq!(l.uv_sets().unwrap()[0].1[10..], [(0.0, 0.0); 3]);
            assert_eq!(frame_of(&l)[9], coords(&l, 9));
        }
    }
}

#[test]
fn a_placement_at_a_position_has_the_identity_as_engine_frame() {
    let mut l = LOD::new(1.0);
    let name = l
        .add_proxy("a", 1, &ProxyPlacement::at([0.0, 1.0, 0.0]))
        .unwrap();
    healthy(&l);
    let proxy = l.proxy(&name).unwrap();
    close_frames(proxy.engine_frame(), IDENTITY);
    assert!((proxy.size - 0.001).abs() < 1e-7);
    assert_eq!(
        ProxyPlacement::at([0.0; 3]),
        ProxyPlacement::engine([0.0; 3], IDENTITY)
    );
}

#[test]
fn add_matches_the_fixture_of_binarize() {
    let fixture = P3D::read(&mut Cursor::new(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/t22/model.p3d"
    )))
    .unwrap();
    let want = &fixture.lods[0];
    assert_eq!(want.proxies().len(), 3);
    for proxy in want.proxies() {
        let mut l = LOD::new(1.0);
        let placement = ProxyPlacement::raw(proxy.position, proxy.frame).with_size(proxy.size);
        let name = l.add_proxy(&proxy.model, 1, &placement).unwrap();
        assert_eq!(name, proxy.selection);
        // The corners of the fixture, in the order of its face.
        let selection = want.selection(&name).unwrap().unwrap();
        let face = selection.faces.iter().position(|&byte| byte != 0).unwrap();
        for (vertex, got) in want.faces[face].vertices.iter().zip(&l.points) {
            let (x, y, z) = coords(want, vertex.point_index);
            close([got.coords.0, got.coords.1, got.coords.2], [x, y, z]);
        }
    }
}

#[test]
fn add_proxy_refuses_bad_arguments() {
    let good = ProxyPlacement::at([0.0; 3]);
    let raw = |frame| ProxyPlacement::raw([0.0; 3], frame);
    let mut l = lod();
    let original = l.clone();
    let mut reflection = IDENTITY;
    reflection[0][0] = -1.0;
    let mut scaled = IDENTITY;
    scaled[1][1] = 1.001;
    let mut sheared = IDENTITY;
    sheared[0][1] = 0.001;
    let mut unknown = IDENTITY;
    unknown[2][2] = f32::NAN;
    let cases = [
        ("", 1, good),
        ("a\nb", 1, good),
        ("a\0b", 1, good),
        ("a.p3d", 1, good),
        ("a.P3D", 1, good),
        ("proxy:a", 1, good),
        ("PRoxy:a", 1, good),
        ("a", 0, good),
        ("dz\\x", 1, good),
        ("DZ\\X", 1, good),
        ("a", 1, raw(reflection)),
        ("a", 1, raw(scaled)),
        ("a", 1, raw(sheared)),
        ("a", 1, raw(unknown)),
        ("a", 1, ProxyPlacement::engine([0.0; 3], reflection)),
        ("a", 1, good.with_size(f32::NAN)),
        ("a", 1, good.with_size(f32::INFINITY)),
        ("a", 1, good.with_size(0.0)),
        ("a", 1, good.with_size(-1.0)),
        ("a", 1, ProxyPlacement::at([f32::NAN, 0.0, 0.0])),
        ("a", 1, ProxyPlacement::at([0.0, f32::INFINITY, 0.0])),
        // The f32 step at 1e6 is larger than the triangle.
        ("a", 1, ProxyPlacement::at([1.0e6; 3])),
        ("a", 1, ProxyPlacement::at([3.0e38; 3]).with_size(3.0e38)),
    ];
    for (model, index, placement) in cases {
        let error = l.add_proxy(model, index, &placement).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
        assert!(error.to_string().contains("Resolution 1"), "{error}");
        assert!(!error.to_string().contains('\n'), "{error}");
        assert_eq!(l, original, "{model} {index} {placement:?}");
    }
    // A frame with the rounding of a file is a rotation.
    let mut near = IDENTITY;
    near[0][0] = 1.000_01;
    l.add_proxy("a", 1, &raw(near)).unwrap();

    let mut l = lod();
    l.taggs.push(Tagg::new(1, "#New#", vec![1]));
    let original = l.clone();
    let error = l.add_proxy("a", 1, &good).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert_eq!(l, original);
}

#[test]
fn a_triangle_that_rounding_makes_ambiguous_is_refused() {
    // With this size, the f32 step at 10 gives two equal angles.
    let placement = ProxyPlacement::raw([10.0; 3], IDENTITY).with_size(6.0e-7);
    let mut l = lod();
    // The order of the corners decides between two equal angles.
    l.faces[2].vertices.reverse();
    let original = l.clone();
    for error in [
        l.add_proxy("a", 1, &placement).unwrap_err(),
        l.align_proxy(PROXY, &placement).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
        assert!(error.to_string().contains("f32"), "{error}");
    }
    assert_eq!(l, original);
}

#[test]
fn align_moves_the_triangle() {
    let placement = ProxyPlacement::raw([4.0, 5.0, 6.0], FRAMES[2]).with_size(0.25);
    let mut l = lod();
    // "#Selected#" does not use a point.
    l.taggs.retain(|t| t.name != "#Selected#");
    l.taggs
        .push(Tagg::new(1, "#Selected#", weights(&[(5, 1)], &[])));
    l.align_proxy(PROXY, &placement).unwrap();
    healthy(&l);
    let proxy = l.proxy(PROXY).unwrap();
    close(proxy.position, [4.0, 5.0, 6.0]);
    close_frames(proxy.frame, FRAMES[2]);
    assert!((proxy.size - 0.25).abs() < 1e-5);
    // Only this face used the normal, so the edit overwrites it.
    assert_eq!(l.face_normals.len(), 3);
    let (x, y, z) = l.face_normals[2];
    close([x, y, z], FRAMES[2][0]);
    assert!(l.faces[2].vertices.iter().all(|v| v.normal_index == 2));
    for point in 0..9 {
        if (5..8).contains(&point) {
            assert_eq!(frame_of(&l)[point], l.points[point].coords);
        } else {
            assert_eq!(l.points[point], lod().points[point]);
            assert_eq!(frame_of(&l)[point], frame_of(&lod())[point]);
        }
    }

    // The angles, not the order of the corners, tell which point is which.
    for order in [[6, 7, 5], [7, 6, 5], [5, 7, 6]] {
        let mut l = lod();
        for (vertex, point) in l.faces[2].vertices.iter_mut().zip(order) {
            vertex.point_index = point;
        }
        l.align_proxy(
            PROXY,
            &ProxyPlacement::raw([4.0, 5.0, 6.0], IDENTITY).with_size(0.25),
        )
        .unwrap();
        healthy(&l);
        assert_eq!(coords(&l, 5), (4.0, 5.0, 6.0), "{order:?}");
        assert_eq!(coords(&l, 6), (4.0, 5.25, 6.0), "{order:?}");
        assert_eq!(coords(&l, 7), (4.0, 5.0, 6.5), "{order:?}");
        assert_eq!(points_of(&l.faces[2]), order);
    }

    // Another face uses the normal, so the edit adds one.
    let mut l = lod();
    for vertex in &mut l.faces[2].vertices {
        vertex.normal_index = 0;
    }
    l.align_proxy(PROXY, &placement).unwrap();
    healthy(&l);
    assert_eq!(l.face_normals.len(), 4);
    assert_eq!(l.face_normals[..3], lod().face_normals);
    assert!(l.faces[2].vertices.iter().all(|v| v.normal_index == 3));
}

#[test]
fn remove_renumbers() {
    let mut l = lod();
    // A second proxy after the first one, and a sharp edge to a point after them.
    let second = l
        .add_proxy("b", 1, &ProxyPlacement::at([5.0, 0.0, 0.0]))
        .unwrap();
    l.taggs.retain(|t| t.name != "#SharpEdges#");
    l.taggs
        .push(Tagg::new(1, "#SharpEdges#", indices(&[0, 1, 8, 4, 9, 10])));
    let before = l.clone();
    l.remove_proxy(PROXY).unwrap();
    healthy(&l);
    assert_eq!((l.points.len(), l.faces.len()), (9, 3));
    let faces: Vec<Vec<u32>> = l.faces.iter().map(points_of).collect();
    assert_eq!(faces, [vec![0, 1, 4], vec![0, 1, 2, 3], vec![6, 7, 8]]);
    assert_eq!(l.sharp_edges().unwrap(), [[0, 1], [5, 4], [6, 7]]);
    assert_eq!(
        l.masses().unwrap().unwrap(),
        [1.0, 2.0, 3.0, 4.0, 5.0, 9.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(frame_of(&l)[5], frame_of(&before)[8]);
    assert_eq!(coords(&l, 5), coords(&before, 8));
    assert!(l.selection(PROXY).unwrap().is_none());
    assert_eq!(
        l.selection("free").unwrap().unwrap().points,
        [0, 0, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(l.proxy(&second).unwrap(), before.proxy(&second).unwrap());
    // The normals stay.
    assert_eq!(l.face_normals, before.face_normals);
    let mut kept = corner_uvs(&before);
    kept.drain(7..10);
    let uvs = |corners: Vec<(u32, Vec<(f32, f32)>)>| -> Vec<Vec<(f32, f32)>> {
        corners.into_iter().map(|(_, uvs)| uvs).collect()
    };
    assert_eq!(uvs(corner_uvs(&l)), uvs(kept));
}

#[test]
fn a_proxy_edit_refuses_shared_points_and_bad_selections() {
    let shared = [
        ("selection", {
            let mut l = lod();
            l.set_selection("door", &[5], &[], 1.0).unwrap();
            l
        }),
        ("face", {
            let mut l = lod();
            l.faces[0].vertices[0].point_index = 6;
            l
        }),
        ("sharp edge", {
            let mut l = lod();
            l.taggs.push(Tagg::new(1, "#SharpEdges#", indices(&[7, 0])));
            l
        }),
        ("second selection of the name", {
            let mut l = lod();
            l.taggs.push(Tagg::new(1, PROXY, weights(&[(5, 1)], &[])));
            l
        }),
        ("bad selection", {
            let mut l = lod();
            l.taggs.push(Tagg::new(1, "bad", vec![1]));
            l
        }),
    ];
    let placement = ProxyPlacement::at([0.0; 3]);
    for (what, start) in shared {
        let mut l = start.clone();
        for error in [
            l.align_proxy(PROXY, &placement).unwrap_err(),
            l.remove_proxy(PROXY).unwrap_err(),
        ] {
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{what}: {error}");
            assert!(error.to_string().contains("Resolution 1"), "{error}");
        }
        assert_eq!(l, start, "{what}");
    }

    let mut l = lod();
    let original = l.clone();
    for name in ["one", "proxy:none.001"] {
        let error = l.remove_proxy(name).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
        let error = l.align_proxy(name, &placement).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    }
    let error = l.align_proxy(PROXY, &placement.with_size(0.0)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert_eq!(l, original);
    l.faces[2].vertices.pop();
    let original = l.clone();
    let error = l.remove_proxy(PROXY).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert_eq!(l, original);
}

#[test]
fn a_shared_point_error_names_the_selection() {
    let mut l = lod();
    l.set_selection("do\nor", &[6], &[], 1.0).unwrap();
    let message = l.remove_proxy(PROXY).unwrap_err().to_string();
    assert!(message.contains("selection \"do\\nor\""), "{message}");
    assert!(message.contains("point 6"), "{message}");
    assert!(!message.contains('\n'), "{message}");
}

/// The old code needed minutes for a LOD of this size.
#[test]
fn remove_proxy_takes_linear_time() {
    let mut l = LOD::new(1.0);
    l.add_proxy("a", 1, &ProxyPlacement::at([0.0; 3])).unwrap();
    let count = 630_000u32;
    l.taggs.clear();
    for _ in 0..count {
        l.points.push(Point::new());
    }
    for first in (3..count + 3).step_by(3) {
        let mut face = Face::new();
        for point in first..first + 3 {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            face.vertices.push(vertex);
        }
        l.faces.push(face);
    }
    let edges: Vec<u32> = (3..count + 3).collect();
    l.taggs.push(Tagg::new(1, "#SharpEdges#", indices(&edges)));
    let mut data = vec![0; l.points.len() + l.faces.len()];
    data[..3].fill(1);
    data[l.points.len()] = 1;
    l.taggs.push(Tagg::new(1, "proxy:a.001", data));
    l.remove_proxy("proxy:a.001").unwrap();
    assert_eq!(l.points.len(), 630_000);
    assert_eq!(
        points_of(l.faces.last().unwrap()),
        [629_997, 629_998, 629_999]
    );
    assert_eq!(l.sharp_edges().unwrap().last(), Some(&[629_998, 629_999]));
}

const PROXY_A: &str = "proxy:dz\\a.001";
const PROXY_B: &str = "proxy:dz\\b.002";
/// A second selection with the triangle of [`PROXY_B`].
const PROXY_C: &str = "proxy:dz\\c.003";
/// A `proxy:` selection whose face is a quad, so it is not a proxy.
const PROXY_BAD: &str = "proxy:bad.004";

/// A LOD with two proxies between the other faces: a quad, a proxy, a triangle, a proxy and a
/// second quad. The triangle and the sharp edges use points of the first proxy and the selection
/// `door` uses one of them too. `#Selected#` uses a point of the second proxy, and a mass covers
/// all points.
fn proxies_between() -> LOD {
    const COORDS: [(f32, f32, f32); 11] = [
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
        // The first proxy. Point 4 is also in the triangle, point 5 in a sharp edge and point 6
        // in the selection `door`.
        (2.0, 0.0, 0.0),
        (2.0, 0.1, 0.0),
        (2.0, 0.0, 0.2),
        // The second proxy, which only `#Selected#` uses.
        (4.0, 0.0, 0.0),
        (4.0, 0.1, 0.0),
        (4.0, 0.0, 0.2),
        // A point that only the selection `free` uses.
        (5.0, 5.0, 5.0),
    ];
    let mut l = LOD::new(1.0);
    for coords in COORDS {
        let mut point = Point::new();
        point.coords = coords;
        l.points.push(point);
    }
    l.face_normals = vec![(0.0, 0.0, 1.0), (1.0, 0.0, 0.0), (0.0, 0.0, 1.0)];
    let faces: [(u32, &[u32]); 5] = [
        (0, &[0, 1, 2, 3]),
        (1, &[4, 5, 6]),
        (0, &[0, 1, 4]),
        (1, &[7, 8, 9]),
        (0, &[0, 1, 2, 3]),
    ];
    for (normal, points) in faces {
        let mut face = Face::new();
        for &point in points {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            vertex.normal_index = normal;
            face.vertices.push(vertex);
        }
        l.faces.push(face);
    }
    let animation: Vec<f32> = COORDS
        .iter()
        .flat_map(|&(x, y, z)| [x + 10.0, y, z])
        .collect();
    let mut frame = 0.5f32.to_le_bytes().to_vec();
    frame.extend(floats(&animation));
    let masses = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0];
    let tags: Vec<(&str, Vec<u8>)> = vec![
        ("#SharpEdges#", indices(&[5, 0, 10, 6])),
        ("#Property#", property("autocenter", "0")),
        ("#Mass#", floats(&masses)),
        ("#UVSet#", uv_set(0, 17)),
        ("#Animation#", frame),
        ("#Selected#", weights_of(11, 5, &[(7, 1)], &[])),
        ("door", weights_of(11, 5, &[(6, 1)], &[])),
        ("free", weights_of(11, 5, &[(10, 1)], &[])),
        (
            PROXY_A,
            weights_of(11, 5, &[(4, 1), (5, 1), (6, 1)], &[(1, 1)]),
        ),
        (
            PROXY_B,
            weights_of(11, 5, &[(7, 1), (8, 1), (9, 1)], &[(3, 1)]),
        ),
        (
            PROXY_C,
            weights_of(11, 5, &[(7, 1), (8, 1), (9, 1)], &[(3, 1)]),
        ),
        (
            PROXY_BAD,
            weights_of(11, 5, &[(0, 1), (1, 1), (2, 1), (3, 1)], &[(4, 1)]),
        ),
    ];
    l.taggs = tags
        .into_iter()
        .map(|(name, data)| Tagg::new(1, name, data))
        .collect();
    l
}

#[test]
fn without_proxies_removes_faces_points_and_selections() {
    let before = proxies_between();
    let l = before.without_proxies().unwrap();
    healthy(&l);

    // No well-formed proxy is left, and each selection that is not one stays.
    assert!(l.proxies().is_empty(), "{:?}", names(&l));
    let kept = names(&l);
    for name in [PROXY_BAD, "door", "free", "#Selected#", "#SharpEdges#"] {
        assert!(kept.contains(&name), "{name}: {kept:?}");
    }
    for name in [PROXY_A, PROXY_B, PROXY_C] {
        assert!(!kept.contains(&name), "{name}: {kept:?}");
    }

    // The faces that stay keep their order, and the face that two selections name goes once.
    let faces: Vec<Vec<u32>> = l.faces.iter().map(points_of).collect();
    assert_eq!(faces, [vec![0, 1, 2, 3], vec![0, 1, 4], vec![0, 1, 2, 3]]);

    // The points that stay keep their order. Point 4 of the first proxy stays because the
    // triangle uses it, point 5 because a sharp edge uses it and point 6 because `door` does.
    // Point 10 stays because `free` and a sharp edge use it.
    let stayed = [0, 1, 2, 3, 4, 5, 6, 10];
    assert_eq!(l.points.len(), stayed.len());
    for (at, &old) in stayed.iter().enumerate() {
        let new = u32::try_from(at).unwrap();
        assert_eq!(coords(&l, new), coords(&before, old), "point {new}");
    }

    assert_eq!(
        l.masses().unwrap().unwrap(),
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 11.0]
    );
    // The sharp edges follow their points. A mass alone does not keep a point.
    assert_eq!(l.sharp_edges().unwrap(), [[5, 0], [7, 6]]);
    let pairs = before.uv_sets().unwrap();
    let uvs: Vec<(f32, f32)> = [0, 1, 2, 3, 7, 8, 9, 13, 14, 15, 16]
        .iter()
        .map(|&corner| pairs[0].1[corner])
        .collect();
    assert_eq!(l.uv_sets().unwrap()[0].1, uvs);
    let frame = frame_of(&before);
    let animation: Vec<(f32, f32, f32)> = stayed
        .iter()
        .map(|&old| frame[usize::try_from(old).unwrap()])
        .collect();
    assert_eq!(frame_of(&l), animation);

    // The selections follow their points.
    let weights = |name: &str| l.selection(name).unwrap().unwrap();
    let points = |ones: &[usize]| {
        let mut bytes = vec![0; 8];
        for &at in ones {
            bytes[at] = 1;
        }
        bytes
    };
    assert_eq!(weights("door").points, points(&[6]));
    assert_eq!(weights("free").points, points(&[7]));
    assert_eq!(l.selected().unwrap().unwrap().points, points(&[]));
    // The malformed proxy keeps its points and its face.
    assert_eq!(weights(PROXY_BAD).points, points(&[0, 1, 2, 3]));
    assert_eq!(weights(PROXY_BAD).faces, [0, 0, 1]);

    // The normals stay.
    assert_eq!(l.face_normals, before.face_normals);
}

#[test]
fn without_proxies_keeps_a_point_that_was_in_no_proxy() {
    let mut l = LOD::new(1.0e15);
    // no face and no selection uses the first point
    let mut loose = Point::new();
    loose.coords = (1.0, 2.0, 3.0);
    l.points.push(loose);
    l.add_proxy("a", 1, &ProxyPlacement::at([0.0; 3])).unwrap();
    let copy = l.without_proxies().unwrap();
    healthy(&copy);
    assert_eq!(copy.points.len(), 1);
    assert_eq!(coords(&copy, 0), (1.0, 2.0, 3.0));
    assert_eq!(copy.faces.len(), 0);
}

#[test]
fn without_proxies_needs_a_tag_that_it_can_keep() {
    // Without a well-formed proxy the LOD does not change, also with a tag that no edit can keep.
    let mut l = lod();
    l.remove_selection(PROXY);
    l.taggs.push(Tagg::new(1, "#New#", vec![0]));
    assert_eq!(l.without_proxies().unwrap(), l);

    // With one, such a tag is an error.
    let mut l = proxies_between();
    l.taggs.push(Tagg::new(1, "#New#", vec![0]));
    let error = l.without_proxies().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert!(error.to_string().contains("#New#"), "{error}");
}

#[test]
fn without_proxies_takes_linear_time() {
    let mut l = LOD::new(1.0);
    let first = l.add_proxy("a", 1, &ProxyPlacement::at([0.0; 3])).unwrap();
    let second = l.add_proxy("b", 2, &ProxyPlacement::at([0.0; 3])).unwrap();
    let count = 630_000u32;
    l.taggs.clear();
    for _ in 0..count {
        l.points.push(Point::new());
    }
    for start in (6..count + 6).step_by(3) {
        let mut face = Face::new();
        for point in start..start + 3 {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            face.vertices.push(vertex);
        }
        l.faces.push(face);
    }
    let edges: Vec<u32> = (6..count + 6).collect();
    l.taggs.push(Tagg::new(1, "#SharpEdges#", indices(&edges)));
    for (name, points, face) in [(&first, 0..3, 0), (&second, 3..6, 1)] {
        let mut data = vec![0; l.points.len() + l.faces.len()];
        for point in points {
            data[point] = 1;
        }
        data[l.points.len() + face] = 1;
        l.taggs.push(Tagg::new(1, name, data));
    }
    let copy = l.without_proxies().unwrap();
    assert_eq!(copy.proxies().len(), 0);
    assert_eq!(copy.points.len(), 630_000);
    assert_eq!(copy.faces.len(), 210_000);
    assert_eq!(
        points_of(copy.faces.last().unwrap()),
        [629_997, 629_998, 629_999]
    );
    assert_eq!(
        copy.sharp_edges().unwrap().last(),
        Some(&[629_998, 629_999])
    );
}

/// A unit box as a component. Its faces and normals point into it, or out of it.
fn solid_box(resolution: f32, outward: bool) -> LOD {
    const QUADS: [([u32; 4], [f32; 3]); 6] = [
        ([2, 3, 1, 0], [1.0, 0.0, 0.0]),
        ([5, 7, 6, 4], [-1.0, 0.0, 0.0]),
        ([1, 5, 4, 0], [0.0, 1.0, 0.0]),
        ([6, 7, 3, 2], [0.0, -1.0, 0.0]),
        ([4, 6, 2, 0], [0.0, 0.0, 1.0]),
        ([3, 7, 5, 1], [0.0, 0.0, -1.0]),
    ];
    let mut lod = LOD::new(resolution);
    for index in 0..8u8 {
        let mut point = Point::new();
        point.coords = (
            f32::from(index >> 2 & 1),
            f32::from(index >> 1 & 1),
            f32::from(index & 1),
        );
        lod.points.push(point);
    }
    for (normal_index, (mut corners, [x, y, z])) in (0..).zip(QUADS) {
        let mut normal = (x, y, z);
        if outward {
            corners.reverse();
            normal = (-x, -y, -z);
        }
        lod.face_normals.push(normal);
        let mut face = Face::new();
        for point in corners {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            vertex.normal_index = normal_index;
            face.vertices.push(vertex);
        }
        lod.faces.push(face);
    }
    lod.set_selection(
        "Component01",
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[0, 1, 2, 3, 4, 5],
        1.0,
    )
    .unwrap();
    lod
}

/// A visual LOD and a Geometry LOD with a box.
fn boxes(outward: bool) -> P3D {
    let mut p3d = model(solid_box(1.0, outward));
    p3d.lods.push(solid_box(GEOMETRY, outward));
    p3d
}

/// The findings about the winding and the normals.
fn facing_findings(p3d: &P3D) -> Vec<&'static str> {
    p3d.check(&CheckOptions::new())
        .iter()
        .map(|finding| finding.code)
        .filter(|code| {
            code.starts_with("model-normals")
                || matches!(*code, "model-part-inside-out" | "model-edge-direction")
        })
        .collect()
}

#[test]
fn a_reflection_keeps_parts_facing_in() {
    let mirror = [[-2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]];
    let mut p3d = boxes(false);
    assert_eq!(facing_findings(&p3d), [""; 0]);
    p3d.transform(&mirror).unwrap();
    assert_eq!(facing_findings(&p3d), [""; 0]);
    for lod in &p3d.lods {
        healthy(lod);
        assert_eq!(coords(lod, 4), (-2.0, 0.0, 0.0));
        assert_eq!(points_of(&lod.faces[0]), [0, 1, 3, 2]);
        assert_eq!(lod.face_normals[0], (-1.0, 0.0, 0.0));
    }
}

#[test]
fn a_blender_box_is_healthy_after_the_conversion() {
    let mut p3d = boxes(true);
    assert!(facing_findings(&p3d).contains(&"model-part-inside-out"));
    let before = p3d.clone();
    p3d.convert_from_blender().unwrap();
    assert_eq!(facing_findings(&p3d), [""; 0]);
    for (lod, old) in p3d.lods.iter().zip(&before.lods) {
        healthy(lod);
        assert_eq!(lod.faces, old.faces);
        assert_eq!(coords(lod, 1), (0.0, 1.0, 0.0));
        assert_eq!(coords(lod, 2), (0.0, 0.0, 1.0));
        // The outward normal (0, -1, 0) of Blender points to +z in DayZ, into the box.
        assert_eq!(lod.face_normals[2], (0.0, 0.0, 1.0));
    }
}

#[test]
fn convert_maps_frames_and_keeps_the_length_of_normals() {
    let mut l = lod();
    l.face_normals[0] = (1.0, 2.0, 3.0);
    let mut p3d = model(l);
    p3d.convert_from_blender().unwrap();
    let l = &p3d.lods[0];
    healthy(l);
    assert_eq!(l.face_normals[0], (-1.0, -3.0, -2.0));
    assert_eq!(coords(l, 4), (0.5, 1.0, 0.5));
    assert_eq!(frame_of(l)[4], (10.5, 1.0, 0.5));
    assert_eq!(l.faces, lod().faces);
}

#[test]
fn transform_maps_points_frames_and_normals() {
    // A quarter turn around z and the scale 2, with column vectors.
    let turn = [[0.0, -2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
    let mut l = lod();
    l.face_normals = vec![(3.0, 0.0, 0.0), (0.0, 0.0, 0.0), (0.0, 0.6, 0.8)];
    let mut p3d = model(l);
    p3d.transform(&turn).unwrap();
    let l = &p3d.lods[0];
    healthy(l);
    assert_eq!(coords(l, 4), (-1.0, 1.0, 2.0));
    assert_eq!(frame_of(l)[1], (0.0, 22.0, 0.0));
    assert_eq!(
        l.face_normals,
        [(0.0, 1.0, 0.0), (0.0, 0.0, 0.0), (-0.6, 0.0, 0.8)]
    );
    assert_eq!(l.faces, lod().faces);
    assert_eq!(l.masses().unwrap(), lod().masses().unwrap());
}

#[test]
fn every_corner_keeps_its_uv_in_a_reflection() {
    let mut p3d = model(lod());
    p3d.transform(&[[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]])
        .unwrap();
    let l = &p3d.lods[0];
    healthy(l);
    let mut uvs = corner_uvs(l).into_iter();
    for (face, points) in FACES.iter().enumerate() {
        let reversed: Vec<u32> = points.iter().rev().copied().collect();
        assert_eq!(points_of(&l.faces[face]), reversed);
        for _ in *points {
            let (point, got) = uvs.next().unwrap();
            assert_eq!(got, original_uvs(face, point), "face {face}");
        }
    }
    assert_eq!(l.selection("one").unwrap().unwrap().faces, [200, 0, 0]);
    assert_eq!(l.proxies().len(), 1);
}

#[test]
fn transform_rejects_shear_nan_and_zero() {
    let diagonal = |a: f64, b: f64, c: f64| [[a, 0.0, 0.0], [0.0, b, 0.0], [0.0, 0.0, c]];
    let mut shear = diagonal(1.0, 1.0, 1.0);
    shear[0][1] = 0.001;
    let cases = [
        shear,
        diagonal(1.0, 1.0, 1.001),
        diagonal(1.0, 1.0, 0.0),
        diagonal(0.0, 0.0, 0.0),
        diagonal(f64::NAN, 1.0, 1.0),
        diagonal(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        // A finite point gets a result that is not finite in f32.
        diagonal(1.0e39, 1.0e39, 1.0e39),
        diagonal(1.0e300, 1.0e300, 1.0e300),
    ];
    let mut p3d = model(lod());
    for matrix in cases {
        let error = p3d.transform(&matrix).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{matrix:?}: {error}");
        assert_eq!(p3d, model(lod()), "{matrix:?}");
    }
    // A point that is not finite already is not an error.
    p3d.lods[0].points[0].coords.0 = f32::INFINITY;
    p3d.transform(&diagonal(2.0, 2.0, 2.0)).unwrap();
}

#[test]
fn a_reflection_with_a_bad_uv_set_fails_and_changes_nothing() {
    let mut bad = lod();
    bad.taggs.push(Tagg::new(1, "#UVSet#", uv_set(2, 3)));
    let mirror = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut p3d = model(lod());
    p3d.lods.push(bad);
    let original = p3d.clone();
    let error = p3d.transform(&mirror).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert!(error.to_string().contains("#UVSet#"), "{error}");
    assert_eq!(p3d, original);
    // A rotation keeps the order of the corners, so it does not read the UV sets.
    p3d.transform(&[[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]])
        .unwrap();

    let mut p3d = original;
    p3d.lods[1]
        .taggs
        .push(Tagg::new(1, "#Animation#", vec![0; 5]));
    let original = p3d.clone();
    for error in [
        p3d.transform(&[[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]]),
        p3d.convert_from_blender(),
    ] {
        let error = error.unwrap_err();
        assert!(error.to_string().contains("#Animation#"), "{error}");
    }
    assert_eq!(p3d, original);
}

/// 180 degrees around y: `(x, y, z)` becomes `(-x, y, -z)`.
const TURN_Y: [[f64; 3]; 3] = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]];

/// 180 degrees around x: `(x, y, z)` becomes `(x, -y, -z)`.
const TURN_X: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];

/// The box model with an animation frame, a mass, a UV set and a property in each LOD, so that a
/// movement can show what it leaves as it was.
fn moving_boxes() -> P3D {
    let mut p3d = boxes(false);
    for lod in &mut p3d.lods {
        let coords: Vec<f32> = lod
            .points
            .iter()
            .flat_map(|point| <[f32; 3]>::from(point.coords))
            .collect();
        let mut frame = 0.5f32.to_le_bytes().to_vec();
        frame.extend(floats(&coords));
        let masses = vec![1.0f32; lod.points.len()];
        let corners = lod
            .faces
            .iter()
            .map(|face| face.vertices.len())
            .sum::<usize>();
        let corners = u16::try_from(corners).unwrap();
        lod.taggs.push(Tagg::new(1, "#Animation#", frame));
        lod.taggs.push(Tagg::new(1, "#Mass#", floats(&masses)));
        lod.taggs.push(Tagg::new(1, "#UVSet#", uv_set(0, corners)));
        lod.taggs
            .push(Tagg::new(1, "#Property#", property("autocenter", "0")));
    }
    p3d
}

#[test]
fn a_movement_moves_points_frames_and_turns_normals() {
    let mut p3d = moving_boxes();
    let before = p3d.clone();
    for lod in &mut p3d.lods {
        // the normal (0.5, 0, 0) has the length 0.5
        lod.face_normals[0] = (0.5, 0.0, 0.0);
    }
    let movement = Movement::new(TURN_Y, [1.0, 2.0, 3.0]);
    assert_eq!(p3d.apply_movement(&movement).unwrap(), 16);
    for (lod, old) in p3d.lods.iter().zip(&before.lods) {
        healthy(lod);
        for (index, point) in lod.points.iter().enumerate() {
            let (x, y, z) = old.points[index].coords;
            assert_eq!(point.coords, (1.0 - x, 2.0 + y, 3.0 - z), "point {index}");
        }
        for (position, old) in frame_of(lod).into_iter().zip(frame_of(old)) {
            let (x, y, z) = old;
            assert_eq!(position, (1.0 - x, 2.0 + y, 3.0 - z));
        }
        // a turned normal keeps the length that it had
        assert_eq!(
            lod.face_normals,
            [
                (-0.5, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                (0.0, -1.0, 0.0),
                (0.0, 0.0, -1.0),
                (0.0, 0.0, 1.0)
            ]
        );
        assert_eq!(lod.masses().unwrap(), old.masses().unwrap());
        assert_eq!(lod.properties(), old.properties());
        assert_eq!(tag(lod, "#UVSet#").data, tag(old, "#UVSet#").data);
        assert_eq!(lod.faces, old.faces);
    }
    assert_eq!(facing_findings(&p3d), [""; 0]);
}

#[test]
fn a_movement_leaves_a_zero_normal_and_does_not_panic_on_one_that_is_not_finite() {
    let mut p3d = moving_boxes();
    for lod in &mut p3d.lods {
        lod.face_normals[1] = (0.0, 0.0, 0.0);
        lod.face_normals[2] = (f32::INFINITY, 0.0, 0.0);
    }
    p3d.apply_movement(&Movement::new(TURN_Y, [0.0; 3]))
        .unwrap();
    for lod in &p3d.lods {
        assert_eq!(lod.face_normals[1], (0.0, 0.0, 0.0));
    }
}

#[test]
fn a_scale_keeps_the_length_of_normals() {
    let mut p3d = moving_boxes();
    let before = p3d.lods[0].face_normals.clone();
    let scale = [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]];
    p3d.apply_movement(&Movement::new(scale, [0.0; 3])).unwrap();
    let lod = &p3d.lods[0];
    healthy(lod);
    // Only move or scale: no normal changes, not even its last bit.
    assert_eq!(lod.face_normals, before);
    assert_eq!(coords(lod, 4), (2.0, 0.0, 0.0));
    assert_eq!(frame_of(lod)[4], (2.0, 0.0, 0.0));
}

#[test]
fn a_movement_of_one_lod_leaves_the_others() {
    let mut p3d = moving_boxes();
    let before = p3d.clone();
    let mut movement = Movement::new(TURN_Y, [1.0, 2.0, 3.0]);
    // an index that occurs two times counts one time
    movement.lods = Some(vec![1, 1]);
    assert_eq!(p3d.apply_movement(&movement).unwrap(), 8);
    assert_eq!(p3d.lods[0], before.lods[0]);
    assert_ne!(p3d.lods[1], before.lods[1]);
}

#[test]
fn a_selection_in_some_lods_only_is_fine() {
    let mut p3d = moving_boxes();
    // only the Geometry LOD has the selection
    p3d.lods[0].remove_selection("Component01");
    let before = p3d.clone();
    let mut movement = Movement::new(TURN_Y, [1.0, 2.0, 3.0]);
    movement.selection = Some("Component01".to_string());
    assert_eq!(p3d.apply_movement(&movement).unwrap(), 8);
    assert_eq!(p3d.lods[0], before.lods[0]);
    assert_ne!(p3d.lods[1], before.lods[1]);
}

#[test]
fn a_movement_of_a_selection() {
    let mut p3d = model(lod());
    let start = lod();
    let mut movement = Movement::new(TURN_X, [0.0; 3]);
    // the points 1, 2 and 3
    movement.selection = Some("two".to_string());
    assert_eq!(p3d.apply_movement(&movement).unwrap(), 3);
    let l = &p3d.lods[0];
    healthy(l);
    for (point, wanted) in [
        (0, (0.0, 0.0, 0.0)),
        (1, (1.0, 0.0, 0.0)),
        (2, (1.0, -1.0, 0.0)),
        (3, (0.0, -1.0, 0.0)),
        (4, (0.5, 0.5, 1.0)),
        (8, (3.0, 3.0, 3.0)),
    ] {
        assert_eq!(coords(l, point), wanted, "point {point}");
    }
    // the frame positions of the points of the selection move, the others stay
    let frames = frame_of(l);
    assert_eq!(frames[2], (11.0, -1.0, 0.0));
    assert_eq!(frames[3], (10.0, -1.0, 0.0));
    assert_eq!(frames[4], (10.5, 0.5, 1.0));
    assert_eq!(frames[8], (13.0, 3.0, 3.0));
    // the normal that another corner shares stays, and the corners of the selection get a new one
    assert_eq!(l.face_normals[0], (0.0, 0.0, 1.0));
    assert_eq!(l.face_normals.len(), start.face_normals.len() + 1);
    assert_eq!(l.face_normals[3], (0.0, 0.0, -1.0));
    let indices = |face: usize| -> Vec<u32> {
        l.faces[face]
            .vertices
            .iter()
            .map(|v| v.normal_index)
            .collect()
    };
    assert_eq!(indices(0), [0, 3, 0]);
    assert_eq!(indices(1), [0, 3, 3, 3]);
    assert_eq!(indices(2), [2, 2, 2]);
    // the faces, the masses, the UVs and the properties stay
    for (face, old) in l.faces.iter().zip(&start.faces) {
        assert_eq!(points_of(face), points_of(old));
    }
    assert_eq!(l.masses().unwrap(), start.masses().unwrap());
    assert_eq!(l.properties(), start.properties());
    assert_eq!(corner_uvs(l), corner_uvs(&start));
}

#[test]
fn a_weighted_movement_goes_a_part_of_the_way() {
    // The selection "one" has the point 1 with the weight byte 128, that is 1 - 127 / 255.
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut movement = Movement::new(identity, [1.0, 0.0, 0.0]);
    movement.selection = Some("one".to_string());
    movement.weighted = true;
    let mut p3d = model(lod());
    p3d.apply_movement(&movement).unwrap();
    let l = &p3d.lods[0];
    healthy(l);
    let grown = f64::from(coords(l, 1).0) - 1.0;
    assert!((grown - 128.0 / 255.0).abs() <= 1e-6, "{grown}");
    // the point 0 has the weight 1
    assert_eq!(coords(l, 0), (1.0, 0.0, 0.0));
    // a point that is in no selection stays
    assert_eq!(coords(l, 2), (1.0, 1.0, 0.0));

    // without weighted, the point goes all the way
    let mut p3d = model(lod());
    movement.weighted = false;
    p3d.apply_movement(&movement).unwrap();
    assert_eq!(coords(&p3d.lods[0], 1), (2.0, 0.0, 0.0));
}

#[test]
fn a_weighted_turn_blends_the_normal_with_the_turned_normal() {
    // 45 degrees around x and then around y, times a scale: no value of this matrix is 1
    let cos = std::f64::consts::FRAC_1_SQRT_2;
    let turn = [[cos, 0.5, 0.5], [0.0, cos, -cos], [-cos, 0.5, 0.5]];
    let mut movement = Movement::new(turn.map(|row| row.map(|value| value * 3.0)), [0.0; 3]);
    movement.selection = Some("one".to_string());
    movement.weighted = true;
    let mut p3d = model(lod());
    p3d.apply_movement(&movement).unwrap();
    let l = &p3d.lods[0];
    // the point 1 has the weight 128 / 255, and its normal was (0, 0, 1)
    let corner = l.faces[0]
        .vertices
        .iter()
        .find(|vertex| vertex.point_index == 1)
        .unwrap();
    let normal = l.face_normals[usize::try_from(corner.normal_index).unwrap()];
    let share = 128.0 / 255.0;
    // the turn takes (0, 0, 1) to (0.5, -cos, 0.5)
    let wanted = [share * 0.5, -share * cos, 1.0 - share * 0.5];
    let size = wanted.iter().map(|value| value * value).sum::<f64>().sqrt();
    for (value, wanted) in <[f32; 3]>::from(normal).into_iter().zip(wanted) {
        assert!(
            (f64::from(value) - wanted / size).abs() <= 1e-6,
            "{normal:?}"
        );
    }
}

#[test]
fn a_reflection_keeps_the_faces_on_their_side() {
    let mirror = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut p3d = moving_boxes();
    let mut wanted = p3d.clone();
    // the normals have the length 1, so both methods give the same model
    wanted.transform(&mirror).unwrap();
    p3d.apply_movement(&Movement::new(mirror, [0.0; 3]))
        .unwrap();
    assert_eq!(p3d, wanted);
    assert_eq!(facing_findings(&p3d), [""; 0]);

    // only the LOD of the movement gets the other order of the corners
    let mut one = moving_boxes();
    let mut movement = Movement::new(mirror, [0.0; 3]);
    movement.lods = Some(vec![0]);
    one.apply_movement(&movement).unwrap();
    assert_eq!(one.lods[0], wanted.lods[0]);
    assert_eq!(one.lods[1], moving_boxes().lods[1]);
}

#[test]
fn a_weighted_turn_of_a_proxy_is_refused() {
    // all three points of the proxy have the weight byte 128, so a part of the way gives edges
    // of other lengths
    let half = || {
        let mut l = lod();
        let data = weights(&[(5, 128), (6, 128), (7, 128)], &[]);
        l.taggs.push(Tagg::new(1, "half", data));
        model(l)
    };
    let mut movement = Movement::new(TURN_Y, [0.0; 3]);
    movement.selection = Some("half".to_string());
    movement.weighted = true;
    let mut p3d = half();
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("proxy:dz\\x.001"), "{error}");
    assert_eq!(p3d, half());

    // a move and a scale keep the shape of the triangle
    let scale = [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]];
    movement.matrix = scale;
    movement.offset = [1.0, 0.0, 0.0];
    let before = p3d.lods[0].proxy("proxy:dz\\x.001").unwrap();
    p3d.apply_movement(&movement).unwrap();
    let after = p3d.lods[0].proxy("proxy:dz\\x.001").unwrap();
    for (new, old) in after
        .frame
        .iter()
        .flatten()
        .zip(before.frame.iter().flatten())
    {
        assert!((new - old).abs() <= 1e-5, "{after:?}");
    }
    // without weighted, the turn goes all the way
    movement.matrix = TURN_Y;
    movement.weighted = false;
    p3d.apply_movement(&movement).unwrap();
}

#[test]
fn a_movement_that_rounds_a_proxy_triangle_is_refused() {
    let mut l = lod();
    l.add_proxy("small", 1, &ProxyPlacement::at([0.0; 3]))
        .unwrap();
    let mut p3d = model(l);
    let start = p3d.clone();
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    // at 32768 m a step of f32 is larger than the triangle
    let error = p3d
        .apply_movement(&Movement::new(identity, [32768.0; 3]))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("proxy:small.001"), "{error}");
    assert_eq!(p3d, start);
    // a place where the triangle keeps its shape
    p3d.apply_movement(&Movement::new(identity, [100.0; 3]))
        .unwrap();
    let proxy = p3d.lods[0].proxy("proxy:small.001").unwrap();
    assert_eq!(proxy.position, [100.0; 3]);

    // a triangle that is flat before the movement stays as it is and is no error
    let mut l = lod();
    for point in 5..8 {
        l.points[point].coords = (1.0, 1.0, 1.0);
    }
    model(l)
        .apply_movement(&Movement::new(identity, [32768.0; 3]))
        .unwrap();
}

#[test]
fn a_movement_refuses() {
    let scale_two = [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]];
    let mirror = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    // a selection that no LOD has
    let mut p3d = model(lod());
    let start = p3d.clone();
    let mut movement = Movement::new(TURN_Y, [0.0; 3]);
    movement.selection = Some("none".to_string());
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("none"), "{error}");
    assert_eq!(p3d, start);

    // a LOD that is not there
    let mut movement = Movement::new(TURN_Y, [0.0; 3]);
    movement.lods = Some(vec![9]);
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains('9'), "{error}");
    assert_eq!(p3d, start);

    // a value that is not finite
    let mut nan = TURN_Y;
    nan[0][0] = f64::NAN;
    let mut outside = Movement::new(TURN_Y, [1.0, 2.0, 3.0]);
    outside.offset[1] = f64::INFINITY;
    for movement in [Movement::new(nan, [0.0; 3]), outside] {
        let error = p3d.apply_movement(&movement).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
        assert_eq!(p3d, start);
    }

    // a result that does not fit in f32
    let huge = [[1.0e39, 0.0, 0.0], [0.0, 1.0e39, 0.0], [0.0, 0.0, 1.0e39]];
    let error = p3d
        .apply_movement(&Movement::new(huge, [0.0; 3]))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("f32"), "{error}");
    assert_eq!(p3d, start);

    // a reflection with a selection
    let mut movement = Movement::new(mirror, [0.0; 3]);
    movement.selection = Some("two".to_string());
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert_eq!(p3d, start);

    // a selection with only a part of a proxy triangle
    let mut l = lod();
    l.set_selection("half", &[5, 6], &[], 1.0).unwrap();
    let mut p3d = model(l);
    let start = p3d.clone();
    let mut movement = Movement::new(TURN_Y, [0.0; 3]);
    movement.selection = Some("half".to_string());
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("proxy:dz\\x.001"), "{error}");
    assert_eq!(p3d, start);

    // with weighted, a proxy triangle whose points have different weights
    let mut l = lod();
    l.taggs.push(Tagg::new(
        1,
        "half",
        weights(&[(5, 1), (6, 128), (7, 1)], &[]),
    ));
    let mut p3d = model(l);
    let start = p3d.clone();
    let mut movement = Movement::new(TURN_Y, [0.0; 3]);
    movement.selection = Some("half".to_string());
    movement.weighted = true;
    let error = p3d.apply_movement(&movement).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("proxy:dz"), "{error}");
    assert_eq!(p3d, start);

    // the same triangle with one weight does move
    let mut l = lod();
    l.set_selection("half", &[5, 6, 7], &[], 1.0).unwrap();
    let mut p3d = model(l);
    p3d.apply_movement(&movement).unwrap();
    assert_eq!(coords(&p3d.lods[0], 5), (-2.0, 0.0, 0.0));

    // an #Animation# that does not decode
    let mut bad = lod();
    bad.taggs.retain(|tagg| tagg.name != "#Animation#");
    bad.taggs.push(Tagg::new(1, "#Animation#", vec![0; 5]));
    let mut p3d = model(bad);
    let start = p3d.clone();
    let error = p3d
        .apply_movement(&Movement::new(scale_two, [0.0; 3]))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert!(error.to_string().contains("#Animation#"), "{error}");
    assert_eq!(p3d, start);
}

const VIEW_GEOMETRY: f32 = 6.0e15;
const FIRE_GEOMETRY: f32 = 7.0e15;

/// The codes of the findings of the model.
fn finding_codes(p3d: &P3D) -> Vec<&'static str> {
    p3d.check(&CheckOptions::new())
        .iter()
        .map(|finding| finding.code)
        .collect()
}

#[test]
fn a_new_box_has_no_finding() {
    for resolution in [GEOMETRY, VIEW_GEOMETRY, FIRE_GEOMETRY] {
        let mut l = LOD::new(resolution);
        let first = l.add_box([1.0, 2.0, 3.0], [-1.0, 0.0, 0.0], "m.rvmat");
        assert_eq!(first.unwrap(), "Component01");
        // the second box touches the face of the first one at x = 1
        let second = l.add_box([1.0, 0.0, 0.0], [3.0, 2.0, 3.0], "m.rvmat");
        assert_eq!(second.unwrap(), "Component02", "{resolution}");
        assert_eq!(l.points.len(), 16);
        assert_eq!(l.faces.len(), 12);
        assert!(l.faces.iter().all(|face| {
            face.vertices.len() == 4 && face.material == "m.rvmat" && face.texture.is_empty()
        }));
        assert_eq!(l.face_normals.len(), 12);
        healthy(&l);
        for code in finding_codes(&model(l)) {
            assert!(
                matches!(code, "model-no-lod" | "model-no-autocenter"),
                "{resolution}: {code}"
            );
        }
    }
}

/// The cross product and the dot product of positions.
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn the_normals_of_a_new_box_point_in() {
    let mut l = LOD::new(GEOMETRY);
    l.add_box([-1.0, 0.0, 2.0], [1.0, 3.0, 0.0], "").unwrap();
    let at = |vertex: &Vertex| {
        let point = &l.points[vertex.point_index as usize];
        <[f32; 3]>::from(point.coords).map(f64::from)
    };
    // the middle of the box
    let middle = [0.0, 1.5, 1.0];
    for (index, face) in l.faces.iter().enumerate() {
        let normal: [f64; 3] =
            <[f32; 3]>::from(l.face_normals[face.vertices[0].normal_index as usize]).map(f64::from);
        let same = <[f32; 3]>::from(l.face_normals[face.vertices[1].normal_index as usize]);
        assert_eq!(normal, same.map(f64::from));
        let (v0, v1, v2) = (
            at(&face.vertices[0]),
            at(&face.vertices[1]),
            at(&face.vertices[2]),
        );
        let turn = cross(
            [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]],
            [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]],
        );
        assert!(dot(normal, turn) > 0.0, "face {index}: {normal:?} {turn:?}");
        let inward = [middle[0] - v0[0], middle[1] - v0[1], middle[2] - v0[2]];
        assert!(dot(normal, inward) > 0.0, "face {index} to the middle");
    }
}

#[test]
fn a_new_box_takes_the_next_free_number() {
    let mut l = LOD::new(GEOMETRY);
    l.add_box([0.0; 3], [1.0; 3], "").unwrap();
    let size = l.points.len() + l.faces.len();
    for (active, name) in [
        (1, "component1"),
        (1, "COMPONENT03"),
        // an inactive selection does not take a number
        (0, "Component02"),
        // a name without digits is no component
        (1, "Componentx"),
    ] {
        l.taggs.push(Tagg::new(active, name, vec![0; size]));
    }
    assert_eq!(
        l.add_box([2.0; 3], [3.0; 3], "").unwrap(),
        "Component02",
        "{}",
        names(&l).join(" ")
    );
    assert_eq!(l.add_box([4.0; 3], [5.0; 3], "").unwrap(), "Component04");
    healthy(&l);
}

#[test]
fn a_new_box_keeps_the_masses() {
    let mut l = LOD::new(GEOMETRY);
    for coords in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        let mut point = Point::new();
        point.coords = coords.into();
        l.points.push(point);
    }
    l.taggs.push(Tagg::new(1, "#Mass#", floats(&[1.0, 2.0])));
    l.add_box([0.0; 3], [2.0; 3], "").unwrap();
    let masses = l.masses().unwrap().unwrap();
    assert_eq!(masses.len(), 10);
    assert_eq!(masses[..2], [1.0, 2.0]);
    assert!(masses[2..].iter().all(|&mass| mass == 0.0));
    healthy(&l);

    // without the tag the edit makes none
    let mut l = LOD::new(GEOMETRY);
    l.add_box([0.0; 3], [2.0; 3], "").unwrap();
    assert_eq!(l.masses().unwrap(), None);
}

#[test]
fn add_box_refuses() {
    // a visual LOD
    let mut visual = LOD::new(1.0);
    let error = visual.add_box([0.0; 3], [1.0; 3], "").unwrap_err();
    assert!(error.to_string().contains("Geometry"), "{error}");
    assert_eq!(visual.points.len(), 0);

    let mut l = LOD::new(GEOMETRY);
    let cases = [
        ([f32::NAN, 0.0, 0.0], [1.0; 3], "finite"),
        ([0.0, 0.0, 0.0], [1.0, f32::INFINITY, 1.0], "finite"),
        ([0.0; 3], [1.0, 0.0, 1.0], "1 mm"),
        ([0.0; 3], [1.0, 0.0005, 1.0], "1 mm"),
        // above 1 mm, but below 1/1000 of the longest side
        ([0.0; 3], [10.0, 0.002, 1.0], "1/1000"),
        // 1 mm at 1000 m: f32 rounds the side to 0.0009765625 m, below 1 mm
        ([1000.0; 3], [1000.001, 1000.001, 1000.001], "1 mm"),
        // 3 mm at 1000 m: the rounding of the file makes this box flat
        ([1000.0; 3], [1000.003, 1000.003, 1000.003], "flat"),
    ];
    for (a, b, wanted) in cases {
        let error = l.add_box(a, b, "").unwrap_err();
        assert_eq!(
            error.kind(),
            ErrorKind::InvalidInput,
            "{a:?} {b:?}: {error}"
        );
        assert!(error.to_string().contains(wanted), "{a:?} {b:?}: {error}");
        assert_eq!(l.points.len(), 0);
        assert_eq!(l.faces.len(), 0);
        assert_eq!(l.taggs.len(), 0);
    }
    // a tag that the edit cannot keep
    l.taggs.push(Tagg::new(1, "#New#", vec![0]));
    let error = l.add_box([0.0; 3], [1.0; 3], "").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert_eq!(l.points.len(), 0);
    // a material that the file cannot hold
    let mut l = LOD::new(GEOMETRY);
    let error = l.add_box([0.0; 3], [1.0; 3], "m\0.rvmat").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert_eq!(l.points.len(), 0);
}

#[test]
fn the_face_box_leaves_out_the_proxies_and_the_points_without_a_face() {
    let l = lod();
    let (min, max) = l.face_box().unwrap();
    // the proxy at the point 5 to 7 and the lone point 8 do not count
    assert_eq!(min, [0.0, 0.0, 0.0]);
    assert_eq!(max, [1.0, 1.0, 1.0]);
    assert_eq!(LOD::new(1.0).face_box(), None);
}

/// The findings of the model, as the texts that they print.
fn finding_texts(p3d: &P3D) -> Vec<String> {
    p3d.check(&CheckOptions::new())
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The corners of each face of the LOD, in the order of the faces.
fn face_corners(lod: &LOD) -> Vec<Vec<u32>> {
    lod.faces.iter().map(points_of).collect()
}

/// The material of the face with this index, or an empty text without that face.
fn face_material(lod: &LOD, index: usize) -> String {
    lod.faces
        .get(index)
        .map(|face| face.material.clone())
        .unwrap_or_default()
}

#[test]
fn a_copy_keeps_the_points_the_faces_the_normals_and_the_tags() {
    let mut model = collision_lods::house_model();
    let source = model.lods[1].clone();
    let index = model
        .copy_lod(
            LodKind::Geometry,
            LodKind::ViewGeometry,
            collision_lods::COPY_MATERIAL,
        )
        .unwrap();
    assert_eq!((index, model.lods.len()), (2, 3));
    // the source keeps its bytes
    assert_eq!(model.lods[1], source);
    let copied = &model.lods[2];
    assert_eq!(copied.resolution, collision_lods::VIEW_GEOMETRY);
    assert_eq!(copied.kind(), Some(LodKind::ViewGeometry));
    assert_eq!(copied.points, source.points);
    assert_eq!(copied.face_normals, source.face_normals);
    assert_eq!(face_corners(copied), face_corners(&source));
    // the tags that follow the points and the faces keep their bytes
    for name in [
        "#SharpEdges#",
        "#UVSet#",
        "#Animation#",
        "#Selected#",
        "lid",
        "Component01",
        collision_lods::PROXY,
    ] {
        assert_eq!(tag(copied, name).data, tag(&source, name).data, "{name}");
    }
    // the mass and the property `class` do not go, and `autocenter` does
    assert!(!copied.taggs.iter().any(|tagg| tagg.name == "#Mass#"));
    assert_eq!(
        copied.properties(),
        [("autocenter".to_string(), "0".to_string())]
    );
    // the material goes to the face that had none, and only there
    assert_eq!(face_material(copied, 0), collision_lods::MATERIAL);
    assert_eq!(face_material(copied, 3), collision_lods::COPY_MATERIAL);
    // the triangle of the proxy keeps its empty material
    assert_eq!(face_material(copied, 6), "");
    assert_eq!(face_material(&source, 6), "", "the copy changed the source");
}

#[test]
fn a_copy_goes_to_the_end_without_the_target_lod() {
    for (target, resolution) in [
        (LodKind::ViewGeometry, collision_lods::VIEW_GEOMETRY),
        (LodKind::FireGeometry, collision_lods::FIRE_GEOMETRY),
    ] {
        let mut model = collision_lods::house_model();
        let index = model
            .copy_lod(LodKind::Geometry, target, collision_lods::COPY_MATERIAL)
            .unwrap();
        assert_eq!((index, model.lods.len()), (2, 3), "{target:?}");
        assert_eq!(model.lods[2].resolution, resolution, "{target:?}");
        assert_eq!(model.lods[2].points.len(), collision_lods::POINTS);
        assert_eq!(model.lods[2].faces.len(), collision_lods::FACES);
    }
}

#[test]
fn a_copy_replaces_an_empty_target_lod_in_place() {
    let mut model = collision_lods::house_model();
    let mut empty = LOD::new(collision_lods::FIRE_GEOMETRY);
    // a number within 1/10000 of 7e15 is a Fire Geometry LOD, and the copy keeps its number
    empty.resolution = 7.000_1e15;
    model.lods.push(empty);
    let index = model
        .copy_lod(
            LodKind::Geometry,
            LodKind::FireGeometry,
            collision_lods::COPY_MATERIAL,
        )
        .unwrap();
    assert_eq!((index, model.lods.len()), (2, 3));
    assert_eq!(model.lods[2].resolution, 7.000_1e15);
    assert_eq!(model.lods[2].points.len(), collision_lods::POINTS);
    assert_eq!(model.lods[2].faces.len(), collision_lods::FACES);
}

#[test]
fn a_copy_keeps_the_material_of_the_faces_that_have_one() {
    let mut model = collision_lods::house_model();
    let mut source = collision_lods::house_lod(collision_lods::GEOMETRY);
    // each face of the box has a material; the triangle of the proxy has none
    for face in source.faces.iter_mut().take(6) {
        face.material = collision_lods::MATERIAL.to_string();
    }
    model.lods[1] = source;
    // the model has no face without a material, so a copy without one is no new finding
    let index = model
        .copy_lod(LodKind::Geometry, LodKind::FireGeometry, "")
        .unwrap();
    let copied = &model.lods[index];
    assert_eq!(face_material(copied, 3), collision_lods::MATERIAL);
    // the triangle of the proxy has no material, and the copy gives it none
    assert_eq!(face_material(copied, 6), "");
    assert_eq!(copied.faces.len(), collision_lods::FACES);
}

#[test]
fn a_copy_refuses_bad_arguments() {
    let mut model = collision_lods::house_model();
    let start = model.clone();
    for (source, target, material, wanted) in [
        (
            LodKind::Visual,
            LodKind::ViewGeometry,
            "",
            "only a collision LOD",
        ),
        (
            LodKind::Geometry,
            LodKind::Memory,
            "",
            "only a collision LOD",
        ),
        (LodKind::Geometry, LodKind::Geometry, "", "must differ"),
        (
            LodKind::FireGeometry,
            LodKind::ViewGeometry,
            "",
            "has no Fire Geometry LOD",
        ),
        (LodKind::Geometry, LodKind::ViewGeometry, "m\0.rvmat", "NUL"),
    ] {
        let error = model.copy_lod(source, target, material).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{wanted}: {error}");
        assert!(error.to_string().contains(wanted), "{wanted}: {error}");
        assert_eq!(model, start, "{wanted}");
    }
    // a target LOD that already has faces
    model
        .lods
        .push(collision_lods::house_lod(collision_lods::FIRE_GEOMETRY));
    let start = model.clone();
    let error = model
        .copy_lod(
            LodKind::Geometry,
            LodKind::FireGeometry,
            collision_lods::COPY_MATERIAL,
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
    assert!(error.to_string().contains("cannot take a copy"), "{error}");
    assert_eq!(model, start);
}

#[test]
fn a_copy_without_a_material_leaves_the_empty_materials_empty() {
    let mut model = collision_lods::house_model();
    let index = model
        .copy_lod(LodKind::Geometry, LodKind::FireGeometry, "")
        .unwrap();
    let copied = &model.lods[index];
    // the face 3 had no material, and the copy gives it none
    assert_eq!(face_material(copied, 3), "");
    assert_eq!(face_material(copied, 0), collision_lods::MATERIAL);
    // the copy is no refused edit: the check reports the face, and the caller decides
    let findings = finding_texts(&model);
    assert!(
        findings
            .iter()
            .any(|finding| finding.contains("model-no-surface-material")),
        "{findings:?}"
    );
}

#[test]
fn a_copy_has_no_finding_that_the_copy_caused() {
    let mut model = collision_lods::house_model();
    let mut before = finding_texts(&model);
    // the two copies of the example of the issue
    for target in [LodKind::ViewGeometry, LodKind::FireGeometry] {
        model
            .copy_lod(LodKind::Geometry, target, collision_lods::COPY_MATERIAL)
            .unwrap();
    }
    for text in finding_texts(&model) {
        let at = before
            .iter()
            .position(|finding| *finding == text)
            .unwrap_or_else(|| panic!("the copy caused a new finding: {text}"));
        before.remove(at);
    }
}
