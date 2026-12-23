//! The `index` feature: the search of the model catalogue.
#![cfg(feature = "index")]
#![expect(clippy::unwrap_used, reason = "tests; a failure is the point")]

use dayzmake_core::index::catalogue::CatalogueEntry;
use dayzmake_core::index::find::{Found, Query, find, parse_size};
use serde_json::{Value, json};

/// An entry of the catalogue; `class` is empty for a model without a class.
fn entry(class: &str, display: &str, description: &str, model: &str) -> CatalogueEntry {
    from_json(json!({
        "class": (!class.is_empty()).then_some(class),
        "display_name": display,
        "description": description,
        "model": model,
        "source": "vanilla",
        "placeable": true,
        "tags": [],
        "start_values": {},
        "measurement": measured([1.0, 1.0, 1.0]),
        "whole": whole(&measured([1.0, 1.0, 1.0])),
    }))
}

fn from_json(value: Value) -> CatalogueEntry {
    serde_json::from_value(value).unwrap()
}

fn measured(size: [f32; 3]) -> Value {
    json!({"Ok": {"visual": {"min": [0.0, 0.0, 0.0], "max": size}, "collision": null, "ground": null}})
}

/// The whole object of a model without parts and with this measurement.
fn whole(measurement: &Value) -> Value {
    let measurement = measurement
        .get("Ok")
        .cloned()
        .unwrap_or_else(|| json!({"visual": null, "collision": null, "ground": null}));
    json!({"measurement": measurement, "left_out": [], "cut": false})
}

/// `entry` with the measurement replaced, of a model without parts.
fn with_measurement(entry: &CatalogueEntry, measurement: Value) -> CatalogueEntry {
    let entry = with(entry, "whole", whole(&measurement));
    with(&entry, "measurement", measurement)
}

/// `entry` with the field `name` replaced.
fn with(entry: &CatalogueEntry, name: &str, value: Value) -> CatalogueEntry {
    let mut json = serde_json::to_value(entry).unwrap();
    json.as_object_mut()
        .unwrap()
        .insert(name.to_string(), value);
    from_json(json)
}

fn sized(class: &str, size: [f32; 3]) -> CatalogueEntry {
    with_measurement(&entry(class, "", "", "a\\b.p3d"), measured(size))
}

fn words(words: &[&str]) -> Query {
    let mut query = Query::default();
    query.words = words.iter().map(ToString::to_string).collect();
    query
}

fn regex(pattern: &str) -> Query {
    let mut query = Query::default();
    query.regex = Some(pattern.to_string());
    query
}

fn size(min: &str, max: &str) -> Query {
    let mut query = Query::default();
    if !min.is_empty() {
        query.min_size = parse_size(min).unwrap();
    }
    if !max.is_empty() {
        query.max_size = parse_size(max).unwrap();
    }
    query
}

/// The name of each hit: the class, or the model without one.
fn names<'a>(found: &Found<'a>) -> Vec<&'a str> {
    found
        .hits
        .iter()
        .map(|entry| entry.class.as_deref().unwrap_or(&entry.model))
        .collect()
}

fn search<'a>(entries: &'a [CatalogueEntry], query: &Query) -> Vec<&'a str> {
    names(&find(entries, query).unwrap())
}

#[test]
fn all_words_must_match_somewhere() {
    let entries = [
        entry("CfgVehicles/A", "", "A red one.", "dz\\walls\\x.p3d"),
        entry("CfgVehicles/B", "", "A blue one.", "dz\\walls\\x.p3d"),
    ];
    assert_eq!(
        search(&entries, &words(&["walls", "red"])),
        ["CfgVehicles/A"]
    );
    assert_eq!(
        search(&entries, &words(&["walls", "green"])),
        [] as [&str; 0]
    );
    let mut both = words(&["walls"]);
    both.regex = Some("bl.e".to_string());
    assert_eq!(search(&entries, &both), ["CfgVehicles/B"]);
}

#[test]
fn words_ignore_case_and_match_parts() {
    let tagged = with(
        &entry(
            "CfgVehicles/Land_Gate",
            "Ähre Tor",
            "",
            "DZ\\Structures\\Walls\\Gate_Wood.p3d",
        ),
        "tags",
        json!(["house"]),
    );
    let entries = [tagged];
    for word in [
        "land_g",
        "ähRE",
        "tructur",
        "ATE_WOO",
        "gate_wood.p3d",
        "ous",
        "structures/walls",
        "Structures\\Walls",
        "walls/gate",
    ] {
        assert_eq!(search(&entries, &words(&[word])).len(), 1, "{word}");
    }
    // the root of the class is not a text of the entry
    assert_eq!(search(&entries, &words(&["cfgveh"])), [] as [&str; 0]);
}

#[test]
fn a_regex_is_matched_against_each_text_alone() {
    let entries = [entry(
        "CfgVehicles/Land_Gate",
        "Wooden gate",
        "",
        "dz\\walls\\gate_wood.p3d",
    )];
    for pattern in [
        "^land_gate$",
        "^GATE_WOOD$",
        "^gate_wood\\.p3d$",
        "^walls$",
        "^wooden",
    ] {
        assert_eq!(search(&entries, &regex(pattern)).len(), 1, "{pattern}");
    }
    assert_eq!(
        search(&entries, &regex("land_gate.*wooden")),
        [] as [&str; 0]
    );
    assert_eq!(search(&entries, &regex("(?-i)^wooden")), [] as [&str; 0]);
}

#[test]
fn class_and_file_names_come_first() {
    let entries = [
        entry("CfgVehicles/Z_description", "", "a gate", "a\\x.p3d"),
        entry("CfgVehicles/Z_folder", "", "", "a\\gates\\x.p3d"),
        entry("CfgVehicles/Z_display", "Big gate", "", "a\\x.p3d"),
        entry("CfgVehicles/Gate_b", "", "", "a\\x.p3d"),
        entry("CfgVehicles/gate_A", "", "", "a\\x.p3d"),
        entry("", "", "", "a\\gate.p3d"),
    ];
    // an exact file name first, then parts of a name by class name, then by the rank of the text
    assert_eq!(
        search(&entries, &words(&["gate"])),
        [
            "a\\gate.p3d",
            "CfgVehicles/gate_A",
            "CfgVehicles/Gate_b",
            "CfgVehicles/Z_display",
            "CfgVehicles/Z_folder",
            "CfgVehicles/Z_description",
        ]
    );
    assert_eq!(
        search(&entries, &regex("gate"))[..3],
        ["a\\gate.p3d", "CfgVehicles/gate_A", "CfgVehicles/Gate_b"]
    );
}

#[test]
fn the_worst_word_decides_the_rank() {
    let entries = [
        entry("CfgVehicles/A_oak", "", "gate", "a\\x.p3d"),
        entry("CfgVehicles/B", "gate of oak", "", "a\\x.p3d"),
    ];
    assert_eq!(
        search(&entries, &words(&["oak", "gate"])),
        ["CfgVehicles/B", "CfgVehicles/A_oak"]
    );
}

#[test]
fn ties_go_by_class_name_then_model() {
    let entries = [
        entry("CfgVehicles/Same", "", "", "b\\x.p3d"),
        entry("CfgVehicles/Other", "", "", "a\\x.p3d"),
        entry("CfgWeapons/same", "", "", "A\\x.p3d"),
    ];
    assert_eq!(
        search(&entries, &words(&["x.p3d"])),
        ["CfgVehicles/Other", "CfgWeapons/same", "CfgVehicles/Same"]
    );
}

#[test]
fn a_turned_object_matches() {
    let entries = [sized("CfgVehicles/Fence", [4.1, 2.0, 0.3])];
    assert_eq!(search(&entries, &size("", "0.5xx5")).len(), 1);
    assert_eq!(search(&entries, &size("4xx0.2", "")).len(), 1);
    assert_eq!(search(&entries, &size("0.2xx4", "")).len(), 1);
    // the height is not turned
    assert_eq!(search(&entries, &size("", "x1.9x")), [] as [&str; 0]);
    assert_eq!(search(&entries, &size("x2.1x", "")), [] as [&str; 0]);
    // both sides must fit the same turn
    assert_eq!(search(&entries, &size("", "0.2xx5")), [] as [&str; 0]);
    // limits are inclusive with 1 mm of tolerance
    assert_eq!(search(&entries, &size("4.1x2x0.3", "4.1x2x0.3")).len(), 1);
    assert_eq!(search(&entries, &size("", "x1.9995x")).len(), 1);
    assert_eq!(search(&entries, &size("", "x1.998x")), [] as [&str; 0]);
    assert_eq!(search(&entries, &size("x2.0005x", "")).len(), 1);
    assert_eq!(search(&entries, &size("x2.002x", "")), [] as [&str; 0]);
}

#[test]
fn an_unreadable_model_is_found_by_name_but_not_by_size() {
    let broken = with_measurement(
        &entry("CfgVehicles/Gate_broken", "", "", "a\\x.p3d"),
        json!({"Err": "bad"}),
    );
    let no_mesh = with_measurement(
        &entry("CfgVehicles/Gate_empty", "", "", "a\\x.p3d"),
        json!({"Ok": {"visual": null, "collision": null, "ground": null}}),
    );
    let entries = [broken, no_mesh, sized("CfgVehicles/Gate_ok", [1.0; 3])];
    let found = find(&entries, &words(&["gate"])).unwrap();
    assert_eq!((found.hits.len(), found.without_size), (3, 0));
    let mut query = words(&["gate"]);
    query.max_size = parse_size("2x2x2").unwrap();
    let found = find(&entries, &query).unwrap();
    assert_eq!(names(&found), ["CfgVehicles/Gate_ok"]);
    assert_eq!(found.without_size, 2);
    // only entries that match everything else count
    query.words = vec!["empty".to_string()];
    assert_eq!(find(&entries, &query).unwrap().without_size, 1);
}

/// The size limits are those of the whole object, not of the mesh of the model alone.
#[test]
fn the_size_is_that_of_the_whole_object() {
    let tower = with(
        &sized("CfgVehicles/Tower", [1.0; 3]),
        "whole",
        whole(&measured([1.0, 4.0, 1.0])),
    );
    let entries = [tower];
    assert_eq!(search(&entries, &size("x3x", "")).len(), 1);
    assert_eq!(search(&entries, &size("", "x2x")), [] as [&str; 0]);
}

#[test]
fn base_classes_need_all() {
    let base = with(
        &entry("CfgVehicles/Gate_base", "", "", "a\\x.p3d"),
        "placeable",
        json!(false),
    );
    let entries = [base];
    assert_eq!(search(&entries, &words(&["gate"])), [] as [&str; 0]);
    let mut query = words(&["gate"]);
    query.all = true;
    assert_eq!(search(&entries, &query), ["CfgVehicles/Gate_base"]);
}

#[test]
fn a_source_is_compared_whole_without_case() {
    let modded = with(
        &entry("CfgVehicles/Gate_b", "", "", "a\\x.p3d"),
        "source",
        json!("@MyMod"),
    );
    let entries = [entry("CfgVehicles/Gate_a", "", "", "a\\x.p3d"), modded];
    let mut query = words(&["gate"]);
    query.source = Some("@mymod".to_string());
    assert_eq!(search(&entries, &query), ["CfgVehicles/Gate_b"]);
    query.source = Some("@my".to_string());
    assert_eq!(search(&entries, &query), [] as [&str; 0]);
}

#[test]
fn the_cap_says_how_many_are_left() {
    let entries: Vec<_> = ["c", "a", "b"]
        .iter()
        .map(|name| entry(&format!("CfgVehicles/gate_{name}"), "", "", "a\\x.p3d"))
        .collect();
    let mut query = words(&["gate"]);
    query.max = 2;
    let found = find(&entries, &query).unwrap();
    assert_eq!(names(&found), ["CfgVehicles/gate_a", "CfgVehicles/gate_b"]);
    assert_eq!(found.left_out, 1);
    query.max = 0;
    let found = find(&entries, &query).unwrap();
    assert_eq!((found.hits.len(), found.left_out), (3, 0));
}

#[test]
fn a_search_needs_a_word_or_a_limit() {
    let entries = [entry("CfgVehicles/A", "", "", "a\\x.p3d")];
    let mut source = Query::default();
    source.source = Some("vanilla".to_string());
    for query in [Query::default(), source, words(&[""])] {
        let error = find(&entries, &query).err().unwrap().to_string();
        assert!(error.contains("words"), "{error}");
        assert!(error.contains("size"), "{error}");
    }
    assert_eq!(search(&entries, &size("", "2xx")).len(), 1);
}

#[test]
fn a_bad_size_or_regex_is_an_error() {
    for text in [
        "3x2", "axbxc", "-1xx", "NaNxx", "infxx", "1x2x3x4", "xx", "3,5xx", "",
    ] {
        let error = parse_size(text).err().unwrap().to_string();
        assert!(error.contains(text) && error.contains("3x2x5"), "{error}");
    }
    assert_eq!(
        parse_size("3x2.5x5").unwrap(),
        [Some(3.0), Some(2.5), Some(5.0)]
    );
    assert_eq!(parse_size(" X2X ").unwrap(), [None, Some(2.0), None]);
    let entries = [entry("CfgVehicles/A", "", "", "a\\x.p3d")];
    let error = find(&entries, &regex("(")).err().unwrap().to_string();
    assert!(error.contains("unclosed group"), "{error}");
    assert!(find(&entries, &regex("\\w{1000}{1000}")).is_err());
    assert!(find(&entries, &size("3xx", "2xx")).is_err());
    let mut query = Query::default();
    query.max_size = [Some(f32::NAN), None, None];
    assert!(find(&entries, &query).is_err());
}

#[test]
fn an_exact_name_comes_before_a_part_of_a_name() {
    // the exact name sorts after the other one
    let entries = [
        entry("CfgVehicles/a_gate", "Big gate", "", "a\\x.p3d"),
        entry("CfgVehicles/gate", "", "", "a\\x.p3d"),
    ];
    let expected = ["CfgVehicles/gate", "CfgVehicles/a_gate"];
    assert_eq!(search(&entries, &words(&["gate"])), expected);
    assert_eq!(search(&entries, &regex("gate")), expected);

    let entries = [
        entry("CfgVehicles/A", "Big tor", "", "a\\x.p3d"),
        entry("CfgVehicles/Z", "Tor", "", "a\\x.p3d"),
    ];
    let expected = ["CfgVehicles/Z", "CfgVehicles/A"];
    assert_eq!(search(&entries, &words(&["tor"])), expected);
    assert_eq!(search(&entries, &regex("tor")), expected);
}

#[test]
fn regex_hits_go_by_the_rank_of_the_text() {
    // the class names are in the opposite order of the ranks
    let tagged = with(
        &entry("CfgVehicles/B", "", "", "a\\x.p3d"),
        "tags",
        json!(["a gate"]),
    );
    let entries = [
        entry("CfgVehicles/A", "", "a gate", "a\\x.p3d"),
        tagged,
        entry("CfgVehicles/C", "", "", "a\\gates\\x.p3d"),
        entry("CfgVehicles/D", "Big gate", "", "a\\x.p3d"),
        entry("CfgVehicles/E_gate", "", "", "a\\x.p3d"),
    ];
    assert_eq!(
        search(&entries, &regex("gate")),
        [
            "CfgVehicles/E_gate",
            "CfgVehicles/D",
            "CfgVehicles/C",
            "CfgVehicles/A",
            "CfgVehicles/B",
        ]
    );
}

#[test]
fn the_regex_can_make_the_rank_worse_than_the_words() {
    let entries = [
        entry("CfgVehicles/A_oak", "", "a gate", "a\\x.p3d"),
        entry("CfgVehicles/B", "oak gate", "", "a\\x.p3d"),
    ];
    let mut query = words(&["oak"]);
    assert_eq!(
        search(&entries, &query),
        ["CfgVehicles/A_oak", "CfgVehicles/B"]
    );
    query.regex = Some("gate".to_string());
    assert_eq!(
        search(&entries, &query),
        ["CfgVehicles/B", "CfgVehicles/A_oak"]
    );
}

#[test]
fn a_separator_is_the_same_in_every_text() {
    let tagged = with(
        &entry("CfgVehicles/C", "", "", "a\\x.p3d"),
        "tags",
        json!(["PU/PEM"]),
    );
    let entries = [
        entry("CfgVehicles/A", "Scope PU/PEM", "", "a\\x.p3d"),
        entry("CfgVehicles/B", "", "For PU\\PEM.", "a\\x.p3d"),
        tagged,
    ];
    for word in ["pu/pem", "pu\\pem"] {
        assert_eq!(
            search(&entries, &words(&[word])),
            ["CfgVehicles/A", "CfgVehicles/C", "CfgVehicles/B"],
            "{word}"
        );
    }
}

#[test]
fn leading_separators_also_match_the_start_of_the_path() {
    let entries = [
        entry("CfgVehicles/A", "", "", "dz\\rocks\\x.p3d"),
        entry("CfgVehicles/B", "", "", "bigdz\\rocks\\x.p3d"),
    ];
    assert_eq!(search(&entries, &words(&["/dz/rocks"])), ["CfgVehicles/A"]);
    assert_eq!(
        search(&entries, &words(&["\\\\DZ\\rocks"])),
        ["CfgVehicles/A"]
    );
}

#[test]
fn the_extension_is_removed_without_case() {
    let entries = [entry("CfgVehicles/A", "", "", "a\\Gate.P3D")];
    assert_eq!(search(&entries, &regex("^gate$")).len(), 1);
}

#[test]
fn a_regex_can_span_a_folder_and_the_file() {
    let entries = [entry("CfgVehicles/A", "", "", "dz\\rocks\\big_cliff.p3d")];
    for pattern in [
        "rocks/.*cliff",
        "rocks\\\\.*cliff",
        "^dz/rocks/big_cliff\\.p3d$",
        "^rocks$",
    ] {
        assert_eq!(search(&entries, &regex(pattern)).len(), 1, "{pattern}");
    }
}

#[test]
fn an_empty_regex_counts_as_none() {
    let entries = [entry("CfgVehicles/A", "", "", "a\\x.p3d")];
    assert!(find(&entries, &regex("")).is_err());
    let mut query = words(&["x.p3d"]);
    query.regex = Some(String::new());
    assert_eq!(search(&entries, &query), ["CfgVehicles/A"]);
}
