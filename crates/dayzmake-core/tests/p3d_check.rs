//! The check of MLOD models.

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
            "model-inconsistent",
            "model-long-property",
            "model-mass-outside-geometry",
            "model-no-autocenter",
            "model-normals-budget",
            "model-unknown-lod",
        ]
    );
}
