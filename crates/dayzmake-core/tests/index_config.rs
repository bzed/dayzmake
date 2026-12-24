//! The `index` feature: the config index of an install and of mods, the lookup of a class and the Steam roots of a
//! machine.
#![cfg(feature = "index")]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use dayzmake_core::index::config::{
    ConfigLayer, PropValue, build_source, merge_sources, vanilla_config_pbos,
};
use dayzmake_core::index::config_query::{ClassView, lookup};
use dayzmake_core::index::steam::{SteamOptions, steam_roots};
use dayzmake_core::warning::Warnings;

#[path = "support/mod.rs"]
mod support;

/// A PBO file that holds `text` as its `config.cpp`, under `name` in `dir`.
fn config_pbo(dir: &Path, name: &str, text: &str) -> (PathBuf, String) {
    let path = dir.join(name);
    let bytes = support::raw_pbo(&[("config.cpp", text.as_bytes())], &[("prefix", "x")]);
    fs::write(&path, bytes).expect("the PBO file is written");
    (path, name.to_string())
}

/// The game: addon `A` defines the class.
const VANILLA: &str = r"
class CfgPatches { class A { requiredAddons[] = {}; }; };
class CfgVehicles { class House { scope = 2; }; };
";

/// A mod: addon `B` requires `A` and redefines the class.
const MOD: &str = r#"
class CfgPatches { class B { requiredAddons[] = {"A"}; }; };
class CfgVehicles { class House { displayName = "$STR_house"; model = "\x\house.p3d"; }; };
"#;

/// The mod's properties reach the merged class, and its addon loads after the addon it requires.
#[test]
fn merged_classes_follow_required_addons() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let mut warnings = Warnings::new();
    let vanilla = build_source(
        "vanilla",
        "test build",
        true,
        &[config_pbo(tmp.path(), "a_vanilla.pbo", VANILLA)],
        &mut warnings,
    )
    .expect("the vanilla source is built");
    // sorts before the vanilla PBO, but its `requiredAddons` puts it after
    let modded = build_source(
        "mod",
        "test build",
        false,
        &[config_pbo(tmp.path(), "a_mod.pbo", MOD)],
        &mut warnings,
    )
    .expect("the mod source is built");
    let layer = merge_sources(vec![vanilla, modded], "test build", &mut warnings);

    let house = layer
        .nodes
        .get("cfgvehicles/house")
        .expect("the merged class");
    // the properties are keyed by their lowercase name
    let value = |name: &str| house.props.get(name).map(|p| &p.value);
    assert_eq!(value("scope"), Some(&PropValue::Integer(2)));
    assert_eq!(
        value("displayname"),
        Some(&PropValue::String("$STR_house".to_string()))
    );
    assert_eq!(
        value("model"),
        Some(&PropValue::String(r"\x\house.p3d".to_string()))
    );
    assert_eq!(warnings.warnings(), []);
}

/// The merged layer of one game PBO that holds `text` as its `config.cpp`.
fn layer_of(text: &str) -> ConfigLayer {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let mut warnings = Warnings::new();
    let source = build_source(
        "vanilla",
        "test build",
        true,
        &[config_pbo(tmp.path(), "a.pbo", text)],
        &mut warnings,
    )
    .expect("the source is built");
    merge_sources(vec![source], "test build", &mut warnings)
}

/// A base with nested classes, and classes that inherit from it.
const INHERIT: &str = r#"
class CfgVehicles {
    class Base {
        model = "base.p3d";
        scope = 1;
        hidden[] = {"a"};
        class AnimationSources {
            class Door { initPhase = 1; };
            class Lid { initPhase = 0; };
        };
    };
    class Plain: Base { scope = 2; hidden[] += {"b"}; };
    class Own: Base {
        class AnimationSources: AnimationSources {
            class Lid { initPhase = 0.5; };
            class Flap {};
        };
    };
    class Orphan: Nowhere { scope = 3; };
};
"#;

fn text(value: &str) -> PropValue {
    PropValue::String(value.to_string())
}

#[test]
fn property_is_inherited() {
    let layer = layer_of(INHERIT);
    let mut view = ClassView::new(&layer);
    assert_eq!(
        view.property("cfgvehicles/PLAIN", "Model"),
        Some(text("base.p3d"))
    );
    assert_eq!(
        view.property("CfgVehicles/Plain", "scope"),
        Some(PropValue::Integer(2))
    );
    assert_eq!(
        view.property("CfgVehicles/Plain", "hidden"),
        Some(PropValue::Array(vec![text("a"), text("b")]))
    );
    // through a nested class that only the base declares
    assert_eq!(
        view.property("CfgVehicles/Plain/AnimationSources/Door", "initPhase"),
        Some(PropValue::Integer(1))
    );
    assert_eq!(
        view.property("CfgVehicles/Orphan", "scope"),
        Some(PropValue::Integer(3))
    );
    assert_eq!(view.property("CfgVehicles/Plain", "nothing"), None);
    assert_eq!(view.property("CfgVehicles/Nothing", "scope"), None);
    assert_eq!(view.property("", "scope"), None);
}

#[test]
fn children_include_those_of_the_base() {
    let layer = layer_of(INHERIT);
    let mut view = ClassView::new(&layer);
    let base = "cfgvehicles/base/animationsources";
    assert_eq!(
        view.children("CfgVehicles/Plain/AnimationSources"),
        [format!("{base}/door"), format!("{base}/lid")]
    );
    // the nearest class wins for `Lid`
    let own = "cfgvehicles/own/animationsources";
    assert_eq!(
        view.children("CfgVehicles/Own/AnimationSources"),
        [
            format!("{base}/door"),
            format!("{own}/flap"),
            format!("{own}/lid")
        ]
    );
    assert_eq!(
        view.children("CfgVehicles/Plain"),
        ["cfgvehicles/base/animationsources"]
    );
    assert_eq!(view.children("CfgVehicles/Nothing"), Vec::<String>::new());
}

#[test]
fn a_cycle_gives_none() {
    let layer = layer_of(
        r"
class A: B { x = 1; class Inner {}; };
class B: A {};
",
    );
    let mut view = ClassView::new(&layer);
    for _ in 0..2 {
        assert_eq!(view.property("A", "x"), None);
        assert_eq!(view.children("A"), Vec::<String>::new());
        assert_eq!(view.children("B/Inner"), Vec::<String>::new());
    }
    assert!(lookup(&layer, "A").is_err());
}

#[test]
fn a_chain_above_the_limit_gives_none() {
    let mut config = String::from("class C0 { x = 1; };\n");
    for i in 1..300 {
        writeln!(config, "class C{i}: C{} {{}};", i - 1).expect("a String takes the text");
    }
    let layer = layer_of(&config);
    let mut view = ClassView::new(&layer);
    assert_eq!(view.property("C255", "x"), Some(PropValue::Integer(1)));
    assert_eq!(view.property("C299", "x"), None);
    assert_eq!(view.children("C299"), Vec::<String>::new());
}

#[test]
fn lookup_gives_the_chain_and_the_inherited_properties() {
    let layer = layer_of(INHERIT);
    let answer = lookup(&layer, "cfgvehicles/plain").expect("the class");
    let chain: Vec<&str> = answer.chain.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(chain, ["Plain", "Base"]);
    assert_eq!(answer.path, "CfgVehicles/Plain");
    assert_eq!(answer.properties.len(), 3);
}

/// Many classes with one base. A query that looks at all classes would make this test take minutes.
#[test]
fn many_classes_with_one_base_are_cheap() {
    const COUNT: usize = 20_000;
    let mut config = String::from(
        "class CfgVehicles {\nclass Base { model = \"base.p3d\"; class AnimationSources { class Door {}; }; };\n",
    );
    for i in 0..COUNT {
        writeln!(config, "class C{i}: Base {{}};").expect("a String takes the text");
    }
    config.push_str("};\n");
    let layer = layer_of(&config);
    let mut view = ClassView::new(&layer);
    for i in 0..COUNT {
        let class = format!("CfgVehicles/C{i}");
        assert_eq!(view.property(&class, "model"), Some(text("base.p3d")));
        assert_eq!(
            view.children(&format!("{class}/AnimationSources")),
            ["cfgvehicles/base/animationsources/door"]
        );
    }
}

/// The path as `steam_roots` reports it: the roots are canonical.
fn canon(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Only the options decide which roots are searched; the environment is not read.
#[test]
fn steam_roots_use_only_the_options() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path().join("steam");
    fs::create_dir_all(root.join("steamapps")).expect("the fake Steam root is created");
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".steam/steam/steamapps")).expect("the fake home is created");

    assert_eq!(
        steam_roots(&SteamOptions::new(Some(root.clone()), None)),
        vec![canon(&root)]
    );
    assert_eq!(
        steam_roots(&SteamOptions::new(Some(root.clone()), Some(home.clone()))),
        vec![canon(&root), canon(&home.join(".steam/steam"))]
    );
}

/// The path `L0/L1/...` down to the level `level`.
fn level_path(level: usize) -> String {
    (0..=level)
        .map(|i| format!("L{i}"))
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn the_depth_limit_does_not_depend_on_earlier_queries() {
    let mut config = String::new();
    for i in 0..100 {
        write!(config, "class L{i}: Nowhere {{ x = {i}; ").expect("a String takes the text");
    }
    config.push_str(&"};".repeat(100));
    let layer = layer_of(&config);
    let fresh = ClassView::new(&layer).property(&level_path(90), "x");
    let mut warmed = ClassView::new(&layer);
    assert_eq!(
        warmed.property(&level_path(50), "x"),
        Some(PropValue::Integer(50))
    );
    assert_eq!(warmed.property(&level_path(90), "x"), fresh);
    assert_eq!(fresh, None);
}

/// A layer from the JSON form of its classes. Only a rapified config can name a base class with a `/`.
fn layer_of_nodes(nodes: &str) -> ConfigLayer {
    serde_json::from_str(&format!(
        r#"{{"format":3,"name":"vanilla","build":"b","inputs":[],"pbos":[],"nodes":{nodes}}}"#
    ))
    .expect("the layer is read")
}

#[test]
fn a_base_name_with_a_slash_is_unknown() {
    let layer = layer_of_nodes(
        r#"{
            "p": {"name": "P", "parent": "P/S/N"},
            "p/s": {"name": "S"},
            "p/s/n": {"name": "N", "props": {"x": {"name": "x", "value": 1}}}
        }"#,
    );
    let answer = lookup(&layer, "P").expect("the class");
    assert_eq!(answer.chain_end, "unknown base P/S/N");
    assert_eq!(ClassView::new(&layer).property("P", "x"), None);
}

/// `delete X;` in a derived class hides the `X` of the base class.
#[test]
fn a_deleted_class_hides_the_inherited_one() {
    let layer = layer_of(
        r"
class Base {
    class AnimationSources { class Door { initPhase = 1; }; class Lid {}; };
};
class Derived: Base {
    class AnimationSources: AnimationSources { delete Door; };
};
class Further: Derived {};
",
    );
    let mut view = ClassView::new(&layer);
    for class in ["Derived", "Further"] {
        let sources = format!("{class}/AnimationSources");
        assert_eq!(
            view.children(&sources),
            ["base/animationsources/lid"],
            "{class}"
        );
        assert_eq!(
            view.property(&format!("{sources}/Door"), "initPhase"),
            None,
            "{class}"
        );
    }
    assert_eq!(
        view.property("Base/AnimationSources/Door", "initPhase"),
        Some(PropValue::Integer(1))
    );
}

#[test]
fn an_array_extends_from_the_nearest_full_definition() {
    let layer = layer_of(
        r#"
class A { v[] = {"a"}; };
class B: A { v[] = {"b"}; };
class C: B { v[] += {"c"}; };
class D: C { v[] += {"d"}; };
"#,
    );
    assert_eq!(
        ClassView::new(&layer).property("D", "v"),
        Some(PropValue::Array(vec![text("b"), text("c"), text("d")]))
    );
}

/// The PBOs of a map folder belong to the game, and they stay behind the game's own PBOs, so a map config
/// without a load order does not load before them. Mod folders that are inside the game folder stay out.
#[test]
fn the_maps_addons_folders_belong_to_the_game() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let add = |folder: &str, name: &str, text: &str| {
        let dir = tmp.path().join(folder);
        fs::create_dir_all(&dir).expect("the folder is created");
        config_pbo(&dir, name, text);
    };
    add(
        "dta",
        "core.pbo",
        "class CfgVehicles { class Own { v = 1; }; };",
    );
    add(
        "Addons",
        "own.pbo",
        "class CfgVehicles { class Own { v = 2; }; };",
    );
    // the folder name sorts before "Addons"
    add(
        "Abc/addons",
        "map.pbo",
        "class CfgVehicles { class Own { v = 3; }; class Wall {}; };",
    );
    add(
        "sakhal/Addons",
        "walls.pbo",
        "class CfgVehicles { class Green {}; };",
    );
    add(
        "@SomeMod/addons",
        "mod.pbo",
        "class CfgVehicles { class Modded {}; };",
    );
    add(
        "!Workshop/@Other/addons",
        "other.pbo",
        "class CfgVehicles { class Listed {}; };",
    );
    // a workshop item that SteamCMD put into the server folder (#166)
    add(
        "steamapps/workshop/content/221100/1/addons",
        "item.pbo",
        "class CfgVehicles { class Item {}; };",
    );

    let pbos = vanilla_config_pbos(tmp.path()).expect("the PBOs");
    let names: Vec<&str> = pbos.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Addons/own.pbo",
            "dta/core.pbo",
            "Abc/addons/map.pbo",
            "sakhal/Addons/walls.pbo",
        ]
    );

    let mut warnings = Warnings::new();
    let source = build_source("vanilla", "test build", true, &pbos, &mut warnings)
        .expect("the source is built");
    let layer = merge_sources(vec![source], "test build", &mut warnings);
    assert!(layer.nodes.contains_key("cfgvehicles/green"));
    assert!(!layer.nodes.contains_key("cfgvehicles/modded"));
    let own = layer.nodes.get("cfgvehicles/own").expect("the class");
    assert_eq!(
        own.props.get("v").map(|p| &p.value),
        Some(&PropValue::Integer(3))
    );
    assert_eq!(warnings.warnings(), []);
}
