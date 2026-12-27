//! The check of MLOD models.

#![expect(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "the helpers of the tests work on their own data"
)]

use dayzmake_core::config::Config;
use dayzmake_core::p3d::check::{
    CheckOptions, Finding, Profile, Severity, codes, wheel_slots_from_config,
};
use dayzmake_core::p3d::{Face, LOD, LodKind, P3D, Point, Tagg, Vertex};
use dayzmake_core::warning::Warnings;

const GEOMETRY: f32 = 1.0e13;
const NONE: [&str; 0] = [];

/// A LOD with 3 points, 1 normal and 1 triangle.
fn triangle(resolution: f32) -> LOD {
    let mut lod = LOD::new(resolution);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.material = "m.rvmat".into();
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

/// The findings of a check, without the finding about the LODs that the model has not: the tests
/// about one rule give a model that has not the three LODs that every model needs.
fn without_no_lod(findings: Vec<Finding>) -> Vec<Finding> {
    findings
        .into_iter()
        .filter(|finding| finding.code != "model-no-lod")
        .collect()
}

/// The findings of a model with this one LOD, without the finding about the LODs that it has not:
/// every model of these tests has one LOD.
fn check(lod: LOD) -> Vec<Finding> {
    without_no_lod(model(vec![lod]).check(&CheckOptions::new()))
}

fn found(lod: LOD) -> Vec<&'static str> {
    check(lod).iter().map(|f| f.code).collect()
}

/// The findings of a check, without the rule `model-thin-face`: the pole caps of
/// [`add_sphere`] are needles, and the tests that use a sphere test another rule.
fn without_thin_face(findings: Vec<Finding>) -> Vec<Finding> {
    findings
        .into_iter()
        .filter(|finding| finding.code != "model-thin-face")
        .collect()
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
fn an_empty_model_has_no_lod() {
    assert_eq!(
        model(Vec::new()).check(&CheckOptions::new()),
        [Finding::new(
            Severity::Note,
            "model-no-lod",
            "the model has no visual LOD (nothing to see), no Geometry LOD (no collision) and no \
             Memory LOD (no axes and named points)"
        )]
    );
}

#[test]
fn an_empty_lod_has_no_finding() {
    assert_eq!(check(LOD::new(1.0)), Vec::new());
    assert_eq!(check(geometry()), Vec::new());
    assert_eq!(check(triangle(1.0)), Vec::new());
}

#[test]
fn missing_lods_are_one_note() {
    let of = |resolutions: &[f32], options: &CheckOptions| {
        model(resolutions.iter().map(|&r| LOD::new(r)).collect())
            .check(options)
            .into_iter()
            .filter(|f| f.code == "model-no-lod")
            .map(|f| (f.severity, f.lod, f.message))
            .collect::<Vec<_>>()
    };
    let default = CheckOptions::new();
    assert_eq!(of(&[1.0, 1.0e13, 1.0e15], &default), Vec::new());
    assert_eq!(
        of(&[1.0], &default),
        [(
            Severity::Note,
            None,
            "the model has no Geometry LOD (no collision) and no Memory LOD (no axes and named \
             points)"
                .into()
        )]
    );
    assert_eq!(
        of(&[1.0e13, 1.0e15], &default),
        [(
            Severity::Note,
            None,
            "the model has no visual LOD (nothing to see)".into()
        )]
    );
    let mut options = CheckOptions::new();
    options.required_lods = vec![LodKind::FireGeometry, LodKind::Geometry];
    assert_eq!(
        of(&[1.0], &options),
        [
            (
                Severity::Error,
                None,
                "the model has no Geometry LOD and no Fire Geometry LOD, which must be there"
                    .into()
            ),
            (
                Severity::Note,
                None,
                "the model has no Memory LOD (no axes and named points)".into()
            ),
        ]
    );
}

#[test]
fn an_out_of_range_index_stops_the_other_checks_of_that_lod_only() {
    let mut bad = triangle(2.0e13);
    bad.faces[0].vertices[1].point_index = 9;
    bad.faces[0].texture = "P:\\x".into();
    let mut other = triangle(1.0);
    other.faces[0].texture = "P:\\x".into();
    let findings = without_no_lod(model(vec![bad, other]).check(&CheckOptions::new()));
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
    assert!(
        finding.message.starts_with(
            "1 tag does not decode (the first is tag 0): tag \"#UVSet#\" has 36 bytes"
        ),
        "{}",
        finding.message
    );
}

#[test]
fn the_bad_tags_of_a_lod_give_one_finding() {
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
    let finding = one(lod);
    assert_eq!(finding.code, "model-bad-tag");
    assert!(
        finding
            .message
            .starts_with("6 tags do not decode (the first is tag 0): tag \"#Property#\" has"),
        "{}",
        finding.message
    );
}

#[test]
fn many_bad_tags_give_one_finding() {
    let mut lod = triangle(1.0);
    lod.taggs
        .extend((0..100_000).map(|_| Tagg::new(1, "#Lock#", Vec::new())));
    let finding = one(lod);
    assert!(finding.message.starts_with("100000 tags do not decode"));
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
fn the_long_properties_of_a_lod_give_one_finding_and_bytes_count() {
    let mut lod = LOD::new(1.0);
    // 32 characters of 2 bytes each.
    lod.taggs.push(property(b"a", "ä".repeat(32).as_bytes()));
    // 21 bytes that are not UTF-8 decode to 63 bytes.
    lod.taggs.push(property(b"b", &[0xff; 21]));
    lod.taggs.push(property(b"c", &[b'x'; 63]));
    let finding = one(lod);
    assert_eq!(finding.code, "model-long-property");
    assert_eq!(
        finding.message,
        "2 properties have a name or a value that other tools cut; the first is \"a\": \
         the value has 64 bytes"
    );
}

#[test]
fn many_long_properties_give_one_finding() {
    let mut lod = LOD::new(1.0);
    lod.taggs
        .extend((0..100_000).map(|_| property(b"class", &[b'x'; 63])));
    let finding = one(lod);
    assert!(finding.message.starts_with("100000 properties have a name"));
}

#[test]
fn more_normals_than_the_budget_warn() {
    let mut options = CheckOptions::new();
    assert_eq!(options.normals_budget, 32768);
    assert_eq!(CheckOptions::default().normals_budget, 32768);
    options.normals_budget = 1;
    let mut lod = triangle(1.0);
    assert_eq!(
        without_no_lod(model(vec![triangle(1.0)]).check(&options)),
        []
    );
    lod.face_normals.push((0.0, 0.0, 0.0));
    let findings = without_no_lod(model(vec![lod]).check(&options));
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
            // the findings of the model come before those of the LODs
            "model-no-lod",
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
    let findings =
        without_no_lod(model(vec![LOD::new(1.0), LOD::new(GEOMETRY)]).check(&CheckOptions::new()));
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
fn codes_are_the_ones_of_the_spec() {
    assert_eq!(
        codes(),
        [
            "model-absolute-path",
            "model-axis-empty-selection",
            "model-axis-no-direction",
            "model-axis-points",
            "model-axis-short",
            "model-axis-without-selection",
            "model-bad-tag",
            "model-box-placing",
            "model-component-name",
            "model-component-parts",
            "model-degenerate-face",
            "model-edge-direction",
            "model-face-without-component",
            "model-inconsistent",
            "model-long-property",
            "model-mass-outside-geometry",
            "model-memory-faces",
            "model-no-autocenter",
            "model-no-component",
            "model-no-lod",
            "model-no-pos-center",
            "model-no-surface-material",
            "model-normals-against-winding",
            "model-normals-budget",
            "model-normals-mixed",
            "model-open-edges",
            "model-part-inside-out",
            "model-part-not-convex",
            "model-part-without-component",
            "model-thin-face",
            "model-unknown-lod",
            "model-vehicle-class",
            "model-vehicle-get-in",
            "model-vehicle-seat",
            "model-vehicle-wheel-slot",
            "model-vertex-budget",
        ]
    );
    assert_eq!(codes().len(), 36);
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

/// Adds a face on the points with these indices. Its material is `m.rvmat`.
fn add_face(lod: &mut LOD, corners: &[usize]) {
    let mut face = Face::new();
    face.material = "m.rvmat".into();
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
    let findings = without_no_lod(model(lods).check(&CheckOptions::new()));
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
        "1 of 1 closed part is inside out; the first, in \"Component01\", has face 0"
    );

    let mut lod = boxed(GEOMETRY);
    add_box(&mut lod, [3.0; 3], [4.0; 3]);
    turn(&mut lod, 6);
    let points: Vec<usize> = (0..16).collect();
    select(&mut lod, "Component01", &points[..8], &[0, 1, 2, 3, 4, 5]);
    select(&mut lod, "Component02", &points[8..], &[6, 7, 8, 9, 10, 11]);
    let finding = one(lod);
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 of 2 closed parts is inside out; the first, in \"Component02\", has face 6"
    );
}

#[test]
fn a_turned_component_that_touches_a_sound_one_is_found() {
    // apart, face to face, at one corner
    for min in [[3.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        let mut lod = component_box(); // the box from 0 to 1
        add_box(&mut lod, min, min.map(|v| v + 1.0));
        turn(&mut lod, 6);
        // the selections of the first box need the new counts
        lod.taggs.retain(|tagg| !tagg.is_selection());
        select(
            &mut lod,
            "Component01",
            &[0, 1, 2, 3, 4, 5, 6, 7],
            &[0, 1, 2, 3, 4, 5],
        );
        select(
            &mut lod,
            "Component02",
            &[8, 9, 10, 11, 12, 13, 14, 15],
            &[6, 7, 8, 9, 10, 11],
        );
        let findings = check(lod);
        let turned: Vec<_> = findings
            .iter()
            .filter(|f| f.code == "model-part-inside-out")
            .collect();
        assert_eq!(turned.len(), 1, "{min:?}: {findings:?}");
        assert_eq!(turned[0].severity, Severity::Warning);
        assert_eq!(
            turned[0].message,
            "1 of 2 closed parts is inside out; the first, in \"Component02\", has face 6"
        );
    }
}

#[test]
fn a_part_in_two_components_counts_one_time() {
    let mut lod = boxed(GEOMETRY);
    select_all(&mut lod, "Component01");
    select_all(&mut lod, "Component02");
    assert_eq!(found(copy(&lod)), NONE);
    turn(&mut lod, 0);
    let finding = one(lod);
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.message,
        "1 of 1 closed part is inside out; the first, in \"Component01\", has face 0"
    );
}

#[test]
fn a_part_of_a_component_is_not_counted_again_in_the_whole_mesh() {
    let mut lod = boxed(GEOMETRY);
    add_box(&mut lod, [1.0, 1.0, 0.0], [2.0, 2.0, 1.0]);
    let points: Vec<usize> = (0..16).collect();
    select(&mut lod, "Component01", &points[..8], &[0, 1, 2, 3, 4, 5]);
    select(&mut lod, "Component02", &points[8..], &[6, 7, 8, 9, 10, 11]);
    // The boxes touch, so the whole mesh has one closed part that holds both of them.
    turn(&mut lod, 0);
    let finding = one(lod);
    assert_eq!(
        finding.message,
        "2 of 2 closed parts are inside out; the first, in \"Component01\", has face 0"
    );
}

#[test]
fn a_turned_part_without_a_component_that_touches_a_component_is_found() {
    let mut lod = component_box(); // the box from 0 to 1
    add_box(&mut lod, [1.0, 0.0, 0.0], [3.0, 1.0, 1.0]);
    turn(&mut lod, 6);
    lod.taggs.retain(|tagg| !tagg.is_selection());
    select(
        &mut lod,
        "Component01",
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[0, 1, 2, 3, 4, 5],
    );
    let findings = check(lod);
    let finding = findings
        .iter()
        .find(|f| f.code == "model-part-inside-out")
        .unwrap_or_else(|| panic!("{findings:?}"));
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 of 2 closed parts is inside out; the first has face 6"
    );
}

/// The components are two sound tetrahedrons that share the face 0. The other faces of the mesh
/// belong to a larger turned tetrahedron on the same base, and they are open without the face 0.
#[test]
fn a_turned_mesh_under_components_that_share_a_face_is_found() {
    let mut lod = LOD::new(GEOMETRY);
    lod.points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.2, 0.2, 1.0],
        [0.6, 0.2, 1.0],
        [0.2, 0.2, 10.0],
    ]
    .map(point)
    .into();
    lod.face_normals.push((0.0, 0.0, 0.0));
    for corners in [
        [0, 1, 2],
        [1, 0, 3],
        [2, 1, 3],
        [0, 2, 3],
        [1, 0, 4],
        [2, 1, 4],
        [0, 2, 4],
        [0, 1, 5],
        [1, 2, 5],
        [2, 0, 5],
    ] {
        add_face(&mut lod, &corners);
    }
    select(&mut lod, "Component01", &[0, 1, 2, 3], &[0, 1, 2, 3]);
    select(&mut lod, "Component02", &[0, 1, 2, 4], &[0, 4, 5, 6]);
    let findings = check(lod);
    let finding = findings
        .iter()
        .find(|f| f.code == "model-part-inside-out")
        .unwrap_or_else(|| panic!("{findings:?}"));
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 of 3 closed parts is inside out; the first has face 0"
    );
}

#[test]
fn a_turned_part_without_a_component_keeps_its_text() {
    let mut lod = boxed(GEOMETRY);
    turn(&mut lod, 0);
    let finding = check(lod)
        .into_iter()
        .find(|f| f.code == "model-part-inside-out")
        .unwrap();
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.message,
        "1 of 1 closed part is inside out; the first has face 0"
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
    let points: Vec<usize> = (0..16).collect();
    select(&mut lod, "Component01", &points[..8], &[0, 1, 2, 3, 4, 5]);
    select(&mut lod, "Component02", &points[8..], &[6, 7, 8, 9, 10, 11]);
    assert_eq!(found(copy(&lod)), NONE);
    // The part is closed, so the sign of its volume counts.
    turn(&mut lod, 0);
    assert_eq!(found(lod), ["model-part-inside-out"]);
}

/// The codes, without the finding about the face with no area.
fn without_no_area(lod: LOD) -> Vec<&'static str> {
    let mut codes = found(lod);
    codes.retain(|&code| code != "model-degenerate-face");
    codes
}

#[test]
fn a_face_with_a_double_corner_does_not_hide_its_part() {
    let mut lod = boxed(GEOMETRY);
    add_face(&mut lod, &[0, 1, 1]);
    select_all(&mut lod, "Component01");
    assert_eq!(without_no_area(copy(&lod)), NONE);

    let mut turned = copy(&lod);
    turn(&mut turned, 0);
    assert_eq!(without_no_area(turned), ["model-part-inside-out"]);

    // One corner is moved into the box, so the part is not convex.
    lod.points[7] = point([0.5, 0.5, 0.5]);
    assert!(found(lod).contains(&"model-part-not-convex"));

    let mut lod = boxed(GEOMETRY);
    add_face(&mut lod, &[0, 1, 1]);
    add_box(&mut lod, [3.0; 3], [4.0; 3]);
    let points: Vec<usize> = (8..16).collect();
    select(&mut lod, "Component01", &points, &[7, 8, 9, 10, 11, 12]);
    assert!(found(lod).contains(&"model-part-without-component"));
}

#[test]
fn a_side_of_a_quad_with_a_double_corner_and_a_triangle_is_closed() {
    let mut lod = boxed(GEOMETRY);
    lod.faces.remove(0);
    let [a, b, c, d] = SIDES[0];
    add_face(&mut lod, &[a, b, c, c]);
    add_face(&mut lod, &[a, c, d]);
    select_all(&mut lod, "Component01");
    turn(&mut lod, 0);
    assert!(found(lod).contains(&"model-part-inside-out"));
}

#[test]
fn a_triangle_in_one_line_closes_a_t_junction() {
    let mut lod = boxed(GEOMETRY);
    lod.faces.remove(0);
    let [a, b, c, d] = SIDES[0];
    let middle = lod.points.len();
    let at: [[f32; 3]; 2] = [a, b].map(|i| lod.points[i].coords.into());
    lod.points.push(point(std::array::from_fn(|axis| {
        f32::midpoint(at[0][axis], at[1][axis])
    })));
    for corners in [
        [middle, b, c],
        [middle, c, d],
        [middle, d, a],
        [a, b, middle],
    ] {
        add_face(&mut lod, &corners);
    }
    select_all(&mut lod, "Component01");
    assert_eq!(without_no_area(copy(&lod)), NONE);
    turn(&mut lod, 0);
    assert_eq!(without_no_area(lod), ["model-part-inside-out"]);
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
    assert_eq!(found(lod), ["model-component-parts"]);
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

/// The LOD with the material of each face cleared.
fn without_materials(mut lod: LOD) -> LOD {
    for face in &mut lod.faces {
        face.material.clear();
    }
    lod
}

/// The [`component_box`] as the LOD of the resolution `resolution`.
fn component_box_of(resolution: f32) -> LOD {
    let mut lod = component_box();
    lod.resolution = resolution;
    lod
}

/// The findings of all these LODs, without the finding about the LODs that the model has not.
fn check_all(lods: Vec<LOD>) -> Vec<Finding> {
    without_no_lod(model(lods).check(&CheckOptions::new()))
}

#[test]
fn fire_geometry_without_material_warns() {
    let mut lod = component_box_of(FIRE_GEOMETRY);
    lod.faces[3].material.clear();
    lod.faces[5].material.clear();
    let finding = one(lod);
    assert_eq!(finding.code, "model-no-surface-material");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "2 of 6 faces have no material; the first is face 3"
    );

    let mut lod = component_box_of(FIRE_GEOMETRY);
    lod.faces[2].material.clear();
    assert_eq!(
        one(lod).message,
        "1 of 6 faces has no material; the first is face 2"
    );

    // A name of spaces is a name.
    let mut lod = component_box_of(FIRE_GEOMETRY);
    lod.faces[2].material = " ".into();
    assert_eq!(found(lod), NONE);
}

#[test]
fn geometry_without_material_is_a_note_only_without_fire_geometry() {
    for resolution in [GEOMETRY, VIEW_GEOMETRY] {
        let finding = one(without_materials(component_box_of(resolution)));
        assert_eq!(finding.code, "model-no-surface-material", "{resolution}");
        assert_eq!(finding.severity, Severity::Note, "{resolution}");
        assert_eq!(
            finding.message,
            "6 of 6 faces have no material; the first is face 0"
        );

        // The game uses these LODs for the hits only when no Fire Geometry LOD has faces.
        assert_eq!(
            check_all(vec![
                without_materials(component_box_of(resolution)),
                component_box_of(FIRE_GEOMETRY),
            ]),
            Vec::new(),
            "{resolution}"
        );
        let findings = check_all(vec![
            without_materials(component_box_of(resolution)),
            LOD::new(FIRE_GEOMETRY),
        ]);
        assert_eq!(findings.len(), 1, "{resolution} {findings:?}");
        assert_eq!(findings[0].severity, Severity::Note, "{resolution}");
    }
}

#[test]
fn a_proxy_triangle_needs_no_material() {
    let mut lod = boxed(FIRE_GEOMETRY);
    add_proxy(&mut lod, "proxy:dz\\a.001");
    select_all(&mut lod, "Component01");
    // the triangle of the proxy is the last face
    let last = lod.faces.len().saturating_sub(1);
    lod.faces[last].material.clear();
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_visual_lod_needs_no_surface_material() {
    assert_eq!(found(without_materials(boxed(1.0))), NONE);
}

/// A visual LOD of `count` separate triangles. The normals of the first `agreeing` of them agree
/// with the winding, and the normals of the other ones point the other way.
fn triangles(count: u16, agreeing: u16) -> LOD {
    let mut lod = LOD::new(1.0);
    // The cross product of each triangle points to +z.
    lod.face_normals = vec![(0.0, 0.0, 1.0), (0.0, 0.0, -1.0)];
    for index in 0..count {
        let first = lod.points.len();
        let x = f32::from(index) * 2.0;
        for coords in [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]] {
            lod.points.push(point(coords));
        }
        add_face(&mut lod, &[first, first + 1, first + 2]);
        if index >= agreeing {
            for vertex in &mut lod.faces.last_mut().unwrap().vertices {
                vertex.normal_index = 1;
            }
        }
    }
    lod
}

#[test]
fn turned_normals_are_an_error() {
    let finding = one(triangles(20, 1));
    assert_eq!(finding.code, "model-normals-against-winding");
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.to_string(),
        "error: LOD 0 (Resolution 1): 1 of 20 faces agree with their normals; the normals and \
         the winding disagree, but this does not tell which one is wrong (model-part-inside-out \
         tells about the winding) [model-normals-against-winding]"
    );
}

#[test]
fn half_turned_normals_warn() {
    let finding = one(triangles(4, 2));
    assert_eq!(finding.code, "model-normals-mixed");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.to_string(),
        "warning: LOD 0 (Resolution 1): 2 of 4 faces agree with their normals \
         [model-normals-mixed]"
    );
}

#[test]
fn the_shares_of_10_and_90_percent_are_mixed() {
    for (agreeing, codes) in [
        (0, &["model-normals-against-winding"][..]),
        (1, &["model-normals-mixed"]),
        (9, &["model-normals-mixed"]),
        (10, &[]),
    ] {
        assert_eq!(found(triangles(10, agreeing)), codes, "{agreeing}");
    }
}

#[test]
fn a_face_that_cannot_vote_does_not_count() {
    // Zero, NaN and a dot of 0 for the second face; the first one agrees.
    for normal in [(0.0, 0.0, 0.0), (f32::NAN, 0.0, 1.0), (1.0, 0.0, 0.0)] {
        let mut lod = triangles(2, 1);
        lod.face_normals[1] = normal;
        assert_eq!(found(lod), NONE, "{normal:?}");
    }
    let mut lod = triangles(2, 1);
    lod.points[3].coords.0 = f32::INFINITY;
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_model_with_zero_normals_has_no_normal_finding() {
    let mut lod = triangles(4, 0);
    lod.face_normals = vec![(0.0, 0.0, 0.0); 2];
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_double_sided_sheet_has_no_normal_finding() {
    let mut lod = triangles(1, 0);
    // The other side, on the same points.
    add_face(&mut lod, &[2, 1, 0]);
    assert_eq!(found(copy(&lod)), NONE);
    // The other side, on points of its own.
    for at in [2, 1, 0] {
        let coords = lod.points[at].coords.into();
        lod.points.push(point(coords));
    }
    lod.faces.pop();
    add_face(&mut lod, &[3, 4, 5]);
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_collision_lod_with_dummy_normals_has_no_normal_finding() {
    let mut lod = component_box();
    lod.face_normals = vec![(1.0, 1.0, 1.0)];
    assert_eq!(found(lod), NONE);
}

#[test]
fn the_normals_of_a_proxy_triangle_do_not_count() {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((-1.0, 0.0, 0.0));
    add_proxy(&mut lod, "proxy:dz\\a.001");
    assert_eq!(found(lod), NONE);
}

#[test]
fn one_turned_face_gives_an_edge_direction_finding() {
    // Sheets of a visual LOD often share points, so only a collision LOD gets a warning.
    for (resolution, severity) in [(1.0, Severity::Note), (GEOMETRY, Severity::Warning)] {
        let mut lod = boxed(resolution);
        lod.faces[5].vertices.reverse();
        select_all(&mut lod, "Component01");
        let finding = check(lod)
            .into_iter()
            .find(|f| f.code == "model-edge-direction")
            .unwrap();
        assert_eq!(finding.severity, severity);
        assert_eq!(
            finding.message,
            "4 edges run the same way in both of their faces; the first is at face 0"
        );
    }
    // Sheets that only touch have points of their own.
    let mut lod = triangles(1, 1);
    for coords in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 1.0]] {
        lod.points.push(point(coords));
    }
    add_face(&mut lod, &[3, 4, 5]);
    assert_eq!(found(lod), NONE);
}

#[test]
fn one_shared_edge_is_named_in_the_singular() {
    let mut lod = triangles(1, 0);
    lod.points.push(point([0.0, 0.0, 1.0]));
    // Runs the edge from point 0 to point 1 the same way as the first face.
    add_face(&mut lod, &[0, 1, 3]);
    let finding = check(lod)
        .into_iter()
        .find(|f| f.code == "model-edge-direction")
        .unwrap();
    assert_eq!(
        finding.message,
        "1 edge runs the same way in both of its faces; the first is at face 0"
    );
}

const MEMORY: f32 = 1.0e15;

/// A Memory LOD with one selection for each entry, with a point at each of these heights.
fn memory(selections: &[(&str, &[f32])]) -> LOD {
    let mut lod = LOD::new(MEMORY);
    let mut ranges = Vec::new();
    for &(name, heights) in selections {
        let first = lod.points.len();
        lod.points
            .extend(heights.iter().map(|&y| point([0.0, y, 0.0])));
        ranges.push((name, first..lod.points.len()));
    }
    for (name, range) in ranges {
        select(&mut lod, name, &range.collect::<Vec<_>>(), &[]);
    }
    lod
}

/// A visual LOD of one triangle with one selection, which has its points or none.
fn visual(name: &str, filled: bool) -> LOD {
    let mut lod = triangles(1, 1);
    let points: &[usize] = if filled { &[0, 1, 2] } else { &[] };
    select(&mut lod, name, points, &[]);
    lod
}

const CENTER: (&str, &[f32]) = ("pos center", &[0.0]);

#[test]
fn memory_without_pos_center_is_a_note() {
    let finding = one(memory(&[]));
    assert_eq!(finding.code, "model-no-pos-center");
    assert_eq!(finding.severity, Severity::Note);
    assert_eq!(finding.message, "the LOD has no point \"pos center\"");
    assert_eq!(
        found(memory(&[("pos center", &[])])),
        ["model-no-pos-center"]
    );
    assert_eq!(found(memory(&[("Pos Center", &[0.0])])), NONE);
}

#[test]
fn one_box_placing_point_warns() {
    for (name, other) in [
        ("box_placing_min", "box_placing_max"),
        ("Box_Placing_Max", "box_placing_min"),
    ] {
        let finding = one(memory(&[CENTER, (name, &[0.0])]));
        assert_eq!(finding.code, "model-box-placing");
        assert_eq!(finding.severity, Severity::Warning);
        assert!(finding.message.contains(other), "{}", finding.message);
        assert_eq!(
            found(memory(&[CENTER, (name, &[0.0]), (other, &[1.0])])),
            NONE
        );
    }
}

#[test]
fn a_flag_mast_axis_needs_two_points() {
    for heights in [&[][..], &[0.0], &[0.0, 1.0, 2.0]] {
        let finding = one(memory(&[CENTER, ("Flag_Mast_Axis", heights)]));
        assert_eq!(finding.code, "model-axis-points", "{heights:?}");
        assert_eq!(finding.severity, Severity::Error);
    }
    assert_eq!(
        found(memory(&[CENTER, ("flag_mast_axis", &[0.0, 1.0])])),
        NONE
    );
}

#[test]
fn any_byte_that_is_not_zero_is_a_point_of_the_axis() {
    let mut lod = memory(&[CENTER, ("flag_mast_axis", &[0.0, 1.0])]);
    lod.taggs[1].data = vec![0, 255, 2];
    assert_eq!(found(lod), NONE);
}

#[test]
fn a_short_flag_mast_axis_warns() {
    for heights in [[0.0, 0.0], [1.0, 0.95]] {
        let finding = one(memory(&[CENTER, ("flag_mast_axis", &heights)]));
        assert_eq!(finding.code, "model-axis-short", "{heights:?}");
        assert_eq!(finding.severity, Severity::Warning);
    }
    assert_eq!(
        found(memory(&[CENTER, ("flag_mast_axis", &[1.0, 0.875])])),
        NONE
    );
}

#[test]
fn memory_with_faces_warns() {
    let mut lod = triangle(MEMORY);
    select(&mut lod, "pos center", &[0], &[]);
    let finding = one(lod);
    assert_eq!(finding.code, "model-memory-faces");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "the LOD has 1 face, but a Memory LOD has points only"
    );

    // The triangle of a proxy is not a face.
    let mut lod = LOD::new(MEMORY);
    lod.face_normals.push((0.0, 0.0, 0.0));
    add_proxy(&mut lod, "proxy:dz\\a.001");
    assert_eq!(found(lod), ["model-no-pos-center"]);
}

/// The findings of the Memory LOD of a model with these visual LODs.
fn axis(name: &str, visuals: Vec<LOD>) -> Vec<Finding> {
    let mut lods = visuals;
    lods.push(memory(&[CENTER, (name, &[0.0, 1.0])]));
    without_no_lod(model(lods).check(&CheckOptions::new()))
}

#[test]
fn an_axis_without_selection_warns() {
    let findings = axis("Doors_Axis", vec![visual("window", true)]);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "model-axis-without-selection");
    assert_eq!(findings[0].severity, Severity::Warning);
    assert_eq!(
        findings[0].message,
        "1 axis has no selection of its name in a visual LOD; the first is \"Doors_Axis\""
    );
    assert_eq!(axis("Doors_Axis", vec![visual("doors", true)]), []);
}

#[test]
fn a_model_without_a_visual_lod_has_no_axis_finding() {
    assert_eq!(axis("doors_axis", Vec::new()), []);
}

#[test]
fn an_axis_selection_without_points_warns() {
    let findings = axis("doors_axis", vec![visual("Doors", false)]);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "model-axis-empty-selection");
    assert_eq!(findings[0].severity, Severity::Warning);
    assert_eq!(
        findings[0].message,
        "1 axis has a selection without points in the visual LODs; the first is \"doors_axis\""
    );
}

#[test]
fn an_axis_selection_in_the_second_visual_lod_counts() {
    for first in [visual("window", true), visual("doors", false)] {
        assert_eq!(axis("doors_axis", vec![first, visual("doors", true)]), []);
    }
}

#[test]
fn many_axes_and_selections_are_checked_in_a_short_time() {
    let mut first = triangles(1, 1);
    // The axes need two points at different places.
    let mut second = memory(&[("pos center", &[0.0, 1.0])]);
    for index in 0..100_000 {
        select(&mut first, &format!("s{index}"), &[0], &[]);
        select(&mut second, &format!("s{index}_axis"), &[0, 1], &[]);
    }
    assert_eq!(
        without_no_lod(model(vec![first, second]).check(&CheckOptions::new())),
        []
    );
}

#[test]
fn a_filled_selection_wins_over_an_empty_one_of_the_same_name() {
    for name in ["pos center", "box_placing_min", "flag_mast_axis"] {
        let heights: &[f32] = if name == "flag_mast_axis" {
            &[0.0, 1.0]
        } else {
            &[0.0]
        };
        let mut selections = vec![(name, &[][..]), (name, heights)];
        if name != "pos center" {
            selections.push(CENTER);
        }
        if name == "box_placing_min" {
            selections.push(("box_placing_max", &[1.0]));
        }
        assert_eq!(found(memory(&selections)), NONE, "{name}");
    }
}

#[test]
fn a_flag_mast_axis_of_the_smallest_height_passes() {
    // The f32 heights 2.0 and 2.1 are 0.0999999 m apart.
    let pass = memory(&[CENTER, ("flag_mast_axis", &[2.0, 2.1])]);
    assert_eq!(found(pass), NONE);
    let short = memory(&[CENTER, ("flag_mast_axis", &[2.0, 2.099])]);
    assert_eq!(found(short), ["model-axis-short"]);
}

#[test]
fn a_flag_mast_axis_with_a_height_that_is_not_finite_warns() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for heights in [[0.0, bad], [bad, bad]] {
            let finding = one(memory(&[CENTER, ("flag_mast_axis", &heights)]));
            assert_eq!(finding.code, "model-axis-short", "{heights:?}");
            assert_eq!(
                finding.message,
                "the coordinates of the points of \"flag_mast_axis\" are not finite"
            );
        }
    }
}

#[test]
fn an_axis_needs_two_different_points() {
    let code = "model-axis-no-direction";
    let findings = |points: &[f32]| {
        check(memory(&[("pos center", &[0.0]), ("Door_Axis", points)]))
            .into_iter()
            .map(|f| (f.code, f.severity, f.message))
            .collect::<Vec<_>>()
    };
    assert_eq!(findings(&[0.0, 1.0]), []);
    assert_eq!(findings(&[0.0, 0.0, 1.0]), []);
    assert_eq!(
        findings(&[0.5]),
        [(
            code,
            Severity::Note,
            "1 axis has fewer than two points; the first is \"Door_Axis\"".into()
        )]
    );
    // A selection without a point is an axis without a point.
    assert_eq!(
        findings(&[]),
        [(
            code,
            Severity::Note,
            "1 axis has fewer than two points; the first is \"Door_Axis\"".into()
        )]
    );
    // The two points are at one place, because -0.0 is 0.0.
    assert_eq!(
        findings(&[0.0, -0.0]),
        [(
            code,
            Severity::Warning,
            "1 axis has all points at one place; the first is \"Door_Axis\"".into()
        )]
    );
    // This axis has rules of its own.
    let flag = check(memory(&[
        ("pos center", &[0.0]),
        ("flag_mast_axis", &[1.0, 1.0]),
    ]));
    assert_eq!(
        flag.iter().map(|f| f.code).collect::<Vec<_>>(),
        ["model-axis-short"]
    );

    // The LOD counts the axes of each severity, and names the first of them in the file.
    let axes = |selections: &[(&str, &[f32])]| {
        check(memory(selections))
            .into_iter()
            .map(|f| (f.code, f.severity, f.message))
            .collect::<Vec<_>>()
    };
    let center = ("pos center", &[0.0][..]);
    assert_eq!(
        axes(&[center, ("Door_Axis", &[0.5]), ("Hood_Axis", &[0.5])]),
        [(
            code,
            Severity::Note,
            "2 axes have fewer than two points; the first is \"Door_Axis\"".into()
        )]
    );
    assert_eq!(
        axes(&[
            center,
            ("Door_Axis", &[0.0, -0.0]),
            ("Hood_Axis", &[1.0, 1.0])
        ]),
        [(
            code,
            Severity::Warning,
            "2 axes have all points at one place; the first is \"Door_Axis\"".into()
        )]
    );
    // A LOD has one finding of each severity.
    assert_eq!(
        axes(&[center, ("Door_Axis", &[0.5]), ("Hood_Axis", &[1.0, 1.0])]),
        [
            (
                code,
                Severity::Note,
                "1 axis has fewer than two points; the first is \"Door_Axis\"".into()
            ),
            (
                code,
                Severity::Warning,
                "1 axis has all points at one place; the first is \"Hood_Axis\"".into()
            ),
        ]
    );
    // Of two selections with one name, the one with points counts.
    assert_eq!(
        axes(&[center, ("door_axis", &[]), ("Door_Axis", &[0.0, 1.0])]),
        []
    );
    // The rule runs without a visual LOD, and the names compare without regard to case.
    assert_eq!(
        axes(&[
            center,
            ("door_axis", &[0.5]),
            ("DOOR_AXIS", &[0.5]),
            ("hood_axis", &[0.5])
        ]),
        [(
            code,
            Severity::Note,
            "2 axes have fewer than two points; the first is \"door_axis\"".into()
        )]
    );
}

#[test]
fn an_edge_of_three_faces_has_no_edge_direction_finding() {
    for third in [[0, 1, 4], [1, 0, 4]] {
        let mut lod = LOD::new(1.0);
        lod.face_normals.push((0.0, 0.0, 0.0));
        lod.points = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
        ]
        .map(point)
        .into();
        add_face(&mut lod, &[0, 1, 2]);
        add_face(&mut lod, &[0, 1, 3]);
        add_face(&mut lod, &third);
        assert_eq!(found(lod), NONE, "{third:?}");
    }
}

/// Adds the prism over a polygon in x and y, from z = 0 to z = 1, with faces that point in. The
/// polygon runs counterclockwise. `caps` are its quads.
fn add_prism(lod: &mut LOD, polygon: &[[f32; 2]], caps: &[[usize; 4]]) {
    let first = lod.points.len();
    let count = polygon.len();
    for z in [0.0, 1.0] {
        lod.points
            .extend(polygon.iter().map(|&[x, y]| point([x, y, z])));
    }
    for cap in caps {
        add_face(lod, &cap.map(|at| first + at));
        add_face(lod, &[3, 2, 1, 0].map(|corner| first + count + cap[corner]));
    }
    for at in 0..count {
        let next = (at + 1) % count;
        add_face(
            lod,
            &[at, count + at, count + next, next].map(|corner| first + corner),
        );
    }
}

/// A prism with the form of an L: not convex.
fn add_l_shape(lod: &mut LOD) {
    let polygon = [
        [0.0, 0.0],
        [2.0, 0.0],
        [2.0, 1.0],
        [1.0, 1.0],
        [1.0, 2.0],
        [0.0, 2.0],
    ];
    add_prism(lod, &polygon, &[[0, 1, 2, 3], [0, 3, 4, 5]]);
}

/// Adds a closed convex hull of `rings * segments` points on a sphere, with flat ends and faces
/// that point in.
fn add_sphere(lod: &mut LOD, center: [f32; 3], rings: u16, segments: u16) {
    let first = lod.points.len();
    for ring in 0..rings {
        let polar = std::f32::consts::PI * (f32::from(ring) + 1.0) / (f32::from(rings) + 1.0);
        for segment in 0..segments {
            let around = std::f32::consts::TAU * f32::from(segment) / f32::from(segments);
            lod.points.push(point([
                center[0] + polar.sin() * around.cos(),
                center[1] + polar.cos(),
                center[2] + polar.sin() * around.sin(),
            ]));
        }
    }
    let (rings, segments) = (usize::from(rings), usize::from(segments));
    let at = |ring: usize, segment: usize| first + ring * segments + segment % segments;
    for ring in 1..rings {
        for segment in 0..segments {
            add_face(
                lod,
                &[
                    at(ring - 1, segment),
                    at(ring, segment),
                    at(ring, segment + 1),
                    at(ring - 1, segment + 1),
                ],
            );
        }
    }
    for segment in 1..segments - 1 {
        add_face(lod, &[at(0, 0), at(0, segment), at(0, segment + 1)]);
        let end = rings - 1;
        add_face(lod, &[at(end, 0), at(end, segment + 1), at(end, segment)]);
    }
}

/// A Geometry LOD that `build` fills, with all of it in `Component01`.
fn component(build: impl FnOnce(&mut LOD)) -> LOD {
    let mut lod = solid(GEOMETRY);
    build(&mut lod);
    select_all(&mut lod, "Component01");
    lod
}

#[test]
fn a_box_and_a_round_hull_are_convex() {
    assert_eq!(found(component_box()), NONE);
    let hull = component(|lod| add_sphere(lod, [0.0; 3], 8, 8));
    assert_eq!(hull.points.len(), 64);
    assert_eq!(found(hull), NONE);
}

#[test]
fn an_l_shape_is_not_convex() {
    let finding = one(component(add_l_shape));
    assert_eq!(finding.code, "model-part-not-convex");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "Component01 is not convex: a point is 1.000 m in front of face 6"
    );
}

#[test]
fn a_box_with_a_corner_pushed_in_is_not_convex() {
    let mut lod = component_box();
    lod.points[7].coords = (0.5, 0.5, 0.5);
    let finding = one(lod);
    assert_eq!(finding.code, "model-part-not-convex");
    assert!(finding.message.contains("0.707 m"), "{}", finding.message);
}

/// A bend of 1 cm is far above the tolerance, also 100 m from the origin, where the rounding of the
/// coordinates is larger. A factor of the rounding that is much too large would hide it.
#[test]
fn a_bend_of_1_cm_far_from_the_origin_is_found() {
    for offset in [0.0, 100.0] {
        let mut lod = folded(1.01);
        for point in &mut lod.points {
            point.coords.0 += offset;
        }
        let finding = one(lod);
        assert_eq!(finding.code, "model-part-not-convex");
        assert!(finding.message.contains("0.010 m"), "{}", finding.message);
    }
}

/// A box of 1 m whose corner (1, 1, 1) is moved in y. The tolerance is 2.7 mm.
fn folded(y: f32) -> LOD {
    let mut lod = component_box();
    lod.points[7].coords = (1.0, y, 1.0);
    lod
}

#[test]
fn a_quad_folded_more_than_the_tolerance_is_not_convex() {
    let finding = one(folded(1.004));
    assert_eq!(finding.code, "model-part-not-convex");
    assert!(finding.message.contains("0.004 m"), "{}", finding.message);
}

#[test]
fn a_fold_below_the_tolerance_passes() {
    assert_eq!(found(folded(1.002)), NONE);
    // A fold along the diagonal to the outside is convex at each size.
    assert_eq!(found(folded(0.5)), NONE);
}

#[test]
fn an_inside_out_box_has_only_the_inside_out_finding() {
    let mut lod = component_box();
    turn(&mut lod, 0);
    assert_eq!(found(lod), ["model-part-inside-out"]);
}

#[test]
fn an_open_part_is_left_out() {
    let mut lod = solid(GEOMETRY);
    add_l_shape(&mut lod);
    lod.faces.pop();
    select_all(&mut lod, "Component01");
    assert_eq!(found(lod), ["model-open-edges"]);
}

#[test]
fn two_parts_in_one_component_are_reported_and_each_is_tested_alone() {
    let two = component(|lod| {
        add_box(lod, [0.0; 3], [1.0; 3]);
        add_box(lod, [5.0, 5.0, 0.0], [6.0, 6.0, 1.0]);
    });
    let finding = one(two);
    assert_eq!(finding.code, "model-component-parts");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.message,
        "1 component has more than one part; the first is \"Component01\""
    );
    let bent = component(|lod| {
        add_box(lod, [5.0, 5.0, 0.0], [6.0, 6.0, 1.0]);
        add_l_shape(lod);
    });
    assert_eq!(
        found(bent),
        ["model-part-not-convex", "model-component-parts"]
    );
}

#[test]
fn each_component_that_is_not_convex_has_a_finding() {
    let mut lod = solid(GEOMETRY);
    add_l_shape(&mut lod);
    let (points, faces) = (lod.points.len(), lod.faces.len());
    add_l_shape(&mut lod);
    for point in &mut lod.points[points..] {
        point.coords.0 += 10.0;
    }
    let first: Vec<usize> = (0..points).collect();
    let second: Vec<usize> = (points..2 * points).collect();
    select(
        &mut lod,
        "Component01",
        &first,
        &(0..faces).collect::<Vec<_>>(),
    );
    select(
        &mut lod,
        "component02",
        &second,
        &(faces..2 * faces).collect::<Vec<_>>(),
    );
    let findings = check(lod);
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(findings[1].message.starts_with("component02 is not convex"));
}

#[test]
fn a_part_far_from_the_origin_is_convex() {
    let far = 10_000.0;
    let lod = component(|lod| add_box(lod, [far; 3], [far + 1.0; 3]));
    assert_eq!(found(lod), NONE);
    let hull = component(|lod| add_sphere(lod, [far; 3], 8, 8));
    assert_eq!(found(hull), NONE);
}

#[test]
fn a_part_that_is_too_large_gives_a_note_in_a_short_time() {
    // 22500 points and 45000 triangles.
    let lod = component(|lod| add_sphere(lod, [0.0; 3], 150, 150));
    let finding = one_of(without_thin_face(check(lod)));
    assert_eq!(finding.code, "model-part-not-convex");
    assert_eq!(finding.severity, Severity::Note);
    assert_eq!(
        finding.message,
        "1 closed part is not tested: the work limit is reached"
    );
}

#[test]
fn the_work_limit_is_the_sum_of_the_parts_of_a_lod() {
    // Each hull has 8100 points and 16196 triangles: 131 million, so only the first one fits.
    let mut lod = solid(GEOMETRY);
    add_sphere(&mut lod, [0.0; 3], 90, 90);
    let (points, faces) = (lod.points.len(), lod.faces.len());
    add_sphere(&mut lod, [5.0, 0.0, 0.0], 90, 90);
    let first: Vec<usize> = (0..points).collect();
    let second: Vec<usize> = (points..2 * points).collect();
    select(
        &mut lod,
        "Component01",
        &first,
        &(0..faces).collect::<Vec<_>>(),
    );
    select(
        &mut lod,
        "Component02",
        &second,
        &(faces..2 * faces).collect::<Vec<_>>(),
    );
    let finding = one_of(without_thin_face(check(lod)));
    assert_eq!(finding.severity, Severity::Note);
    assert_eq!(
        finding.message,
        "1 closed part is not tested: the work limit is reached"
    );
}

#[test]
fn many_components_with_the_same_faces_are_tested_to_a_limit() {
    let mut lod = solid(GEOMETRY);
    for index in 0..1000_u16 {
        let x = f32::from(index) * 2.0;
        add_box(&mut lod, [x, 0.0, 0.0], [x + 1.0, 1.0, 1.0]);
    }
    // 6000 faces: the limit is 100000 faces, so 16 of the components.
    for index in 0..2000 {
        select_all(&mut lod, &format!("Component{index:04}"));
    }
    let findings = check(lod);
    let messages: Vec<_> = findings.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "1984 components are not tested: the components use too many faces more than once",
            "16 components have more than one part; the first is \"Component0000\"",
        ]
    );
    assert_eq!(findings[0].severity, Severity::Note);
}

/// A Geometry LOD with one triangle of a base of 1 m and this height, in no closed part.
fn sliver(height: f32) -> LOD {
    let mut lod = solid(GEOMETRY);
    lod.points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, height, 0.0]]
        .map(point)
        .into();
    add_face(&mut lod, &[0, 1, 2]);
    select_all(&mut lod, "Component01");
    lod
}

#[test]
fn a_thin_triangle_is_an_error_and_a_face_without_area_does_not() {
    // The area is 9e-5 and 1.1e-4 times the square of the longest edge.
    for resolution in [GEOMETRY, VIEW_GEOMETRY, FIRE_GEOMETRY] {
        let mut lod = sliver(1.8e-4);
        lod.resolution = resolution;
        let findings = check(lod);
        let codes: Vec<_> = findings.iter().map(|f| f.code).collect();
        assert_eq!(
            codes,
            ["model-open-edges", "model-thin-face"],
            "{resolution}"
        );
        assert_eq!(findings[1].severity, Severity::Error);
        assert_eq!(
            findings[1].message,
            "1 face has a very thin triangle; the first is face 0"
        );
    }
    assert_eq!(found(sliver(2.2e-4)), ["model-open-edges"]);
    assert_eq!(
        found(sliver(0.0)),
        ["model-open-edges", "model-degenerate-face"]
    );
    // A visual LOD has no such rule.
    let mut visual = sliver(1.8e-4);
    visual.resolution = 1.0;
    assert_eq!(found(visual), NONE);
}

#[test]
fn a_thin_half_of_a_quad_is_an_error() {
    let mut lod = sliver(1.8e-4);
    lod.taggs.pop();
    lod.points.push(point([0.0, 1.0, 0.0]));
    lod.faces.clear();
    add_face(&mut lod, &[0, 1, 2, 3]);
    select_all(&mut lod, "Component01");
    assert_eq!(found(lod), ["model-open-edges", "model-thin-face"]);
}

/// A collision LOD of this kind with one triangle of these three points, in a component.
fn flat_triangle(resolution: f32, coords: [[f32; 3]; 3]) -> LOD {
    let mut lod = solid(resolution);
    lod.points = coords.map(point).into();
    add_face(&mut lod, &[0, 1, 2]);
    select_all(&mut lod, "Component01");
    lod
}

/// The corners of an equilateral triangle of 0.001 m edges: the area is 4.3e-7 square metres.
const NEEDLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.001, 0.0, 0.0], [0.0005, 0.000_866, 0.0]];

#[test]
fn a_needle_triangle_is_an_error_in_each_collision_lod() {
    for resolution in [GEOMETRY, VIEW_GEOMETRY, FIRE_GEOMETRY] {
        let findings = check(flat_triangle(resolution, NEEDLE));
        let codes: Vec<_> = findings.iter().map(|f| f.code).collect();
        assert_eq!(
            codes,
            ["model-open-edges", "model-thin-face"],
            "{resolution}"
        );
        assert_eq!(findings[1].severity, Severity::Error, "{resolution}");
        assert_eq!(
            findings[1].message,
            "1 face has a very thin triangle; the first is face 0"
        );
    }
    // A triangle ten times as large is no needle and no thin triangle.
    let larger = NEEDLE.map(|coords| coords.map(|value| value * 10.0));
    assert_eq!(found(flat_triangle(GEOMETRY, larger)), ["model-open-edges"]);
    // A visual LOD has no such rule.
    assert_eq!(found(flat_triangle(1.0, NEEDLE)), NONE);
}

/// A box whose lower edge in x has a point in its middle, point 8. The quad `bottom` of one side
/// has three of its corners in that line. The box turns by `angles` around x, y and z about its
/// centre, which is at `offset` on each axis.
fn turned_box(size: f32, offset: f32, angles: [f32; 3], bottom: [usize; 4]) -> LOD {
    let half = size / 2.0;
    let mut lod = solid(GEOMETRY);
    for corner in 0..9 {
        let mut at: [f32; 3] = std::array::from_fn(|axis| {
            if corner < 8 && corner & (1 << axis) != 0 {
                half
            } else {
                -half
            }
        });
        if corner == 8 {
            at[0] = 0.0;
        }
        for (axis, angle) in angles.into_iter().enumerate() {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let (sin, cos) = angle.sin_cos();
            (at[a], at[b]) = (cos * at[a] - sin * at[b], sin * at[a] + cos * at[b]);
        }
        lod.points.push(point(at.map(|value| value + offset)));
    }
    for face in [
        &[2, 6, 4, 0][..],
        &[5, 7, 3, 1],
        &bottom,
        &[1, 4, 5],
        &[3, 7, 6, 2],
        &[1, 3, 2],
        &[2, 0, 8, 1],
        &[6, 7, 5, 4],
    ] {
        add_face(&mut lod, face);
    }
    select_all(&mut lod, "Component01");
    lod
}

#[test]
fn the_rounding_of_a_narrow_triangle_does_not_make_a_box_bent() {
    for (size, offset) in [
        (1.0, 0.0),
        (0.3, 1.0),
        (1.0, 2.0),
        (5.0, 0.0),
        (2.0, 5.0),
        (1.0, 100.0),
        (1.0, 10_000.0),
        (0.3, 10_000.0),
    ] {
        for step in 0..64_u8 {
            let turn = f32::from(step);
            let angles = [0.1 + 0.37 * turn, 0.2 + 0.73 * turn, 0.3 + 1.11 * turn];
            for bottom in [[1, 8, 0, 4], [8, 0, 4, 1]] {
                let codes = found(turned_box(size, offset, angles, bottom));
                assert!(
                    !codes.contains(&"model-part-not-convex"),
                    "{size} {offset} {step} {bottom:?}: {codes:?}"
                );
            }
        }
    }
}

#[test]
fn a_bent_box_with_a_narrow_triangle_is_not_convex() {
    for offset in [0.0, 2.0, 100.0] {
        let mut lod = turned_box(1.0, offset, [0.4, 0.9, 1.3], [1, 8, 0, 4]);
        // Corner 7 goes 0.2 m away from the centre of the box.
        let (x, y, z) = lod.points[7].coords;
        let to = |value: f32| value + (value - offset) * 0.23;
        lod.points[7].coords = (to(x), to(y), to(z));
        let finding = check(lod)
            .into_iter()
            .find(|f| f.code == "model-part-not-convex")
            .unwrap();
        // The narrow triangles are in the faces 2 and 6. The bent faces are on corner 7.
        let face = finding.message.rsplit(' ').next().unwrap();
        assert!(["1", "4", "7"].contains(&face), "{}", finding.message);
    }
}

#[test]
fn a_turned_part_that_is_bent_has_the_finding_too() {
    let mut lod = component(add_l_shape);
    turn(&mut lod, 0);
    assert_eq!(
        found(lod),
        ["model-part-inside-out", "model-part-not-convex"]
    );
}

#[test]
fn the_work_limit_is_the_sum_of_all_lods() {
    // Each hull is 131 million: only the first one of the model fits.
    let hull = |resolution| {
        let mut lod = solid(resolution);
        add_sphere(&mut lod, [0.0; 3], 90, 90);
        select_all(&mut lod, "Component01");
        lod
    };
    let mut small = component_box();
    small.resolution = FIRE_GEOMETRY;
    let findings = without_thin_face(without_no_lod(
        model(vec![hull(GEOMETRY), hull(VIEW_GEOMETRY), small]).check(&CheckOptions::new()),
    ));
    let found: Vec<_> = findings
        .iter()
        .map(|f| (f.lod, f.severity, f.message.as_str()))
        .collect();
    let note = "1 closed part is not tested: the work limit is reached";
    assert_eq!(
        found,
        [
            (Some(1), Severity::Note, note),
            (Some(2), Severity::Note, note)
        ]
    );
}

/// The default options with the profile `vehicle`.
fn vehicle() -> CheckOptions {
    let mut options = CheckOptions::new();
    options.profile = Some(Profile::Vehicle);
    options
}

/// The findings of a model whose code starts with `model-vehicle-`.
fn vehicle_findings(model: &P3D, options: &CheckOptions) -> Vec<Finding> {
    model
        .check(options)
        .into_iter()
        .filter(|finding| finding.code.starts_with("model-vehicle-"))
        .collect()
}

/// A View Geometry LOD with one point for each of these seats, and a selection of the point.
fn seats(names: &[&str]) -> LOD {
    let mut lod = LOD::new(VIEW_GEOMETRY);
    for index in 0..names.len() {
        let x = f32::from(u16::try_from(index).unwrap());
        lod.points.push(point([x, 0.0, 0.0]));
    }
    for (index, name) in names.iter().enumerate() {
        select(&mut lod, name, &[index], &[]);
    }
    lod
}

/// A vehicle as the game has it: a visual LOD with the selection of the axle, a Geometry LOD with the
/// property `class` = `vehicle` and `autocenter`, a Memory LOD with `pos center`, the four points of a
/// get-in and the axle `wheel_1_1_axis`, and a View Geometry LOD with the two seats.
fn car() -> P3D {
    let mut visual = triangles(1, 1);
    select(&mut visual, "wheel_1_1", &[0], &[]);
    let mut geometry = LOD::new(GEOMETRY);
    geometry.taggs.push(property(b"class", b"vehicle"));
    geometry.taggs.push(property(b"autocenter", b"0"));
    model(vec![
        visual,
        geometry,
        memory(&[
            CENTER,
            ("pos_driver", &[0.4]),
            ("pos_driver_dir", &[0.4]),
            ("pos_codriver", &[0.4]),
            ("pos_codriver_dir", &[0.4]),
            ("wheel_1_1_axis", &[0.0, 0.4]),
        ]),
        seats(&["seat_driver", "seat_codriver"]),
    ])
}

#[test]
fn a_whole_car_has_no_vehicle_finding() {
    let car = car();
    assert_eq!(car.check(&vehicle()), Vec::new());
    // The profile is the only source of these codes.
    assert_eq!(car.check(&CheckOptions::new()), Vec::new());
}

#[test]
fn the_profile_is_the_source_of_the_vehicle_codes() {
    let mut car = car();
    // Remove every name that the profile reads.
    car.lods[1].taggs.clear();
    car.lods[2] = memory(&[]);
    car.lods[3].taggs.clear();
    let found: Vec<(&str, Option<usize>)> = vehicle_findings(&car, &vehicle())
        .iter()
        .map(|finding| (finding.code, finding.lod))
        .collect();
    // The seat finding is about the model, so it comes first.
    assert_eq!(
        found,
        [
            ("model-vehicle-seat", None),
            ("model-vehicle-class", Some(1)),
            ("model-vehicle-get-in", Some(2)),
        ]
    );
    assert_eq!(vehicle_findings(&car, &CheckOptions::new()), Vec::new());
}

#[test]
fn a_profile_has_its_name() {
    for name in ["vehicle", "Vehicle", "VEHICLE"] {
        assert_eq!(Profile::from_name(name), Some(Profile::Vehicle), "{name}");
    }
    for name in ["boat", "vehicles", "", " vehicle"] {
        assert_eq!(Profile::from_name(name), None, "{name}");
    }
}

#[test]
fn the_geometry_lod_of_a_vehicle_says_its_class() {
    let with = |class: Option<&[u8]>| {
        let mut car = car();
        car.lods[1].taggs.retain(|tagg| tagg.name != "#Property#");
        if let Some(value) = class {
            car.lods[1].taggs.push(property(b"class", value));
        }
        vehicle_findings(&car, &vehicle())
    };
    for class in [None, Some(&b"House"[..]), Some(&b""[..])] {
        let findings = with(class);
        assert_eq!(findings.len(), 1, "{class:?}: {findings:?}");
        assert_eq!(findings[0].code, "model-vehicle-class");
        assert_eq!(findings[0].severity, Severity::Note);
        assert_eq!(findings[0].lod, Some(1));
        assert_eq!(
            findings[0].message,
            "the LOD has no property \"class\" = \"vehicle\""
        );
    }
    // The case of the name and the case of the value do not count.
    assert_eq!(with(Some(b"VEHICLE")), Vec::new());
    let mut car = car();
    car.lods[1].taggs.retain(|tagg| tagg.name != "#Property#");
    car.lods[1].taggs.push(property(b"Class", b"Vehicle"));
    assert_eq!(vehicle_findings(&car, &vehicle()), Vec::new());
}

#[test]
fn a_vehicle_without_the_points_of_a_get_in_names_them() {
    let mut car = car();
    car.lods[2] = memory(&[CENTER, ("pos_driver", &[0.4]), ("Pos_Codriver_Dir", &[0.4])]);
    let findings = vehicle_findings(&car, &vehicle());
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "model-vehicle-get-in");
    assert_eq!(findings[0].severity, Severity::Note);
    assert_eq!(findings[0].lod, Some(2));
    assert_eq!(
        findings[0].message,
        "the LOD has no point \"pos_driver_dir\", \"pos_codriver\""
    );
    // A point with its name in another case counts.
    car.lods[2] = memory(&[
        CENTER,
        ("Pos_Driver", &[0.4]),
        ("POS_DRIVER_DIR", &[0.4]),
        ("pos_codriver", &[0.4]),
        ("Pos_Codriver_Dir", &[0.4]),
    ]);
    assert_eq!(vehicle_findings(&car, &vehicle()), Vec::new());
    // A selection without a point is no point.
    car.lods[2] = memory(&[CENTER, ("pos_driver", &[])]);
    let findings = vehicle_findings(&car, &vehicle());
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(
        findings[0].message,
        "the LOD has no point \"pos_driver\", \"pos_driver_dir\", \"pos_codriver\", \"pos_codriver_dir\""
    );
}

/// A car without the selection `seat_codriver` in the View Geometry LOD.
fn car_without_codriver() -> P3D {
    let mut car = car();
    car.lods[3]
        .taggs
        .retain(|tagg| tagg.name != "seat_codriver");
    car
}

#[test]
fn a_seat_needs_a_point_in_a_view_geometry_or_in_the_geometry_lod() {
    let expected = "no selection \"seat_codriver\" in View Geometry or Geometry";
    // A point of the seat in the Geometry LOD counts, and its name in another case too.
    let mut car = car_without_codriver();
    car.lods[1].points.push(point([0.0, 0.4, 0.0]));
    select(&mut car.lods[1], "Seat_Codriver", &[0], &[]);
    assert_eq!(vehicle_findings(&car, &vehicle()), Vec::new());
    // A selection without a point counts not, and the finding is about the model.
    for empty in [true, false] {
        let mut car = car_without_codriver();
        if empty {
            select(&mut car.lods[3], "seat_codriver", &[], &[]);
        }
        let findings = vehicle_findings(&car, &vehicle());
        assert_eq!(findings.len(), 1, "empty {empty}: {findings:?}");
        assert_eq!(findings[0].code, "model-vehicle-seat");
        assert_eq!(findings[0].severity, Severity::Note);
        assert_eq!(findings[0].lod, None);
        assert_eq!(findings[0].lod_name, None);
        assert_eq!(findings[0].message, expected);
    }
}

#[test]
fn the_seat_finding_needs_a_view_geometry_or_a_geometry_lod() {
    let mut car = car();
    car.lods
        .retain(|lod| !matches!(lod.kind(), Some(LodKind::ViewGeometry | LodKind::Geometry)));
    let found: Vec<&str> = vehicle_findings(&car, &vehicle())
        .iter()
        .map(|finding| finding.code)
        .collect();
    assert!(!found.contains(&"model-vehicle-seat"), "{found:?}");
}

#[test]
fn a_seat_in_another_lod_of_the_kind_counts() {
    let mut car = car_without_codriver();
    car.lods.push(seats(&["seat_codriver"]));
    assert_eq!(vehicle_findings(&car, &vehicle()), Vec::new());
}

#[test]
fn one_finding_names_all_seats_that_are_missing() {
    let mut car = car();
    car.lods[3].taggs.clear();
    let findings = vehicle_findings(&car, &vehicle());
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(
        findings[0].message,
        "no selection \"seat_driver\", \"seat_codriver\" in View Geometry or Geometry"
    );
}

#[test]
fn a_wheel_axis_with_fewer_than_two_points_warns_with_the_profile() {
    let axis = |name: &str, heights: &[f32], options: &CheckOptions| {
        without_no_lod(model(vec![memory(&[CENTER, (name, heights)])]).check(options))
            .into_iter()
            .filter(|finding| finding.code == "model-axis-no-direction")
            .map(|finding| (finding.severity, finding.message))
            .collect::<Vec<_>>()
    };
    let few = "1 axis has fewer than two points";
    let one_point = [(
        Severity::Warning,
        format!("{few}; the first is \"wheel_1_1_axis\""),
    )];
    assert_eq!(axis("wheel_1_1_axis", &[0.0], &vehicle()), one_point);
    // A selection without a point has fewer than two points too.
    assert_eq!(axis("wheel_1_1_axis", &[], &vehicle()), one_point);
    assert_eq!(
        axis("wheel_1_1_axis", &[], &CheckOptions::new())[0].0,
        Severity::Note
    );
    // Without the profile it is a note.
    assert_eq!(
        axis("wheel_1_1_axis", &[0.0], &CheckOptions::new()),
        [(
            Severity::Note,
            format!("{few}; the first is \"wheel_1_1_axis\"")
        )]
    );
    // An axis of another name stays a note.
    assert_eq!(
        axis("door_axis", &[0.0], &vehicle()),
        [(Severity::Note, format!("{few}; the first is \"door_axis\""))]
    );
    // The name of a wheel axis is `wheel_<digits>_<digits>_axis`, without regard to case.
    for name in ["Wheel_1_1_Axis", "wheel_12_3_axis"] {
        let findings = axis(name, &[0.0], &vehicle());
        assert_eq!(findings.len(), 1, "{name}: {findings:?}");
        assert_eq!(findings[0].0, Severity::Warning, "{name}");
    }
    for name in [
        "wheel_axis",
        "wheel_1_axis",
        "wheel_1_1_2_axis",
        "wheel_a_1_axis",
        "wheel1_1_axis",
        "wheel__axis",
        "axle_1_1_axis",
    ] {
        let findings = axis(name, &[0.0], &vehicle());
        assert_eq!(findings.len(), 1, "{name}: {findings:?}");
        assert_eq!(findings[0].0, Severity::Note, "{name}");
    }
    // A wheel axis with two points at two places has a direction.
    assert_eq!(axis("wheel_1_1_axis", &[0.0, 0.4], &vehicle()), []);
    // No wheel axis is no finding.
    let findings = without_no_lod(model(vec![memory(&[CENTER])]).check(&vehicle()));
    let no_axis = findings
        .iter()
        .all(|finding| finding.code != "model-axis-no-direction");
    assert!(no_axis, "{findings:?}");
}

#[test]
fn a_memory_lod_has_one_note_and_two_warnings_at_most() {
    let findings = without_no_lod(
        model(vec![memory(&[
            CENTER,
            ("door_axis", &[0.0]),
            ("wheel_1_1_axis", &[0.0]),
            ("hatch_axis", &[0.0, 0.0]),
        ])])
        .check(&vehicle()),
    );
    let found: Vec<(Severity, &str)> = findings
        .iter()
        .filter(|finding| finding.code == "model-axis-no-direction")
        .map(|finding| (finding.severity, finding.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                Severity::Note,
                "1 axis has fewer than two points; the first is \"door_axis\""
            ),
            (
                Severity::Warning,
                "1 axis has fewer than two points; the first is \"wheel_1_1_axis\""
            ),
            (
                Severity::Warning,
                "1 axis has all points at one place; the first is \"hatch_axis\""
            ),
        ]
    );
}

/// The findings of a check of a model with this one LOD and this vertex budget, without the
/// finding about the LODs that the model has not.
fn budget(lod: LOD, vertex_budget: usize) -> Vec<Finding> {
    let mut options = CheckOptions::new();
    options.vertex_budget = vertex_budget;
    without_no_lod(model(vec![lod]).check(&options))
}

/// The findings of the code `model-vertex-budget` of a check of this LOD with this budget.
fn budget_findings(lod: LOD, vertex_budget: usize) -> Vec<Finding> {
    budget(lod, vertex_budget)
        .into_iter()
        .filter(|finding| finding.code == "model-vertex-budget")
        .collect()
}

#[test]
fn a_visual_lod_above_the_vertex_budget_is_an_error() {
    // The box has 8 points and 6 quads: 8 vertices, because a vertex is a point with a normal and
    // a UV, and the quads use 24 of them.
    assert_eq!(budget_findings(boxed(1.0), 8), []);
    let finding = one_of(budget_findings(boxed(1.0), 7));
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(
        finding.message,
        "the LOD has 8 distinct vertices (point, normal and UV), more than 7"
    );
    // The default budget is 65535, so no model of the tests is above it.
    assert_eq!(budget_findings(boxed(1.0), 65_535), []);
}

/// The only finding of a list.
fn one_of(mut findings: Vec<Finding>) -> Finding {
    assert_eq!(findings.len(), 1, "{findings:?}");
    findings.remove(0)
}

#[test]
fn a_collision_lod_and_a_shadow_volume_have_no_vertex_budget() {
    for resolution in [GEOMETRY, VIEW_GEOMETRY, FIRE_GEOMETRY, 1.0e4] {
        let mut lod = boxed(resolution);
        select_all(&mut lod, "Component01");
        assert_eq!(budget_findings(lod, 0), [], "{resolution}");
    }
}

#[test]
fn a_proxy_triangle_does_not_count_for_the_vertex_budget() {
    let mut lod = boxed(1.0);
    // The three points of the proxy make 11 vertices without the rule for a proxy triangle.
    add_proxy(&mut lod, "proxy:dz\\a.001");
    assert_eq!(budget_findings(lod, 8), []);
}

/// A visual LOD with two triangles that share the point 0 and its UV `-0.0` and `0.0`.
fn negative_zero_uv() -> LOD {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, 0.0));
    lod.points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ]
    .map(point)
    .into();
    for (corners, u) in [([0, 1, 2], -0.0f32), ([0, 3, 2], 0.0f32)] {
        let mut face = Face::new();
        face.material = "m.rvmat".into();
        face.vertices = corners
            .iter()
            .enumerate()
            .map(|(index, &corner)| {
                let mut vertex = Vertex::new();
                vertex.point_index = u32::try_from(corner).unwrap();
                if index == 0 {
                    vertex.uv = (u, 0.0);
                }
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    lod
}

#[test]
fn a_negative_zero_and_a_zero_uv_are_the_same_vertex() {
    // 4 points: the point 0 counts one time, also with its two UVs `-0.0` and `0.0`.
    assert_eq!(budget_findings(negative_zero_uv(), 4), []);
    let finding = one_of(budget_findings(negative_zero_uv(), 3));
    assert_eq!(
        finding.message,
        "the LOD has 4 distinct vertices (point, normal and UV), more than 3"
    );
}

#[test]
fn a_vertex_budget_is_the_point_and_the_normal_and_the_uv() {
    let mut lod = boxed(1.0);
    // A second normal for the point 0 of the first face makes a new vertex.
    lod.face_normals.push((0.0, 1.0, 0.0));
    lod.faces[0].vertices[0].normal_index = 1;
    assert_eq!(budget_findings(lod.clone(), 9), []);
    let finding = one_of(budget_findings(lod, 8));
    assert_eq!(
        finding.message,
        "the LOD has 9 distinct vertices (point, normal and UV), more than 8"
    );
}

/// The wheel slots of this config text.
fn wheel_slots(text: &str) -> Vec<String> {
    let config = Config::from_string(text.to_string(), None, &[], &mut Warnings::new()).unwrap();
    wheel_slots_from_config(&config)
}

/// A config with the slots `wheel_1_1` and `wheel_1_2` and a vehicle that uses them.
const VEHICLE_CONFIG: &str = r#"
class CfgSlots {
    class Slot_Wheel_1_1 {
        name = "wheel_1_1";
        selection = "wheel_1_1";
    };
    class Slot_Wheel_1_2 {
        name = "wheel_1_2";
        selection = "wheel_1_2";
    };
    class Slot_Unknown {
        name = "unknown";
        selection = "unknown";
    };
};
class CfgVehicles {
    class Car {
        class SimulationModule {
            class Axles {
                class Front {
                    class Left {
                        inventorySlot = "wheel_1_1";
                    };
                    class Right {
                        inventorySlot[] = {"wheel_1_2"};
                    };
                };
            };
        };
    };
};
"#;

#[test]
fn the_wheel_slots_of_a_config_are_the_selections_of_cfgslots() {
    assert_eq!(wheel_slots(VEHICLE_CONFIG), ["wheel_1_1", "wheel_1_2"]);
}

#[test]
fn a_wheel_slot_is_found_without_regard_to_case_and_one_time() {
    let text = r#"
class CfgSlots {
    class SlotFrontLeft {
        Name = "WHEEL_1_1";
        Selection = "wheel_1_1";
    };
};
class CfgVehicles {
    class Car {
        class SimulationModule {
            class Axles {
                class Front {
                    class Left {
                        InventorySlot = "wheel_1_1";
                    };
                    class Far {
                        inventorySlot = "Wheel_1_1";
                    };
                };
            };
        };
    };
};
"#;
    assert_eq!(wheel_slots(text), ["wheel_1_1"]);
}

#[test]
fn an_inventory_slot_outside_axles_and_a_slot_without_a_selection_do_not_count() {
    let text = r#"
class CfgSlots {
    class SlotA {
        name = "wheel_1_1";
        selection = "wheel_1_1";
    };
    class SlotB {
        name = "wheel_1_2";
    };
    class SlotC {
        name = "wheel_1_3";
        selection = "";
    };
};
class CfgVehicles {
    class Car {
        class SimulationModule {
            class Axles {
                class Front {
                    class Left {
                        inventorySlot = "wheel_1_1";
                        inventorySlot = "wheel_1_2";
                        inventorySlot = "wheel_1_3";
                    };
                };
            };
            class Seats {
                class Driver {
                    inventorySlot = "wheel_1_1";
                };
            };
        };
    };
};
"#;
    assert_eq!(wheel_slots(text), ["wheel_1_1"]);
}

#[test]
fn a_config_without_cfgslots_has_no_wheel_slot() {
    let text = r#"
class CfgVehicles {
    class Car {
        class SimulationModule {
            class Axles {
                class Front {
                    class Left {
                        inventorySlot = "wheel_1_1";
                    };
                };
            };
        };
    };
};
"#;
    assert_eq!(wheel_slots(text), Vec::<String>::new());
    assert_eq!(wheel_slots(""), Vec::<String>::new());
}

/// A Fire Geometry LOD with a box in the component `Component01` and in `selection`, when that
/// name is not empty.
fn fire_geometry(selection: &str) -> LOD {
    let mut lod = boxed(FIRE_GEOMETRY);
    select_all(&mut lod, "Component01");
    if !selection.is_empty() {
        select_all(&mut lod, selection);
    }
    lod
}

/// The findings of the code `model-vehicle-wheel-slot` of a model with these Fire Geometry
/// selections and these wheel slots.
fn wheel_slot_findings(selections: &[&str], slots: &[&str]) -> Vec<Finding> {
    let mut options = vehicle();
    options.wheel_slots = slots.iter().map(ToString::to_string).collect();
    let lods = selections.iter().map(|name| fire_geometry(name)).collect();
    model(lods)
        .check(&options)
        .into_iter()
        .filter(|finding| finding.code == "model-vehicle-wheel-slot")
        .collect()
}

#[test]
fn a_wheel_slot_without_a_fire_geometry_face_is_an_error() {
    assert_eq!(wheel_slot_findings(&["wheel_1_1"], &["wheel_1_1"]), []);
    let finding = one_of(wheel_slot_findings(
        &["wheel_1_1"],
        &["wheel_1_1", "wheel_1_2"],
    ));
    assert_eq!(finding.severity, Severity::Error);
    assert_eq!(finding.lod, None);
    assert_eq!(
        finding.message,
        "no Fire Geometry selection with a face for wheel slot \"wheel_1_2\""
    );
    let finding = one_of(wheel_slot_findings(&[], &["wheel_1_1", "wheel_1_2"]));
    assert_eq!(
        finding.message,
        "no Fire Geometry selection with a face for wheel slot \"wheel_1_1\", \"wheel_1_2\""
    );
}

#[test]
fn a_wheel_slot_without_a_face_in_fire_geometry_is_an_error() {
    // The selection has the points of the box and no face.
    let mut lod = boxed(FIRE_GEOMETRY);
    select_all(&mut lod, "Component01");
    let points: Vec<usize> = (0..8).collect();
    select(&mut lod, "wheel_1_1", &points, &[]);
    let mut options = vehicle();
    options.wheel_slots = vec!["wheel_1_1".to_string()];
    let findings: Vec<Finding> = model(vec![lod])
        .check(&options)
        .into_iter()
        .filter(|finding| finding.code == "model-vehicle-wheel-slot")
        .collect();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].severity, Severity::Error);
}

#[test]
fn a_wheel_slot_needs_a_face_in_a_fire_geometry_lod_and_has_no_finding_else() {
    // The face of the selection is in a Geometry LOD, and that does not count.
    let mut lod = boxed(GEOMETRY);
    select_all(&mut lod, "Component01");
    select_all(&mut lod, "wheel_1_1");
    let mut options = vehicle();
    options.wheel_slots = vec!["wheel_1_1".to_string()];
    let found = model(vec![lod]).check(&options);
    assert!(
        found
            .iter()
            .any(|finding| finding.code == "model-vehicle-wheel-slot"),
        "{found:?}"
    );
    // Without the profile the rule has no finding.
    options.profile = None;
    let found = model(vec![fire_geometry("")]).check(&options);
    assert!(
        found
            .iter()
            .all(|finding| finding.code != "model-vehicle-wheel-slot"),
        "{found:?}"
    );
    // Without a wheel slot the rule has no finding.
    options.profile = Some(Profile::Vehicle);
    options.wheel_slots.clear();
    let found = model(vec![fire_geometry("")]).check(&options);
    assert!(
        found
            .iter()
            .all(|finding| finding.code != "model-vehicle-wheel-slot"),
        "{found:?}"
    );
}
