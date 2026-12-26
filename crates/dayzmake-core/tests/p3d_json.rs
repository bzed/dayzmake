//! The JSON form of MLOD models.
#![cfg(feature = "p3d-json")]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test helpers; the allow-in-tests settings only cover #[test] functions"
)]

use std::fmt::Write as _;
use std::io::ErrorKind;

use dayzmake_core::p3d::json::{ExportOptions, MAX_JSON_BYTES, from_json, to_json, to_json_with};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, TagData, Tagg, Vertex, Weights};
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use serde_json::{Value, json};

fn bytes(model: &P3D) -> Vec<u8> {
    let mut out = Vec::new();
    model.write(&mut out).expect("the model is written");
    out
}

fn assert_round_trip(model: &P3D) {
    let text = to_json(model).expect("to JSON");
    let back = from_json(&text).expect("from JSON");
    assert_eq!(bytes(&back), bytes(model));
    assert_eq!(to_json(&back).expect("to JSON again"), text);
}

fn tag(name: &str, data: &TagData) -> Tagg {
    Tagg::new(1, name, data.encode().expect("encode"))
}

/// A LOD with 3 points, one normal and one triangle.
fn triangle() -> LOD {
    let mut lod = LOD::new(1.0);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.points[1].coords.0 = 1.0;
    lod.points[2].coords.1 = 1.0;
    lod.face_normals = vec![(0.0, 0.0, -1.0)];
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    face.vertices[1].uv = (1.0, 0.0);
    face.vertices[2].uv = (0.0, 1.0);
    lod.faces.push(face);
    lod
}

fn model(lod: LOD) -> P3D {
    let mut model = P3D::new(257);
    model.lods.push(lod);
    model
}

/// Each tag kind, an inactive tag, bytes after the NUL of a property and values that are not
/// finite.
fn every_kind() -> P3D {
    let nan = f32::from_bits(0x7fc0_1234);
    let mut lod = triangle();
    lod.flags = 7;
    lod.points[0].coords = (nan, f32::INFINITY, -0.0);
    lod.points[0].flags = u32::MAX;
    lod.face_normals[0].1 = f32::NEG_INFINITY;
    lod.faces[0].vertices[0].uv = (nan, -0.0);
    lod.faces[0].flags = 16;
    lod.faces[0].texture = "a\\b_co.paa".to_string();
    lod.faces[0].material = "a\\\"q\n.rvmat".to_string();
    let mut spare = Vertex::new();
    spare.point_index = 99;
    spare.uv = (nan, 0.5);
    lod.faces[0].spare_vertex = Some(spare);
    let mut quad = lod.faces[0].clone();
    quad.vertices.push(Vertex::new());
    quad.spare_vertex = None;
    lod.faces.push(quad);

    let mut garbage = TagData::Property {
        name: "a".into(),
        value: "b".into(),
    }
    .encode()
    .expect("encode");
    garbage[100] = 7;
    let weights = TagData::Weights(Weights::new(vec![0, 1, 255], vec![2, 0]));
    lod.taggs = vec![
        tag(
            "#Property#",
            &TagData::Property {
                name: "autocenter".into(),
                value: "0".into(),
            },
        ),
        Tagg::new(1, "#Property#", garbage),
        Tagg::new(1, "#Property#", vec![0xff; 128]),
        tag("#Mass#", &TagData::Mass(vec![1.5, nan, -0.0])),
        tag("#SharpEdges#", &TagData::SharpEdges(vec![[0, 1], [9, 9]])),
        tag(
            "#UVSet#",
            &TagData::UvSet {
                id: 3,
                uvs: vec![(nan, 1.0); 7],
            },
        ),
        tag(
            "#Animation#",
            &TagData::Animation {
                time: f32::INFINITY,
                points: vec![(0.0, nan, 1.0); 3],
            },
        ),
        tag("Component01", &weights),
        tag("", &weights),
        tag("#Selected#", &weights),
        tag("#Lock#", &weights),
        tag("#Hide#", &weights),
        Tagg::new(1, "#X#", vec![0, 255]),
        Tagg::new(0, "gone", vec![1, 2, 3]),
        Tagg::new(0, "#Mass#", vec![]),
        Tagg::new(2, "Component02", vec![1; 5]),
        Tagg::new(1, "#Mass#", vec![1, 2]),
    ];
    let mut model = model(lod);
    let mut memory = LOD::new(1.0e15);
    memory.resolution = nan;
    memory.version_major = 1;
    memory.version_minor = 2;
    model.lods.push(memory);
    model
}

#[test]
fn the_round_trip_gives_the_same_bytes() {
    for path in [
        "mlod/small.p3d",
        "bi/binarize/t21/model.p3d",
        "bi/binarize/proxy/t22/model.p3d",
    ] {
        let data = std::fs::read(format!(
            "{}/../../tests/fixtures/{path}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect(path);
        let model = P3D::read(&mut &data[..]).expect(path);
        let back = from_json(&to_json(&model).expect(path)).expect(path);
        assert_eq!(bytes(&back), data, "{path}");
    }
    assert_round_trip(&every_kind());
    assert_round_trip(&P3D::new(0));
}

/// [`every_kind`] with a third LOD.
fn three_lods() -> P3D {
    let mut model = every_kind();
    model.lods.push(LOD::new(1.0e15));
    model
}

#[test]
fn a_partial_export_is_marked() {
    let model = three_lods();
    let full: Value = serde_json::from_str(&to_json(&model).expect("to JSON")).expect("JSON");

    let mut options = ExportOptions::new();
    options.lods = Some(vec![2, 0]);
    let text = to_json_with(&model, &options).expect("to JSON");
    assert!(
        text.starts_with(
            "{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"partial\":true,\"lods\":["
        ),
        "{text}"
    );
    // The LODs go in the order of the file, each with its index in front.
    assert!(text.contains("{\"index\":0,\"resolution\":"), "{text}");
    assert!(text.contains("{\"index\":2,\"resolution\":"), "{text}");
    let value: Value = serde_json::from_str(&text).expect("JSON");
    let lods = value["lods"].as_array().expect("LODs");
    assert_eq!(lods.len(), 2);
    for (lod, index) in lods.iter().zip([0, 2]) {
        let mut wanted = full["lods"][index].clone();
        wanted
            .as_object_mut()
            .expect("a LOD is an object")
            .insert("index".to_string(), json!(index));
        assert_eq!(*lod, wanted, "LOD {index}");
    }

    // A proxy that is left out is a partial export too, with all LODs.
    let mut options = ExportOptions::new();
    options.proxies = false;
    let text = to_json_with(&model, &options).expect("to JSON");
    assert!(text.contains("\"partial\":true,"), "{text}");
    let value: Value = serde_json::from_str(&text).expect("JSON");
    let lods = value["lods"].as_array().expect("LODs");
    assert_eq!(lods.len(), model.lods.len());
    for (index, lod) in lods.iter().enumerate() {
        assert_eq!(lod["index"], index);
    }

    // Without a LOD the text has none.
    options.lods = Some(Vec::new());
    let text = to_json_with(&model, &options).expect("to JSON");
    assert_eq!(
        text,
        "{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"partial\":true,\"lods\":[]}\n"
    );

    // An index that the model has not is an error of the caller.
    options.lods = Some(vec![3]);
    let error = to_json_with(&model, &options).expect_err("no LOD 3");
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
}

#[test]
fn a_full_export_has_the_same_text() {
    let model = three_lods();
    let text = to_json(&model).expect("to JSON");
    for options in [ExportOptions::new(), ExportOptions::default()] {
        assert_eq!(to_json_with(&model, &options).expect("to JSON"), text);
    }
    assert!(
        !text.contains("\"partial\"") && !text.contains("\"index\""),
        "{text}"
    );
}

#[test]
fn import_refuses_a_partial_export() {
    let model = three_lods();
    let mut options = ExportOptions::new();
    options.lods = Some(vec![0]);
    let text = to_json_with(&model, &options).expect("to JSON");
    let error = from_json(&text).expect_err("a partial export");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(
        error
            .to_string()
            .contains("this is a partial export; import needs an export with all LODs and proxies"),
        "{error}"
    );

    // `false` and an index are accepted, and import ignores the index.
    let full = to_json(&model).expect("to JSON");
    let text = full
        .replace("\"version\":257,", "\"version\":257,\"partial\":false,")
        .replace("{\"resolution\":", "{\"index\":0,\"resolution\":");
    assert_eq!(bytes(&from_json(&text).expect("from JSON")), bytes(&model));

    // Only a boolean is a partial export.
    let text = full.replace("\"version\":257,", "\"version\":257,\"partial\":1,");
    let error = from_json(&text).expect_err("partial is not a boolean");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(!error.to_string().contains("partial export"), "{error}");
}

#[test]
fn a_tag_is_typed_only_if_its_form_gives_the_same_bytes() {
    let text = to_json(&every_kind()).expect("to JSON");
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    let kinds: Vec<&str> = value["lods"][0]["tags"]
        .as_array()
        .expect("tags")
        .iter()
        .map(|tag| tag.as_object().expect("tag").keys().next().expect("kind"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        kinds,
        [
            "property",
            "raw",
            "raw",
            "mass",
            "sharp_edges",
            "uv_set",
            "animation",
            "selection",
            "selection",
            "selection",
            "selection",
            "selection",
            "raw",
            "raw",
            "raw",
            "raw",
            "raw"
        ]
    );
    assert_eq!(value["lods"][0]["points"][0][0], json!("0x7fc01234"));
    assert_eq!(value["lods"][0]["points"][0][1], json!("0x7f800000"));
}

#[test]
fn a_million_floats_keep_their_bits() {
    let mut rng = ChaCha8Rng::seed_from_u64(1);
    let mut masses: Vec<f32> = vec![
        0.0,
        -0.0,
        f32::MIN,
        f32::MAX,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::EPSILON,
        // the shortest form of this value is wrong if it is parsed as `f64` first
        f32::from_bits(0x15ae_43fd),
    ];
    while masses.len() < 1_000_000 {
        masses.push(f32::from_bits(rng.next_u32()));
    }
    let mut lod = LOD::new(1.0);
    lod.points = vec![Point::new(); masses.len()];
    lod.taggs = vec![tag("#Mass#", &TagData::Mass(masses))];
    assert_round_trip(&model(lod));
}

/// The example of the documentation.
fn example() -> Value {
    json!({"format": "dayzmake-mlod", "format_version": 1, "version": 257,
     "lods": [{"resolution": 1.0, "name": "Resolution 1", "version": [28, 256], "flags": 0,
       "points": [[0.0, 0.0, 0.0, 0], [1.0, 0.0, 0.0, 0], [0.0, 1.0, 0.0, 0]], "normals": [[0.0, 0.0, -1.0]],
       "faces": [{"corners": [[0, 0, 0.0, 0.0], [1, 0, 1.0, 0.0], [2, 0, 0.0, 1.0]], "flags": 0, "texture": "", "material": "", "spare": null}],
       "tags": [{"property": ["autocenter", "0"]}, {"mass": [1.0, 1.0, 1.0]}, {"sharp_edges": [[0, 1]]},
                {"uv_set": {"id": 0, "uvs": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]}},
                {"animation": {"time": 0.0, "points": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]}},
                {"selection": {"name": "Component01", "points": [[0, 1]], "faces": [[0, 1]]}},
                {"raw": {"name": "#X#", "active": 1, "hex": "00ff"}}]}]})
}

#[test]
fn the_json_has_the_documented_shape() {
    let mut model = from_json(&example().to_string()).expect("the example");
    let text = to_json(&model).expect("to JSON");
    assert_eq!(
        serde_json::from_str::<Value>(&text).expect("JSON"),
        example()
    );

    model.lods.push(triangle());
    model.lods.push(triangle());
    let text = to_json(&model).expect("to JSON");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5, "{text}");
    for line in &lines[1..4] {
        let lod: Value = serde_json::from_str(line.trim_end_matches(',')).expect("one LOD");
        assert!(lod["points"].is_array(), "{line}");
    }
    assert!(text.ends_with("]}\n"));
}

#[test]
fn name_and_spare_can_be_missing() {
    let mut value = example();
    value["lods"][0]
        .as_object_mut()
        .expect("LOD")
        .remove("name");
    value["lods"][0]["faces"][0]
        .as_object_mut()
        .expect("face")
        .remove("spare");
    let model = from_json(&value.to_string()).expect("from JSON");
    assert_eq!(model.lods[0].faces[0].spare_vertex, None);
}

/// The error of the example after `edit`.
fn refused(edit: impl FnOnce(&mut Value)) -> String {
    let mut value = example();
    edit(&mut value);
    error_of(&value.to_string())
}

fn error_of(text: &str) -> String {
    let error = from_json(text).expect_err(text.get(..200).unwrap_or(text));
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    error.to_string()
}

#[track_caller]
fn assert_has(message: &str, part: &str) {
    assert!(message.contains(part), "no \"{part}\" in: {message}");
}

#[test]
fn text_that_is_not_the_format_is_an_error() {
    assert_has(&error_of(""), "line 1");
    assert_has(&error_of("{}"), "missing field `format`");
    assert_has(
        &error_of("[\"dayzmake-mlod\", 1, 257, []]"),
        "expected an object",
    );
    assert_has(&error_of(&format!("{} x", example())), "trailing");
    assert_has(&refused(|v| v["format"] = json!("other")), "format");
    assert_has(
        &refused(|v| v["format_version"] = json!(2)),
        "format_version 2",
    );
}

#[test]
fn unknown_and_missing_fields_are_errors() {
    for place in [
        "",
        "/lods/0",
        "/lods/0/faces/0",
        "/lods/0/tags/3/uv_set",
        "/lods/0/tags/4/animation",
        "/lods/0/tags/5/selection",
        "/lods/0/tags/6/raw",
    ] {
        let message = refused(|v| v.pointer_mut(place).expect(place)["extra"] = json!(1));
        assert_has(&message, "unknown field `extra`");
        assert_has(&message, "line 1");
    }
    assert_has(
        &refused(|v| v["lods"][0]["tags"][0] = json!({"other": 1})),
        "unknown variant `other`",
    );
    assert_has(
        &refused(|v| {
            v["lods"][0].as_object_mut().expect("LOD").remove("flags");
        }),
        "missing field `flags`",
    );
    assert_has(
        &refused(|v| v["lods"][0]["points"][0] = json!([0, 0, 0, 0, 0])),
        "line 1",
    );
}

#[test]
fn numbers_that_are_not_valid_are_errors() {
    for bad in [
        json!(true),
        json!([1.0]),
        json!(null),
        json!("NaN"),
        json!("0x7fc000"),
        json!("0x+fc00000"),
        json!("0x7fc0000g"),
        // finite
        json!("0x3f800000"),
    ] {
        let message = refused(|v| v["lods"][0]["points"][0][0] = bad.clone());
        assert_has(&message, "number");
        assert_has(&message, "line 1");
    }
}

#[test]
fn the_bits_of_a_number_can_have_json_escapes() {
    let text = example().to_string().replace(
        "\"resolution\":1.0",
        "\"resolution\":\"\\u0030x7fc0000\\u0030\"",
    );
    assert!(text.contains(r"\u0030x7fc"), "{text}");
    let model = from_json(&text).expect("escaped");
    assert_eq!(model.lods[0].resolution.to_bits(), 0x7fc0_0000);

    let long = format!("0x7fc00000{}", "0".repeat(1 << 20));
    let message = refused(|v| v["lods"][0]["points"][0][0] = json!(long));
    assert_has(&message, "number");
}

#[test]
fn a_number_too_large_for_f32_is_an_error() {
    let text = example()
        .to_string()
        .replace("\"resolution\":1.0", "\"resolution\":1e39");
    assert_has(&error_of(&text), "number");
}

#[test]
fn wrong_counts_and_indices_are_errors() {
    let set = |tag: usize, path: &str, value: Value| {
        refused(|v| {
            *v["lods"][0]["tags"][tag]
                .pointer_mut(path)
                .expect("the path") = value;
        })
    };
    assert_has(&set(1, "/mass", json!([1.0])), "LOD 0: tag 1: ");
    assert_has(&set(3, "/uv_set/uvs", json!([])), "LOD 0: tag 3: ");
    assert_has(&set(4, "/animation/points", json!([])), "LOD 0: tag 4: ");
    assert_has(&set(5, "/selection/points", json!([[3, 1]])), "index 3");
    assert_has(&set(5, "/selection/faces", json!([[1, 1]])), "index 1");
    assert_has(
        &set(5, "/selection/points", json!([[0, 1], [0, 2]])),
        "twice",
    );
    assert_has(&set(5, "/selection/points", json!([[0, 256]])), "line 1");
    assert_has(&set(5, "/selection/name", json!("#Mass#")), "#Mass#");
    assert_has(&set(0, "/property/0", json!("x".repeat(64))), "63 bytes");
    for hex in ["0", "0g", "+1"] {
        assert_has(&set(6, "/raw/hex", json!(hex)), "hex");
    }
}

#[test]
fn a_model_that_write_refuses_is_an_error() {
    assert_has(
        &refused(|v| v["lods"][0]["faces"][0]["corners"][0][0] = json!(3)),
        "point index 3",
    );
    assert_has(
        &refused(|v| v["lods"][0]["faces"][0]["corners"][0][1] = json!(1)),
        "normal index 1",
    );
    assert_has(
        &refused(|v| {
            v["lods"][0]["faces"][0]["corners"] = json!([[0, 0, 0, 0]]);
            v["lods"][0]["tags"] = json!([]);
        }),
        "1 vertices",
    );
    assert_has(
        &refused(|v| v["lods"][0]["faces"][0]["texture"] = json!("a\u{0}b")),
        "NUL",
    );
    assert_has(
        &refused(|v| v["lods"][0]["tags"][6]["raw"]["name"] = json!("#EndOfFile#")),
        "#EndOfFile#",
    );
    assert_has(
        &refused(|v| v["lods"][0]["tags"][6]["raw"]["name"] = json!("short")),
        "selection",
    );

    let mut bad = model(triangle());
    bad.lods[0].faces[0].vertices[0].point_index = 3;
    let error = to_json(&bad).expect_err("to_json");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_has(&error.to_string(), "point index 3");
}

#[test]
fn hostile_text_gives_a_short_and_safe_message() {
    let message = refused(|v| v[format!("\u{1b}{}", "x".repeat(100_000))] = json!(1));
    assert!(message.len() < 600, "{}", message.len());
    assert!(!message.contains('\u{1b}'), "{message}");
    assert_has(&message, "line 1");

    let deep = "[".repeat(1_000_000);
    error_of(&deep);
    error_of(&format!(
        "{{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":{deep}"
    ));
    let closed = format!("{deep}{}", "]".repeat(1_000_000));
    error_of(
        &example()
            .to_string()
            .replace("\"resolution\":1.0", &format!("\"resolution\":{closed}")),
    );
}

#[test]
fn a_later_format_version_is_named_also_with_new_fields() {
    let new_field = |v: &mut Value| {
        v["format_version"] = json!(2);
        v["new"] = json!([1]);
        v["lods"][0]["new"] = json!(1);
    };
    assert_has(&refused(new_field), "format_version 2 is not supported");
    assert_has(
        &refused(|v| {
            v["format"] = json!("other");
            v["new"] = json!(1);
        }),
        "the format is not",
    );
    assert_has(&refused(|v| v["new"] = json!(1)), "unknown field `new`");
}

#[test]
fn a_long_name_is_cut_in_the_messages() {
    let long = "x".repeat(100_000);
    let short = |message: String| assert!(message.len() < 600, "{}", message.len());
    // an index out of range, and a name that is not the name of a selection
    for name in [long.clone(), format!("#{long}")] {
        let selection = json!({"name": name, "points": [[9, 1]], "faces": []});
        short(refused(|v| {
            v["lods"][0]["tags"][5]["selection"] = selection;
        }));
    }
    // `write` refuses a selection of the wrong size and a NUL
    let raw = json!({"name": long, "active": 1, "hex": ""});
    short(refused(|v| {
        v["lods"][0]["tags"][6]["raw"] = raw;
    }));
    let texture = json!(format!("\0{long}"));
    short(refused(|v| {
        v["lods"][0]["faces"][0]["texture"] = texture;
    }));
}

#[test]
fn a_text_that_is_too_long_is_an_error_before_the_parse() {
    // zero bytes: the pages that are not written need no memory
    let text = String::from_utf8(vec![0; MAX_JSON_BYTES + 1]).expect("text");
    assert_has(&error_of(&text), "the text has more than");
}

/// A file of at most `bytes` of text with many times `item`: in the field `field` of one LOD, or
/// as LODs. The LOD has `points` in its other list of points.
fn flood(field: &str, points: &str, item: &str, bytes: usize) -> String {
    let mut text = String::with_capacity(bytes);
    text.push_str("{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"lods\":[");
    if field != "lods" {
        text.push_str("{\"resolution\":1,\"version\":[28,256],\"flags\":0,");
        for other in ["points", "normals", "faces", "tags"] {
            if other != field {
                let content = if other == "points" { points } else { "" };
                write!(text, "\"{other}\":[{content}],").expect("a string");
            }
        }
        write!(text, "\"{field}\":[").expect("a string");
    }
    let end = if field == "lods" { "]}" } else { "]}]}" };
    // each further item has a comma before it
    let more = (bytes - text.len() - end.len() - item.len()) / (item.len() + 1);
    text.push_str(item);
    for _ in 0..more {
        text.push(',');
        text.push_str(item);
    }
    text.push_str(end);
    assert!(text.len() <= bytes);
    text
}

/// The items that need the most memory for each byte of MLOD data.
const FLOODS: [(&str, &str, &str, &str, bool); 10] = [
    ("mass", "tags", "", "{\"mass\":[0]}", false),
    ("empty_mass", "tags", "", "{\"mass\":[]}", false),
    (
        "empty_raw",
        "tags",
        "",
        "{\"raw\":{\"name\":\"\",\"active\":0,\"hex\":\"\"}}",
        true,
    ),
    (
        "empty_selection",
        "tags",
        "",
        "{\"selection\":{\"name\":\"\",\"points\":[],\"faces\":[]}}",
        true,
    ),
    ("property", "tags", "", "{\"property\":[\"\",\"\"]}", false),
    (
        "lods",
        "lods",
        "",
        "{\"resolution\":1,\"version\":[1,1],\"flags\":0,\"points\":[],\"normals\":[],\"faces\":[],\"tags\":[]}",
        false,
    ),
    (
        "faces",
        "faces",
        "",
        "{\"corners\":[],\"flags\":0,\"texture\":\"\",\"material\":\"\"}",
        false,
    ),
    ("points", "points", "", "[0,0,0,0]", false),
    (
        "one_selection",
        "tags",
        "[0,0,0,0]",
        "{\"selection\":{\"name\":\"\",\"points\":[[0,1]],\"faces\":[]}}",
        true,
    ),
    (
        "one_raw",
        "tags",
        "[0,0,0,0]",
        "{\"raw\":{\"name\":\"a\",\"active\":0,\"hex\":\"00\"}}",
        true,
    ),
];

/// The peak of the address space of this process, from Linux.
fn peak() -> String {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("VmPeak") || line.starts_with("VmHWM"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Run one at a time, in a release build: `prlimit --as=4294967296 timeout 60 <test binary>
/// --ignored --exact flood_mass --nocapture`.
fn run_flood(case: &str) {
    // Without a limit, a fault here can use all memory of the machine.
    let limits = std::fs::read_to_string("/proc/self/limits").expect("the limits of the process");
    assert!(
        limits
            .lines()
            .any(|line| line.starts_with("Max address space") && !line.contains("unlimited")),
        "run this test under prlimit --as=4294967296"
    );
    let &(_, field, points, item, accepted) = FLOODS
        .iter()
        .find(|(name, ..)| *name == case)
        .expect("a case");
    // The largest text: more items than the budget of the model allows, where the text can.
    let text = flood(field, points, item, MAX_JSON_BYTES);
    let result = from_json(&text);
    let message = match &result {
        Ok(model) => format!("a model with {} LODs", model.lods.len()),
        Err(error) => error.to_string(),
    };
    #[expect(
        clippy::print_stdout,
        reason = "the measured peak is the output of the test"
    )]
    {
        println!("{case}: text {} bytes, {}, {message}", text.len(), peak());
    }
    assert_eq!(result.is_ok(), accepted, "{message}");
    assert!(accepted || message.contains("bytes as MLOD"), "{message}");
}

macro_rules! flood_tests {
    ($($test:ident: $case:literal,)*) => {
        $(
            #[test]
            #[ignore = "needs prlimit and 3 GB of memory"]
            fn $test() {
                run_flood($case);
            }
        )*
    };
}

flood_tests! {
    flood_mass: "mass",
    flood_empty_mass: "empty_mass",
    flood_empty_raw: "empty_raw",
    flood_empty_selection: "empty_selection",
    flood_property: "property",
    flood_lods: "lods",
    flood_faces: "faces",
    flood_points: "points",
    flood_one_selection: "one_selection",
    flood_one_raw: "one_raw",
}

/// A LOD with many points and selections without an entry.
fn empty_selections(points: usize, selections: usize) -> String {
    let points = vec!["[0,0,0,0]"; points].join(",");
    let mut tags = String::new();
    for index in 0..selections {
        let comma = if index == 0 { "" } else { "," };
        write!(
            tags,
            "{comma}{{\"selection\":{{\"name\":\"s\",\"points\":[],\"faces\":[]}}}}"
        )
        .expect("a string");
    }
    format!(
        "{{\"resolution\":1,\"version\":[28,256],\"flags\":0,\"points\":[{points}],\
         \"normals\":[],\"faces\":[],\"tags\":[{tags}]}}"
    )
}

#[test]
fn many_empty_selections_on_many_points_are_an_error() {
    let file = |lods: &str| {
        format!(
            "{{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"lods\":[{lods}]}}"
        )
    };
    // 10 GB of selection bytes in one LOD
    let one = empty_selections(100_000, 100_000);
    assert_has(&error_of(&file(&one)), "bytes");
    // each LOD is below the limit of 256 MiB, the two together are not
    let half = empty_selections(100_000, 1_500);
    assert_has(&error_of(&file(&format!("{half},{half}"))), "bytes");
}
