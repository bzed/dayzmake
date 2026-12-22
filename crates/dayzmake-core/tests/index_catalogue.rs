//! The `index` feature: the catalogue of the models and classes of a game and of its mods.
#![cfg(feature = "index")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests; a failure is the point"
)]

#[cfg(test)]
#[path = "support/odol_builder.rs"]
mod odol_builder;
#[path = "support/mod.rs"]
mod support;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dayzmake_core::index::cache::{CacheOptions, cached};
use dayzmake_core::index::catalogue::{
    Catalogue, CatalogueEntry, SHAPES_FORMAT, ShapeIndex, ShapeOptions, model_key, slot_proxies,
    start_values,
};
use dayzmake_core::index::config::{build_source, merge_sources};
use dayzmake_core::index::config_query::ClassView;
use dayzmake_core::index::files::{FileIndexOptions, FileLookup, files, pbo_files};
use dayzmake_core::index::stringtable;
use dayzmake_core::measure::Bounds;
use dayzmake_core::pbo::PBO;
use dayzmake_core::warning::Warnings;
use odol_builder::{Knobs, Mesh, build_lods_with};

/// A PBO with `prefix` and `entries` in `<root>/addons/<name>`.
fn write_pbo(root: &Path, name: &str, prefix: &str, entries: &[(&str, &[u8])]) {
    let mut pbo = PBO::new();
    pbo.set_header_extension("prefix", prefix);
    for (entry, data) in entries {
        pbo.insert_entry(*entry, data.to_vec()).unwrap();
    }
    let dir = root.join("addons");
    fs::create_dir_all(&dir).unwrap();
    pbo.write(&mut File::create(dir.join(name)).unwrap())
        .unwrap();
}

const NO_PROPERTIES: Option<&[(&str, &str)]> = Some(&[]);

/// A model that is one box from `min` to `max`, with the centre `centre` and the properties `properties`.
fn boxed(min: [f32; 3], max: [f32; 3], centre: [f32; 3], properties: &[(&str, &str)]) -> Vec<u8> {
    let positions = [min, max];
    let knobs = Knobs {
        centre: Some(centre),
        empty_class_damage: true,
        ..Knobs::default()
    };
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1]],
        properties: Some(properties),
        ..Mesh::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

fn cube(size: f32) -> Vec<u8> {
    boxed([0.0; 3], [size; 3], [0.0; 3], &[])
}

/// A box of 1 m and, in the selection `bone_b` that the source `hide` hides, a part up to 3 m.
fn with_a_part() -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [0.0, 3.0, 0.0]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("bone_b", &[2])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    build_lods_with(Knobs::default(), &[(1.0, mesh)])
}

/// A box of 1 m with a proxy of `\dz\proxy\thing.p3d` in the selection `bone_b`, placed by `matrix`.
/// With `hidden_by_source`, the proxy is in the part that the source `hide` hides.
fn with_proxy(matrix: [f32; 12], hidden_by_source: bool) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3]];
    let name = if hidden_by_source { "bone_b" } else { "other" };
    let selections: &[(&str, &[u16])] = &[(name, &[2]), ("proxy:\\dz\\proxy\\thing.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections,
        // the selection of the proxy is the second one
        proxy: Some((matrix, 1)),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    build_lods_with(Knobs::default(), &[(1.0, mesh)])
}

const AT_4_5_6: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 4.0, 5.0, 6.0];

/// The vanilla PBOs of the tests: the config and the stringtable in `addons/config.pbo`, the models in
/// `addons/models.pbo` with the prefix `dz\x`.
fn game(root: &Path, config: &str, models: &[(&str, &[u8])]) {
    let table = "\"Language\",\"english\",\"german\"\n\"STR_GATE\",\"Gate\",\"Tor\"\n\
                 \"STR_DESC\",\"A wooden gate\",\"Ein Holztor\"\n";
    write_pbo(
        root,
        "config.pbo",
        "dz\\cfg",
        &[
            ("config.cpp", config.as_bytes()),
            ("stringtable.csv", table.as_bytes()),
        ],
    );
    write_pbo(root, "models.pbo", "dz\\x", models);
}

/// The catalogue of the game at `roots[0]` and the mods at `roots[1..]`, built with `threads`.
fn catalogue_with(roots: &[&Path], threads: usize) -> Catalogue {
    let mut warnings = Warnings::new();
    let mut lists = Vec::new();
    let mut shapes = Vec::new();
    let mut sources = Vec::new();
    let mut table = stringtable::Stringtable::new();
    for (at, root) in roots.iter().enumerate() {
        let name = if at == 0 {
            "vanilla".to_string()
        } else {
            format!("@mod{at}")
        };
        lists.push(files(root, &name, &FileIndexOptions::default(), &mut warnings).unwrap());
        shapes.push(
            ShapeIndex::build(root, &name, &ShapeOptions::new(threads, 0), &mut warnings).unwrap(),
        );
        let pbos: Vec<(PathBuf, String)> = pbo_files(root, &mut warnings)
            .unwrap()
            .into_iter()
            .map(|path| {
                let rel = format!("addons/{}", path.file_name().unwrap().to_string_lossy());
                (path, rel)
            })
            .collect();
        table.merge(stringtable::read_source(&pbos, &mut warnings));
        sources.push(build_source(&name, "test", at == 0, &pbos, &mut warnings).unwrap());
    }
    let lookup = FileLookup::new(lists);
    let config = merge_sources(sources, "test", &mut warnings);
    Catalogue::new(&lookup, shapes, &config, &table, "english")
}

fn catalogue(roots: &[&Path]) -> Catalogue {
    catalogue_with(roots, 4)
}

/// The entry of the class `path`.
fn class<'a>(catalogue: &'a Catalogue, path: &str) -> &'a CatalogueEntry {
    catalogue
        .entries()
        .iter()
        .find(|entry| entry.class.as_deref() == Some(path))
        .unwrap_or_else(|| panic!("no entry {path}"))
}

/// The entries without a class, by model path.
fn bare(catalogue: &Catalogue) -> Vec<&CatalogueEntry> {
    catalogue
        .entries()
        .iter()
        .filter(|entry| entry.class.is_none())
        .collect()
}

fn height(entry: &CatalogueEntry) -> f32 {
    entry.measurement.as_ref().unwrap().visual.unwrap().size()[1]
}

const CONFIG: &str = r#"
class CfgVehicles {
    class Base { model = "\dz\x\gate.p3d"; };
    class Gate: Base { scope = 2; displayName = "$STR_GATE"; descriptionShort = "$STR_DESC"; };
    class Other: Base { scope = 2; displayName = "Plain"; };
};
class CfgWeapons { class Gate { scope = 2; model = "dz/x/lamp"; }; };
"#;

fn simple_game() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let gate = boxed(
        [-1.0, -1.0, -1.0],
        [1.0, 1.0, 1.0],
        [0.0, 0.5, 0.0],
        &[("class", "house"), ("map", "fence")],
    );
    game(
        tmp.path(),
        CONFIG,
        &[
            ("gate.p3d", &gate),
            ("lamp.p3d", &cube(2.0)),
            ("spare.p3d", &cube(3.0)),
        ],
    );
    tmp
}

#[test]
fn one_entry_for_each_class_and_each_unused_model() {
    let tmp = simple_game();
    let catalogue = catalogue(&[tmp.path()]);
    let listed: Vec<(Option<&str>, &str)> = catalogue
        .entries()
        .iter()
        .map(|entry| (entry.class.as_deref(), entry.model.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            (Some("CfgVehicles/Base"), "dz\\x\\gate.p3d"),
            (Some("CfgVehicles/Gate"), "dz\\x\\gate.p3d"),
            (Some("CfgWeapons/Gate"), "dz\\x\\lamp.p3d"),
            (Some("CfgVehicles/Other"), "dz\\x\\gate.p3d"),
            (None, "dz\\x\\spare.p3d"),
        ]
    );
    let gate = class(&catalogue, "CfgVehicles/Gate");
    assert_eq!(gate.source, "vanilla");
    assert_eq!(gate.tags, ["house", "fence"]);
    assert!(catalogue.shape("DZ/X/Gate").is_some());
    assert!(catalogue.shape("dz\\x\\none").is_none());
}

#[test]
fn scope_zero_is_not_placeable() {
    let tmp = simple_game();
    let catalogue = catalogue(&[tmp.path()]);
    assert!(!class(&catalogue, "CfgVehicles/Base").placeable);
    assert!(class(&catalogue, "CfgVehicles/Gate").placeable);
    assert!(bare(&catalogue).iter().all(|entry| entry.placeable));
}

/// A model that only a class with scope 0 uses also has an entry of its own.
#[test]
fn a_model_of_hidden_classes_only_is_also_listed_alone() {
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles { class Base { model = "\dz\x\a.p3d"; }; };"#,
        &[("a.p3d", &cube(1.0))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    assert_eq!(catalogue.entries().len(), 2);
    assert_eq!(bare(&catalogue).len(), 1);
}

#[test]
fn names_come_from_the_stringtable() {
    let tmp = simple_game();
    let catalogue = catalogue(&[tmp.path()]);
    let gate = class(&catalogue, "CfgVehicles/Gate");
    assert_eq!(gate.display_name, "Gate");
    assert_eq!(gate.description, "A wooden gate");
    assert_eq!(class(&catalogue, "CfgVehicles/Other").display_name, "Plain");
}

#[test]
fn a_class_model_path_is_normalised() {
    assert_eq!(model_key("\\dz\\x\\gate"), "dz\\x\\gate.p3d");
    assert_eq!(model_key("DZ\\X\\Gate.p3d"), "dz\\x\\gate.p3d");
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles {
            class A { scope = 2; model = "\dz\x\gate"; };
            class B { scope = 2; model = "dz/x/gate.p3d"; };
            class C { scope = 2; model = "DZ\X\Gate.p3d"; };
        };"#,
        &[("gate.p3d", &cube(1.0))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    assert_eq!(catalogue.entries().len(), 3);
    for entry in catalogue.entries() {
        assert_eq!(entry.model, "dz\\x\\gate.p3d");
        assert!(entry.measurement.is_ok());
    }
}

#[test]
fn a_missing_model_is_listed() {
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles { class A { scope = 2; model = "\other\none.p3d"; }; class B { model = ""; }; };"#,
        &[("a.p3d", &cube(1.0))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(entry.measurement, Err("model not found".to_string()));
    assert_eq!(entry.model, "\\other\\none.p3d");
    assert_eq!(entry.source, "vanilla");
    // a class with an empty `model` is no entry
    assert_eq!(catalogue.entries().len(), 2);
}

#[test]
fn a_damaged_model_is_listed_with_its_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let mut damaged = cube(1.0);
    damaged.truncate(40);
    game(tmp.path(), "class CfgVehicles {};", &[("a.p3d", &damaged)]);
    let catalogue = catalogue(&[tmp.path()]);
    let [entry] = catalogue.entries() else {
        panic!("{:?}", catalogue.entries());
    };
    let reason = entry.measurement.as_ref().unwrap_err();
    assert!(!reason.is_empty() && !reason.contains("a.p3d"), "{reason}");
}

#[test]
fn a_file_that_is_not_a_model_is_counted_not_listed() {
    let tmp = tempfile::tempdir().unwrap();
    write_pbo(
        tmp.path(),
        "m.pbo",
        "dz\\x",
        &[("a.p3d", b"//*int"), ("b.p3d", b""), ("c.p3d", &cube(1.0))],
    );
    let mut warnings = Warnings::new();
    let index = ShapeIndex::build(
        tmp.path(),
        "vanilla",
        &ShapeOptions::default(),
        &mut warnings,
    )
    .unwrap();
    assert_eq!(index.not_models, 2);
    assert_eq!(index.models.len(), 1);
    assert_eq!(index.format, SHAPES_FORMAT);
    assert_eq!(warnings.warnings(), []);
    game(
        tmp.path(),
        r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; }; };"#,
        &[("a.p3d", b"//*int"), ("c.p3d", &cube(1.0))],
    );
    fs::remove_file(tmp.path().join("addons/m.pbo")).unwrap();
    let catalogue = catalogue(&[tmp.path()]);
    assert_eq!(catalogue.entries().len(), 2);
    assert!(class(&catalogue, "CfgVehicles/A").measurement.is_err());
}

#[test]
fn a_model_past_the_end_of_its_pbo_has_a_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let model = cube(1.0);
    let mut pbo = support::raw_pbo(&[("a.p3d", &model)], &[("prefix", "x")]);
    pbo.truncate(pbo.len() - 100);
    fs::create_dir_all(tmp.path().join("addons")).unwrap();
    fs::write(tmp.path().join("addons/a.pbo"), pbo).unwrap();
    let index = ShapeIndex::build(
        tmp.path(),
        "vanilla",
        &ShapeOptions::default(),
        &mut Warnings::new(),
    )
    .unwrap();
    let why = index.models.first().unwrap().shape.as_ref().unwrap_err();
    assert!(why.contains("past the end"), "{why}");
}

#[test]
fn a_model_limit_is_a_warning() {
    let tmp = simple_game();
    let mut warnings = Warnings::new();
    let index = ShapeIndex::build(
        tmp.path(),
        "vanilla",
        &ShapeOptions::new(1, 1),
        &mut warnings,
    )
    .unwrap();
    assert_eq!(index.models.len(), 1);
    assert_eq!(warnings.warnings().len(), 1);
}

/// A compressed entry is read like a plain one.
#[test]
fn a_compressed_model_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let model = cube(1.0);
    let stored = support::lzss_literals(&model);
    let original = u32::try_from(model.len()).unwrap();
    let pbo = support::raw_pbo_with_headers(
        &[("a.p3d", &stored, support::CPRS, original)],
        &[("prefix", "dz\\x")],
    );
    fs::create_dir_all(tmp.path().join("addons")).unwrap();
    fs::write(tmp.path().join("addons/a.pbo"), pbo).unwrap();
    let index = ShapeIndex::build(
        tmp.path(),
        "vanilla",
        &ShapeOptions::default(),
        &mut Warnings::new(),
    )
    .unwrap();
    assert!(index.models.first().unwrap().shape.is_ok());
}

#[test]
fn a_mod_model_replaces_the_game_model() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("game");
    let modded = tmp.path().join("@m");
    game(
        &root,
        r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; }; };"#,
        &[("a.p3d", &cube(1.0))],
    );
    write_pbo(&modded, "m.pbo", "dz\\x", &[("a.p3d", &cube(5.0))]);
    let catalogue = catalogue(&[&root, &modded]);
    assert_eq!(catalogue.entries().len(), 1);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert!((height(entry) - 5.0).abs() < 1e-6);
    // the class is of the game, the box of the file of the mod
    assert_eq!(entry.source, "vanilla");
}

#[test]
fn init_phase_hides_a_part_of_the_class_only() {
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles {
            class Base { model = "\dz\x\a.p3d"; class AnimationSources { class Hide { initPhase = 1; }; }; };
            class Closed: Base { scope = 2; };
            class Open: Base { scope = 2; class AnimationSources: AnimationSources { class Hide { initPhase = 0; }; }; };
        };"#,
        &[("a.p3d", &with_a_part()), ("b.p3d", &with_a_part())],
    );
    let catalogue = catalogue(&[tmp.path()]);
    assert!((height(class(&catalogue, "CfgVehicles/Closed")) - 1.0).abs() < 1e-6);
    assert!((height(class(&catalogue, "CfgVehicles/Open")) - 3.0).abs() < 1e-6);
    // a model without a class keeps every part
    let alone = bare(&catalogue);
    assert_eq!(alone.len(), 1);
    assert!((height(alone.first().unwrap()) - 3.0).abs() < 1e-6);
    assert_eq!(
        class(&catalogue, "CfgVehicles/Closed")
            .start_values
            .get("hide"),
        Some(&1.0)
    );
}

#[test]
fn start_values_and_slot_proxies_come_from_the_config() {
    let tmp = tempfile::tempdir().unwrap();
    write_pbo(
        tmp.path(),
        "c.pbo",
        "x",
        &[(
            "config.cpp",
            br#"class CfgVehicles {
                class A { class AnimationSources { class Door { initPhase = 0.5; }; class Lid {}; class Text { initPhase = "1"; }; }; };
            };
            class CfgNonAIVehicles {
                class ProxyThing { model = "\dz\proxy\thing"; inventorySlot[] = {"Slot"}; };
                class ProxyOne { model = "\dz\proxy\one.p3d"; inventorySlot = "Slot"; };
                class ProxyNone { model = "\dz\proxy\none.p3d"; };
            };"#,
        )],
    );
    let source = build_source(
        "vanilla",
        "test",
        true,
        &[(tmp.path().join("addons/c.pbo"), "addons/c.pbo".to_string())],
        &mut Warnings::new(),
    )
    .unwrap();
    let layer = merge_sources(vec![source], "test", &mut Warnings::new());
    let mut view = ClassView::new(&layer);
    let values = start_values(&mut view, "CfgVehicles/A");
    assert_eq!(
        values.into_iter().collect::<Vec<_>>(),
        [("door".to_string(), 0.5), ("text".to_string(), 1.0)]
    );
    let slots = slot_proxies(&mut view);
    assert_eq!(
        slots.into_iter().collect::<Vec<_>>(),
        ["dz\\proxy\\one.p3d", "dz\\proxy\\thing.p3d"]
    );
}

#[test]
fn resolve_prefers_cfgvehicles_and_accepts_a_root() {
    let tmp = simple_game();
    let catalogue = catalogue(&[tmp.path()]);
    let classes = |name: &str| -> Vec<String> {
        catalogue
            .resolve(name)
            .unwrap()
            .iter()
            .map(|entry| entry.class.clone().unwrap_or_default())
            .collect()
    };
    assert_eq!(classes("gate"), ["CfgVehicles/Gate"]);
    assert_eq!(classes("cfgweapons/GATE"), ["CfgWeapons/Gate"]);
    assert_eq!(
        classes("\\DZ\\x\\gate"),
        ["CfgVehicles/Base", "CfgVehicles/Gate", "CfgVehicles/Other"]
    );
    assert_eq!(classes("dz/x/spare.p3d"), [""]);
    let why = catalogue.resolve("gat").unwrap_err().to_string();
    assert!(why.contains("Gate"), "{why}");
    let why = catalogue.resolve("a").unwrap_err().to_string();
    assert!(why.matches(", ").count() < 5, "{why}");
}

#[test]
fn threads_do_not_change_the_result() {
    let tmp = tempfile::tempdir().unwrap();
    let models: Vec<(String, Vec<u8>)> = (0..100_u8)
        .map(|at| (format!("m{at:03}.p3d"), cube(f32::from(at) + 1.0)))
        .collect();
    let entries: Vec<(&str, &[u8])> = models
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    game(tmp.path(), "class CfgVehicles {};", &entries);
    let json = |threads| {
        let catalogue = catalogue_with(&[tmp.path()], threads);
        serde_json::to_string(catalogue.entries()).unwrap()
    };
    let one = json(1);
    assert_eq!(one, json(4));
    assert!(one.contains("m099"));
}

/// A game with one proxy model at `dz\proxy\thing.p3d`: a box from 0 to 1 whose centre is (1, 0, 0).
fn proxy_game(config: &str, parent: &[u8]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), config, &[("a.p3d", parent)]);
    let thing = boxed([0.0; 3], [1.0; 3], [1.0, 0.0, 0.0], &[]);
    write_pbo(
        tmp.path(),
        "proxy.pbo",
        "dz\\proxy",
        &[("thing.p3d", &thing)],
    );
    tmp
}

const PROXY_CONFIG: &str = r#"class CfgVehicles {
    class A { scope = 2; model = "\dz\x\a.p3d"; };
};"#;

#[test]
fn with_parts_adds_the_boxes_of_the_fixed_proxies() {
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(AT_4_5_6, false));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let none = BTreeSet::new();
    // the point of the proxy is at `transform * (vertex + centre)`
    assert_eq!(
        catalogue.with_parts(entry, &none),
        Some(Bounds::new([0.0; 3], [6.0, 6.0, 7.0]))
    );
    let slots = BTreeSet::from(["dz\\proxy\\thing.p3d".to_string()]);
    assert_eq!(catalogue.with_parts(entry, &slots), None);
}

#[test]
fn with_parts_turns_the_eight_corners() {
    // a turn about y: (x, y, z) -> (z, y, -x)
    let turn = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(turn, false));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    // the box of the proxy with its centre: x 1 to 2, z 0 to 1
    assert_eq!(
        catalogue.with_parts(entry, &BTreeSet::new()),
        Some(Bounds::new([0.0, 0.0, -2.0], [1.0, 1.0, 1.0]))
    );
}

#[test]
fn with_parts_leaves_out_a_hidden_proxy_of_the_class_only() {
    let config = r#"class CfgVehicles {
        class A { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { initPhase = 1; }; }; };
    };"#;
    let tmp = proxy_game(config, &with_proxy(AT_4_5_6, true));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(catalogue.with_parts(entry, &BTreeSet::new()), None);
}

#[test]
fn with_parts_ends_for_a_proxy_that_contains_itself() {
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), PROXY_CONFIG, &[("a.p3d", &cube(1.0))]);
    write_pbo(
        tmp.path(),
        "proxy.pbo",
        "dz\\proxy",
        &[("thing.p3d", &with_proxy(AT_4_5_6, false))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = bare(&catalogue)
        .into_iter()
        .find(|entry| entry.model.ends_with("thing.p3d"))
        .unwrap();
    assert_eq!(catalogue.with_parts(entry, &BTreeSet::new()), None);
}

/// The index of `root` through the cache at `dir`, with a count of the builds.
fn shapes(dir: &Path, root: &Path, key: &str, refresh: bool, builds: &Cell<u32>) -> ShapeIndex {
    let mut warnings = Warnings::new();
    let inputs = pbo_files(root, &mut warnings).unwrap();
    let options = CacheOptions::new(dir.to_path_buf(), "test");
    cached(&options, key, &inputs, refresh, &mut warnings, |warnings| {
        builds.set(builds.get() + 1);
        ShapeIndex::build(root, "mod", &ShapeOptions::default(), warnings)
    })
    .unwrap()
}

/// A cache folder and a mod with one model; the first build is done.
fn cache_setup() -> (tempfile::TempDir, PathBuf, PathBuf, Cell<u32>) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cache");
    let root = tmp.path().join("@m");
    fs::create_dir_all(&dir).unwrap();
    write_pbo(&root, "m.pbo", "m", &[("a.p3d", &cube(1.0))]);
    let builds = Cell::new(0);
    shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 1);
    (tmp, dir, root, builds)
}

#[test]
fn an_unchanged_source_is_not_read_again() {
    let (_tmp, dir, root, builds) = cache_setup();
    let index = shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 1);
    assert_eq!(index.models.len(), 1);
}

fn set_time(path: &Path, time: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn a_changed_pbo_is_read_again() {
    let (_tmp, dir, root, builds) = cache_setup();
    let pbo = root.join("addons/m.pbo");
    write_pbo(&root, "m.pbo", "m", &[("aa.p3d", &cube(1.0))]);
    shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 2);
    // the same size with a newer time
    let time = fs::metadata(&pbo).unwrap().modified().unwrap();
    set_time(&pbo, time + Duration::from_secs(5));
    shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 3);
}

#[test]
fn an_added_or_removed_pbo_is_noticed() {
    let (_tmp, dir, root, builds) = cache_setup();
    write_pbo(&root, "n.pbo", "n", &[("b.p3d", &cube(1.0))]);
    assert_eq!(
        shapes(&dir, &root, "shapes-m", false, &builds).models.len(),
        2
    );
    fs::remove_file(root.join("addons/n.pbo")).unwrap();
    assert_eq!(
        shapes(&dir, &root, "shapes-m", false, &builds).models.len(),
        1
    );
    assert_eq!(builds.get(), 3);
}

#[test]
fn a_change_in_one_mod_does_not_rebuild_the_others() {
    let (tmp, dir, root, builds) = cache_setup();
    let other = tmp.path().join("@n");
    write_pbo(&other, "n.pbo", "n", &[("b.p3d", &cube(1.0))]);
    shapes(&dir, &other, "shapes-n", false, &builds);
    write_pbo(&other, "n.pbo", "n", &[("bb.p3d", &cube(1.0))]);
    shapes(&dir, &other, "shapes-n", false, &builds);
    shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 3);
}

#[test]
fn another_version_or_format_rebuilds() {
    let (_tmp, dir, root, builds) = cache_setup();
    let file = dir.join("shapes-m.json");
    for (field, value) in [
        ("version", serde_json::json!("0.0.0")),
        ("format", serde_json::json!(SHAPES_FORMAT + 1)),
    ] {
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        json[field] = value;
        fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
        shapes(&dir, &root, "shapes-m", false, &builds);
    }
    assert_eq!(builds.get(), 3);
}

#[test]
fn a_damaged_cache_file_is_replaced() {
    let (_tmp, dir, root, builds) = cache_setup();
    fs::write(dir.join("shapes-m.json"), b"{").unwrap();
    shapes(&dir, &root, "shapes-m", false, &builds);
    shapes(&dir, &root, "shapes-m", false, &builds);
    assert_eq!(builds.get(), 2);
}

#[test]
fn refresh_always_rebuilds() {
    let (_tmp, dir, root, builds) = cache_setup();
    shapes(&dir, &root, "shapes-m", true, &builds);
    assert_eq!(builds.get(), 2);
}
