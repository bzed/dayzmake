//! The check of MLOD models.

#![expect(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "the helpers of the tests work on their own data"
)]

use dayzmake_core::p3d::check::{CheckOptions, Finding, Severity, codes};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};

const GEOMETRY: f32 = 1.0e13;
const NONE: [&str; 0] = [];

/// A LOD with 3 points, 1 normal and 1 triangle.
fn triangle(resolution: f32) -> LOD {
    let mut lod = LOD::new(resolution);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    lod.faces.push(face);
    lod
}

fn model(lods: Vec<LOD>) -> P3D {
    let mut p3d = P3D::new(0x101);
    p3d.lods = lods;
    p3d
}

fn check(lod: LOD) -> Vec<Finding> {
    model(vec![lod]).check(&CheckOptions::new())
}

fn found(lod: LOD) -> Vec<&'static str> {
    check(lod).iter().map(|f| f.code).collect()
}

/// The only finding of the LOD.
fn one(lod: LOD) -> Finding {
    let mut findings = check(lod);
    assert_eq!(findings.len(), 1, "{findings:?}");
    findings.remove(0)
}

fn property(name: &[u8], value: &[u8]) -> Tagg {
    let mut data = name.to_vec();
    data.resize(64, 0);
    data.extend_from_slice(value);
    data.resize(128, 0);
    Tagg::new(1, "#Property#", data)
}

fn mass(values: &[f32]) -> Tagg {
    Tagg::new(
        1,
        "#Mass#",
        values.iter().flat_map(|v| v.to_le_bytes()).collect(),
    )
}

/// A Geometry LOD without faces that has the property `autocenter`.
fn geometry() -> LOD {
    let mut lod = LOD::new(GEOMETRY);
    lod.taggs.push(property(b"autocenter", b"0"));
    lod
}

#[test]
fn an_empty_model_and_an_empty_lod_have_no_finding() {
    assert_eq!(model(Vec::new()).check(&CheckOptions::new()), Vec::new());
    assert_eq!(check(LOD::new(1.0)), Vec::new());
    assert_eq!(check(geometry()), Vec::new());
    assert_eq!(check(triangle(1.0)), Vec::new());
}

#[test]
fn an_out_of_range_index_stops_the_other_checks_of_that_lod_only() {
    let mut bad = triangle(2.0e13);
    bad.faces[0].vertices[1].point_index = 9;
    bad.faces[0].texture = "P:\\x".into();
    let mut other = triangle(1.0);
    other.faces[0].texture = "P:\\x".into();
    let findings = model(vec![bad, other]).check(&CheckOptions::new());
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert_eq!(findings[0].code, "model-inconsistent");
    assert_eq!(findings[0].severity, Severity::Error);
    assert_eq!(findings[0].lod, Some(0));
    assert_eq!(
        findings[0].message,
        "face 0 vertex 1 has point index 9 but there are 3 points"
    );
    assert_eq!(findings[1].code, "model-absolute-path");
    assert_eq!(findings[1].lod, Some(1));
}

#[test]
fn a_selection_of_the_wrong_size_is_inconsistent() {
    let mut lod = triangle(1.0);
    lod.taggs.push(Tagg::new(1, "door", vec![0; 3]));
    assert_eq!(found(lod), ["model-inconsistent"]);
    let mut lod = triangle(1.0);
    lod.taggs.push(Tagg::new(1, "door", vec![0; 4]));
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_uv_set_of_the_wrong_size_warns() {
    let mut lod = triangle(1.0);
    lod.taggs.push(Tagg::new(1, "#UVSet#", vec![0; 4 + 3 * 8]));
    assert_eq!(found(lod), NONE);
    let mut lod = triangle(1.0);
    lod.taggs.push(Tagg::new(1, "#UVSet#", vec![0; 4 + 4 * 8]));
    let finding = one(lod);
    assert_eq!(finding.code, "model-bad-tag");
    assert_eq!(finding.severity, Severity::Warning);
    assert!(finding.message.starts_with("tag \"#UVSet#\" has 36 bytes"));
}

#[test]
fn each_bad_tag_gives_a_finding() {
    let mut lod = triangle(1.0);
    for name in [
        "#Property#",
        "#SharpEdges#",
        "#Animation#",
        "#Selected#",
        "#Lock#",
        "#Hide#",
    ] {
        lod.taggs.push(Tagg::new(1, name, vec![0; 3]));
    }
    lod.taggs.push(Tagg::new(1, "#Unknown#", vec![0; 3]));
    lod.taggs.push(Tagg::new(0, "#UVSet#", vec![0; 3]));
    assert_eq!(found(lod), ["model-bad-tag"; 6]);
}

#[test]
fn a_number_without_a_kind_warns() {
    for resolution in [2.0e13, -1.0, f32::NAN, 2.0e4] {
        let finding = one(LOD::new(resolution));
        assert_eq!(finding.code, "model-unknown-lod", "{resolution}");
        assert_eq!(finding.severity, Severity::Warning);
    }
}

#[test]
fn the_views_of_gunner_pilot_and_cargo_are_known() {
    for resolution in [1.0e3, 1.1e3, 1.2e3, 1.0e4, 7.0e15] {
        assert_eq!(found(LOD::new(resolution)), NONE, "{resolution}");
    }
}

#[test]
fn mass_outside_geometry_is_an_error() {
    for values in [[1.0; 3], [0.0; 3]] {
        let mut lod = triangle(1.0);
        lod.taggs.push(mass(&values));
        let finding = one(lod);
        assert_eq!(finding.code, "model-mass-outside-geometry");
        assert_eq!(finding.severity, Severity::Error);
    }
    let mut lod = geometry();
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.taggs.push(mass(&[1.0; 3]));
    assert_eq!(found(lod), NONE);
}

#[test]
fn an_inactive_mass_tag_is_ignored() {
    let mut lod = triangle(1.0);
    let mut tagg = mass(&[1.0; 3]);
    tagg.active = 0;
    lod.taggs.push(tagg);
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_property_value_of_63_and_64_bytes_warns_and_62_does_not() {
    for (length, warns) in [(62, false), (63, true), (64, true)] {
        let long = vec![b'a'; length];
        for tagg in [property(b"class", &long), property(&long, b"1")] {
            let mut lod = LOD::new(1.0);
            lod.taggs.push(tagg);
            let codes = found(lod);
            assert_eq!(codes.len(), usize::from(warns), "{length}: {codes:?}");
            assert!(codes.iter().all(|&c| c == "model-long-property"));
        }
    }
}

#[test]
fn each_long_property_gives_a_finding_and_bytes_count() {
    let mut lod = LOD::new(1.0);
    // 32 characters of 2 bytes each.
    lod.taggs.push(property(b"a", "ä".repeat(32).as_bytes()));
    // 21 bytes that are not UTF-8 decode to 63 bytes.
    lod.taggs.push(property(b"b", &[0xff; 21]));
    lod.taggs.push(property(b"c", &[b'x'; 63]));
    assert_eq!(found(lod), ["model-long-property"; 2]);
}

#[test]
fn more_normals_than_the_budget_warn() {
    let mut options = CheckOptions::new();
    assert_eq!(options.normals_budget, 32768);
    assert_eq!(CheckOptions::default().normals_budget, 32768);
    options.normals_budget = 1;
    let mut lod = triangle(1.0);
    assert_eq!(model(vec![triangle(1.0)]).check(&options), []);
    lod.face_normals.push((0.0, 0.0, 0.0));
    let findings = model(vec![lod]).check(&options);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "model-normals-budget");
    assert_eq!(findings[0].severity, Severity::Warning);
}

#[test]
fn a_drive_letter_path_warns() {
    for path in ["P:\\x", "p:/x", "C:\\x"] {
        for material in [false, true] {
            let mut lod = triangle(1.0);
            let face = &mut lod.faces[0];
            if material {
                face.material = path.into();
            } else {
                face.texture = path.into();
            }
            let finding = one(lod);
            assert_eq!(finding.code, "model-absolute-path", "{path}");
            assert_eq!(finding.severity, Severity::Warning);
            assert!(finding.message.contains(path), "{}", finding.message);
        }
    }
    for path in ["dz\\x", "#(argb,8,8,3)color(1,1,1,1,CO)", "", ":x", "ä:\\x"] {
        let mut lod = triangle(1.0);
        lod.faces[0].texture = path.into();
        assert_eq!(found(lod), NONE, "{path}");
    }
}

#[test]
fn many_faces_with_an_absolute_path_give_one_finding() {
    let mut lod = triangle(1.0);
    for _ in 0..300_000 {
        let mut face = Face::new();
        face.vertices = (0..3).map(|_| Vertex::new()).collect();
        face.texture = "P:\\a".into();
        lod.faces.push(face);
    }
    let finding = one(lod);
    assert_eq!(
        finding.message,
        "300000 faces have a path with a drive letter; the first is face 1: \"P:\\a\""
    );
}

#[test]
fn geometry_without_autocenter_is_a_note() {
    let finding = one(LOD::new(GEOMETRY));
    assert_eq!(finding.code, "model-no-autocenter");
    assert_eq!(finding.severity, Severity::Note);
    let mut lod = LOD::new(GEOMETRY);
    lod.taggs.push(property(b"AutoCenter", b"0"));
    assert_eq!(found(lod), NONE);
    assert_eq!(found(LOD::new(6.0e15)), NONE);
}

#[test]
fn the_rules_run_in_the_order_of_the_table() {
    let mut lod = triangle(2.0e13);
    lod.faces[0].texture = "P:\\x".into();
    lod.taggs.push(property(b"a", &[b'x'; 63]));
    lod.taggs.push(mass(&[1.0; 3]));
    lod.taggs.push(Tagg::new(1, "#UVSet#", vec![0; 3]));
    let options = {
        let mut options = CheckOptions::new();
        options.normals_budget = 0;
        options
    };
    let findings = model(vec![lod]).check(&options);
    let codes: Vec<_> = findings.iter().map(|f| f.code).collect();
    assert_eq!(
        codes,
        [
            "model-bad-tag",
            "model-unknown-lod",
            "model-mass-outside-geometry",
            "model-long-property",
            "model-normals-budget",
            "model-absolute-path",
        ]
    );
}

#[test]
fn the_display_names_lod_and_code() {
    let findings = model(vec![LOD::new(1.0), LOD::new(GEOMETRY)]).check(&CheckOptions::new());
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].lod_name.as_deref(), Some("Geometry"));
    assert_eq!(
        findings[0].to_string(),
        "note: LOD 1 (Geometry): the LOD has no property \"autocenter\" [model-no-autocenter]"
    );
    assert_eq!(Severity::Error.to_string(), "error");
    assert_eq!(Severity::Warning.to_string(), "warning");
    assert!(Severity::Error < Severity::Warning && Severity::Warning < Severity::Note);
    let finding = Finding::new(Severity::Error, "model-inconsistent", "a\u{1b}b");
    assert_eq!(finding.to_string(), "error: a\\u{1b}b [model-inconsistent]");
}

#[test]
fn text_from_the_file_is_safe_to_print() {
    let mut lod = triangle(1.0);
    lod.faces[0].texture = "P:\\\u{1b}[31m".into();
    lod.taggs.push(property(b"a\n", &[b'x'; 63]));
    let findings = check(lod);
    assert_eq!(findings.len(), 2);
    for finding in findings {
        assert!(!finding.message.contains(char::is_control), "{finding:?}");
    }
}

#[test]
fn the_codes_are_sorted() {
    assert_eq!(
        codes(),
        [
            "model-absolute-path",
            "model-bad-tag",
            "model-component-name",
            "model-degenerate-face",
            "model-face-without-component",
            "model-inconsistent",
            "model-long-property",
            "model-mass-outside-geometry",
            "model-no-autocenter",
            "model-no-component",
            "model-normals-budget",
            "model-open-edges",
            "model-part-inside-out",
            "model-part-without-component",
            "model-unknown-lod",
        ]
    );
}

const VIEW_GEOMETRY: f32 = 6.0e15;
const FIRE_GEOMETRY: f32 = 7.0e15;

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

fn point(coords: [f32; 3]) -> Point {
    let mut point = Point::new();
    point.coords = coords.into();
    point
}

/// Adds a face on the points with these indices.
fn add_face(lod: &mut LOD, corners: &[usize]) {
    let mut face = Face::new();
    face.vertices = corners
        .iter()
        .map(|&index| {
            let mut vertex = Vertex::new();
            vertex.point_index = u32::try_from(index).unwrap();
            vertex
        })
        .collect();
    lod.faces.push(face);
}

/// Adds a box of 8 points and 6 quads that point in.
fn add_box(lod: &mut LOD, min: [f32; 3], max: [f32; 3]) {
    let first = lod.points.len();
    for corner in 0..8 {
        lod.points.push(point(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })));
    }
    for side in SIDES {
        add_face(lod, &side.map(|corner| first + corner));
    }
}

/// A copy of the parts of the LOD that these tests use.
fn copy(lod: &LOD) -> LOD {
    let mut copy = LOD::new(lod.resolution);
    copy.points = lod.points.iter().map(|p| point(p.coords.into())).collect();
    copy.face_normals.clone_from(&lod.face_normals);
    for face in &lod.faces {
        let corners: Vec<usize> = face
            .vertices
            .iter()
            .map(|v| v.point_index as usize)
            .collect();
        add_face(&mut copy, &corners);
    }
    copy.taggs.clone_from(&lod.taggs);
    copy
}

/// Turns the faces from `from` around.
fn turn(lod: &mut LOD, from: usize) {
    for face in &mut lod.faces[from..] {
        face.vertices.reverse();
    }
}

/// A LOD with this number, the property `autocenter` and one normal.
fn solid(resolution: f32) -> LOD {
    let mut lod = LOD::new(resolution);
    lod.face_normals.push((0.0, 0.0, 0.0));
    lod.taggs.push(property(b"autocenter", b"0"));
    lod
}

/// Adds a selection. Call it after the last point and face.
fn select(lod: &mut LOD, name: &str, points: &[usize], faces: &[usize]) {
    let mut data = vec![0; lod.points.len() + lod.faces.len()];
    for &index in points {
        data[index] = 1;
    }
    for &index in faces {
        data[lod.points.len() + index] = 1;
    }
    lod.taggs.push(Tagg::new(1, name, data));
}

/// Adds a selection with all points and faces.
fn select_all(lod: &mut LOD, name: &str) {
    let points: Vec<usize> = (0..lod.points.len()).collect();
    let faces: Vec<usize> = (0..lod.faces.len()).collect();
    select(lod, name, &points, &faces);
}

/// A LOD with one box of 1 m.
fn boxed(resolution: f32) -> LOD {
    let mut lod = solid(resolution);
    add_box(&mut lod, [0.0; 3], [1.0; 3]);
    lod
}

fn component_box() -> LOD {
    let mut lod = boxed(GEOMETRY);
    select_all(&mut lod, "Component01");
    lod
}

#[test]
fn a_healthy_box_has_no_finding() {
    for resolution in [GEOMETRY, VIEW_GEOMETRY, FIRE_GEOMETRY] {
        let mut lod = boxed(resolution);
        select_all(&mut lod, "Component01");
        assert_eq!(found(lod), NONE, "{resolution}");
    }
    assert_eq!(found(boxed(1.0)), NONE);
}

#[test]
fn a_box_without_component_is_an_error_in_each_collision_lod() {
    let lods = vec![
        boxed(GEOMETRY),
        boxed(VIEW_GEOMETRY),
        boxed(FIRE_GEOMETRY),
        boxed(1.0),
        boxed(3.0e15),
    ];
    let findings = model(lods).check(&CheckOptions::new());
    assert_eq!(findings.len(), 3, "{findings:?}");
    for (index, finding) in findings.iter().enumerate() {
        assert_eq!(finding.code, "model-no-component");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.lod, Some(index));
        assert_eq!(
            finding.message,
            "6 faces and no selection \"Component01\", \"Component02\" and so on"
        );
    }
}

#[test]
fn an_inactive_component_does_not_count() {
    let mut lod = component_box();
    lod.taggs.last_mut().unwrap().active = 0;
    assert_eq!(found(lod), ["model-no-component"]);
}

#[test]
fn component01_in_lower_case_is_a_component() {
    for name in ["component01", "COMPONENT7"] {
        let mut lod = boxed(GEOMETRY);
        select_all(&mut lod, name);
        assert_eq!(found(lod), NONE, "{name}");
    }
}

#[test]
fn component_with_underscore_warns() {
    for name in ["Component_01", "component", "Component01a"] {
        let mut lod = boxed(GEOMETRY);
        select_all(&mut lod, name);
        let finding = one(lod);
        assert_eq!(finding.code, "model-component-name", "{name}");
        assert_eq!(finding.severity, Severity::Warning);
        assert!(finding.message.contains(name), "{}", finding.message);
    }
    let mut lod = component_box();
    select_all(&mut lod, "component_extra");
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_second_box_outside_the_components_is_an_error() {
    let mut lod = boxed(GEOMETRY);
    add_box(&mut lod, [3.0; 3], [4.0; 3]);
    let points: Vec<usize> = (0..8).collect();
    select(&mut lod, "Component01", &points, &[0, 1, 2, 3, 4, 5]);
    // The faces and points of that part give no second finding.
    let finding = one(lod);
    assert_eq!(finding.code, "model-part-without-component");
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.message,
        "1 closed part is in no component; the first has face 6"
    );
}

#[test]
fn one_uncovered_face_of_a_covered_box_warns() {
    let mut lod = boxed(GEOMETRY);
    let points: Vec<usize> = (0..8).collect();
    select(&mut lod, "Component01", &points, &[0, 1, 2, 4, 5]);
    let finding = one(lod);
    assert_eq!(finding.code, "model-face-without-component");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 face is not fully in a component; the first is face 3"
    );
}

#[test]
fn a_face_whose_points_are_uncovered_warns() {
    let mut lod = boxed(GEOMETRY);
    let points: Vec<usize> = (1..8).collect();
    select(&mut lod, "Component01", &points, &[0, 1, 2, 3, 4, 5]);
    let finding = one(lod);
    assert_eq!(finding.code, "model-face-without-component");
    assert_eq!(
        finding.message,
        "3 faces are not fully in a component; the first is face 0"
    );
}

#[test]
fn two_components_cover_together() {
    let mut lod = boxed(GEOMETRY);
    select(&mut lod, "Component01", &[0, 1, 2, 3], &[0, 1, 2]);
    select(&mut lod, "Component02", &[4, 5, 6, 7], &[3, 4, 5]);
    assert_eq!(found(lod), NONE);
}

#[test]
fn an_inside_out_box_is_an_error_and_one_of_two_is_a_warning() {
    let mut lod = component_box();
    turn(&mut lod, 0);
    let finding = one(lod);
    assert_eq!(finding.code, "model-part-inside-out");
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.message,
        "1 of 1 closed part is inside out; the first has face 0"
    );

    let mut lod = boxed(GEOMETRY);
    add_box(&mut lod, [3.0; 3], [4.0; 3]);
    turn(&mut lod, 6);
    select_all(&mut lod, "Component01");
    let finding = one(lod);
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 of 2 closed parts is inside out; the first has face 6"
    );
}

#[test]
fn an_inside_out_visual_lod_is_a_warning_and_one_part_a_note() {
    let mut lod = boxed(1.0);
    turn(&mut lod, 0);
    let finding = one(lod);
    assert_eq!(finding.code, "model-part-inside-out");
    assert_eq!(finding.severity, Severity::Warning);

    let mut lod = boxed(1.0);
    add_box(&mut lod, [3.0; 3], [4.0; 3]);
    turn(&mut lod, 6);
    let finding = one(lod);
    assert_eq!(finding.severity, Severity::Note);

    // Other kinds of LOD are not solids.
    for resolution in [1.0e3, 3.0e15] {
        let mut lod = boxed(resolution);
        turn(&mut lod, 0);
        assert_eq!(found(lod), NONE, "{resolution}");
    }
}

#[test]
fn a_small_box_far_from_the_origin_has_a_volume() {
    let mut lod = solid(GEOMETRY);
    add_box(&mut lod, [1000.0; 3], [1000.5; 3]);
    select_all(&mut lod, "Component01");
    turn(&mut lod, 0);
    assert_eq!(found(lod), ["model-part-inside-out"]);
}

#[test]
fn two_boxes_that_share_an_edge_are_closed() {
    let mut lod = boxed(GEOMETRY);
    add_box(&mut lod, [1.0, 1.0, 0.0], [2.0, 2.0, 1.0]);
    select_all(&mut lod, "Component01");
    assert_eq!(found(copy(&lod)), NONE);
    // The part is closed, so the sign of its volume counts.
    turn(&mut lod, 0);
    assert_eq!(found(lod), ["model-part-inside-out"]);
}

#[test]
fn a_box_without_component_has_one_finding() {
    assert_eq!(found(boxed(GEOMETRY)), ["model-no-component"]);
}

#[test]
fn a_box_with_split_corners_is_closed() {
    let mut lod = component_box();
    lod.taggs.pop();
    // Each face gets its own points; one of them has -0.0 for 0.0.
    let old: Vec<[f32; 3]> = lod.points.iter().map(|p| p.coords.into()).collect();
    lod.points.clear();
    for face in &mut lod.faces {
        for vertex in &mut face.vertices {
            let mut coords = old[vertex.point_index as usize];
            if lod.points.is_empty() {
                coords = coords.map(|v| if v == 0.0 { -0.0 } else { v });
            }
            vertex.point_index = u32::try_from(lod.points.len()).unwrap();
            lod.points.push(point(coords));
        }
    }
    select_all(&mut lod, "Component01");
    assert_eq!(found(copy(&lod)), NONE);
    turn(&mut lod, 0);
    assert_eq!(found(lod), ["model-part-inside-out"]);
}

#[test]
fn a_box_with_a_missing_face_has_open_edges() {
    let mut lod = boxed(GEOMETRY);
    lod.faces.pop();
    select_all(&mut lod, "Component01");
    let finding = one(lod);
    assert_eq!(finding.code, "model-open-edges");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "4 edges have an odd number of faces; the first is at face 0"
    );
}

#[test]
fn a_flat_double_sheet_is_not_a_closed_part() {
    let mut lod = solid(GEOMETRY);
    lod.points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .map(point)
        .into();
    add_face(&mut lod, &[0, 1, 2]);
    add_face(&mut lod, &[2, 1, 0]);
    select(&mut lod, "Component01", &[], &[]);
    // Neither inside out nor a part without component.
    assert_eq!(found(lod), ["model-face-without-component"]);
}

/// Adds a proxy: three new points, a triangle and its selection. Call it before other selections.
fn add_proxy(lod: &mut LOD, name: &str) {
    let first = lod.points.len();
    for coords in [[5.0, 0.0, 0.0], [5.0, 2.0, 0.0], [5.0, 0.0, 1.0]] {
        lod.points.push(point(coords));
    }
    add_face(lod, &[first, first + 1, first + 2]);
    select(
        lod,
        name,
        &[first, first + 1, first + 2],
        &[lod.faces.len() - 1],
    );
}

#[test]
fn a_proxy_triangle_in_geometry_does_not_count() {
    let mut lod = boxed(GEOMETRY);
    add_proxy(&mut lod, "PROXY:dz\\a.001");
    let points: Vec<usize> = (0..8).collect();
    select(&mut lod, "Component01", &points, &[0, 1, 2, 3, 4, 5]);
    assert_eq!(found(lod), NONE);

    // A LOD with proxies only has no faces.
    let mut lod = solid(GEOMETRY);
    add_proxy(&mut lod, "proxy:dz\\a.001");
    assert_eq!(found(lod), NONE);

    // A box below a proxy name is collision geometry.
    let mut lod = boxed(GEOMETRY);
    select_all(&mut lod, "proxy:dz\\a.001");
    assert_eq!(found(lod), ["model-no-component"]);
}

#[test]
fn a_face_without_area_warns() {
    let mut lod = component_box();
    lod.taggs.pop();
    add_face(&mut lod, &[0, 1, 1]);
    select_all(&mut lod, "Component01");
    let finding = check(lod)
        .into_iter()
        .find(|f| f.code == "model-degenerate-face")
        .unwrap();
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(finding.message, "1 face has no area; the first is face 6");
}

#[test]
fn a_quad_with_three_corners_in_line_is_not_degenerate() {
    let mut lod = solid(GEOMETRY);
    lod.points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    ]
    .map(point)
    .into();
    add_face(&mut lod, &[0, 1, 2, 3]);
    select_all(&mut lod, "Component01");
    assert_eq!(found(lod), ["model-open-edges"]);
}

#[test]
fn nan_coordinates_do_not_panic() {
    for bad in [f32::NAN, f32::INFINITY, f32::MAX] {
        for resolution in [GEOMETRY, 1.0] {
            let mut lod = boxed(resolution);
            turn(&mut lod, 0);
            lod.points[0].coords = (bad, -bad, bad);
            select_all(&mut lod, "Component01");
            let codes = found(lod);
            if !bad.is_finite() {
                assert!(!codes.contains(&"model-part-inside-out"), "{codes:?}");
            }
        }
    }
}

#[test]
fn many_faces_are_checked_in_a_short_time() {
    let mut lod = solid(GEOMETRY);
    for index in 0..30_000_u16 {
        let x = f32::from(index) * 2.0;
        add_box(&mut lod, [x, 0.0, 0.0], [x + 1.0, 1.0, 1.0]);
    }
    select_all(&mut lod, "Component01");
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_drive_letter_path_of_a_proxy_triangle_does_not_count() {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, 0.0));
    add_proxy(&mut lod, "proxy:dz\\a.001");
    lod.faces[0].texture = "P:\\x".into();
    lod.faces[0].material = "P:\\x".into();
    assert_eq!(found(lod), NONE);
}

#[test]
fn the_mass_finding_names_the_count_and_the_first_tag() {
    let mut lod = triangle(1.0);
    lod.taggs.push(mass(&[1.0; 3]));
    assert_eq!(
        one(lod).message,
        "1 #Mass# tag (tag 0), but only the Geometry LOD can have a mass"
    );
    let mut lod = triangle(1.0);
    lod.taggs.push(property(b"a", b"b"));
    lod.taggs.push(mass(&[1.0; 3]));
    lod.taggs.push(mass(&[1.0; 3]));
    assert_eq!(
        one(lod).message,
        "2 #Mass# tags (the first is tag 1), but only the Geometry LOD can have a mass"
    );
}

#[test]
fn an_inactive_autocenter_does_not_count() {
    let mut lod = LOD::new(GEOMETRY);
    let mut tagg = property(b"autocenter", b"0");
    tagg.active = 0;
    lod.taggs.push(tagg);
    assert_eq!(found(lod), ["model-no-autocenter"]);
}

#[test]
fn an_inactive_long_property_has_no_finding() {
    let mut lod = LOD::new(1.0);
    let mut tagg = property(b"a", &[b'x'; 63]);
    tagg.active = 0;
    lod.taggs.push(tagg);
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_lod_without_faces_has_no_component_finding() {
    let mut lod = solid(GEOMETRY);
    select(&mut lod, "Component_01", &[], &[]);
    assert_eq!(found(lod), NONE);

    let mut lod = solid(GEOMETRY);
    add_proxy(&mut lod, "proxy:dz\\a.001");
    select_all(&mut lod, "component_x");
    assert_eq!(found(lod), NONE);
}
