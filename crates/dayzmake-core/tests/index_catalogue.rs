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
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dayzmake_core::index::cache::{CacheOptions, cached};
use dayzmake_core::index::catalogue::{
    Catalogue, CatalogueEntry, SHAPES_FORMAT, ShapeIndex, ShapeOptions, Whole, model_key,
    slot_proxies, start_values,
};
use dayzmake_core::index::config::{ConfigLayer, build_source, merge_sources};
use dayzmake_core::index::config_query::ClassView;
use dayzmake_core::index::files::{FileIndexOptions, FileLookup, files, pbo_files};
use dayzmake_core::index::stringtable;
use dayzmake_core::measure::{Bounds, Ground, ModelShape, measure_whole, reversed_point};
use dayzmake_core::p3d::{P3D, ProxyPlacement, Tagg};
use dayzmake_core::pbo::PBO;
use dayzmake_core::warning::Warnings;
use odol_builder::{HideAnimation, Knobs, Mesh, build_lods_with};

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

/// A box of 1 m with the centre `centre` and, when `proxy` is given, a proxy of that model placed by that
/// matrix; `copies` more copies of the proxy.
fn linked(centre: [f32; 3], proxy: Option<(&str, [f32; 12])>, copies: usize) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3]];
    let selections: &[(&str, &[u16])] = &[("proxy:x.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections,
        proxy: proxy.map(|(_, matrix)| (matrix, 0)),
        proxy_model: proxy.map(|(model, _)| model),
        extra_proxies: copies,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some(centre),
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// A move by (x, y, z).
fn moved(x: f32, y: f32, z: f32) -> [f32; 12] {
    [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, x, y, z]
}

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
    catalogue_and_config(roots, threads).0
}

/// [`catalogue_with`] and the config it was built from.
fn catalogue_and_config(roots: &[&Path], threads: usize) -> (Catalogue, ConfigLayer) {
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
    let catalogue = Catalogue::new(&lookup, shapes, &config, &table, "english");
    (catalogue, config)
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
    assert!(
        bare(&catalogue)
            .iter()
            .all(|entry| entry.source == entry.model_source)
    );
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
    assert_eq!(entry.model_source, "@mod1");
}

#[test]
fn init_phase_hides_a_part_of_the_class_only() {
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles {
            class Base { model = "\dz\x\a.p3d"; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; };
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
                class A { class AnimationSources { class Door { source = "user"; initPhase = 0.5; }; class Lid {}; class Text { initPhase = "1"; }; }; };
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
    let model = animated(&[
        ("Open", "Door", 1),
        ("Up", "lid", 1),
        ("Sign", "user", 1),
        ("Text", "", 1),
    ]);
    let shape = ModelShape::read(&model).unwrap();
    let values = start_values(&mut view, "CfgVehicles/A", &shape);
    assert_eq!(
        values.into_iter().collect::<Vec<_>>(),
        [("/text".to_string(), 1.0), ("door".to_string(), 0.5)]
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

/// The measurement of the whole object of `entry`.
fn parts(entry: &CatalogueEntry) -> &Whole {
    &entry.whole
}

/// The box of the whole object of `entry`.
fn whole_box(entry: &CatalogueEntry) -> Option<Bounds> {
    entry.whole.measurement.visual
}

/// The box of the own mesh of the test models.
fn own() -> Bounds {
    Bounds::new([0.0; 3], [1.0; 3])
}

#[test]
fn with_parts_adds_the_boxes_of_the_fixed_proxies() {
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(AT_4_5_6, false));
    let fixed = catalogue(&[tmp.path()]);
    let entry = class(&fixed, "CfgVehicles/A");
    // the point of the proxy is at `transform * (vertex + centre)`
    assert_eq!(
        whole_box(entry),
        Some(Bounds::new([0.0; 3], [6.0, 6.0, 7.0]))
    );
    assert!(parts(entry).is_complete(), "{entry:?}");
    // the measurement of the mesh stays as it was
    assert_eq!(entry.measurement.as_ref().unwrap().visual, Some(own()));

    // the config names the slots, and a slot proxy adds nothing
    let config = r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; }; };
    class CfgNonAIVehicles { class P { model = "\dz\proxy\thing.p3d"; inventorySlot = "S"; }; };"#;
    let tmp = proxy_game(config, &with_proxy(AT_4_5_6, false));
    let slotted = catalogue(&[tmp.path()]);
    assert_eq!(
        slotted.slots().iter().collect::<Vec<_>>(),
        ["dz\\proxy\\thing.p3d"]
    );
    let entry = class(&slotted, "CfgVehicles/A");
    assert_eq!(whole_box(entry), Some(own()));
    assert!(parts(entry).is_complete(), "{entry:?}");
}

/// The ground of the whole object is that of the lowest point of all parts.
#[test]
fn the_ground_of_the_whole_object_follows_its_parts() {
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(moved(0.0, -3.0, 0.0), false));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let mesh = entry.measurement.as_ref().unwrap();
    assert_eq!(mesh.ground, Some(Ground::Offset(0.0)));
    assert_eq!(parts(entry).measurement.ground, Some(Ground::Offset(3.0)));
    assert_eq!(parts(entry).measurement.collision, mesh.collision);
    // the entry of the model file has the same
    let file = catalogue.model("dz/x/a").unwrap();
    assert_eq!(file.whole, entry.whole);
}

/// A transform that puts a proxy at a position that is not finite leaves it out.
#[test]
fn a_proxy_at_a_position_that_is_not_finite_is_named() {
    let huge = [
        f32::MAX,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        1.0,
        f32::MAX,
        0.0,
        0.0,
    ];
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(huge, false));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(whole_box(entry), Some(own()));
    assert_eq!(parts(entry).left_out, ["dz\\proxy\\thing.p3d"]);
}

#[test]
fn with_parts_turns_a_part() {
    // a turn about y: (x, y, z) -> (z, y, -x); the file has the axes, so the image of x is first
    let turn = [0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let tmp = proxy_game(PROXY_CONFIG, &with_proxy(turn, false));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    // the box of the proxy with its centre: x 1 to 2, z 0 to 1
    assert_eq!(
        whole_box(entry),
        Some(Bounds::new([0.0, 0.0, -2.0], [1.0, 1.0, 1.0]))
    );
}

/// A game with the model `a.p3d` and the proxy models `proxies` in `dz\proxy`.
fn chain_game(parent: &[u8], proxies: &[(&str, &[u8])]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), PROXY_CONFIG, &[("a.p3d", parent)]);
    write_pbo(tmp.path(), "proxy.pbo", "dz\\proxy", proxies);
    tmp
}

#[test]
fn with_parts_places_a_proxy_inside_a_proxy() {
    // a turn about y, (x, y, z) -> (z, y, -x), then a move
    let outer = [0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 10.0, 0.0, 0.0];
    let parent = linked([0.0, 5.0, 0.0], Some(("\\dz\\proxy\\p1.p3d", outer)), 0);
    let first = linked(
        [1.0, 0.0, 0.0],
        Some(("\\dz\\proxy\\p2.p3d", moved(0.0, 20.0, 30.0))),
        0,
    );
    let second = boxed([0.0; 3], [1.0, 1.0, 2.0], [0.0, 0.0, 3.0], &[]);
    let tmp = chain_game(&parent, &[("p1.p3d", &first), ("p2.p3d", &second)]);
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    // own box 0..1; p1: x 10..11, y 0..1, z -2..-1; p2: x 43..45, y 20..21, z -2..-1
    assert_eq!(
        whole_box(entry),
        Some(Bounds::new([0.0, 0.0, -2.0], [45.0, 21.0, 1.0]))
    );
}

/// `a.p3d` and `length` proxy models `p1`, `p2`, ... that each place the next one 10 m further.
fn chain_of(length: usize) -> tempfile::TempDir {
    let name = |at: usize| format!("\\dz\\proxy\\p{at}.p3d");
    let next = name(1);
    let parent = linked([0.0; 3], Some((&next, moved(10.0, 0.0, 0.0))), 0);
    let models: Vec<(String, Vec<u8>)> = (1..=length)
        .map(|at| {
            let next = name(at + 1);
            let proxy = (at < length).then(|| (next.as_str(), moved(10.0, 0.0, 0.0)));
            (format!("p{at}.p3d"), linked([0.0; 3], proxy, 0))
        })
        .collect();
    let entries: Vec<(&str, &[u8])> = models
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    chain_game(&parent, &entries)
}

#[test]
fn with_parts_follows_proxies_to_a_depth_of_four() {
    for (length, cut) in [(4, false), (5, true)] {
        let tmp = chain_of(length);
        let catalogue = catalogue(&[tmp.path()]);
        let entry = class(&catalogue, "CfgVehicles/A");
        let found = parts(entry);
        assert_eq!(whole_box(entry).unwrap().max[0], 41.0, "{length}");
        assert_eq!(found.cut, cut, "{length}");
    }
}

#[test]
fn with_parts_ends_a_loop_over_two_models() {
    let to = |name| Some((name, moved(10.0, 0.0, 0.0)));
    let parent = linked([0.0; 3], to("\\dz\\proxy\\p1.p3d"), 0);
    let first = linked([0.0; 3], to("\\dz\\proxy\\p2.p3d"), 0);
    let second = linked([0.0; 3], to("\\dz\\proxy\\p1.p3d"), 0);
    let tmp = chain_game(&parent, &[("p1.p3d", &first), ("p2.p3d", &second)]);
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let found = parts(entry);
    assert_eq!(whole_box(entry).unwrap().max[0], 21.0);
    assert!(!found.cut);
}

#[test]
fn with_parts_looks_at_one_thousand_proxies() {
    for (copies, cut) in [(999, false), (1000, true)] {
        let proxy = Some(("\\dz\\proxy\\thing.p3d", moved(10.0, 0.0, 0.0)));
        let tmp = chain_game(
            &linked([0.0; 3], proxy, copies),
            &[("thing.p3d", &cube(1.0))],
        );
        let catalogue = catalogue(&[tmp.path()]);
        let entry = class(&catalogue, "CfgVehicles/A");
        let found = parts(entry);
        assert_eq!(whole_box(entry).unwrap().max[0], 11.0, "{copies}");
        assert_eq!(found.cut, cut, "{copies}");
    }
}

/// A proxy that a hide owns is there for a class with `initPhase` 0 and for the model without a class.
#[test]
fn with_parts_keeps_a_proxy_that_nothing_hides() {
    let config = r#"class CfgVehicles {
        class A { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { initPhase = 0; }; }; };
    };"#;
    let tmp = proxy_game(config, &with_proxy(AT_4_5_6, true));
    let model = with_proxy(AT_4_5_6, true);
    write_pbo(tmp.path(), "alone.pbo", "dz\\alone", &[("b.p3d", &model)]);
    let catalogue = catalogue(&[tmp.path()]);
    let expected = Some(Bounds::new([0.0; 3], [6.0, 6.0, 7.0]));
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(whole_box(entry), expected);
    let alone = bare(&catalogue)
        .into_iter()
        .find(|entry| entry.model.ends_with("b.p3d"))
        .unwrap();
    assert_eq!(whole_box(alone), expected);
}

#[test]
fn with_parts_leaves_out_a_hidden_proxy_of_the_class_only() {
    let config = r#"class CfgVehicles {
        class A { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; };
    };"#;
    let tmp = proxy_game(config, &with_proxy(AT_4_5_6, true));
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(whole_box(entry), Some(own()));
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
    assert_eq!(whole_box(entry), Some(own()));
}

#[test]
fn with_parts_names_the_proxies_that_it_leaves_out() {
    // a model that is not there
    let proxy = Some(("\\dz\\proxy\\None", moved(1.0, 0.0, 0.0)));
    let tmp = chain_game(&linked([0.0; 3], proxy, 0), &[("p.p3d", &cube(1.0))]);
    let first = catalogue(&[tmp.path()]);
    let entry = class(&first, "CfgVehicles/A");
    assert_eq!(parts(entry).left_out, ["dz\\proxy\\none.p3d"]);
    assert_eq!(whole_box(entry), Some(own()));

    // a damaged model, placed four times
    let proxy = Some(("\\dz\\proxy\\p.p3d", moved(1.0, 0.0, 0.0)));
    let mut damaged = cube(1.0);
    damaged.truncate(40);
    let tmp = chain_game(&linked([0.0; 3], proxy, 3), &[("p.p3d", &damaged)]);
    let second = catalogue(&[tmp.path()]);
    let found = parts(class(&second, "CfgVehicles/A"));
    assert_eq!(found.left_out, ["dz\\proxy\\p.p3d"]);
}

/// The whole object of an MLOD model has its fixed proxies (#183).
#[test]
fn with_parts_measures_the_proxies_of_an_mlod_model() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mlod/small.p3d"
    );
    let mut model = P3D::read(&mut Cursor::new(fs::read(path).unwrap())).unwrap();
    // the UV set of the fixture has a wrong size, which an edit refuses
    model.lods[0].taggs.retain(|tagg| tagg.name != "#UVSet#");
    model.lods[0]
        .add_proxy(
            "\\dz\\proxy\\thing",
            1,
            &ProxyPlacement::at([10.0, 0.0, 0.0]),
        )
        .unwrap();
    let mut bytes = Cursor::new(Vec::new());
    model.write(&mut bytes).unwrap();
    let tmp = proxy_game(PROXY_CONFIG, &bytes.into_inner());
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert!(parts(entry).is_complete(), "{:?}", parts(entry).left_out);
    let whole = whole_box(entry).unwrap();
    let mesh = entry.measurement.as_ref().unwrap().visual.unwrap();
    assert!(whole.max[0] > 9.0, "{whole:?}");
    assert!(mesh.max[0] < 2.0, "{mesh:?}");
}

/// A `proxy:` selection that is not a triangle has no place.
#[test]
fn with_parts_names_the_damaged_proxies_of_an_mlod_model() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mlod/small.p3d"
    );
    let mut model = P3D::read(&mut Cursor::new(fs::read(path).unwrap())).unwrap();
    model.lods[0].taggs.push(Tagg::new(
        1,
        "proxy:\\dz\\proxy\\thing.001",
        vec![1, 1, 0, 0, 0, 0, 0],
    ));
    let mut bytes = Cursor::new(Vec::new());
    model.write(&mut bytes).unwrap();
    let tmp = proxy_game(PROXY_CONFIG, &bytes.into_inner());
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(parts(entry).left_out, ["dz\\proxy\\thing.p3d"]);
    let mesh = entry.measurement.as_ref().unwrap().visual;
    assert_eq!(whole_box(entry), mesh);
}

/// The engine ignores the case of a path, and so does the catalogue.
#[test]
fn a_prefix_and_an_entry_in_upper_case_are_found() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("game");
    let modded = tmp.path().join("@m");
    game(
        &root,
        r#"class CfgVehicles {
            class A { scope = 2; model = "\dz\x\a.p3d"; };
            class B { scope = 2; model = "\dz\up\b"; };
        };"#,
        &[("a.p3d", &cube(1.0))],
    );
    write_pbo(&root, "up.pbo", "DZ\\UP", &[("B.P3D", &cube(2.0))]);
    write_pbo(&modded, "m.pbo", "Dz\\X", &[("A.p3d", &cube(5.0))]);
    let catalogue = catalogue(&[&root, &modded]);
    assert_eq!(catalogue.entries().len(), 2);
    let a = class(&catalogue, "CfgVehicles/A");
    assert!((height(a) - 5.0).abs() < 1e-6);
    assert_eq!(a.model, "Dz\\X\\A.p3d");
    assert_eq!(a.model_source, "@mod1");
    assert!((height(class(&catalogue, "CfgVehicles/B")) - 2.0).abs() < 1e-6);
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
        json["index"][field] = value;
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

/// Every animation source that a hide of the model names counts, however many the class has.
#[test]
fn a_hide_source_after_many_others_counts() {
    let mut others = String::new();
    for at in 0..1100 {
        write!(others, "class A{at:04} {{}};").unwrap();
    }
    let config = format!(
        r#"class CfgVehicles {{ class A {{ scope = 2; model = "\dz\x\a.p3d";
            class AnimationSources {{ {others} class Hide {{ source = "user"; initPhase = 1; }}; }}; }}; }};"#
    );
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), &config, &[("a.p3d", &with_a_part())]);
    let catalogue = catalogue(&[tmp.path()]);
    assert!((height(class(&catalogue, "CfgVehicles/A")) - 1.0).abs() < 1e-6);
}

#[test]
fn an_index_that_a_limit_cut_is_built_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cache");
    let root = tmp.path().join("@m");
    fs::create_dir_all(&dir).unwrap();
    write_pbo(
        &root,
        "m.pbo",
        "m",
        &[("a.p3d", &cube(1.0)), ("b.p3d", &cube(1.0))],
    );
    let index = |max_models| {
        let mut warnings = Warnings::new();
        let inputs = pbo_files(&root, &mut warnings).unwrap();
        let options = CacheOptions::new(dir.clone(), "test");
        cached(&options, "m", &inputs, false, &mut warnings, |warnings| {
            ShapeIndex::build(&root, "@m", &ShapeOptions::new(1, max_models), warnings)
        })
        .unwrap()
    };
    assert_eq!(index(1).models.len(), 1);
    assert_eq!(index(0).models.len(), 2);
}

/// A PBO that the program may not read is an error of the build, not a part of the index.
#[cfg(unix)]
#[test]
fn a_pbo_that_does_not_open_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    write_pbo(tmp.path(), "m.pbo", "m", &[("a.p3d", &cube(1.0))]);
    let pbo = tmp.path().join("addons/m.pbo");
    fs::set_permissions(&pbo, fs::Permissions::from_mode(0o0)).unwrap();
    // the permissions do not stop root
    if File::open(&pbo).is_ok() {
        return;
    }
    let why = ShapeIndex::build(
        tmp.path(),
        "vanilla",
        &ShapeOptions::default(),
        &mut Warnings::new(),
    )
    .unwrap_err()
    .to_string();
    assert!(why.contains("m.pbo"), "{why}");
}

/// A model and its proxy models: file name and bytes.
#[cfg(feature = "render")]
type Game = (Vec<u8>, Vec<(String, Vec<u8>)>);

/// The proxy walk of [`model_scene`] and that of [`CatalogueEntry::whole`] give the same parts and end at the same limits.
#[cfg(feature = "render")]
#[test]
fn a_scene_has_the_parts_of_the_whole_object() {
    use dayzmake_core::render::{SceneOptions, model_scene};

    // a turn about y, (x, y, z) -> (z, y, -x), then a move
    let turn = [0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 10.0, 0.0, 0.0];
    let to = |name, matrix| Some((name, matrix));
    let step = moved(10.0, 0.0, 0.0);
    let inner = linked(
        [1.0, 0.0, 0.0],
        to("\\dz\\proxy\\p2.p3d", moved(0.0, 20.0, 30.0)),
        0,
    );
    let end = boxed([0.0; 3], [1.0, 1.0, 2.0], [0.0, 0.0, 3.0], &[]);
    let chain = |length: usize| -> Vec<(String, Vec<u8>)> {
        (1..=length)
            .map(|at| {
                let next = format!("\\dz\\proxy\\p{}.p3d", at + 1);
                let proxy = (at < length).then_some((next.as_str(), step));
                (format!("p{at}.p3d"), linked([0.0; 3], proxy, 0))
            })
            .collect()
    };
    let games: Vec<Game> = vec![
        (
            linked([0.0, 5.0, 0.0], to("\\dz\\proxy\\p1.p3d", turn), 0),
            vec![("p1.p3d".to_owned(), inner), ("p2.p3d".to_owned(), end)],
        ),
        (
            linked([0.0; 3], to("\\dz\\proxy\\p1.p3d", step), 0),
            chain(4),
        ),
        (
            linked([0.0; 3], to("\\dz\\proxy\\p1.p3d", step), 0),
            chain(5),
        ),
        (
            linked([0.0; 3], to("\\dz\\proxy\\p1.p3d", step), 999),
            chain(1),
        ),
        (
            linked([0.0; 3], to("\\dz\\proxy\\p1.p3d", step), 1000),
            chain(1),
        ),
    ];
    for (at, (parent, proxies)) in games.iter().enumerate() {
        let entries: Vec<(&str, &[u8])> = proxies
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        let tmp = chain_game(parent, &entries);
        let catalogue = catalogue(&[tmp.path()]);
        let found = parts(class(&catalogue, "CfgVehicles/A"));

        let mut files = Files(
            proxies
                .iter()
                .map(|(name, data)| (format!("dz\\proxy\\{name}"), data.clone()))
                .collect(),
        );
        let mut warnings = Warnings::new();
        let scene =
            model_scene(parent, &mut files, &SceneOptions::default(), &mut warnings).unwrap();
        // the scene has the coordinates of the author: the centre of the model is added
        let centre = if at == 0 { 5.0 } else { 0.0 };
        let drawn = scene
            .triangles
            .iter()
            .flat_map(|triangle| triangle.positions)
            .map(|[x, y, z]| [x, y - centre, z])
            .map(|point| Bounds::new(point, point))
            .reduce(Bounds::union);
        assert_eq!(drawn, found.measurement.visual, "{at}");
        assert_eq!(!warnings.into_warnings().is_empty(), found.cut, "{at}");
    }
}

/// The scene of the class `A` with [`entry_scene_options`] has the box of its whole object, when the class has a
/// start state, a slot, a part turned by 45 degrees, or is turned by the game.
#[cfg(feature = "render")]
#[test]
fn a_scene_of_a_class_has_the_box_of_its_whole_object() {
    use dayzmake_core::render::{entry_scene_options, model_scene};

    let rows = turn(1, 45.0);
    let slot = r#"class CfgNonAIVehicles { class P { model = "\dz\proxy\thing.p3d"; inventorySlot = "S"; }; };"#;
    let hidden = r#"class AnimationSources { class Hide { source = "user"; initPhase = 1; }; };"#;
    let class = |more: &str| {
        format!(
            r#"class CfgVehicles {{ class A {{ scope = 2; model = "\dz\x\a.p3d"; {more} }}; }};"#
        )
    };
    let turned_part = linked(
        [0.5, 0.25, -1.5],
        Some(("\\dz\\proxy\\thing.p3d", matrix(rows, [10.0, 0.0, 3.0]))),
        0,
    );
    let (lopsided, ..) = lopsided();
    let games = [
        ("a turned part", class(""), &turned_part),
        ("a slot", class("") + slot, &turned_part),
        ("start values", class(hidden), &lopsided),
        (
            "a turned class",
            class(&format!("reversed = 1; {hidden}")),
            &lopsided,
        ),
    ];
    let thing = solid(&OCTAHEDRON);
    for (what, config, parent) in games {
        let tmp = tempfile::tempdir().unwrap();
        game(tmp.path(), &config, &[("a.p3d", parent)]);
        write_pbo(
            tmp.path(),
            "proxy.pbo",
            "dz\\proxy",
            &[("thing.p3d", &thing)],
        );
        let (catalogue, config) = catalogue_and_config(&[tmp.path()], 4);
        let entry = self::class(&catalogue, "CfgVehicles/A");
        let centre = catalogue.shape(&entry.model).unwrap().center.unwrap();
        let centre = if entry.reversed {
            reversed_point(centre)
        } else {
            centre
        };
        let mut files = Files([("dz\\proxy\\thing.p3d".to_owned(), thing.clone())].into());
        let options = entry_scene_options(&catalogue, &config, entry);
        let scene = model_scene(parent, &mut files, &options, &mut Warnings::new()).unwrap();
        // the scene has the coordinates of the author: the centre of the model is added
        let drawn = scene
            .triangles
            .iter()
            .flat_map(|triangle| triangle.positions)
            .map(|point| std::array::from_fn(|axis| point[axis] - centre[axis]))
            .map(|point| Bounds::new(point, point))
            .reduce(Bounds::union);
        let whole = entry.whole.measurement.visual.unwrap();
        assert!(drawn.is_some(), "{what}");
        assert_box(drawn, whole);
        // the entry of the model file is not turned
        let file = catalogue.model("dz/x/a").unwrap();
        assert!(
            !entry_scene_options(&catalogue, &config, &file).reversed,
            "{what}"
        );
    }
}

/// The proxy models of a scene, by path.
#[cfg(feature = "render")]
struct Files(std::collections::BTreeMap<String, Vec<u8>>);

#[cfg(feature = "render")]
impl dayzmake_core::render::Assets for Files {
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, std::io::Error>> {
        self.0.get(path).map(|bytes| Ok(bytes.clone()))
    }
}

/// The entry of the file itself, also when classes use it: no part is hidden.
#[test]
fn a_model_has_an_entry_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    game(
        tmp.path(),
        r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; }; };"#,
        &[("a.p3d", &with_a_part())],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = catalogue.model("DZ/x/A").unwrap();
    assert_eq!(entry.class, None);
    assert_eq!(entry.model, "dz\\x\\a.p3d");
    assert!((height(&entry) - 3.0).abs() < 1e-6);
    assert!((height(class(&catalogue, "CfgVehicles/A")) - 1.0).abs() < 1e-6);
    assert_eq!(catalogue.model("dz/x/none"), None);
}

/// A box of 1 m and, in the part that the hide animation `hide` owns, a part up to 3 m.
fn animated(hide: &'static [(&'static str, &'static str, i32)]) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [0.0, 3.0, 0.0]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("bone_b", &[2])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        named_hides: Some(hide),
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// The height of a class with the `AnimationSources` `sources` over a model with the one hide animation `hide`.
fn height_with(hide: &'static [(&'static str, &'static str, i32)], sources: &str) -> f32 {
    let tmp = tempfile::tempdir().unwrap();
    let config = format!(
        r#"class CfgVehicles {{ class A {{ scope = 2; model = "\dz\x\a.p3d";
            class AnimationSources {{ {sources} }}; }}; }};"#
    );
    game(tmp.path(), &config, &[("a.p3d", &animated(hide))]);
    let catalogue = catalogue(&[tmp.path()]);
    height(class(&catalogue, "CfgVehicles/A"))
}

/// The part is hidden.
fn hidden(height: f32) -> bool {
    (height - 1.0).abs() < 1e-6
}

// The rule of the engine for the start state, checked in the game; see the design document.

#[test]
fn a_class_of_the_source_with_source_user_gives_the_start_value() {
    let height = height_with(
        &[("Wall", "Deployed", 1)],
        r#"class DEPLOYED { source = "User"; initPhase = 1; };"#,
    );
    assert!(hidden(height), "{height}");
}

#[test]
fn a_class_of_the_source_with_source_hit_gives_no_start_value() {
    let height = height_with(
        &[("Wall", "deployed", 1)],
        r#"class Deployed { source = "hit"; initPhase = 1; };"#,
    );
    assert!(!hidden(height), "{height}");
}

#[test]
fn a_class_of_the_source_with_an_empty_source_gives_no_start_value() {
    let height = height_with(
        &[("Wall", "deployed", 1)],
        r#"class Deployed { source = ""; initPhase = 1; }; class Wall { source = "user"; initPhase = 1; };"#,
    );
    assert!(!hidden(height), "{height}");
}

#[test]
fn an_animation_with_the_source_user_takes_the_class_of_its_name() {
    let height = height_with(
        &[("Wall", "user", 1)],
        r#"class WALL { source = "hit"; initPhase = 1; };"#,
    );
    assert!(hidden(height), "{height}");
}

#[test]
fn the_source_user_counts_without_regard_to_case() {
    let height = height_with(&[("Wall", "USER", 1)], "class wall { initPhase = 1; };");
    assert!(hidden(height), "{height}");
}

#[test]
fn an_animation_with_an_empty_source_takes_the_class_of_its_name() {
    let height = height_with(&[("Wall", "", 1)], "class Wall { initPhase = 1; };");
    assert!(hidden(height), "{height}");
}

#[test]
fn the_class_of_the_name_does_not_count_for_another_source() {
    let height = height_with(
        &[("Wall", "deployed", 1)],
        r#"class Wall { source = "user"; initPhase = 1; };"#,
    );
    assert!(!hidden(height), "{height}");
}

#[test]
fn a_class_with_the_name_user_comes_before_the_class_of_the_animation() {
    let shown = height_with(
        &[("Wall", "user", 1)],
        r#"class user { source = "user"; initPhase = 0; }; class Wall { initPhase = 1; };"#,
    );
    assert!(!hidden(shown), "{shown}");
    let gone = height_with(
        &[("Wall", "user", 1)],
        r#"class user { source = "user"; initPhase = 1; }; class Wall { initPhase = 0; };"#,
    );
    assert!(hidden(gone), "{gone}");
}

#[test]
fn an_animation_without_a_class_has_the_start_value_0() {
    let height = height_with(&[("Wall", "user", 1)], "class Other { initPhase = 1; };");
    assert!(!hidden(height), "{height}");
}

#[test]
fn two_animations_with_the_source_user_have_their_own_values() {
    let tmp = tempfile::tempdir().unwrap();
    // two parts: up to 3 m in y and up to 5 m in x
    let positions = [[0.0; 3], [1.0; 3], [0.0, 3.0, 0.0], [5.0, 0.0, 0.0]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2], &[3, 3, 3]],
        selections: &[("bone_a", &[3]), ("bone_b", &[2])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        named_hides: Some(&[("High", "user", 1), ("Wide", "user", 0)]),
        bones: Some(&[("bone_a", ""), ("bone_b", "")]),
        ..Knobs::default()
    };
    let model = build_lods_with(knobs, &[(1.0, mesh)]);
    game(
        tmp.path(),
        r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d";
            class AnimationSources { class High { initPhase = 1; }; class Wide { initPhase = 0; }; }; }; };"#,
        &[("a.p3d", &model)],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let size = entry.measurement.as_ref().unwrap().visual.unwrap().size();
    assert!(
        (size[0] - 5.0).abs() < 1e-6 && (size[1] - 1.0).abs() < 1e-6,
        "{size:?}"
    );
}

/// Parts up to 1 m and up to 3 m, both owned by the hide animation of `bone_b`, and a proxy of a box in them.
fn all_in_one_part(proxy: bool) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3], [0.0, 3.0, 0.0]];
    let selections: &[(&str, &[u16])] = &[("bone_b", &[0, 1, 2, 3]), ("proxy:x.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[3, 3, 3], &[2, 2, 2]],
        selections,
        proxy: proxy.then_some((AT_4_5_6, 1)),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        named_hides: Some(&[("Wall", "user", 1)]),
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// A class that hides every part of its model at the start, and one that hides none.
fn all_hidden_game(model: &[u8]) -> tempfile::TempDir {
    proxy_game(
        r#"class CfgVehicles {
            class Kit { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Wall { initPhase = 1; }; }; };
            class Built: Kit { class AnimationSources: AnimationSources { class Wall { initPhase = 0; }; }; };
        };"#,
        model,
    )
}

#[test]
fn a_start_state_that_hides_all_parts_gives_the_size_of_all_of_them() {
    let tmp = all_hidden_game(&all_in_one_part(true));
    let catalogue = catalogue(&[tmp.path()]);
    let (kit, built) = (
        class(&catalogue, "CfgVehicles/Kit"),
        class(&catalogue, "CfgVehicles/Built"),
    );
    let visual = |entry: &CatalogueEntry| entry.measurement.as_ref().unwrap().visual;
    assert!(visual(kit).is_some(), "no size");
    assert_eq!(visual(kit), visual(built));
    assert_eq!(kit.whole.measurement, built.whole.measurement);
    assert_eq!(kit.start_values.get("user/wall"), Some(&1.0));
    assert!(kit.all_parts_hidden);
    assert!(!built.all_parts_hidden);
}

#[test]
fn a_fixed_part_that_the_start_state_leaves_keeps_its_own_size() {
    // the mesh is hidden, the proxy is not: the class has the size of the proxy alone
    let tmp = all_hidden_game(&part_of_the_mesh_hidden());
    let catalogue = catalogue(&[tmp.path()]);
    let kit = class(&catalogue, "CfgVehicles/Kit");
    assert!(!kit.all_parts_hidden);
    assert!(kit.measurement.as_ref().unwrap().visual.is_none());
    assert!(kit.whole.measurement.visual.is_some());
}

/// A box in the part that the hide animation owns, and a proxy of a box outside of it.
fn part_of_the_mesh_hidden() -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3]];
    let selections: &[(&str, &[u16])] = &[("bone_b", &[0, 1]), ("proxy:x.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections,
        proxy: Some((AT_4_5_6, 1)),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        named_hides: Some(&[("Wall", "user", 1)]),
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

// Limits: what one model and one long text cost must not grow with the number of classes.

/// `count` classes that inherit from `Base` with the body `base`.
fn many_classes(base: &str, count: usize) -> String {
    let mut config = format!("class CfgVehicles {{ class Base {{ {base} }};");
    for at in 0..count {
        write!(config, "class C{at:05}: Base {{ scope = 2; }};").unwrap();
    }
    config.push_str("};");
    config
}

fn classes_of(catalogue: &Catalogue) -> impl Iterator<Item = &CatalogueEntry> {
    catalogue
        .entries()
        .iter()
        .filter(|entry| entry.placeable && entry.class.is_some())
}

#[test]
fn the_left_out_names_of_all_entries_have_a_limit() {
    let name: &'static str =
        Box::leak(format!("\\dz\\none\\{}.p3d", "n".repeat(5000)).into_boxed_str());
    let tmp = tempfile::tempdir().unwrap();
    let config = many_classes("model = \"\\dz\\x\\a.p3d\";", 5000);
    let model = linked([0.0; 3], Some((name, moved(0.0, 0.0, 0.0))), 0);
    game(tmp.path(), &config, &[("a.p3d", &model)]);
    let catalogue = catalogue(&[tmp.path()]);
    let lengths =
        || classes_of(&catalogue).flat_map(|entry| entry.whole.left_out.iter().map(String::len));
    assert!(
        lengths().all(|length| length <= 4096),
        "a name is not bounded"
    );
    let total: usize = lengths().sum();
    assert!(total <= 1 << 24, "{total} bytes of names");
    // an entry without its names still says that its size is not complete
    assert!(classes_of(&catalogue).all(|entry| !entry.whole.is_complete()));
    assert_eq!(
        class(&catalogue, "CfgVehicles/C00000").whole.left_out.len(),
        1
    );
}

#[test]
fn the_texts_of_all_entries_have_a_limit() {
    let long = "t".repeat(5000);
    let tmp = tempfile::tempdir().unwrap();
    let config = many_classes(
        &format!(
            "model = \"\\dz\\x\\a.p3d\"; displayName = \"{long}\"; descriptionShort = \"{long}\";"
        ),
        20_000,
    );
    game(tmp.path(), &config, &[("a.p3d", &cube(1.0))]);
    let catalogue = catalogue(&[tmp.path()]);
    let total: usize = classes_of(&catalogue)
        .map(|entry| entry.display_name.len() + entry.description.len())
        .sum();
    // past the limit of 64 MiB a text keeps its first 64 bytes
    assert!(total <= (1 << 26) + 20_001 * 128, "{total} bytes of texts");
    let first = class(&catalogue, "CfgVehicles/C00000");
    assert_eq!(first.display_name.len(), 4096);
    let last = class(&catalogue, "CfgVehicles/C19999");
    assert_eq!(last.display_name, "t".repeat(64));
    assert_eq!(last.description, "t".repeat(64));
}

#[test]
fn the_start_values_of_all_entries_have_a_limit() {
    let name: &'static str = Box::leak("w".repeat(4000).into_boxed_str());
    let hides: &'static [(&str, &str, i32)] = Box::leak(Box::new([(name, "user", 1)]));
    let tmp = tempfile::tempdir().unwrap();
    let config = many_classes(
        "model = \"\\dz\\x\\a.p3d\"; class AnimationSources { class user { source = \"user\"; initPhase = 1; }; };",
        5000,
    );
    game(tmp.path(), &config, &[("a.p3d", &animated(hides))]);
    let catalogue = catalogue(&[tmp.path()]);
    let total: usize = classes_of(&catalogue)
        .flat_map(|entry| entry.start_values.keys().map(String::len))
        .sum();
    assert!(total <= 1 << 24, "{total} bytes of names");
    assert!(class(&catalogue, "CfgVehicles/C00000").measurement.is_ok());
    let why = class(&catalogue, "CfgVehicles/C04999")
        .measurement
        .as_ref()
        .unwrap_err();
    assert!(why.contains("animation"), "{why}");
}

#[test]
fn many_classes_of_one_model_with_many_hides() {
    // no class has a name with a space, so these hides need no look-up
    let hides: &'static [(&str, &str, i32)] = vec![("Wall", "two words", 1); 20_000].leak();
    let tmp = tempfile::tempdir().unwrap();
    let config = many_classes("model = \"\\dz\\x\\a.p3d\";", 20_000);
    game(tmp.path(), &config, &[("a.p3d", &animated(hides))]);
    let catalogue = catalogue(&[tmp.path()]);
    assert_eq!(classes_of(&catalogue).count(), 20_000);
    assert!(classes_of(&catalogue).all(|entry| (height(entry) - 3.0).abs() < 1e-6));
}

/// The corners of an octahedron: they are 1 from the centre on each axis. The box of an octahedron has
/// corners that are far from the octahedron, so a turn shows what is measured.
const OCTAHEDRON: [[f32; 3]; 6] = [
    [1.0, 0.0, 0.0],
    [-1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
];

/// A model of `positions` with a triangle for each three of them, and the centre zero.
fn solid(positions: &[[f32; 3]]) -> Vec<u8> {
    let count = u16::try_from(positions.len()).unwrap();
    let faces: Vec<[u16; 3]> = (0..count.div_ceil(3))
        .map(|at| [0, 1, 2].map(|corner| (at * 3 + corner) % count))
        .collect();
    let faces: Vec<&[u16]> = faces.iter().map(<[u16; 3]>::as_slice).collect();
    let mesh = Mesh {
        positions,
        faces: &faces,
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some([0.0; 3]),
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// The matrix with the rows `rows` and the position `position`, as the file stores it: the columns of the
/// matrix, then the position.
fn matrix(rows: [[f32; 3]; 3], position: [f32; 3]) -> [f32; 12] {
    let columns =
        (0..3).flat_map(|column| rows.iter().filter_map(move |row| row.get(column).copied()));
    let values: Vec<f32> = columns.chain(position).collect();
    values.try_into().unwrap()
}

/// The rows of a turn about the axis `axis` (0: x, 1: y) by `degrees`.
fn turn(axis: usize, degrees: f32) -> [[f32; 3]; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]],
        _ => [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
    }
}

/// The box of `points` after `rows` and `position`.
fn box_of(points: &[[f32; 3]], rows: [[f32; 3]; 3], position: [f32; 3]) -> Bounds {
    let moved = points.iter().map(|point| {
        let mut at = position;
        for (at, row) in at.iter_mut().zip(&rows) {
            *at += row.iter().zip(point).map(|(a, b)| a * b).sum::<f32>();
        }
        Bounds::new(at, at)
    });
    moved.reduce(Bounds::union).unwrap()
}

/// Asserts that `found` is `expected` within 1 mm.
#[track_caller]
fn assert_box(found: Option<Bounds>, expected: Bounds) {
    let found = found.unwrap();
    let pairs = found
        .min
        .iter()
        .zip(expected.min)
        .chain(found.max.iter().zip(expected.max));
    for (a, b) in pairs {
        assert!((a - b).abs() <= 0.001, "{found:?}, expected {expected:?}");
    }
}

/// The whole box of the class `A` whose model places `thing` by `transform`.
fn turned(transform: [f32; 12], thing: &[u8]) -> (Option<Bounds>, Option<Ground>) {
    let tmp = chain_game(&with_proxy(transform, false), &[("thing.p3d", thing)]);
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert!(parts(entry).is_complete(), "{entry:?}");
    (whole_box(entry), parts(entry).measurement.ground)
}

#[test]
fn a_turned_part_is_measured_by_its_vertices() {
    for axis in [0, 1] {
        let rows = turn(axis, 45.0);
        let at = [5.0, -3.0, 5.0];
        let (found, ground) = turned(matrix(rows, at), &solid(&OCTAHEDRON));
        let expected = own().union(box_of(&OCTAHEDRON, rows, at));
        assert_box(found, expected);
        let Some(Ground::Offset(offset)) = ground else {
            panic!("{ground:?}");
        };
        assert!(
            (offset + expected.min[1]).abs() <= 0.001,
            "{offset} {expected:?}"
        );
    }
}

#[test]
fn a_turned_part_inside_a_turned_part_is_measured_by_its_vertices() {
    let rows = turn(1, 22.5);
    let parent = linked(
        [0.0; 3],
        Some(("\\dz\\proxy\\p1.p3d", matrix(rows, [10.0, 0.0, 0.0]))),
        0,
    );
    let first = linked(
        [0.0; 3],
        Some(("\\dz\\proxy\\p2.p3d", matrix(rows, [0.0, 20.0, 0.0]))),
        0,
    );
    let tmp = chain_game(
        &parent,
        &[("p1.p3d", &first), ("p2.p3d", &solid(&OCTAHEDRON))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let first_at = [10.0, 0.0, 0.0];
    let segment = box_of(&[[0.0; 3], [1.0; 3]], rows, first_at);
    let second = box_of(&OCTAHEDRON, turn(1, 45.0), [10.0, 20.0, 0.0]);
    assert_box(whole_box(entry), own().union(segment).union(second));
}

#[test]
fn a_mirrored_and_scaled_part_is_measured_by_its_vertices() {
    let [a, b, c] = turn(1, 45.0);
    let rows = [a.map(|v| v * -2.0), b, c.map(|v| v * 3.0)];
    let at = [7.0, 0.0, -4.0];
    let (found, _) = turned(matrix(rows, at), &solid(&OCTAHEDRON));
    assert_box(found, own().union(box_of(&OCTAHEDRON, rows, at)));
}

/// The octahedron has a far point in a part that its hide animation hides in the start state.
#[test]
fn a_hidden_part_of_a_turned_part_does_not_count() {
    let mut positions = OCTAHEDRON.to_vec();
    positions.push([50.0, 50.0, 50.0]);
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 2], &[3, 4, 5], &[6, 6, 6]],
        selections: &[("bone_b", &[6])],
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some([0.0; 3]),
        hide: Some(HideAnimation {
            min_value: -1.0,
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    };
    let thing = build_lods_with(knobs, &[(1.0, mesh)]);
    let rows = turn(1, 45.0);
    let (found, _) = turned(matrix(rows, [5.0, 0.0, 0.0]), &thing);
    assert_box(
        found,
        own().union(box_of(&OCTAHEDRON, rows, [5.0, 0.0, 0.0])),
    );
}

/// `count` points on the sphere of radius 1: each of them is a corner of the hull.
fn sphere(count: u16) -> Vec<[f32; 3]> {
    (0..count)
        .map(|at| {
            let y = 1.0 - 2.0 * (f32::from(at) + 0.5) / f32::from(count);
            let ring = (1.0 - y * y).sqrt();
            let (sin, cos) = (f32::from(at) * 2.399_963).sin_cos();
            [ring * cos, y, ring * sin]
        })
        .collect()
}

/// A model that needs more than 1,024 points gives the box of the corners of its box.
#[test]
fn a_very_detailed_turned_part_gives_an_upper_bound() {
    let rows = turn(1, 45.0);
    let at = [5.0, 0.0, 0.0];
    for (count, detailed) in [(600, false), (1500, true)] {
        let points = sphere(count);
        let (found, _) = turned(matrix(rows, at), &solid(&points));
        let exact = box_of(&points, rows, at);
        let cube = box_of(&points, turn(1, 0.0), [0.0; 3]);
        let corners: Vec<[f32; 3]> = (0..8)
            .map(|corner| {
                std::array::from_fn(|axis| {
                    if corner >> axis & 1 == 0 {
                        cube.min[axis]
                    } else {
                        cube.max[axis]
                    }
                })
            })
            .collect();
        let bound = box_of(&corners, rows, at);
        assert_box(found, own().union(if detailed { bound } else { exact }));
    }
}

/// The start state of the class hides a part of the model itself; the turned proxy stays.
#[test]
fn a_class_with_start_values_measures_a_turned_part_by_its_vertices() {
    let rows = turn(1, 45.0);
    let at = [5.0, 0.0, 0.0];
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3], [0.0, 30.0, 0.0]];
    let selections: &[(&str, &[u16])] = &[("bone_b", &[3]), ("proxy:x.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2], &[3, 3, 3]],
        selections,
        proxy: Some((matrix(rows, at), 1)),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let model = build_lods_with(Knobs::default(), &[(1.0, mesh)]);
    let config = r#"class CfgVehicles {
        class A { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; };
    };"#;
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), config, &[("a.p3d", &model)]);
    write_pbo(
        tmp.path(),
        "proxy.pbo",
        "dz\\proxy",
        &[("thing.p3d", &solid(&OCTAHEDRON))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    assert!(!entry.start_values.is_empty(), "{entry:?}");
    assert_box(whole_box(entry), own().union(box_of(&OCTAHEDRON, rows, at)));
}

/// A turned part that has an attachment slot of its own: the attachment adds nothing.
#[test]
fn a_slot_next_to_a_turned_part_adds_nothing() {
    let rows = turn(1, 45.0);
    let first = linked(
        [0.0; 3],
        Some(("\\dz\\proxy\\thing.p3d", moved(0.0, 40.0, 0.0))),
        0,
    );
    let parent = linked(
        [0.0; 3],
        Some(("\\dz\\proxy\\p1.p3d", matrix(rows, [5.0, 0.0, 0.0]))),
        0,
    );
    let config = r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; }; };
    class CfgNonAIVehicles { class P { model = "\dz\proxy\thing.p3d"; inventorySlot = "S"; }; };"#;
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), config, &[("a.p3d", &parent)]);
    write_pbo(
        tmp.path(),
        "proxy.pbo",
        "dz\\proxy",
        &[("p1.p3d", &first), ("thing.p3d", &solid(&OCTAHEDRON))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let entry = class(&catalogue, "CfgVehicles/A");
    let segment = box_of(&[[0.0; 3], [1.0; 3]], rows, [5.0, 0.0, 0.0]);
    assert_box(whole_box(entry), own().union(segment));
}

/// An index of format 2 has no hull points, so the cache builds it again.
#[test]
fn a_cache_without_hull_points_is_rebuilt() {
    let tmp = simple_game();
    let dir = tempfile::tempdir().unwrap();
    let options = CacheOptions::new(dir.path().to_path_buf(), "test");
    let inputs = [tmp.path().join("addons/models.pbo")];
    let builds = Cell::new(0);
    let load = || {
        cached(
            &options,
            "shapes",
            &inputs,
            false,
            &mut Warnings::new(),
            |warnings| {
                builds.set(builds.get() + 1);
                ShapeIndex::build(tmp.path(), "vanilla", &ShapeOptions::default(), warnings)
            },
        )
        .unwrap()
    };
    load();
    load();
    assert_eq!(builds.get(), 1);
    let file = dir.path().join("shapes.json");
    let text = fs::read_to_string(&file).unwrap();
    let current = format!("\"format\":{SHAPES_FORMAT}");
    assert!(text.contains(&current));
    fs::write(&file, text.replace(&current, "\"format\":2")).unwrap();
    load();
    assert_eq!(builds.get(), 2);
}

/// The seats of a vehicle are proxies of classes with the base class `ProxyCrew`. The game's config names this
/// base class but has no class of this name.
#[test]
fn a_seat_is_empty_like_a_slot() {
    let config = r#"class CfgVehicles { class A { scope = 2; model = "\dz\x\a.p3d"; }; };
    class CfgNonAIVehicles {
        class ProxyCrew_Driver: ProxyCrew { model = "\dz\proxy\thing.p3d"; };
        class MySeat: ProxyCrew_Driver { model = "\dz\proxy\mine"; };
        class Other: ProxyCrewless { model = "\dz\proxy\other.p3d"; };
        class Slot { model = "\dz\proxy\slot.p3d"; inventorySlot = "S"; };
    };"#;
    let tmp = proxy_game(config, &with_proxy(AT_4_5_6, false));
    let catalogue = catalogue(&[tmp.path()]);
    assert_eq!(
        catalogue.slots().iter().collect::<Vec<_>>(),
        [
            "dz\\proxy\\mine.p3d",
            "dz\\proxy\\slot.p3d",
            "dz\\proxy\\thing.p3d"
        ]
    );
    assert_eq!(
        catalogue.seats().iter().collect::<Vec<_>>(),
        ["dz\\proxy\\mine.p3d", "dz\\proxy\\thing.p3d"]
    );
    let entry = class(&catalogue, "CfgVehicles/A");
    assert_eq!(whole_box(entry), Some(own()));
    assert!(parts(entry).is_complete(), "{entry:?}");
}

/// The models of the tests of turned classes: a box from (1, 0, 2) to (3, 1, 5) with the proxy `thing`, turned
/// by 45 degrees, at x = 6, and a part that the source `hide` hides.
fn lopsided() -> (Vec<u8>, Bounds, Bounds) {
    let rows = turn(1, 45.0);
    let at = [6.0, 0.0, 7.0];
    let positions = [
        [1.0, 0.0, 2.0],
        [3.0, 1.0, 5.0],
        [9.0; 3],
        [-20.0, 0.0, -30.0],
    ];
    let selections: &[(&str, &[u16])] = &[("bone_b", &[3]), ("proxy:x.001", &[2])];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2], &[3, 3, 3]],
        selections,
        proxy: Some((matrix(rows, at), 1)),
        properties: NO_PROPERTIES,
        ..Mesh::default()
    };
    let model = build_lods_with(Knobs::default(), &[(1.0, mesh)]);
    let own = Bounds::new([1.0, 0.0, 2.0], [3.0, 1.0, 5.0]);
    (model, own, own.union(box_of(&OCTAHEDRON, rows, at)))
}

#[test]
fn a_reversed_class_has_the_axes_of_the_game() {
    // `Turned` sets it, `Child` inherits it, `Back` sets it back and `Plain` has no value
    let config = r#"class CfgVehicles {
        class Turned { scope = 2; model = "\dz\x\a.p3d"; reversed = 1; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; };
        class Child: Turned {};
        class Back: Turned { reversed = 0; };
        class Plain { scope = 2; model = "\dz\x\a.p3d"; class AnimationSources { class Hide { source = "user"; initPhase = 1; }; }; };
    };"#;
    let (model, own, whole) = lopsided();
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), config, &[("a.p3d", &model)]);
    write_pbo(
        tmp.path(),
        "proxy.pbo",
        "dz\\proxy",
        &[("thing.p3d", &solid(&OCTAHEDRON))],
    );
    let catalogue = catalogue(&[tmp.path()]);
    let turned_about_y = |b: Bounds| {
        Bounds::new(
            [-b.max[0], b.min[1], -b.max[2]],
            [-b.min[0], b.max[1], -b.min[2]],
        )
    };
    for (name, reversed) in [
        ("Turned", true),
        ("Child", true),
        ("Back", false),
        ("Plain", false),
    ] {
        let entry = class(&catalogue, &format!("CfgVehicles/{name}"));
        assert_eq!(entry.reversed, reversed, "{name}");
        assert!(!entry.start_values.is_empty(), "{name}");
        let (own, whole) = if reversed {
            (turned_about_y(own), turned_about_y(whole))
        } else {
            (own, whole)
        };
        assert_box(entry.measurement.as_ref().unwrap().visual, own);
        assert_box(whole_box(entry), whole);
        // sizes and heights do not change
        assert_eq!(height(entry), 1.0, "{name}");
    }
    // the model file and its shape stay as the file is
    let file = catalogue.model("dz/x/a").unwrap();
    assert!(!file.reversed);
    let [x0, _, z0] = file.measurement.as_ref().unwrap().visual.unwrap().min;
    assert_eq!([x0, z0], [-20.0, -30.0]);
    let shape = catalogue.shape("dz/x/a").unwrap();
    assert_eq!(
        measure_whole(shape).visual.unwrap().min,
        [-20.0, 0.0, -30.0]
    );
}

/// The collision box turns with the class; a number other than 0, also in a string, turns it.
#[test]
fn a_reversed_value_is_a_number_that_is_not_zero() {
    let config = r#"class CfgVehicles {
        class One { scope = 2; model = "\dz\x\a.p3d"; reversed = "1"; };
        class Half { scope = 2; model = "\dz\x\a.p3d"; reversed = 0.5; };
        class Text { scope = 2; model = "\dz\x\a.p3d"; reversed = "yes"; };
    };"#;
    let tmp = tempfile::tempdir().unwrap();
    game(tmp.path(), config, &[("a.p3d", &cube(1.0))]);
    let catalogue = catalogue(&[tmp.path()]);
    for (name, reversed) in [("One", true), ("Half", true), ("Text", false)] {
        let entry = class(&catalogue, &format!("CfgVehicles/{name}"));
        assert_eq!(entry.reversed, reversed, "{name}");
    }
}

#[test]
fn a_point_of_a_turned_class() {
    assert_eq!(reversed_point([1.0, 2.0, -3.0]), [-1.0, 2.0, 3.0]);
    // no negative zero
    assert!(
        reversed_point([0.0; 3])
            .iter()
            .all(|v| v.is_sign_positive())
    );
}
