//! The `index` feature: the config index of an install and of mods, and the Steam roots of a machine.
#![cfg(feature = "index")]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fs;
use std::path::{Path, PathBuf};

use dayzmake_core::index::config::{PropValue, build_source, merge_sources};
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
